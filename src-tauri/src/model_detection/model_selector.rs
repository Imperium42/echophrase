// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Model selection algorithm based on VRAM tier.
//!
//! This module determines the optimal transcription model based on available GPU VRAM.
//! Selection prioritizes quality while ensuring stable performance.

use super::languages;
use super::vram_analyzer::VramTier;
use serde::Serialize;

/// Model IDs matching MODEL_REGISTRY in models/mod.rs
#[allow(dead_code)]
pub mod model_ids {
    pub const WHISPER_MEDIUM: &str = "whisper-medium";
    pub const DISTIL_LARGE_V3: &str = "distil-large-v3";
    pub const WHISPER_LARGE_V3_TURBO: &str = "whisper-large-v3-turbo";
    pub const PARAKEET_TDT: &str = "parakeet-tdt-0.6b-v3";
    pub const PARAKEET_EOU: &str = "parakeet-eou-120m";
    pub const QWEN3_ASR: &str = "qwen3-asr-0.6b";
    pub const COHERE_NANO: &str = "cohere-transcribe-2-nano";
}

/// Whether the OS locale indicates a Simplified-Chinese-writing user, so first
/// launch can default the Chinese script setting to Simplified instead of the
/// global Traditional default.
pub fn system_prefers_simplified_chinese() -> bool {
    sys_locale::get_locale()
        .map(|locale| locale_prefers_simplified_chinese(&locale))
        .unwrap_or(false)
}

/// Pure form of [`system_prefers_simplified_chinese`], testable against each
/// OS's tag shape (POSIX `zh_CN.UTF-8`, BCP-47 `zh-Hans-CN` / `zh-CN`).
///
/// Only Simplified is matched: Traditional is already the global default, so
/// anything unrecognised (`zh-TW`, `zh-Hant`, `zh-HK`, non-Chinese locales)
/// simply falls through and keeps it. That makes this a strict allowlist -
/// a locale we fail to classify degrades to today's behaviour, never to the
/// wrong script.
///
/// Simplified-writing regions: mainland China, Singapore and Malaysia, plus
/// the explicit `Hans` script subtag.
fn locale_prefers_simplified_chinese(locale: &str) -> bool {
    let locale = locale.to_ascii_lowercase();
    if !locale.starts_with("zh") {
        return false;
    }
    // An explicit script subtag always wins over the region. This ordering is
    // load-bearing: a Traditional-writing Singaporean reports "zh-Hant-SG",
    // which the bare "zh-sg" region rule below would otherwise flip.
    if locale.contains("hans") {
        return true;
    }
    if locale.contains("hant") {
        return false;
    }
    // Region-only forms, both separators: zh-cn / zh_CN.UTF-8, sg, my.
    ["cn", "sg", "my"].iter().any(|region| {
        locale.starts_with(&format!("zh-{}", region))
            || locale.starts_with(&format!("zh_{}", region))
    })
}

/// Check if a model ID requires ONNX Runtime.
/// Parakeet models and explicit ONNX models need ORT to run.
#[allow(dead_code)]
fn is_onnx_model_id(model_id: &str) -> bool {
    model_id.starts_with("parakeet-") || model_id.contains("-onnx") || model_id.ends_with(".onnx")
}

/// Result of model auto-detection.
#[derive(Debug, Clone, Serialize)]
pub struct ModelSelection {
    /// Selected model ID
    pub model_id: String,
    /// VRAM tier that was detected
    pub vram_tier: VramTier,
    /// Human-readable reason for selection
    pub reason: String,
    /// Detected VRAM in MB (if available)
    pub vram_mb: Option<u32>,
}

/// Select the model for first run and for the picker's recommendation.
///
/// One rule when ONNX Runtime is available (every platform except macOS < 13.3):
/// the first model, in the order below, that transcribes every one of
/// `languages` and fits the hardware.
///
/// 1. `parakeet-tdt-0.6b-v3` - 25 European languages, the fastest. Needs 6GB+.
/// 2. `parakeet-eou-120m` - English only, runs on any hardware.
/// 3. `cohere-transcribe-2-nano` - 14 languages. Needs 4GB+ (not measured on a
///    weaker GPU yet) and Windows or macOS (see [`NANO_IS_MEASURED`]).
/// 4. `qwen3-asr-0.6b` - 30 languages, the slowest. Needs 4GB+.
///
/// The CPU is left out on purpose, although Nano's decoder always runs on it: a
/// weak CPU slows Qwen3-ASR too, and Nano stayed about twice as fast even on two
/// slow cores (BENCHMARKS.md, "Nano on a weaker CPU"). The picker warns instead
/// (`minCpuCores` in `models.ts`).
///
/// When none of them does (a language no model lists, or a multilingual need on
/// weak hardware): Qwen3-ASR as the widest model if it fits, else the Parakeet
/// the hardware can run.
///
/// Without ORT the Candle/Whisper models are picked by VRAM alone:
/// `whisper-large-v3-turbo` (8GB+), else `distil-large-v3`.
///
/// # Arguments
/// * `vram_mb` - Available VRAM in megabytes, None if unknown
/// * `ort_available` - Whether ONNX Runtime can load on this system.
/// * `languages` - what the user dictates in: their Spoken Languages, or the
///   system language when none is chosen (`languages::dictation_languages`).
pub fn select_optimal_model(
    vram_mb: Option<u32>,
    ort_available: bool,
    languages: &[String],
) -> ModelSelection {
    select_model(vram_mb, ort_available, languages, NANO_IS_MEASURED)
}

