// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Cohere Transcribe 2 Nano through Apple Core ML (macOS only).
//!
//! The same model as `cohere_transcribe` in another format. That module owns
//! everything the two share: mel features, vocabulary and prompt, the noise in
//! digital silence, chunking of long audio and the settings. This one is the
//! inference only, for one clip of at most 35 s.
//!
//! # Attribution
//!
//! The decode loop (masks, cache slots, stop rule) follows FluidAudio,
//! <https://github.com/FluidInference/FluidAudio>, Copyright Fluid Inference,
//! licensed under the Apache License, Version 2.0, translated from Swift to
//! Rust and modified. The model files are FluidInference's Core ML conversion
//! of Cohere's `cohere-transcribe-2.0-nano` (Apache-2.0).
//!
//! # How it works
//!
//! Three models with fixed shapes: the encoder (GPU) and the cross-attention
//! projection (CPU) run once per clip, the decoder (CPU) once per token,
//! prompt tokens included. The decoder keeps no state: each step takes the
//! whole KV cache and returns it with one more slot written, and the returned
//! arrays go straight back in as the next step's inputs.
//!
//! Prompt and text share 256 cache slots, so a clip yields at most 251 tokens
//! (the ONNX export allows 506).
//!
//! # Not ported from FluidAudio
//!
//! Overlapping windows and their merge (the app cuts at pauses instead), word
//! timestamps, the window reuse cache and the IOSurface-backed caches.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::transcription::cohere_transcribe::{
    ClipEngine, argmax, dither::fill_digital_silence, mel::MelFrontend, tone, vocab::PROMPT_LEN,
    vocab::Vocab,
};
use crate::transcription::coreml::runtime::{Array, ComputeUnits, Model, autorelease_pool};

/// The languages the model was trained on, as in the ONNX export's
/// `config.json`. The vocabulary cannot say: it has a token for about 180.
const LANGUAGES: [&str; 14] = [
    "ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh",
];

const MEL_BINS: usize = 128;
/// Feature frames the encoder takes (35 s).
const MEL_FRAMES: usize = 3500;
/// Encoder frames for `MEL_FRAMES`.
const AUDIO_FRAMES: usize = 438;
/// Cache slots, shared by the prompt and the text.
const CACHE_SLOTS: usize = 256;
const CACHE_SHAPE: [usize; 4] = [1, 4, CACHE_SLOTS, 128];

/// Float16 bits of 0 (attend) and -1e4 (ignore).
const ATTEND: u16 = 0x0000;
const IGNORE: u16 = 0xF0E2;

/// Cache inputs of the decoder and the outputs that replace them.
const CACHES: [(&str, &str); 8] = [
    ("k_cache_0", "k_cache_0_out"),
    ("k_cache_1", "k_cache_1_out"),
    ("k_cache_2", "k_cache_2_out"),
    ("k_cache_3", "k_cache_3_out"),
    ("v_cache_0", "v_cache_0_out"),
    ("v_cache_1", "v_cache_1_out"),
    ("v_cache_2", "v_cache_2_out"),
    ("v_cache_3", "v_cache_3_out"),
];
/// Outputs of the cross-attention projection, and decoder inputs of the same name.
const CROSS: [&str; 8] = [
    "cross_k_0",
    "cross_k_1",
    "cross_k_2",
    "cross_k_3",
    "cross_v_0",
    "cross_v_1",
    "cross_v_2",
    "cross_v_3",
];

/// The loaded engine. `Send` but not `Sync`, like the Core ML models in it.
pub struct CoreMlCohere {
    encoder: Model,
    cross_projection: Model,
    decoder: Model,
    frontend: MelFrontend,
    vocab: Vocab,
    languages: HashMap<String, i64>,
}

impl CoreMlCohere {
    /// Load the three models and the vocabulary from `dir`. Reads nothing else:
    /// the ONNX copy of the model may have been deleted.
    pub fn load(dir: &Path) -> Result<Self> {
        let vocab = load_vocab(&dir.join("vocab.json"))?;
        let languages = LANGUAGES
            .iter()
            .map(|code| Ok((code.to_string(), vocab.id(&format!("<|{code}|>"))?)))
            .collect::<Result<_>>()?;
        // The decoder runs once per token and is fastest on the CPU.
        let model = |name: &str, units| Model::load(&dir.join(name), units);
        Ok(Self {
            encoder: model("cohere_encoder_v3.mlmodelc", ComputeUnits::Gpu)?,
            cross_projection: model("cohere_cross_kv.mlmodelc", ComputeUnits::Cpu)?,
            decoder: model(
                "cohere_decoder_cache_external_v5_int8.mlmodelc",
                ComputeUnits::Cpu,
            )?,
            frontend: MelFrontend::new(MEL_BINS),
            vocab,
            languages,
        })
    }

    /// One throwaway clip. The GPU compiles the encoder on its first run in
    /// every process, which takes about 2 s.
    pub fn warm_up(&mut self) -> Result<()> {
        self.transcribe(&tone(16_000), None, false).map(drop)
    }

