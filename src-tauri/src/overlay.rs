use crate::input;
use crate::settings;
use crate::settings::OverlayPosition;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_os = "linux"))]
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize};

#[cfg(not(target_os = "macos"))]
use log::debug;

#[cfg(not(target_os = "macos"))]
use tauri::WebviewWindowBuilder;

#[cfg(target_os = "macos")]
use tauri::WebviewUrl;

#[cfg(target_os = "macos")]
use tauri_nspanel::{tauri_panel, CollectionBehavior, PanelBuilder, PanelLevel};

#[cfg(target_os = "linux")]
use gtk_layer_shell::Edge;

#[cfg(target_os = "macos")]
tauri_panel! {
    panel!(RecordingOverlayPanel {
        config: {
            can_become_key_window: false,
            is_floating_panel: true
        }
    })
}

/// Size before the page has asked for the one it needs (see
/// [`resize_recording_overlay`]).
#[cfg(not(target_os = "linux"))]
const INITIAL_SIZE: (f64, f64) = (200.0, 64.0);
/// Linux keeps one size, large enough for everything the page shows: a resize
/// has to go through the compositor and would cut the content off meanwhile.
/// Clicks outside the content are let through instead.
#[cfg(target_os = "linux")]
const INITIAL_SIZE: (f64, f64) = (480.0, 80.0);
/// Bounds for what the page may ask for.
#[cfg(not(target_os = "linux"))]
const MIN_SIZE: (f64, f64) = (80.0, 40.0);
#[cfg(not(target_os = "linux"))]
const MAX_SIZE: (f64, f64) = (640.0, 160.0);

#[cfg(not(target_os = "linux"))]
static OVERLAY_SIZE: Mutex<(f64, f64)> = Mutex::new(INITIAL_SIZE);

fn overlay_size() -> (f64, f64) {
    #[cfg(target_os = "linux")]
    return INITIAL_SIZE;
    #[cfg(not(target_os = "linux"))]
    *OVERLAY_SIZE.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(target_os = "macos")]
const OVERLAY_TOP_OFFSET: f64 = 46.0;
#[cfg(any(target_os = "windows", target_os = "linux"))]
const OVERLAY_TOP_OFFSET: f64 = 4.0;

#[cfg(target_os = "macos")]
const OVERLAY_BOTTOM_OFFSET: f64 = 15.0;

#[cfg(any(target_os = "windows", target_os = "linux"))]
const OVERLAY_BOTTOM_OFFSET: f64 = 40.0;

/// Where the overlay sits as a layer surface. The compositor already keeps it
/// clear of panels, so only a small gap is needed.
#[cfg(target_os = "linux")]
fn layer_edges(position: OverlayPosition) -> &'static [(Edge, i32)] {
    match position {
        OverlayPosition::Top => &[(Edge::Top, 0)],
        OverlayPosition::Bottom | OverlayPosition::None => &[(Edge::Bottom, 4)],
    }
}

