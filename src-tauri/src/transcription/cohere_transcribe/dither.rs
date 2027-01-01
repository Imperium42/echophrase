// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Faint noise in place of digital silence.
//!
//! The model never saw exact zeros in training and answers them with invented
//! text: one click in 20 s of zeros gave up to 506 tokens of "The, the, the".
//! With noise at -80 dBFS in the zeros it hears no speech, as it should. 1e-5
//! (what Cohere's own extractor adds everywhere) was measured to be too little.
//!
//! Only a full second or more below 16-bit resolution is touched. Do not loosen
//! that: noise in the quiet parts of real recordings changed a transcript. In 33
//! recordings the longest such stretch was 0.39 s, so they stay bit-exact.

use std::borrow::Cow;

/// Samples below this are digital silence. Less than one step of 16-bit audio
/// (3e-5), but not zero: a lossy file decodes silence to tiny values.
const SILENT_BELOW: f32 = 2e-5;
/// Shortest stretch to fill (1 s).
const MIN_RUN: usize = super::SAMPLE_RATE;
/// Standard deviation of the noise (-80 dBFS).
const NOISE_LEVEL: f32 = 1e-4;

/// `samples` with noise in every stretch of digital silence. The noise is the
/// same on every call, so a transcript is reproducible.
pub fn fill_digital_silence(samples: &[f32]) -> Cow<'_, [f32]> {
    let is_silent = |x: &f32| x.abs() < SILENT_BELOW;
    let same_kind = |a: &f32, b: &f32| is_silent(a) == is_silent(b);

    let mut filled = Cow::Borrowed(samples);
    let mut noise = Noise(0x9E37_79B9);
    let mut start = 0;
    for run in samples.chunk_by(same_kind) {
        if run.len() >= MIN_RUN && is_silent(&run[0]) {
            for sample in &mut filled.to_mut()[start..start + run.len()] {
                *sample += noise.next() * NOISE_LEVEL;
            }
        }
        start += run.len();
    }
    filled
}

/// Uniform noise with a standard deviation of 1 (xorshift).
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32 - 0.5) * 12f32.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_long_silence_and_nothing_else() {
        let speech = [0.2, 0.0, 0.0, -0.1].repeat(100);
        assert!(matches!(fill_digital_silence(&speech), Cow::Borrowed(_)));
        // A pause in a recording: short digital silence, or long but one bit loud.
        for pause in [vec![0.0; 15_000], vec![3.1e-5; 40_000]] {
            let recording = [speech.clone(), pause, speech.clone()].concat();
            assert!(matches!(fill_digital_silence(&recording), Cow::Borrowed(_)));
        }

        let audio = [speech.clone(), vec![0.0; 16_000], speech.clone()].concat();
        let filled = fill_digital_silence(&audio);
        assert_eq!(filled.len(), audio.len());
        assert_eq!(filled[..398], audio[..398]);
        assert_eq!(filled[16_400..], audio[16_400..]);

        let gap = &filled[400..16_400];
        let rms = (gap.iter().map(|x| x * x).sum::<f32>() / gap.len() as f32).sqrt();
        assert!((rms / NOISE_LEVEL - 1.0).abs() < 0.05, "rms {rms}");
        assert_eq!(filled, fill_digital_silence(&audio));
    }

    #[test]
    fn the_noise_still_counts_as_silence() {
        let filled = fill_digital_silence(&[0.0; 16_000]).into_owned();
        assert!(crate::transcription::silence::is_near_silent(&filled));
        assert!(fill_digital_silence(&[]).is_empty());
    }
}
