// Meeting session naming: what the OS knows about a starting meeting
// (`MeetingContext`), from
//   1. the calendar event in progress right now (macOS EventKit; opt-in via
//      the `meeting_calendar_names` setting, needs the Calendars TCC
//      permission): title, organizer, attendees, location, description
//   2. the detected meeting app and its window/tab title (AX API on macOS,
//      KWin on Linux, window enumeration on Windows)
// Its title names the running session. On stop, `MeetingManager` hands the
// whole context to the AI title (which decides the final title when a CLI
// engine is selected) and finally falls back to the datetime default.
//
// Everything here is best-effort and non-fatal: any permission gap, API error
// or unavailable OS feature simply yields `None`.

/// What is known about a meeting from outside its audio: the calendar event,
/// the meeting app and its window title. It names the session while it runs
/// and is handed to the AI that picks the final title.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeetingContext {
    pub calendar: Option<CalendarEvent>,
    /// Display name of the detected meeting app ("Microsoft Teams").
    pub app_name: Option<String>,
    /// The meeting app's window / browser tab title, cleaned of app noise.
    pub window_title: Option<String>,
}

/// The calendar event in progress when the meeting started.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CalendarEvent {
    pub title: String,
    pub organizer: Option<String>,
    /// Attendee names; the user's own entry is suffixed with " (you)".
    pub attendees: Vec<String>,
    pub location: Option<String>,
    /// The event description, capped at [`MAX_EVENT_NOTES_CHARS`].
    pub notes: Option<String>,
}

/// Event descriptions can be pages of dial-in boilerplate; the start is what
/// says what the meeting is for.
#[allow(dead_code)]
const MAX_EVENT_NOTES_CHARS: usize = 2000;

impl MeetingContext {
    /// The explicit title for the running session: calendar event first, then
    /// the window title.
    pub fn title(&self) -> Option<String> {
        self.calendar
            .as_ref()
            .map(|c| c.title.clone())
            .or_else(|| self.window_title.clone())
    }

    pub fn is_empty(&self) -> bool {
        self.calendar.is_none() && self.app_name.is_none() && self.window_title.is_none()
    }
}

/// Everything the OS can tell about the meeting that is starting. Every source
/// is best-effort: a missing permission or API just leaves its field empty.
#[cfg(target_os = "macos")]
pub fn resolve_meeting_context(app: &tauri::AppHandle) -> MeetingContext {
    let settings = crate::settings::get_settings(app);
    let calendar = if settings.meeting_calendar_names {
        current_calendar_event()
    } else {
        None
    };
    if calendar.is_some() {
        log::info!("meeting naming: found the calendar event in progress");
    }
    let window_title = meeting_window_title();
    if window_title.is_some() {
        log::info!("meeting naming: found the meeting-app window title");
    }
    MeetingContext {
        calendar,
        app_name: crate::meeting_detector::current_meeting_signal().map(|s| s.name.to_string()),
        window_title,
    }
}

/// Linux: the meeting app and its window caption (KDE Plasma, via KWin).
/// There is no calendar source on Linux yet.
#[cfg(target_os = "linux")]
pub fn resolve_meeting_context(_app: &tauri::AppHandle) -> MeetingContext {
    let window_title = kwin_meeting_window_title();
    if window_title.is_some() {
        log::info!("meeting naming: found the meeting-app window title (KWin)");
    }
    MeetingContext {
        calendar: None,
        app_name: crate::meeting_detector::current_meeting_signal().map(|s| s.name.to_string()),
        window_title,
    }
}

/// Windows: the meeting app and its window title (or the browser tab's, which
/// is the window title of the browser). There is no calendar source.
#[cfg(windows)]
pub fn resolve_meeting_context(_app: &tauri::AppHandle) -> MeetingContext {
    let Some(signal) = crate::meeting_detector::current_meeting_signal() else {
        return MeetingContext::default();
    };
    let keys = crate::meeting_detector::windows_app_keys(&signal);
    let window_title = crate::audio_toolkit::audio::window_titles_for(keys)
        .iter()
        .find_map(|raw| clean_window_title(raw, signal.name));
    if window_title.is_some() {
        log::info!("meeting naming: found the meeting-app window title");
    }
    MeetingContext {
        calendar: None,
        app_name: Some(signal.name.to_string()),
        window_title,
    }
}

