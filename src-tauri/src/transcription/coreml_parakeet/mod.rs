// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! NVIDIA Parakeet TDT 0.6B v3 through Apple Core ML (macOS only).
//!
//! A self-contained engine: give it a directory with the four compiled Core ML
//! models and the vocabulary, then hand it 16 kHz mono samples.
//!
//! ```ignore
//! let mut engine = CoreMlParakeet::load(model_dir, EncoderUnits::Gpu)?;
//! let text = engine.transcribe_samples(&samples)?;
//! ```
//!
//! # Attribution
//!
//! The algorithm (TDT greedy decoding, the pending-token flush, empty-window
//! recovery, long-audio window planning and the overlap merge) is ported from
//! FluidAudio, <https://github.com/FluidInference/FluidAudio>, Copyright
//! Fluid Inference, licensed under the Apache License, Version 2.0. The files
//! of this module have been translated from Swift to Rust and modified. The
//! model files are FluidInference's Core ML conversion of NVIDIA's
//! `parakeet-tdt-0.6b-v3` (CC BY 4.0).
//!
//! # Files expected in the model directory
//!
//! `Preprocessor.mlmodelc`, `Encoder.mlmodelc`, `Decoder.mlmodelc`,
//! `JointDecisionv3.mlmodelc` and `parakeet_vocab.json`. The models are Core
//! ML specification 8, so they load on macOS 14.0 and later only
//! ([`CoreMlParakeet::os_supported`]); on 13.x `load` returns an error.
//!
//! # How it works
//!
//! - The model input is fixed at 15 s. Audio up to 15 s is one window
//!   (`decode.rs`).
//! - Longer audio is cut into overlapping windows of 14.96 s that share 2 s,
//!   with window starts moved to a nearby pause when there is one
//!   (`chunking.rs`). Each window is decoded from a fresh decoder state, so
//!   the encoder works on the next window while threads decode the ones that
//!   are ready. Every token carries its global encoder frame.
//! - Neighbouring windows both decode the audio they share. The merge
//!   (`merge.rs`) finds the tokens both agree on and splices there, so words
//!   at a seam come out once.
//! - `transcription/coreml/runtime.rs` holds every Core ML call and all the
//!   `unsafe`.
//!
//! # Threading
//!
//! Apple documents `MLModel` as usable from any thread but by one thread at a
//! time. [`CoreMlParakeet`] is therefore `Send` and not `Sync`, and
//! `transcribe_samples` takes `&mut self`: keep it in a `Mutex` like the other
//! cached models. Do not call it on the main thread (a cold load takes
//! seconds, a transcription tens of milliseconds and more).
//!
//! # Not ported from FluidAudio
//!
//! Seam-gap repair (re-decoding gaps the merge left between windows),
//! dual-decode arbitration, language hints, custom vocabulary bias, the
//! streaming API and cancellation checks.

mod chunking;
mod decode;
mod merge;
mod vocab;

use std::path::Path;

use anyhow::{Context, Result};

use crate::transcription::coreml::runtime;
use chunking::{FRAME_SAMPLES, MODEL_SAMPLES};
use decode::{Pipeline, WindowJob, WindowOptions};
use merge::{Seam, Token};
use vocab::Vocab;

/// Sample rate the engine expects.
#[allow(dead_code)] // public API the app does not call yet
pub const SAMPLE_RATE: usize = 16_000;

/// Audio shorter than this (0.3 s) transcribes to an empty string.
pub const MIN_SAMPLES: usize = 4_800;

/// Where the encoder runs. The other three models are placed as FluidAudio
/// places them: preprocessor on the CPU, decoder and joint on CPU + Neural
/// Engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncoderUnits {
    /// CPU + GPU (Metal).
    Gpu,
    /// CPU + Apple Neural Engine.
    #[allow(dead_code)] // public API the app does not call yet
    NeuralEngine,
}

/// A loaded Parakeet TDT v3 Core ML engine.
///
/// `Send` (its Core ML objects may move between threads) but not `Sync`: one
/// thread at a time.
pub struct CoreMlParakeet {
    pipeline: Pipeline,
    vocab: Vocab,
}

impl CoreMlParakeet {
    /// Whether this macOS version can load the model files (14.0 and later).
    #[allow(dead_code)] // public API the app does not call yet
    pub fn os_supported() -> bool {
        runtime::os_can_load_models()
    }

