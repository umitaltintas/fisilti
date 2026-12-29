//! KDE-specific window handling.
//!
//! Asks KWin which window is active. Wayland hides other apps' windows from a
//! client, but KWin runs small scripts for D-Bus callers and lets them call
//! back, which needs no permission.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Duration;

const REPORT_PATH: &str = "/com/umitaltintas/fisilti/ActiveWindow";
const REPORT_INTERFACE: &str = "com.umitaltintas.fisilti.ActiveWindow";
/// It normally answers within a few milliseconds; pasting waits for this.
const TIMEOUT: Duration = Duration::from_millis(500);

/// Window classes / app ids of terminal emulators.
const TERMINALS: &[&str] = &[
    "alacritty",
    "blackbox",
    "com.mitchellh.ghostty",
    "com.raggesilver.blackbox",
    "cool-retro-term",
    "deepin-terminal",
    "foot",
    "footclient",
    "ghostty",
    "gnome-terminal",
    "gnome-terminal-server",
    "guake",
    "io.elementary.terminal",
    "kitty",
    "konsole",
    "lxterminal",
    "mate-terminal",
    "org.codeberg.dnkl.foot",
    "org.gnome.console",
    "org.gnome.ptyxis",
    "org.gnome.terminal",
    "org.kde.konsole",
    "org.kde.yakuake",
    "org.wezfurlong.wezterm",
    "ptyxis",
    "qterminal",
    "rio",
    "terminator",
    "tilix",
    "com.gexperts.tilix",
    "dev.warp.warp",
    "wezterm",
    "xfce4-terminal",
    "yakuake",
];

struct Reporter(mpsc::Sender<String>);

#[zbus::interface(name = "com.umitaltintas.fisilti.ActiveWindow")]
impl Reporter {
    fn report(&self, class: String) {
        let _ = self.0.send(class);
    }
}

/// Drop the GNOME-style header bar tao draws on Wayland, so KWin decorates the
/// window like any other (theme, buttons, title bar actions). Call it on the
/// main thread before the window is first shown.
pub fn use_kwin_titlebar(window: &tauri::WebviewWindow) {
    use gtk::prelude::GtkWindowExt;
    if let Ok(gtk_window) = window.gtk_window() {
        gtk_window.set_titlebar(gtk::Widget::NONE);
    }
}

/// Whether a window class belongs to a terminal emulator.
pub fn is_terminal(class: &str) -> bool {
    let class = class.trim().to_lowercase();
    TERMINALS.contains(&class.as_str())
}

/// Class (app id) of the focused window, or `None` outside KDE or when KWin
/// does not answer.
pub fn active_window_class() -> Option<String> {
    if !crate::utils::is_kde_plasma() {
        return None;
    }
    match query() {
        Ok(class) => Some(class),
        Err(e) => {
            log::debug!("kwin: could not read the active window: {e}");
            None
        }
    }
}

/// Deletes the script file however the query ends.
struct ScriptFile(PathBuf);

impl Drop for ScriptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn query() -> Result<String, Box<dyn std::error::Error>> {
    static SERIAL: AtomicU32 = AtomicU32::new(0);

    let (tx, rx) = mpsc::channel();
    let conn = zbus::blocking::connection::Builder::session()?
        .serve_at(REPORT_PATH, Reporter(tx))?
        .method_timeout(TIMEOUT)
        .build()?;
    let me = conn.unique_name().ok_or("no unique bus name")?.to_string();

    let name = format!(
        "fisilti-active-window-{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    );
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let file = ScriptFile(dir.join(format!("{name}.js")));
    std::fs::write(
        &file.0,
        format!(
            "var w = workspace.activeWindow || workspace.activeClient;\n\
             callDBus(\"{me}\", \"{REPORT_PATH}\", \"{REPORT_INTERFACE}\", \"Report\", \
             w ? String(w.resourceClass) : \"\");\n"
        ),
    )?;

    let scripting = |method: &str, path: &str, interface: &str, args: &[&str]| {
        let dest = Some("org.kde.KWin");
        match args {
            [] => conn.call_method(dest, path, Some(interface), method, &()),
            [a] => conn.call_method(dest, path, Some(interface), method, &(a,)),
            [a, b, ..] => conn.call_method(dest, path, Some(interface), method, &(a, b)),
        }
    };
    let script_path = file.0.to_string_lossy();
    let id: i32 = scripting(
        "loadScript",
        "/Scripting",
        "org.kde.kwin.Scripting",
        &[&script_path, &name],
    )?
    .body()
    .deserialize()?;
    let object = format!("/Scripting/Script{id}");
    let ran = scripting("run", &object, "org.kde.kwin.Script", &[]);
    let class = rx.recv_timeout(TIMEOUT);
    let _ = scripting(
        "unloadScript",
        "/Scripting",
        "org.kde.kwin.Scripting",
        &[&name],
    );
    ran?;
    Ok(class?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_are_recognised_whatever_the_case() {
        assert!(is_terminal("com.mitchellh.ghostty"));
        assert!(is_terminal("org.kde.konsole"));
        assert!(is_terminal("Alacritty"));
        assert!(!is_terminal("org.kde.kate"));
        assert!(!is_terminal("code"));
        assert!(!is_terminal(""));
    }
}
