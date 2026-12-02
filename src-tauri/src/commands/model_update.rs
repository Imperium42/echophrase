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

use crate::models::updates::{ModelUpdateInfo, pending_update};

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
