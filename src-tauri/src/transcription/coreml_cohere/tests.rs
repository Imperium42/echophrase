// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::models::updates::{COHERE_NANO_COREML_UPDATE, update_by_id};
use crate::transcription::ExecutionProviderType;
use crate::transcription::cohere_transcribe::{CohereTranscribeModel, TranscribeOptions, run};
use std::path::PathBuf;

#[test]
fn masks_open_the_first_positions() {
    assert_eq!(mask::<4>(0), [IGNORE; 4]);
    assert_eq!(mask::<4>(2), [ATTEND, ATTEND, IGNORE, IGNORE]);
    assert_eq!(half::f16::from_bits(ATTEND).to_f32(), 0.0);
    assert_eq!(half::f16::from_bits(IGNORE), half::f16::from_f32(-1e4));
}

#[test]
fn audio_frames_follow_the_three_convolutions() {
    for (features, expected) in [(0, 1), (1, 1), (8, 1), (9, 2), (100, 13), (3500, 438)] {
        assert_eq!(audio_frames(features), expected, "{features}");
    }
}

#[test]
fn reads_the_json_vocabulary() {
    let vocab = parse_vocab(r#"{"1": "<|endoftext|>", "0": "▁Hi", "2": "!"}"#).unwrap();
    assert_eq!(vocab.end_of_text, 1);
    assert_eq!(vocab.decode(&[0, 2]), "Hi!");
    assert!(parse_vocab(r#"{"x": "<|endoftext|>"}"#).is_err());
    assert!(parse_vocab(r#"{"7": "<|endoftext|>"}"#).is_err());
}

#[test]
fn loading_a_missing_directory_is_an_error() {
    assert!(CoreMlCohere::load(Path::new("/nonexistent/coreml-cohere")).is_err());
}

/// The downloaded Core ML files, or `None` (skip).
fn model_dir() -> Option<PathBuf> {
    let update = update_by_id(COHERE_NANO_COREML_UPDATE)?;
    let dir = update.source.as_ref()?.dir()?;
    if !update.is_installed(&dir) {
        println!("SKIPPED: the Core ML files are not in {}", dir.display());
        return None;
    }
    Some(dir.join("q8"))
}

/// Loads from its own folder alone, and agrees with the ONNX engine: same
/// prompts, same words on every clip, nothing on silence. Punctuation may differ
/// (one comma in 775 words on 2027-01-01); word differences are printed.
#[test]
#[ignore = "needs both copies of the model, spikes/coreml/clips and a minute"]
fn agrees_with_the_onnx_engine() {
    let Some(source) = model_dir() else { return };
    // Links in an empty folder: nothing but the engine's own files is in reach.
    let alone = tempfile::tempdir().expect("temp dir");
    for entry in std::fs::read_dir(&source).expect("read") {
        let entry = entry.expect("entry");
        std::os::unix::fs::symlink(entry.path(), alone.path().join(entry.file_name()))
            .expect("link");
    }
    let started = std::time::Instant::now();
    let mut coreml = CoreMlCohere::load(alone.path()).expect("load");
    println!("loaded in {:?}", started.elapsed());
    let started = std::time::Instant::now();
    coreml.warm_up().expect("warm-up");
    println!("warmed up in {:?}", started.elapsed());

    let Some(onnx_dir) = crate::models::get_model_info("cohere-transcribe-2-nano")
        .filter(|entry| entry.own_files_downloaded())
        .and_then(|entry| entry.resolve_model_dir())
    else {
        println!("SKIPPED the comparison: no ONNX copy of the model");
        return;
    };
    let mut onnx =
        CohereTranscribeModel::load(&onnx_dir, ExecutionProviderType::Cpu).expect("onnx");

    for language in [None, Some("en"), Some("zh"), Some("ru"), Some("vi")] {
        for clean in [false, true] {
            let ours = coreml.vocab.prompt(&coreml.languages, language, clean);
            let theirs = onnx.prompt(language, clean);
            assert_eq!(ours.unwrap(), theirs.unwrap(), "{language:?} clean={clean}");
        }
    }

    let options = |language: Option<&str>, clean| TranscribeOptions {
        language: language.map(str::to_string),
        clean,
    };
    let silence = run(&mut coreml, &vec![0.0; 48_000], &options(None, true)).expect("silence");
    assert_eq!(silence, crate::transcription::silence::SILENCE_RESULT);

    let clips = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../spikes/coreml/clips");
    let mut different = Vec::new();
    for name in ["005", "015", "030", "060", "240"] {
        let path = clips.join(format!("clip_{name}s.wav"));
        let samples = echo_audio::wav::read_wav_mono_16k(&path).expect("clip");
        for options in [options(None, true), options(Some("en"), false)] {
            let ours = run(&mut coreml, &samples, &options).expect("core ml");
            let theirs = run(&mut onnx, &samples, &options).expect("onnx");
            let words = |text: &str| -> Vec<String> {
                text.split_whitespace()
                    .map(|word| {
                        word.trim_matches(|c: char| !c.is_alphanumeric())
                            .to_lowercase()
                    })
                    .collect()
            };
            let (ours, theirs) = (words(&ours), words(&theirs));
            println!("{name} {options:?}: {} words", ours.len());
            assert!(
                !ours.windows(6).any(|w| w[..3] == w[3..]),
                "{name}: repeated words"
            );
            if ours != theirs {
                println!(
                    "  core ml {}\n  onnx    {}",
                    ours.join(" "),
                    theirs.join(" ")
                );
                different.push(name);
            }
        }
    }
    assert!(different.is_empty(), "transcripts differ: {different:?}");
}