/// Where Cohere Transcribe 2 Nano may be picked. Windows is measured (its
/// encoder runs on the GPU there). macOS is ASSUMED, not measured: it runs on
/// the CPU there, and the maintainer decided on 2026-12-31 to treat it as
/// measured because the other models' Mac numbers track the Windows ones.
/// Replace this note with numbers in BENCHMARKS.md once a Mac run exists.
/// Linux is CPU-only and neither measured nor assumed.
const NANO_IS_MEASURED: bool = cfg!(any(target_os = "windows", target_os = "macos"));

/// [`select_optimal_model`] with the platform rule as an argument, for tests.
fn select_model(
    vram_mb: Option<u32>,
    ort_available: bool,
    languages: &[String],
    nano_is_measured: bool,
) -> ModelSelection {
    let tier = VramTier::from_vram_mb(vram_mb);
    let has_4gb = matches!(tier, VramTier::Medium | VramTier::High | VramTier::Premium);
    let has_6gb = matches!(tier, VramTier::High | VramTier::Premium);

    if ort_available {
        // (model, fits this hardware), fastest first.
        let candidates = [
            (model_ids::PARAKEET_TDT, has_6gb),
            (model_ids::PARAKEET_EOU, true),
            // Same 4GB+ gate as Qwen3-ASR; Nano needs less, but no weaker
            // machine has been measured yet.
            (model_ids::COHERE_NANO, has_4gb && nano_is_measured),
            (model_ids::QWEN3_ASR, has_4gb),
        ];
        let pick = candidates
            .iter()
            .find(|(model_id, fits)| *fits && languages::covers(model_id, languages))
            .map(|(model_id, _)| *model_id)
            // Nothing lists every language: the widest model, where it fits.
            .or(has_4gb.then_some(model_ids::QWEN3_ASR));
        let spoken = languages.join(", ");
        let reason = match pick {
            Some(model_ids::COHERE_NANO) => Some(format!(
                "{} MB VRAM, dictating in {spoken} - Cohere Transcribe 2 Nano (14 languages, faster than Qwen3-ASR)",
                vram_mb.unwrap_or(0)
            )),
            Some(model_ids::QWEN3_ASR) => Some(format!(
                "{} MB VRAM, dictating in {spoken} - Qwen3-ASR 0.6B (30 languages incl. Chinese)",
                vram_mb.unwrap_or(0)
            )),
            // A Parakeet, or nothing fits: the picks by VRAM below.
            _ => None,
        };
        if let (Some(model_id), Some(reason)) = (pick, reason) {
            return ModelSelection {
                model_id: model_id.to_string(),
                vram_tier: tier,
                reason,
                vram_mb,
            };
        }
    }

    let (model_id, reason) = if ort_available {
        // ONNX path: Parakeet only. The frontend ONNX_ONLY_MODE flag filters
        // Candle models out of the UI, so writing a Candle model ID here
        // would create a mismatch. Prefer Parakeet TDT 0.6B for GPU users
        // with enough VRAM, fall back to Parakeet Lite 120M everywhere else.
        // AMD GPUs on Windows get DirectML acceleration automatically.
        match tier {
            VramTier::None => (
                model_ids::PARAKEET_EOU,
                "No GPU detected - using Parakeet Lite 120M (runs on CPU)".to_string(),
            ),
            VramTier::Insufficient => (
                model_ids::PARAKEET_EOU,
                format!(
                    "Limited VRAM ({} MB) - using Parakeet Lite 120M",
                    vram_mb.unwrap_or(0)
                ),
            ),
            VramTier::Low => (
                model_ids::PARAKEET_EOU,
                format!(
                    "{} MB VRAM - Parakeet Lite 120M for stable performance",
                    vram_mb.unwrap_or(0)
                ),
            ),
            VramTier::Medium => (
                // Parakeet TDT 0.6B needs ~6GB, too tight for 4-6GB tier.
                // Fall back to Parakeet Lite (the only other ONNX option).
                model_ids::PARAKEET_EOU,
                format!(
                    "{} MB VRAM - Parakeet Lite 120M (Parakeet TDT needs 6GB+)",
                    vram_mb.unwrap_or(0)
                ),
            ),
            VramTier::High => (
                model_ids::PARAKEET_TDT,
                format!(
                    "{} MB VRAM - Parakeet TDT 0.6B (25 languages, highest accuracy)",
                    vram_mb.unwrap_or(0)
                ),
            ),
            VramTier::Premium => (
                model_ids::PARAKEET_TDT,
                format!(
                    "{} MB VRAM - Parakeet TDT 0.6B (25 languages, highest accuracy)",
                    vram_mb.unwrap_or(0)
                ),
            ),
        }
    } else {
        // Candle/Whisper fallback when ORT is unavailable (e.g., macOS < 13.3)
        match tier {
            VramTier::None => (
                model_ids::DISTIL_LARGE_V3,
                "No GPU detected - using distil-large-v3 (smallest available model)".to_string(),
            ),
            VramTier::Insufficient => (
                model_ids::DISTIL_LARGE_V3,
                format!(
                    "Limited VRAM ({} MB) - using distil-large-v3",
                    vram_mb.unwrap_or(0)
                ),
            ),
            VramTier::Low => (
                model_ids::DISTIL_LARGE_V3,
                format!(
                    "{} MB VRAM detected - distil-large-v3 for stable performance",
                    vram_mb.unwrap_or(0)
                ),
            ),
            VramTier::Medium => (
                model_ids::DISTIL_LARGE_V3,
                format!(
                    "{} MB VRAM detected - distil-large-v3 offers best speed/quality balance",
                    vram_mb.unwrap_or(0)
                ),
            ),
            VramTier::High => (
                model_ids::DISTIL_LARGE_V3,
                format!(
                    "{} MB VRAM detected - distil-large-v3 recommended (turbo available in settings)",
                    vram_mb.unwrap_or(0)
                ),
            ),
            VramTier::Premium => (
                model_ids::WHISPER_LARGE_V3_TURBO,
                format!(
                    "{} MB VRAM detected - whisper-large-v3-turbo for maximum quality",
                    vram_mb.unwrap_or(0)
                ),
            ),
        }
    };

    ModelSelection {
        model_id: model_id.to_string(),
        vram_tier: tier,
        reason,
        vram_mb,
    }
}

