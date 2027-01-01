// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Tauri commands for model auto-detection.
//!
//! These commands handle first-launch model selection based on GPU VRAM.

use crate::commands::recording::get_system_info;
use crate::error::ToCmdErr;
use crate::model_detection::languages::current_dictation_languages;
use crate::model_detection::{ModelSelection, VramTier, select_optimal_model};
use crate::models::is_onnx_model;
use crate::settings::{AppSettings, DEFAULT_MODEL_ID};
use serde::Serialize;

/// Memory an Apple chip counts as having for model selection. Unified memory
/// is shared with the whole system, so it is capped: 8 GB picks the same
/// models on every Apple Silicon Mac.
const APPLE_SILICON_MEMORY_CAP_MB: u32 = 8192;

/// The memory figure the model picker works with.
///
/// Apple Silicon has no VRAM figure (`system_profiler` prints none), which
/// used to read as "no GPU" and moved every new Mac to Parakeet Lite. There
/// the figure is the Mac's total memory, capped.
fn memory_for_selection(
    gpu_name: Option<&str>,
    gpu_vram_mb: Option<u32>,
    total_ram_mb: Option<u32>,
) -> Option<u32> {
    let apple_chip = gpu_name.is_some_and(|name| name.starts_with("Apple M"));
    match (gpu_vram_mb, apple_chip) {
        (Some(vram), true) => Some(vram.min(APPLE_SILICON_MEMORY_CAP_MB)),
        (None, true) => total_ram_mb.map(|ram| ram.min(APPLE_SILICON_MEMORY_CAP_MB)),
        (vram, false) => vram,
    }
}

/// Total physical memory in MB. Only macOS needs it (see [`memory_for_selection`]).
fn total_ram_mb() -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        let mut bytes: u64 = 0;
        let mut len = std::mem::size_of::<u64>();
        // SAFETY: `hw.memsize` is a u64, and `len` is the size of `bytes`.
        let status = unsafe {
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut bytes).cast(),
                &raw mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        (status == 0).then(|| u32::try_from(bytes >> 20).unwrap_or(u32::MAX))
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// [`memory_for_selection`] for this machine.
fn selection_memory_mb(system_info: &crate::commands::recording::SystemInfo) -> Option<u32> {
    memory_for_selection(
        system_info.gpu_name.as_deref(),
        system_info.gpu_vram_mb,
        total_ram_mb(),
    )
}

/// Result returned to frontend after auto-detection.
#[derive(Debug, Clone, Serialize)]
pub struct AutoDetectionResult {
    /// Selected model ID
    pub model_id: String,
    /// Detected VRAM in MB (if available)
    pub vram_mb: Option<u32>,
    /// VRAM tier classification
    pub vram_tier: VramTier,
    /// Human-readable reason for selection
    pub reason: String,
    /// Whether auto-detection was performed
    pub was_auto_detected: bool,
}

impl From<ModelSelection> for AutoDetectionResult {
    fn from(selection: ModelSelection) -> Self {
        Self {
            model_id: selection.model_id,
            vram_mb: selection.vram_mb,
            vram_tier: selection.vram_tier,
            reason: selection.reason,
            was_auto_detected: true,
        }
    }
}

/// Check if this is first launch and auto-detect model if needed.
///
/// Returns `None` if settings already exist with a manually-selected model.
/// Returns `Some(result)` if auto-detection was performed.
///
/// Detection is skipped when:
/// - User has manually changed the model from default
/// - Auto-detection has already run (auto_detected_model = true)
#[tauri::command]
pub async fn maybe_auto_detect_model() -> Result<Option<AutoDetectionResult>, String> {
    // Load or create settings
    let settings = AppSettings::load().to_cmd()?;
    let ort_available = crate::is_onnx_runtime_available();

    // Force re-detection if current model requires ORT but ORT is unavailable.
    // This handles macOS < 13.3 where ORT can't load (missing C++20 symbols) -
    // the user's selected ONNX model (e.g. parakeet-eou-120m) would always fail,
    // so we auto-switch to a compatible Candle/safetensors model instead.
    let force_ort_redetect = is_onnx_model(&settings.model) && !ort_available;
    if force_ort_redetect {
        log::warn!(
            "Model auto-detection: current model '{}' requires ONNX Runtime which is unavailable - forcing re-detection",
            settings.model
        );
    }

    // Skip if auto-detection was already done (unless ORT forces re-detection)
    if settings.auto_detected_model && !force_ort_redetect {
        log::info!("Model auto-detection: skipping (already auto-detected)");
        return Ok(None);
    }

    // Skip if user has manually selected a non-default model (unless ORT forces re-detection)
    if settings.model != DEFAULT_MODEL_ID && !force_ort_redetect {
        log::info!(
            "Model auto-detection: skipping (user selected {} manually)",
            settings.model
        );
        return Ok(None);
    }

    // Run detection
    log::info!(
        "Model auto-detection: running detection (force_ort_redetect={})",
        force_ort_redetect
    );

    // Get GPU info
    let system_info = get_system_info().await.to_cmd()?;
    let vram_mb = selection_memory_mb(&system_info);

    log::info!(
        "Model auto-detection: GPU={:?}, VRAM={:?}MB, ORT={}",
        system_info.gpu_name,
        vram_mb,
        ort_available
    );

    // Run selection algorithm
    let selection = select_optimal_model(vram_mb, ort_available, &current_dictation_languages());

    log::info!(
        "Model auto-detection: selected {} (tier: {:?}, reason: {})",
        selection.model_id,
        selection.vram_tier,
        selection.reason
    );

    // Simplified-Chinese systems write Simplified, so the global Traditional
    // default would convert their own script away from them. Applied here (and
    // NOT in force_auto_detect_model) because this command runs once, gated on
    // auto_detected_model - re-applying it on every launch would silently
    // revert a user who deliberately picked Traditional.
    let prefers_simplified = crate::model_detection::system_prefers_simplified_chinese();
    if prefers_simplified {
        log::info!(
            "Model auto-detection: Simplified-Chinese locale - defaulting script to Simplified"
        );
    }

    // Update settings
    let detected_model = selection.model_id.clone();
    AppSettings::update(|s| {
        s.model = detected_model;
        s.auto_detected_model = true;
        if prefers_simplified {
            s.chinese_script = "simplified".to_string();
        }
    })
    .to_cmd()?;

    Ok(Some(selection.into()))
}

