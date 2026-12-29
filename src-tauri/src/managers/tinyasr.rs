//! TinyASR: a ~31 MB CPU model that transcribes a short dictation in well
//! under a second. The crate and its model files are GPL-3.0-or-later, so this
//! module is only built with the opt-in `tinyasr` Cargo feature: a binary that
//! contains it must be distributed under the GPL.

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
    pub fn transcribe(&self, samples: &[f32], language: &str) -> TranscriptionResult {
        let language = LANGUAGES
            .into_iter()
            .find(|l| *l == language)
            .unwrap_or(LANGUAGES[0]);
        let words: Vec<TimedWord> = Transcription::new(&self.models, samples, &[language], BEAM)
            .flatten()
            .map(|w| TimedWord {
                start: w.start,
                end: w.end,
                text: w.text,
            })
            .collect();
        TranscriptionResult {
            text: words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            segments: Some(segments_from_words(&words)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `TINYASR_DIR=… TINYASR_WAV=a.wav,b.wav cargo test --features tinyasr
    ///  --lib tinyasr::tests::real_model -- --ignored --nocapture`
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
            let r = model.transcribe(&samples, "auto");
            println!("[{path}] {}", r.text);
            assert!(!r.text.is_empty());
        }
    }
}
