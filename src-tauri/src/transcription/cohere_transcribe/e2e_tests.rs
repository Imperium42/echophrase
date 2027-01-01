// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Opt-in tests against the real model. They print why and return early when
//! the model or a fixture is not on disk. Setup and the command to run them:
//! `tests/audio/CLAUDE.md`.

use super::*;
use crate::commands::transcription::unload_model;
use crate::transcription::{ExecutionProviderType, transcribe_source};
use echo_audio::AudioSource;
use std::path::PathBuf;

const MODEL_ID: &str = "cohere-transcribe-2-nano";
const PARAKEET_ID: &str = "parakeet-tdt-0.6b-v3";
/// Folder with `samples.json`, `audio/*.wav` and `bcn_weather.mp3`.
const FIXTURES_ENV: &str = "ECHOPHRASE_COHERE_FIXTURES";

/// Runs one test at a time (settings and the model cache are process-wide) on
/// settings in a temp dir, never the user's.
struct Sandbox {
    dir: tempfile::TempDir,
    _serial: tokio::sync::MutexGuard<'static, ()>,
}

/// `None` (skip) when the model is not downloaded.
async fn sandbox() -> Option<Sandbox> {
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let serial = SERIAL.lock().await;
    if !crate::models::get_model_info(MODEL_ID)?.is_downloaded() {
        println!("SKIP: {MODEL_ID} is not downloaded");
        return None;
    }
    let dir = tempfile::tempdir().expect("temp dir");
    // SAFETY: SERIAL is held, and no other test runs alongside the ignored ones.
    unsafe { std::env::set_var(crate::settings::CONFIG_DIR_ENV, dir.path()) };
    unload_model();
    set(|s| {
        *s = AppSettings {
            model: MODEL_ID.to_string(),
            remove_filler_words: false,
            ..AppSettings::default()
        }
    });
    Some(Sandbox {
        dir,
        _serial: serial,
    })
}

fn set(change: impl FnOnce(&mut AppSettings)) {
    AppSettings::update(change).expect("update sandbox settings");
}

/// Switch the execution provider the way a restart would.
fn use_provider(provider: &str) {
    unload_model();
    set(|s| s.execution_provider = Some(provider.to_string()));
}

/// The providers to test: all this platform has, or only the one named in
/// `ECHOPHRASE_TEST_PROVIDER` (eg `cpu`, to leave the GPU alone).
fn providers() -> Vec<&'static str> {
    let all: &[&str] = if cfg!(target_os = "windows") {
        &["cpu", "directml"]
    } else {
        &["cpu"]
    };
    let only = std::env::var("ECHOPHRASE_TEST_PROVIDER").ok();
    all.iter()
        .copied()
        .filter(|provider| only.as_deref().is_none_or(|only| only == *provider))
        .collect()
}

fn fixture(name: &str) -> Option<AudioSource> {
    let path = std::env::var_os(FIXTURES_ENV).map(|dir| PathBuf::from(dir).join(name));
    match path {
        Some(path) if path.is_file() => Some(AudioSource::from_path(path)),
        _ => {
            println!("SKIP: no {name}, set {FIXTURES_ENV}");
            None
        }
    }
}

fn repo_fixture() -> AudioSource {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/audio/test-1-2.wav");
    AudioSource::from_path(path)
}

/// Where the loaded model's encoder runs.
fn encoder_provider() -> ExecutionProviderType {
    let model = get_or_load_model(MODEL_ID).expect("load");
    let model = model.lock();
    model.encoder_provider()
}

/// The backend alone: no silence check, no Chinese script conversion.
async fn transcribe(source: &AudioSource) -> String {
    CohereTranscribeBackend::new(MODEL_ID)
        .transcribe(source)
        .await
        .expect("transcription")
}

/// The whole app path: `transcribe_source`.
async fn transcribe_in_app(source: &AudioSource) -> String {
    transcribe_source(source, None)
        .await
        .expect("transcription")
}

#[derive(serde::Deserialize)]
struct Samples {
    samples: Vec<Sample>,
}

#[derive(serde::Deserialize)]
struct Sample {
    language: String,
    audio: String,
    outputs: std::collections::HashMap<String, Output>,
}

#[derive(serde::Deserialize)]
struct Output {
    transcript: String,
}

impl Sample {
    fn name(&self) -> &str {
        self.audio.rsplit('/').next().unwrap_or(&self.audio)
    }