/// Forces a window to be topmost using Win32 API (Windows only)
/// This is more reliable than Tauri's set_always_on_top which can be overridden
#[cfg(target_os = "windows")]
fn force_overlay_topmost(overlay_window: &tauri::webview::WebviewWindow) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    };

    // Clone because run_on_main_thread takes 'static
    let overlay_clone = overlay_window.clone();

    // Make sure the Win32 call happens on the UI thread
    let _ = overlay_clone.clone().run_on_main_thread(move || {
        if let Ok(hwnd) = overlay_clone.hwnd() {
            unsafe {
                // Force Z-order: make this window topmost without changing size/pos or stealing focus
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    });
}

pub(crate) fn get_monitor_with_cursor(app_handle: &AppHandle) -> Option<tauri::Monitor> {
    if let Some(mouse_location) = input::get_cursor_position(app_handle) {
        if let Ok(monitors) = app_handle.available_monitors() {
            for monitor in monitors {
                // Tauri's monitor position/size are physical pixels, but enigo
                // may return logical coordinates (confirmed on macOS via
                // NSEvent::mouseLocation; on Windows, GetCursorPos behavior
                // depends on the process DPI-awareness context). Dividing by
                // scale_factor normalizes to logical, which is safe regardless:
                // if enigo returns logical it matches directly, and if it returns
                // physical on a scale=1 monitor the division is a no-op.
                let scale = monitor.scale_factor();
                let pos = PhysicalPosition::new(
                    (monitor.position().x as f64 / scale) as i32,
                    (monitor.position().y as f64 / scale) as i32,
                );
                let size = PhysicalSize::new(
                    (monitor.size().width as f64 / scale) as u32,
                    (monitor.size().height as f64 / scale) as u32,
                );
                if is_mouse_within_monitor(mouse_location, &pos, &size) {
                    return Some(monitor);
                }
            }
        }
    }

    // Wayland has no notion of a primary monitor (GDK returns none), so fall
    // back to the first one rather than to nothing.
    app_handle.primary_monitor().ok().flatten().or_else(|| {
        app_handle
            .available_monitors()
            .ok()
            .and_then(|monitors| monitors.into_iter().next())
    })
}

fn is_mouse_within_monitor(
    mouse_pos: (i32, i32),
    monitor_pos: &PhysicalPosition<i32>,
    monitor_size: &PhysicalSize<u32>,
) -> bool {
    let (mouse_x, mouse_y) = mouse_pos;
    let PhysicalPosition {
        x: monitor_x,
        y: monitor_y,
    } = *monitor_pos;
    let PhysicalSize {
        width: monitor_width,
        height: monitor_height,
    } = *monitor_size;

    mouse_x >= monitor_x
        && mouse_x < (monitor_x + monitor_width as i32)
        && mouse_y >= monitor_y
        && mouse_y < (monitor_y + monitor_height as i32)
}

/// Returns overlay position in logical coordinates (points on macOS).
///
/// Uses monitor position/size directly rather than work_area(), which can
/// return incorrect coordinates on macOS for monitors with negative positions.
/// The per-platform OVERLAY_TOP_OFFSET / OVERLAY_BOTTOM_OFFSET constants
/// already account for system chrome (menu bar, taskbar).
///
/// We must use LogicalPosition (not PhysicalPosition) because Tauri/tao
/// converts PhysicalPosition using the scale factor of the monitor the window
/// is *currently* on, which is wrong when moving cross-monitor.
fn calculate_overlay_position(app_handle: &AppHandle) -> Option<(f64, f64)> {
    let monitor = get_monitor_with_cursor(app_handle)?;
    let scale = monitor.scale_factor();
    let monitor_x = monitor.position().x as f64 / scale;
    let monitor_y = monitor.position().y as f64 / scale;
    let monitor_width = monitor.size().width as f64 / scale;
    let monitor_height = monitor.size().height as f64 / scale;

    let settings = settings::get_settings(app_handle);

    let (width, height) = overlay_size();
    let x = monitor_x + (monitor_width - width) / 2.0;
    let y = match settings.overlay_position {
        OverlayPosition::Top => monitor_y + OVERLAY_TOP_OFFSET,
        OverlayPosition::Bottom | OverlayPosition::None => {
            monitor_y + monitor_height - height - OVERLAY_BOTTOM_OFFSET
        }
    };

    Some((x, y))
}

/// Creates the recording overlay window and keeps it hidden by default
#[cfg(not(target_os = "macos"))]
pub fn create_recording_overlay(app_handle: &AppHandle) {
    // On Linux (Wayland), monitor detection often fails, but we don't need exact coordinates
    // for Layer Shell as we use anchors. On other platforms, we require a monitor.
    #[cfg(not(target_os = "linux"))]
    {
        let position = calculate_overlay_position(app_handle);
        if position.is_none() {
            debug!("Failed to determine overlay position, not creating overlay window");
            return;
        }
    }

    // Position starts unset — update_overlay_position() sets the correct
    // LogicalPosition before the overlay is shown.
    let mut builder = WebviewWindowBuilder::new(
        app_handle,
        "recording_overlay",
        tauri::WebviewUrl::App("src/overlay/index.html".into()),
    )
    .title("Recording")
    .resizable(false)
    .inner_size(INITIAL_SIZE.0, INITIAL_SIZE.1)
    .shadow(false)
    .maximizable(false)
    .minimizable(false)
    .closable(false)
    .accept_first_mouse(true)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .transparent(true)
    .focused(false)
    .visible(false);
    // Without layer shell (X11, GNOME) it must not take the focus either.
    #[cfg(target_os = "linux")]
    {
        builder = builder.focusable(false);
    }

    if let Some(data_dir) = crate::portable::data_dir() {
        builder = builder.data_directory(data_dir.join("webview"));
    }

    #[allow(unused_variables)]
    match builder.build() {
        Ok(window) => {
            #[cfg(target_os = "linux")]
            {
                let position = settings::get_settings(app_handle).overlay_position;
                if crate::layer_shell::pin(&window, INITIAL_SIZE, layer_edges(position)) {
                    debug!("Recording overlay pinned with layer shell");
                } else {
                    debug!("No layer shell; the recording overlay is a regular window");
                }
            }

            debug!("Recording overlay window created successfully (hidden)");
        }
        Err(e) => {
            debug!("Failed to create recording overlay window: {}", e);
        }
    }
}

/// Creates the recording overlay panel and keeps it hidden by default (macOS)
#[cfg(target_os = "macos")]
pub fn create_recording_overlay(app_handle: &AppHandle) {
    if let Some((x, y)) = calculate_overlay_position(app_handle) {
        // PanelBuilder creates a Tauri window then converts it to NSPanel.
        // The window remains registered, so get_webview_window() still works.
        match PanelBuilder::<_, RecordingOverlayPanel>::new(app_handle, "recording_overlay")
            .url(WebviewUrl::App("src/overlay/index.html".into()))
            .title("Recording")
            .position(tauri::Position::Logical(tauri::LogicalPosition { x, y }))
            .level(PanelLevel::Status)
            .size(tauri::Size::Logical(tauri::LogicalSize {
                width: INITIAL_SIZE.0,
                height: INITIAL_SIZE.1,
            }))
            .has_shadow(false)
            .transparent(true)
            .no_activate(true)
            .corner_radius(0.0)
            .with_window(|w| w.decorations(false).transparent(true))
            .collection_behavior(
                CollectionBehavior::new()
                    .can_join_all_spaces()
                    .full_screen_auxiliary(),
            )
            .build()
        {
            Ok(panel) => {
                let _ = panel.hide();
            }
            Err(e) => {
                log::error!("Failed to create recording overlay panel: {}", e);
            }
        }
    }
}

/// Bumped by every show and hide. A delayed hide only fires if nothing was
/// shown since it was scheduled — otherwise the fade-out of one dictation
/// would hide the overlay of the next one, started within the 300 ms window.
static OVERLAY_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Whether a hide scheduled at `scheduled` is still current at `now`.
fn hide_is_current(scheduled: u64, now: u64) -> bool {
    scheduled == now
}

/// What the overlay shows.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct OverlayUpdate {
    /// "recording" | "transcribing" | "processing" | "done" | "error"
    pub state: &'static str,
    /// done: the app the text went into.
    pub app: Option<String>,
    /// done: the AI edit changed something.
    pub corrected: bool,
    /// done: how many words of the selected text were corrected.
    pub fixed: Option<usize>,
    /// done: one Ctrl+Z takes the text back.
    pub can_undo: bool,
    /// error: the stage of [`crate::utils::DictationStage`], or one of
    /// `text_fix`.
    pub stage: Option<&'static str>,
    /// error: the text is on the clipboard instead.
    pub on_clipboard: bool,
}

