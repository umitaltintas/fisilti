use crate::input::{self, EnigoState};
#[cfg(target_os = "linux")]
use crate::settings::TypingTool;
use crate::settings::{get_settings, AutoSubmitKey, ClipboardHandling, PasteMethod};
use enigo::{Direction, Enigo, Key, Keyboard};
#[cfg(target_os = "linux")]
use log::debug;
use log::{info, warn};
use std::process::Command;
use std::time::Duration;
use tauri::image::Image;
use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

#[cfg(target_os = "linux")]
use crate::utils::{is_kde_wayland, is_wayland};

/// Minimum wait between sending the paste keystroke and restoring the
/// previous clipboard. The target app reads the clipboard asynchronously after
/// the keystroke; slow apps (Electron editors, remote desktops) were still
/// reading when the old fixed 50 ms restore swapped the content back, and
/// pasted the OLD clipboard. The user's `paste_delay_ms` raises it further.
const CLIPBOARD_RESTORE_DELAY_MS: u64 = 200;

/// Longest an external paste script may run before it is killed.
const EXTERNAL_SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);

/// Longest a keystroke step may wait for the main thread.
const MAIN_THREAD_TIMEOUT: Duration = Duration::from_secs(5);

/// The clipboard as it was before we borrowed it.
enum SavedClipboard {
    Text(String),
    Image(Image<'static>),
    /// Empty, or something we cannot read back (file references, rich
    /// formats only). Restoring is skipped: writing "" would wipe it.
    Unrestorable,
}

impl SavedClipboard {
    fn capture(app: &AppHandle) -> Self {
        let clipboard = app.clipboard();
        if let Ok(text) = clipboard.read_text() {
            return SavedClipboard::Text(text);
        }
        if let Ok(image) = clipboard.read_image() {
            let owned = Image::new_owned(image.rgba().to_vec(), image.width(), image.height());
            return SavedClipboard::Image(owned);
        }
        SavedClipboard::Unrestorable
    }
}

/// Puts the saved clipboard back when dropped — on success, on a failed
/// keystroke, on a panic. Before, a `?` on the key combo returned early and
/// left the transcript on the clipboard for good.
struct ClipboardRestore<'a> {
    app: &'a AppHandle,
    saved: Option<SavedClipboard>,
    /// What we wrote. If the clipboard no longer holds it when restoring, the
    /// user copied something new meanwhile and that must not be overwritten.
    written: String,
    delay: Duration,
}

impl Drop for ClipboardRestore<'_> {
    fn drop(&mut self) {
        let Some(saved) = self.saved.take() else {
            return;
        };
        std::thread::sleep(self.delay);

        let clipboard = self.app.clipboard();
        if clipboard
            .read_text()
            .is_ok_and(|current| current != self.written)
        {
            info!("Clipboard changed during paste; not restoring the old content");
            return;
        }

        let result = match &saved {
            SavedClipboard::Text(text) => write_clipboard_text(self.app, text, false),
            SavedClipboard::Image(image) => clipboard
                .write_image(image)
                .map_err(|e| format!("Failed to restore clipboard image: {}", e)),
            SavedClipboard::Unrestorable => {
                info!("Previous clipboard content was not text or an image; leaving the transcript on it");
                Ok(())
            }
        };
        if let Err(e) = result {
            warn!("Failed to restore clipboard: {}", e);
        }
    }
}

/// Write text to the clipboard, via wl-copy on Wayland when available (better
/// compatibility, especially with umlauts).
///
/// `transient`: the text is only borrowed for a paste and is about to be
/// replaced again; clipboard managers (Klipper) are asked not to keep it.
fn write_clipboard_text(app_handle: &AppHandle, text: &str, transient: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if is_wayland() && is_wl_copy_available() {
        info!("Using wl-copy for clipboard write on Wayland");
        return write_clipboard_via_wl_copy(text, transient);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = transient;

    app_handle
        .clipboard()
        .write_text(text)
        .map_err(|e| format!("Failed to write to clipboard: {}", e))
}

/// Run `f` with the managed Enigo on the main thread and wait for its result.
///
/// Only the keystrokes need the main thread (macOS input APIs); the waits
/// around them must not run there, or the whole UI freezes for their duration.
/// Must not be called FROM the main thread.
fn with_enigo_on_main<T, F>(app_handle: &AppHandle, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&mut Enigo) -> Result<T, String> + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    let app = app_handle.clone();
    app_handle
        .run_on_main_thread(move || {
            let result = (|| {
                let enigo_state = app
                    .try_state::<EnigoState>()
                    .ok_or("Enigo state not initialized")?;
                let mut enigo = enigo_state
                    .0
                    .lock()
                    .map_err(|e| format!("Failed to lock Enigo: {}", e))?;
                f(&mut enigo)
            })();
            let _ = tx.send(result);
        })
        .map_err(|e| format!("Failed to reach the main thread: {}", e))?;
    rx.recv_timeout(MAIN_THREAD_TIMEOUT)
        .map_err(|_| "Timed out waiting for the main thread to send keystrokes".to_string())?
}

