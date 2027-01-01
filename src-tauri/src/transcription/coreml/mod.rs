// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! What every Core ML engine shares (macOS only): the safe wrapper around the
//! Core ML calls. Each engine is its own module
//! (`coreml_parakeet`, `coreml_cohere`).

pub(in crate::transcription) mod runtime;
