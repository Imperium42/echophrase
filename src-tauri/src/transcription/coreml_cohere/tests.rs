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

/// Clips for the tests below: every WAV in `ECHOPHRASE_BENCH_CLIPS` (a
/// folder, or several separated by `:`), else the one clip in the repo.
fn clips() -> Vec<(String, Vec<f32>)> {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/audio/test-1-2.wav");
    let mut paths: Vec<PathBuf> = match std::env::var("ECHOPHRASE_BENCH_CLIPS") {
        Ok(dirs) => dirs
            .split(':')
            .flat_map(|dir| std::fs::read_dir(dir).expect("clip folder"))
            .map(|entry| entry.expect("entry").path())
            .filter(|path| path.extension().is_some_and(|e| e == "wav"))
            .collect(),
        Err(_) => vec![fixture],
    };
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let samples = echo_audio::wav::read_wav_mono_16k(&path).expect("clip");
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            (name.into_owned(), samples)
        })
        .collect()
}

/// Our decoder computes what the Core ML decoder computes: fed the same
/// tokens over the same audio, the scores of the next token agree to within
/// the Float16 noise of the Core ML model, and the best token is the same
/// wherever it leads by more than that noise.
///
/// Measured 2027-01-02 on the five bench clips (up to 35 s each):
/// see the numbers this prints.
#[test]
#[ignore = "needs the Core ML files"]
fn logits_match_the_core_ml_decoder() {
    let Some(dir) = model_dir() else { return };
    let mut engine = CoreMlCohere::load_with(&dir, true).expect("load");
    let core_ml = Model::load(&dir.join(DECODER_MODEL), ComputeUnits::Cpu).expect("decoder");
    let prompt = engine.vocab.prompt(&engine.languages, None, true).unwrap();
    let end_of_text = engine.vocab.end_of_text;
    let TextDecoder::Own(decoder) = &mut engine.decoder else {
        panic!("our decoder did not load");
    };

    let (mut steps, mut other_best, mut worst, mut total) = (0usize, 0usize, 0f32, 0f64);
    for (name, samples) in clips() {
        // The first 35 s: one clip for the model.
        let samples = &samples[..samples.len().min(35 * 16_000)];
        let Some((cross, frames)) = engine.audio.encode(samples).expect("encode") else {
            continue;
        };
        // Core ML's own greedy decode, keeping every step's scores.
        let mut state = CoreMlDecoderState::new(frames).expect("state");
        let mut fed: Vec<i64> = Vec::new();
        let mut theirs: Vec<Vec<f32>> = Vec::new();
        for step in 0..CACHE_SLOTS {
            let token = match prompt.get(step) {
                Some(&token) => token,
                None => argmax(theirs.last().expect("scores")),
            };
            if step >= PROMPT_LEN && token == end_of_text {
                break;
            }
            theirs.push(state.step(&core_ml, &cross, step, token).expect("step"));
            fed.push(token);
        }
        let audio = decoder_audio(&cross, frames).expect("audio");
        let ours = decoder.logits(audio, &fed).expect("logits");

        let mut clip_worst = 0f32;
        for (step, (ours, theirs)) in ours.iter().zip(&theirs).enumerate().skip(PROMPT_LEN - 1) {
            let difference = ours
                .iter()
                .zip(theirs)
                .map(|(a, b)| (a - b).abs())
                .fold(0f32, f32::max);
            clip_worst = clip_worst.max(difference);
            total += f64::from(difference);
            steps += 1;
            let (best, ours_best) = (argmax(theirs) as usize, argmax(ours) as usize);
            if best != ours_best {
                other_best += 1;
                // Only a near tie may go the other way.
                let lead = theirs[best] - theirs[ours_best];
                println!("  {name} step {step}: {best} vs {ours_best}, Core ML lead {lead:.4}");
                assert!(
                    lead < 0.25,
                    "{name} step {step}: another token, lead {lead}"
                );
            }
        }
        println!(
            "{name}: {} steps, largest difference {clip_worst:.4}",
            fed.len()
        );
        worst = worst.max(clip_worst);
    }
    println!(
        "{steps} steps: largest score difference {worst:.4}, mean of the largest per step \
         {:.4}, another best token in {other_best}",
        total / steps.max(1) as f64
    );
    assert!(steps > 0, "nothing was compared");
    assert!(worst < 0.5, "scores differ by {worst}");
}