/// Pastes text using the clipboard: saves current content, writes text, sends
/// paste keystroke, restores clipboard (see [`ClipboardRestore`]).
fn paste_via_clipboard(
    text: &str,
    app_handle: &AppHandle,
    paste_method: PasteMethod,
    paste_delay_ms: u64,
    on_inserted: &dyn Fn(bool),
) -> Result<(), String> {
    let saved = SavedClipboard::capture(app_handle);

    write_clipboard_text(app_handle, text, true)?;

    // From here on the original comes back whatever happens.
    let _restore = ClipboardRestore {
        app: app_handle,
        saved: Some(saved),
        written: text.to_string(),
        delay: Duration::from_millis(paste_delay_ms.max(CLIPBOARD_RESTORE_DELAY_MS)),
    };

    std::thread::sleep(Duration::from_millis(paste_delay_ms));

    // Send paste key combo
    #[cfg(target_os = "linux")]
    let key_combo_sent = try_send_key_combo_linux(app_handle, &paste_method)?;

    #[cfg(not(target_os = "linux"))]
    let key_combo_sent = false;

    // Fall back to enigo if no native tool handled it
    if !key_combo_sent {
        with_enigo_on_main(app_handle, move |enigo| match paste_method {
            PasteMethod::CtrlV => input::send_paste_ctrl_v(enigo),
            PasteMethod::CtrlShiftV => input::send_paste_ctrl_shift_v(enigo),
            PasteMethod::ShiftInsert => input::send_paste_shift_insert(enigo),
            _ => Err("Invalid paste method for clipboard paste".into()),
        })?;
    }
    on_inserted(true);

    Ok(())
}

/// Attempts to send a key combination using Linux-native tools.
/// Returns `Ok(true)` if a native tool handled it, `Ok(false)` to fall back to enigo.
#[cfg(target_os = "linux")]
fn try_send_key_combo_linux(
    app_handle: &AppHandle,
    paste_method: &PasteMethod,
) -> Result<bool, String> {
    if is_wayland() {
        // Wayland: prefer wtype (but not on KDE), then the RemoteDesktop
        // portal (no extra tools needed), then dotool, then ydotool.
        // Note: wtype doesn't work on KDE (no zwp_virtual_keyboard_manager_v1 support)
        if !is_kde_wayland() && is_wtype_available() {
            info!("Using wtype for key combo");
            send_key_combo_via_wtype(paste_method)?;
            return Ok(true);
        }
        if crate::portal_input::is_supported() {
            match crate::portal_input::send_paste(app_handle, paste_method) {
                Ok(()) => {
                    info!("Sent key combo through the remote desktop portal");
                    return Ok(true);
                }
                Err(e) => warn!("Remote desktop portal key combo failed: {e}"),
            }
        }
        if is_dotool_available() {
            info!("Using dotool for key combo");
            send_key_combo_via_dotool(paste_method)?;
            return Ok(true);
        }
        if is_ydotool_available() {
            info!("Using ydotool for key combo");
            send_key_combo_via_ydotool(paste_method)?;
            return Ok(true);
        }
    } else {
        // X11: prefer xdotool, then ydotool
        if is_xdotool_available() {
            info!("Using xdotool for key combo");
            send_key_combo_via_xdotool(paste_method)?;
            return Ok(true);
        }
        if is_ydotool_available() {
            info!("Using ydotool for key combo");
            send_key_combo_via_ydotool(paste_method)?;
            return Ok(true);
        }
    }

    Ok(false)
}

