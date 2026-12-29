//! Streaming dictation through the Gemini Live API.
//!
//! The batch path is strictly sequential: record, upload, transcribe, paste.
//! For a three-second dictation that is roughly two seconds of upload plus two
//! of model time *after* the user has stopped talking. Streaming removes the
//! wait rather than shrinking it — the audio is transcribed while it is being
//! spoken, so releasing the key only has to drain the tail.
//!
//! Deliberately narrower than [`crate::gemini_live`]'s meeting usage: one
//! audio source, no subtitles, no translation, no session resumption. A
//! dictation is seconds long, so the reconnect machinery a multi-hour meeting
//! needs would only add failure modes here.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::gemini_live::{LiveConfig, LiveMode, LiveSession, LiveTranscript};

/// Longest `finish` waits for the final text after announcing the end of the
/// utterance. It normally follows within a few hundred milliseconds.
const TAIL_TIMEOUT: Duration = Duration::from_millis(2500);

/// A dictation being transcribed as it is spoken.
pub struct DictationLive {
    session: LiveSession,
    /// Finalized fragments, in arrival order.
    committed: Arc<Mutex<Vec<String>>>,
}

impl DictationLive {
    /// Open a streaming session. Returns immediately; the socket connects in
    /// the background, so a slow connect never delays the recording from
    /// starting.
    ///
    /// `language` is the app's selected language, or `"auto"` to let the model
    /// detect — the same contract every other transcription path uses.
    /// `vocabulary` is the user's custom words. `on_text` gets the finished
    /// text and the guess at the rest, for showing while the user speaks.
    pub fn start(
        api_key: String,
        model: String,
        language: &str,
        vocabulary: Vec<String>,
        on_text: impl Fn(&str, &str) + Send + Sync + 'static,
    ) -> Self {
        let language_codes = match language {
            "auto" => Vec::new(),
            // Whisper's Simplified/Traditional split has no meaning here, the
            // same collapse the other cloud paths do.
            "zh-Hans" | "zh-Hant" => vec!["zh".to_string()],
            other => vec![other.to_string()],
        };

        let committed = Arc::new(Mutex::new(Vec::new()));
        let sink = committed.clone();

        let session = LiveSession::start(
            LiveConfig {
                api_key,
                model,
                mode: LiveMode::Transcribe {
                    language_codes,
                    // Verbatim, like the batch dictation path: cleanup would
                    // silently rewrite the words being typed into an editor.
                    smart: false,
                    vocabulary,
                    push_to_talk: true,
                },
            },
            "dictation",
            move |transcript: LiveTranscript| {
                // `interim` is a rolling guess at the current utterance. It is
                // only shown: pasting it would type text that the next message
                // revises.
                let interim = transcript.interim.unwrap_or_default();
                let mut committed = sink.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(text) = transcript.original.filter(|t| !t.trim().is_empty()) {
                    committed.push(text);
                } else if interim.is_empty() {
                    return;
                }
                on_text(&join(&committed), interim.trim());
            },
        );

        Self { session, committed }
    }

    /// Feed captured audio. Cheap and non-blocking — safe to call from the
    /// capture thread.
    pub fn push_audio(&self, frames: &[f32]) {
        self.session.push_audio(frames);
    }