/// Window captions of the detected meeting app, from KWin's window search
/// (`org.kde.KWin /WindowsRunner`, the KRunner "Windows" plugin). It matches
/// captions and app names, needs no permission and works on Wayland, where
/// clients cannot read other windows' titles. Other desktops yield `None`.
#[cfg(target_os = "linux")]
fn kwin_meeting_window_title() -> Option<String> {
    use std::collections::HashMap;
    use zbus::zvariant::OwnedValue;

    type RemoteMatch = (
        String,
        String,
        String,
        i32,
        f64,
        HashMap<String, OwnedValue>,
    );

    let signal = crate::meeting_detector::current_meeting_signal()?;
    if !crate::utils::is_kde_plasma() {
        return None;
    }
    let conn = zbus::blocking::Connection::session().ok()?;
    let mut captions: Vec<String> = Vec::new();
    // Ask for the app name first ("Teams", "Firefox"), then common meeting
    // words so a browser tab titled "Meet - …" is found even when the window
    // caption doesn't mention the browser.
    for query in [signal.name, signal.bundle_id, "meet", "zoom", "meeting"] {
        let reply = conn.call_method(
            Some("org.kde.KWin"),
            "/WindowsRunner",
            Some("org.kde.krunner1"),
            "Match",
            &(query,),
        );
        let Ok(reply) = reply else {
            log::debug!("meeting naming: KWin window search unavailable");
            return None;
        };
        let Ok(matches) = reply.body().deserialize::<Vec<RemoteMatch>>() else {
            continue;
        };
        for (_, caption, ..) in matches {
            if !captions.contains(&caption) {
                captions.push(caption);
            }
        }
    }
    captions
        .iter()
        .find_map(|raw| clean_window_title(raw, signal.name))
}

/// Maximum length of a resolved title; longer window/event titles are cut at a
/// word boundary with an ellipsis.
#[cfg(any(meeting_capture, test))]
const MAX_TITLE_LEN: usize = 80;

// ---------------------------------------------------------------------------
// Source 1: calendar (EventKit)
// ---------------------------------------------------------------------------

/// Current Calendars authorization for meeting naming, as a stable string the
/// settings UI can match on: `"authorized"` (full access), `"denied"`
/// (denied/restricted/write-only), `"notDetermined"`, or `"unavailable"`
/// (non-macOS or macOS < 14).
#[cfg(target_os = "macos")]
pub fn calendar_access_status() -> &'static str {
    use objc2_event_kit::{EKAuthorizationStatus, EKEntityType, EKEventStore};

    if !full_access_request_available() {
        return "unavailable";
    }
    let status = unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) };
    match status {
        EKAuthorizationStatus::FullAccess => "authorized",
        EKAuthorizationStatus::NotDetermined => "notDetermined",
        _ => "denied",
    }
}

#[cfg(not(target_os = "macos"))]
pub fn calendar_access_status() -> &'static str {
    "unavailable"
}

/// Request full calendar access, showing the system prompt on first call.
/// BLOCKS until the user answers (call from a blocking thread). Returns true
/// when full access is granted.
#[cfg(target_os = "macos")]
pub fn request_calendar_access() -> bool {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_event_kit::{EKAuthorizationStatus, EKEntityType, EKEventStore};
    use objc2_foundation::NSError;

    if !full_access_request_available() {
        return false;
    }
    // Already decided? Don't re-prompt (the system wouldn't anyway).
    let status = unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) };
    match status {
        EKAuthorizationStatus::FullAccess => return true,
        EKAuthorizationStatus::NotDetermined => {}
        _ => return false,
    }

    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let store = unsafe { EKEventStore::new() };
    // The block keeps its own retain of the store so the store outlives the
    // in-flight request even after this function's `store` binding is dropped.
    let store_for_block = store.clone();
    let block = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
        let _keep_alive = &store_for_block;
        let _ = tx.send(granted.as_bool());
    });
    unsafe { store.requestFullAccessToEventsWithCompletion(RcBlock::as_ptr(&block)) };

    // The completion fires once the user answers the system prompt; cap the
    // wait so a dismissed/stuck prompt can't hang the caller forever.
    rx.recv_timeout(std::time::Duration::from_secs(180))
        .unwrap_or(false)
}

#[cfg(not(target_os = "macos"))]
pub fn request_calendar_access() -> bool {
    false
}

