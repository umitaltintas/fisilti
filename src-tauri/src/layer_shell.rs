//! Pins small floating windows (recording overlay, subtitles, meeting prompt)
//! to a screen edge with wlr-layer-shell.
//!
//! A Wayland client can neither place a normal window nor keep it above
//! others, and compositors focus it when it appears: on KDE the recording
//! overlay opened in the middle of the screen and took the keyboard focus away
//! from the app being dictated into. A layer surface has none of these
//! problems. KWin and the wlroots compositors support it; GNOME does not, and
//! X11 does not need it.

use std::sync::mpsc;
use std::time::Duration;

use gtk::prelude::{GtkWindowExt, WidgetExt};
use gtk_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use tauri::WebviewWindow;

const EDGES: [Edge; 4] = [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right];
const MAIN_THREAD_TIMEOUT: Duration = Duration::from_secs(5);

/// Run `f` with the GTK window on the main thread (inline when already there).
fn with_gtk<T: Send + 'static>(
    window: &WebviewWindow,
    f: impl FnOnce(gtk::ApplicationWindow) -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    let target = window.clone();
    window
        .run_on_main_thread(move || {
            if let Ok(gtk_window) = target.gtk_window() {
                let _ = tx.send(f(gtk_window));
            }
        })
        .ok()?;
    rx.recv_timeout(MAIN_THREAD_TIMEOUT).ok()
}

/// Turn a window that was never shown into an overlay-layer surface attached
/// to `edges` (edge, margin), `size` logical pixels large. It never takes the
/// keyboard. Returns `false` where the compositor has no layer shell; the
/// window is then left alone.
pub fn pin(window: &WebviewWindow, size: (f64, f64), edges: &'static [(Edge, i32)]) -> bool {
    with_gtk(window, move |w| {
        if !gtk_layer_shell::is_supported() {
            return false;
        }
        // GTK gives a non-resizable window its natural size, which for a web
        // view is 200×200: invisible, but it swallows the clicks around the
        // content. Nobody can resize a layer surface by hand anyway.
        w.set_resizable(true);
        let (width, height) = (size.0 as i32, size.1 as i32);
        w.set_size_request(width, height);
        w.resize(width, height);
        w.init_layer_shell();
        w.set_layer(Layer::Overlay);
        w.set_keyboard_mode(KeyboardMode::None);
        w.set_exclusive_zone(0);
        attach(&w, edges);
        true
    })
    .unwrap_or(false)
}

/// Pass clicks on to the windows below, except in the centred `content` area
/// of a window that is `size` large.
pub fn accept_clicks_in_centre(window: &WebviewWindow, size: (f64, f64), content: (f64, f64)) {
    let area = gtk::cairo::RectangleInt::new(
        ((size.0 - content.0) / 2.0).max(0.0) as i32,
        ((size.1 - content.1) / 2.0).max(0.0) as i32,
        content.0.min(size.0) as i32,
        content.1.min(size.1) as i32,
    );
    with_gtk(window, move |w| {
        w.input_shape_combine_region(Some(&gtk::cairo::Region::create_rectangle(&area)));
    });
}

/// Move a pinned window to other edges.
pub fn set_edges(window: &WebviewWindow, edges: &'static [(Edge, i32)]) {
    with_gtk(window, move |w| {
        if w.is_layer_window() {
            attach(&w, edges);
        }
    });
}

pub fn is_pinned(window: &WebviewWindow) -> bool {
    with_gtk(window, |w| w.is_layer_window()).unwrap_or(false)
}

fn attach(window: &gtk::ApplicationWindow, edges: &[(Edge, i32)]) {
    for edge in EDGES {
        let margin = edges.iter().find(|(e, _)| *e == edge).map(|(_, m)| *m);
        window.set_anchor(edge, margin.is_some());
        window.set_layer_shell_margin(edge, margin.unwrap_or(0));
    }
}
