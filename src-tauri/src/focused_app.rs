//! The app that has the keyboard focus: where a dictation is about to land.

use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

/// How long to wait for another app to get the focus.
const FOCUS_TIMEOUT: Duration = Duration::from_millis(800);
const FOCUS_POLL: Duration = Duration::from_millis(60);

/// An app as the desktop knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusedApp {
    /// App id, bundle id or executable name, for comparing.
    pub id: String,
    /// What to call it on screen.
    pub name: String,
}

/// macOS and Windows terminals; Linux ones are listed in `kwin`.
#[cfg(not(target_os = "linux"))]
const TERMINALS: &[&str] = &[
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "com.mitchellh.ghostty",
    "dev.warp.warp-stable",
    "io.alacritty",
    "net.kovidgoyal.kitty",
    "com.github.wez.wezterm",
    "windowsterminal",
    "cmd",
    "powershell",
    "pwsh",
    "alacritty",
    "wezterm-gui",
    "warp",
];

impl FocusedApp {
    /// Ctrl+Z is "undo" everywhere except here, where it suspends a program.
    pub fn is_terminal(&self) -> bool {
        #[cfg(target_os = "linux")]
        return crate::kwin::is_terminal(&self.id);
        #[cfg(not(target_os = "linux"))]
        return TERMINALS.contains(&self.id.to_lowercase().as_str());
    }
}

/// `None` when the desktop does not tell (Linux outside KDE).
#[cfg(target_os = "linux")]
pub fn current() -> Option<FocusedApp> {
    let id = crate::kwin::active_window_class().filter(|id| !id.trim().is_empty())?;
    let name = desktop_name(&id).unwrap_or_else(|| readable_name(&id));
    Some(FocusedApp { id, name })
}

/// The localized name from the app's `.desktop` file.
#[cfg(target_os = "linux")]
fn desktop_name(id: &str) -> Option<String> {
    use gtk::gio;
    use gtk::prelude::AppInfoExt;
    [id.to_string(), id.to_lowercase()]
        .iter()
        .find_map(|id| gio::DesktopAppInfo::new(&format!("{id}.desktop")))
        .map(|info| info.display_name().to_string())
        .filter(|name| !name.is_empty())
}

#[cfg(target_os = "macos")]
pub fn current() -> Option<FocusedApp> {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;

    // Both calls are documented as safe from any thread.
    unsafe {
        let workspace: Option<Retained<AnyObject>> =
            msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: Option<Retained<AnyObject>> = msg_send![&*workspace?, frontmostApplication];
        let app = app?;
        let name: Option<Retained<NSString>> = msg_send![&*app, localizedName];
        let id: Option<Retained<NSString>> = msg_send![&*app, bundleIdentifier];
        let name = name?.to_string();
        Some(FocusedApp {
            id: id.map_or_else(|| name.clone(), |id| id.to_string()),
            name,
        })
    }
}

#[cfg(target_os = "windows")]
pub fn current() -> Option<FocusedApp> {
    let id = crate::audio_toolkit::audio::foreground_exe_stem()?;
    let name = readable_name(&id);
    Some(FocusedApp { id, name })
}

/// Hide the main window and wait until the app behind it has the focus.
pub fn return_focus(app: &AppHandle) {
    let own = current();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = handle.get_webview_window("main") {
            let _ = window.hide();
        }
        // Without a window the app would still be the active one.
        #[cfg(target_os = "macos")]
        let _ = handle.hide();
    });
    let started = Instant::now();
    while started.elapsed() < FOCUS_TIMEOUT {
        std::thread::sleep(FOCUS_POLL);
        if own.is_some() && current().map(|a| a.id) != own.as_ref().map(|a| a.id.clone()) {
            break;
        }
    }
    // Hiding the app also hid the overlay; this brings it back without taking
    // the focus. The main window stays closed.
    #[cfg(target_os = "macos")]
    let _ = app.run_on_main_thread(|| {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        // SAFETY: standard NSApplication calls on the main thread.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, unhideWithoutActivation];
        }
    });
    // The app needs a moment to put the focus back into its text field.
    std::thread::sleep(FOCUS_POLL);
}

/// "org.kde.kate" → "Kate", "google-chrome" → "Google Chrome".
#[cfg(any(not(target_os = "macos"), test))]
fn readable_name(id: &str) -> String {
    id.rsplit('.')
        .next()
        .unwrap_or(id)
        .split(['-', '_', ' '])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_become_readable_names() {
        assert_eq!(readable_name("org.kde.kate"), "Kate");
        assert_eq!(readable_name("google-chrome"), "Google Chrome");
        assert_eq!(readable_name("code"), "Code");
    }
}
