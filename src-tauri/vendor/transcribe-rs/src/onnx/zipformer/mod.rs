//! Streaming Zipformer2 transducer in the sherpa-onnx / icefall export layout
//! (e.g. `mihuai/turkish-stt-66m-v2`):
//!
//! - `encoder[.int8].onnx`: `T` frames of 80-bin fbank plus the cached states
//!   → encoder frames plus the new states. `T` and `decode_chunk_len` (how far
//!   to advance per chunk) come from the model metadata.
//! - `decoder[.int8].onnx`: the last `context_size` tokens → predictor output.
//! - `joiner[.int8].onnx`: one encoder frame + predictor output → logits.
//! - `tokens.txt`: `piece id` per line.
//!
//! The whole recording is available when we are called, so the chunks are run
//! back to back; decoding is icefall's modified beam search (at most one token
//! per encoder frame), matching sherpa-onnx.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ort::session::{Session, SessionInputValue};
use ort::value::{DynValue, Tensor, TensorElementType, ValueType};

use super::{session, Quantization};
use crate::decode::tokens::load_vocab;
use crate::diarize::fbank::{Fbank, FRAME_LENGTH, FRAME_SHIFT, NUM_BINS, SAMPLE_RATE};
use crate::words::{segments_from_words, TimedWord};
use crate::{
    ModelCapabilities, SpeechModel, TranscribeError, TranscribeOptions, TranscriptionResult,
};

/// icefall trains with `high_freq = -400`, i.e. 400 Hz below Nyquist.
const HIGH_FREQ: f32 = SAMPLE_RATE as f32 / 2.0 - 400.0;
/// Silence appended so the last words leave the encoder's look-ahead.
const TAIL_SECS: f32 = 1.0;
/// Hypotheses kept per frame.
const BEAM: usize = 4;
/// Four feature frames (10 ms each) per encoder frame.
const ENCODER_FRAME_SECS: f32 = 0.04;
/// Small int8 model: more threads cost more in hand-off than they save.
const THREADS: usize = 2;

pub struct ZipformerModel {
    encoder: Session,
    decoder: Session,
    joiner: Session,
    /// (input name, shape, is int64) of every cached state.
    states: Vec<(String, Vec<usize>, bool)>,
    vocab: Vec<String>,
    blank: i64,
    unk: Option<i64>,
    context_size: usize,
    /// Feature frames per encoder call.
    window: usize,
    /// Feature frames to advance per encoder call.
    shift: usize,
    fbank: Fbank,
}

/// A partial transcript of the beam search.
#[derive(Clone)]
struct Hypothesis {
    /// `context_size` start symbols followed by the emitted tokens.
    tokens: Vec<i64>,
    /// Encoder frame of every emitted token.
    frames: Vec<usize>,
    log_prob: f64,
}

fn required(session: &Session, key: &str) -> Result<usize, TranscribeError> {
    session::read_metadata_i32(session, key, None)?
        .and_then(|v| usize::try_from(v).ok())
        .filter(|v| *v > 0)
        .ok_or_else(|| TranscribeError::Config(format!("model metadata '{key}' missing")))
}

