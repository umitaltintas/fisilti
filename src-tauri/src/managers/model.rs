use crate::settings::{get_settings, update_settings};
use anyhow::Result;
use flate2::read::GzDecoder;
use futures_util::StreamExt;
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use specta::Type;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tar::Archive;
use tauri::{AppHandle, Emitter, Manager};

mod multi_file;

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub enum EngineType {
    Whisper,
    Parakeet,
    Moonshine,
    MoonshineStreaming,
    SenseVoice,
    GigaAM,
    Canary,
    /// Qwen3-ASR, a speech LLM (audio encoder + Qwen3 decoder) run locally
    /// over ONNX. Downloaded as loose files, see `model/multi_file.rs`.
    Qwen3Asr,
    /// Streaming Zipformer2 transducer in the sherpa-onnx layout (mihu).
    Zipformer,
    /// TinyASR (GPL-3.0). Only works in builds with the `tinyasr` feature.
    TinyAsr,
    /// Cloud transcription via OpenRouter using an audio-capable **chat** model
    /// (e.g. `google/gemini-2.5-flash-lite`) and the chat-completions endpoint.
    /// Not downloaded: `url`/`sha256` are `None`, `is_downloaded` is always
    /// `true`, and `filename` carries the OpenRouter model slug instead of a
    /// path. The OpenRouter API key is reused from the post-processing settings.
    OpenRouter,
    /// Cloud transcription via OpenRouter using a dedicated **ASR** model (e.g.
    /// `openai/whisper-1`, `openai/gpt-4o-transcribe`) and the
    /// `/audio/transcriptions` endpoint — verbatim speech-to-text. Same
    /// not-downloaded/`filename`-as-slug conventions as [`EngineType::OpenRouter`].
    OpenRouterAsr,
    /// Cloud transcription straight from Google's Gemini API (not through
    /// OpenRouter), using the same batch endpoint the meeting finalize pass
    /// uses. Authenticated with `gemini_api_key` rather than the OpenRouter
    /// key; `filename` carries the bare Gemini model id.
    ///
    /// This is the only cloud engine that can attribute speakers and stream
    /// live, which is why meetings can drive it beyond plain transcription.
    Gemini,
    /// Streaming transcription over Gemini's Live API (WebSocket), fed while
    /// the user is still speaking. Same key and slug-in-filename conventions as
    /// [`EngineType::Gemini`], but it never goes through `transcribe()`: the
    /// text already exists when the recording stops.
    GeminiLive,
}

/// Catalogue id of the direct-Gemini entry. Referenced by the settings
/// migration that moves pre-existing "finalize with Gemini" users onto it.
pub const GEMINI_MODEL_ID: &str = "gemini-transcribe";

/// Catalogue id of the local Qwen3-ASR 1.7B entry.
pub const QWEN3_ASR_MODEL_ID: &str = "qwen3-asr-1.7b";

/// Catalogue ids of the Turkish models.
pub const BITIG_MODEL_ID: &str = "bitig-large-v1.0";
pub const TURKMED_MODEL_ID: &str = "turkmedstt-general";
pub const MIHU_MODEL_ID: &str = "mihu-turkish-stt-66m-v2";
pub const TINYASR_MODEL_ID: &str = "tinyasr-tr-az";

/// Catalogue id of the streaming-Gemini entry.
pub const GEMINI_LIVE_MODEL_ID: &str = "gemini-transcribe-live";