fn show_overlay(app_handle: &AppHandle, update: OverlayUpdate) -> u64 {
    let generation = OVERLAY_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;

    // Check if overlay should be shown based on position setting
    let settings = settings::get_settings(app_handle);
    if settings.overlay_position == OverlayPosition::None {
        return generation;
    }

    update_overlay_position(app_handle);

    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        let _ = overlay_window.show();

        // On Windows, aggressively re-assert "topmost" in the native Z-order after showing
        #[cfg(target_os = "windows")]
        force_overlay_topmost(&overlay_window);

        let _ = overlay_window.emit("show-overlay", update);
    }
    generation
}

fn show_overlay_state(app_handle: &AppHandle, state: &'static str) {
    show_overlay(
        app_handle,
        OverlayUpdate {
            state,
            ..Default::default()
        },
    );
}

/// Show how a dictation ended, for `visible`, then hide.
pub fn show_overlay_result(app_handle: &AppHandle, update: OverlayUpdate, visible: Duration) {
    let shown = show_overlay(app_handle, update);
    let app = app_handle.clone();
    std::thread::spawn(move || {
        std::thread::sleep(visible);
        if hide_is_current(shown, OVERLAY_GENERATION.load(Ordering::SeqCst)) {
            hide_recording_overlay(&app);
        }
    });
}

