// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Compressed audio / video-audio decoding (feature `decode`) via Symphonia.
//!
//! Covered by fixtures in `tests/audio/formats`: MP3, M4A/AAC (also bare ADTS),
//! FLAC, OGG/Vorbis, WAV (incl. ADPCM), AIFF, CAF and the audio track of MP4 and
//! MKV. MOV, M4V and ALAC share the same readers but have no fixture yet. Does
//! NOT cover Opus/WebM-Opus, WMA,
//! AMR/3GP, AC-3/DTS or DRM-protected files; those surface as
//! [`AudioError::UnsupportedFormat`] with a "convert to MP3, M4A, FLAC or WAV" hint.
//!
//! The container is detected by CONTENT (the extension is only a hint), and
//! output is always the canonical 16 kHz mono `f32` pipeline format. Use
//! [`open`] for a block-at-a-time [`DecodeStream`] (bounded memory for long
//! files) or [`decode_file`] for a whole [`AudioBuffer`].

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::sample::Sample;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::resample::StreamingResampler;
use crate::{AudioBuffer, AudioError, Result, TARGET_SAMPLE_RATE, sample};

const CONVERT_HINT: &str = "Convert it to MP3, M4A, FLAC or WAV and try again.";

/// Incremental decoder yielding 16 kHz mono `f32` blocks.
pub struct DecodeStream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    source_rate: Option<u32>,
    resampler: Option<(u32, StreamingResampler)>,
    interleaved: Vec<f32>,
    decoded_any: bool,
    finished: bool,
    truncated: bool,
}

/// Open `path` for streaming decode. Probes by content; the extension is a hint.
pub fn open(path: &Path) -> Result<DecodeStream> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| match e {
            SymError::IoError(io) => AudioError::Io(io),
            // A recognized container that fails to parse is damaged, not unsupported.
            SymError::DecodeError(m) => AudioError::Decode(format!(
                "This file looks corrupt or truncated ({m}). {CONVERT_HINT}"
            )),
            _ => AudioError::UnsupportedFormat(format!(
                "This file's format is not recognized as supported audio. {CONVERT_HINT}"
            )),
        })?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or(AudioError::NoAudioTrack)?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(AudioError::NoAudioTrack)?;
    let source_rate = params.sample_rate;
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|_| {
            AudioError::UnsupportedFormat(format!(
                "This file's audio codec is not supported (Opus, WMA, AMR, AC-3 and DRM-protected \
                 files are not). {CONVERT_HINT}"
            ))
        })?;

    Ok(DecodeStream {
        format,
        decoder,
        track_id,
        source_rate,
        resampler: None,
        interleaved: Vec::new(),
        decoded_any: false,
        finished: false,
        truncated: false,
    })
}

impl DecodeStream {
    /// Native sample rate declared by the file, if the container states one.
    pub fn source_rate(&self) -> Option<u32> {
        self.source_rate
    }

    /// True when the stream ended early on a damaged tail or a chained stream,
    /// so the decoded audio may be shorter than the file.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Next block of 16 kHz mono samples, or `None` at the end of the stream.
    ///
    /// Corrupt packets are skipped. A stream that ends (or hits a truncated
    /// tail) after at least one good packet is a normal end; a stream that
    /// never produced audio is an error.
    pub fn next_block(&mut self) -> Result<Option<Vec<f32>>> {
        while !self.finished {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => {
                    self.finished = true;
                    break;
                }
                // Chained streams (e.g. chained OGG): only the first is decoded.
                Err(SymError::ResetRequired) => {
                    self.finished = true;
                    self.truncated = true;
                    break;
                }
                // Truncated/corrupt tail: keep what was decoded.
                Err(SymError::IoError(_)) | Err(SymError::DecodeError(_)) if self.decoded_any => {
                    self.finished = true;
                    self.truncated = true;
                    break;
                }
                Err(SymError::IoError(e)) => return Err(AudioError::Io(e)),
                Err(e) => return Err(AudioError::Decode(e.to_string())),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let buf = match self.decoder.decode(&packet) {
                Ok(b) => b,
                Err(SymError::DecodeError(_)) => continue,
                Err(SymError::IoError(_)) if self.decoded_any => {
                    self.finished = true;
                    self.truncated = true;
                    break;
                }
                Err(e) => return Err(AudioError::Decode(e.to_string())),
            };
            let spec = buf.spec();
            let (rate, channels) = (spec.rate(), spec.channels().count() as u16);
            if rate == 0 || channels == 0 || buf.frames() == 0 {
                continue;
            }
            self.interleaved.resize(buf.samples_interleaved(), f32::MID);
            buf.copy_to_slice_interleaved(&mut self.interleaved);
            self.decoded_any = true;

            let mono = sample::downmix_to_mono(&self.interleaved, channels);
            let rs = match &mut self.resampler {
                Some((r, rs)) if *r == rate => rs,
                slot => {
                    &mut slot
                        .insert((rate, StreamingResampler::new(rate, TARGET_SAMPLE_RATE)))
                        .1
                }
            };
            let mut out =
                Vec::with_capacity(mono.len() * TARGET_SAMPLE_RATE as usize / rate as usize + 1);
            rs.process(&mono, &mut out);
            if !out.is_empty() {
                return Ok(Some(out));
            }
        }
        if self.decoded_any {
            Ok(None)
        } else {
            Err(AudioError::Decode(
                "No audio could be decoded from this file (it may be corrupt or empty).".into(),
            ))
        }
    }
}