    fn source(&self) -> Option<AudioSource> {
        fixture(&format!("audio/{}", self.name()))
    }

    fn verbatim(&self) -> &str {
        &self.outputs["verbatim"].transcript
    }
}

/// Cohere's own transcripts of its test clips.
fn samples() -> Vec<Sample> {
    let Some(AudioSource::File(path)) = fixture("samples.json") else {
        return Vec::new();
    };
    let json = std::fs::read_to_string(path).expect("read samples.json");
    serde_json::from_str::<Samples>(&json)
        .expect("parse samples.json")
        .samples
}

/// Lowercase words without punctuation; single characters for Chinese and Japanese.
fn normalized(text: &str) -> Vec<String> {
    let spaced: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            c if is_han_or_kana(c) => format!(" {c} "),
            c if c.is_alphanumeric() => c.to_string(),
            _ => " ".to_string(),
        })
        .collect();
    spaced.split_whitespace().map(str::to_string).collect()
}

/// Edit distance over the normalized text, relative to the expected length.
fn error_rate(expected: &str, got: &str) -> f64 {
    let (expected, got) = (normalized(expected), normalized(got));
    let mut row: Vec<usize> = (0..=got.len()).collect();
    for (i, want) in expected.iter().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, have) in got.iter().enumerate() {
            let substitute = diagonal + usize::from(want != have);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    row[got.len()] as f64 / expected.len().max(1) as f64
}

#[test]
fn error_rate_counts_edits() {
    assert_eq!(error_rate("Test one, two.", "test one two"), 0.0);
    assert_eq!(error_rate("a b c d", "a x c"), 0.5);
    assert_eq!(error_rate("你好吗。", "你好"), 1.0 / 3.0);
}

#[tokio::test]
#[ignore]
async fn e2e_english_fixture() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    for provider in providers() {
        use_provider(provider);
        let text = transcribe_in_app(&repo_fixture()).await;
        println!("[{provider}] {text:?}");
        assert_eq!(normalized(&text), ["test", "one", "two"]);
    }
}

/// Every clip with its language given: fixture transcript and end-to-end mel check.
/// The per-clip limit is 5%, not lower: both encoders write "29" for one
/// "二十九" (4.5% of a short clip), and the Python reference does the same.
#[tokio::test]
#[ignore]
async fn e2e_reference_transcripts() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    for provider in providers() {
        use_provider(provider);
        let (mut exact, mut errors) = (0, Vec::new());
        for sample in samples() {
            let Some(source) = sample.source() else {
                return;
            };
            set(|s| s.set_spoken_languages(vec![sample.language.clone()]));
            let text = transcribe(&source).await;
            let error = error_rate(sample.verbatim(), &text);
            exact += usize::from(text == sample.verbatim());
            errors.push(error);
            if text != sample.verbatim() {
                println!("[{provider}] {} {:.1}%", sample.name(), error * 100.0);
                println!("  want {}\n  got  {text}", sample.verbatim());
            }
            assert!(error <= 0.05, "[{provider}] {}: {error}", sample.name());
        }
        if errors.is_empty() {
            return;
        }
        let mean = errors.iter().sum::<f64>() / errors.len() as f64;
        println!(
            "[{provider}] exact {exact} of {}, mean error {:.2}%",
            errors.len(),
            mean * 100.0
        );
        assert!(mean <= 0.005, "[{provider}] mean error {mean}");
    }
}

#[tokio::test]
#[ignore]
async fn e2e_auto_language() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    for sample in samples() {
        if !["zh", "ja"].contains(&sample.language.as_str()) {
            continue;
        }
        let Some(source) = sample.source() else {
            return;
        };
        let text = transcribe(&source).await;
        let error = error_rate(sample.verbatim(), &text);
        println!("[auto] {} {:.1}%", sample.name(), error * 100.0);
        assert!(text.chars().any(is_han_or_kana), "{text}");
        assert!(error <= 0.05, "{}: {text}", sample.name());
    }
}

