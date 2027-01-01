// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Whether this OS version still gets new releases.
//!
//! Newer releases need macOS 14 (ADR 0011). An install on an older macOS must
//! not be handed an update it cannot run, so the updater asks here first and
//! shows an end-of-life notice instead (`src/lib/stores/updater.ts`).

use serde::Serialize;

/// Oldest macOS that new releases run on.
pub const MIN_SUPPORTED_MACOS_MAJOR: u32 = 14;

#[derive(Debug, Clone, Serialize)]
pub struct OsSupport {
    /// True when no newer release will run on this OS version.
    pub end_of_life: bool,
    /// This machine's OS version (macOS only), eg "13.6".
    pub os_version: Option<String>,
    /// The oldest version new releases run on (macOS only), eg "14".
    pub minimum_version: Option<String>,
}

/// An unknown version is never end of life: those users keep their updates.
fn macos_is_end_of_life(version: Option<(u32, u32)>) -> bool {
    version.is_some_and(|(major, _)| major < MIN_SUPPORTED_MACOS_MAJOR)
}

#[tauri::command]
pub fn get_os_support() -> OsSupport {
    #[cfg(target_os = "macos")]
    {
        let version = crate::transcription::execution_provider::parse_macos_version();
        OsSupport {
            end_of_life: macos_is_end_of_life(version),
            os_version: version.map(|(major, minor)| format!("{major}.{minor}")),
            minimum_version: Some(MIN_SUPPORTED_MACOS_MAJOR.to_string()),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = macos_is_end_of_life;
        OsSupport {
            end_of_life: false,
            os_version: None,
            minimum_version: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_13_and_older_are_end_of_life() {
        assert!(macos_is_end_of_life(Some((13, 6))));
        assert!(macos_is_end_of_life(Some((12, 0))));
    }

    #[test]
    fn macos_14_and_newer_and_unknown_versions_keep_updates() {
        assert!(!macos_is_end_of_life(Some((14, 0))));
        assert!(!macos_is_end_of_life(Some((27, 0))));
        assert!(!macos_is_end_of_life(None));
    }
}