    /// Announce the end of the utterance and return what was transcribed.
    ///
    /// The end has to be announced FIRST: the server only commits the last
    /// sentence once it knows nothing more is coming. (This used to wait for
    /// the text and announce the end afterwards, so every dictation sat out
    /// the full timeout and was then uploaded again from scratch.)
    ///
    /// Empty when nothing arrived within [`TAIL_TIMEOUT`] or audio was lost on
    /// the way; the caller then transcribes the recording it still has.
    pub fn finish(&self) -> String {
        self.session.stop();
        if !self.session.wait_finished(TAIL_TIMEOUT) {
            log::warn!("dictation-live: no end of session within {TAIL_TIMEOUT:?}");
        }
        if self.session.dropped_audio() {
            log::warn!("dictation-live: audio was lost; using the recording instead");
            return String::new();
        }
        join(&self.committed.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Seconds of audio streamed, for usage accounting.
    pub fn audio_seconds(&self) -> u64 {
        self.session.audio_seconds()
    }
}

fn join(fragments: &[String]) -> String {
    fragments
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

// --- Process-wide handle to the in-flight dictation ------------------------
//
// One dictation runs at a time (the coordinator serializes recordings), so a
// single slot is the whole state machine. Kept here rather than in Tauri state
// so the start/stop pair reads as two calls into one module.

static ACTIVE: Mutex<Option<Arc<DictationLive>>> = Mutex::new(None);

fn active_slot() -> std::sync::MutexGuard<'static, Option<Arc<DictationLive>>> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Start streaming if the selected dictation model is the Live one.
///
/// Returns whether a session was started. A missing API key is not an error
/// here: it returns `false` and the recording proceeds down the normal buffered
/// path, whose Gemini client fails with "No Gemini API key set", which the
/// dictation pipeline reports to the user as a `dictation-error`.
///
/// Any session or frame sink left over from an earlier dictation is torn down
/// first. Without that, a stale sink kept streaming a later *local* dictation
/// to Google, and the stale session's text replaced the local transcript.
pub fn begin_if_selected(app: &tauri::AppHandle) -> bool {
    use tauri::Manager;

    abort_active(app);

    let settings = crate::settings::get_settings(app);
    let Some(model) = app
        .try_state::<Arc<crate::managers::model::ModelManager>>()
        .and_then(|mm| mm.get_model_info(&settings.selected_model))
    else {
        return false;
    };
    if !matches!(
        model.engine_type,
        crate::managers::model::EngineType::GeminiLive
    ) {
        return false;
    }

    let api_key = settings.gemini_api_key.trim().to_string();
    if api_key.is_empty() {
        log::warn!("dictation-live: no Gemini API key set; falling back to the buffered path");
        return false;
    }

    let live_model = if model.filename.trim().is_empty() {
        crate::gemini_live::DEFAULT_LIVE_TRANSCRIBE_MODEL.to_string()
    } else {
        model.filename.trim().to_string()
    };

    let overlay_app = app.clone();
    let session = Arc::new(DictationLive::start(
        api_key,
        live_model,
        &settings.selected_language,
        settings.custom_words.clone(),
        move |settled, pending| crate::overlay::show_live_text(&overlay_app, settled, pending),
    ));
    let sink: crate::managers::audio::FrameSink = {
        let session = session.clone();
        Arc::new(move |frames: &[f32]| session.push_audio(frames))
    };

    if let Some(rm) = app.try_state::<Arc<crate::managers::audio::AudioRecordingManager>>() {
        rm.set_frame_sink(sink);
    } else {
        return false;
    }

    *active_slot() = Some(session);
    log::info!("dictation-live: streaming session started");
    true
}

/// Stop the in-flight session and return its transcript, or `None` when no
/// session was running. An empty string means the session produced nothing and
/// the caller should fall back to the buffered path.
pub fn finish_active(app: &tauri::AppHandle) -> Option<String> {
    use tauri::Manager;

    if let Some(rm) = app.try_state::<Arc<crate::managers::audio::AudioRecordingManager>>() {
        rm.clear_frame_sink();
    }
    let session = active_slot().take()?;
    let seconds = session.audio_seconds();
    let text = session.finish();
    log::info!(
        "dictation-live: {} s streamed, {} chars transcribed",
        seconds,
        text.len()
    );
    Some(text)
}

/// Drop the in-flight session without waiting for its tail. Used when the user
/// cancels, where there is no transcript to wait for.
pub fn abort_active(app: &tauri::AppHandle) {
    use tauri::Manager;

    if let Some(rm) = app.try_state::<Arc<crate::managers::audio::AudioRecordingManager>>() {
        rm.clear_frame_sink();
    }
    if let Some(session) = active_slot().take() {
        session.session.stop();
        log::info!("dictation-live: session aborted");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Streams 16 kHz mono WAVs in real time, as the microphone would:
    /// `GEMINI_API_KEY=… LIVE_WAV=a.wav,b.wav cargo test --lib real_dictation_live -- --ignored --nocapture`
    #[test]
    #[ignore = "calls the Gemini Live API"]
    fn real_dictation_live() {
        let key = std::env::var("GEMINI_API_KEY").expect("GEMINI_API_KEY");
        let model = crate::gemini_live::DEFAULT_LIVE_TRANSCRIBE_MODEL;
        for path in std::env::var("LIVE_WAV").expect("LIVE_WAV").split(',') {
            let samples: Vec<f32> = hound::WavReader::open(path)
                .expect("wav")
                .samples::<i16>()
                .map(|s| f32::from(s.expect("sample")) / 32768.0)
                .collect();
            let live = DictationLive::start(key.clone(), model.into(), "tr", Vec::new(), |_, _| {});
            for frame in samples.chunks(480) {
                live.push_audio(frame);
                std::thread::sleep(Duration::from_millis(30));
            }
            let released = std::time::Instant::now();
            let text = live.finish();
            println!(
                "[{:?} after the key was released] {text}",
                released.elapsed()
            );
            assert!(!text.is_empty());
        }
    }
}