/// Attempts to type text directly using Linux-native tools.
/// Returns `Ok(true)` if a native tool handled it, `Ok(false)` to fall back to enigo.
#[cfg(target_os = "linux")]
fn try_direct_typing_linux(text: &str, preferred_tool: TypingTool) -> Result<bool, String> {
    // If user specified a tool, try only that one
    if preferred_tool != TypingTool::Auto {
        return match preferred_tool {
            TypingTool::Wtype if is_wtype_available() => {
                info!("Using user-specified wtype");
                type_text_via_wtype(text)?;
                Ok(true)
            }
            TypingTool::Kwtype if is_kwtype_available() => {
                info!("Using user-specified kwtype");
                type_text_via_kwtype(text)?;
                Ok(true)
            }
            TypingTool::Dotool if is_dotool_available() => {
                info!("Using user-specified dotool");
                type_text_via_dotool(text)?;
                Ok(true)
            }
            TypingTool::Ydotool if is_ydotool_available() => {
                info!("Using user-specified ydotool");
                type_text_via_ydotool(text)?;
                Ok(true)
            }
            TypingTool::Xdotool if is_xdotool_available() => {
                info!("Using user-specified xdotool");
                type_text_via_xdotool(text)?;
                Ok(true)
            }
            _ => Err(format!(
                "Typing tool {:?} is not available on this system",
                preferred_tool
            )),
        };
    }

    // Auto mode - existing fallback chain
    if is_wayland() {
        // KDE Wayland: prefer kwtype (uses KDE Fake Input protocol, supports umlauts)
        if is_kde_wayland() && is_kwtype_available() {
            info!("Using kwtype for direct text input on KDE Wayland");
            type_text_via_kwtype(text)?;
            return Ok(true);
        }
        // Wayland: prefer wtype, then dotool, then ydotool
        // Note: wtype doesn't work on KDE (no zwp_virtual_keyboard_manager_v1 support)
        if !is_kde_wayland() && is_wtype_available() {
            info!("Using wtype for direct text input");
            type_text_via_wtype(text)?;
            return Ok(true);
        }
        if is_dotool_available() {
            info!("Using dotool for direct text input");
            type_text_via_dotool(text)?;
            return Ok(true);
        }
        if is_ydotool_available() {
            info!("Using ydotool for direct text input");
            type_text_via_ydotool(text)?;
            return Ok(true);
        }
    } else {
        // X11: prefer xdotool, then ydotool
        if is_xdotool_available() {
            info!("Using xdotool for direct text input");
            type_text_via_xdotool(text)?;
            return Ok(true);
        }
        if is_ydotool_available() {
            info!("Using ydotool for direct text input");
            type_text_via_ydotool(text)?;
            return Ok(true);
        }
    }

    Ok(false)
}

/// Returns the list of available typing tools on this system.
/// Always includes "auto" as the first entry.
#[cfg(target_os = "linux")]
pub fn get_available_typing_tools() -> Vec<String> {
    let mut tools = vec!["auto".to_string()];
    if is_wtype_available() {
        tools.push("wtype".to_string());
    }
    if is_kwtype_available() {
        tools.push("kwtype".to_string());
    }
    if is_dotool_available() {
        tools.push("dotool".to_string());
    }
    if is_ydotool_available() {
        tools.push("ydotool".to_string());
    }
    if is_xdotool_available() {
        tools.push("xdotool".to_string());
    }
    tools
}

/// Whether an executable of this name is on `PATH`. (`which` itself is not
/// installed everywhere, e.g. on a minimal Arch or Fedora.)
#[cfg(target_os = "linux")]
fn has_command(name: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            dir.join(name)
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}

/// Check if wtype is available (Wayland text input tool)
#[cfg(target_os = "linux")]
fn is_wtype_available() -> bool {
    has_command("wtype")
}

/// Check if dotool is available (another Wayland text input tool)
#[cfg(target_os = "linux")]
fn is_dotool_available() -> bool {
    has_command("dotool")
}

/// Check if ydotool is available (uinput-based, works on both Wayland and X11)
#[cfg(target_os = "linux")]
fn is_ydotool_available() -> bool {
    let installed = has_command("ydotool");
    // ydotool 1.x does nothing without its daemon; a bare binary used to win
    // the fallback chain and then fail every paste.
    installed && ydotool_daemon_socket_exists()
}

#[cfg(target_os = "linux")]
fn ydotool_daemon_socket_exists() -> bool {
    let mut candidates = vec![std::path::PathBuf::from("/tmp/.ydotool_socket")];
    if let Some(socket) = std::env::var_os("YDOTOOL_SOCKET") {
        candidates.insert(0, socket.into());
    }
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        candidates.push(std::path::Path::new(&runtime).join(".ydotool_socket"));
    }
    candidates.iter().any(|p| p.exists())
}

#[cfg(target_os = "linux")]
fn is_xdotool_available() -> bool {
    has_command("xdotool")
}

/// Check if kwtype is available (KDE Wayland virtual keyboard input tool)
#[cfg(target_os = "linux")]
fn is_kwtype_available() -> bool {
    has_command("kwtype")
}