/// Force re-detection of optimal model.
///
/// Useful for settings reset, hardware changes, or debugging.
/// Always runs detection regardless of previous state.
#[tauri::command]
pub async fn force_auto_detect_model() -> Result<AutoDetectionResult, String> {
    log::info!("Model auto-detection: forced re-detection");

    // Get GPU info
    let system_info = get_system_info().await.to_cmd()?;
    let vram_mb = selection_memory_mb(&system_info);
    let ort_available = crate::is_onnx_runtime_available();

    log::info!(
        "Model auto-detection: GPU={:?}, VRAM={:?}MB, ORT={}",
        system_info.gpu_name,
        vram_mb,
        ort_available
    );

    // Run selection algorithm
    let selection = select_optimal_model(vram_mb, ort_available, &current_dictation_languages());

    log::info!(
        "Model auto-detection: selected {} (tier: {:?}, reason: {})",
        selection.model_id,
        selection.vram_tier,
        selection.reason
    );

    // Update settings
    let detected_model = selection.model_id.clone();
    AppSettings::update(|s| {
        s.model = detected_model;
        s.auto_detected_model = true;
    })
    .to_cmd()?;

    Ok(selection.into())
}

/// Get current GPU info and recommended model without changing settings.
///
/// `languages` is what the model picker's language filter holds; without it
/// (or with none checked) the user's Spoken Languages, then the system
/// language, decide - the same as first-run detection.
#[tauri::command]
pub async fn get_model_recommendation(
    languages: Option<Vec<String>>,
) -> Result<AutoDetectionResult, String> {
    let system_info = get_system_info().await.to_cmd()?;
    let languages = languages
        .filter(|list| !list.is_empty())
        .unwrap_or_else(current_dictation_languages);
    let selection = select_optimal_model(
        selection_memory_mb(&system_info),
        crate::is_onnx_runtime_available(),
        &languages,
    );

    Ok(AutoDetectionResult {
        model_id: selection.model_id,
        vram_mb: selection.vram_mb,
        vram_tier: selection.vram_tier,
        reason: selection.reason,
        was_auto_detected: false, // Just a recommendation, not applied
    })
}

/// Reset model detection state to trigger re-detection on next launch.
///
/// This is useful for the debug reset button.
#[tauri::command]
pub async fn reset_model_detection() -> Result<(), String> {
    AppSettings::update(|s| {
        s.auto_detected_model = false;
        s.model = DEFAULT_MODEL_ID.to_string();
    })
    .to_cmd()?;

    log::info!("Model auto-detection: reset to defaults");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_detection::model_ids;

    #[test]
    fn an_apple_chip_without_a_vram_figure_uses_its_total_memory() {
        for total in [8192, 16384, 24576] {
            let memory = memory_for_selection(Some("Apple M5 Pro"), None, Some(total));
            assert_eq!(memory, Some(APPLE_SILICON_MEMORY_CAP_MB), "{total} MB");
        }
        // A reported figure is still capped, and no figure at all stays unknown.
        let capped = memory_for_selection(Some("Apple M1"), Some(16384), None);
        assert_eq!(capped, Some(APPLE_SILICON_MEMORY_CAP_MB));
        assert_eq!(memory_for_selection(Some("Apple M1"), None, None), None);
    }

    #[test]
    fn other_gpus_keep_their_own_figure() {
        let nvidia = memory_for_selection(Some("NVIDIA RTX 5080"), Some(16384), Some(65536));
        assert_eq!(nvidia, Some(16384));
        // No GPU figure: total memory is not a stand-in off Apple Silicon.
        assert_eq!(
            memory_for_selection(Some("Intel HD"), None, Some(65536)),
            None
        );
        assert_eq!(memory_for_selection(None, None, Some(65536)), None);
    }

    #[test]
    fn a_new_apple_silicon_mac_keeps_parakeet_v3_not_lite() {
        let memory = memory_for_selection(Some("Apple M2"), None, Some(8192));
        let english = select_optimal_model(memory, true, &["en".to_string()]);
        assert_eq!(english.model_id, model_ids::PARAKEET_TDT);
        // A Chinese system gets a model that knows Chinese, not English-only Lite.
        let chinese = select_optimal_model(memory, true, &["zh".to_string()]);
        assert_ne!(chinese.model_id, model_ids::PARAKEET_EOU);
        assert_ne!(chinese.model_id, model_ids::PARAKEET_TDT);
    }
}