impl EngineType {
    /// Whether this engine runs in the cloud. Cloud engines share the "not
    /// downloaded, slug-in-filename, no local path, skip idle-unload" handling;
    /// they differ only in which endpoint and which API key they use.
    pub fn is_cloud(&self) -> bool {
        matches!(
            self,
            EngineType::OpenRouter
                | EngineType::OpenRouterAsr
                | EngineType::Gemini
                | EngineType::GeminiLive
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub filename: String,
    pub url: Option<String>,
    pub sha256: Option<String>,
    pub size_mb: u64,
    pub is_downloaded: bool,
    pub is_downloading: bool,
    pub partial_size: u64,
    pub is_directory: bool,
    pub engine_type: EngineType,
    pub accuracy_score: f32,        // 0.0 to 1.0, higher is more accurate
    pub speed_score: f32,           // 0.0 to 1.0, higher is faster
    pub supports_translation: bool, // Whether the model supports translating to English
    pub is_recommended: bool,       // Whether this is the recommended model for new users
    pub supported_languages: Vec<String>, // Languages this model can transcribe
    pub supports_language_selection: bool, // Whether the user can explicitly pick a language
    pub is_custom: bool,            // Whether this is a user-provided custom model
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct DownloadProgress {
    pub model_id: String,
    pub downloaded: u64,
    pub total: u64,
    pub percentage: f64,
}

/// The models offered in the catalogue. The rest stay defined (and keep
/// working for anyone who has them) but are not listed: most of them are
/// English-only or weak on Turkish, and a long list made the good options hard
/// to find.
///
/// The two OpenRouter ASR entries won a 29-model comparison on a 14-minute
/// Turkish TEDx talk against its human subtitles (Nov 2026): Gemini 3.5
/// Transcribe was the most accurate (4.3 % WER, ~$0.35/h), MAI-Transcribe 2
/// nearly as good (5.1 %) at a third of the price (~$0.10/h) and among the
/// fastest (14 min of audio in ~6 s). Hosted Whisper large-v3 scored 8.0 %,
/// Nemotron 3.5 Transcribe 12–13.5 %.
const CURATED_MODEL_IDS: &[&str] = &[
    "large",
    "turbo",
    BITIG_MODEL_ID,
    TURKMED_MODEL_ID,
    MIHU_MODEL_ID,
    TINYASR_MODEL_ID,
    GEMINI_MODEL_ID,
    GEMINI_LIVE_MODEL_ID,
    MAI_TRANSCRIBE_MODEL_ID,
    GEMINI_TRANSCRIBE_OPENROUTER_MODEL_ID,
];

/// Catalogue id of NVIDIA Nemotron 3.5 Transcribe (OpenRouter ASR).
pub const NEMOTRON_TRANSCRIBE_MODEL_ID: &str = "openrouter-asr-nemotron-transcribe";
/// Catalogue id of Microsoft MAI-Transcribe 2 (OpenRouter ASR).
pub const MAI_TRANSCRIBE_MODEL_ID: &str = "openrouter-asr-mai-transcribe-2";
/// Catalogue id of Google Gemini 3.5 Transcribe through OpenRouter's ASR
/// endpoint (not the direct-to-Google Gemini engine).
pub const GEMINI_TRANSCRIBE_OPENROUTER_MODEL_ID: &str = "openrouter-asr-gemini-3.5-transcribe";

/// Drop every catalogue entry that is not curated, custom, in use (`in_use`
/// ids) or already on disk (`on_disk`).
fn prune_catalog(
    models: &mut HashMap<String, ModelInfo>,
    in_use: &[&str],
    on_disk: impl Fn(&ModelInfo) -> bool,
) {
    models.retain(|id, m| {
        CURATED_MODEL_IDS.contains(&id.as_str())
            || m.is_custom
            || in_use.contains(&id.as_str())
            || on_disk(m)
    });
}

/// Copy `from` to `to` through a temporary sibling that is renamed into place,
/// so an interrupted copy never leaves a truncated file under the final name
/// (which every later check would take for a complete model).
fn copy_atomically(from: &Path, to: &Path) -> std::io::Result<()> {
    let file_name = to
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = to.with_file_name(format!("{file_name}.copying"));
    let result = fs::copy(from, &tmp).and_then(|_| fs::rename(&tmp, to));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Remove `model_id`'s cancel flag, but only if it is still `flag`: a newer
/// download of the same model may have registered its own since, and that one
/// must stay cancellable.
fn remove_own_cancel_flag(
    cancel_flags: &Mutex<HashMap<String, Arc<AtomicBool>>>,
    model_id: &str,
    flag: &Arc<AtomicBool>,
) {
    let mut flags = cancel_flags.lock().unwrap_or_else(|e| e.into_inner());
    if flags.get(model_id).is_some_and(|f| Arc::ptr_eq(f, flag)) {
        flags.remove(model_id);
    }
}

/// RAII guard that cleans up download state (`is_downloading` flag and cancel flag)
/// when dropped. This ensures consistent cleanup on every exit path without
/// requiring manual cleanup at each `?` or `return Err`.
struct DownloadCleanup<'a> {
    available_models: &'a Mutex<HashMap<String, ModelInfo>>,
    cancel_flags: &'a Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    model_id: String,
    /// This download's own flag; see [`remove_own_cancel_flag`].
    flag: Arc<AtomicBool>,
}

impl<'a> Drop for DownloadCleanup<'a> {
    fn drop(&mut self) {
        {
            let mut models = self
                .available_models
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(model) = models.get_mut(self.model_id.as_str()) {
                model.is_downloading = false;
            }
        }
        remove_own_cancel_flag(self.cancel_flags, &self.model_id, &self.flag);
    }
}

/// What the server said about a resumed (`Range`) request.
#[derive(Debug, PartialEq, Eq)]
enum ResumeOutcome {
    /// 206: append the body to the partial file.
    Continue,
    /// 200: the server ignored the range; start over.
    Restart,
    /// 416 and the partial already holds the whole file: just verify it.
    AlreadyComplete,
    /// 416 for any other reason (partial larger than the file, or a server that
    /// does not say how large the file is): the partial cannot be trusted.
    DiscardPartial,
}

/// Interpret the response to a request that asked to resume from `resume_from`
/// bytes. `content_range` is the raw `Content-Range` header, which a 416
/// carries as `bytes */<total>`.
fn classify_resume(status: u16, resume_from: u64, content_range: Option<&str>) -> ResumeOutcome {
    match status {
        200 => ResumeOutcome::Restart,
        416 => {
            let total = content_range
                .and_then(|v| v.trim().strip_prefix("bytes */"))
                .and_then(|t| t.trim().parse::<u64>().ok());
            if total == Some(resume_from) {
                ResumeOutcome::AlreadyComplete
            } else {
                ResumeOutcome::DiscardPartial
            }
        }
        _ => ResumeOutcome::Continue,
    }
}

/// Longest a download may go without receiving a byte before it is abandoned
/// (the partial is kept, so retrying resumes).
const DOWNLOAD_STALL_TIMEOUT: Duration = Duration::from_secs(60);

pub struct ModelManager {
    app_handle: AppHandle,
    models_dir: PathBuf,
    available_models: Mutex<HashMap<String, ModelInfo>>,
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    extracting_models: Arc<Mutex<HashSet<String>>>,
}

impl ModelManager {
    pub fn new(app_handle: &AppHandle) -> Result<Self> {
        // Create models directory in app data
        let models_dir = crate::portable::app_data_dir(app_handle)
            .map_err(|e| anyhow::anyhow!("Failed to get app data dir: {}", e))?
            .join("models");

        if !models_dir.exists() {
            fs::create_dir_all(&models_dir)?;
        }

        let mut available_models = HashMap::new();

        // Whisper supported languages (99 languages from tokenizer)
        // Including zh-Hans and zh-Hant variants to match frontend language codes
        let whisper_languages: Vec<String> = vec![
            "en", "zh", "zh-Hans", "zh-Hant", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl",
            "ca", "nl", "ar", "sv", "it", "id", "hi", "fi", "vi", "he", "uk", "el", "ms", "cs",
            "ro", "da", "hu", "ta", "no", "th", "ur", "hr", "bg", "lt", "la", "mi", "ml", "cy",
            "sk", "te", "fa", "lv", "bn", "sr", "az", "sl", "kn", "et", "mk", "br", "eu", "is",
            "hy", "ne", "mn", "bs", "kk", "sq", "sw", "gl", "mr", "pa", "si", "km", "sn", "yo",
            "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am", "yi", "lo", "uz", "fo", "ht",
            "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln",
            "ha", "ba", "jw", "su", "yue",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        // --- Cloud models (OpenRouter) -------------------------------------
        // These require an internet connection and the user's OpenRouter API
        // key (reused from the post-processing provider settings). They are
        // never downloaded: `filename` holds the OpenRouter model slug and
        // `is_downloaded` is forced to `true` so they are always selectable.
        // Gemini handles a very wide range of languages (incl. Turkish), so we
        // advertise the full Whisper language set for language selection.
        available_models.insert(
            "openrouter-gemini-2.5-flash-lite".to_string(),
            ModelInfo {
                id: "openrouter-gemini-2.5-flash-lite".to_string(),
                name: "Gemini 2.5 Flash-Lite (Cloud)".to_string(),
                description:
                    "Cloud transcription via OpenRouter. Needs an API key. Cheapest, great for Turkish."
                        .to_string(),
                filename: "google/gemini-2.5-flash-lite".to_string(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::OpenRouter,
                accuracy_score: 0.90,
                speed_score: 0.55,
                supports_translation: true,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        available_models.insert(
            "openrouter-gemini-2.5-flash".to_string(),
            ModelInfo {
                id: "openrouter-gemini-2.5-flash".to_string(),
                name: "Gemini 2.5 Flash (Cloud)".to_string(),
                description:
                    "Cloud transcription via OpenRouter. Needs an API key. Higher accuracy, costs more."
                        .to_string(),
                filename: "google/gemini-2.5-flash".to_string(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::OpenRouter,
                accuracy_score: 0.95,
                speed_score: 0.45,
                supports_translation: true,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Custom cloud entry: the user types any OpenRouter model slug in
        // Settings → Models. The slug is read from `openrouter_custom_model` at
        // transcription time, so `filename` is intentionally empty here.
        available_models.insert(
            "openrouter-custom".to_string(),
            ModelInfo {
                id: "openrouter-custom".to_string(),
                name: "Custom OpenRouter model".to_string(),
                description:
                    "Use any OpenRouter model. Enter its slug in Settings → Models. Needs an API key."
                        .to_string(),
                filename: String::new(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::OpenRouter,
                accuracy_score: 0.0,
                speed_score: 0.0,
                supports_translation: true,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // --- Cloud ASR models (OpenRouter /audio/transcriptions) -----------
        // Dedicated speech-to-text models (verbatim), as opposed to the chat
        // models above. Same not-downloaded / slug-in-filename conventions.
        available_models.insert(
            "openrouter-asr-gpt-4o-mini-transcribe".to_string(),
            ModelInfo {
                id: "openrouter-asr-gpt-4o-mini-transcribe".to_string(),
                name: "GPT-4o Mini Transcribe (Cloud)".to_string(),
                description:
                    "Dedicated cloud ASR via OpenRouter. Verbatim, cheap. Needs an API key."
                        .to_string(),
                filename: "openai/gpt-4o-mini-transcribe".to_string(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::OpenRouterAsr,
                accuracy_score: 0.90,
                speed_score: 0.6,
                supports_translation: false,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        available_models.insert(
            "openrouter-asr-whisper".to_string(),
            ModelInfo {
                id: "openrouter-asr-whisper".to_string(),
                name: "Whisper (Cloud)".to_string(),
                description:
                    "Dedicated cloud ASR via OpenRouter (whisper-1). Verbatim. Needs an API key."
                        .to_string(),
                filename: "openai/whisper-1".to_string(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::OpenRouterAsr,
                accuracy_score: 0.85,
                speed_score: 0.6,
                supports_translation: false,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Microsoft MAI-Transcribe 2: 5.1 % WER on the Turkish TEDx test,
        // ~$0.10 per audio hour, among the fastest. Word timestamps,
        // keyterms and server-side diarization on OpenRouter.
        available_models.insert(
            MAI_TRANSCRIBE_MODEL_ID.to_string(),
            ModelInfo {
                id: MAI_TRANSCRIBE_MODEL_ID.to_string(),
                name: "MAI-Transcribe 2 (Cloud)".to_string(),
                description:
                    "Microsoft's speech model via OpenRouter. Accurate on Turkish, very fast, cheap. Needs an API key."
                        .to_string(),
                filename: "microsoft/mai-transcribe-2".to_string(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::OpenRouterAsr,
                accuracy_score: 0.95,
                speed_score: 0.9,
                supports_translation: false,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Google Gemini 3.5 Transcribe through OpenRouter: the most accurate
        // on the Turkish TEDx test (4.3 % WER), ~$0.35 per audio hour.
        available_models.insert(
            GEMINI_TRANSCRIBE_OPENROUTER_MODEL_ID.to_string(),
            ModelInfo {
                id: GEMINI_TRANSCRIBE_OPENROUTER_MODEL_ID.to_string(),
                name: "Gemini 3.5 Transcribe (Cloud)".to_string(),
                description:
                    "Google's speech model via OpenRouter. The most accurate on Turkish. Needs an API key."
                        .to_string(),
                filename: "google/gemini-3.5-transcribe".to_string(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::OpenRouterAsr,
                accuracy_score: 0.97,
                speed_score: 0.75,
                supports_translation: false,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // NVIDIA Nemotron 3.5 Transcribe (34B MoE, ~4B active), ~$0.06–0.12
        // per audio hour. Weaker on Turkish than its FLEURS score (6.8 %)
        // suggests: 12–13.5 % WER against the human subtitles of a 14-minute
        // TEDx talk, behind hosted Whisper large-v3 (8 %).
        available_models.insert(
            NEMOTRON_TRANSCRIBE_MODEL_ID.to_string(),
            ModelInfo {
                id: NEMOTRON_TRANSCRIBE_MODEL_ID.to_string(),
                name: "Nemotron 3.5 Transcribe (Cloud)".to_string(),
                description: "NVIDIA's speech model via OpenRouter. Cheap. Needs an API key."
                    .to_string(),
                filename: "nvidia/nemotron-3.5-transcribe".to_string(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::OpenRouterAsr,
                accuracy_score: 0.95,
                speed_score: 0.8,
                supports_translation: false,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Custom ASR entry: user types any OpenRouter ASR slug. Shares the
        // `openrouter_custom_model` setting with the chat custom entry (only one
        // model is active at a time), and `filename` is empty so the slug is read
        // from settings at transcription time.
        available_models.insert(
            "openrouter-asr-custom".to_string(),
            ModelInfo {
                id: "openrouter-asr-custom".to_string(),
                name: "Custom OpenRouter ASR model".to_string(),
                description:
                    "Use any OpenRouter ASR model. Enter its slug in Settings → Models. Needs an API key."
                        .to_string(),
                filename: String::new(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::OpenRouterAsr,
                accuracy_score: 0.0,
                speed_score: 0.0,
                supports_translation: false,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // --- Cloud models (Google Gemini, direct) --------------------------
        // Same not-downloaded/slug-in-filename conventions as the OpenRouter
        // entries above, but authenticated with `gemini_api_key` and talking to
        // Google directly. Listing it here is what makes Gemini selectable for
        // dictation instead of being reachable only from the meeting settings.
        available_models.insert(
            GEMINI_MODEL_ID.to_string(),
            ModelInfo {
                id: GEMINI_MODEL_ID.to_string(),
                name: "Gemini Transcribe (Google)".to_string(),
                description:
                    "Cloud transcription direct from Google. Needs a Gemini API key. Very accurate, handles accents and mixed languages."
                        .to_string(),
                filename: crate::gemini_transcribe::DEFAULT_BATCH_TRANSCRIBE_MODEL.to_string(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Gemini,
                accuracy_score: 0.95,
                speed_score: 0.5,
                supports_translation: false,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Streaming sibling of the entry above. Transcribes while you speak
        // rather than uploading on stop, which is most of the wait on a short
        // dictation. Costs more per minute and commits incrementally, so the
        // batch entry stays the accuracy choice.
        available_models.insert(
            GEMINI_LIVE_MODEL_ID.to_string(),
            ModelInfo {
                id: GEMINI_LIVE_MODEL_ID.to_string(),
                name: "Gemini Live Transcribe (Google)".to_string(),
                description:
                    "Streams to Google while you speak, so the text is ready when you stop. Needs a Gemini API key. Fastest cloud option; costs more than the batch model."
                        .to_string(),
                filename: crate::gemini_live::DEFAULT_LIVE_TRANSCRIBE_MODEL.to_string(),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: true,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::GeminiLive,
                accuracy_score: 0.90,
                speed_score: 0.95,
                supports_translation: false,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // TODO this should be read from a JSON file or something..
        available_models.insert(
            "small".to_string(),
            ModelInfo {
                id: "small".to_string(),
                name: "Whisper Small".to_string(),
                description: "Fast and fairly accurate.".to_string(),
                filename: "ggml-small.bin".to_string(),
                url: Some(
                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin"
                        .to_string(),
                ),
                sha256: Some(
                    "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b".to_string(),
                ),
                size_mb: 487,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Whisper,
                accuracy_score: 0.60,
                speed_score: 0.85,
                supports_translation: true,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Add downloadable models
        available_models.insert(
            "medium".to_string(),
            ModelInfo {
                id: "medium".to_string(),
                name: "Whisper Medium".to_string(),
                description: "Good accuracy, medium speed".to_string(),
                filename: "whisper-medium-q4_1.bin".to_string(),
                url: Some("https://blob.handy.computer/whisper-medium-q4_1.bin".to_string()),
                sha256: Some(
                    "79283fc1f9fe12ca3248543fbd54b73292164d8df5a16e095e2bceeaaabddf57".to_string(),
                ),
                size_mb: 492, // Approximate size
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Whisper,
                accuracy_score: 0.75,
                speed_score: 0.60,
                supports_translation: true,
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        available_models.insert(
            "turbo".to_string(),
            ModelInfo {
                id: "turbo".to_string(),
                name: "Whisper Turbo".to_string(),
                description: "Balanced accuracy and speed.".to_string(),
                filename: "ggml-large-v3-turbo.bin".to_string(),
                url: Some("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin".to_string()),
                sha256: Some(
                    "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69".to_string(),
                ),
                size_mb: 1600, // Approximate size
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Whisper,
                accuracy_score: 0.80,
                speed_score: 0.40,
                supports_translation: false, // Turbo doesn't support translation
                is_recommended: false,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        available_models.insert(
            "large".to_string(),
            ModelInfo {
                id: "large".to_string(),
                name: "Whisper Large".to_string(),
                description: "Good accuracy, but slow.".to_string(),
                filename: "ggml-large-v3-q5_0.bin".to_string(),
                url: Some("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-q5_0.bin".to_string()),
                sha256: Some(
                    "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1".to_string(),
                ),
                size_mb: 1100, // Approximate size
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Whisper,
                accuracy_score: 0.85,
                speed_score: 0.30,
                supports_translation: true,
                is_recommended: true,
                supported_languages: whisper_languages.clone(),
                supports_language_selection: true,
                is_custom: false,
            },
        );

        available_models.insert(
            "breeze-asr".to_string(),
            ModelInfo {
                id: "breeze-asr".to_string(),
                name: "Breeze ASR".to_string(),
                description: "Optimized for Taiwanese Mandarin. Code-switching support."
                    .to_string(),
                filename: "breeze-asr-q5_k.bin".to_string(),
                url: Some("https://blob.handy.computer/breeze-asr-q5_k.bin".to_string()),
                sha256: Some(
                    "8efbf0ce8a3f50fe332b7617da787fb81354b358c288b008d3bdef8359df64c6".to_string(),
                ),
                size_mb: 1080,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Whisper,
                accuracy_score: 0.85,
                speed_score: 0.35,
                supports_translation: false,
                is_recommended: false,
                supported_languages: whisper_languages,
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Add NVIDIA Parakeet models (directory-based)
        available_models.insert(
            "parakeet-tdt-0.6b-v2".to_string(),
            ModelInfo {
                id: "parakeet-tdt-0.6b-v2".to_string(),
                name: "Parakeet V2".to_string(),
                description: "English only. The best model for English speakers.".to_string(),
                filename: "parakeet-tdt-0.6b-v2-int8".to_string(), // Directory name
                url: Some("https://blob.handy.computer/parakeet-v2-int8.tar.gz".to_string()),
                sha256: Some(
                    "ac9b9429984dd565b25097337a887bb7f0f8ac393573661c651f0e7d31563991".to_string(),
                ),
                size_mb: 473, // Approximate size for int8 quantized model
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::Parakeet,
                accuracy_score: 0.85,
                speed_score: 0.85,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec!["en".to_string()],
                supports_language_selection: false,
                is_custom: false,
            },
        );

        // Parakeet V3 supported languages (25 EU languages + Russian/Ukrainian):
        // bg, hr, cs, da, nl, en, et, fi, fr, de, el, hu, it, lv, lt, mt, pl, pt, ro, sk, sl, es, sv, ru, uk
        let parakeet_v3_languages: Vec<String> = vec![
            "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv",
            "lt", "mt", "pl", "pt", "ro", "sk", "sl", "es", "sv", "ru", "uk",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        available_models.insert(
            "parakeet-tdt-0.6b-v3".to_string(),
            ModelInfo {
                id: "parakeet-tdt-0.6b-v3".to_string(),
                name: "Parakeet V3".to_string(),
                description: "Fast and accurate. Supports 25 European languages.".to_string(),
                filename: "parakeet-tdt-0.6b-v3-int8".to_string(), // Directory name
                url: Some("https://blob.handy.computer/parakeet-v3-int8.tar.gz".to_string()),
                sha256: Some(
                    "43d37191602727524a7d8c6da0eef11c4ba24320f5b4730f1a2497befc2efa77".to_string(),
                ),
                size_mb: 478, // Approximate size for int8 quantized model
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::Parakeet,
                accuracy_score: 0.80,
                speed_score: 0.85,
                supports_translation: false,
                is_recommended: false,
                supported_languages: parakeet_v3_languages,
                supports_language_selection: false,
                is_custom: false,
            },
        );

        available_models.insert(
            "moonshine-base".to_string(),
            ModelInfo {
                id: "moonshine-base".to_string(),
                name: "Moonshine Base".to_string(),
                description: "Very fast, English only. Handles accents well.".to_string(),
                filename: "moonshine-base".to_string(),
                url: Some("https://blob.handy.computer/moonshine-base.tar.gz".to_string()),
                sha256: Some(
                    "04bf6ab012cfceebd4ac7cf88c1b31d027bbdd3cd704649b692e2e935236b7e8".to_string(),
                ),
                size_mb: 58,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::Moonshine,
                accuracy_score: 0.70,
                speed_score: 0.90,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec!["en".to_string()],
                supports_language_selection: false,
                is_custom: false,
            },
        );

        available_models.insert(
            "moonshine-tiny-streaming-en".to_string(),
            ModelInfo {
                id: "moonshine-tiny-streaming-en".to_string(),
                name: "Moonshine V2 Tiny".to_string(),
                description: "Ultra-fast, English only".to_string(),
                filename: "moonshine-tiny-streaming-en".to_string(),
                url: Some(
                    "https://blob.handy.computer/moonshine-tiny-streaming-en.tar.gz".to_string(),
                ),
                sha256: Some(
                    "465addcfca9e86117415677dfdc98b21edc53537210333a3ecdb58509a80abaf".to_string(),
                ),
                size_mb: 31,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::MoonshineStreaming,
                accuracy_score: 0.55,
                speed_score: 0.95,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec!["en".to_string()],
                supports_language_selection: false,
                is_custom: false,
            },
        );

        available_models.insert(
            "moonshine-small-streaming-en".to_string(),
            ModelInfo {
                id: "moonshine-small-streaming-en".to_string(),
                name: "Moonshine V2 Small".to_string(),
                description: "Fast, English only. Good balance of speed and accuracy.".to_string(),
                filename: "moonshine-small-streaming-en".to_string(),
                url: Some(
                    "https://blob.handy.computer/moonshine-small-streaming-en.tar.gz".to_string(),
                ),
                sha256: Some(
                    "dbb3e1c1832bd88a4ac712f7449a136cc2c9a18c5fe33a12ed1b7cb1cfe9cdd5".to_string(),
                ),
                size_mb: 100,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::MoonshineStreaming,
                accuracy_score: 0.65,
                speed_score: 0.90,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec!["en".to_string()],
                supports_language_selection: false,
                is_custom: false,
            },
        );

        available_models.insert(
            "moonshine-medium-streaming-en".to_string(),
            ModelInfo {
                id: "moonshine-medium-streaming-en".to_string(),
                name: "Moonshine V2 Medium".to_string(),
                description: "English only. High quality.".to_string(),
                filename: "moonshine-medium-streaming-en".to_string(),
                url: Some(
                    "https://blob.handy.computer/moonshine-medium-streaming-en.tar.gz".to_string(),
                ),
                sha256: Some(
                    "07a66f3bff1c77e75a2f637e5a263928a08baae3c29c4c053fc968a9a9373d13".to_string(),
                ),
                size_mb: 192,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::MoonshineStreaming,
                accuracy_score: 0.75,
                speed_score: 0.80,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec!["en".to_string()],
                supports_language_selection: false,
                is_custom: false,
            },
        );

        // SenseVoice supported languages
        let sense_voice_languages: Vec<String> =
            vec!["zh", "zh-Hans", "zh-Hant", "en", "yue", "ja", "ko"]
                .into_iter()
                .map(String::from)
                .collect();

        available_models.insert(
            "sense-voice-int8".to_string(),
            ModelInfo {
                id: "sense-voice-int8".to_string(),
                name: "SenseVoice".to_string(),
                description: "Very fast. Chinese, English, Japanese, Korean, Cantonese."
                    .to_string(),
                filename: "sense-voice-int8".to_string(),
                url: Some("https://blob.handy.computer/sense-voice-int8.tar.gz".to_string()),
                sha256: Some(
                    "171d611fe5d353a50bbb741b6f3ef42559b1565685684e9aa888ef563ba3e8a4".to_string(),
                ),
                size_mb: 160,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::SenseVoice,
                accuracy_score: 0.65,
                speed_score: 0.95,
                supports_translation: false,
                is_recommended: false,
                supported_languages: sense_voice_languages,
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // GigaAM v3 supported languages
        let gigaam_languages: Vec<String> = vec!["ru"].into_iter().map(String::from).collect();

        available_models.insert(
            "gigaam-v3-e2e-ctc".to_string(),
            ModelInfo {
                id: "gigaam-v3-e2e-ctc".to_string(),
                name: "GigaAM v3".to_string(),
                description: "Russian speech recognition. Fast and accurate.".to_string(),
                filename: "giga-am-v3-int8".to_string(),
                url: Some("https://blob.handy.computer/giga-am-v3-int8.tar.gz".to_string()),
                sha256: Some(
                    "d872462268430db140b69b72e0fc4b787b194c1dbe51b58de39444d55b6da45b".to_string(),
                ),
                size_mb: 152,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::GigaAM,
                accuracy_score: 0.85,
                speed_score: 0.75,
                supports_translation: false,
                is_recommended: false,
                supported_languages: gigaam_languages,
                supports_language_selection: false,
                is_custom: false,
            },
        );

        // Canary 180m Flash supported languages (4 languages)
        let canary_flash_languages: Vec<String> = vec!["en", "de", "es", "fr"]
            .into_iter()
            .map(String::from)
            .collect();

        available_models.insert(
            "canary-180m-flash".to_string(),
            ModelInfo {
                id: "canary-180m-flash".to_string(),
                name: "Canary 180M Flash".to_string(),
                description: "Very fast. English, German, Spanish, French. Supports translation."
                    .to_string(),
                filename: "canary-180m-flash".to_string(),
                url: Some("https://blob.handy.computer/canary-180m-flash.tar.gz".to_string()),
                sha256: Some(
                    "6d9cfca6118b296e196eaedc1c8fa9788305a7b0f1feafdb6dc91932ab6e53f7".to_string(),
                ),
                size_mb: 146,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::Canary,
                accuracy_score: 0.75,
                speed_score: 0.85,
                supports_translation: true,
                is_recommended: false,
                supported_languages: canary_flash_languages,
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Canary 1B v2 supported languages (25 EU languages)
        let canary_1b_languages: Vec<String> = vec![
            "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv",
            "lt", "mt", "pl", "pt", "ro", "sk", "sl", "es", "sv", "ru", "uk",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        available_models.insert(
            "canary-1b-v2".to_string(),
            ModelInfo {
                id: "canary-1b-v2".to_string(),
                name: "Canary 1B v2".to_string(),
                description: "Accurate multilingual. 25 European languages. Supports translation."
                    .to_string(),
                filename: "canary-1b-v2".to_string(),
                url: Some("https://blob.handy.computer/canary-1b-v2.tar.gz".to_string()),
                sha256: Some(
                    "02305b2a25f9cf3e7deaffa7f94df00efa44f442cd55c101c2cb9c000f904666".to_string(),
                ),
                size_mb: 692,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::Canary,
                accuracy_score: 0.85,
                speed_score: 0.70,
                supports_translation: true,
                is_recommended: false,
                supported_languages: canary_1b_languages,
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Qwen3-ASR 1.7B: a speech LLM. Most accurate local option, and it
        // detects the language itself; slower and heavier than the CTC/TDT
        // models. Downloaded file by file from Hugging Face (no archive).
        let qwen3_asr_languages: Vec<String> = vec![
            "ar", "yue", "zh-Hans", "zh-Hant", "cs", "da", "nl", "en", "tl", "fi", "fr", "de",
            "el", "hi", "hu", "id", "it", "ja", "ko", "mk", "ms", "fa", "pl", "pt", "ro", "ru",
            "es", "sv", "th", "tr", "vi",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        available_models.insert(
            QWEN3_ASR_MODEL_ID.to_string(),
            ModelInfo {
                id: QWEN3_ASR_MODEL_ID.to_string(),
                name: "Qwen3-ASR 1.7B".to_string(),
                description:
                    "Multilingual speech LLM, strongest in Chinese and English. 30 languages, auto-detects the language. Needs ~3 GB RAM."
                        .to_string(),
                filename: QWEN3_ASR_MODEL_ID.to_string(),
                url: Some(multi_file::QWEN3_ASR_1_7B.base.to_string()),
                sha256: None,
                size_mb: multi_file::QWEN3_ASR_1_7B.total_size() / 1_000_000,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::Qwen3Asr,
                accuracy_score: 0.92,
                speed_score: 0.45,
                supports_translation: false,
                is_recommended: false,
                supported_languages: qwen3_asr_languages,
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // --- Turkish models ------------------------------------------------
        // Compared on Turkish dictation, read text, broadcast audio and
        // Turkish sentences with English developer terms; see CLAUDE.md.
        available_models.insert(
            BITIG_MODEL_ID.to_string(),
            ModelInfo {
                id: BITIG_MODEL_ID.to_string(),
                name: "Bitig Large".to_string(),
                description:
                    "Whisper Large tuned for Turkish. Best local choice for Turkish mixed with English terms."
                        .to_string(),
                filename: "ggml-bitig-large-v1.0-q5_0.bin".to_string(),
                url: Some("https://huggingface.co/turkish-sa-asr/bitig-large-v1.0/resolve/6c33b0f0d82c4822eaf6ec9258ef37c494d85ec3/ggml/ggml-bitig-large-v1.0-q5_0.bin".to_string()),
                sha256: Some("ce454dcd9527d0fb17a081f360b5dea4c1d04d3b99a91db82643feae067e0130".to_string()),
                size_mb: 1081,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Whisper,
                accuracy_score: 0.90,
                speed_score: 0.30,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec!["tr".to_string()],
                supports_language_selection: true,
                is_custom: false,
            },
        );

        available_models.insert(
            TURKMED_MODEL_ID.to_string(),
            ModelInfo {
                id: TURKMED_MODEL_ID.to_string(),
                name: "TurkMedSTT General".to_string(),
                description:
                    "Whisper Large tuned for Turkish. Most accurate on plain Turkish and noisy recordings, weaker on English terms."
                        .to_string(),
                filename: "ggml-whisper-large-v3-turkish-general-q5_0.bin".to_string(),
                url: Some("https://huggingface.co/JoaoZaokk/whisper-large-v3-turkish-general-ggml/resolve/cab74e1a64aeb9afbbdda609932af8264e8424b4/ggml-whisper-large-v3-turkish-general-q5_0.bin".to_string()),
                sha256: Some("d4c8894a0c46c0ee5ef067ae981b415c7683721c52b2bc54308895a8f7f240eb".to_string()),
                size_mb: 1081,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Whisper,
                accuracy_score: 0.92,
                speed_score: 0.30,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec!["tr".to_string()],
                supports_language_selection: true,
                is_custom: false,
            },
        );

        available_models.insert(
            MIHU_MODEL_ID.to_string(),
            ModelInfo {
                id: MIHU_MODEL_ID.to_string(),
                name: "mihu Turkish STT".to_string(),
                description:
                    "Turkish only. Small and very fast without a GPU; writes numbers as words and garbles English terms. Powered by mihu (mihu Community License)."
                        .to_string(),
                filename: MIHU_MODEL_ID.to_string(),
                url: Some(multi_file::MIHU_TURKISH.base.to_string()),
                sha256: None,
                size_mb: multi_file::MIHU_TURKISH.total_size() / 1_000_000,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::Zipformer,
                accuracy_score: 0.88,
                speed_score: 0.85,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec!["tr".to_string()],
                supports_language_selection: false,
                is_custom: false,
            },
        );

        #[cfg(feature = "tinyasr")]
        available_models.insert(
            TINYASR_MODEL_ID.to_string(),
            ModelInfo {
                id: TINYASR_MODEL_ID.to_string(),
                name: "TinyASR Turkish".to_string(),
                description:
                    "Turkish and Azerbaijani. Tiny and near-instant without a GPU, fair with English terms."
                        .to_string(),
                filename: TINYASR_MODEL_ID.to_string(),
                url: Some(multi_file::TINYASR_TR_AZ.base.to_string()),
                sha256: None,
                size_mb: multi_file::TINYASR_TR_AZ.total_size() / 1_000_000,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: true,
                engine_type: EngineType::TinyAsr,
                accuracy_score: 0.86,
                speed_score: 0.97,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec!["tr".to_string(), "az".to_string()],
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Auto-discover custom Whisper models (.bin files) in the models directory
        if let Err(e) = Self::discover_custom_whisper_models(&models_dir, &mut available_models) {
            warn!("Failed to discover custom models: {}", e);
        }

        // Show only the curated set (plus anything the user already has or
        // has selected, so nothing they rely on vanishes).
        {
            let settings = get_settings(app_handle);
            let in_use = [
                settings.selected_model.as_str(),
                settings.meeting_selected_model.as_str(),
            ];
            prune_catalog(&mut available_models, &in_use, |m| {
                !m.engine_type.is_cloud() && models_dir.join(&m.filename).exists()
            });
        }

        let manager = Self {
            app_handle: app_handle.clone(),
            models_dir,
            available_models: Mutex::new(available_models),
            cancel_flags: Arc::new(Mutex::new(HashMap::new())),
            extracting_models: Arc::new(Mutex::new(HashSet::new())),
        };

        // None of the steps below may stop the app from starting: a failed
        // migration leaves that one model unavailable (and is retried on the
        // next launch), which is far better than a crash loop on every launch.

        // Migrate any bundled models to user directory
        if let Err(e) = manager.migrate_bundled_models() {
            error!("Bundled model migration failed (will retry next launch): {e}");
        }

        // Migrate GigaAM from single-file to directory format
        if let Err(e) = manager.migrate_gigaam_to_directory() {
            error!("GigaAM migration failed (will retry next launch): {e}");
        }

        // Check which models are already downloaded
        if let Err(e) = manager.update_download_status() {
            error!("Failed to read model download status: {e}");
        }

        // Auto-select a model if none is currently selected
        if let Err(e) = manager.auto_select_model_if_needed() {
            error!("Failed to auto-select a model: {e}");
        }

        Ok(manager)
    }

    pub fn get_available_models(&self) -> Vec<ModelInfo> {
        let models = self.available_models.lock().unwrap();
        models.values().cloned().collect()
    }

    pub fn get_model_info(&self, model_id: &str) -> Option<ModelInfo> {
        let models = self.available_models.lock().unwrap();
        models.get(model_id).cloned()
    }

    fn migrate_bundled_models(&self) -> Result<()> {
        // Check for bundled models and copy them to user directory
        let bundled_models = ["ggml-small.bin"]; // Add other bundled models here if any

        for filename in &bundled_models {
            let bundled_path = self.app_handle.path().resolve(
                &format!("resources/models/{}", filename),
                tauri::path::BaseDirectory::Resource,
            );

            if let Ok(bundled_path) = bundled_path {
                if bundled_path.exists() {
                    let user_path = self.models_dir.join(filename);

                    // Only copy if user doesn't already have the model
                    if !user_path.exists() {
                        info!("Migrating bundled model {} to user directory", filename);
                        copy_atomically(&bundled_path, &user_path)?;
                        info!("Successfully migrated {}", filename);
                    }
                }
            }
        }

        Ok(())
    }

    /// Migrate GigaAM from the old single-file format (giga-am-v3.int8.onnx)
    /// to the new directory format (giga-am-v3-int8/model.int8.onnx + vocab.txt).
    /// This was required by the transcribe-rs 0.3.x upgrade.
    ///
    /// Built in a `.migrating` staging directory that is renamed into place
    /// only once complete, so an interruption can never leave a final directory
    /// that looks downloaded but lacks the vocab (which nothing would repair,
    /// since the migration skips existing directories).
    fn migrate_gigaam_to_directory(&self) -> Result<()> {
        let old_file = self.models_dir.join("giga-am-v3.int8.onnx");
        let new_dir = self.models_dir.join("giga-am-v3-int8");
        let staging = self.models_dir.join("giga-am-v3-int8.migrating");
        let staged_model = staging.join("model.int8.onnx");

        if new_dir.exists() {
            return Ok(());
        }
        // Resume an interrupted run whose model file is already staged.
        let resuming = !old_file.exists() && staged_model.exists();
        if !old_file.exists() && !resuming {
            return Ok(());
        }

        info!("Migrating GigaAM from single-file to directory format");

        let vocab_path = self
            .app_handle
            .path()
            .resolve(
                "resources/models/gigaam_vocab.txt",
                tauri::path::BaseDirectory::Resource,
            )
            .map_err(|e| anyhow::anyhow!("Failed to resolve GigaAM vocab path: {}", e))?;

        info!(
            "Resolved vocab path: {:?} (exists: {})",
            vocab_path,
            vocab_path.exists()
        );
        info!("Old file: {:?} (exists: {})", old_file, old_file.exists());
        info!("New dir: {:?} (exists: {})", new_dir, new_dir.exists());

        fs::create_dir_all(&staging)?;
        // The copy is the step that can fail; do it before the model file is
        // moved so a failure leaves the old single-file install untouched.
        copy_atomically(&vocab_path, &staging.join("vocab.txt"))?;
        if !resuming {
            fs::rename(&old_file, &staged_model)?;
        }
        fs::rename(&staging, &new_dir)?;

        // Clean up old partial file if it exists
        let old_partial = self.models_dir.join("giga-am-v3.int8.onnx.partial");
        if old_partial.exists() {
            let _ = fs::remove_file(&old_partial);
        }

        info!("GigaAM migration complete");
        Ok(())
    }

    fn update_download_status(&self) -> Result<()> {
        // Downloads still running keep their flag: this rescan runs after a
        // cancel or delete of ONE model and must not flip every other
        // in-flight download to "not downloading".
        let active: HashSet<String> = self
            .cancel_flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, flag)| !flag.load(Ordering::Relaxed))
            .map(|(id, _)| id.clone())
            .collect();
        let mut models = self.available_models.lock().unwrap();

        for model in models.values_mut() {
            let downloading = active.contains(&model.id);
            // Cloud models have nothing on disk; they're always "downloaded".
            if model.engine_type.is_cloud() {
                model.is_downloaded = true;
                model.is_downloading = false;
                model.partial_size = 0;
                continue;
            }
            if model.is_directory {
                // For directory-based models, check if the directory exists
                let model_path = self.models_dir.join(&model.filename);
                let partial_path = self.models_dir.join(format!("{}.partial", &model.filename));
                let extracting_path = self
                    .models_dir
                    .join(format!("{}.extracting", &model.filename));

                // Clean up any leftover .extracting directories from interrupted extractions
                // But only if this model is NOT currently being extracted
                let is_currently_extracting = {
                    let extracting = self.extracting_models.lock().unwrap();
                    extracting.contains(&model.id)
                };
                if extracting_path.exists() && !is_currently_extracting {
                    warn!("Cleaning up interrupted extraction for model: {}", model.id);
                    let _ = fs::remove_dir_all(&extracting_path);
                }

                model.is_downloaded = model_path.exists() && model_path.is_dir();
                model.is_downloading = downloading;

                // Partial size: the .tar.gz being downloaded, or the
                // `.partial/` directory of a loose-file model.
                model.partial_size = multi_file::partial_size(&partial_path);
            } else {
                // For file-based models (existing logic)
                let model_path = self.models_dir.join(&model.filename);
                let partial_path = self.models_dir.join(format!("{}.partial", &model.filename));

                model.is_downloaded = model_path.exists();
                model.is_downloading = downloading;

                // Get partial file size if it exists
                if partial_path.exists() {
                    model.partial_size = partial_path.metadata().map(|m| m.len()).unwrap_or(0);
                } else {
                    model.partial_size = 0;
                }
            }
        }

        Ok(())
    }

    fn auto_select_model_if_needed(&self) -> Result<()> {
        let settings = get_settings(&self.app_handle);
        let mut selected = settings.selected_model.clone();

        // Clear stale selection: selected model is set but doesn't exist
        // in available_models (e.g. deleted custom model file)
        if !selected.is_empty() {
            let exists = self
                .available_models
                .lock()
                .unwrap()
                .contains_key(&selected);
            if !exists {
                info!(
                    "Selected model '{}' not found in available models, clearing selection",
                    selected
                );
                selected = String::new();
            }
        }

        // If no model is selected, pick the first downloaded one
        if selected.is_empty() {
            let models = self.available_models.lock().unwrap();
            // Prefer a real local model; never auto-select a cloud model (it
            // needs an API key and a network connection to work).
            if let Some(available_model) = models
                .values()
                .find(|model| model.is_downloaded && !model.engine_type.is_cloud())
            {
                info!(
                    "Auto-selecting model: {} ({})",
                    available_model.id, available_model.name
                );
                selected = available_model.id.clone();
            }
        }

        if selected != settings.selected_model {
            update_settings(&self.app_handle, |s| s.selected_model = selected);
        }

        Ok(())
    }

    /// Whether a download of `model_id` is currently running.
    pub fn is_downloading(&self, model_id: &str) -> bool {
        self.cancel_flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(model_id)
    }

    /// Discover custom Whisper models (.bin files) in the models directory.
    /// Skips files that match predefined model filenames.
    fn discover_custom_whisper_models(
        models_dir: &Path,
        available_models: &mut HashMap<String, ModelInfo>,
    ) -> Result<()> {
        if !models_dir.exists() {
            return Ok(());
        }

        // Collect filenames of predefined Whisper file-based models to skip
        let predefined_filenames: HashSet<String> = available_models
            .values()
            .filter(|m| matches!(m.engine_type, EngineType::Whisper) && !m.is_directory)
            .map(|m| m.filename.clone())
            .collect();

        // Scan models directory for .bin files
        for entry in fs::read_dir(models_dir)? {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    warn!("Failed to read directory entry: {}", e);
                    continue;
                }
            };

            let path = entry.path();

            // Only process .bin files (not directories)
            if !path.is_file() {
                continue;
            }

            let filename = match path.file_name().and_then(|s| s.to_str()) {
                Some(name) => name.to_string(),
                None => continue,
            };

            // Skip hidden files
            if filename.starts_with('.') {
                continue;
            }

            // Only process .bin files (Whisper GGML format).
            // This also excludes .partial downloads (e.g., "model.bin.partial").
            // If we add discovery for other formats, add a .partial check before this filter.
            if !filename.ends_with(".bin") {
                continue;
            }

            // Skip predefined model files
            if predefined_filenames.contains(&filename) {
                continue;
            }

            // Generate model ID from filename (remove .bin extension)
            let model_id = filename.trim_end_matches(".bin").to_string();

            // Skip if model ID already exists (shouldn't happen, but be safe)
            if available_models.contains_key(&model_id) {
                continue;
            }

            // Generate display name: replace - and _ with space, capitalize words
            let display_name = model_id
                .replace(['-', '_'], " ")
                .split_whitespace()
                .map(|word| {
                    let mut chars = word.chars();
                    match chars.next() {
                        None => String::new(),
                        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");

            // Get file size in MB
            let size_mb = match path.metadata() {
                Ok(meta) => meta.len() / (1024 * 1024),
                Err(e) => {
                    warn!("Failed to get metadata for {}: {}", filename, e);
                    0
                }
            };

            info!(
                "Discovered custom Whisper model: {} ({}, {} MB)",
                model_id, filename, size_mb
            );

            available_models.insert(
                model_id.clone(),
                ModelInfo {
                    id: model_id,
                    name: display_name,
                    description: "Not officially supported".to_string(),
                    filename,
                    url: None,    // Custom models have no download URL
                    sha256: None, // Custom models skip verification
                    size_mb,
                    is_downloaded: true, // Already present on disk
                    is_downloading: false,
                    partial_size: 0,
                    is_directory: false,
                    engine_type: EngineType::Whisper,
                    accuracy_score: 0.0, // Sentinel: UI hides score bars when both are 0
                    speed_score: 0.0,
                    supports_translation: false,
                    is_recommended: false,
                    supported_languages: vec![],
                    supports_language_selection: true,
                    is_custom: true,
                },
            );
        }

        Ok(())
    }

    /// Verifies the SHA256 of `path` against `expected_sha256` (if provided).
    /// On mismatch or read error the partial file is deleted and an error is returned,
    /// so the next download attempt always starts from a clean state.
    /// When `expected_sha256` is `None` (custom user models) verification is skipped.
    fn verify_sha256(path: &Path, expected_sha256: Option<&str>, model_id: &str) -> Result<()> {
        let Some(expected) = expected_sha256 else {
            return Ok(());
        };
        match Self::compute_sha256(path) {
            Ok(actual) if actual == expected => {
                info!("SHA256 verified for model {}", model_id);
                Ok(())
            }
            Ok(actual) => {
                warn!(
                    "SHA256 mismatch for model {}: expected {}, got {}",
                    model_id, expected, actual
                );
                let _ = fs::remove_file(path);
                Err(anyhow::anyhow!(
                    "Download verification failed for model {}: file is corrupt. Please retry.",
                    model_id
                ))
            }
            Err(e) => {
                let _ = fs::remove_file(path);
                Err(anyhow::anyhow!(
                    "Failed to verify download for model {}: {}. Please retry.",
                    model_id,
                    e
                ))
            }
        }
    }

    /// Computes the SHA256 hex digest of a file, reading in 64KB chunks to handle large models.
    fn compute_sha256(path: &Path) -> Result<String> {
        let mut file = File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 65536];
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
        }
        Ok(format!("{:x}", hasher.finalize()))
    }

    pub async fn download_model(&self, model_id: &str) -> Result<()> {
        let model_info = {
            let models = self.available_models.lock().unwrap();
            models.get(model_id).cloned()
        };

        let model_info =
            model_info.ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;

        if let Some(set) = multi_file::remote_set(model_id) {
            return self.download_multi_file_model(model_id, set).await;
        }

        let url = model_info
            .url
            .clone()
            .ok_or_else(|| anyhow::anyhow!("No download URL for model"))?;
        let model_path = self.models_dir.join(&model_info.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &model_info.filename));

        // Claim the download slot atomically. Two concurrent downloads of one
        // model (a double click) would both append to the same .partial file
        // and corrupt it.
        let cancel_flag = Arc::new(AtomicBool::new(false));
        {
            let mut flags = self.cancel_flags.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = flags.get(model_id) {
                return Err(anyhow::anyhow!(if existing.load(Ordering::Relaxed) {
                    "The cancelled download of this model is still stopping; try again in a moment"
                } else {
                    "This model is already downloading"
                }));
            }
            flags.insert(model_id.to_string(), cancel_flag.clone());
        }

        // Guard ensures is_downloading and this download's cancel flag are
        // cleaned up on every exit path, success included.
        let _cleanup = DownloadCleanup {
            available_models: &self.available_models,
            cancel_flags: &self.cancel_flags,
            model_id: model_id.to_string(),
            flag: cancel_flag.clone(),
        };

        // Don't download if complete version already exists
        if model_path.exists() {
            // Clean up any partial file that might exist
            if partial_path.exists() {
                let _ = fs::remove_file(&partial_path);
            }
            drop(_cleanup);
            self.update_download_status()?;
            return Ok(());
        }

        // Check if we have a partial download to resume
        let mut resume_from = if partial_path.exists() {
            let size = partial_path.metadata()?.len();
            info!("Resuming download of model {} from byte {}", model_id, size);
            size
        } else {
            info!("Starting fresh download of model {} from {}", model_id, url);
            0
        };

        // Mark as downloading
        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = true;
            }
        }

        // Create HTTP client with range request for resuming
        let client = reqwest::Client::new();
        let mut request = client.get(&url);

        if resume_from > 0 {
            request = request.header("Range", format!("bytes={}-", resume_from));
        }

        let mut response = request.send().await?;
        let mut partial_is_complete = false;

        if resume_from > 0 {
            let content_range = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            match classify_resume(
                response.status().as_u16(),
                resume_from,
                content_range.as_deref(),
            ) {
                ResumeOutcome::Continue => {}
                ResumeOutcome::AlreadyComplete => {
                    // A previous run downloaded every byte but stopped before
                    // verifying/finalizing. Asking for more gets 416 forever,
                    // so go straight to verification instead.
                    info!(
                        "Partial download of {} is already complete; verifying it",
                        model_id
                    );
                    partial_is_complete = true;
                }
                outcome @ (ResumeOutcome::Restart | ResumeOutcome::DiscardPartial) => {
                    // 200: the server ignores ranges, so appending the full body
                    // would corrupt the file. 416 with a size mismatch: the
                    // partial is unusable. Either way, start over.
                    warn!(
                        "Cannot resume download of model {} ({:?}); restarting",
                        model_id, outcome
                    );
                    drop(response);
                    let _ = fs::remove_file(&partial_path);
                    resume_from = 0;
                    response = client.get(&url).send().await?;
                }
            }
        }

        // Check for success or partial content status
        if !partial_is_complete
            && !response.status().is_success()
            && response.status() != reqwest::StatusCode::PARTIAL_CONTENT
        {
            return Err(anyhow::anyhow!(
                "Failed to download model: HTTP {}",
                response.status()
            ));
        }

        let total_size = if partial_is_complete {
            resume_from
        } else if resume_from > 0 {
            // For resumed downloads, add the resume point to content length
            resume_from + response.content_length().unwrap_or(0)
        } else {
            response.content_length().unwrap_or(0)
        };

        let mut downloaded = resume_from;

        // Emit initial progress
        let initial_progress = DownloadProgress {
            model_id: model_id.to_string(),
            downloaded,
            total: total_size,
            percentage: if total_size > 0 {
                (downloaded as f64 / total_size as f64) * 100.0
            } else {
                0.0
            },
        };
        let _ = self
            .app_handle
            .emit("model-download-progress", &initial_progress);

        if !partial_is_complete {
            let mut stream = response.bytes_stream();

            // Open file for appending if resuming, or create new if starting fresh
            let mut file = if resume_from > 0 {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&partial_path)?
            } else {
                std::fs::File::create(&partial_path)?
            };

            // Throttle progress events to max 10/sec (100ms intervals)
            let mut last_emit = Instant::now();
            let throttle_duration = Duration::from_millis(100);
            let mut last_byte_at = Instant::now();

            // Download with progress. The wait for each chunk is bounded so a
            // cancel is honoured within a second even while the connection is
            // stalled, and a dead connection eventually gives up instead of
            // holding the download slot forever.
            loop {
                if cancel_flag.load(Ordering::Relaxed) {
                    drop(file);
                    info!("Download cancelled for: {}", model_id);
                    // Keep partial file for resume functionality.
                    // Guard handles is_downloading + cancel_flags cleanup on drop.
                    return Ok(());
                }

                let chunk = match tokio::time::timeout(Duration::from_secs(1), stream.next()).await
                {
                    Ok(Some(chunk)) => chunk?,
                    Ok(None) => break,
                    Err(_) => {
                        if last_byte_at.elapsed() >= DOWNLOAD_STALL_TIMEOUT {
                            return Err(anyhow::anyhow!(
                                "Download stalled: no data for {}s",
                                DOWNLOAD_STALL_TIMEOUT.as_secs()
                            ));
                        }
                        continue;
                    }
                };
                last_byte_at = Instant::now();

                file.write_all(&chunk)?;
                downloaded += chunk.len() as u64;

                let percentage = if total_size > 0 {
                    (downloaded as f64 / total_size as f64) * 100.0
                } else {
                    0.0
                };

                // Emit progress event (throttled to avoid UI freeze)
                if last_emit.elapsed() >= throttle_duration {
                    let progress = DownloadProgress {
                        model_id: model_id.to_string(),
                        downloaded,
                        total: total_size,
                        percentage,
                    };
                    let _ = self.app_handle.emit("model-download-progress", &progress);
                    last_emit = Instant::now();
                }
            }

            file.flush()?;
            drop(file); // Ensure file is closed before moving
        }

        // Emit final progress to ensure 100% is shown
        let final_progress = DownloadProgress {
            model_id: model_id.to_string(),
            downloaded,
            total: total_size,
            percentage: if total_size > 0 {
                (downloaded as f64 / total_size as f64) * 100.0
            } else {
                100.0
            },
        };
        let _ = self
            .app_handle
            .emit("model-download-progress", &final_progress);

        // Verify downloaded file size matches expected size
        if total_size > 0 {
            let actual_size = partial_path.metadata()?.len();
            if actual_size != total_size {
                // Download is incomplete/corrupted - delete partial and return error
                let _ = fs::remove_file(&partial_path);
                return Err(anyhow::anyhow!(
                    "Download incomplete: expected {} bytes, got {} bytes",
                    total_size,
                    actual_size
                ));
            }
        }

        // Verify SHA256 checksum. Runs in a blocking thread so the async executor is not
        // stalled while hashing large model files (up to 1.6 GB). On failure the partial
        // is deleted inside verify_sha256 so the next attempt always starts fresh.
        let _ = self.app_handle.emit("model-verification-started", model_id);
        info!("Verifying SHA256 for model {}...", model_id);
        let verify_path = partial_path.clone();
        let verify_expected = model_info.sha256.clone();
        let verify_model_id = model_id.to_string();
        let verify_result = tokio::task::spawn_blocking(move || {
            Self::verify_sha256(&verify_path, verify_expected.as_deref(), &verify_model_id)
        })
        .await
        .map_err(|e| anyhow::anyhow!("SHA256 task panicked: {}", e))?;
        verify_result?;
        let _ = self
            .app_handle
            .emit("model-verification-completed", model_id);

        // Handle directory-based models (extract tar.gz) vs file-based models
        if model_info.is_directory {
            // Track that this model is being extracted
            {
                let mut extracting = self.extracting_models.lock().unwrap();
                extracting.insert(model_id.to_string());
            }

            // Emit extraction started event
            let _ = self.app_handle.emit("model-extraction-started", model_id);
            info!("Extracting archive for directory-based model: {}", model_id);

            // Use a temporary extraction directory to ensure atomic operations
            let temp_extract_dir = self
                .models_dir
                .join(format!("{}.extracting", &model_info.filename));
            let final_model_dir = self.models_dir.join(&model_info.filename);

            // Clean up any previous incomplete extraction
            if temp_extract_dir.exists() {
                let _ = fs::remove_dir_all(&temp_extract_dir);
            }

            // Create temporary extraction directory
            fs::create_dir_all(&temp_extract_dir)?;

            // Open the downloaded tar.gz file
            let tar_gz = File::open(&partial_path)?;
            let tar = GzDecoder::new(tar_gz);
            let mut archive = Archive::new(tar);

            // Extract to the temporary directory first
            archive.unpack(&temp_extract_dir).map_err(|e| {
                let error_msg = format!("Failed to extract archive: {}", e);
                // Clean up failed extraction
                let _ = fs::remove_dir_all(&temp_extract_dir);
                // Delete the corrupt partial file so the next download attempt starts fresh
                // instead of resuming from a broken archive (issue #858).
                let _ = fs::remove_file(&partial_path);
                // Remove from extracting set
                {
                    let mut extracting = self.extracting_models.lock().unwrap();
                    extracting.remove(model_id);
                }
                let _ = self.app_handle.emit(
                    "model-extraction-failed",
                    &serde_json::json!({
                        "model_id": model_id,
                        "error": error_msg
                    }),
                );
                anyhow::anyhow!(error_msg)
            })?;

            // Find the actual extracted directory (archive might have a nested structure)
            let extracted_dirs: Vec<_> = fs::read_dir(&temp_extract_dir)?
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false))
                .collect();

            if extracted_dirs.len() == 1 {
                // Single directory extracted, move it to the final location
                let source_dir = extracted_dirs[0].path();
                if final_model_dir.exists() {
                    fs::remove_dir_all(&final_model_dir)?;
                }
                fs::rename(&source_dir, &final_model_dir)?;
                // Clean up temp directory
                let _ = fs::remove_dir_all(&temp_extract_dir);
            } else {
                // Multiple items or no directories, rename the temp directory itself
                if final_model_dir.exists() {
                    fs::remove_dir_all(&final_model_dir)?;
                }
                fs::rename(&temp_extract_dir, &final_model_dir)?;
            }

            info!("Successfully extracted archive for model: {}", model_id);
            // Remove from extracting set
            {
                let mut extracting = self.extracting_models.lock().unwrap();
                extracting.remove(model_id);
            }
            // Emit extraction completed event
            let _ = self.app_handle.emit("model-extraction-completed", model_id);

            // Remove the downloaded tar.gz file
            let _ = fs::remove_file(&partial_path);
        } else {
            // Move partial file to final location for file-based models
            fs::rename(&partial_path, &model_path)?;
        }

        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = false;
                model.is_downloaded = true;
                model.partial_size = 0;
            }
        }
        // Release the slot before announcing completion, so a listener that
        // reacts to the event never sees this download as still running.
        drop(_cleanup);

        // Emit completion event
        let _ = self.app_handle.emit("model-download-complete", model_id);

        info!(
            "Successfully downloaded model {} to {:?}",
            model_id, model_path
        );

        Ok(())
    }

    pub fn delete_model(&self, model_id: &str) -> Result<()> {
        debug!("ModelManager: delete_model called for: {}", model_id);

        let model_info = {
            let models = self.available_models.lock().unwrap();
            models.get(model_id).cloned()
        };

        let model_info =
            model_info.ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;

        debug!("ModelManager: Found model info: {:?}", model_info);

        // Cloud models have no files on disk and cannot be deleted.
        if model_info.engine_type.is_cloud() {
            return Err(anyhow::anyhow!("Cloud models cannot be deleted"));
        }

        let model_path = self.models_dir.join(&model_info.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &model_info.filename));
        debug!("ModelManager: Model path: {:?}", model_path);
        debug!("ModelManager: Partial path: {:?}", partial_path);

        let mut deleted_something = false;

        if model_info.is_directory {
            // Delete complete model directory if it exists
            if model_path.exists() && model_path.is_dir() {
                info!("Deleting model directory at: {:?}", model_path);
                fs::remove_dir_all(&model_path)?;
                info!("Model directory deleted successfully");
                deleted_something = true;
            }
        } else {
            // Delete complete model file if it exists
            if model_path.exists() {
                info!("Deleting model file at: {:?}", model_path);
                fs::remove_file(&model_path)?;
                info!("Model file deleted successfully");
                deleted_something = true;
            }
        }

        // Delete the partial download: a file (archive / single model) or,
        // for loose-file models, a directory.
        if partial_path.is_dir() {
            info!("Deleting partial directory at: {:?}", partial_path);
            fs::remove_dir_all(&partial_path)?;
            deleted_something = true;
        } else if partial_path.exists() {
            info!("Deleting partial file at: {:?}", partial_path);
            fs::remove_file(&partial_path)?;
            info!("Partial file deleted successfully");
            deleted_something = true;
        }

        if !deleted_something {
            return Err(anyhow::anyhow!("No model files found to delete"));
        }

        // Custom models should be removed from the list entirely since they
        // have no download URL and can't be re-downloaded
        if model_info.is_custom {
            let mut models = self.available_models.lock().unwrap();
            models.remove(model_id);
            debug!("ModelManager: removed custom model from available models");
        } else {
            // Update download status (marks predefined models as not downloaded)
            self.update_download_status()?;
            debug!("ModelManager: download status updated");
        }

        // Emit event to notify UI
        let _ = self.app_handle.emit("model-deleted", model_id);

        Ok(())
    }

    pub fn get_model_path(&self, model_id: &str) -> Result<PathBuf> {
        let model_info = self
            .get_model_info(model_id)
            .ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;

        // Cloud models are not backed by a path on disk.
        if model_info.engine_type.is_cloud() {
            return Err(anyhow::anyhow!(
                "Cloud models have no local path: {}",
                model_id
            ));
        }

        if !model_info.is_downloaded {
            return Err(anyhow::anyhow!("Model not available: {}", model_id));
        }

        // Ensure we don't return partial files/directories
        if model_info.is_downloading {
            return Err(anyhow::anyhow!(
                "Model is currently downloading: {}",
                model_id
            ));
        }

        let model_path = self.models_dir.join(&model_info.filename);
        let partial_path = self
            .models_dir
            .join(format!("{}.partial", &model_info.filename));

        if model_info.is_directory {
            // For directory-based models, ensure the directory exists and is complete
            if model_path.exists() && model_path.is_dir() && !partial_path.exists() {
                Ok(model_path)
            } else {
                Err(anyhow::anyhow!(
                    "Complete model directory not found: {}",
                    model_id
                ))
            }
        } else {
            // For file-based models (existing logic)
            if model_path.exists() && !partial_path.exists() {
                Ok(model_path)
            } else {
                Err(anyhow::anyhow!(
                    "Complete model file not found: {}",
                    model_id
                ))
            }
        }
    }

    pub fn cancel_download(&self, model_id: &str) -> Result<()> {
        debug!("ModelManager: cancel_download called for: {}", model_id);

        // Set the cancellation flag to stop the download loop
        {
            let flags = self.cancel_flags.lock().unwrap();
            if let Some(flag) = flags.get(model_id) {
                flag.store(true, Ordering::Relaxed);
                info!("Cancellation flag set for: {}", model_id);
            } else {
                warn!("No active download found for: {}", model_id);
            }
        }

        // Update state immediately for UI responsiveness. Only this model:
        // a full rescan would also clear the flag of every other download
        // still in progress.
        {
            let mut models = self.available_models.lock().unwrap();
            if let Some(model) = models.get_mut(model_id) {
                model.is_downloading = false;
                let partial_path = self.models_dir.join(format!("{}.partial", &model.filename));
                model.partial_size = multi_file::partial_size(&partial_path);
            }
        }

        // Emit cancellation event so all UI components can clear their state
        let _ = self.app_handle.emit("model-download-cancelled", model_id);

        info!("Download cancellation initiated for: {}", model_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn test_discover_custom_whisper_models() {
        let temp_dir = TempDir::new().unwrap();
        let models_dir = temp_dir.path().to_path_buf();

        // Create test .bin files
        let mut custom_file = File::create(models_dir.join("my-custom-model.bin")).unwrap();
        custom_file.write_all(b"fake model data").unwrap();

        let mut another_file = File::create(models_dir.join("whisper_medical_v2.bin")).unwrap();
        another_file.write_all(b"another fake model").unwrap();

        // Create files that should be ignored
        File::create(models_dir.join(".hidden-model.bin")).unwrap(); // Hidden file
        File::create(models_dir.join("readme.txt")).unwrap(); // Non-.bin file
        File::create(models_dir.join("ggml-small.bin")).unwrap(); // Predefined filename
        fs::create_dir(models_dir.join("some-directory.bin")).unwrap(); // Directory

        // Set up available_models with a predefined Whisper model
        let mut models = HashMap::new();
        models.insert(
            "small".to_string(),
            ModelInfo {
                id: "small".to_string(),
                name: "Whisper Small".to_string(),
                description: "Test".to_string(),
                filename: "ggml-small.bin".to_string(),
                url: Some("https://example.com".to_string()),
                sha256: None,
                size_mb: 100,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Whisper,
                accuracy_score: 0.5,
                speed_score: 0.5,
                supports_translation: true,
                is_recommended: false,
                supported_languages: vec!["en".to_string()],
                supports_language_selection: true,
                is_custom: false,
            },
        );

        // Discover custom models
        ModelManager::discover_custom_whisper_models(&models_dir, &mut models).unwrap();

        // Should have discovered 2 custom models (my-custom-model and whisper_medical_v2)
        assert!(models.contains_key("my-custom-model"));
        assert!(models.contains_key("whisper_medical_v2"));

        // Verify custom model properties
        let custom = models.get("my-custom-model").unwrap();
        assert_eq!(custom.name, "My Custom Model");
        assert_eq!(custom.filename, "my-custom-model.bin");
        assert!(custom.url.is_none()); // Custom models have no URL
        assert!(custom.is_downloaded);
        assert!(custom.is_custom);
        assert_eq!(custom.accuracy_score, 0.0);
        assert_eq!(custom.speed_score, 0.0);
        assert!(custom.supported_languages.is_empty());

        // Verify underscore handling
        let medical = models.get("whisper_medical_v2").unwrap();
        assert_eq!(medical.name, "Whisper Medical V2");

        // Should NOT have discovered hidden, non-.bin, predefined, or directories
        assert!(!models.contains_key(".hidden-model"));
        assert!(!models.contains_key("readme"));
        assert!(!models.contains_key("some-directory"));
    }

    #[test]
    fn the_catalogue_keeps_curated_custom_used_and_downloaded_models() {
        fn entry(id: &str, custom: bool) -> ModelInfo {
            ModelInfo {
                id: id.to_string(),
                name: id.to_string(),
                description: String::new(),
                filename: format!("{id}.bin"),
                url: None,
                sha256: None,
                size_mb: 0,
                is_downloaded: false,
                is_downloading: false,
                partial_size: 0,
                is_directory: false,
                engine_type: EngineType::Whisper,
                accuracy_score: 0.0,
                speed_score: 0.0,
                supports_translation: false,
                is_recommended: false,
                supported_languages: vec![],
                supports_language_selection: false,
                is_custom: custom,
            }
        }
        let mut models: HashMap<String, ModelInfo> = [
            ("large", false),
            ("turbo", false),
            ("small", false),
            ("moonshine-base", false),
            ("parakeet-tdt-0.6b-v2", false),
            ("my-finetune", true),
            ("canary-1b-v2", false),
        ]
        .into_iter()
        .map(|(id, custom)| (id.to_string(), entry(id, custom)))
        .collect();
        prune_catalog(&mut models, &["canary-1b-v2", ""], |m| {
            m.id == "parakeet-tdt-0.6b-v2"
        });
        let mut kept: Vec<_> = models.keys().map(String::as_str).collect();
        kept.sort();
        assert_eq!(
            kept,
            vec![
                "canary-1b-v2",
                "large",
                "my-finetune",
                "parakeet-tdt-0.6b-v2",
                "turbo"
            ]
        );
    }

    #[test]
    fn test_discover_custom_models_empty_dir() {
        let temp_dir = TempDir::new().unwrap();
        let models_dir = temp_dir.path().to_path_buf();

        let mut models = HashMap::new();
        let count_before = models.len();

        ModelManager::discover_custom_whisper_models(&models_dir, &mut models).unwrap();

        // No new models should be added
        assert_eq!(models.len(), count_before);
    }

    #[test]
    fn test_discover_custom_models_nonexistent_dir() {
        let models_dir = PathBuf::from("/nonexistent/path/that/does/not/exist");

        let mut models = HashMap::new();
        let count_before = models.len();

        // Should not error, just return Ok
        let result = ModelManager::discover_custom_whisper_models(&models_dir, &mut models);
        assert!(result.is_ok());
        assert_eq!(models.len(), count_before);
    }

    // ── SHA256 verification tests ─────────────────────────────────────────────

    /// Helper: write `data` to a temp file and return (TempDir, path).
    /// TempDir must be kept alive for the duration of the test.
    fn write_temp_file(data: &[u8]) -> (TempDir, std::path::PathBuf) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("model.partial");
        let mut f = File::create(&path).unwrap();
        f.write_all(data).unwrap();
        (dir, path)
    }

    #[test]
    fn test_verify_sha256_skipped_when_none() {
        // Custom models have no expected hash — verification must be a no-op.
        let (_dir, path) = write_temp_file(b"anything");
        assert!(ModelManager::verify_sha256(&path, None, "custom").is_ok());
        assert!(
            path.exists(),
            "file must be untouched when verification is skipped"
        );
    }

    #[test]
    fn test_verify_sha256_passes_on_correct_hash() {
        // Compute the real hash so the test is self-consistent.
        let (_dir, path) = write_temp_file(b"hello world");
        let actual = ModelManager::compute_sha256(&path).unwrap();
        assert!(
            ModelManager::verify_sha256(&path, Some(&actual), "test_model").is_ok(),
            "should pass when hash matches"
        );
        assert!(
            path.exists(),
            "file must be kept on successful verification"
        );
    }

    #[test]
    fn test_verify_sha256_fails_and_deletes_partial_on_mismatch() {
        let (_dir, path) = write_temp_file(b"this is not the real model");
        let wrong_hash = "0000000000000000000000000000000000000000000000000000000000000000";

        let result = ModelManager::verify_sha256(&path, Some(wrong_hash), "bad_model");

        assert!(result.is_err(), "mismatch must return an error");
        assert!(
            result.unwrap_err().to_string().contains("corrupt"),
            "error message should mention corruption"
        );
        assert!(
            !path.exists(),
            "partial file must be deleted after hash mismatch"
        );
    }

    #[test]
    fn test_verify_sha256_fails_and_deletes_partial_when_file_missing() {
        // Simulate a partial file that was already removed (e.g. disk full mid-download).
        let dir = TempDir::new().unwrap();
        let missing_path = dir.path().join("gone.partial");
        // Don't create the file — it should not exist.

        let result =
            ModelManager::verify_sha256(&missing_path, Some("anyexpectedhash"), "missing_model");

        assert!(result.is_err(), "missing file must return an error");
    }

    #[test]
    fn a_416_for_a_complete_partial_is_treated_as_done() {
        assert_eq!(
            classify_resume(416, 1000, Some("bytes */1000")),
            ResumeOutcome::AlreadyComplete
        );
    }

    #[test]
    fn a_416_that_does_not_match_the_partial_discards_it() {
        assert_eq!(
            classify_resume(416, 1200, Some("bytes */1000")),
            ResumeOutcome::DiscardPartial
        );
        assert_eq!(
            classify_resume(416, 1000, None),
            ResumeOutcome::DiscardPartial
        );
        assert_eq!(
            classify_resume(416, 1000, Some("garbage")),
            ResumeOutcome::DiscardPartial
        );
    }

    #[test]
    fn resume_status_codes_map_to_the_right_action() {
        assert_eq!(classify_resume(206, 10, None), ResumeOutcome::Continue);
        assert_eq!(classify_resume(200, 10, None), ResumeOutcome::Restart);
        // Errors fall through to the generic status check.
        assert_eq!(classify_resume(500, 10, None), ResumeOutcome::Continue);
    }

    #[test]
    fn a_finished_download_does_not_remove_a_newer_downloads_flag() {
        let flags: Mutex<HashMap<String, Arc<AtomicBool>>> = Mutex::new(HashMap::new());
        let old = Arc::new(AtomicBool::new(true));
        let new = Arc::new(AtomicBool::new(false));
        flags.lock().unwrap().insert("m".to_string(), new.clone());

        remove_own_cancel_flag(&flags, "m", &old);
        assert!(flags.lock().unwrap().contains_key("m"));

        remove_own_cancel_flag(&flags, "m", &new);
        assert!(!flags.lock().unwrap().contains_key("m"));
    }

    #[test]
    fn atomic_copy_leaves_no_temporary_file() {
        let (dir, src) = write_temp_file(b"model bytes");
        let dest = dir.path().join("copied.bin");
        copy_atomically(&src, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"model bytes");
        assert!(!dir.path().join("copied.bin.copying").exists());
    }

    #[test]
    fn a_failed_atomic_copy_creates_nothing_under_the_final_name() {
        let dir = TempDir::new().unwrap();
        let dest = dir.path().join("out.bin");
        assert!(copy_atomically(&dir.path().join("missing"), &dest).is_err());
        assert!(!dest.exists());
        assert!(!dir.path().join("out.bin.copying").exists());
    }
}
