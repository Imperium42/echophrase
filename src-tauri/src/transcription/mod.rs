// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

pub mod accelerated;
pub mod backend;
// pub mod ct2_whisper;  // Disabled - migrating to Candle backend
pub mod candle_whisper;
pub mod chunking;
pub mod cohere_transcribe;
#[cfg(target_os = "macos")]
mod coreml;
#[cfg(target_os = "macos")]
pub mod coreml_cohere;
#[cfg(target_os = "macos")]
pub mod coreml_parakeet;
pub mod crash_guard;
pub mod execution_provider;
pub mod idle;
pub mod onnx_backend;
pub mod qwen3_asr;
pub mod silence;

// Re-exports for external use (may not be used internally)
#[allow(unused_imports)]
pub use backend::{BackendType, TranscriptionBackend};
#[allow(unused_imports)]
pub use execution_provider::{
    ExecutionProviderSelection, ExecutionProviderStatus, ExecutionProviderType,
    build_execution_providers, get_execution_provider_status, get_platform_default,
};
#[allow(unused_imports)]
pub use onnx_backend::{OnnxModelType, OnnxRuntimeBackend};

use echo_audio::AudioSource;

/// Longest file (in 16 kHz samples, 2 hours) a file source may decode to.
///
/// Temporary memory guard: a file source is decoded into one in-memory buffer
/// (about 230 MB per hour), so this bounds memory, not time. Remove once decode
/// streams into the chunked backends.
pub const MAX_FILE_SAMPLES: usize = 2 * 3600 * 16_000;

/// Decode a [`AudioSource::File`] exactly once, off the async worker, with the
/// length cap, and return it as an in-memory source. `Memory` sources (live
/// dictation) return `None` so they are never copied.
///
/// Doing this up front means a bad file fails here with a typed
/// [`echo_audio::AudioError`] (which the IPC layer maps to a 400) instead of
/// surfacing later as an opaque backend error, and the silence check and the
/// backend share one decode instead of decoding the file twice.
pub(crate) async fn resolve_file_source(
    source: &AudioSource,
    max_samples: usize,
) -> anyhow::Result<Option<AudioSource>> {
    let AudioSource::File(path) = source else {
        return Ok(None);
    };
    let path = path.clone();
    let samples = tokio::task::spawn_blocking(move || {
        echo_audio::source::read_file_mono_16k_limited(&path, max_samples)
    })
    .await
    .map_err(|e| anyhow::anyhow!("audio decode task failed: {e}"))??;
    Ok(Some(AudioSource::from_samples_16k(samples)))
}