/// Get a list of compatible models for a given VRAM amount.
///
/// Returns models that can run without OOM on the detected VRAM.
/// When `ort_available` is false, ONNX models (parakeet-*) are excluded.
#[allow(dead_code)]
pub fn get_compatible_models(vram_mb: Option<u32>, ort_available: bool) -> Vec<&'static str> {
    let tier = VramTier::from_vram_mb(vram_mb);

    let models = match tier {
        VramTier::None | VramTier::Insufficient | VramTier::Low => {
            vec![model_ids::DISTIL_LARGE_V3]
        }
        VramTier::Medium => {
            vec![model_ids::DISTIL_LARGE_V3, model_ids::WHISPER_MEDIUM]
        }
        VramTier::High => {
            vec![
                model_ids::DISTIL_LARGE_V3,
                model_ids::WHISPER_LARGE_V3_TURBO,
                model_ids::WHISPER_MEDIUM,
                model_ids::PARAKEET_TDT,
            ]
        }
        VramTier::Premium => {
            vec![
                model_ids::WHISPER_LARGE_V3_TURBO,
                model_ids::DISTIL_LARGE_V3,
                model_ids::PARAKEET_TDT,
                model_ids::WHISPER_MEDIUM,
            ]
        }
    };

    if ort_available {
        models
    } else {
        models
            .into_iter()
            .filter(|id| !is_onnx_model_id(id))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(list: &[&str]) -> Vec<String> {
        list.iter().map(|code| code.to_string()).collect()
    }

    fn en() -> Vec<String> {
        codes(&["en"])
    }

    #[test]
    fn test_select_no_gpu() {
        let result = select_optimal_model(None, true, &en());
        assert_eq!(result.model_id, model_ids::PARAKEET_EOU);
        assert_eq!(result.vram_tier, VramTier::None);
        assert!(result.reason.contains("No GPU"));
    }

    #[test]
    fn test_select_insufficient_vram() {
        let result = select_optimal_model(Some(1500), true, &en());
        assert_eq!(result.model_id, model_ids::PARAKEET_EOU);
        assert_eq!(result.vram_tier, VramTier::Insufficient);
    }

    #[test]
    fn test_select_low_vram() {
        let result = select_optimal_model(Some(3072), true, &en());
        assert_eq!(result.model_id, model_ids::PARAKEET_EOU);
        assert_eq!(result.vram_tier, VramTier::Low);
    }

    #[test]
    fn test_select_medium_vram() {
        // 4-6GB tier: Parakeet TDT 0.6B needs 6GB minimum, falls back to
        // Parakeet Lite (the other ONNX option in ONNX_ONLY_MODE).
        let result = select_optimal_model(Some(4096), true, &en());
        assert_eq!(result.model_id, model_ids::PARAKEET_EOU);
        assert_eq!(result.vram_tier, VramTier::Medium);
    }

    #[test]
    fn test_select_high_vram() {
        let result = select_optimal_model(Some(6144), true, &en());
        assert_eq!(result.model_id, model_ids::PARAKEET_TDT);
        assert_eq!(result.vram_tier, VramTier::High);
    }

    #[test]
    fn test_select_premium_vram() {
        let result = select_optimal_model(Some(8192), true, &en());
        assert_eq!(result.model_id, model_ids::PARAKEET_TDT);
        assert_eq!(result.vram_tier, VramTier::Premium);

        // Also test 24GB - still Parakeet TDT, not Whisper Turbo
        let result = select_optimal_model(Some(24576), true, &en());
        assert_eq!(result.model_id, model_ids::PARAKEET_TDT);
    }

    #[test]
    fn test_select_premium_vram_no_ort() {
        // Without ORT: Whisper Turbo is the highest-quality fallback
        let result = select_optimal_model(Some(8192), false, &en());
        assert_eq!(result.model_id, model_ids::WHISPER_LARGE_V3_TURBO);
        assert_eq!(result.vram_tier, VramTier::Premium);
    }

    #[test]
    fn test_compatible_models_low() {
        let models = get_compatible_models(Some(3000), true);
        assert_eq!(models.len(), 1);
        assert!(models.contains(&model_ids::DISTIL_LARGE_V3));
    }

    #[test]
    fn test_compatible_models_premium() {
        let models = get_compatible_models(Some(12000), true);
        assert!(models.len() >= 3);
        assert!(models.contains(&model_ids::WHISPER_LARGE_V3_TURBO));
        assert!(models.contains(&model_ids::DISTIL_LARGE_V3));
    }

    #[test]
    fn test_select_no_gpu_no_ort() {
        // macOS < 13.3 with no discrete GPU - should pick distil-large-v3
        let result = select_optimal_model(None, false, &en());
        assert_eq!(result.model_id, model_ids::DISTIL_LARGE_V3);
        assert!(result.reason.contains("No GPU"));
    }

    #[test]
    fn test_compatible_models_premium_no_ort() {
        // High VRAM but ORT unavailable - parakeet should be filtered out
        let models = get_compatible_models(Some(12000), false);
        assert!(!models.contains(&model_ids::PARAKEET_TDT));
        assert!(models.contains(&model_ids::WHISPER_LARGE_V3_TURBO));
        assert!(models.contains(&model_ids::DISTIL_LARGE_V3));
    }

    #[test]
    fn test_locale_prefers_simplified_chinese() {
        // Simplified-writing regions + explicit Hans script subtag.
        for tag in [
            "zh-CN",
            "zh_CN.UTF-8",
            "zh-SG",
            "zh_SG.UTF-8",
            "zh-MY",
            "zh_MY.UTF-8",
            "zh-Hans",
            "zh-Hans-CN",
            "zh-hans-sg",
            "ZH-CN",
        ] {
            assert!(
                locale_prefers_simplified_chinese(tag),
                "'{}' should default to Simplified",
                tag
            );
        }

        // Traditional-writing Chinese locales keep the Traditional default.
        // "zh-Hant-SG" is the important one: an explicit Traditional script
        // subtag must beat the bare "zh-SG" region rule.
        for tag in [
            "zh-TW",
            "zh_TW.UTF-8",
            "zh-Hant",
            "zh-Hant-HK",
            "zh-HK",
            "zh-Hant-SG",
        ] {
            assert!(
                !locale_prefers_simplified_chinese(tag),
                "'{}' must keep the Traditional default",
                tag
            );
        }

        // Non-Chinese locales are unaffected.
        for tag in ["en-US", "ja-JP", "ko_KR.UTF-8", "C.UTF-8", "posix"] {
            assert!(
                !locale_prefers_simplified_chinese(tag),
                "'{}' is not Chinese and must not flip the script setting",
                tag
            );
        }
    }

    /// The fix for German, French and Polish systems: they used to be given
    /// Qwen3-ASR, though Parakeet knows those languages and is far faster.
    #[test]
    fn a_european_language_gets_parakeet_when_it_fits() {
        for language in ["de", "fr", "pl", "es", "uk"] {
            let result = select_model(Some(8192), true, &codes(&[language]), true);
            assert_eq!(result.model_id, model_ids::PARAKEET_TDT, "{language}");
        }
        let result = select_model(Some(6144), true, &codes(&["en", "de"]), true);
        assert_eq!(result.model_id, model_ids::PARAKEET_TDT);
        // 4-6GB: Parakeet TDT does not fit, Nano knows German.
        let result = select_model(Some(4096), true, &codes(&["de"]), true);
        assert_eq!(result.model_id, model_ids::COHERE_NANO);
        // Nano does not know Ukrainian, and neither does Qwen3-ASR: the widest model.
        let result = select_model(Some(4096), true, &codes(&["uk"]), true);
        assert_eq!(result.model_id, model_ids::QWEN3_ASR);
    }

    #[test]
    fn a_nano_language_with_a_gpu_gets_nano() {
        for language in ["zh", "ja", "ko", "ar", "vi", "zh-tw"] {
            for vram in [4096, 6144, 8192, 24576] {
                let result = select_model(Some(vram), true, &codes(&[language]), true);
                assert_eq!(result.model_id, model_ids::COHERE_NANO, "{language} {vram}");
            }
        }
        let result = select_model(Some(8192), true, &codes(&["en", "zh"]), true);
        assert_eq!(result.model_id, model_ids::COHERE_NANO);
        // Weak or no GPU, or no ORT: same picks as any other system.
        let result = select_model(Some(3072), true, &codes(&["ja"]), true);
        assert_eq!(result.model_id, model_ids::PARAKEET_EOU);
        let result = select_model(None, true, &codes(&["ja"]), true);
        assert_eq!(result.model_id, model_ids::PARAKEET_EOU);
        let result = select_model(Some(8192), false, &codes(&["ja"]), true);
        assert_eq!(result.model_id, model_ids::WHISPER_LARGE_V3_TURBO);
    }

    #[test]
    fn nano_is_not_picked_where_it_is_not_measured() {
        let result = select_model(Some(8192), true, &codes(&["ja"]), false);
        assert_eq!(result.model_id, model_ids::QWEN3_ASR);
    }

    #[test]
    fn languages_only_qwen3_knows_get_qwen3_with_a_gpu() {
        for language in ["yue", "th", "hi", "tr"] {
            for vram in [4096, 6144, 8192] {
                let result = select_model(Some(vram), true, &codes(&[language]), true);
                assert_eq!(result.model_id, model_ids::QWEN3_ASR, "{language} {vram}");
                assert!(result.reason.contains(language));
            }
        }
        // English and Cantonese: only Qwen3-ASR has both.
        let result = select_model(Some(8192), true, &codes(&["en", "yue"]), true);
        assert_eq!(result.model_id, model_ids::QWEN3_ASR);
        // A language no model lists: still the widest one.
        let result = select_model(Some(8192), true, &codes(&["sw"]), true);
        assert_eq!(result.model_id, model_ids::QWEN3_ASR);
    }

    #[test]
    fn a_weak_gpu_keeps_the_cpu_friendly_pick_whatever_the_language() {
        // No/weak GPU: the multilingual models are too heavy.
        for vram in [None, Some(3072)] {
            for language in ["th", "de", "zh"] {
                let result = select_model(vram, true, &codes(&[language]), true);
                assert_eq!(result.model_id, model_ids::PARAKEET_EOU, "{language}");
            }
        }
    }

    #[test]
    fn without_ort_the_language_changes_nothing() {
        // ORT unavailable (macOS < 13.3): only the Candle models can run.
        let result = select_model(Some(8192), false, &codes(&["th"]), true);
        assert_eq!(result.model_id, model_ids::WHISPER_LARGE_V3_TURBO);
    }

    #[test]
    fn test_is_onnx_model_id() {
        assert!(is_onnx_model_id("parakeet-tdt-0.6b-v3"));
        assert!(is_onnx_model_id("parakeet-eou-120m"));
        assert!(is_onnx_model_id("whisper-large-v3-onnx"));
        assert!(is_onnx_model_id("model.onnx"));
        assert!(!is_onnx_model_id("whisper-medium"));
        assert!(!is_onnx_model_id("distil-large-v3"));
    }
}
