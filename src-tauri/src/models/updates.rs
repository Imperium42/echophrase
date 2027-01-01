// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Model updates: files added to a registry model after it first shipped.
//!
//! A new download gets them with the rest of the model (they are listed in the
//! registry's `model_files`). An install from before has the model but not the
//! file, and the app offers a "Model Update" for it: the normal model download
//! runs again, skips everything already on disk and fetches only what is
//! missing, then the model reloads. No app restart.
//!
//! An update file is always optional: it must NOT be in the model's checker
//! (`required_files`), or every existing install would read as "not
//! downloaded". The loader falls back to the old files when it is absent.

use std::path::{Path, PathBuf};

use crate::transcription::ExecutionProviderType;

/// Parakeet TDT 0.6B v3: the int8 decoder/joint, run on the CPU. See
/// `onnx_backend.rs` (`INT8_DECODER_THREADS`) for why it is faster.
pub const PARAKEET_TDT_INT8_DECODER: &str = "decoder_joint-model.int8.onnx";

/// Whether a model loaded with `provider` runs its decoder from
/// [`PARAKEET_TDT_INT8_DECODER`]. The one rule for both the loader
/// (`onnx_backend.rs::int8_decoder_path`) and the update offer below, so the
/// app never offers a download the loader would then ignore. CoreML is left
/// on the fp32 decoder (not measured).
pub fn int8_decoder_runs_on(provider: ExecutionProviderType) -> bool {
    match provider {
        ExecutionProviderType::DirectMl | ExecutionProviderType::Cpu => true,
        ExecutionProviderType::CoreMl => false,
    }
}

/// Parakeet TDT 0.6B v3 converted to Core ML by Fluid Inference (weights
/// CC-BY-4.0). `transcription::coreml_parakeet` runs it on the Apple GPU or
/// Neural Engine. Pinned to one revision, so the files cannot change under us.
pub const PARAKEET_TDT_COREML: UpdateSource = UpdateSource {
    repo_id: "FluidInference/parakeet-tdt-0.6b-v3-coreml",
    revision: "7dd20fe6b1797d35f5e3307e8b1732d9a178edfe",
};

/// The four compiled models and the vocabulary, as the Core ML loader reads them.
pub const PARAKEET_TDT_COREML_FILES: &[&str] = &[
    "Preprocessor.mlmodelc/coremldata.bin",
    "Preprocessor.mlmodelc/metadata.json",
    "Preprocessor.mlmodelc/model.mil",
    "Preprocessor.mlmodelc/weights/weight.bin",
    "Preprocessor.mlmodelc/analytics/coremldata.bin",
    "Encoder.mlmodelc/coremldata.bin",
    "Encoder.mlmodelc/metadata.json",
    "Encoder.mlmodelc/model.mil",
    "Encoder.mlmodelc/weights/weight.bin",
    "Encoder.mlmodelc/analytics/coremldata.bin",
    "Decoder.mlmodelc/coremldata.bin",
    "Decoder.mlmodelc/metadata.json",
    "Decoder.mlmodelc/model.mil",
    "Decoder.mlmodelc/weights/weight.bin",
    "Decoder.mlmodelc/analytics/coremldata.bin",
    "JointDecisionv3.mlmodelc/coremldata.bin",
    "JointDecisionv3.mlmodelc/metadata.json",
    "JointDecisionv3.mlmodelc/model.mil",
    "JointDecisionv3.mlmodelc/weights/weight.bin",
    "JointDecisionv3.mlmodelc/analytics/coremldata.bin",
    "parakeet_vocab.json",
];

/// Cohere Transcribe 2 Nano converted to Core ML by Fluid Inference
/// (Apache-2.0), run by `transcription::coreml_cohere`.
pub const COHERE_NANO_COREML: UpdateSource = UpdateSource {
    repo_id: "FluidInference/cohere-transcribe-2.0-nano-coreml",
    revision: "e7abe35295a4d6e7cea3d8c81655f7223f10b31f",
};

