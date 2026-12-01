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

use std::path::Path;

/// Parakeet TDT 0.6B v3: the int8 decoder/joint, run on the CPU. See
/// `onnx_backend.rs` (`INT8_DECODER_THREADS`) for why it is faster.
pub const PARAKEET_TDT_INT8_DECODER: &str = "decoder_joint-model.int8.onnx";

pub struct ModelUpdate {
    /// Stable id; the frontend looks up its notes under `modelUpdate.notes.<id>`.
    pub id: &'static str,
    pub model_id: &'static str,
    pub files: &'static [&'static str],
    /// Download size shown in the prompt.
    pub size_mb: u64,
}

pub const MODEL_UPDATES: &[ModelUpdate] = &[ModelUpdate {
    id: "parakeet-tdt-fast-decoder",
    model_id: "parakeet-tdt-0.6b-v3",
    files: &[PARAKEET_TDT_INT8_DECODER],
    size_mb: 18,
}];

/// What the frontend needs to offer an update.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUpdateInfo {
    pub id: &'static str,
    pub model_id: &'static str,
    pub model_name: &'static str,
    pub size_mb: u64,
}

/// The update `model_id` can take right now: the model is installed and at
/// least one of the update's files is not on disk.
pub fn pending_update(model_id: &str) -> Option<ModelUpdateInfo> {
    let entry = super::get_model_info(model_id)?;
    if !entry.is_downloaded() {
        return None;
    }
    let model_dir = entry.resolve_model_dir()?;
    MODEL_UPDATES
        .iter()
        .find(|update| update.model_id == model_id && is_missing_files(update, &model_dir))
        .map(|update| ModelUpdateInfo {
            id: update.id,
            model_id: update.model_id,
            model_name: entry.name,
            size_mb: update.size_mb,
        })
}

fn is_missing_files(update: &ModelUpdate, model_dir: &Path) -> bool {
    update
        .files
        .iter()
        .any(|file| !model_dir.join(file).exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_files_are_downloaded_with_the_model_but_never_required() {
        for update in MODEL_UPDATES {
            let entry = crate::models::get_model_info(update.model_id)
                .unwrap_or_else(|| panic!("update {} names an unknown model", update.id));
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
}