/// Check if wl-copy is available (Wayland clipboard tool)
#[cfg(target_os = "linux")]
fn is_wl_copy_available() -> bool {
    has_command("wl-copy")
}

/// Type text directly via wtype on Wayland.
#[cfg(target_os = "linux")]
fn type_text_via_wtype(text: &str) -> Result<(), String> {
    let output = Command::new("wtype")
        .arg("--") // Protect against text starting with -
        .arg(text)
        .output()
        .map_err(|e| format!("Failed to execute wtype: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("wtype failed: {}", stderr));
    }

    Ok(())
}

/// Type text directly via xdotool on X11.
#[cfg(target_os = "linux")]
fn type_text_via_xdotool(text: &str) -> Result<(), String> {
    let output = Command::new("xdotool")
        .arg("type")
        .arg("--clearmodifiers")
        .arg("--")
        .arg(text)
        .output()
        .map_err(|e| format!("Failed to execute xdotool: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("xdotool failed: {}", stderr));
    }

    Ok(())
}

/// Type text directly via dotool (works on both Wayland and X11 via uinput).
#[cfg(target_os = "linux")]
fn type_text_via_dotool(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = Command::new("dotool")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn dotool: {}", e))?;

    if let Some(mut stdin) = child.stdin.take() {
        // dotool uses "type <text>" command
        writeln!(stdin, "type {}", text)
            .map_err(|e| format!("Failed to write to dotool stdin: {}", e))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed to wait for dotool: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("dotool failed: {}", stderr));
    }

    Ok(())
}

/// Type text directly via ydotool (uinput-based, requires ydotoold daemon).
#[cfg(target_os = "linux")]
fn type_text_via_ydotool(text: &str) -> Result<(), String> {
    let output = Command::new("ydotool")
        .arg("type")
        .arg("--")
        .arg(text)
        .output()
        .map_err(|e| format!("Failed to execute ydotool: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ydotool failed: {}", stderr));
    }

    Ok(())
}

/// Type text directly via kwtype (KDE Wayland virtual keyboard, uses KDE Fake Input protocol).
#[cfg(target_os = "linux")]
fn type_text_via_kwtype(text: &str) -> Result<(), String> {
    let output = Command::new("kwtype")
        .arg("--")
        .arg(text)
        .output()
        .map_err(|e| format!("Failed to execute kwtype: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("kwtype failed: {}", stderr));
    }

    Ok(())
}

/// Write text to clipboard via wl-copy (Wayland clipboard tool).
/// Uses Stdio::null() to avoid blocking on repeated calls — wl-copy forks a
/// daemon that inherits piped fds, causing read_to_end to hang indefinitely.
#[cfg(target_os = "linux")]
fn write_clipboard_via_wl_copy(text: &str, transient: bool) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;
    use std::sync::OnceLock;

    // Older versions lack the flag that keeps text out of clipboard histories.
    static HAS_SENSITIVE: OnceLock<bool> = OnceLock::new();
    let hide = transient
        && *HAS_SENSITIVE.get_or_init(|| {
            Command::new("wl-copy")
                .arg("--help")
                .output()
                .is_ok_and(|o| {
                    [o.stdout, o.stderr]
                        .iter()
                        .any(|s| String::from_utf8_lossy(s).contains("--sensitive"))
                })
        });

    // Through stdin: wl-copy stays alive to serve the clipboard, and its
    // arguments would show the text to every process listing meanwhile.
    let mut command = Command::new("wl-copy");
    command.args(["--type", "text/plain"]);
    if hide {
        command.arg("--sensitive");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to execute wl-copy: {}", e))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("Failed to pass the text to wl-copy: {}", e))?;
    }
    let status = child
        .wait()
        .map_err(|e| format!("Failed to wait for wl-copy: {}", e))?;

    if !status.success() {
        return Err("wl-copy failed".into());
    }

    Ok(())
}

