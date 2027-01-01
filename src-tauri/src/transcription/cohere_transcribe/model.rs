// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! ONNX inference: mel -> encoder -> greedy KV-cache decode.

use anyhow::{Context, Result, anyhow};
use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::Tensor;
use std::path::Path;

use super::config::CohereTranscribeConfig;
use super::dither::fill_digital_silence;
use super::encoder::{EncodedAudio, Encoder};
use super::vocab::{PROMPT_LEN, Vocab};
use super::{ClipEngine, SAMPLE_RATE, tone};
use crate::transcription::execution_provider::ExecutionProviderType;

/// The decoder, always on the CPU: it runs once per token, and on DirectML each
/// call cost about 7 times as much (measured with another export; this one does
/// not even load there, see KNOWN_ISSUES.md).
const INT8_DECODER: &str = "decoder-model.int8.onnx";
/// 4 threads took ~20% off a long clip compared with 2 (RTX 5080 desktop).
const DECODER_THREADS: usize = 4;

/// Length of the warm-up clip (1 s).
const WARMUP_SAMPLES: usize = SAMPLE_RATE;

pub struct CohereTranscribeModel {
    encoder: Encoder,
    decoder: Session,
    config: CohereTranscribeConfig,
    vocab: Vocab,
}

impl CohereTranscribeModel {
    /// Load any export in this layout from its directory. `provider` is for the
    /// encoder; the decoder always runs on the CPU.
    pub fn load(model_dir: &Path, provider: ExecutionProviderType) -> Result<Self> {
        let config = CohereTranscribeConfig::load(model_dir)?;
        let vocab = Vocab::load(model_dir)?;
        let encoder = Encoder::load(model_dir, &config, provider)?;
        let decoder = cpu_session(&model_dir.join(INT8_DECODER), Some(DECODER_THREADS))?;
        Ok(Self {
            encoder,
            decoder,
            config,
            vocab,
        })
    }

    /// Where the encoder runs. Not always what the settings ask for.
    pub fn encoder_provider(&self) -> ExecutionProviderType {
        self.encoder.provider()
    }

    #[cfg(test)]
    pub fn encoder_pads(&self) -> bool {
        self.encoder.pads()
    }

    /// One short throwaway inference, so the first real clip is not the one that
    /// pays for ONNX Runtime's first-run setup. A failure is harmless.
    pub fn warm_up(&mut self) {
        if let Err(e) = self.transcribe(&tone(WARMUP_SAMPLES), None, false) {
            log::warn!("Cohere Transcribe warm-up inference failed (non-fatal): {e:#}");
        }
    }

    pub fn prompt(&self, language: Option<&str>, clean: bool) -> Result<[i64; PROMPT_LEN]> {
        self.vocab
            .prompt(&self.config.language_slots, language, clean)
    }

    /// Greedy decode: the whole prompt first, then one token per call, feeding
    /// the cache output back in by value (no copy).
    fn decode(&mut self, audio: &EncodedAudio, prompt: &[i64]) -> Result<Vec<i64>> {
        let max_tokens = self.config.max_sequence_length - PROMPT_LEN;
        let empty_cache = [self.config.cache_slots(), 1, 0, self.config.decoder_kv_size];
        let mut cache = Tensor::from_array((empty_cache, Vec::<f32>::new()))?.into_dyn();
        let mut input = prompt.to_vec();
        let mut tokens: Vec<i64> = Vec::new();

        while tokens.len() < max_tokens {
            let mut outputs = self
                .decoder
                .run(ort::inputs![
                    "input_ids" => Tensor::from_array(([1, input.len()], input))?,
                    "encoder_embeddings" => &audio.embeddings,
                    "encoder_mask" => &audio.mask,
                    "decoder_mems" => cache,
                ])
                .context("Cohere Transcribe decoder inference failed")?;

            // Only the last position is returned: [1, 1, vocab].
            let next = argmax(outputs["logits"].try_extract_tensor::<f32>()?.1);
            if next == self.vocab.end_of_text {
                return Ok(tokens);
            }
            tokens.push(next);
            input = vec![next];
            cache = outputs
                .remove("decoder_hidden_states")
                .ok_or_else(|| anyhow!("Missing 'decoder_hidden_states' from the decoder"))?;
        }

        log::warn!("Cohere Transcribe: stopped at {max_tokens} tokens without an end token");
        Ok(tokens)
    }
}

impl ClipEngine for CohereTranscribeModel {
    fn knows_language(&self, code: &str) -> bool {
        self.config.language_slots.contains_key(code)
    }

    fn transcribe(
        &mut self,
        samples: &[f32],
        language: Option<&str>,
        clean: bool,
    ) -> Result<String> {
        let Some(audio) = self.encoder.encode(&fill_digital_silence(samples))? else {
            return Ok(String::new());
        };
        let prompt = self.prompt(language, clean)?;
        let tokens = self.decode(&audio, &prompt)?;
        Ok(self.vocab.decode(&tokens))
    }
}

/// Index of the highest score; the first one on a tie.
pub fn argmax(scores: &[f32]) -> i64 {
    scores
        .iter()
        .enumerate()
        .fold((0, f32::NEG_INFINITY), |best, (i, &score)| {
            if score > best.1 { (i, score) } else { best }
        })
        .0 as i64
}

/// A CPU session, whatever the user's GPU setting says. `threads`: `None` lets
/// ONNX Runtime use all cores.
pub fn cpu_session(path: &Path, threads: Option<usize>) -> Result<Session> {
    anyhow::ensure!(
        path.exists(),
        "Cohere Transcribe model file missing: {}",
        path.display()
    );
    let env = crate::setup::ort_runtime::ort_environment()?;
    let mut builder = Session::builder(&env)
        .map_err(|e| anyhow!("session builder: {e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| anyhow!("optimization level: {e}"))?;
    if let Some(threads) = threads {
        builder = builder
            .with_intra_threads(threads)
            .map_err(|e| anyhow!("intra threads: {e}"))?;
    }
    builder
        .commit_from_file(path)
        .map_err(|e| anyhow!("Failed to load {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argmax_takes_the_first_of_equal_scores() {
        assert_eq!(argmax(&[0.1, 5.0, 5.0, -1.0]), 1);
        assert_eq!(argmax(&[-3.0, -2.0]), 1);
        assert_eq!(argmax(&[]), 0);
    }
}
