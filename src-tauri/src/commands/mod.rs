// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

pub mod audio_devices;
pub mod custom_model;
pub mod execution_provider;
pub mod managed_install;
pub mod model_detection;
pub mod model_update;
pub mod os_support;
pub mod output;
pub mod recording;
pub mod transcription;
pub mod transform;
pub mod vad;
pub mod window;
// TODO(group-a): update handler list in lib.rs to use commands::audio_devices::* directly