/// Send a key combination (e.g., Ctrl+V) via wtype on Wayland.
#[cfg(target_os = "linux")]
fn send_key_combo_via_wtype(paste_method: &PasteMethod) -> Result<(), String> {
    let args: Vec<&str> = match paste_method {
        PasteMethod::CtrlV => vec!["-M", "ctrl", "-k", "v"],
        PasteMethod::ShiftInsert => vec!["-M", "shift", "-k", "Insert"],
        PasteMethod::CtrlShiftV => vec!["-M", "ctrl", "-M", "shift", "-k", "v"],
        _ => return Err("Unsupported paste method".into()),
    };

    let output = Command::new("wtype")
        .args(&args)
        .output()
        .map_err(|e| format!("Failed to execute wtype: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("wtype failed: {}", stderr));
    }

    Ok(())
}

/// Send a key combination (e.g., Ctrl+V) via dotool.
#[cfg(target_os = "linux")]
fn send_key_combo_via_dotool(paste_method: &PasteMethod) -> Result<(), String> {
    let command;
    match paste_method {
        PasteMethod::CtrlV => command = "echo key ctrl+v | dotool",
        PasteMethod::ShiftInsert => command = "echo key shift+insert | dotool",
        PasteMethod::CtrlShiftV => command = "echo key ctrl+shift+v | dotool",
        _ => return Err("Unsupported paste method".into()),
    }
    use std::process::Stdio;
    let status = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Failed to execute dotool: {}", e))?;
    if !status.success() {
        return Err("dotool failed".into());
    }

    Ok(())
}

/// Send a key combination (e.g., Ctrl+V) via ydotool (requires ydotoold daemon).
#[cfg(target_os = "linux")]
fn send_key_combo_via_ydotool(paste_method: &PasteMethod) -> Result<(), String> {
    // ydotool uses Linux input event keycodes with format <keycode>:<pressed>
    // where pressed is 1 for down, 0 for up. Keycodes: ctrl=29, shift=42, v=47, insert=110
    let args: Vec<&str> = match paste_method {
        PasteMethod::CtrlV => vec!["key", "29:1", "47:1", "47:0", "29:0"],
        PasteMethod::ShiftInsert => vec!["key", "42:1", "110:1", "110:0", "42:0"],
        PasteMethod::CtrlShiftV => vec!["key", "29:1", "42:1", "47:1", "47:0", "42:0", "29:0"],
        _ => return Err("Unsupported paste method".into()),
    };

    let output = Command::new("ydotool")
        .args(&args)
        .output()
        .map_err(|e| format!("Failed to execute ydotool: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ydotool failed: {}", stderr));
    }

    Ok(())
}

/// Send a key combination (e.g., Ctrl+V) via xdotool on X11.
#[cfg(target_os = "linux")]
fn send_key_combo_via_xdotool(paste_method: &PasteMethod) -> Result<(), String> {
    let key_combo = match paste_method {
        PasteMethod::CtrlV => "ctrl+v",
        PasteMethod::CtrlShiftV => "ctrl+shift+v",
        PasteMethod::ShiftInsert => "shift+Insert",
        _ => return Err("Unsupported paste method".into()),
    };

    let output = Command::new("xdotool")
        .arg("key")
        .arg("--clearmodifiers")
        .arg(key_combo)
        .output()
        .map_err(|e| format!("Failed to execute xdotool: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("xdotool failed: {}", stderr));
    }

    Ok(())
}

/// Pastes text by invoking an external script.
/// The script receives the text to paste as a single argument. It is killed
/// after [`EXTERNAL_SCRIPT_TIMEOUT`]: a script that hangs (waiting on input, a
/// stuck tool) used to block the paste — and the main thread — forever.
fn paste_via_external_script(text: &str, script_path: &str) -> Result<(), String> {
    use std::io::Read;
    use std::process::Stdio;

    info!("Pasting via external script: {}", script_path);

    let mut child = Command::new(script_path)
        .arg(text)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to execute external script '{}': {}", script_path, e))?;

    // Drain the pipes on their own threads so a chatty script cannot block on
    // a full pipe while we wait for it to exit.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut buf);
            }
            buf
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );

    let deadline = std::time::Instant::now() + EXTERNAL_SCRIPT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "External script '{}' did not finish within {}s and was stopped",
                    script_path,
                    EXTERNAL_SCRIPT_TIMEOUT.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                return Err(format!(
                    "Failed to wait for external script '{}': {}",
                    script_path, e
                ));
            }
        }
    };

    if !status.success() {
        let stdout = stdout.join().unwrap_or_default();
        let stderr = stderr.join().unwrap_or_default();
        return Err(format!(
            "External script '{}' failed with exit code {:?}. stderr: {}, stdout: {}",
            script_path,
            status.code(),
            stderr.trim(),
            stdout.trim()
        ));
    }

    Ok(())
}