impl ZipformerModel {
    pub fn load(model_dir: &Path, quantization: &Quantization) -> Result<Self, TranscribeError> {
        let start = Instant::now();
        let file = |name: &str| -> Result<PathBuf, TranscribeError> {
            let path = session::resolve_model_path(model_dir, name, quantization);
            if path.exists() {
                Ok(path)
            } else {
                Err(TranscribeError::ModelNotFound(path))
            }
        };
        let tokens = model_dir.join("tokens.txt");
        if !tokens.exists() {
            return Err(TranscribeError::ModelNotFound(tokens));
        }
        let (vocab, blank) = load_vocab(&tokens)?;
        let unk = vocab.iter().position(|t| t == "<unk>").map(|i| i as i64);

        let encoder = session::create_session_with_threads(&file("encoder")?, THREADS)?;
        let decoder = session::create_session_with_threads(&file("decoder")?, 1)?;
        let joiner = session::create_session_with_threads(&file("joiner")?, 1)?;

        let window = required(&encoder, "T")?;
        let shift = required(&encoder, "decode_chunk_len")?;
        let context_size = required(&decoder, "context_size")?;

        let mut states = Vec::new();
        for input in encoder.inputs().iter().filter(|i| i.name() != "x") {
            let ValueType::Tensor { ty, shape, .. } = input.dtype() else {
                return Err(TranscribeError::Config(format!(
                    "encoder input {} is not a tensor",
                    input.name()
                )));
            };
            // The only dynamic dimension is the batch.
            let dims = shape.iter().map(|&d| d.max(1) as usize).collect();
            states.push((
                input.name().to_string(),
                dims,
                *ty == TensorElementType::Int64,
            ));
        }

        log::info!("Zipformer loaded in {:.2?}", start.elapsed());
        Ok(Self {
            encoder,
            decoder,
            joiner,
            states,
            vocab,
            blank: blank.unwrap_or(0) as i64,
            unk,
            context_size,
            window,
            shift,
            fbank: Fbank::with_high_freq(HIGH_FREQ),
        })
    }

    fn initial_states(&self) -> Result<Vec<DynValue>, TranscribeError> {
        self.states
            .iter()
            .map(|(_, shape, is_int)| {
                let shape = shape.as_slice();
                Ok(if *is_int {
                    Tensor::from_array(ndarray::ArrayD::<i64>::zeros(shape))?.into_dyn()
                } else {
                    Tensor::from_array(ndarray::ArrayD::<f32>::zeros(shape))?.into_dyn()
                })
            })
            .collect()
    }

    /// Run the encoder over all chunks: row-major frames and their width.
    fn encode(&mut self, samples: &[f32]) -> Result<(Vec<f32>, usize), TranscribeError> {
        let feats = self.fbank.compute(&centered(samples), 1.0);
        let total = feats.len() / NUM_BINS;
        let mut states = self.initial_states()?;
        let mut encoded = Vec::new();
        let mut dim = 0;
        let mut pos = 0;
        while pos + self.window < total {
            let x = Tensor::from_array((
                vec![1i64, self.window as i64, NUM_BINS as i64],
                feats[pos * NUM_BINS..(pos + self.window) * NUM_BINS]
                    .to_vec()
                    .into_boxed_slice(),
            ))?;
            let mut inputs: Vec<(String, SessionInputValue)> =
                Vec::with_capacity(self.states.len() + 1);
            inputs.push(("x".into(), x.into()));
            for ((name, _, _), value) in self.states.iter().zip(states.drain(..)) {
                inputs.push((name.clone(), value.into()));
            }
            let mut out = self.encoder.run(inputs)?;
            {
                let (shape, data) = out["encoder_out"].try_extract_tensor::<f32>()?;
                dim = shape[2] as usize;
                encoded.extend_from_slice(data);
            }
            for (name, _, _) in &self.states {
                let name = format!("new_{name}");
                states.push(out.remove(&name).ok_or_else(|| {
                    TranscribeError::Inference(format!("encoder output {name} missing"))
                })?);
            }
            pos += self.shift;
        }
        Ok((encoded, dim))
    }

    fn predict(&mut self, context: &[i64]) -> Result<Vec<f32>, TranscribeError> {
        let y = Tensor::from_array((
            vec![1i64, context.len() as i64],
            context.to_vec().into_boxed_slice(),
        ))?;
        let out = self.decoder.run(ort::inputs!["y" => y])?;
        Ok(out[0].try_extract_tensor::<f32>()?.1.to_vec())
    }