/// The two strings on Cohere's model card.
#[tokio::test]
#[ignore]
async fn e2e_clean_mode_follows_the_setting() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    let Some(source) = fixture("bcn_weather.mp3") else {
        return;
    };
    for provider in providers() {
        use_provider(provider);
        for (clean, expected) in [
            (
                false,
                "Yesterday it was, uh, 35 degrees in Barcelona, but today the temperature \
                 will go go down to minus, uh, 20 degrees.",
            ),
            (
                true,
                "Yesterday it was 35 degrees in Barcelona, but today the temperature \
                 will go down to minus 20 degrees.",
            ),
        ] {
            set(|s| s.remove_filler_words = clean);
            let text = transcribe_in_app(&source).await;
            println!("[{provider}] clean={clean}: {text}");
            assert_eq!(text, expected, "[{provider}] clean={clean}");
        }
    }
}

#[tokio::test]
#[ignore]
async fn long_audio_is_chunked() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    let samples = samples();
    let longest = samples
        .iter()
        .filter(|s| s.language == "en")
        .max_by_key(|s| s.verbatim().len());
    let Some(source) = longest.and_then(Sample::source) else {
        return;
    };
    let clip = source.samples_mono_16k().expect("decode").to_vec();
    let single = normalized(&transcribe(&source).await).len();

    let tripled = clip.repeat(3);
    assert!(plan_chunks(&tripled).len() >= 3);
    let text = transcribe(&AudioSource::from_samples_16k(tripled)).await;
    let words = normalized(&text).len();
    println!("{words} words, one clip has {single}: {text}");
    assert!(words.abs_diff(3 * single) * 10 <= 3 * single);
}

#[tokio::test]
#[ignore]
async fn silence_returns_no_speech() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    // White noise at about -40 dBFS: loud enough to pass the level check.
    let mut seed = 1u32;
    let noise: Vec<f32> = (0..3 * SAMPLE_RATE)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed as f32 / u32::MAX as f32 - 0.5) * 0.035
        })
        .collect();
    let text = transcribe_in_app(&AudioSource::from_samples_16k(noise)).await;
    assert_eq!(text, silence::SILENCE_RESULT);
    // Shorter than one encoder frame.
    let text = transcribe_in_app(&AudioSource::from_samples_16k(vec![0.1; 1_000])).await;
    assert_eq!(text, silence::SILENCE_RESULT);
}