/// Types text directly by simulating individual key presses.
fn paste_direct(
    app_handle: &AppHandle,
    text: &str,
    #[cfg(target_os = "linux")] typing_tool: TypingTool,
    on_inserted: &dyn Fn(bool),
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if try_direct_typing_linux(text, typing_tool)? {
            on_inserted(false);
            return Ok(());
        }
        // No typing tool on Wayland: enigo would only reach XWayland windows.
        // Paste through the clipboard instead; the chord goes through the
        // RemoteDesktop portal and the user's clipboard is restored after.
        if is_wayland() && typing_tool == TypingTool::Auto {
            info!("No Wayland typing tool; inserting via clipboard + portal paste");
            let delay = get_settings(app_handle).paste_delay_ms;
            // Ctrl+V is not "paste" in a terminal.
            let window = crate::kwin::active_window_class();
            let in_terminal = window.as_deref().is_some_and(crate::kwin::is_terminal);
            debug!("Pasting into {window:?} (terminal: {in_terminal})");
            let method = if in_terminal {
                PasteMethod::CtrlShiftV
            } else {
                PasteMethod::CtrlV
            };
            return paste_via_clipboard(text, app_handle, method, delay, on_inserted);
        }
        info!("Falling back to enigo for direct text input");
    }

    let text = text.to_string();
    with_enigo_on_main(app_handle, move |enigo| {
        input::paste_text_direct(enigo, &text)
    })?;
    on_inserted(false);
    Ok(())
}

