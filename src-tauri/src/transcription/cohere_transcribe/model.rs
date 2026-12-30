// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! ONNX inference: mel -> encoder -> greedy KV-cache decode.

use anyhow::{Context, Result, anyhow};
use ndarray::{Array1, Array3};
use ort::session::{
    HasSelectedOutputs, OutputSelector, RunOptions, Session, builder::GraphOptimizationLevel,
};
use ort::value::{DynValue, Tensor};
use std::path::Path;

use super::SAMPLE_RATE;
use super::config::CohereTranscribeConfig;
use super::mel::MelFrontend;
use super::vocab::{PROMPT_LEN, Vocab};

/// The encoder for the CPU, on every platform.
const INT8_ENCODER: &str = "encoder-model.int8.onnx";
/// The decoder, always on the CPU: it runs once per token, and on DirectML each
/// call cost about 7 times as much (measured with another export; this one does
/// not even load there, see KNOWN_ISSUES.md).
const INT8_DECODER: &str = "decoder-model.int8.onnx";
/// 4 threads took ~20% off a long clip compared with 2 (RTX 5080 desktop).
const DECODER_THREADS: usize = 4;

/// Length of the warm-up clip (1 s).
const WARMUP_SAMPLES: usize = SAMPLE_RATE;

pub struct CohereTranscribeModel {
    encoder: Session,
    decoder: Session,
    /// The two encoder outputs we read. The other two (timestamps) are large.
    encoder_outputs: RunOptions<HasSelectedOutputs>,
    frontend: MelFrontend,
    config: CohereTranscribeConfig,
    vocab: Vocab,
}

/// Encoder output cut to the valid frames, as decoder inputs.
struct EncodedAudio {
    embeddings: DynValue,
    mask: DynValue,
}

impl CohereTranscribeModel {
    /// Load any export in this layout from its directory.
    pub fn load(model_dir: &Path) -> Result<Self> {
        let config = CohereTranscribeConfig::load(model_dir)?;
        let vocab = Vocab::load(model_dir)?;
        let encoder = cpu_session(&model_dir.join(INT8_ENCODER), None)?;
        let decoder = cpu_session(&model_dir.join(INT8_DECODER), Some(DECODER_THREADS))?;

        Ok(Self {
            encoder,
            decoder,
            encoder_outputs: RunOptions::new()?.with_outputs(
                OutputSelector::no_default()
                    .with("encoder_embeddings")
                    .with("encoder_mask"),
            ),
            frontend: MelFrontend::new(config.features_size),
            config,
            vocab,
        })
    }

    /// One short throwaway inference, so the first real clip is not the one that
    /// pays for ONNX Runtime's first-run setup. A failure is harmless.
    pub fn warm_up(&mut self) {
        if let Err(e) = self.transcribe(&tone(WARMUP_SAMPLES), None, false) {
            log::warn!("Cohere Transcribe warm-up inference failed (non-fatal): {e:#}");
        }
    }

    /// Whether the model has a language token for this ISO 639-1 code.
    pub fn knows_language(&self, code: &str) -> bool {
        self.config.language_slots.contains_key(code)
    }

    /// Transcribe one clip of at most 35 s. Empty when the model hears no speech.
    pub fn transcribe(
        &mut self,
        samples: &[f32],
        language: Option<&str>,
        clean: bool,
    ) -> Result<String> {
        let (features, valid_frames) = self.frontend.features(samples, 0);
        // Less than one encoder frame (80 ms): nothing to hear.
        if valid_frames < self.config.subsampling_factor {
            return Ok(String::new());
        }
        let prompt = self.vocab.prompt(&self.config, language, clean)?;
        let audio = self.encode(features, valid_frames)?;
        let tokens = self.decode(&audio, &prompt)?;
        Ok(self.vocab.decode(&tokens))
    }

    fn encode(&mut self, features: Array3<f32>, valid_frames: usize) -> Result<EncodedAudio> {
        let length = Array1::from_elem(1, valid_frames as i64);
        let outputs = self
            .encoder
            .run_with_options(
                ort::inputs![
                    "audio_signal" => Tensor::from_array(features)?,
                    "length" => Tensor::from_array(length)?,
                ],
                &self.encoder_outputs,
            )
            .context("Cohere Transcribe encoder inference failed")?;

        let (_, mask) = outputs["encoder_mask"].try_extract_tensor::<i64>()?;
        let (shape, embeddings) = outputs["encoder_embeddings"].try_extract_tensor::<f32>()?;
        anyhow::ensure!(
            shape.len() == 3 && shape[0] == 1 && shape[1] as usize == mask.len(),
            "unexpected encoder output shape {shape:?}"
        );

        // The decoder re-reads the whole tensor for every token, so padded
        // frames would be paid for again and again.
        let valid = mask.iter().filter(|&&m| m != 0).count();
        let width = shape[2] as usize;
        let embeddings = embeddings[..valid * width].to_vec();
        Ok(EncodedAudio {
            embeddings: Tensor::from_array(([1, valid, width], embeddings))?.into_dyn(),
            mask: Tensor::from_array(([1, valid], vec![1i64; valid]))?.into_dyn(),
        })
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

/// A quiet 220 Hz tone.
fn tone(samples: usize) -> Vec<f32> {
    (0..samples)
        .map(|i| 0.1 * (i as f32 / SAMPLE_RATE as f32 * 220.0 * std::f32::consts::TAU).sin())
        .collect()
}

/// Index of the highest score; the first one on a tie.
fn argmax(scores: &[f32]) -> i64 {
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
fn cpu_session(path: &Path, threads: Option<usize>) -> Result<Session> {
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