/// The int8 build (`q8/`): three compiled models and the vocabulary. The repo's
/// other files are older exports, fp16 builds and word timestamps.
pub const COHERE_NANO_COREML_FILES: &[&str] = &[
    "q8/cohere_encoder_v3.mlmodelc/coremldata.bin",
    "q8/cohere_encoder_v3.mlmodelc/metadata.json",
    "q8/cohere_encoder_v3.mlmodelc/model.mil",
    "q8/cohere_encoder_v3.mlmodelc/weights/weight.bin",
    "q8/cohere_encoder_v3.mlmodelc/analytics/coremldata.bin",
    "q8/cohere_cross_kv.mlmodelc/coremldata.bin",
    "q8/cohere_cross_kv.mlmodelc/metadata.json",
    "q8/cohere_cross_kv.mlmodelc/model.mil",
    "q8/cohere_cross_kv.mlmodelc/weights/weight.bin",
    "q8/cohere_cross_kv.mlmodelc/analytics/coremldata.bin",
    "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/coremldata.bin",
    "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/metadata.json",
    "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/model.mil",
    "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/weights/weight.bin",
    "q8/cohere_decoder_cache_external_v5_int8.mlmodelc/analytics/coremldata.bin",
    "q8/vocab.json",
];

/// Whether a model loaded with `provider` runs from its Core ML files, when it
/// has them. The one rule for the loader, the update offer and the provider
/// label: Apple Silicon, macOS 14 or later (every conversion we ship needs it),
/// and the Core ML setting (Auto resolves to it; choosing CPU keeps the ONNX CPU path).
pub fn coreml_variant_runs_on(provider: ExecutionProviderType) -> bool {
    #[cfg(target_os = "macos")]
    {
        provider == ExecutionProviderType::CoreMl
            && crate::transcription::execution_provider::parse_macos_version()
                .is_some_and(|(major, _)| major >= 14)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = provider;
        false
    }
}

/// Files that come from another repo than the model's own, for a variant of
/// the model in another format. They are stored in that repo's own cache
/// directory, next to the model's, and are never part of a normal download.
pub struct UpdateSource {
    pub repo_id: &'static str,
    /// Commit the files are downloaded from.
    pub revision: &'static str,
}

impl UpdateSource {
    /// Where the files are stored (the standard Hugging Face cache layout).
    pub fn dir(&self) -> Option<PathBuf> {
        let cache = super::utils::get_hf_cache_dir().ok()?;
        Some(
            cache
                .join(super::utils::repo_to_cache_name(self.repo_id))
                .join("snapshots")
                .join("main"),
        )
    }
}

pub struct ModelUpdate {
    /// Stable id; the frontend looks up its notes under `modelUpdate.notes.<id>`.
    pub id: &'static str,
    pub model_id: &'static str,
    pub files: &'static [&'static str],
    /// Download size shown in the prompt.
    pub size_mb: u64,
    /// Whether the files do anything for a model loaded with this provider.
    /// The update is not offered where this is false.
    pub used_on: fn(ExecutionProviderType) -> bool,
    /// `None`: the files belong to the model's own repo and directory.
    pub source: Option<UpdateSource>,
}

impl ModelUpdate {
    /// The directory this update's files are stored in.
    pub fn dir(&self, model_dir: &Path) -> Option<PathBuf> {
        match &self.source {
            None => Some(model_dir.to_path_buf()),
            Some(source) => source.dir(),
        }
    }

    /// The repo the files are pinned under (`model_download::manifest`).
    pub fn repo_id(&self, entry: &super::ModelRegistryEntry) -> &'static str {
        self.source.as_ref().map_or(entry.repo_id, |s| s.repo_id)
    }

    /// Download URL of one of the files.
    pub fn file_url(&self, entry: &super::ModelRegistryEntry, file: &str) -> String {
        match &self.source {
            None => entry.file_url(file),
            Some(source) => format!(
                "https://huggingface.co/{}/resolve/{}/{}",
                source.repo_id, source.revision, file
            ),
        }
    }

    /// True when every file is on disk. A half-finished download is not installed.
    pub fn is_installed(&self, model_dir: &Path) -> bool {
        !is_missing_files(self, model_dir)
    }
}

pub const MODEL_UPDATES: &[ModelUpdate] = &[
    ModelUpdate {
        id: "parakeet-tdt-fast-decoder",
        model_id: "parakeet-tdt-0.6b-v3",
        files: &[PARAKEET_TDT_INT8_DECODER],
        size_mb: 18,
        used_on: int8_decoder_runs_on,
        source: None,
    },
    ModelUpdate {
        id: PARAKEET_TDT_COREML_UPDATE,
        model_id: "parakeet-tdt-0.6b-v3",
        files: PARAKEET_TDT_COREML_FILES,
        size_mb: 483,
        used_on: coreml_variant_runs_on,
        source: Some(PARAKEET_TDT_COREML),
    },
    ModelUpdate {
        id: COHERE_NANO_COREML_UPDATE,
        model_id: "cohere-transcribe-2-nano",
        files: COHERE_NANO_COREML_FILES,
        size_mb: 454,
        used_on: coreml_variant_runs_on,
        source: Some(COHERE_NANO_COREML),
    },
];