/// `requestFullAccessToEventsWithCompletion:` exists on macOS 14+ only; on
/// older systems calling it would throw. The meeting feature itself already
/// requires macOS 14+, so simply report unavailable there.
#[cfg(target_os = "macos")]
fn full_access_request_available() -> bool {
    use objc2::sel;
    use objc2::ClassType;
    use objc2_event_kit::EKEventStore;

    EKEventStore::class().responds_to(sel!(requestFullAccessToEventsWithCompletion:))
}

/// The calendar event happening right now, if calendar access is granted and
/// a suitable (non-all-day, titled) event overlaps the current time. When
/// several overlap, the most recently started one wins — that is the meeting
/// the user most plausibly just joined.
#[cfg(target_os = "macos")]
fn current_calendar_event() -> Option<CalendarEvent> {
    use objc2_event_kit::{EKAuthorizationStatus, EKEntityType, EKEventStore};
    use objc2_foundation::NSDate;

    let status = unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) };
    if status != EKAuthorizationStatus::FullAccess {
        return None;
    }

    let store = unsafe { EKEventStore::new() };
    // Events OVERLAPPING [now, now+60s] = the ongoing ones (plus anything
    // about to start within the minute, which is fine: joining a meeting a
    // minute early is common).
    let start = NSDate::now();
    let end = NSDate::dateWithTimeIntervalSinceNow(60.0);
    let predicate =
        unsafe { store.predicateForEventsWithStartDate_endDate_calendars(&start, &end, None) };
    let events = unsafe { store.eventsMatchingPredicate(&predicate) };

    let now_secs = start.timeIntervalSince1970();
    let mut best = None;
    for event in events.iter() {
        if unsafe { event.isAllDay() } {
            continue;
        }
        let started = unsafe { event.startDate().timeIntervalSince1970() };
        // Skip events that haven't started yet beyond the small grace window
        // covered by the predicate range (defensive; range already caps it).
        if started > now_secs + 60.0 {
            continue;
        }
        if unsafe { event.title() }.to_string().trim().is_empty() {
            continue;
        }
        if best.as_ref().is_none_or(|(s, _)| started > *s) {
            best = Some((started, event));
        }
    }
    let (_, event) = best?;

    let text = |s: Option<objc2::rc::Retained<objc2_foundation::NSString>>| {
        s.map(|s| s.to_string().trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let participant = |p: &objc2_event_kit::EKParticipant| {
        let name = text(unsafe { p.name() })?;
        Some(if unsafe { p.isCurrentUser() } {
            format!("{name} (you)")
        } else {
            name
        })
    };
    let attendees = unsafe { event.attendees() }
        .map(|list| list.iter().filter_map(|p| participant(&p)).collect())
        .unwrap_or_default();
    Some(CalendarEvent {
        title: truncate_title(unsafe { event.title() }.to_string().trim()),
        organizer: unsafe { event.organizer() }.and_then(|p| participant(&p)),
        attendees,
        location: text(unsafe { event.location() }),
        notes: text(unsafe { event.notes() })
            .map(|n| n.chars().take(MAX_EVENT_NOTES_CHARS).collect()),
    })
}

// ---------------------------------------------------------------------------
// Source 2: meeting-app window title (AX)
// ---------------------------------------------------------------------------

/// Title of the detected meeting app's window, cleaned of app-name suffixes
/// and rejected when generic ("Zoom Meeting", a bare Meet code, …). Uses the
/// accessibility permission the app already holds for pasting; returns `None`
/// without it.
#[cfg(target_os = "macos")]
fn meeting_window_title() -> Option<String> {
    use cidre::{ax, ns};

    let signal = crate::meeting_detector::current_meeting_signal()?;
    if !ax::is_process_trusted() {
        log::debug!("meeting naming: accessibility not granted; skipping window title");
        return None;
    }

    // The CoreAudio match may be a helper subprocess (browser audio runs in a
    // helper); AX needs the MAIN app that owns the windows, so resolve the
    // allowlist bundle id to a running application.
    let apps = ns::RunningApp::with_bundle_id(&ns::String::with_str(signal.bundle_id));
    let app = apps.first()?;
    let element = ax::UiElement::with_app_pid(app.pid());
    // Never let a busy/hung app block the resolution thread for long.
    let _ = element.set_messaging_timeout_secs(1.0);

    // Focused window first (the meeting is most likely frontmost right after
    // the user joined), then the main window, then every window.
    let mut candidates: Vec<String> = Vec::new();
    for attr in [ax::attr::focused_window(), ax::attr::main_window()] {
        if let Ok(value) = element.attr_value(attr) {
            if let Some(window) = cast_ui_element(&value) {
                if let Some(title) = window_title(window) {
                    candidates.push(title);
                }
            }
        }
    }
    if let Ok(value) = element.attr_value(ax::attr::windows()) {
        if value.get_type_id() == cidre::cf::Array::type_id() {
            let windows: &cidre::cf::ArrayOf<ax::UiElement> =
                unsafe { std::mem::transmute::<&cidre::cf::Type, _>(value.as_ref()) };
            for window in windows.iter().take(20) {
                if let Some(title) = window_title(window) {
                    candidates.push(title);
                }
            }
        }
    }

    candidates
        .iter()
        .find_map(|raw| clean_window_title(raw, signal.name))
}

/// Read a window element's AX title as a Rust string.
#[cfg(target_os = "macos")]
fn window_title(window: &cidre::ax::UiElement) -> Option<String> {
    use cidre::{ax, cf};

    let value = window.attr_value(ax::attr::title()).ok()?;
    if value.get_type_id() != cf::String::type_id() {
        return None;
    }
    let s: &cf::String = unsafe { std::mem::transmute::<&cf::Type, _>(value.as_ref()) };
    Some(s.to_string())
}

/// Downcast an AX attribute value to a UiElement when it is one.
#[cfg(target_os = "macos")]
fn cast_ui_element(value: &cidre::arc::R<cidre::cf::Type>) -> Option<&cidre::ax::UiElement> {
    use cidre::{ax, cf};

    if value.get_type_id() != ax::UiElement::type_id() {
        return None;
    }
    Some(unsafe { std::mem::transmute::<&cf::Type, &ax::UiElement>(value.as_ref()) })
}

// ---------------------------------------------------------------------------
// Title cleaning heuristics (pure, unit-tested)
// ---------------------------------------------------------------------------

/// Product-name suffixes browsers and meeting apps append to window titles,
/// stripped repeatedly from the end (e.g. "Weekly Sync - Google Chrome").
#[cfg(any(meeting_capture, test))]
const TITLE_SUFFIXES: &[&str] = &[
    "Google Chrome",
    "Chromium",
    "Microsoft Edge",
    "Mozilla Firefox",
    "Firefox",
    "Safari",
    "Opera",
    "Vivaldi",
    "Brave",
    "Arc",
    "Zen Browser",
    "Microsoft Teams",
    "Zoom Workplace",
    "Zoom",
    "Webex",
    "Slack",
    "Discord",
    "Audio playing",
    "Camera or microphone recording",
    "Camera recording",
    "Microphone recording",
];

/// Titles that carry no meeting-specific information; a cleaned title equal to
/// one of these (case-insensitive) is rejected so a better source can win.
#[cfg(any(meeting_capture, test))]
const GENERIC_TITLES: &[&str] = &[
    "zoom",
    "zoom meeting",
    "zoom workplace",
    "zoom webinar",
    "meeting",
    "microsoft teams",
    "teams",
    "meet",
    "google meet",
    "whereby",
    "facetime",
    "slack",
    "discord",
    "huddle",
    "webex",
    "calendar",
    "chat",
    "activity",
    "new tab",
    "untitled",
    "settings",
];

/// Clean a raw window title into a meeting name, or `None` when nothing
/// meaningful remains. `app_name` is the detected app's display name (also
/// treated as a strippable suffix / generic value).
#[cfg(any(meeting_capture, test))]
fn clean_window_title(raw: &str, app_name: &str) -> Option<String> {
    // Notification badges: Chrome tab titles arrive as "⁷Meet - …" (a
    // superscript unread count) or "(3) Meet - …".
    let mut title = raw
        .trim()
        .trim_start_matches(|c: char| "⁰¹²³⁴⁵⁶⁷⁸⁹".contains(c))
        .trim_start();
    if let Some(rest) = title.strip_prefix('(') {
        if let Some((count, after)) = rest.split_once(") ") {
            if !count.is_empty() && count.chars().all(|c| c.is_ascii_digit() || c == '+') {
                title = after.trim_start();
            }
        }
    }

    // Strip decorative prefixes some apps prepend (recording dot, mute state).
    for prefix in ["● ", "🔴 ", "* "] {
        if let Some(rest) = title.strip_prefix(prefix) {
            title = rest.trim_start();
        }
    }

    // In a browser the window title is just the front tab, which during a
    // call is as likely to be Reddit as the meeting. Only a tab that names a
    // meeting service says anything about the meeting.
    if BROWSER_APPS.contains(&app_name) && !names_meeting_service(title) {
        return None;
    }

    // Repeatedly strip "<sep> <product>" suffixes: "Standup - Google Chrome",
    // "Planning | Microsoft Teams", "Retro — Mozilla Firefox".
    let mut owned = title.to_string();
    loop {
        let before = owned.len();
        for sep in [" - ", " – ", " — ", " | "] {
            if let Some(idx) = owned.rfind(sep) {
                let tail = owned[idx + sep.len()..].trim();
                let is_product = TITLE_SUFFIXES.iter().any(|s| tail.eq_ignore_ascii_case(s))
                    || tail.eq_ignore_ascii_case(app_name);
                if is_product {
                    owned.truncate(idx);
                    let trimmed = owned.trim_end().len();
                    owned.truncate(trimmed);
                }
            }
        }
        if owned.len() == before {
            break;
        }
    }

    // "Meet – abc-defg-hij" / "Meet - Sprint Planning": drop the product
    // prefix and judge what remains.
    for prefix in ["Meet – ", "Meet - ", "Meet — "] {
        if let Some(rest) = owned.strip_prefix(prefix) {
            owned = rest.trim().to_string();
            break;
        }
    }

    let cleaned = owned.trim();
    if cleaned.len() < 3 {
        return None;
    }
    let lower = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if lower == app_name.to_lowercase() || GENERIC_TITLES.contains(&lower.as_str()) {
        return None;
    }
    // Zoom's own helper windows ("zoom share statusbar window", "zoom
    // annotation entrypoint") and the free-plan "Zoom Meeting 40-minutes"
    // banner are not meeting names.
    if lower.starts_with("zoom meeting") || (lower.starts_with("zoom ") && cleaned == lower) {
        return None;
    }
    // A bare Google Meet room code ("abc-defg-hij") names nothing.
    if is_meet_code(cleaned) {
        return None;
    }

    Some(truncate_title(cleaned))
}

/// Display names (from `meeting_detector::MEETING_APPS`) of the browsers,
/// whose window title is whatever tab is in front.
#[cfg(any(meeting_capture, test))]
const BROWSER_APPS: &[&str] = &[
    "Chrome", "Safari", "Firefox", "Edge", "Arc", "Brave", "Vivaldi", "Opera", "Chromium", "Zen",
];

/// Whether a browser tab title belongs to a web meeting service.
#[cfg(any(meeting_capture, test))]
fn names_meeting_service(title: &str) -> bool {
    let lower = title.to_lowercase();
    ["meet – ", "meet - ", "meet — "]
        .iter()
        .any(|p| lower.starts_with(p))
        || [
            "google meet",
            "microsoft teams",
            "zoom",
            "whereby",
            "jitsi",
            "webex",
            "around",
        ]
        .iter()
        .any(|service| lower.contains(service))
}

/// True for Google Meet room codes like "abc-defg-hij" (3-4-3 lowercase
/// letters), which appear as the tab title in unnamed Meet calls.
#[cfg(any(meeting_capture, test))]
fn is_meet_code(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 3
        && parts[0].len() == 3
        && parts[1].len() == 4
        && parts[2].len() == 3
        && parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_lowercase()))
}