/// Exact zeros (a muted microphone, a gap in an edited file) made the model
/// invent text up to its token limit, and so did a click between zeros.
#[tokio::test]
#[ignore]
async fn digital_silence_adds_no_text() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    let samples = samples();
    let Some(speech) = samples
        .iter()
        .find(|s| s.name().starts_with("en_us-1671"))
        .and_then(Sample::source)
    else {
        return;
    };
    let clip = speech.samples_mono_16k().expect("decode").to_vec();
    let gap = |seconds: usize| vec![0.0f32; seconds * SAMPLE_RATE];
    let mut click = gap(20);
    click[8 * SAMPLE_RATE] = 0.3;
    // Below 16-bit resolution but not zero, as a lossy file decodes silence.
    let faint: Vec<f32> = click.iter().map(|x| x + 1e-6).collect();
    let around = |middle: Vec<f32>| [clip.clone(), middle, clip.clone()].concat();
    // Audio, and how many times the clip is in it.
    let cases = [
        ("zeros", gap(10), 0),
        ("long zeros", gap(80), 0),
        ("click in zeros", click.clone(), 0),
        ("click in near zeros", faint, 0),
        ("speech, 20 s gap", [clip.clone(), gap(20)].concat(), 1),
        ("20 s gap, speech", [gap(20), clip.clone()].concat(), 1),
        ("speech, 45 s gap, speech", around(gap(45)), 2),
        ("speech, 60 s gap, speech", around(gap(60)), 2),
        (
            "speech, gap with a click, speech",
            around([gap(30), click, gap(30)].concat()),
            2,
        ),
    ];

    let mut failures = Vec::new();
    for provider in providers() {
        use_provider(provider);
        for language in ["en", "auto"] {
            set(|s| s.set_spoken_languages(vec![language.to_string()]));
            let single = normalized(&transcribe(&speech).await).len();
            for (name, audio, clips) in &cases {
                let source = AudioSource::from_samples_16k(audio.clone());
                let text = transcribe(&source).await;
                let text = text.replace(silence::SILENCE_RESULT, "");
                let words = normalized(&text).len();
                println!("[{provider} {language}] {name}: {words} words");
                if words != clips * single {
                    failures.push(format!(
                        "[{provider} {language}] {name}: {words} words: {text}"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// White noise at about -60 dBFS, a quiet room.
fn room_noise(samples: usize, mut seed: u32) -> Vec<f32> {
    (0..samples)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed as f32 / u32::MAX as f32 - 0.5) * 0.0035
        })
        .collect()
}

/// A noise-gated microphone sends exact zeros between phrases. That must not
/// change the transcript more than another take of the same room noise does:
/// a borderline word can flip with any change to the audio.
#[tokio::test]
#[ignore]
async fn a_noise_gated_microphone_changes_nothing() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    let samples = samples();
    for provider in providers() {
        use_provider(provider);
        let (mut runs, mut gate_errors, mut noise_errors) = (0, 0.0, 0.0);
        for sample in &samples {
            // Two different phrases: the model may drop an exact repetition. One
            // is a 10 s clip, the other the start of the longer clip in the same
            // language, cut in a pause.
            let longer = samples
                .iter()
                .find(|other| other.language == sample.language && other.name() != sample.name());
            let (Some(first), Some(second)) = (sample.source(), longer.and_then(Sample::source))
            else {
                return;
            };
            let first = first.samples_mono_16k().expect("decode").to_vec();
            if first.len() > 15 * SAMPLE_RATE {
                continue;
            }
            let second = second.samples_mono_16k().expect("decode").to_vec();
            let cut = chunking::plan_chunks_with(&second, SAMPLE_RATE as u32, 14.0, 20.0, 5.0);
            let second = second[cut[0].clone()].to_vec();

            for seconds in 1..=3 {
                let gap = seconds * SAMPLE_RATE;
                let mut texts = Vec::new();
                for gap in [room_noise(gap, 7), room_noise(gap, 99), vec![0.0; gap]] {
                    let audio = [first.clone(), gap, second.clone()].concat();
                    assert_eq!(plan_chunks(&audio).len(), 1);
                    texts.push(transcribe(&AudioSource::from_samples_16k(audio)).await);
                }
                let noise_error = error_rate(&texts[0], &texts[1]);
                let gate_error = error_rate(&texts[0], &texts[2]);
                runs += 1;
                noise_errors += noise_error;
                gate_errors += gate_error;
                if texts[0] != texts[2] || texts[0] != texts[1] {
                    println!(
                        "[{provider}] {} {seconds} s: other noise {:.1}%, gated {:.1}%\n  {}",
                        sample.name(),
                        noise_error * 100.0,
                        gate_error * 100.0,
                        texts.join("\n  ")
                    );
                }
                // A phrase lost to the gap, or text invented for it. Not lower: a
                // foreign name written in Latin or in Chinese letters is 20%, and
                // the other noise flips that too.
                assert!(gate_error <= 0.3, "[{provider}] {}", sample.name());
            }
        }
        let mean = |errors: f64| errors / runs as f64 * 100.0;
        println!(
            "[{provider}] {runs} runs, mean difference: other noise {:.2}%, gated {:.2}%",
            mean(noise_errors),
            mean(gate_errors)
        );
        assert!(mean(gate_errors) <= mean(noise_errors) + 1.0);
    }
}

/// The setting converts this model's Chinese, and region codes select Chinese.
#[tokio::test]
#[ignore]
async fn chinese_script_setting_applies() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    let samples = samples();
    let Some(sample) = samples.iter().find(|s| s.language == "zh") else {
        return;
    };
    let Some(source) = sample.source() else {
        return;
    };
    let convert = |script: &str| {
        crate::transform::convert_chinese_script(sample.verbatim().to_string(), script, "zh")
    };
    assert_ne!(convert("traditional"), convert("simplified"));
    for language in ["zh", "zh-TW", "auto"] {
        for script in ["traditional", "simplified"] {
            set(|s| {
                s.set_spoken_languages(vec![language.to_string()]);
                s.chinese_script = script.to_string();
            });
            let text = transcribe_in_app(&source).await;
            println!("[{language} {script}] {text}");
            assert!(error_rate(&convert(script), &text) <= 0.02, "{text}");
        }
    }
}

/// The default script setting must not rewrite Japanese kanji.
#[tokio::test]
#[ignore]
async fn chinese_script_setting_leaves_japanese_alone() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    for sample in samples().iter().filter(|s| s.language == "ja") {
        let Some(source) = sample.source() else {
            return;
        };
        assert_eq!(transcribe_in_app(&source).await, transcribe(&source).await);
    }
}