/// Show the words heard so far. Ignored by the page unless it is recording.
pub fn show_live_text(app_handle: &AppHandle, settled: &str, pending: &str) {
    #[derive(Clone, serde::Serialize)]
    struct LiveText<'a> {
        settled: &'a str,
        pending: &'a str,
    }
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        let _ = overlay_window.emit("overlay-text", LiveText { settled, pending });
    }
}

/// Make the window as large as its content, keeping it centred.
#[cfg(not(target_os = "linux"))]
pub fn resize_recording_overlay(app_handle: &AppHandle, width: f64, height: f64) {
    if !(width.is_finite() && height.is_finite()) {
        return;
    }
    let size = (
        width.ceil().clamp(MIN_SIZE.0, MAX_SIZE.0),
        height.ceil().clamp(MIN_SIZE.1, MAX_SIZE.1),
    );
    {
        let mut current = OVERLAY_SIZE.lock().unwrap_or_else(|e| e.into_inner());
        if *current == size {
            return;
        }
        *current = size;
    }
    let Some(window) = app_handle.get_webview_window("recording_overlay") else {
        return;
    };
    let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize {
        width: size.0,
        height: size.1,
    }));
    update_overlay_position(app_handle);
}

/// Let clicks through everywhere but on the content, which the page centres.
#[cfg(target_os = "linux")]
pub fn resize_recording_overlay(app_handle: &AppHandle, width: f64, height: f64) {
    if let Some(window) = app_handle.get_webview_window("recording_overlay") {
        crate::layer_shell::accept_clicks_in_centre(&window, INITIAL_SIZE, (width, height));
    }
}

/// Shows the recording overlay window with fade-in animation
pub fn show_recording_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "recording");
}

/// Shows the transcribing overlay window
pub fn show_transcribing_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "transcribing");
}

/// Shows the processing overlay window
pub fn show_processing_overlay(app_handle: &AppHandle) {
    show_overlay_state(app_handle, "processing");
}

/// Updates the overlay window position based on current settings
pub fn update_overlay_position(app_handle: &AppHandle) {
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        #[cfg(target_os = "linux")]
        {
            // A layer surface is placed by its edges; coordinates mean nothing.
            if crate::layer_shell::is_pinned(&overlay_window) {
                let position = settings::get_settings(app_handle).overlay_position;
                crate::layer_shell::set_edges(&overlay_window, layer_edges(position));
                return;
            }
        }

        if let Some((x, y)) = calculate_overlay_position(app_handle) {
            let _ = overlay_window
                .set_position(tauri::Position::Logical(tauri::LogicalPosition { x, y }));
        }
    }
}

/// Hides the recording overlay window with fade-out animation
pub fn hide_recording_overlay(app_handle: &AppHandle) {
    // Always hide the overlay regardless of settings - if setting was changed while recording,
    // we still want to hide it properly
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        // Emit event to trigger fade-out animation
        let _ = overlay_window.emit("hide-overlay", ());
        // Hide the window after a short delay to allow animation to complete,
        // unless the overlay was shown again in the meantime.
        let generation = OVERLAY_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        let window_clone = overlay_window.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            if hide_is_current(generation, OVERLAY_GENERATION.load(Ordering::SeqCst)) {
                let _ = window_clone.hide();
            }
        });
    }
}

pub fn emit_levels(app_handle: &AppHandle, levels: &Vec<f32>) {
    // emit levels to main app
    let _ = app_handle.emit("mic-level", levels);

    // also emit to the recording overlay if it's open
    if let Some(overlay_window) = app_handle.get_webview_window("recording_overlay") {
        let _ = overlay_window.emit("mic-level", levels);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hide_is_cancelled_by_a_later_show() {
        let scheduled = 7;
        assert!(hide_is_current(scheduled, 7));
        // show (or another hide) bumped the generation after scheduling
        assert!(!hide_is_current(scheduled, 8));
    }
}