    /// The token ids of one clip, without the end token.
    fn tokens(&self, samples: &[f32], prompt: &[i64; PROMPT_LEN]) -> Result<Vec<i64>> {
        let (features, valid) = self
            .frontend
            .features(&fill_digital_silence(samples), MEL_FRAMES);
        if valid == 0 {
            return Ok(Vec::new());
        }
        ensure!(
            valid <= MEL_FRAMES,
            "clip of {valid} frames, the model takes {MEL_FRAMES}"
        );
        // A full 35 s clip comes with one extra, always empty, frame.
        let features: Vec<f32> = features
            .slice(ndarray::s![0, .., ..MEL_FRAMES])
            .iter()
            .copied()
            .collect();
        let input_features = Array::zeros_f32(&[1, MEL_BINS, MEL_FRAMES])?;
        input_features.write_f32(&features)?;
        let feature_length = Array::from_i32(&[1], &[valid as i32])?;

        let hidden = autorelease_pool(|| {
            self.encoder
                .predict(&[
                    ("input_features", &input_features),
                    ("feature_length", &feature_length),
                ])?
                .array("hidden_states")
        })?;
        let cross = autorelease_pool(|| -> Result<Vec<Array>> {
            let outputs = self
                .cross_projection
                .predict(&[("encoder_hidden_states", &hidden)])?;
            CROSS.iter().map(|name| outputs.array(name)).collect()
        })?;
        self.decode(&cross, audio_frames(valid), prompt)
    }

    /// Greedy decode, one token per step.
    fn decode(
        &self,
        cross: &[Array],
        audio_frames: usize,
        prompt: &[i64; PROMPT_LEN],
    ) -> Result<Vec<i64>> {
        let input_id = Array::from_i32(&[1, 1], &[0])?;
        let position_id = Array::from_i32(&[1, 1], &[0])?;
        let cross_mask = Array::from_f16_bits(
            &[1, 1, 1, AUDIO_FRAMES],
            &mask::<AUDIO_FRAMES>(audio_frames),
        )?;
        let self_mask = Array::from_f16_bits(&[1, 1, 1, CACHE_SLOTS], &mask::<CACHE_SLOTS>(0))?;
        let empty = vec![0u16; CACHE_SHAPE.iter().product()];
        let mut caches: Vec<Array> = CACHES
            .iter()
            .map(|_| Array::from_f16_bits(&CACHE_SHAPE, &empty))
            .collect::<Result<_>>()?;

        let mut tokens: Vec<i64> = Vec::new();
        let mut last = 0;
        for step in 0..CACHE_SLOTS {
            let token = prompt.get(step).copied().unwrap_or(last);
            input_id.write_i32(&[token as i32])?;
            position_id.write_i32(&[step as i32])?;
            self_mask.set_f16_bits(step, ATTEND)?;

            let next = autorelease_pool(|| -> Result<Option<i64>> {
                let mut inputs: Vec<(&str, &Array)> = vec![
                    ("input_id", &input_id),
                    ("position_id", &position_id),
                    ("cross_attention_mask", &cross_mask),
                    ("attention_mask", &self_mask),
                ];
                inputs.extend(CROSS.iter().copied().zip(cross));
                inputs.extend(CACHES.iter().map(|(input, _)| *input).zip(&caches));
                let outputs = self.decoder.predict(&inputs)?;
                caches = CACHES
                    .iter()
                    .map(|(_, output)| outputs.array(output))
                    .collect::<Result<_>>()?;
                // Until the whole prompt is in, the scores mean nothing.
                if step + 1 < PROMPT_LEN {
                    return Ok(None);
                }
                Ok(Some(argmax(&outputs.array("logits")?.read_f32()?.0)))
            })?;

            match next {
                None => {}
                Some(id) if id == self.vocab.end_of_text => return Ok(tokens),
                Some(id) => {
                    tokens.push(id);
                    last = id;
                }
            }
        }
        log::warn!(
            "Cohere Transcribe (Core ML): stopped at {} tokens without an end token, \
             the end of this chunk may be missing",
            tokens.len()
        );
        Ok(tokens)
    }
}

impl ClipEngine for CoreMlCohere {
    fn knows_language(&self, code: &str) -> bool {
        self.languages.contains_key(code)
    }

    fn transcribe(
        &mut self,
        samples: &[f32],
        language: Option<&str>,
        clean: bool,
    ) -> Result<String> {
        let prompt = self.vocab.prompt(&self.languages, language, clean)?;
        Ok(self.vocab.decode(&self.tokens(samples, &prompt)?))
    }
}

/// Encoder frames that hold audio, for `feature_frames` valid feature frames:
/// three convolutions, each halving the length.
fn audio_frames(feature_frames: usize) -> usize {
    (0..3)
        .fold(feature_frames.max(1), |frames, _| (frames - 1) / 2 + 1)
        .min(AUDIO_FRAMES)
}

/// An attention mask that lets the first `open` of `N` positions through.
fn mask<const N: usize>(open: usize) -> [u16; N] {
    std::array::from_fn(|at| if at < open { ATTEND } else { IGNORE })
}

fn load_vocab(path: &Path) -> Result<Vocab> {
    let json = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    parse_vocab(&json).with_context(|| format!("parse {}", path.display()))
}

/// `{"<id>": "<piece>"}`.
fn parse_vocab(json: &str) -> Result<Vocab> {
    let pieces: HashMap<String, String> = serde_json::from_str(json)?;
    let ids = pieces
        .into_iter()
        .map(|(id, piece)| {
            let id: u32 = id.parse().with_context(|| format!("bad id {id:?}"))?;
            Ok((piece, i64::from(id)))
        })
        .collect::<Result<_>>()?;
    Vocab::from_ids(ids)
}

#[cfg(test)]
mod tests;