fn send_return_key(enigo: &mut Enigo, key_type: AutoSubmitKey) -> Result<(), String> {
    match key_type {
        AutoSubmitKey::Enter => {
            enigo
                .key(Key::Return, Direction::Press)
                .map_err(|e| format!("Failed to press Return key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Release)
                .map_err(|e| format!("Failed to release Return key: {}", e))?;
        }
        AutoSubmitKey::CtrlEnter => {
            enigo
                .key(Key::Control, Direction::Press)
                .map_err(|e| format!("Failed to press Control key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Press)
                .map_err(|e| format!("Failed to press Return key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Release)
                .map_err(|e| format!("Failed to release Return key: {}", e))?;
            enigo
                .key(Key::Control, Direction::Release)
                .map_err(|e| format!("Failed to release Control key: {}", e))?;
        }
        AutoSubmitKey::CmdEnter => {
            enigo
                .key(Key::Meta, Direction::Press)
                .map_err(|e| format!("Failed to press Meta/Cmd key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Press)
                .map_err(|e| format!("Failed to press Return key: {}", e))?;
            enigo
                .key(Key::Return, Direction::Release)
                .map_err(|e| format!("Failed to release Return key: {}", e))?;
            enigo
                .key(Key::Meta, Direction::Release)
                .map_err(|e| format!("Failed to release Meta/Cmd key: {}", e))?;
        }
    }

    Ok(())
}

fn should_send_auto_submit(auto_submit: bool, paste_method: PasteMethod) -> bool {
    auto_submit && paste_method != PasteMethod::None
}

/// Insert `text` into the focused app using the configured paste method.
///
/// Call from a background thread, never the main thread: the waits around
/// the keystrokes (paste delay, clipboard restore, external script) run on the
/// calling thread, and only the keystrokes themselves are hopped onto the main
/// thread.
///
/// `on_inserted` runs as soon as the text was sent to the app. Returning can
/// take longer: a borrowed clipboard is only given back once the app had time
/// to read it. Not called for `None` and external scripts. It is told whether
/// the text went in as one paste, which one Ctrl+Z takes back; typed text may
/// need many.
pub fn paste(
    text: String,
    app_handle: AppHandle,
    on_inserted: impl Fn(bool),
) -> Result<(), String> {
    let settings = get_settings(&app_handle);
    let paste_method = settings.paste_method;
    let paste_delay_ms = settings.paste_delay_ms;

    // Append trailing space if setting is enabled
    let text = if settings.append_trailing_space {
        format!("{} ", text)
    } else {
        text
    };

    info!(
        "Using paste method: {:?}, delay: {}ms",
        paste_method, paste_delay_ms
    );

    // Perform the paste operation
    match paste_method {
        PasteMethod::None => {
            info!("PasteMethod::None selected - skipping paste action");
        }
        PasteMethod::Direct => {
            paste_direct(
                &app_handle,
                &text,
                #[cfg(target_os = "linux")]
                settings.typing_tool,
                &on_inserted,
            )?;
        }
        PasteMethod::CtrlV | PasteMethod::CtrlShiftV | PasteMethod::ShiftInsert => {
            paste_via_clipboard(
                &text,
                &app_handle,
                paste_method,
                paste_delay_ms,
                &on_inserted,
            )?
        }
        PasteMethod::ExternalScript => {
            let script_path = settings
                .external_script_path
                .as_ref()
                .filter(|p| !p.is_empty())
                .ok_or("External script path is not configured")?;
            paste_via_external_script(&text, script_path)?;
        }
    }

    if should_send_auto_submit(settings.auto_submit, paste_method) {
        std::thread::sleep(Duration::from_millis(50));
        let key = settings.auto_submit_key;
        #[cfg(target_os = "linux")]
        if try_send_submit_linux(&app_handle, key)? {
            return finish_paste(&app_handle, &text, settings.clipboard_handling);
        }
        with_enigo_on_main(&app_handle, move |enigo| send_return_key(enigo, key))?;
    }

    finish_paste(&app_handle, &text, settings.clipboard_handling)
}

/// After pasting, leave the text on the clipboard when the user wants it.
fn finish_paste(
    app_handle: &AppHandle,
    text: &str,
    handling: ClipboardHandling,
) -> Result<(), String> {
    if handling == ClipboardHandling::CopyToClipboard {
        write_clipboard_text(app_handle, text, false)?;
    }
    Ok(())
}

/// Press Ctrl+Z / Cmd+Z in the focused app.
pub fn send_undo(app_handle: &AppHandle) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if is_wayland() {
        return crate::portal_input::send_undo(app_handle);
    }
    with_enigo_on_main(app_handle, input::send_undo)
}

/// Press Ctrl+C / Cmd+C in the focused app.
fn send_copy(app_handle: &AppHandle) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if try_send_copy_linux(app_handle)? {
        return Ok(());
    }
    with_enigo_on_main(app_handle, input::send_copy)
}

/// The same order of tools as [`try_send_key_combo_linux`].
#[cfg(target_os = "linux")]
fn try_send_copy_linux(app_handle: &AppHandle) -> Result<bool, String> {
    let run = |program: &str, args: &[&str]| -> Result<bool, String> {
        let status = Command::new(program)
            .args(args)
            .status()
            .map_err(|e| format!("Failed to execute {program}: {e}"))?;
        if status.success() {
            Ok(true)
        } else {
            Err(format!("{program} could not send Ctrl+C"))
        }
    };
    const YDOTOOL: &[&str] = &["key", "29:1", "46:1", "46:0", "29:0"];
    if is_wayland() {
        if !is_kde_wayland() && is_wtype_available() {
            return run("wtype", &["-M", "ctrl", "-k", "c"]);
        }
        match crate::portal_input::send_copy(app_handle) {
            Ok(()) => return Ok(true),
            Err(e) => warn!("Remote desktop portal copy failed: {e}"),
        }
        if is_dotool_available() {
            return run("sh", &["-c", "echo key ctrl+c | dotool"]);
        }
    } else if is_xdotool_available() {
        return run("xdotool", &["key", "--clearmodifiers", "ctrl+c"]);
    }
    if is_ydotool_available() {
        return run("ydotool", YDOTOOL);
    }
    Ok(false)
}

/// Longest an app may take to answer Ctrl+C.
const COPY_TIMEOUT: Duration = Duration::from_millis(700);
const COPY_POLL: Duration = Duration::from_millis(15);

/// Tells when the focused app has put its selection on the clipboard. The text
/// alone does not: it may be the same as what was there.
struct CopyWatch {
    #[cfg(not(target_os = "linux"))]
    before: u32,
}

/// Linux has no counter, so this stands on the clipboard until the copy comes.
#[cfg(target_os = "linux")]
const COPY_MARK: &str = "\u{2060}\u{200b}\u{2060}";

impl CopyWatch {
    #[cfg(target_os = "linux")]
    fn start(app: &AppHandle) -> Result<Self, String> {
        write_clipboard_text(app, COPY_MARK, true)?;
        Ok(Self {})
    }

    #[cfg(target_os = "linux")]
    fn arrived(&self, app: &AppHandle) -> bool {
        app.clipboard()
            .read_text()
            .is_ok_and(|text| text != COPY_MARK)
    }

    #[cfg(not(target_os = "linux"))]
    fn start(_app: &AppHandle) -> Result<Self, String> {
        Ok(Self {
            before: Self::count(),
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn arrived(&self, _app: &AppHandle) -> bool {
        Self::count() != self.before
    }

    #[cfg(target_os = "macos")]
    fn count() -> u32 {
        use objc2::rc::Retained;
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        // SAFETY: NSPasteboard's change count may be read from any thread.
        unsafe {
            let board: Option<Retained<AnyObject>> =
                msg_send![class!(NSPasteboard), generalPasteboard];
            let count: isize = board.map_or(0, |board| msg_send![&*board, changeCount]);
            count as u32
        }
    }

    #[cfg(target_os = "windows")]
    fn count() -> u32 {
        // SAFETY: no preconditions.
        unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
    }
}

/// What came of [`replace_selection`].
#[derive(Debug, PartialEq)]
pub enum Replaced {
    NothingSelected,
    /// The selected text needed no change.
    Unchanged,
    Done(String),
}

/// Copy the selected text of the focused app, `change` it and paste it back in
/// its place. The clipboard is as before afterwards. Blocks; `on_inserted` runs
/// as soon as the new text is in.
pub fn replace_selection(
    app: &AppHandle,
    change: impl FnOnce(&str) -> Option<String>,
    on_inserted: impl Fn(&str),
) -> Result<Replaced, String> {
    let paste_delay = Duration::from_millis(get_settings(app).paste_delay_ms);
    let mut restore = ClipboardRestore {
        app,
        saved: Some(SavedClipboard::capture(app)),
        written: String::new(),
        delay: Duration::ZERO,
    };
    let watch = CopyWatch::start(app)?;
    #[cfg(target_os = "linux")]
    {
        restore.written = COPY_MARK.to_string();
    }
    send_copy(app)?;
    let started = std::time::Instant::now();
    while !watch.arrived(app) {
        if started.elapsed() > COPY_TIMEOUT {
            // Nothing was put on the clipboard but, on Linux, the mark.
            #[cfg(not(target_os = "linux"))]
            restore.saved.take();
            return Ok(Replaced::NothingSelected);
        }
        std::thread::sleep(COPY_POLL);
    }
    let selected = app.clipboard().read_text().unwrap_or_default();
    restore.written = selected.clone();
    if selected.trim().is_empty() {
        return Ok(Replaced::NothingSelected);
    }
    let Some(text) = change(&selected) else {
        return Ok(Replaced::Unchanged);
    };

    write_clipboard_text(app, &text, true)?;
    restore.written = text.clone();
    restore.delay = paste_delay.max(Duration::from_millis(CLIPBOARD_RESTORE_DELAY_MS));
    std::thread::sleep(paste_delay);
    #[cfg(target_os = "linux")]
    let sent = try_send_key_combo_linux(app, &PasteMethod::CtrlV)?;
    #[cfg(not(target_os = "linux"))]
    let sent = false;
    if !sent {
        with_enigo_on_main(app, input::send_paste_ctrl_v)?;
    }
    on_inserted(&text);
    Ok(Replaced::Done(text))
}

/// Leave `text` on the clipboard, for a dictation that could not be inserted.
pub fn keep_on_clipboard(app_handle: &AppHandle, text: &str) -> bool {
    write_clipboard_text(app_handle, text, false).is_ok()
}

/// Press the auto-submit key on Wayland, where enigo only reaches X11 apps.
/// `Ok(false)` means nothing here could send it.
#[cfg(target_os = "linux")]
fn try_send_submit_linux(app_handle: &AppHandle, key: AutoSubmitKey) -> Result<bool, String> {
    if !is_wayland() {
        return Ok(false);
    }
    if !is_kde_wayland() && is_wtype_available() {
        let args: &[&str] = match key {
            AutoSubmitKey::Enter => &["-k", "Return"],
            AutoSubmitKey::CtrlEnter => &["-M", "ctrl", "-k", "Return"],
            AutoSubmitKey::CmdEnter => &["-M", "logo", "-k", "Return"],
        };
        let status = Command::new("wtype")
            .args(args)
            .status()
            .map_err(|e| format!("Failed to execute wtype: {}", e))?;
        if status.success() {
            return Ok(true);
        }
        warn!("wtype could not send the auto-submit key");
    }
    match crate::portal_input::send_submit(app_handle, key) {
        Ok(()) => Ok(true),
        Err(e) => {
            warn!("Remote desktop portal auto-submit failed: {e}");
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_submit_requires_setting_enabled() {
        assert!(!should_send_auto_submit(false, PasteMethod::CtrlV));
        assert!(!should_send_auto_submit(false, PasteMethod::Direct));
    }

    #[test]
    fn auto_submit_skips_none_paste_method() {
        assert!(!should_send_auto_submit(true, PasteMethod::None));
    }

    #[test]
    fn auto_submit_runs_for_active_paste_methods() {
        assert!(should_send_auto_submit(true, PasteMethod::CtrlV));
        assert!(should_send_auto_submit(true, PasteMethod::Direct));
        assert!(should_send_auto_submit(true, PasteMethod::CtrlShiftV));
        assert!(should_send_auto_submit(true, PasteMethod::ShiftInsert));
    }
}