/// High-level transcription router: resolve `source` (file OR in-memory
/// buffer) and dispatch to the backend selected in settings.
///
/// This is the single entry point commands use - the Qwen3/Cohere/ONNX/Candle
/// dispatch lives here and nowhere else. Pass `app` to enable
/// Candle's realtime preview events; `None` runs preview-less.
pub async fn transcribe_source(
    source: &AudioSource,
    app: Option<&tauri::AppHandle>,
) -> anyhow::Result<String> {
    use crate::models::is_onnx_model;
    use silence::{SILENCE_PEAK_THRESHOLD, SILENCE_RESULT, is_known_silence_hallucination};

    // Keeps the model from being idle-unloaded mid-transcription, and restarts
    // the idle clock when this returns (on every path).
    let _activity = idle::begin();

    // Decode a file source once (bounded, off the async worker); everything below
    // works on the in-memory samples.
    let resolved = resolve_file_source(source, MAX_FILE_SAMPLES).await?;
    let source = resolved.as_ref().unwrap_or(source);

    let settings = crate::settings::AppSettings::load()
        .map_err(|e| anyhow::anyhow!("Failed to load settings: {e}"))?;
    let model_id = &settings.model;

    // Level-based silence guard (primary): skip the model call entirely when
    // the captured audio is (near-)silent. This is the actual root cause
    // behind fixed-string hallucinations ("Current.", "None", ...) - Qwen3-ASR
    // and friends have to output *something* for near-zero input. Cheap to
    // check up front and avoids a wasted inference on top of a bad result.
    if let Ok(samples) = source.samples_mono_16k() {
        let level = echo_audio::sample::peak(&samples);
        if level < SILENCE_PEAK_THRESHOLD {
            log::info!(
                "transcribe_source: near-silent input (peak={level:.6} < {SILENCE_PEAK_THRESHOLD}), skipping ASR"
            );
            return Ok(SILENCE_RESULT.to_string());
        }
    }
    crate::stop_timing::mark("silence_check");

    // Refuses a model that took the app down last time, and marks this one while
    // it could: until it is known to be loaded. A custom model always, since it
    // loads on first use and its first inference is as likely to crash.
    let model_ref = crash_guard::ModelRef::from_settings(model_id, &settings);
    let _crash_marker =
        if model_id == "custom" || !crate::commands::transcription::is_model_loaded(model_id) {
            Some(crash_guard::begin(&model_ref).map_err(anyhow::Error::msg)?)
        } else {
            None
        };

    let text = if model_id.starts_with("qwen3-asr") {
        transcribe_via_qwen3(source, model_id).await
    } else if model_id.starts_with("cohere-transcribe") {
        transcribe_via_cohere(source, model_id).await
    } else if model_id == "custom" || is_onnx_model(model_id) {
        // BYO custom models are ONNX-only (import only accepts .onnx files),
        // but "custom" is a sentinel, not a MODEL_REGISTRY entry - is_onnx_model's
        // registry lookup can never match it, so it needs its own branch here.
        // Falling through to Candle otherwise silently misroutes every custom
        // model to the Whisper backend.
        transcribe_via_onnx(source, model_id).await
    } else {
        transcribe_via_candle(source, app).await
    }?;

    // Known-hallucination backstop: the level check didn't trip (e.g. a brief
    // click or low room tone) but the model returned only known silence
    // tokens. Treat it the same as silence rather than pasting garbage.
    let text = if is_known_silence_hallucination(&text) {
        log::info!(
            "transcribe_source: ASR returned known silence hallucination ({text:?}), treating as silence"
        );
        SILENCE_RESULT.to_string()
    } else {
        text
    };

    // Optional Simplified <-> Traditional Chinese conversion, applied right
    // after ASR and before any grammar transform (which is English-only).
    // "ja" also when Japanese is one of several spoken languages without
    // Chinese: the language setting is "auto" then, but Han characters are kanji.
    let spoken_language = if settings.speaks_japanese_not_chinese() {
        "ja"
    } else {
        &settings.language
    };
    Ok(crate::transform::convert_chinese_script(
        text,
        &settings.chinese_script,
        spoken_language,
    ))
}

/// Qwen3-ASR backend (multilingual, hand-rolled ORT sessions with KV-cache
/// decode). Sibling of the parakeet ONNX path, guarded by ORT availability.
async fn transcribe_via_qwen3(source: &AudioSource, model_id: &str) -> anyhow::Result<String> {
    if !crate::is_onnx_runtime_available() {
        anyhow::bail!(
            "ONNX Runtime is not available on this system. \
             ONNX models require macOS 13.3+ or a compatible Linux/Windows system."
        );
    }
    let backend = qwen3_asr::Qwen3AsrBackend::new(model_id);
    log::info!(
        "Using backend: {} (model: {})",
        backend.backend_name(),
        model_id
    );
    backend.transcribe(source).await
}

/// Cohere Transcribe backend (multilingual encoder-decoder with a clean mode).
/// Sibling of the Qwen3-ASR path, guarded by ORT availability.
async fn transcribe_via_cohere(source: &AudioSource, model_id: &str) -> anyhow::Result<String> {
    if !crate::is_onnx_runtime_available() {
        anyhow::bail!(
            "ONNX Runtime is not available on this system. \
             ONNX models require macOS 13.3+ or a compatible Linux/Windows system."
        );
    }
    let backend = cohere_transcribe::CohereTranscribeBackend::new(model_id);
    log::info!(
        "Using backend: {} (model: {})",
        backend.backend_name(),
        model_id
    );
    backend.transcribe(source).await
}

/// ONNX Runtime backend (Parakeet etc.), guarded by ORT availability.
async fn transcribe_via_onnx(source: &AudioSource, model_id: &str) -> anyhow::Result<String> {
    if !crate::is_onnx_runtime_available() {
        anyhow::bail!(
            "ONNX Runtime is not available on this system. \
             ONNX models require macOS 13.3+ or a compatible Linux/Windows system."
        );
    }
    let backend = OnnxRuntimeBackend::new(model_id);
    log::info!(
        "Using backend: {} (model: {})",
        backend.backend_name(),
        model_id
    );
    backend.transcribe(source).await
}

