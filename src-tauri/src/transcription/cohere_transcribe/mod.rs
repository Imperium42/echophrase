// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Cohere Transcribe 2 backend (Cohere, Apache-2.0).
//!
//! 14 languages, automatic or fixed language, and a clean mode that leaves out
//! "um", "uh" and repeated words. Runs the `istupakov/cohere-transcribe-2.0-nano-onnx`
//! export (onnx-asr layout):
//! - `encoder-model*.onnx` - log-mel features -> audio embeddings. fp16 on DirectML
//!   (Windows), int8 on the CPU everywhere else.
//! - `decoder-model.int8.onnx` - autoregressive decoder with one packed KV cache,
//!   always on the CPU
//! - `config.json`, `vocab.txt`
//!
//! On a Mac with the Core ML Model Update installed, `coreml_cohere` runs the
//! model instead (through `accelerated`), and this path is its fallback. Chunking,
//! settings, mel features and vocabulary are shared: see [`ClipEngine`].
//!
//! The model is an attention-based encoder-decoder, like Whisper.
//! `scripts/bench/cohere_transcribe.py` is the Python reference: it reproduces
//! Cohere's own transcripts and is the cross-check when a result looks wrong.

mod config;
pub(super) mod dither;
mod encoder;
pub(crate) use encoder::has_gpu_encoder;
pub(super) mod mel;
mod model;
mod onnx_patch;
pub(super) mod vocab;

use anyhow::{Result, anyhow};
use parking_lot::Mutex;
use std::sync::{Arc, LazyLock};

use crate::settings::AppSettings;
use crate::transcription::backend::TranscriptionBackend;
use crate::transcription::{accelerated, chunking, silence};
pub(super) use model::CohereTranscribeModel;
#[cfg(target_os = "macos")]
pub(super) use model::argmax;

/// The model in one of its formats, for one clip of at most 35 s.
pub(super) trait ClipEngine {
    /// Whether the model has a language token for this ISO 639-1 code.
    fn knows_language(&self, code: &str) -> bool;

    /// Transcribe one clip. Empty when the model hears no speech.
    fn transcribe(
        &mut self,
        samples: &[f32],
        language: Option<&str>,
        clean: bool,
    ) -> Result<String>;

    /// Transcribe the clips of one recording: their texts, in the same order.
    /// An engine that can work on several clips at once overrides this.
    fn transcribe_all(
        &mut self,
        clips: &[&[f32]],
        language: Option<&str>,
        clean: bool,
    ) -> Result<Vec<String>> {
        clips
            .iter()
            .map(|clip| self.transcribe(clip, language, clean))
            .collect()
    }
}

const SAMPLE_RATE: usize = echo_audio::TARGET_SAMPLE_RATE as usize;

/// Longest clip the model takes (`max_audio_clip_s` in Cohere's config); it may
/// skip speech in longer ones.
const MAX_CHUNK_SECS: f32 = 35.0;
/// Preferred chunk length for longer audio. Cuts land on the quietest stretch
/// within `SEARCH_WINDOW_SECS` of it, so words are not sliced in half.
const TARGET_CHUNK_SECS: f32 = 28.0;
const SEARCH_WINDOW_SECS: f32 = 5.0;

struct CachedModel {
    model_id: String,
    model: Arc<Mutex<CohereTranscribeModel>>,
}

/// The loaded model. The outer lock guards the slot only; the `Arc<Mutex<..>>`
/// lets it be released before inference (same as `CACHED_QWEN3`).
static CACHED_COHERE: LazyLock<Mutex<Option<CachedModel>>> = LazyLock::new(|| Mutex::new(None));

/// Serializes loads: a preload and an early transcription must not load twice,
/// and DirectML session creation is not safe to run concurrently.
static LOADING_COHERE: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// Transcription backend for Cohere Transcribe registry models.
pub struct CohereTranscribeBackend {
    model_id: String,
}

impl CohereTranscribeBackend {
    pub fn new(model_id: &str) -> Self {
        Self {
            model_id: model_id.to_string(),
        }
    }

    /// Drop the cached model to free its memory (model switch, idle unload).
    pub fn unload() {
        *CACHED_COHERE.lock() = None;
    }
}

impl TranscriptionBackend for CohereTranscribeBackend {
    async fn transcribe_samples(&self, samples: &[f32]) -> Result<String> {
        let model_id = self.model_id.clone();
        let samples = samples.to_vec();
        tokio::task::spawn_blocking(move || {
            // The GPU variant, when the user has installed it (`accelerated`).
            if let Some(text) = accelerated::transcribe(&model_id, &samples) {
                // It may have taken over mid-session (switched from CPU to GPU):
                // do not keep the ONNX model loaded beside it.
                Self::unload();
                return Ok(text);
            }
            let model = get_or_load_model(&model_id)?;
            let mut model = model.lock();
            transcribe_with_settings(&mut *model, &samples)
        })
        .await
        .map_err(|e| anyhow!("Cohere Transcribe task join error: {e}"))?
    }