#[tokio::test]
#[ignore]
async fn switch_and_unload() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    let has_parakeet =
        crate::models::get_model_info(PARAKEET_ID).is_some_and(|entry| entry.is_downloaded());
    preload(MODEL_ID).expect("preload");
    for model_id in [MODEL_ID, PARAKEET_ID, MODEL_ID] {
        if model_id == PARAKEET_ID && !has_parakeet {
            println!("SKIP: {PARAKEET_ID} is not downloaded");
            continue;
        }
        set(|s| s.model = model_id.to_string());
        let text = transcribe_in_app(&repo_fixture()).await;
        println!("[{model_id}] {text:?}");
        assert_eq!(normalized(&text), ["test", "one", "two"]);

        let model = CACHED_COHERE
            .lock()
            .as_ref()
            .map(|cached| Arc::downgrade(&cached.model));
        assert_eq!(model.is_some(), model_id == MODEL_ID);
        unload_model();
        assert!(CACHED_COHERE.lock().is_none());
        // Nothing else keeps the sessions alive, so their memory is freed.
        assert!(model.is_none_or(|model| model.upgrade().is_none()));
    }
}

/// DirectML really gets the encoder, and both paths agree on every clip.
#[tokio::test]
#[ignore]
async fn directml_matches_cpu() {
    // Not `#[cfg]`: the helpers only this test uses would be dead code elsewhere.
    if !cfg!(target_os = "windows") {
        println!("SKIP: DirectML is Windows only");
        return;
    }
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    let sources: Vec<(String, AudioSource)> = samples()
        .iter()
        .filter_map(|sample| Some((sample.name().to_string(), sample.source()?)))
        .collect();
    let mut texts: Vec<Vec<String>> = Vec::new();
    for (provider, expected) in [
        ("cpu", ExecutionProviderType::Cpu),
        ("directml", ExecutionProviderType::DirectMl),
    ] {
        use_provider(provider);
        assert_eq!(encoder_provider(), expected);
        // Without the padding every clip runs on DirectML's slow path.
        let padded = get_or_load_model(MODEL_ID)
            .expect("load")
            .lock()
            .encoder_pads();
        assert_eq!(padded, expected == ExecutionProviderType::DirectMl);
        let mut of_provider = Vec::new();
        for (_, source) in &sources {
            of_provider.push(transcribe(source).await);
        }
        texts.push(of_provider);
    }
    let mut total = 0.0;
    for (i, (name, _)) in sources.iter().enumerate() {
        let error = error_rate(&texts[0][i], &texts[1][i]);
        total += error;
        if error > 0.0 {
            println!(
                "{name} {:.1}%\n  cpu {}\n  dml {}",
                error * 100.0,
                texts[0][i],
                texts[1][i]
            );
        }
    }
    let mean = total / sources.len().max(1) as f64;
    println!(
        "mean difference {:.2}% over {} clips",
        mean * 100.0,
        sources.len()
    );
    assert!(mean <= 0.02);
}

/// Without the optional fp16 encoder, or with a damaged one, the model still
/// works on the CPU.
#[tokio::test]
#[ignore]
async fn missing_or_damaged_fp16_encoder_falls_back_to_the_cpu() {
    let Some(sandbox) = sandbox().await else {
        return;
    };
    let entry = crate::models::get_model_info(MODEL_ID).expect("registry entry");
    let installed = entry.resolve_model_dir().expect("model dir");
    let dir = sandbox.dir.path().join("model");
    std::fs::create_dir(&dir).expect("create dir");
    for file in entry.checker.required_files() {
        std::fs::copy(installed.join(file), dir.join(file)).expect("copy");
    }
    assert!(entry.checker.is_downloaded(&dir));

    let samples = repo_fixture().samples_mono_16k().expect("decode").to_vec();
    for damaged in [false, true] {
        if damaged {
            let path = dir.join(crate::models::COHERE_TRANSCRIBE_FP16_ENCODER);
            std::fs::write(path, b"not a model").expect("write");
        }
        let mut model =
            CohereTranscribeModel::load(&dir, ExecutionProviderType::DirectMl).expect("load");
        assert_eq!(model.encoder_provider(), ExecutionProviderType::Cpu);
        let text = model.transcribe(&samples, None, true).expect("transcribe");
        assert_eq!(normalized(&text), ["test", "one", "two"]);
    }
}