/// Decode a whole file to a 16 kHz mono buffer.
pub fn decode_file(path: &Path) -> Result<AudioBuffer> {
    decode_file_limited(path, usize::MAX)
}

/// Like [`decode_file`] but stops with [`AudioError::TooLong`] as soon as the
/// output passes `max_samples`, so a huge file never gets fully buffered.
pub fn decode_file_limited(path: &Path, max_samples: usize) -> Result<AudioBuffer> {
    let mut stream = open(path)?;
    let mut samples = Vec::new();
    while let Some(block) = stream.next_block()? {
        samples.extend_from_slice(&block);
        if samples.len() > max_samples {
            return Err(AudioError::too_long(max_samples));
        }
    }
    Ok(AudioBuffer::new_16k(samples))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/audio/formats")
            .join(name)
    }

    fn assert_two_seconds_of_audio(name: &str) {
        let buf = decode_file(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(buf.sample_rate, TARGET_SAMPLE_RATE);
        let secs = buf.samples.len() as f32 / TARGET_SAMPLE_RATE as f32;
        assert!((1.8..2.4).contains(&secs), "{name}: {secs}s");
        assert!(sample::peak(&buf.samples) > 0.01, "{name}: silent");
    }

    #[test]
    fn decodes_mp3() {
        assert_two_seconds_of_audio("test-1-2.mp3");
    }
    #[test]
    fn decodes_m4a() {
        assert_two_seconds_of_audio("test-1-2.m4a");
    }
    #[test]
    fn decodes_flac() {
        assert_two_seconds_of_audio("test-1-2.flac");
    }
    #[test]
    fn decodes_ogg() {
        assert_two_seconds_of_audio("test-1-2.ogg");
    }
    #[test]
    fn decodes_mp4_audio_track() {
        assert_two_seconds_of_audio("test-1-2.mp4");
    }

    #[test]
    fn truncated_file_keeps_what_decoded() {
        let buf = decode_file(&fixture("truncated.mp3")).unwrap();
        assert!(!buf.samples.is_empty());
        assert!(buf.samples.len() < 2 * TARGET_SAMPLE_RATE as usize);
    }

    #[test]
    fn streaming_blocks_equal_batch() {
        let path = fixture("test-1-2.m4a");
        let mut stream = open(&path).unwrap();
        let mut joined = Vec::new();
        let mut blocks = 0;
        while let Some(b) = stream.next_block().unwrap() {
            blocks += 1;
            joined.extend_from_slice(&b);
        }
        assert!(blocks > 1, "expected several blocks, got {blocks}");
        assert_eq!(joined, decode_file(&path).unwrap().samples);
    }

    #[test]
    fn stereo_44k_wav_downmixes_and_resamples() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stereo-44k.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..44_100 {
            let v = ((i as f32 * 0.05).sin() * 12_000.0) as i16;
            w.write_sample(v).unwrap();
            w.write_sample(v).unwrap();
        }
        w.finalize().unwrap();
        let buf = decode_file(&path).unwrap();
        assert!(
            (15_900..=16_100).contains(&buf.samples.len()),
            "{}",
            buf.samples.len()
        );
        assert!(sample::peak(&buf.samples) > 0.2);
    }

    #[test]
    fn text_file_is_unsupported_format() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.mp3");
        std::fs::write(&path, "this is definitely not audio ".repeat(200)).unwrap();
        match open(&path) {
            Err(AudioError::UnsupportedFormat(m)) => assert!(m.contains("MP3, M4A, FLAC or WAV")),
            other => panic!("expected UnsupportedFormat, got {:?}", other.err()),
        }
    }

    #[test]
    fn missing_file_is_io_error() {
        assert!(matches!(
            open(Path::new("/no/such/file.mp3")),
            Err(AudioError::Io(_))
        ));
    }
    #[test]
    fn truncated_mp3_sets_truncated_flag_only_when_cut() {
        let mut full = open(&fixture("test-1-2.mp3")).unwrap();
        while full.next_block().unwrap().is_some() {}
        assert!(!full.truncated());
    }

    #[test]
    fn garbage_riff_wave_reports_corrupt_not_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.wav");
        let mut bytes = b"RIFF\xff\xff\xff\x7fWAVE".to_vec();
        bytes.extend(std::iter::repeat_n(0xA5u8, 4096));
        std::fs::write(&path, bytes).unwrap();
        match open(&path) {
            Err(AudioError::Decode(m)) => assert!(m.contains("corrupt"), "{m}"),
            other => panic!("expected Decode, got {:?}", other.err()),
        }
    }
    #[test]
    fn decodes_aiff() {
        assert_two_seconds_of_audio("test-1-2.aiff");
    }

    #[test]
    fn decodes_caf() {
        assert_two_seconds_of_audio("test-1-2.caf");
    }

    #[test]
    fn decodes_mkv_audio_track() {
        assert_two_seconds_of_audio("test-1-2.mkv");
    }

    #[test]
    fn decodes_bare_aac_adts() {
        assert_two_seconds_of_audio("test-1-2.aac");
    }

    #[test]
    fn limited_decode_stops_with_too_long() {
        match decode_file_limited(&fixture("test-1-2.mp3"), 1_000) {
            Err(AudioError::TooLong { max_hours }) => assert_eq!(max_hours, 1),
            other => panic!("expected TooLong, got {:?}", other.err()),
        }
        // A cap above the real length still decodes.
        assert!(decode_file_limited(&fixture("test-1-2.mp3"), 10 * 16_000).is_ok());
    }
}