    fn beam_search(&mut self, encoded: &[f32], dim: usize) -> Result<Hypothesis, TranscribeError> {
        let mut start = vec![-1i64; self.context_size];
        start[self.context_size - 1] = self.blank;
        let mut beam = vec![Hypothesis {
            tokens: start,
            frames: Vec::new(),
            log_prob: 0.0,
        }];
        // The predictor depends only on the last `context_size` tokens, which
        // repeat for every blank frame.
        let mut predicted: HashMap<Vec<i64>, Vec<f32>> = HashMap::new();

        for (t, frame) in encoded.chunks_exact(dim.max(1)).enumerate() {
            let n = beam.len();
            let mut enc = Vec::with_capacity(n * dim);
            let mut dec = Vec::with_capacity(n * dim);
            for h in &beam {
                let context = &h.tokens[h.tokens.len() - self.context_size..];
                if !predicted.contains_key(context) {
                    let out = self.predict(context)?;
                    predicted.insert(context.to_vec(), out);
                }
                enc.extend_from_slice(frame);
                dec.extend_from_slice(&predicted[context]);
            }
            let dec_dim = (dec.len() / n) as i64;
            let enc = Tensor::from_array((vec![n as i64, dim as i64], enc.into_boxed_slice()))?;
            let dec = Tensor::from_array((vec![n as i64, dec_dim], dec.into_boxed_slice()))?;
            let out = self
                .joiner
                .run(ort::inputs!["encoder_out" => enc, "decoder_out" => dec])?;
            let logits = out[0].try_extract_tensor::<f32>()?.1;
            let vocab = logits.len() / n;

            let mut scored: Vec<(f64, usize, i64)> = Vec::with_capacity(logits.len());
            for (h, row) in logits.chunks_exact(vocab).enumerate() {
                let max = row.iter().copied().fold(f32::NEG_INFINITY, f32::max) as f64;
                let norm = max + row.iter().map(|&x| (x as f64 - max).exp()).sum::<f64>().ln();
                scored.extend(
                    row.iter()
                        .enumerate()
                        .map(|(k, &x)| (beam[h].log_prob + x as f64 - norm, h, k as i64)),
                );
            }
            let keep = BEAM.min(scored.len());
            scored.select_nth_unstable_by(keep - 1, |a, b| b.0.total_cmp(&a.0));

            let mut next: Vec<Hypothesis> = Vec::with_capacity(keep);
            for &(log_prob, h, token) in &scored[..keep] {
                let mut hyp = beam[h].clone();
                hyp.log_prob = log_prob;
                if token != self.blank && Some(token) != self.unk {
                    hyp.tokens.push(token);
                    hyp.frames.push(t);
                }
                match next.iter_mut().find(|o| o.tokens == hyp.tokens) {
                    Some(same) => same.log_prob = log_add(same.log_prob, hyp.log_prob),
                    None => next.push(hyp),
                }
            }
            beam = next;
        }

        let score = |h: &Hypothesis| h.log_prob / h.tokens.len() as f64;
        Ok(beam
            .into_iter()
            .max_by(|a, b| score(a).total_cmp(&score(b)))
            .expect("the beam is never empty"))
    }

    fn words(&self, hyp: &Hypothesis) -> Vec<TimedWord> {
        let mut words: Vec<TimedWord> = Vec::new();
        for (&token, &frame) in hyp.tokens[self.context_size..].iter().zip(&hyp.frames) {
            let piece = self
                .vocab
                .get(token as usize)
                .map(String::as_str)
                .unwrap_or("");
            let start = frame as f32 * ENCODER_FRAME_SECS;
            let end = start + ENCODER_FRAME_SECS;
            // `load_vocab` turned the word-start marker into a space.
            match words.last_mut() {
                Some(word) if !piece.starts_with(' ') => {
                    word.text.push_str(piece);
                    word.end = end;
                }
                _ => words.push(TimedWord {
                    start,
                    end,
                    text: piece.trim_start().to_string(),
                }),
            }
        }
        words.retain(|w| !w.text.trim().is_empty());
        words
    }
}

