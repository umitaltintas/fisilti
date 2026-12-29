//! Words on the recording overlay while the user is still speaking, for
//! models that only transcribe at the end.
//!
//! A second, tiny model (TinyASR, ~31 MB on disk, CPU) listens along. It has
//! its own copy in memory, so it never holds up the real transcription, and
//! what it writes is only ever shown, never inserted.
//!
//! Only for Turkish, and only once TinyASR has been downloaded.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Manager};

use crate::managers::audio::{AudioRecordingManager, FrameSink};
use crate::managers::model::{ModelManager, TINYASR_MODEL_ID};
use crate::managers::tinyasr::TinyAsrModel;
use crate::settings::{get_settings, OverlayPosition};

/// The model stays in memory this long after the last dictation.
const KEEP_LOADED: Duration = Duration::from_secs(120);

/// 100 ms of audio, the least worth a pass.
const MIN_CHUNK: usize = 1600;

static MODEL: Mutex<Option<Arc<TinyAsrModel>>> = Mutex::new(None);
/// Counts dictations, so a pending unload can tell it is outdated.
static USES: AtomicU64 = AtomicU64::new(0);

/// Start showing words for the recording that is about to begin. Takes the
/// recorder's frame sink; clearing the sink ends the preview.
pub fn begin(app: &AppHandle) {
    let settings = get_settings(app);
    if settings.overlay_position == OverlayPosition::None
        || !(settings.selected_language == "tr" || settings.selected_model == TINYASR_MODEL_ID)
    {
        return;
    }
    let Some(models) = app.try_state::<Arc<ModelManager>>() else {
        return;
    };
    if !models
        .get_model_info(TINYASR_MODEL_ID)
        .is_some_and(|m| m.is_downloaded)
    {
        return;
    }
    let Ok(dir) = models.get_model_path(TINYASR_MODEL_ID) else {
        return;
    };
    let Some(recorder) = app.try_state::<Arc<AudioRecordingManager>>() else {
        return;
    };

    let (tx, rx) = mpsc::channel::<Vec<f32>>();
    let sink: FrameSink = Arc::new(move |frames: &[f32]| {
        let _ = tx.send(frames.to_vec());
    });
    recorder.set_frame_sink(sink);

    let app = app.clone();
    let words = settings.custom_words;
    std::thread::spawn(move || {
        let this_use = USES.fetch_add(1, Ordering::SeqCst) + 1;
        match load(&dir) {
            Ok(model) => {
                if let Err(e) = listen(&app, &model, &words, &rx) {
                    log::warn!("live preview: {e}");
                }
            }
            Err(e) => log::warn!("live preview: model did not load: {e}"),
        }
        std::thread::sleep(KEEP_LOADED);
        if USES.load(Ordering::SeqCst) == this_use {
            *MODEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    });
}

fn load(dir: &std::path::Path) -> anyhow::Result<Arc<TinyAsrModel>> {
    let mut slot = MODEL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(model) = slot.as_ref() {
        return Ok(model.clone());
    }
    let model = Arc::new(TinyAsrModel::load(dir)?);
    *slot = Some(model.clone());
    Ok(model)
}

fn listen(
    app: &AppHandle,
    model: &TinyAsrModel,
    words: &[String],
    rx: &mpsc::Receiver<Vec<f32>>,
) -> anyhow::Result<()> {
    let mut live = model.live(words)?;
    let mut chunk: Vec<f32> = Vec::new();
    // Ends when the sink is cleared, which drops the sender.
    while let Ok(frames) = rx.recv() {
        chunk.extend(frames);
        while let Ok(more) = rx.try_recv() {
            chunk.extend(more);
        }
        if chunk.len() < MIN_CHUNK {
            continue;
        }
        if live.push(&chunk) {
            crate::overlay::show_live_text(app, &live.settled, &live.pending);
        }
        chunk.clear();
    }
    Ok(())
}
