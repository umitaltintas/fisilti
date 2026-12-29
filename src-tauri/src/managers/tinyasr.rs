//! TinyASR by Telegram: a ~31 MB CPU model that transcribes a short dictation
//! in well under a second.

use anyhow::Result;
use flate2::read::GzDecoder;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use tinyasr::{Files, Models, Transcription};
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

    /// `language`: "tr" or "az"; anything else means Turkish.
    pub fn transcribe(&self, samples: &[f32], language: &str) -> Result<TranscriptionResult> {
        let language = LANGUAGES
            .into_iter()
            .find(|l| *l == language)
            .unwrap_or(LANGUAGES[0]);
        let mut session =
            Transcription::new(&self.models, language, BEAM).map_err(|e| anyhow::anyhow!(e))?;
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
            let r = model.transcribe(&samples, "auto").unwrap();
            println!("[{path}] {}", r.text);
            assert!(!r.text.is_empty());
        }
    }
}