/// Cap a title at [`MAX_TITLE_LEN`], cutting at a word boundary with an
/// ellipsis when it overflows.
#[cfg(any(meeting_capture, test))]
fn truncate_title(title: &str) -> String {
    if title.chars().count() <= MAX_TITLE_LEN {
        return title.to_string();
    }
    let cut: String = title.chars().take(MAX_TITLE_LEN).collect();
    let cut = match cut.rfind(' ') {
        Some(idx) if idx > MAX_TITLE_LEN / 2 => &cut[..idx],
        _ => cut.as_str(),
    };
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_calendar_names_the_session_before_the_window() {
        let window_only = MeetingContext {
            window_title: Some("Roadmap".into()),
            ..Default::default()
        };
        assert_eq!(window_only.title().as_deref(), Some("Roadmap"));
        let both = MeetingContext {
            calendar: Some(CalendarEvent {
                title: "Q3 planning".into(),
                ..Default::default()
            }),
            ..window_only
        };
        assert_eq!(both.title().as_deref(), Some("Q3 planning"));
        assert!(MeetingContext::default().is_empty());
        assert!(MeetingContext::default().title().is_none());
    }

    use super::*;

    #[test]
    fn strips_browser_suffix() {
        assert_eq!(
            clean_window_title("Weekly Sync | Microsoft Teams - Google Chrome", "Chrome"),
            Some("Weekly Sync".to_string())
        );
        assert_eq!(
            clean_window_title("Meet — Retro — Mozilla Firefox", "Firefox"),
            Some("Retro".to_string())
        );
    }

    #[test]
    fn ignores_browser_tabs_that_are_not_a_meeting() {
        // The front tab during a Meet call, seen in a real session.
        assert_eq!(
            clean_window_title(
                "⁸Kendi Planladığın (Tursuz) Mısır Gezisi İçin İpuçları : r/travel - Google Chrome",
                "Chrome"
            ),
            None
        );
        assert_eq!(
            clean_window_title("Weekly Sync - Google Chrome", "Chrome"),
            None
        );
    }

    #[test]
    fn strips_tab_notification_badges() {
        assert_eq!(
            clean_window_title("⁷Meet - aja-yirt-nxv - Google Chrome", "Chrome"),
            None
        );
        assert_eq!(
            clean_window_title("²Meet - Project Daily - Google Chrome", "Chrome"),
            Some("Project Daily".to_string())
        );
        assert_eq!(
            clean_window_title("(3) Meet - Project Daily - Google Chrome", "Chrome"),
            Some("Project Daily".to_string())
        );
    }

    #[test]
    fn rejects_zoom_helper_windows() {
        assert_eq!(
            clean_window_title("zoom share statusbar window", "Zoom"),
            None
        );
        assert_eq!(
            clean_window_title("zoom annotation entrypoint", "Zoom"),
            None
        );
        assert_eq!(clean_window_title("Zoom Meeting  40-minutes", "Zoom"), None);
    }

    #[test]
    fn strips_teams_pipe_suffix() {
        assert_eq!(
            clean_window_title("Sprint Planning | Microsoft Teams", "Microsoft Teams"),
            Some("Sprint Planning".to_string())
        );
    }

    #[test]
    fn strips_stacked_suffixes() {
        // Meet tab in Chrome: page title + browser suffix.
        assert_eq!(
            clean_window_title("Meet - Design Review - Google Chrome", "Chrome"),
            Some("Design Review".to_string())
        );
    }

    #[test]
    fn rejects_generic_titles() {
        assert_eq!(clean_window_title("Zoom Meeting", "Zoom"), None);
        assert_eq!(clean_window_title("Zoom", "Zoom"), None);
        assert_eq!(
            clean_window_title("Microsoft Teams", "Microsoft Teams"),
            None
        );
        assert_eq!(
            clean_window_title("New Tab - Google Chrome", "Chrome"),
            None
        );
        assert_eq!(clean_window_title("", "Zoom"), None);
        assert_eq!(clean_window_title("  ", "Zoom"), None);
    }

    #[test]
    fn rejects_bare_meet_codes() {
        assert_eq!(
            clean_window_title("Meet – abc-defg-hij - Google Chrome", "Chrome"),
            None
        );
        // But a NAMED Meet call survives.
        assert_eq!(
            clean_window_title("Meet – Weekly Standup - Google Chrome", "Chrome"),
            Some("Weekly Standup".to_string())
        );
    }

    #[test]
    fn keeps_meaningful_zoom_topic() {
        assert_eq!(
            clean_window_title("Q3 Roadmap Review - Zoom Workplace", "Zoom"),
            Some("Q3 Roadmap Review".to_string())
        );
    }

    #[test]
    fn truncates_overlong_titles_at_word_boundary() {
        let long = "word ".repeat(40);
        let cleaned = clean_window_title(&long, "Zoom").unwrap();
        assert!(cleaned.chars().count() <= MAX_TITLE_LEN + 1);
        assert!(cleaned.ends_with('…'));
    }

    #[test]
    fn meet_code_shape() {
        assert!(is_meet_code("abc-defg-hij"));
        assert!(!is_meet_code("abc-defg"));
        assert!(!is_meet_code("Sprint-Planning-Q3"));
    }
}