/// `ln(e^a + e^b)`.
fn log_add(a: f64, b: f64) -> f64 {
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    hi + (lo - hi).exp().ln_1p()
}

/// Audio with the silent tail, padded so that `Fbank::compute` (which only
/// takes whole frames, Kaldi's `snip_edges`) yields the frames of
/// `snip_edges = false`: centred on multiples of the shift, with the signal
/// mirrored at both ends.
fn centered(samples: &[f32]) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    let n = samples.len() + (TAIL_SECS * SAMPLE_RATE as f32) as usize;
    let left = (FRAME_LENGTH - FRAME_SHIFT) / 2;
    let frames = (n + FRAME_SHIFT / 2) / FRAME_SHIFT;
    let padded = (frames - 1) * FRAME_SHIFT + FRAME_LENGTH;
    (0..padded)
        .map(|i| {
            let i = i as isize - left as isize;
            let i = if i < 0 {
                (-i - 1) as usize
            } else if i as usize >= n {
                2 * n - 1 - i as usize
            } else {
                i as usize
            };
            samples.get(i).copied().unwrap_or(0.0)
        })
        .collect()
}

impl SpeechModel for ZipformerModel {
    fn capabilities(&self) -> ModelCapabilities {
        ModelCapabilities {
            name: "Zipformer",
            engine_id: "zipformer",
            sample_rate: SAMPLE_RATE as u32,
            languages: &[],
            supports_timestamps: true,
            supports_translation: false,
            supports_streaming: false,
        }
    }

    fn transcribe(
        &mut self,
        samples: &[f32],
        _options: &TranscribeOptions,
    ) -> Result<TranscriptionResult, TranscribeError> {
        let start = Instant::now();
        let (encoded, dim) = self.encode(samples)?;
        let best = self.beam_search(&encoded, dim)?;
        let words = self.words(&best);
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        log::info!(
            "Zipformer transcribed {:.1}s in {:.2?}",
            samples.len() as f32 / SAMPLE_RATE as f32,
            start.elapsed()
        );
        Ok(TranscriptionResult {
            text,
            segments: Some(segments_from_words(&words)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centred_frames_mirror_the_edges() {
        let samples: Vec<f32> = (0..16_000).map(|i| i as f32).collect();
        let padded = centered(&samples);
        // One second of audio plus the tail, one frame per 10 ms.
        assert_eq!(Fbank::num_frames(padded.len()), 200);
        assert_eq!(padded[120], 0.0);
        assert_eq!(padded[119], 0.0);
        assert_eq!(padded[0], 119.0);
        assert_eq!(*padded.last().unwrap(), 0.0);
        assert!(centered(&[]).is_empty());
    }

    #[test]
    fn log_add_is_symmetric() {
        let half = 0.5f64.ln();
        assert!(log_add(half, half).abs() < 1e-12);
        assert_eq!(log_add(-1.0, -5.0), log_add(-5.0, -1.0));
    }

    /// End-to-end run against a downloaded model:
    /// `ZIPFORMER_DIR=… ZIPFORMER_WAV=a.wav,b.wav cargo test --release
    ///  --features onnx --lib zipformer::tests::real_model -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_model() {
        let dir = std::env::var("ZIPFORMER_DIR").expect("ZIPFORMER_DIR");
        let mut model = ZipformerModel::load(Path::new(&dir), &Quantization::Int8).unwrap();
        for path in std::env::var("ZIPFORMER_WAV")
            .expect("ZIPFORMER_WAV")
            .split(',')
        {
            let samples = crate::audio::read_wav_samples(Path::new(path)).unwrap();
            let t = Instant::now();
            let r = model
                .transcribe(&samples, &TranscribeOptions::default())
                .unwrap();
            println!("[{path} {:.2?}] {}", t.elapsed(), r.text);
            for s in r.segments.unwrap() {
                println!("  {:.2}-{:.2} {}", s.start, s.end, s.text);
            }
        }
    }
}