    /// Load the four models and the vocabulary from `model_dir`.
    ///
    /// The first load on a machine (and the first after a macOS update) makes
    /// Core ML specialize each model for the device, which takes seconds;
    /// later loads reuse its cache. Blocks until done.
    pub fn load(model_dir: &Path, encoder_on: EncoderUnits) -> Result<Self> {
        let vocab = Vocab::load(&model_dir.join("parakeet_vocab.json"))?;
        let pipeline = Pipeline::load(model_dir, encoder_on)
            .with_context(|| format!("loading Core ML Parakeet from {}", model_dir.display()))?;
        Ok(Self { pipeline, vocab })
    }

    /// Run one throwaway window so the first real transcription does not pay
    /// Core ML's first-prediction setup. Optional.
    pub fn warm_up(&mut self) -> Result<()> {
        self.transcribe_samples(&vec![0.0; SAMPLE_RATE]).map(drop)
    }

    /// Transcribe 16 kHz mono samples in the range -1..=1.
    ///
    /// Any length: audio over 15 s is windowed and merged. Audio shorter than
    /// [`MIN_SAMPLES`] returns an empty string. Errors (never panics) when
    /// Core ML fails.
    pub fn transcribe_samples(&mut self, samples: &[f32]) -> Result<String> {
        if samples.len() < MIN_SAMPLES {
            return Ok(String::new());
        }
        let tokens = runtime::autorelease_pool(|| self.transcribe_tokens(samples))?;
        Ok(self.vocab.text(&tokens))
    }

    fn transcribe_tokens(&mut self, samples: &[f32]) -> Result<Vec<Token>> {
        if samples.len() <= MODEL_SAMPLES {
            // One window. The declared length is rounded up to a whole
            // encoder frame (the padding is zeros anyway).
            let aligned = samples.len().div_ceil(FRAME_SAMPLES) * FRAME_SAMPLES;
            let declared = if aligned <= MODEL_SAMPLES {
                aligned
            } else {
                samples.len()
            };
            let job = WindowJob {
                samples,
                declared_len: declared,
                options: WindowOptions {
                    is_last: true,
                    flush: true,
                    frame_offset: 0,
                    emit_after_frame: None,
                },
            };
            let windows = self.pipeline.transcribe_windows(&[job], &self.vocab)?;
            return Ok(windows.into_iter().flatten().collect());
        }

        let plan = chunking::plan_windows(samples);
        let speech_threshold = chunking::adaptive_speech_threshold(samples);
        let jobs: Vec<WindowJob> = plan
            .iter()
            .map(|window| {
                let audio = &samples[window.context_start()..window.audio_end];
                WindowJob {
                    samples: audio,
                    declared_len: audio.len(),
                    options: WindowOptions {
                        is_last: window.is_last,
                        flush: window.is_last || chunking::has_quiet_tail(audio, speech_threshold),
                        frame_offset: window.decode_start_frame(),
                        emit_after_frame: window.emit_after_frame(),
                    },
                }
            })
            .collect();
        let windows = self.pipeline.transcribe_windows(&jobs, &self.vocab)?;

        let mut merged: Vec<Token> = Vec::new();
        for (index, tokens) in windows.into_iter().enumerate() {
            merged = match index.checked_sub(1) {
                None => tokens,
                Some(previous) => merge::merge_windows(
                    &merged,
                    &tokens,
                    &self.vocab,
                    Some(Seam {
                        left_end_frame: plan[previous].end_frame(),
                        right_decode_start_frame: plan[index].decode_start_frame(),
                    }),
                ),
            };
        }
        merge::enforce_monotonic_frames(&mut merged);
        if plan.len() > 1 {
            merged = merge::collapse_seam_word_duplicates(merged, &self.vocab);
        }
        Ok(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    const CLIPS: [&str; 5] = [
        "clip_005s.wav",
        "clip_015s.wav",
        "clip_030s.wav",
        "clip_060s.wav",
        "clip_240s.wav",
    ];

    fn model_dir() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        let dir = PathBuf::from(home)
            .join("Library/Application Support/FluidAudio/Models/parakeet-tdt-0.6b-v3");
        dir.join("Encoder.mlmodelc").is_dir().then_some(dir)
    }

    fn clip(name: &str) -> Vec<f32> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../spikes/coreml/clips")
            .join(name);
        let mut reader = hound::WavReader::open(&path)
            .unwrap_or_else(|e| panic!("opening {}: {e}", path.display()));
        assert_eq!(reader.spec().sample_rate, 16_000);
        assert_eq!(reader.spec().channels, 1);
        reader
            .samples::<i16>()
            .map(|s| f32::from(s.expect("sample")) / 32_768.0)
            .collect()
    }