    fn backend_name(&self) -> &'static str {
        "Cohere Transcribe 2 (ONNX)"
    }
}

/// Load the model and run one short clip through it, so the first dictation does
/// not pay for the load or for ONNX Runtime's first-run setup.
pub fn preload(model_id: &str) -> Result<()> {
    // With the GPU variant loaded, the ONNX model would only take up memory.
    if accelerated::preload(model_id).is_some() {
        return Ok(());
    }
    get_or_load_model(model_id).map(|_| ())
}

/// The cached model, loaded and warmed up first if needed.
fn get_or_load_model(model_id: &str) -> Result<Arc<Mutex<CohereTranscribeModel>>> {
    if let Some(model) = cached_model(model_id) {
        return Ok(model);
    }
    // A caller that waited here finds the model in the cache.
    let _load_guard = LOADING_COHERE.lock();
    if let Some(model) = cached_model(model_id) {
        return Ok(model);
    }

    let model_dir = crate::models::get_model_info(model_id)
        .ok_or_else(|| anyhow!("Model '{model_id}' is not in the registry"))?
        .resolve_model_dir()
        .ok_or_else(|| anyhow!("Model '{model_id}' is not present on disk"))?;

    let started = std::time::Instant::now();
    let provider = crate::transcription::onnx_backend::get_preferred_provider();
    let mut model = CohereTranscribeModel::load(&model_dir, provider)?;
    let loaded = started.elapsed();
    model.warm_up();
    log::info!(
        "Cohere Transcribe '{model_id}' loaded in {:.1}s (encoder on {}), warmed up in {:.1}s",
        loaded.as_secs_f32(),
        model.encoder_provider(),
        (started.elapsed() - loaded).as_secs_f32()
    );

    let model = Arc::new(Mutex::new(model));
    *CACHED_COHERE.lock() = Some(CachedModel {
        model_id: model_id.to_string(),
        model: Arc::clone(&model),
    });
    Ok(model)
}

fn cached_model(model_id: &str) -> Option<Arc<Mutex<CohereTranscribeModel>>> {
    CACHED_COHERE
        .lock()
        .as_ref()
        .filter(|cached| cached.model_id == model_id)
        .map(|cached| Arc::clone(&cached.model))
}

/// What the user's settings ask of the model.
#[derive(Debug, PartialEq)]
pub(super) struct TranscribeOptions {
    /// Bare ISO 639-1 code; `None` = the model detects the language.
    pub(super) language: Option<String>,
    /// Clean transcript (no fillers or repeats) instead of verbatim.
    pub(super) clean: bool,
}

impl TranscribeOptions {
    fn from_settings(settings: &AppSettings) -> Self {
        Self {
            language: language_code(&settings.language),
            clean: settings.remove_filler_words,
        }
    }
}

/// The bare language of a setting like `en`, `zh-TW` or `zh-Hans`. `None` for
/// `auto` and empty.
fn language_code(setting: &str) -> Option<String> {
    let code = setting.trim().split(['-', '_']).next()?.to_lowercase();
    (!code.is_empty() && code != "auto").then_some(code)
}

/// Transcribe audio of any length the way the user's settings ask.
pub(super) fn transcribe_with_settings(
    engine: &mut impl ClipEngine,
    samples: &[f32],
) -> Result<String> {
    run(
        engine,
        samples,
        &TranscribeOptions::from_settings(&AppSettings::load()?),
    )
}

/// Split audio into chunks the model can take (cut at quiet spots), transcribe
/// them in order and join the texts.
pub(super) fn run(
    engine: &mut impl ClipEngine,
    samples: &[f32],
    options: &TranscribeOptions,
) -> Result<String> {
    let language = options.language.as_deref();
    if let Some(code) = language.filter(|code| !engine.knows_language(code)) {
        log::info!("Cohere Transcribe does not know language {code:?}, detecting it instead");
    }

    // An empty chunk is not retried: here it means the model heard no speech.
    let clips: Vec<&[f32]> = chunking::drop_silent_chunks(plan_chunks(samples), samples)
        .into_iter()
        .map(|range| &samples[range])
        .collect();
    let text = engine
        .transcribe_all(&clips, language, options.clean)?
        .iter()
        .fold(String::new(), |joined, part| join_texts(joined, part));

    Ok(if text.is_empty() {
        silence::SILENCE_RESULT.to_string()
    } else {
        text
    })
}

