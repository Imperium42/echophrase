// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Model configuration, read from the export's `config.json`.
//!
//! Nothing about one model size is hardcoded: any export in this layout loads.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

/// `model_type` of the export layout this backend reads (the onnx-asr convention).
const MODEL_TYPE: &str = "cohere-transcribe-2";

#[derive(Debug, Deserialize)]
pub struct CohereTranscribeConfig {
    model_type: String,
    /// ISO 639-1 code -> id of its `<|xx|>` prompt token.
    pub language_slots: HashMap<String, i64>,
    /// Mel bins.
    pub features_size: usize,
    /// Feature frames per encoder frame.
    pub subsampling_factor: usize,
    /// Prompt plus generated tokens.
    pub max_sequence_length: usize,
    pub decoder_layers: usize,
    pub decoder_kv_size: usize,
}

impl CohereTranscribeConfig {
    /// Load and validate `config.json` from the model directory.
    pub fn load(model_dir: &Path) -> Result<Self> {
        let path = model_dir.join("config.json");
        let data =
            std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        Self::parse(&data).with_context(|| format!("parse {}", path.display()))
    }

    fn parse(json: &str) -> Result<Self> {
        let config: Self = serde_json::from_str(json)?;
        anyhow::ensure!(
            config.model_type == MODEL_TYPE,
            "unsupported model_type {:?}, expected {MODEL_TYPE:?}",
            config.model_type
        );
        anyhow::ensure!(
            config.features_size > 0
                && config.subsampling_factor > 0
                && config.max_sequence_length > super::vocab::PROMPT_LEN
                && config.decoder_layers > 0
                && config.decoder_kv_size > 0,
            "config has a zero or too small dimension: {config:?}"
        );
        Ok(config)
    }

    /// Slots of the packed decoder cache: two per layer.
    pub fn cache_slots(&self) -> usize {
        self.decoder_layers * 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(model_type: &str, max_sequence_length: usize) -> String {
        format!(
            r#"{{"model_type": "{model_type}", "language_slots": {{"en": 62, "zh": 50}},
                "features_size": 128, "subsampling_factor": 8,
                "max_sequence_length": {max_sequence_length}, "decoder_layers": 4,
                "decoder_hidden_size": 1024, "decoder_kv_size": 512}}"#
        )
    }

    #[test]
    fn reads_the_published_layout() {
        let config = CohereTranscribeConfig::parse(&json(MODEL_TYPE, 512)).unwrap();
        assert_eq!(config.language_slots["zh"], 50);
        assert_eq!(config.cache_slots(), 8);
    }

    #[test]
    fn rejects_another_model_type() {
        let err = CohereTranscribeConfig::parse(&json("nemo-conformer-tdt", 512)).unwrap_err();
        assert!(err.to_string().contains("nemo-conformer-tdt"), "{err}");
    }

    #[test]
    fn rejects_a_sequence_length_with_no_room_after_the_prompt() {
        assert!(CohereTranscribeConfig::parse(&json(MODEL_TYPE, 6)).is_err());
    }
}
