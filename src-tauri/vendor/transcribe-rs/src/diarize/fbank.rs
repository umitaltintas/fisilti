//! Kaldi-compatible log-mel filterbank, the front end every WeSpeaker /
//! 3D-Speaker embedding model was trained on (`torchaudio.compliance.kaldi
//! .fbank` with its defaults: 25 ms Povey window, 10 ms shift, pre-emphasis
//! 0.97, DC removal, 512-point FFT, 80 bins from 20 Hz to Nyquist, no dither,
//! `snip_edges`).

use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

pub const SAMPLE_RATE: usize = 16_000;
pub const NUM_BINS: usize = 80;
/// 25 ms.
pub const FRAME_LENGTH: usize = 400;
/// 10 ms.
pub const FRAME_SHIFT: usize = 160;
const FFT_SIZE: usize = 512;
const PREEMPH: f32 = 0.97;
const LOW_FREQ: f32 = 20.0;

pub struct Fbank {
    window: Vec<f32>,
    /// `NUM_BINS` triangular filters as (first FFT bin, weights).
    banks: Vec<(usize, Vec<f32>)>,
    fft: Arc<dyn Fft<f32>>,
}

impl Default for Fbank {
    fn default() -> Self {
        Self::new()
    }
}

fn mel(f: f32) -> f32 {
    1127.0 * (1.0 + f / 700.0).ln()
}

impl Fbank {
    pub fn new() -> Self {
        Self::with_high_freq(SAMPLE_RATE as f32 / 2.0)
    }

    /// Like [`Self::new`] with the top of the mel filters at `high_freq` Hz.
    pub fn with_high_freq(high_freq: f32) -> Self {
        let window = (0..FRAME_LENGTH)
            .map(|i| {
                let hann = 0.5
                    - 0.5
                        * (2.0 * std::f64::consts::PI * i as f64 / (FRAME_LENGTH - 1) as f64).cos();
                hann.powf(0.85) as f32
            })
            .collect();

        let (lo, hi) = (mel(LOW_FREQ), mel(high_freq));
        let delta = (hi - lo) / (NUM_BINS + 1) as f32;
        let half = FFT_SIZE / 2;
        let banks = (0..NUM_BINS)
            .map(|m| {
                let left = lo + m as f32 * delta;
                let center = left + delta;
                let right = center + delta;
                let mut first = None;
                let mut weights = Vec::new();
                for bin in 0..half {
                    let f = mel(bin as f32 * SAMPLE_RATE as f32 / FFT_SIZE as f32);
                    let w = ((f - left) / (center - left)).min((right - f) / (right - center));
                    if w > 0.0 {
                        first.get_or_insert(bin);
                        weights.push(w);
                    } else if first.is_some() {
                        break;
                    }
                }
                (first.unwrap_or(0), weights)
            })
            .collect();

        let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
        Self { window, banks, fft }
    }

    /// Number of frames `compute` returns for `n` samples.
    pub fn num_frames(n: usize) -> usize {
        if n < FRAME_LENGTH {
            0
        } else {
            1 + (n - FRAME_LENGTH) / FRAME_SHIFT
        }
    }

    /// Log-mel features, row-major `[frames][NUM_BINS]`. `scale` multiplies
    /// the samples first (32768 for models trained on int16-range audio).
    pub fn compute(&self, samples: &[f32], scale: f32) -> Vec<f32> {
        let frames = Self::num_frames(samples.len());
        let mut out = vec![0f32; frames * NUM_BINS];
        let mut frame = [0f32; FRAME_LENGTH];
        let mut buf = vec![Complex32::new(0.0, 0.0); FFT_SIZE];
        let mut scratch = vec![Complex32::new(0.0, 0.0); self.fft.get_inplace_scratch_len()];
        let mut power = [0f32; FFT_SIZE / 2 + 1];

        for t in 0..frames {
            let src = &samples[t * FRAME_SHIFT..t * FRAME_SHIFT + FRAME_LENGTH];
            let mean = src.iter().map(|&x| x as f64).sum::<f64>() as f32 / FRAME_LENGTH as f32;
            for (d, &s) in frame.iter_mut().zip(src) {
                *d = (s - mean) * scale;
            }
            for i in (1..FRAME_LENGTH).rev() {
                frame[i] -= PREEMPH * frame[i - 1];
            }
            frame[0] -= PREEMPH * frame[0];

            for (i, c) in buf.iter_mut().enumerate() {
                *c = Complex32::new(
                    if i < FRAME_LENGTH {
                        frame[i] * self.window[i]
                    } else {
                        0.0
                    },
                    0.0,
                );
            }
            self.fft.process_with_scratch(&mut buf, &mut scratch);
            for (p, c) in power.iter_mut().zip(&buf) {
                *p = c.norm_sqr();
            }

            let row = &mut out[t * NUM_BINS..(t + 1) * NUM_BINS];
            for (dst, (first, weights)) in row.iter_mut().zip(&self.banks) {
                let e: f32 = weights
                    .iter()
                    .zip(&power[*first..])
                    .map(|(w, p)| w * p)
                    .sum();
                *dst = e.max(f32::EPSILON).ln();
            }
        }
        out
    }
}

/// Subtract the per-bin mean over time (utterance CMN), in place.
pub fn subtract_mean(feats: &mut [f32]) {
    let frames = feats.len() / NUM_BINS;
    if frames == 0 {
        return;
    }
    let mut mean = [0f64; NUM_BINS];
    for row in feats.chunks(NUM_BINS) {
        for (m, &v) in mean.iter_mut().zip(row) {
            *m += v as f64;
        }
    }
    for m in mean.iter_mut() {
        *m /= frames as f64;
    }
    for row in feats.chunks_mut(NUM_BINS) {
        for (v, m) in row.iter_mut().zip(mean.iter()) {
            *v -= *m as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_count_matches_snip_edges() {
        assert_eq!(Fbank::num_frames(399), 0);
        assert_eq!(Fbank::num_frames(400), 1);
        assert_eq!(Fbank::num_frames(16_000), 98);
    }

    #[test]
    fn a_tone_lights_up_the_matching_bin() {
        let fb = Fbank::new();
        let tone: Vec<f32> = (0..16_000)
            .map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 16_000.0).sin() * 0.5)
            .collect();
        let feats = fb.compute(&tone, 32768.0);
        let row = &feats[50 * NUM_BINS..51 * NUM_BINS];
        let peak = row
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        // 1 kHz on the 20 Hz..8 kHz Kaldi mel scale lands near bin 26.
        assert!((23..=29).contains(&peak), "peak bin {peak}");
    }
}