/// The text is the same with our decoder and with the Core ML one, clip by
/// clip. Differences are printed and counted: the two compute in different
/// precision, so a near tie between two tokens can go either way.
#[test]
#[ignore = "needs the Core ML files; minutes with many clips"]
fn text_matches_the_core_ml_decoder() {
    let Some(dir) = model_dir() else { return };
    let mut ours = CoreMlCohere::load_with(&dir, true).expect("load");
    let mut theirs = CoreMlCohere::load_with(&dir, false).expect("load");
    assert!(matches!(ours.decoder, TextDecoder::Own(_)));
    assert!(matches!(theirs.decoder, TextDecoder::CoreMl(_)));
    let options = TranscribeOptions {
        language: None,
        clean: true,
    };
    let (mut compared, mut different, mut words) = (0, 0, 0);
    for (name, samples) in clips() {
        let ours = run(&mut ours, &samples, &options).expect("ours");
        let theirs = run(&mut theirs, &samples, &options).expect("core ml");
        compared += 1;
        words += theirs.split_whitespace().count();
        if ours != theirs {
            different += 1;
            println!("{name}\n  ours    {ours}\n  core ml {theirs}");
        }
    }
    println!("{different} of {compared} clips differ ({words} words)");
    // One clip in a hundred may differ by a token; more means a bug.
    assert!(
        different * 100 <= compared.max(100),
        "{different} of {compared} differ"
    );
}

#[test]
fn one_slow_step_does_not_decide_the_trial() {
    let mut calls = 0;
    let median = median_step(|step| {
        calls += 1;
        if step == 0 {
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    })
    .expect("steps");
    assert_eq!(calls, TRIAL_STEPS);
    assert!(median < Duration::from_millis(100), "{median:?}");
    assert!(median_step(|_| Err(anyhow!("broken"))).is_err());
}

/// Both outcomes of the trial: ours stays here, and the engine still
/// transcribes after a switch.
#[test]
#[ignore = "needs the Core ML files"]
fn the_warm_up_keeps_the_faster_decoder() {
    let Some(dir) = model_dir() else { return };
    let mut engine = CoreMlCohere::load_with(&dir, true).expect("load");
    engine.warm_up().expect("warm-up");
    assert!(matches!(engine.decoder, TextDecoder::Own(_)));
    for _ in 0..3 {
        let started = Instant::now();
        engine.keep_faster_decoder().expect("trial");
        println!("trial took {:.0} ms", started.elapsed().as_secs_f64() * 1e3);
        assert!(matches!(engine.decoder, TextDecoder::Own(_)));
    }

    let (_, samples) = clips().into_iter().next().expect("a clip");
    let expected = engine.transcribe(&samples, None, true).expect("text");

    // A Mac where ours is slower: every step of it waits.
    let TextDecoder::Own(own) = &mut engine.decoder else {
        panic!("our decoder did not load");
    };
    own.slow_down(Duration::from_millis(20));
    engine.keep_faster_decoder().expect("trial");
    assert!(matches!(engine.decoder, TextDecoder::CoreMl(_)));
    let text = engine.transcribe(&samples, None, true).expect("text");
    assert_eq!(text, expected);
    assert!(!text.is_empty());
}

/// Where the time of one clip goes, stage by stage (medians of 9 runs).
#[test]
#[ignore = "needs the Core ML files"]
fn profile_stages() {
    let Some(dir) = model_dir() else { return };
    let mut engine = CoreMlCohere::load_with(&dir, true).expect("load");
    engine.warm_up().expect("warm-up");
    let prompt = engine.vocab.prompt(&engine.languages, None, true).unwrap();
    let end_of_text = engine.vocab.end_of_text;
    let TextDecoder::Own(decoder) = &mut engine.decoder else {
        panic!("our decoder did not load");
    };
    let median = |mut times: Vec<f64>| {
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    };
    for (name, samples) in clips() {
        let samples = &samples[..samples.len().min(35 * 16_000)];
        let (mut encode, mut copy, mut decode, mut steps) = (vec![], vec![], vec![], 0);
        for _ in 0..9 {
            let started = std::time::Instant::now();
            let (cross, frames) = engine
                .audio
                .encode(samples)
                .expect("encode")
                .expect("frames");
            encode.push(started.elapsed().as_secs_f64() * 1e3);
            let started = std::time::Instant::now();
            let audio = decoder_audio(&cross, frames).expect("audio");
            copy.push(started.elapsed().as_secs_f64() * 1e3);
            let started = std::time::Instant::now();
            let mut streams = [decoder.start(audio, &prompt).expect("start")];
            let awake = decoder.awake();
            steps = 0;
            while !streams[0].finished() {
                decoder.step(&mut streams, end_of_text).expect("step");
                steps += 1;
            }
            drop(awake);
            decode.push(started.elapsed().as_secs_f64() * 1e3);
        }
        let decode = median(decode);
        println!(
            "{name}: mel + encoder + projection {:.1} ms, copy {:.2} ms, decode {decode:.1} ms \
             ({steps} steps, {:.3} ms each)",
            median(encode),
            median(copy),
            decode / steps as f64
        );
    }
}