/// The highest memory footprint this process has had, as Activity Monitor
/// counts it. It never falls, so run one model per process
/// (`ECHOPHRASE_BENCH_MODEL`) and name the clips shortest first.
#[cfg(target_os = "macos")]
fn peak_ram() -> String {
    // SAFETY: `info` is a zeroed `rusage_info_v4`, the struct this flavor fills.
    let peak = unsafe {
        let mut info: libc::rusage_info_v4 = std::mem::zeroed();
        let buffer = (&raw mut info).cast();
        match libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, buffer) {
            0 => Some(info.ri_lifetime_max_phys_footprint),
            _ => None,
        }
    };
    peak.map_or("unknown".into(), |bytes| format!("{} MB", bytes >> 20))
}

#[cfg(not(target_os = "macos"))]
fn peak_ram() -> String {
    "not measured".into()
}

/// Load time, latency and peak memory of every speech model in the registry
/// (`ECHOPHRASE_BENCH_TEXT=1` also prints each transcript), through
/// the app's own path (no capture, no paste). Prints a table for BENCHMARKS.md;
/// build with `--release`. Clips: `ECHOPHRASE_BENCH_CLIPS`, a folder of WAVs.
#[tokio::test]
#[ignore]
async fn bench_speech_models() {
    const RUNS: usize = 7;
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    let Some(dir) = std::env::var_os("ECHOPHRASE_BENCH_CLIPS").map(PathBuf::from) else {
        println!("SKIP: set ECHOPHRASE_BENCH_CLIPS");
        return;
    };
    let mut clips: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("clip folder")
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "wav"))
        .collect();
    clips.sort();

    let only = std::env::var("ECHOPHRASE_BENCH_MODEL").ok();
    // Every speech model in the registry, on the default provider and on the
    // CPU, so a new model is measured with no change here.
    let speech_models = crate::models::MODEL_REGISTRY
        .iter()
        .filter(|entry| matches!(entry.category, crate::models::ModelCategory::Transcription));
    for (entry, provider) in speech_models.flat_map(|entry| [(entry, None), (entry, Some("cpu"))]) {
        let model_id = entry.id;
        let label = format!("{model_id} ({})", provider.unwrap_or("default provider"));
        if !entry.is_downloaded() || only.as_ref().is_some_and(|only| !label.contains(only)) {
            println!("SKIP: {label}");
            continue;
        }
        unload_model();
        set(|s| {
            s.model = model_id.to_string();
            s.execution_provider = provider.map(str::to_string);
        });
        // The first call loads the model; the short clip adds little to it.
        let started = std::time::Instant::now();
        transcribe_in_app(&repo_fixture()).await;
        println!(
            "[{label}] load + first clip {:?}, peak RAM {}",
            started.elapsed(),
            peak_ram()
        );

        for clip in &clips {
            let samples = AudioSource::from_path(clip)
                .samples_mono_16k()
                .expect("decode")
                .to_vec();
            let seconds = samples.len() as f32 / SAMPLE_RATE as f32;
            let source = AudioSource::from_samples_16k(samples);
            let mut text = transcribe_in_app(&source).await;
            let mut millis: Vec<f64> = Vec::new();
            for _ in 0..RUNS {
                let started = std::time::Instant::now();
                text = transcribe_in_app(&source).await;
                millis.push(started.elapsed().as_secs_f64() * 1000.0);
            }
            millis.sort_by(f64::total_cmp);
            println!(
                "[{label}] {} {seconds:.1}s: median {:.0} ms (min {:.0}, max {:.0}), {} words, peak RAM {}",
                clip.file_name().unwrap_or_default().to_string_lossy(),
                millis[RUNS / 2],
                millis[0],
                millis[RUNS - 1],
                normalized(&text).len(),
                peak_ram()
            );
            if std::env::var_os("ECHOPHRASE_BENCH_TEXT").is_some() {
                println!("[{label}] text: {text}");
            }
        }
        if let Ok(seconds) = std::env::var("ECHOPHRASE_BENCH_HOLD") {
            // Time to read this process's memory from outside.
            println!("[{label}] holding, pid {}", std::process::id());
            std::thread::sleep(std::time::Duration::from_secs(seconds.parse().unwrap_or(0)));
        }
    }
}
