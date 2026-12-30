// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Opt-in tests against the real model. They print why and return early when
//! the model or a fixture is not on disk. Setup and the command to run them:
//! `tests/audio/CLAUDE.md`.

use super::*;
use crate::commands::transcription::unload_model;
use crate::transcription::transcribe_source;
use echo_audio::AudioSource;
use std::path::PathBuf;

const MODEL_ID: &str = "cohere-transcribe-2-nano";
const PARAKEET_ID: &str = "parakeet-tdt-0.6b-v3";
/// Folder with `samples.json`, `audio/*.wav` and `bcn_weather.mp3`.
const FIXTURES_ENV: &str = "ECHOPHRASE_COHERE_FIXTURES";

/// Runs one test at a time (settings and the model cache are process-wide) on
/// settings in a temp dir, never the user's.
struct Sandbox {
    _dir: tempfile::TempDir,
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
        _dir: dir,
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

/// The providers this platform can run the model on.
const PROVIDERS: &[&str] = if cfg!(target_os = "windows") {
    &["cpu", "directml"]
} else {
    &["cpu"]
};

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
    for provider in PROVIDERS {
        use_provider(provider);
        let text = transcribe_in_app(&repo_fixture()).await;
        println!("[{provider}] {text:?}");
        assert_eq!(normalized(&text), ["test", "one", "two"]);
    }
}

/// Every clip with its language given: fixture transcript and end-to-end mel check.
/// The per-clip limit is 5%, not lower: the int8 encoder writes "29" for one
/// "二十九" (4.5% of a short clip), and the Python reference does the same.
#[tokio::test]
#[ignore]
async fn e2e_reference_transcripts() {
    let Some(_sandbox) = sandbox().await else {
        return;
    };
    for provider in PROVIDERS {
        use_provider(provider);
        let (mut exact, mut errors) = (0, Vec::new());
        for sample in samples() {
            let Some(source) = sample.source() else {
                return;
            };
            set(|s| s.language = sample.language.clone());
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
    for provider in PROVIDERS {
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
        crate::transform::convert_chinese_script(sample.verbatim().to_string(), script)
    };
    assert_ne!(convert("traditional"), convert("simplified"));
    for language in ["zh", "zh-TW", "auto"] {
        for script in ["traditional", "simplified"] {
            set(|s| {
                s.language = language.to_string();
                s.chinese_script = script.to_string();
            });
            let text = transcribe_in_app(&source).await;
            println!("[{language} {script}] {text}");
            assert!(error_rate(&convert(script), &text) <= 0.02, "{text}");
        }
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
