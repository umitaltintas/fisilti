//! TinyASR by Telegram: a ~31 MB CPU model that transcribes a short dictation
//! in well under a second.

use anyhow::Result;
use flate2::read::GzDecoder;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use tinyasr::{Event, Files, Models, Options, Session, Transcription, Word, DEFAULT_CONTEXT_SCORE};
use transcribe_rs::words::{segments_from_words, TimedWord};
use transcribe_rs::TranscriptionResult;

/// Languages of the `tr-az` model; the first one is used for "auto".
const LANGUAGES: [&str; 2] = ["tr", "az"];
/// Beam width of the decoder.
const BEAM: usize = 4;
const THREADS: usize = 2;

pub struct TinyAsrModel {
    models: Models,
}

fn read_gz(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    GzDecoder::new(File::open(path)?).read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl TinyAsrModel {
    pub fn load(dir: &Path) -> Result<Self> {
        let asr = read_gz(&dir.join("tr-az.tzf.gz"))?;
        let vad = read_gz(&dir.join("silero_vad.onnx.gz"))?;
        let mut models = Models::load(Files {
            asr: &asr,
            vad: &vad,
        })
        .map_err(|e| anyhow::anyhow!(e))?;
        models.set_threads(THREADS);
        Ok(Self { models })
    }

    /// `language`: "tr" or "az"; anything else means Turkish. `hotwords`
    /// are favoured by the decoder.
    pub fn transcribe(
        &self,
        samples: &[f32],
        language: &str,
        hotwords: &[String],
    ) -> Result<TranscriptionResult> {
        let language = LANGUAGES
            .into_iter()
            .find(|l| *l == language)
            .unwrap_or(LANGUAGES[0]);
        let mut session =
            Transcription::new(&self.models, language, BEAM).map_err(|e| anyhow::anyhow!(e))?;
        let hotwords: Vec<&str> = hotwords.iter().map(String::as_str).collect();
        session.set_context_phrases(&hotwords, DEFAULT_CONTEXT_SCORE);
        session.push(samples);
        session.finish();
        let words: Vec<TimedWord> = session
            .flatten()
            .map(|w| TimedWord {
                start: w.start,
                end: w.end,
                text: w.text,
            })
            .collect();
        Ok(TranscriptionResult {
            text: words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            segments: Some(segments_from_words(&words)),
        })
    }

    /// Transcribe Turkish as it is spoken.
    pub fn live(&self, hotwords: &[String]) -> Result<LiveText<'_>> {
        let started = std::time::Instant::now();
        let options = Options {
            clock: Some(Box::new(move || started.elapsed().as_secs_f64())),
            ..Options::default()
        };
        let mut session =
            Session::new(&self.models, LANGUAGES[0], options).map_err(|e| anyhow::anyhow!(e))?;
        let hotwords: Vec<&str> = hotwords.iter().map(String::as_str).collect();
        session.set_context_phrases(&hotwords, DEFAULT_CONTEXT_SCORE);
        Ok(LiveText {
            session,
            settled: String::new(),
            pending: String::new(),
        })
    }
}

/// Speech being written down while it is spoken.
pub struct LiveText<'m> {
    session: Session<'m>,
    /// Will not change any more.
    pub settled: String,
    /// The best guess at the sentence being spoken.
    pub pending: String,
}

impl LiveText<'_> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `TINYASR_DIR=… TINYASR_WAV=a.wav,b.wav cargo test --lib
    ///  tinyasr::tests::real_model -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_model() {
        let dir = std::env::var("TINYASR_DIR").expect("TINYASR_DIR");
        let model = TinyAsrModel::load(Path::new(&dir)).unwrap();
        for path in std::env::var("TINYASR_WAV")
            .expect("TINYASR_WAV")
            .split(',')
        {
            let samples = transcribe_rs::audio::read_wav_samples(Path::new(path)).unwrap();
            let r = model.transcribe(&samples, "auto", &[]).unwrap();
            println!("[{path}] {}", r.text);
            assert!(!r.text.is_empty());
            let mut live = model.live(&[]).unwrap();
            let updates = samples.chunks(1600).filter(|c| live.push(c)).count();
            println!(
                "  live, {updates} updates: {} | {}",
                live.settled, live.pending
            );
            assert!(updates > 1);
        }
    }
}
