// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Model Update: fetch a file the installed model is missing, with no app
//! restart. See `models/updates.rs`.
//!
//! The frontend asks [`get_model_update`], shows the prompt, calls
//! [`apply_model_update`] when the user accepts and then reloads the model
//! (`unload_model` + preload), which picks the new file up.

use std::sync::atomic::Ordering;

use tauri::AppHandle;

use crate::models::updates::{ModelUpdateInfo, old_models, own_repo_dir, pending_update};

/// The update available for `model_id`, or `None` (not installed, already up
/// to date, or the model has no updates).
#[tauri::command]
pub fn get_model_update(model_id: String) -> Option<ModelUpdateInfo> {
    pending_update(&model_id)
}

/// Download the files of `model_id`'s update. Does not touch the loaded model.
#[tauri::command]
pub async fn apply_model_update(app_handle: AppHandle, model_id: String) -> Result<(), String> {
    // A cancel left over from an earlier model download must not abort this one.
    super::transcription::DOWNLOAD_CANCELLED.store(false, Ordering::SeqCst);
    crate::model_download::downloader::download_model_update(app_handle, &model_id)
        .await
        .map_err(|e| format!("Model update failed: {e}"))
}

/// An old model copy the user can delete. See `models::updates::old_models`.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OldModelInfo {
    pub model_id: &'static str,
    pub model_name: &'static str,
    pub size_mb: u64,
}

fn dir_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => dir_size(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Old model copies that a GPU variant in use has replaced. Usually empty.
#[tauri::command]
pub fn get_old_models() -> Vec<OldModelInfo> {
    old_models()
        .into_iter()
        .map(|old| OldModelInfo {
            model_id: old.model_id,
            model_name: old.model_name,
            size_mb: dir_size(&old.path) / 1_000_000,
        })
        .collect()
}

/// Delete the old copy of `model_id`. Refused unless its variant is in use
/// right now, so this can never remove the only working copy of a model.
#[tauri::command]
pub fn delete_old_model(model_id: String) -> Result<(), String> {
    let old = old_models()
        .into_iter()
        .find(|old| old.model_id == model_id)
        .ok_or_else(|| format!("No old copy of {model_id} to delete"))?;
    std::fs::remove_dir_all(&old.path).map_err(|e| format!("Could not delete the model: {e}"))?;
    log::info!("[ModelUpdate] deleted the old copy of {model_id}");
    Ok(())
}

/// Show `model_id`'s own folder in the file manager, selected where the
/// platform can do that, so the user can see what is on disk.
#[tauri::command]
pub async fn reveal_model_files(model_id: String) -> Result<(), String> {
    let entry = crate::models::get_model_info(&model_id)
        .ok_or_else(|| format!("Unknown model: {model_id}"))?;
    let dir = own_repo_dir(&entry)
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| format!("{model_id} has no files on disk"))?;

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // No "select" there: open the folder that holds it.
        let parent = dir.parent().unwrap_or(&dir).to_string_lossy().to_string();
        super::output::open_directory(parent).await
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        #[cfg(target_os = "macos")]
        let shown = std::process::Command::new("open")
            .arg("-R")
            .arg(&dir)
            .spawn();
        #[cfg(target_os = "windows")]
        let shown = std::process::Command::new("explorer")
            .arg(format!("/select,{}", dir.display()))
            .spawn();
        shown
            .map(drop)
            .map_err(|e| format!("Could not show the model: {e}"))
    }
}
