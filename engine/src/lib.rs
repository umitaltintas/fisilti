//! Turkish dictation with TinyASR and the user's terms, as in the desktop app
//! (`src-tauri/src/managers/tinyasr.rs`, `managers/transcription.rs`).

#[allow(dead_code)]
#[path = "../../src-tauri/src/audio_toolkit/turkish_terms.rs"]
mod turkish_terms;

use std::sync::Arc;

use tinyasr::{Event, Files, Models, Options, Session, Transcription, Word, DEFAULT_CONTEXT_SCORE};

const LANGUAGE: &str = "tr";
/// Beam width of the final pass.
const BEAM: usize = 4;
/// The app's default `word_correction_threshold` times its factor for Turkish
/// (`TURKISH_THRESHOLD_FACTOR`).
const CORRECTION_THRESHOLD: f64 = 0.18 * 1.4;

/// The loaded model. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    models: Arc<Models>,
}

impl Engine {
    /// `asr` and `vad` are the uncompressed model files.
    #[cfg_attr(not(feature = "threads"), allow(unused_mut, unused_variables))]
    pub fn load(asr: &[u8], vad: &[u8], threads: usize) -> Result<Self, String> {
        let mut models = Models::load(Files { asr, vad })?;
        #[cfg(feature = "threads")]
        models.set_threads(threads);
        Ok(Self {
            models: Arc::new(models),
        })
    }

    /// The final text of a whole 16 kHz recording.
    pub fn transcribe(&self, samples: &[f32], terms: &[String]) -> Result<String, String> {
        let mut pass = Transcription::new(&self.models, LANGUAGE, BEAM)?;
        let hotwords: Vec<&str> = terms.iter().map(String::as_str).collect();
        pass.set_context_phrases(&hotwords, DEFAULT_CONTEXT_SCORE);
        pass.push(samples);
        pass.finish();
        let words: Vec<Word> = pass.flatten().collect();
        let mut text = String::new();
        append(&mut text, &words);
        Ok(turkish_terms::correct_turkish_terms(
            &text,
            terms,
            CORRECTION_THRESHOLD,
        ))
    }

    /// Follow speech while it is spoken. `clock` is monotonic, in seconds.
    /// `low_cpu` saves work on slow devices.
    pub fn listen(
        &self,
        terms: &[String],
        clock: impl Fn() -> f64 + 'static,
        low_cpu: bool,
    ) -> Result<Live, String> {
        let options = Options {
            clock: Some(Box::new(clock)),
            low_cpu,
            ..Options::default()
        };
        // SAFETY: the session borrows the models, which `Live` keeps alive in
        // an `Arc` and drops after it (fields drop in order).
        let models: &'static Models = unsafe { &*Arc::as_ptr(&self.models) };
        let mut session = Session::new(models, LANGUAGE, options)?;
        let hotwords: Vec<&str> = terms.iter().map(String::as_str).collect();
        session.set_context_phrases(&hotwords, DEFAULT_CONTEXT_SCORE);
        Ok(Live {
            session,
            settled: String::new(),
            pending: String::new(),
            _models: self.models.clone(),
        })
    }
}

/// Speech being written down while it is spoken.
pub struct Live {
    session: Session<'static>,
    /// Will not change any more.
    pub settled: String,
    /// The best guess at the sentence being spoken.
    pub pending: String,
    _models: Arc<Models>,
}

impl Live {
    /// Feed 16 kHz audio. Returns whether the text changed.
    pub fn push(&mut self, samples: &[f32]) -> bool {
        let mut changed = false;
        for event in self.session.push(samples) {
            match event {
                Event::Commit(words) => {
                    append(&mut self.settled, &words);
                    self.pending.clear();
                }
                Event::Replace(words) => {
                    self.settled.clear();
                    append(&mut self.settled, &words);
                    self.pending.clear();
                }
                Event::Partial { open, tail } => {
                    self.pending.clear();
                    append(&mut self.pending, &open);
                    append(&mut self.pending, &tail);
                }
                Event::Eou { .. } => continue,
            }
            changed = true;
        }
        changed
    }
}

fn append(text: &mut String, words: &[Word]) {
    for word in words {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
}

/// The terms as they are spelled, in a text another engine wrote.
pub fn correct_terms(text: &str, terms: &[String]) -> String {
    turkish_terms::correct_turkish_terms(text, terms, CORRECTION_THRESHOLD)
}
