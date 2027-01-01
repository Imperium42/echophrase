// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! NeMo-style log-mel features, as `scripts/bench/cohere_transcribe.py::mel()`.
//!
//! Preemphasis 0.97, zero-padded centered frames, a symmetric Hann(400) centered
//! in 512, power spectrum, Slaney mel filters, `ln(x + 2^-24)`, then per mel bin
//! mean and unbiased std over the valid frames only.
//!
//! Not the same as `qwen3_asr/mel.rs` (Whisper-style: other FFT size, padding,
//! log and normalization), so the two cannot be shared.

use ndarray::{Array3, s};
use rustfft::{Fft, FftPlanner, num_complex::Complex};
use std::f64::consts::PI;
use std::sync::Arc;

const SAMPLE_RATE: f64 = 16_000.0;
const N_FFT: usize = 512;
const WINDOW: usize = 400;
/// Samples per feature frame (10 ms).
pub const HOP: usize = 160;
const FFT_BINS: usize = N_FFT / 2 + 1;
const PREEMPHASIS: f32 = 0.97;
const LOG_GUARD: f32 = 1.0 / (1 << 24) as f32;
const STD_GUARD: f64 = 1e-5;

/// One triangular mel filter: the weights of consecutive FFT bins from `first_bin`.
struct MelFilter {
    first_bin: usize,
    weights: Vec<f32>,
}

/// The precomputed window, filters and FFT plan for a number of mel bins.
pub struct MelFrontend {
    fft: Arc<dyn Fft<f64>>,
    window: Vec<f64>,
    filters: Vec<MelFilter>,
}

impl MelFrontend {
    pub fn new(n_mels: usize) -> Self {
        Self {
            fft: FftPlanner::new().plan_fft_forward(N_FFT),
            window: centered_hann(),
            filters: slaney_filters(n_mels),
        }
    }

    /// Features `[1, n_mels, T]` of 16 kHz mono samples, and how many of the `T`
    /// frames are valid. Frames after the valid ones are zero.
    ///
    /// `pad_frames` zero-pads the FEATURES up to that many frames (never the
    /// audio), for DirectML's one fast input shape. 0 = no padding.
    pub fn features(&self, audio: &[f32], pad_frames: usize) -> (Array3<f32>, usize) {
        let valid = audio.len() / HOP;
        let n_mels = self.filters.len();
        // The reference has one more (always zero) frame than the valid ones.
        let mut features = Array3::<f32>::zeros((1, n_mels, (valid + 1).max(pad_frames)));

        let mut buffer = vec![Complex::new(0.0, 0.0); N_FFT];
        let mut scratch = vec![Complex::new(0.0, 0.0); self.fft.get_inplace_scratch_len()];
        for frame in 0..valid {
            self.windowed_frame(audio, frame, &mut buffer);
            self.fft.process_with_scratch(&mut buffer, &mut scratch);
            for (mel, filter) in self.filters.iter().enumerate() {
                let energy: f32 = buffer[filter.first_bin..]
                    .iter()
                    .zip(&filter.weights)
                    .map(|(bin, weight)| bin.norm_sqr() as f32 * weight)
                    .sum();
                features[[0, mel, frame]] = (energy + LOG_GUARD).ln();
            }
        }

        for mut row in features.slice_mut(s![0, .., ..valid]).rows_mut() {
            let count = valid as f64;
            let mean = row.iter().map(|&x| x as f64).sum::<f64>() / count;
            let squares = row.iter().map(|&x| (x as f64 - mean).powi(2)).sum::<f64>();
            let std = (squares / (count - 1.0).max(1.0)).sqrt() + STD_GUARD;
            row.mapv_inplace(|x| ((x as f64 - mean) / std) as f32);
        }
        (features, valid)
    }

    /// Frame `frame` (centered on sample `frame * HOP`), preemphasized and windowed.
    fn windowed_frame(&self, audio: &[f32], frame: usize, out: &mut [Complex<f64>]) {
        let start = (frame * HOP) as isize - (N_FFT / 2) as isize;
        for (i, (slot, window)) in out.iter_mut().zip(&self.window).enumerate() {
            let sample = usize::try_from(start + i as isize)
                .ok()
                .and_then(|at| {
                    let current = audio.get(at)?;
                    let previous = at.checked_sub(1).map_or(0.0, |before| audio[before]);
                    Some(current - PREEMPHASIS * previous)
                })
                .unwrap_or(0.0);
            *slot = Complex::new(sample as f64 * window, 0.0);
        }
    }
}

