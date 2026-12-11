// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! [`AudioSource`] - the single switch point between audio that lives in a
//! FILE on disk and audio already in MEMORY.
//!
//! Every consumer (transcription backends, the CLI, the future MCP server)
//! resolves input through this enum instead of choosing its own I/O strategy.
//! Live capture produces `Memory`; file-drop/explicit paths produce `File`;
//! downstream code cannot tell the difference.

use std::borrow::Cow;
use std::path::PathBuf;

use crate::{Result, TARGET_SAMPLE_RATE, resample, sample, wav};

/// Mono `f32` samples plus the rate they were captured/decoded at.
#[derive(Debug, Clone)]
pub struct AudioBuffer {
    /// Mono samples, normalized to `[-1.0, 1.0]`.
    pub samples: Vec<f32>,
    /// Sample rate of `samples` in Hz.
    pub sample_rate: u32,
}

impl AudioBuffer {
    /// Wrap samples that are ALREADY at the canonical 16 kHz rate.
    pub fn new_16k(samples: Vec<f32>) -> Self {
        Self {
            samples,
            sample_rate: TARGET_SAMPLE_RATE,
        }
    }

    /// Consume the buffer, resampling to 16 kHz only if needed.
    pub fn into_mono_16k(self) -> Vec<f32> {
        if self.sample_rate == TARGET_SAMPLE_RATE {
            self.samples
        } else {
            resample::resample_linear(&self.samples, self.sample_rate, TARGET_SAMPLE_RATE)
        }
    }

    /// Duration in whole milliseconds.
    pub fn duration_ms(&self) -> u32 {
        sample::duration_ms(&self.samples, self.sample_rate)
    }
}

/// True when `path` starts with a RIFF/WAVE header (content sniff, not extension).
fn is_riff_wave(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 12];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && &head[0..4] == b"RIFF"
        && &head[8..12] == b"WAVE"
}

/// Native sample rate of an audio file, when it can be determined cheaply.
pub fn file_sample_rate(path: &std::path::Path) -> Option<u32> {
    if is_riff_wave(path)
        && let Ok(r) = hound::WavReader::open(path)
    {
        return Some(r.spec().sample_rate);
    }
    #[cfg(feature = "decode")]
    {
        crate::decode::open(path).ok()?.source_rate()
    }
    #[cfg(not(feature = "decode"))]
    {
        None
    }
}

/// Decode any supported file to 16 kHz mono. RIFF/WAVE goes through hound first
/// so plain WAV output stays bit-identical; anything hound rejects (ADPCM,
/// non-WAV) falls back to Symphonia when the `decode` feature is on.
fn read_file_mono_16k(path: &std::path::Path) -> Result<Vec<f32>> {
    read_file_mono_16k_limited(path, usize::MAX)
}

/// [`AudioSource::File`] resolution with a memory guard: fails with
/// [`crate::AudioError::TooLong`] when the 16 kHz mono result would pass
/// `max_samples`. WAV is checked from its header before reading; compressed
/// formats are cut off mid-decode, so a huge file is never fully buffered.
pub fn read_file_mono_16k_limited(path: &std::path::Path, max_samples: usize) -> Result<Vec<f32>> {
    if is_riff_wave(path) {
        if let Ok(r) = hound::WavReader::open(path) {
            let rate = u64::from(r.spec().sample_rate.max(1));
            let out_samples = u64::from(r.duration()) * u64::from(TARGET_SAMPLE_RATE) / rate;
            if out_samples > max_samples as u64 {
                return Err(crate::AudioError::too_long(max_samples));
            }
        }
        match wav::read_wav_mono_16k(path) {
            Ok(samples) => return Ok(samples),
            // Hound format errors (ADPCM and other non-PCM codecs report
            // `FormatError`/`Unsupported`) fall through to Symphonia, which then
            // decodes or reports a corrupt file. I/O errors surface unchanged.
            #[cfg(feature = "decode")]
            Err(crate::AudioError::Wav(
                hound::Error::Unsupported | hound::Error::FormatError(_),
            )) => {}
            Err(e) => return Err(e),
        }
    }
    #[cfg(feature = "decode")]
    {
        Ok(crate::decode::decode_file_limited(path, max_samples)?.samples)
    }
    #[cfg(not(feature = "decode"))]
    {
        wav::read_wav_mono_16k(path)
    }
}

/// Where a piece of audio comes from: a file on disk or an in-memory buffer.
#[derive(Debug, Clone)]
pub enum AudioSource {
    /// An audio file on disk (file-drop, explicit path, CLI input). WAV always;
    /// MP3/M4A/FLAC/OGG/MP4... with the `decode` feature.
    File(PathBuf),
    /// Samples already in memory (live capture, upstream processing).
    Memory(AudioBuffer),
}