pub const PARAKEET_TDT_COREML_UPDATE: &str = "parakeet-tdt-coreml";
pub const COHERE_NANO_COREML_UPDATE: &str = "cohere-nano-coreml";

/// The update with `id`.
#[cfg(test)]
pub fn update_by_id(id: &str) -> Option<&'static ModelUpdate> {
    MODEL_UPDATES.iter().find(|update| update.id == id)
}

/// The Core ML files of `model_id`, when they are installed and a model loaded
/// with `provider` runs from them. The loader and the provider label ask this.
pub fn installed_coreml_dir(model_id: &str, provider: ExecutionProviderType) -> Option<PathBuf> {
    let update = MODEL_UPDATES
        .iter()
        .find(|update| update.model_id == model_id && update.source.is_some())?;
    if !(update.used_on)(provider) {
        return None;
    }
    let dir = update.source.as_ref()?.dir()?;
    update.is_installed(&dir).then_some(dir)
}

/// What the frontend needs to offer an update.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUpdateInfo {
    pub id: &'static str,
    pub model_id: &'static str,
    pub model_name: &'static str,
    pub size_mb: u64,
    /// The update installs a second copy of the model and leaves the first in
    /// place. The prompt then links to the first, so the user can see it.
    pub keeps_original: bool,
}

/// The first copy of a model that an installed, working variant has replaced:
/// nothing loads it any more unless the variant fails or the user picks the CPU.
pub struct OldModel {
    pub model_id: &'static str,
    pub model_name: &'static str,
    /// The model's own folder in the Hugging Face cache.
    pub path: PathBuf,
}

/// The folder of `entry`'s own files in the Hugging Face cache.
pub fn own_repo_dir(entry: &super::ModelRegistryEntry) -> Option<PathBuf> {
    let cache = super::utils::get_hf_cache_dir().ok()?;
    Some(cache.join(super::utils::repo_to_cache_name(entry.repo_id)))
}

/// Old copies that can be deleted now. Empty unless a variant is loaded and
/// running: files on disk are not enough, the variant must have proven it
/// loads on this machine before the only other copy can go.
pub fn old_models() -> Vec<OldModel> {
    MODEL_UPDATES
        .iter()
        .filter(|update| update.source.is_some())
        .filter(|update| crate::transcription::accelerated::is_active(update.model_id))
        .filter_map(|update| {
            let entry = super::get_model_info(update.model_id)?;
            let path = own_repo_dir(&entry)?;
            path.is_dir().then_some(OldModel {
                model_id: update.model_id,
                model_name: entry.name,
                path,
            })
        })
        .collect()
}

/// The update `model_id` can take right now: the model is installed, at least
/// one of the update's files is not on disk, and the files are used with the
/// execution provider the model loads with (the same saved preference the
/// loader reads). A user who later switches to a provider that uses them is
/// offered the update on the next start.
pub fn pending_update(model_id: &str) -> Option<ModelUpdateInfo> {
    let entry = super::get_model_info(model_id)?;
    pending(model_id).map(|update| ModelUpdateInfo {
        id: update.id,
        model_id: update.model_id,
        model_name: entry.name,
        size_mb: update.size_mb,
        keeps_original: update.source.is_some(),
    })
}

/// [`pending_update`] as the registry entry: what the downloader fetches.
pub fn pending(model_id: &str) -> Option<&'static ModelUpdate> {
    let entry = super::get_model_info(model_id)?;
    if !entry.is_downloaded() {
        return None;
    }
    let model_dir = entry.resolve_model_dir()?;
    let provider = crate::transcription::onnx_backend::get_preferred_provider();
    applicable_update(model_id, &model_dir, provider)
}

fn applicable_update(
    model_id: &str,
    model_dir: &Path,
    provider: ExecutionProviderType,
) -> Option<&'static ModelUpdate> {
    MODEL_UPDATES.iter().find(|update| {
        update.model_id == model_id
            && (update.used_on)(provider)
            && is_missing_files(update, model_dir)
    })
}