/// Symmetric Hann window of `WINDOW` samples, zero-padded to the middle of `N_FFT`.
fn centered_hann() -> Vec<f64> {
    let offset = (N_FFT - WINDOW) / 2;
    (0..N_FFT)
        .map(|i| match i.checked_sub(offset) {
            Some(n) if n < WINDOW => 0.5 - 0.5 * (2.0 * PI * n as f64 / (WINDOW - 1) as f64).cos(),
            _ => 0.0,
        })
        .collect()
}

/// Slaney-scale, Slaney-normalized triangular filters over 0 Hz to Nyquist.
fn slaney_filters(n_mels: usize) -> Vec<MelFilter> {
    const LINEAR_MELS: f64 = 15.0;
    let nyquist = SAMPLE_RATE / 2.0;
    let mel_to_hz = |mel: f64| {
        if mel < LINEAR_MELS {
            200.0 * mel / 3.0
        } else {
            1000.0 * 6.4_f64.powf((mel - LINEAR_MELS) / 27.0)
        }
    };
    let max_mel = LINEAR_MELS + 27.0 * (nyquist / 1000.0).ln() / 6.4_f64.ln();
    let points: Vec<f64> = (0..n_mels + 2)
        .map(|i| mel_to_hz(max_mel * i as f64 / (n_mels + 1) as f64))
        .collect();

    points
        .windows(3)
        .map(|p| {
            let (low, center, high) = (p[0], p[1], p[2]);
            let weight = |bin: usize| {
                let hz = nyquist * bin as f64 / (FFT_BINS - 1) as f64;
                let rising = (hz - low) / (center - low);
                let falling = (high - hz) / (high - center);
                (rising.min(falling).max(0.0) * 2.0 / (high - low)) as f32
            };
            let bins = || (0..FFT_BINS).filter(|&bin| weight(bin) > 0.0);
            MelFilter {
                first_bin: bins().next().unwrap_or(0),
                weights: bins().map(weight).collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const N_MELS: usize = 128;

    fn repo_file(path: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(path)
    }

    fn fixture() -> Vec<f32> {
        echo_audio::wav::read_wav_mono_16k(&repo_file("tests/audio/test-1-2.wav")).unwrap()
    }

    #[derive(serde::Deserialize)]
    struct Golden {
        frames: usize,
        frame_stride: usize,
        features: Vec<Vec<f32>>,
    }

    #[test]
    fn matches_the_python_reference() {
        let json =
            std::fs::read_to_string(repo_file("tests/audio/golden/cohere-mel-test-1-2.json"))
                .unwrap();
        let golden: Golden = serde_json::from_str(&json).unwrap();

        let (features, valid) = MelFrontend::new(N_MELS).features(&fixture(), 0);
        assert_eq!(valid, golden.frames);
        let mut worst = 0.0f32;
        for (row, expected) in golden.features.iter().enumerate() {
            assert_eq!(expected.len(), N_MELS);
            for (mel, want) in expected.iter().enumerate() {
                let got = features[[0, mel, row * golden.frame_stride]];
                worst = worst.max((got - want).abs());
            }
        }
        assert!(worst < 1e-3, "worst absolute difference {worst}");
    }

    #[test]
    fn padding_only_appends_zero_frames() {
        let frontend = MelFrontend::new(N_MELS);
        let (plain, valid) = frontend.features(&fixture(), 0);
        let (padded, padded_valid) = frontend.features(&fixture(), 500);
        assert_eq!(padded_valid, valid);
        assert_eq!(padded.shape(), [1, N_MELS, 500]);
        let kept = plain.shape()[2];
        assert_eq!(padded.slice(s![.., .., ..kept]), plain);
        assert!(padded.slice(s![.., .., valid..]).iter().all(|&x| x == 0.0));
    }

    #[test]
    fn tiny_clips_do_not_panic_or_give_nan() {
        let frontend = MelFrontend::new(N_MELS);
        for samples in [0, 1, HOP - 1, HOP, HOP + 1, 3 * HOP] {
            let (features, valid) = frontend.features(&vec![0.1; samples], 0);
            assert_eq!(valid, samples / HOP);
            assert!(features.iter().all(|x| x.is_finite()), "{samples} samples");
        }
    }
}