impl AudioSource {
    /// Source backed by a file path.
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        Self::File(path.into())
    }

    /// Source backed by in-memory samples already at 16 kHz mono.
    pub fn from_samples_16k(samples: Vec<f32>) -> Self {
        Self::Memory(AudioBuffer::new_16k(samples))
    }

    /// Resolve to the canonical pipeline format: 16 kHz mono `f32`.
    ///
    /// `File` decodes + downmixes + resamples; `Memory` resamples only if its
    /// rate differs. An already-16k memory buffer is borrowed, not copied.
    pub fn samples_mono_16k(&self) -> Result<Cow<'_, [f32]>> {
        match self {
            Self::File(path) => Ok(Cow::Owned(read_file_mono_16k(path)?)),
            Self::Memory(buf) if buf.sample_rate == TARGET_SAMPLE_RATE => {
                Ok(Cow::Borrowed(&buf.samples))
            }
            Self::Memory(buf) => Ok(Cow::Owned(resample::resample_linear(
                &buf.samples,
                buf.sample_rate,
                TARGET_SAMPLE_RATE,
            ))),
        }
    }

    /// Canonical WAV bytes (16 kHz mono 32-bit float).
    ///
    /// Files pass through decode -> encode so consumers always receive the same
    /// format regardless of what was on disk.
    pub fn to_wav_bytes(&self) -> Result<Vec<u8>> {
        wav::encode_wav_f32_mono_16k(&self.samples_mono_16k()?)
    }

    /// Duration in whole milliseconds (decodes `File` sources to count).
    pub fn duration_ms(&self) -> Result<u32> {
        match self {
            Self::File(_) => {
                let samples = self.samples_mono_16k()?;
                Ok(sample::duration_ms(&samples, TARGET_SAMPLE_RATE))
            }
            Self::Memory(buf) => Ok(buf.duration_ms()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    /// The core guarantee: the SAME audio via File and via Memory resolves to
    /// the same pipeline samples.
    #[test]
    fn file_and_memory_sources_are_equivalent() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("src.wav");
        // 48 kHz mono so the File path exercises resampling too.
        let samples_48k: Vec<f32> = (0..4800).map(|i| ((i as f32) * 0.01).sin() * 0.5).collect();
        wav::write_wav_i16_mono(&path, 48_000, &samples_48k).unwrap();

        let from_file = AudioSource::from_path(&path)
            .samples_mono_16k()
            .unwrap()
            .into_owned();

        // Memory source: decode the same file, then resolve through Memory.
        let decoded = wav::read_wav(&path).unwrap();
        let from_memory = AudioSource::Memory(decoded)
            .samples_mono_16k()
            .unwrap()
            .into_owned();

        assert_eq!(from_file, from_memory);
        assert_eq!(from_file.len(), 1600); // 0.1s at 16k
    }

    #[test]
    fn memory_16k_borrows_without_copy() {
        let src = AudioSource::from_samples_16k(vec![0.1, 0.2]);
        match src.samples_mono_16k().unwrap() {
            Cow::Borrowed(s) => assert_eq!(s, &[0.1, 0.2]),
            Cow::Owned(_) => panic!("16k memory source should borrow"),
        }
    }

    #[test]
    fn memory_non_16k_resamples() {
        let buf = AudioBuffer {
            samples: vec![0.0; 4800],
            sample_rate: 48_000,
        };
        let src = AudioSource::Memory(buf);
        assert_eq!(src.samples_mono_16k().unwrap().len(), 1600);
        assert_eq!(src.duration_ms().unwrap(), 100);
    }

    #[test]
    fn wav_bytes_from_memory_source() {
        let src = AudioSource::from_samples_16k(vec![0.25, -0.25]);
        let bytes = src.to_wav_bytes().unwrap();
        let reader = hound::WavReader::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(reader.spec().sample_rate, TARGET_SAMPLE_RATE);
        assert_eq!(reader.spec().channels, 1);
    }

    #[test]
    fn missing_file_is_an_error() {
        let src = AudioSource::from_path("/definitely/not/here.wav");
        assert!(src.samples_mono_16k().is_err());
    }
    #[cfg(feature = "decode")]
    #[test]
    fn adpcm_wav_falls_back_to_symphonia() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/audio/formats/test-1-2-adpcm.wav");
        let samples = read_file_mono_16k(&path).expect("ADPCM WAV should decode via Symphonia");
        let secs = samples.len() as f32 / TARGET_SAMPLE_RATE as f32;
        assert!((1.5..2.6).contains(&secs), "got {secs}s");
    }

    #[test]
    fn wav_over_the_cap_is_rejected_from_the_header() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("long.wav");
        wav::write_wav_i16_mono(&path, 16_000, &vec![0.1; 16_000 * 3]).unwrap();
        assert!(matches!(
            read_file_mono_16k_limited(&path, 16_000 * 2),
            Err(crate::AudioError::TooLong { .. })
        ));
        assert_eq!(
            read_file_mono_16k_limited(&path, 16_000 * 4).unwrap().len(),
            16_000 * 3
        );
    }
}
