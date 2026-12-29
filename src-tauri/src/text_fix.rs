//! Corrects the selected text of any app: missing Turkish letters, slips of
//! the fingers, the user's terms. Everything happens on this machine, with the
//! engine of the Android keyboard (`engine/typing`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fisilti_typing::{Corrected, Data, Keyboard, Tuning};
use log::{info, warn};
use tauri::{AppHandle, Manager};

use crate::clipboard::{replace_selection, Replaced};
use crate::focused_app::{self, FocusedApp};
use crate::managers::audio::AudioRecordingManager;
use crate::overlay::{show_overlay_result, OverlayUpdate};

/// What Turkish and English words are and how they follow each other.
static WORDS: &[u8] = include_bytes!("../../engine/typing/data/typing.bin");

/// More than this is a document, not something just typed.
const MOST_LETTERS: usize = 60_000;

const RESULT_VISIBLE: Duration = Duration::from_millis(2600);
const HINT_VISIBLE: Duration = Duration::from_millis(2600);
/// Longest to wait for the keys of the shortcut to be let go.
#[cfg(not(target_os = "linux"))]
const RELEASE_TIMEOUT: Duration = Duration::from_millis(1500);

/// Editors that copy the whole line when nothing is selected.
const COPY_THE_LINE: &[&str] = &[
    "code",
    "vscode",
    "vscodium",
    "cursor",
    "windsurf",
    "zed",
    "sublime",
    "jetbrains",
    "intellij",
    "android-studio",
];

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Correct `text`. Loading the words takes some 20 ms, so they are not kept.
fn corrected(text: &str, terms: &[String]) -> Result<Corrected, String> {
    let data = Data::load(WORDS).ok_or("The word list cannot be read")?;
    let mut keyboard = Keyboard::new(data);
    keyboard.use_real_keys(Tuning::real_keys());
    keyboard.user.set_terms(terms.to_vec());
    Ok(keyboard.correct_text(text))
}

/// Whether an editor copied the line the cursor is in, for want of a selection.
fn is_line_without_selection(text: &str, app: Option<&FocusedApp>) -> bool {
    let one_line = text.ends_with('\n') && text.trim_end_matches(['\r', '\n']).lines().count() <= 1;
    one_line
        && app.is_some_and(|app| {
            let id = app.id.to_lowercase();
            COPY_THE_LINE.iter().any(|editor| id.contains(editor))
        })
}

/// Correct the selected text of the focused app in place, in the background.
pub fn fix_selection(app: &AppHandle) {
    let recording = app
        .try_state::<Arc<AudioRecordingManager>>()
        .is_some_and(|audio| audio.is_recording());
    if recording || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        struct Running;
        impl Drop for Running {
            fn drop(&mut self) {
                RUNNING.store(false, Ordering::SeqCst);
            }
        }
        let _running = Running;
        run(&app);
    });
}

fn run(app: &AppHandle) {
    let started = Instant::now();
    let target = focused_app::current();
    if target.as_ref().is_some_and(FocusedApp::is_terminal) {
        // Ctrl+C would stop the program in there, and its text cannot be
        // replaced anyway.
        return hint(app, "fix_terminal");
    }
    wait_for_release();

    let terms = crate::settings::get_settings(app).custom_words;
    let mut words = 0;
    let mut problem = None;
    let result = replace_selection(
        app,
        |text| {
            if is_line_without_selection(text, target.as_ref()) {
                problem = Some("fix_nothing_selected");
                return None;
            }
            if text.len() > MOST_LETTERS {
                problem = Some("fix_too_long");
                return None;
            }
            match corrected(text, &terms) {
                Ok(new) if new.text != text => {
                    words = new.changed;
                    Some(new.text)
                }
                Ok(_) => None,
                Err(e) => {
                    warn!("Correcting the selection failed: {e}");
                    problem = Some("fix_failed");
                    None
                }
            }
        },
        |_| {},
    );
    match result {
        Ok(Replaced::Done(text)) => {
            info!(
                "Corrected {words} words of a selection in {:?}",
                started.elapsed()
            );
            crate::actions::remember_insert(text, target.clone());
            let can_undo = target.is_some();
            done(app, words, target, can_undo);
        }
        Ok(Replaced::Unchanged) => match problem {
            Some(problem) => hint(app, problem),
            None => done(app, 0, None, false),
        },
        Ok(Replaced::NothingSelected) => hint(app, "fix_nothing_selected"),
        Err(e) => {
            warn!("Correcting the selection failed: {e}");
            hint(app, "fix_failed");
        }
    }
}

fn done(app: &AppHandle, words: usize, target: Option<FocusedApp>, can_undo: bool) {
    let update = OverlayUpdate {
        state: "done",
        app: target.map(|target| target.name),
        fixed: Some(words),
        can_undo,
        ..Default::default()
    };
    show_overlay_result(app, update, RESULT_VISIBLE);
}

fn hint(app: &AppHandle, stage: &'static str) {
    let update = OverlayUpdate {
        state: "error",
        stage: Some(stage),
        ..Default::default()
    };
    show_overlay_result(app, update, HINT_VISIBLE);
}

/// A held Shift or Option would make another shortcut of our Cmd+C.
#[cfg(not(target_os = "linux"))]
fn wait_for_release() {
    let started = Instant::now();
    while modifiers_held() && started.elapsed() < RELEASE_TIMEOUT {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Wayland does not say which keys are held; the desktop reports the release
/// of the shortcut, and the fingers leave the other keys right after.
#[cfg(target_os = "linux")]
fn wait_for_release() {
    std::thread::sleep(Duration::from_millis(150));
}

#[cfg(target_os = "macos")]
fn modifiers_held() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceFlagsState(state: i32) -> u64;
    }
    /// kCGEventSourceStateHIDSystemState: the keys themselves.
    const HID: i32 = 1;
    /// Shift, Control, Option, Command, fn.
    const MODIFIERS: u64 = 0x02_0000 | 0x04_0000 | 0x08_0000 | 0x10_0000 | 0x80_0000;
    // SAFETY: a plain query without preconditions.
    unsafe { CGEventSourceFlagsState(HID) & MODIFIERS != 0 }
}

#[cfg(target_os = "windows")]
fn modifiers_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    [VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT]
        .iter()
        // SAFETY: a plain query without preconditions.
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } < 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_terms_are_known() {
        let terms = ["Zemberek".to_string()];
        let new = corrected("zemberekin surumu cok hizli", &terms).unwrap();
        assert_eq!(new.text, "Zemberek'in sürümü çok hızlı");
        assert_eq!(new.changed, 4);
    }

    #[test]
    fn a_line_copied_without_a_selection_is_noticed() {
        let app = |id: &str| FocusedApp {
            id: id.into(),
            name: id.into(),
        };
        let code = app("com.microsoft.VSCode");
        assert!(is_line_without_selection("let a = 1;\n", Some(&code)));
        assert!(!is_line_without_selection("let a = 1;", Some(&code)));
        assert!(!is_line_without_selection("bir\niki\n", Some(&code)));
        assert!(!is_line_without_selection("bir\n", Some(&app("Notes"))));
        assert!(!is_line_without_selection("bir\n", None));
    }
}
