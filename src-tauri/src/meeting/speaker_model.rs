//! The speaker-embedding model behind local speaker labels: one ~27 MB ONNX
//! file, downloaded on demand (only when "Identify speakers" is on) to
//! `{app_data}/models/speaker/`, checked against a pinned SHA-256 and moved
//! into place only when complete.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};
use specta::Type;
use tauri::{AppHandle, Emitter};

struct Pinned {
    url: &'static str,
    file: &'static str,
    size: u64,
    sha256: &'static str,
    /// An earlier export with the same weights, still good where installed.
    earlier_size: u64,
}

/// WeSpeaker ResNet34-LM (VoxCeleb), the embedding pyannote 3.x uses, in the
/// sherpa-onnx export (Kaldi fbank input, `normalize_samples = 0`).
/// From a fixed commit: the file in the sherpa-onnx GitHub release was replaced
/// in December 2026 (39 bytes of metadata appended), which broke the pin.
const MODEL: Pinned = Pinned {
    url: "https://huggingface.co/csukuangfj/speaker-embedding-models/resolve/7829dca2f727a909e19d85983779c16db91a8f98/wespeaker_en_voxceleb_resnet34_LM.onnx",
    file: "wespeaker_en_voxceleb_resnet34_LM.onnx",
    size: 26_530_589,
    sha256: "ce2c5db3fb2c438f1d58de35577c951bc27ea0d41ef74968de4a480a1a59e39b",
    earlier_size: 26_530_550,
};

#[derive(Clone, Debug, Serialize, Type, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SpeakerModelStatus {
    Missing,
    Downloading { progress: f32 },
    Ready,
    Failed { message: String },
}

static DOWNLOADING: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

fn dir(app: &AppHandle) -> Option<PathBuf> {
    crate::portable::app_data_dir(app)
        .ok()
        .map(|d| d.join("models").join("speaker"))
}

/// The model file, when it is installed.
pub fn installed_path(app: &AppHandle) -> Option<PathBuf> {
    let path = dir(app)?.join(MODEL.file);
    let len = path.metadata().ok()?.len();
    [MODEL.size, MODEL.earlier_size]
        .contains(&len)
        .then_some(path)
}

pub fn status(app: &AppHandle) -> SpeakerModelStatus {
    if installed_path(app).is_some() {
        SpeakerModelStatus::Ready
    } else if DOWNLOADING.load(Ordering::SeqCst) {
        SpeakerModelStatus::Downloading { progress: 0.0 }
    } else if let Some(message) = LAST_ERROR.lock().unwrap().clone() {
        SpeakerModelStatus::Failed { message }
    } else {
        SpeakerModelStatus::Missing
    }
}

fn emit(app: &AppHandle, status: SpeakerModelStatus) {
    let _ = app.emit("speaker-model-status", status);
}

/// Download the model unless it is installed or already downloading.
/// Returns when done; failures are reported through the status.
pub async fn ensure(app: AppHandle) {
    if installed_path(&app).is_some() || DOWNLOADING.swap(true, Ordering::SeqCst) {
        return;
    }
    *LAST_ERROR.lock().unwrap() = None;
    emit(&app, SpeakerModelStatus::Downloading { progress: 0.0 });
    let result = download(&app).await;
    DOWNLOADING.store(false, Ordering::SeqCst);
    match result {
        Ok(()) => {
            log::info!("speaker model installed");
            emit(&app, SpeakerModelStatus::Ready);
        }
        Err(e) => {
            log::warn!("speaker model download failed: {e}");
            *LAST_ERROR.lock().unwrap() = Some(e.clone());
            emit(&app, SpeakerModelStatus::Failed { message: e });
        }
    }
}

/// Start [`ensure`] in the background.
pub fn ensure_in_background(app: &AppHandle) {
    if installed_path(app).is_some() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(ensure(app));
}

async fn download(app: &AppHandle) -> Result<(), String> {
    let dir = dir(app).ok_or("no app data directory")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let partial = dir.join(format!("{}.partial", MODEL.file));
    let response = reqwest::Client::new()
        .get(MODEL.url)
        .send()
        .await
        .map_err(|e| format!("download failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("download failed: HTTP {}", response.status()));
    }
    let mut out = std::fs::File::create(&partial).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut have = 0u64;
    let mut last_emit = 0u64;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("download failed: {e}"))?;
        use std::io::Write;
        out.write_all(&chunk).map_err(|e| e.to_string())?;
        hasher.update(&chunk);
        have += chunk.len() as u64;
        if have - last_emit > MODEL.size / 50 {
            last_emit = have;
            emit(
                app,
                SpeakerModelStatus::Downloading {
                    progress: (have as f32 / MODEL.size as f32).min(1.0),
                },
            );
        }
    }
    drop(out);
    let digest = format!("{:x}", hasher.finalize());
    if have != MODEL.size || digest != MODEL.sha256 {
        let _ = std::fs::remove_file(&partial);
        return Err(format!(
            "downloaded file does not match (size {have}, sha256 {digest})"
        ));
    }
    std::fs::rename(&partial, dir.join(MODEL.file)).map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn get_speaker_model_status(app: AppHandle) -> SpeakerModelStatus {
    status(&app)
}

#[tauri::command]
#[specta::specta]
pub async fn download_speaker_model(app: AppHandle) -> Result<(), String> {
    ensure(app.clone()).await;
    match status(&app) {
        SpeakerModelStatus::Failed { message } => Err(message),
        _ => Ok(()),
    }
}
