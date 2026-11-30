//! Speaker embedding over an ONNX speaker-verification model in the
//! sherpa-onnx layout (WeSpeaker ResNet34 / CAM++, 3D-Speaker CAM++):
//! one input `[batch, frames, 80]` of mean-normalized Kaldi fbank, one output
//! `[batch, dim]`. The model's `normalize_samples` metadata says whether it
//! expects samples in [-1, 1] (`1`) or int16 range (`0`, the WeSpeaker
//! default).

use std::path::Path;

use ndarray::Array3;
use ort::inputs;
use ort::session::Session;
use ort::value::TensorRef;

use super::fbank::{self, Fbank, NUM_BINS};
use crate::onnx::session;
use crate::TranscribeError;

pub struct SpeakerEmbedder {
    session: Session,
    input_name: String,
    scale: f32,
    fbank: Fbank,
    dim: usize,
}

impl SpeakerEmbedder {
    /// `threads`: intra-op threads for the model (0 = ONNX Runtime default).
    pub fn new(model_path: &Path, threads: usize) -> Result<Self, TranscribeError> {
        let session = session::create_session_with_threads(model_path, threads)?;
        let input_name = session
            .inputs()
            .first()
            .map(|i| i.name().to_string())
            .ok_or_else(|| TranscribeError::Config("speaker model has no input".into()))?;
        let normalized = session::read_metadata_str(&session, "normalize_samples")?
            .map(|v| v.trim() == "1")
            .unwrap_or(false);
        let dim = session::read_metadata_str(&session, "output_dim")?
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        Ok(Self {
            session,
            input_name,
            scale: if normalized { 1.0 } else { 32768.0 },
            fbank: Fbank::new(),
            dim,
        })
    }

    /// Embedding size, when the model declares it (0 = unknown until the
    /// first call).
    pub fn dim(&self) -> usize {
        self.dim
    }

    /// L2-normalized embeddings for clips of EQUAL length (one batch).
    /// Clips shorter than one fbank frame get an all-zero vector.
    pub fn embed_batch(&mut self, clips: &[&[f32]]) -> Result<Vec<Vec<f32>>, TranscribeError> {
        let Some(first) = clips.first() else {
            return Ok(Vec::new());
        };
        let frames = Fbank::num_frames(first.len());
        if frames == 0 {
            return Ok(vec![vec![0.0; self.dim.max(1)]; clips.len()]);
        }
        let mut input = Array3::<f32>::zeros((clips.len(), frames, NUM_BINS));
        for (b, clip) in clips.iter().enumerate() {
            debug_assert_eq!(clip.len(), first.len(), "embed_batch needs equal lengths");
            let mut feats = self.fbank.compute(clip, self.scale);
            fbank::subtract_mean(&mut feats);
            let n = feats.len().min(frames * NUM_BINS);
            input
                .slice_mut(ndarray::s![b, .., ..])
                .as_slice_mut()
                .expect("standard layout")[..n]
                .copy_from_slice(&feats[..n]);
        }

        let tensor = TensorRef::from_array_view(input.view())?;
        let outputs = self
            .session
            .run(inputs![self.input_name.as_str() => tensor])?;
        let out = outputs[0].try_extract_array::<f32>()?;
        let out = out
            .to_owned()
            .into_dimensionality::<ndarray::Ix2>()
            .map_err(|e| TranscribeError::Inference(format!("speaker model output: {e}")))?;
        self.dim = out.ncols();
        Ok(out
            .rows()
            .into_iter()
            .map(|row| {
                let mut v = row.to_vec();
                normalize(&mut v);
                v
            })
            .collect())
    }
}

pub(crate) fn normalize(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-9 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
}