    /// Lower-case words with punctuation stripped.
    fn words(text: &str) -> Vec<String> {
        text.split_whitespace()
            .map(|word| {
                word.chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
                    .to_lowercase()
            })
            .filter(|word| !word.is_empty())
            .collect()
    }

    /// The first place three words are immediately said again, if any.
    fn repeated_triple(words: &[String]) -> Option<String> {
        (0..words.len().saturating_sub(5))
            .find(|&i| words[i..i + 3] == words[i + 3..i + 6])
            .map(|i| words[i..i + 6].join(" "))
    }

    #[test]
    fn engine_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<CoreMlParakeet>();
    }

    #[test]
    fn loading_a_missing_directory_is_an_error() {
        let missing = Path::new("/nonexistent/coreml-parakeet");
        assert!(CoreMlParakeet::load(missing, EncoderUnits::Gpu).is_err());
    }

    #[test]
    fn repeated_triple_finds_a_seam_stutter() {
        let stutter = words("the boats rocked against the pier against the pier while gulls");
        assert_eq!(
            repeated_triple(&stutter).as_deref(),
            Some("against the pier against the pier")
        );
        assert_eq!(repeated_triple(&words("one two three one two four")), None);
    }

    /// Real models, real audio. Run with `-- --ignored --nocapture` (and
    /// `--release` for meaningful timings).
    #[test]
    #[ignore = "needs the Core ML model files and about a minute"]
    fn real_model_transcribes_short_and_long_audio() {
        let Some(dir) = model_dir() else {
            println!(
                "SKIPPED: no Core ML model at ~/Library/Application Support/FluidAudio/Models/parakeet-tdt-0.6b-v3"
            );
            return;
        };
        if !CoreMlParakeet::os_supported() {
            println!("SKIPPED: the Core ML models need macOS 14.0 or later");
            return;
        }
        let clips: Vec<(&str, Vec<f32>)> = CLIPS.iter().map(|&name| (name, clip(name))).collect();

        for (label, units) in [
            ("GPU", EncoderUnits::Gpu),
            ("Neural Engine", EncoderUnits::NeuralEngine),
        ] {
            let started = Instant::now();
            let mut engine = CoreMlParakeet::load(&dir, units).expect("load");
            println!(
                "\n== encoder on {label}: load {:.2} s",
                started.elapsed().as_secs_f64()
            );
            let started = Instant::now();
            engine.warm_up().expect("warm-up");
            println!("warm-up {:.0} ms", started.elapsed().as_secs_f64() * 1000.0);

            assert_eq!(engine.transcribe_samples(&[0.1; 4_799]).expect("short"), "");
            assert_eq!(
                engine
                    .transcribe_samples(&vec![0.0; 3 * SAMPLE_RATE])
                    .expect("silence"),
                "",
                "silence transcribes to nothing"
            );

            for (name, samples) in &clips {
                let mut text = engine.transcribe_samples(samples).expect("first run");
                let mut millis = Vec::new();
                for _ in 0..5 {
                    let started = Instant::now();
                    text = engine.transcribe_samples(samples).expect("transcribe");
                    millis.push(started.elapsed().as_secs_f64() * 1000.0);
                }
                millis.sort_by(f64::total_cmp);
                let seconds = samples.len() as f64 / SAMPLE_RATE as f64;
                let spoken = words(&text);
                println!(
                    "{name} {seconds:6.1} s: median {:7.1} ms (min {:.1}, max {:.1}), {:.0}x real time, {} words",
                    millis[2],
                    millis[0],
                    millis[4],
                    seconds * 1000.0 / millis[2],
                    spoken.len()
                );
                println!("   {}", text.chars().take(200).collect::<String>());
                assert_eq!(
                    repeated_triple(&spoken),
                    None,
                    "{name} on {label}: repeated words"
                );

                match *name {
                    "clip_005s.wav" => assert_eq!(
                        spoken.join(" "),
                        "the harbor town woke slowly that morning fishing boats rocked against the pier while gulls argued over",
                        "5 s clip on {label}"
                    ),
                    "clip_060s.wav" => {
                        println!("   full text: {text}");
                        assert!(
                            (198..=206).contains(&spoken.len()),
                            "60 s clip on {label}: {} words",
                            spoken.len()
                        );
                    }
                    _ => {}
                }
            }
        }
    }
}