/// A quiet 220 Hz tone, for warm-up and timing runs. Not silence: a backend may
/// skip work on all-zero input.
pub(super) fn tone(samples: usize) -> Vec<f32> {
    (0..samples)
        .map(|i| 0.1 * (i as f32 / SAMPLE_RATE as f32 * 220.0 * std::f32::consts::TAU).sin())
        .collect()
}

fn plan_chunks(samples: &[f32]) -> Vec<std::ops::Range<usize>> {
    chunking::plan_chunks_with(
        samples,
        SAMPLE_RATE as u32,
        TARGET_CHUNK_SECS,
        MAX_CHUNK_SECS,
        SEARCH_WINDOW_SECS,
    )
}

/// Append a chunk's text: with a space, or without one between Chinese or
/// Japanese texts and next to full-width punctuation. Decided from the text, so
/// it also works with automatic language detection.
fn join_texts(joined: String, next: &str) -> String {
    if joined.is_empty() || next.is_empty() {
        return joined + next;
    }
    let is_unspaced = |c: Option<char>| c.is_some_and(is_han_or_kana);
    let glue = joined.ends_with(is_full_width_punctuation)
        || next.starts_with(is_full_width_punctuation)
        || is_unspaced(joined.chars().rev().find(|c| c.is_alphanumeric()))
            && is_unspaced(next.chars().find(|c| c.is_alphanumeric()));
    format!("{joined}{}{next}", if glue { "" } else { " " })
}

/// `。`, `、`, `「`, `！` and the like, which carry their own spacing.
fn is_full_width_punctuation(c: char) -> bool {
    matches!(c, '\u{3001}'..='\u{301F}' | '\u{FF01}'..='\u{FF0F}' | '\u{FF1A}'..='\u{FF20}')
}

fn is_han_or_kana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}')
}

#[cfg(test)]
mod e2e_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn options(language: &str, remove_filler_words: bool) -> TranscribeOptions {
        TranscribeOptions::from_settings(&AppSettings {
            language: language.to_string(),
            remove_filler_words,
            ..AppSettings::default()
        })
    }

    #[test]
    fn language_setting_maps_to_a_bare_code() {
        for (setting, expected) in [
            ("auto", None),
            ("", None),
            (" Auto ", None),
            ("en", Some("en")),
            ("zh", Some("zh")),
            ("zh-CN", Some("zh")),
            ("zh-TW", Some("zh")),
            ("zh-Hans", Some("zh")),
            ("zh_Hant", Some("zh")),
            ("pt-BR", Some("pt")),
        ] {
            assert_eq!(language_code(setting).as_deref(), expected, "{setting:?}");
        }
    }

    #[test]
    fn clean_mode_follows_the_filler_word_setting() {
        assert!(options("auto", true).clean);
        assert!(!options("auto", false).clean);
        // The setting defaults to on.
        assert!(TranscribeOptions::from_settings(&AppSettings::default()).clean);
    }

    #[test]
    fn chunks_never_exceed_the_model_limit() {
        let max = MAX_CHUNK_SECS as usize * SAMPLE_RATE;
        assert_eq!(plan_chunks(&vec![0.1; max]).len(), 1);
        let ranges = plan_chunks(&vec![0.1; max * 3]);
        assert!(ranges.len() > 3);
        assert!(ranges.iter().all(|range| range.len() <= max));
    }

    #[test]
    fn joins_chinese_and_japanese_without_a_space() {
        let join = |a: &str, b: &str| join_texts(a.to_string(), b);
        assert_eq!(join("Hello there.", "Next one."), "Hello there. Next one.");
        assert_eq!(join("你好。", "今天天气很好。"), "你好。今天天气很好。");
        // Nano writes ASCII commas in Chinese.
        assert_eq!(join("你好,", "今天"), "你好,今天");
        assert_eq!(join("そうです。", "はい。"), "そうです。はい。");
        // Korean uses spaces.
        assert_eq!(join("안녕하세요.", "네."), "안녕하세요. 네.");
        // Full-width punctuation already looks like a space.
        assert_eq!(join("你好。", "Hello."), "你好。Hello.");
        assert_eq!(join("会議です。", "2026年です。"), "会議です。2026年です。");
        assert_eq!(join("He said", "「はい」"), "He said「はい」");
        assert_eq!(join("今天是", "Monday."), "今天是 Monday.");
        assert_eq!(join("", "Hello."), "Hello.");
        assert_eq!(join("Hello.", ""), "Hello.");
    }
}