fn is_missing_files(update: &ModelUpdate, model_dir: &Path) -> bool {
    let Some(dir) = update.dir(model_dir) else {
        return true;
    };
    update.files.iter().any(|file| !dir.join(file).exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_files_are_downloaded_with_the_model_but_never_required() {
        for update in MODEL_UPDATES {
            let entry = crate::models::get_model_info(update.model_id)
                .unwrap_or_else(|| panic!("update {} names an unknown model", update.id));
            if update.source.is_some() {
                // Another repo's files: never part of the model's own download.
                continue;
            }
            for file in update.files {
                assert!(
                    entry.model_files.contains(file),
                    "{file} must be in the registry's model_files, or new downloads miss it"
                );
                assert!(
                    !entry.checker.required_files().contains(file),
                    "{file} must not be required, or installs without it read as not downloaded"
                );
            }
        }
    }

    #[test]
    fn an_update_is_pending_until_all_of_its_files_are_on_disk() {
        let update = &MODEL_UPDATES[0];
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(is_missing_files(update, dir.path()));

        for file in update.files {
            std::fs::write(dir.path().join(file), b"x").expect("write");
        }
        assert!(!is_missing_files(update, dir.path()));
    }

    #[test]
    fn the_int8_decoder_update_is_offered_on_directml_and_cpu_but_not_on_coreml() {
        let update = &MODEL_UPDATES[0];
        let dir = tempfile::tempdir().expect("temp dir");
        let offered =
            |provider| applicable_update(update.model_id, dir.path(), provider).map(|u| u.id);

        assert_eq!(offered(ExecutionProviderType::DirectMl), Some(update.id));
        assert_eq!(offered(ExecutionProviderType::Cpu), Some(update.id));
        // The loader ignores the file on CoreML, so the prompt would promise nothing.
        assert_ne!(offered(ExecutionProviderType::CoreMl), Some(update.id));
    }

    #[test]
    fn no_update_is_offered_for_another_model_or_once_the_files_are_there() {
        let update = &MODEL_UPDATES[0];
        let dir = tempfile::tempdir().expect("temp dir");
        let provider = ExecutionProviderType::DirectMl;
        assert!(applicable_update("some-other-model", dir.path(), provider).is_none());

        for file in update.files {
            std::fs::write(dir.path().join(file), b"x").expect("write");
        }
        assert!(applicable_update(update.model_id, dir.path(), provider).is_none());
    }

    #[test]
    fn every_file_of_an_update_from_another_repo_is_pinned() {
        for update in MODEL_UPDATES {
            let Some(source) = &update.source else {
                continue;
            };
            assert_eq!(source.revision.len(), 40, "pin a full commit, not a branch");
            for file in update.files {
                let pin = crate::model_download::manifest::pinned_sha256(source.repo_id, file);
                assert!(
                    pin.is_some(),
                    "{file} of {} has no pinned SHA256",
                    update.id
                );
            }
        }
    }

    #[test]
    fn the_core_ml_files_are_never_offered_off_the_core_ml_setting() {
        for id in [PARAKEET_TDT_COREML_UPDATE, COHERE_NANO_COREML_UPDATE] {
            let update = update_by_id(id).expect("update");
            for provider in [ExecutionProviderType::Cpu, ExecutionProviderType::DirectMl] {
                assert!(!(update.used_on)(provider), "{id}");
                assert!(installed_coreml_dir(update.model_id, provider).is_none());
            }
            if !cfg!(target_os = "macos") {
                assert!(!(update.used_on)(ExecutionProviderType::CoreMl), "{id}");
            }
        }
        let lite = installed_coreml_dir("parakeet-eou-120m", ExecutionProviderType::CoreMl);
        assert!(lite.is_none(), "Parakeet Lite has no Core ML files");
    }

    #[test]
    fn a_model_never_gets_another_models_core_ml_files() {
        // Not installed here is fine; the wrong folder is not.
        for (model_id, repo) in [
            ("parakeet-tdt-0.6b-v3", PARAKEET_TDT_COREML.repo_id),
            ("cohere-transcribe-2-nano", COHERE_NANO_COREML.repo_id),
        ] {
            if let Some(dir) = installed_coreml_dir(model_id, ExecutionProviderType::CoreMl) {
                let folder = crate::models::utils::repo_to_cache_name(repo);
                assert!(dir.components().any(|c| c.as_os_str() == folder.as_str()));
            }
        }
    }
}