/// Candle (Whisper) backend; with an AppHandle it emits realtime preview events.
async fn transcribe_via_candle(
    source: &AudioSource,
    app: Option<&tauri::AppHandle>,
) -> anyhow::Result<String> {
    match app {
        Some(app) => {
            log::info!("Using backend: Candle (Pure Rust) with realtime preview");
            let samples = source.samples_mono_16k()?;
            candle_whisper::transcribe_audio_buffer_with_preview(&samples, Some(app.clone())).await
        }
        None => {
            let backend = candle_whisper::CandleWhisperBackend;
            log::info!("Using backend: {}", backend.backend_name());
            backend.transcribe(source).await
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod minimal_test;

#[cfg(test)]
mod resolve_tests {
    use super::*;
    use echo_audio::AudioError;

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/audio/formats")
            .join(name)
    }

    #[tokio::test]
    async fn file_source_is_decoded_once_into_memory() {
        let source = AudioSource::from_path(fixture("test-1-2.mp3"));
        let resolved = resolve_file_source(&source, MAX_FILE_SAMPLES)
            .await
            .unwrap()
            .expect("file sources resolve to memory");
        let AudioSource::Memory(buf) = &resolved else {
            panic!("expected a memory source");
        };
        assert!((1.5..2.6).contains(&(buf.samples.len() as f32 / 16_000.0)));
        // Resolving the result again is free: memory sources are not re-resolved.
        assert!(
            resolve_file_source(&resolved, MAX_FILE_SAMPLES)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn memory_source_passes_through_without_a_copy() {
        let source = AudioSource::from_samples_16k(vec![0.1; 16_000]);
        assert!(
            resolve_file_source(&source, MAX_FILE_SAMPLES)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn undecodable_file_fails_with_a_typed_error_before_any_backend() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.mp3");
        std::fs::write(&path, "this is definitely not audio ".repeat(200)).unwrap();
        let err = resolve_file_source(&AudioSource::from_path(path), MAX_FILE_SAMPLES)
            .await
            .unwrap_err();
        assert!(
            matches!(
                err.downcast_ref::<AudioError>(),
                Some(AudioError::UnsupportedFormat(_))
            ),
            "{err:#}"
        );
    }

    #[tokio::test]
    async fn file_over_the_cap_is_rejected() {
        let err = resolve_file_source(&AudioSource::from_path(fixture("test-1-2.mp3")), 1_000)
            .await
            .unwrap_err();
        assert!(
            matches!(
                err.downcast_ref::<AudioError>(),
                Some(AudioError::TooLong { .. })
            ),
            "{err:#}"
        );
    }

    /// Real E2E through `transcribe_source` with the user's selected model: every
    /// supported container must say "test one two". AIFF and CAF fixtures are 4 kHz
    /// (to stay tiny), too band-limited to assert words on, so those only must not error.
    /// Ignored by default (needs the model and ORT):
    /// `ORT_DYLIB_PATH=<libonnxruntime.so> cargo test -p echophrase --lib resolve_tests::e2e -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn e2e_every_fixture_format_transcribes() {
        let formats = [
            ("test-1-2.mp3", true),
            ("test-1-2.m4a", true),
            ("test-1-2.flac", true),
            ("test-1-2.ogg", true),
            ("test-1-2.mp4", true),
            ("test-1-2.mkv", true),
            ("test-1-2.aac", true),
            ("test-1-2-adpcm.wav", true),
            ("test-1-2.aiff", false),
            ("test-1-2.caf", false),
        ];
        let mut failures = Vec::new();
        for (name, assert_words) in formats {
            let result = transcribe_source(&AudioSource::from_path(fixture(name)), None).await;
            match result {
                Ok(text) => {
                    let norm: String = text
                        .to_lowercase()
                        .chars()
                        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
                        .collect();
                    let words: Vec<&str> = norm.split_whitespace().collect();
                    let ok = words.contains(&"test")
                        && (words.contains(&"one") || words.contains(&"1"))
                        && (words.contains(&"two") || words.contains(&"2"));
                    println!("{name}: {text:?} -> {}", if ok { "ok" } else { "no match" });
                    if assert_words && !ok {
                        failures.push(format!("{name}: unexpected transcript {text:?}"));
                    }
                }
                Err(e) => failures.push(format!("{name}: error {e:#}")),
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn cap_is_two_hours_of_16k_audio() {
        assert_eq!(MAX_FILE_SAMPLES, 115_200_000);
    }
}
