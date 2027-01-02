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
//! The encoder (GPU) and the cross-attention projection (CPU) are Core ML
//! models with fixed shapes and run once per clip. The text comes from our own
//! decoder ([`decoder`]), which reads its weights out of the Core ML decoder
//! model on disk. Clips of a long recording are encoded on a second thread
//! while the decoder works, and the decoder advances every clip that is ready
//! in the same step.
//!
//! If our decoder cannot load (a model file it was not written for), the Core
//! ML decoder model runs instead, once per token: each step takes the whole KV
//! cache and returns it with one more slot written, and the returned arrays go
//! straight back in as the next step's inputs. `ECHOPHRASE_COREML_DECODER=1`
//! forces that path, to compare the two. Our decoder was written on an M5 Pro
//! and its speed depends on the chip, so the warm-up times a few steps of both
//! and the Core ML one also takes over where it is faster.
//!
//! Prompt and text share 256 cache slots, so a clip yields at most 251 tokens
//! (the ONNX export allows 506).
//!
//! # Not ported from FluidAudio
//!
//! Overlapping windows and their merge (the app cuts at pauses instead), word
//! timestamps, the window reuse cache and the IOSurface-backed caches.

mod decoder;

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};

use self::decoder::{Audio, Decoder, Stream};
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
/// Shape of each output of the cross-attention projection.
const CROSS_SHAPE: [usize; 4] = [1, 8, AUDIO_FRAMES, 128];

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
/// Outputs of the cross-attention projection, and decoder inputs of the same
/// name: the keys of the four layers, then their values.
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

const DECODER_MODEL: &str = "cohere_decoder_cache_external_v5_int8.mlmodelc";

/// Clips of one recording decoded at the same time. One pass over the
/// weights serves four tokens (`decoder::Quantized`); more only queue.
const MAX_STREAMS: usize = 4;

/// Steps of each decoder the warm-up times.
const TRIAL_STEPS: usize = 16;

/// The loaded engine. `Send` but not `Sync`, like the Core ML models in it.
pub struct CoreMlCohere {
    audio: AudioModels,
    decoder: TextDecoder,
    /// The Core ML decoder model on disk.
    decoder_path: PathBuf,
    vocab: Vocab,
    languages: HashMap<String, i64>,
}

/// From samples to what the decoder's cross attention reads.
struct AudioModels {
    encoder: Model,
    cross_projection: Model,
    frontend: MelFrontend,
}

/// Which decoder writes the text.
enum TextDecoder {
    /// Ours, on the CPU.
    Own(Box<Decoder>),
    /// The Core ML decoder model, on the CPU: the fallback.
    CoreMl(Model),
}

impl CoreMlCohere {
    /// Load the models and the vocabulary from `dir`. Reads nothing else:
    /// the ONNX copy of the model may have been deleted.
    pub fn load(dir: &Path) -> Result<Self> {
        let core_ml_decoder = std::env::var_os("ECHOPHRASE_COREML_DECODER").is_some();
        Self::load_with(dir, !core_ml_decoder)
    }

    /// `own_decoder`: try our decoder first. The Core ML one is loaded when
    /// it is not wanted or cannot load.
    fn load_with(dir: &Path, own_decoder: bool) -> Result<Self> {
        let vocab = load_vocab(&dir.join("vocab.json"))?;
        let languages = LANGUAGES
            .iter()
            .map(|code| Ok((code.to_string(), vocab.id(&format!("<|{code}|>"))?)))
            .collect::<Result<_>>()?;
        let model = |name: &str, units| Model::load(&dir.join(name), units);
        let own = own_decoder
            .then(|| Decoder::load(&dir.join(DECODER_MODEL)))
            .and_then(|loaded| {
                loaded
                    .inspect_err(|error| {
                        log::warn!(
                            "Cohere Transcribe: our decoder cannot load, using the Core ML decoder \
                             (slower): {error:#}"
                        );
                    })
                    .ok()
            });
        let decoder = match own {
            Some(decoder) => TextDecoder::Own(Box::new(decoder)),
            // A step of the Core ML decoder is fastest on the CPU.
            None => TextDecoder::CoreMl(model(DECODER_MODEL, ComputeUnits::Cpu)?),
        };
        Ok(Self {
            audio: AudioModels {
                encoder: model("cohere_encoder_v3.mlmodelc", ComputeUnits::Gpu)?,
                cross_projection: model("cohere_cross_kv.mlmodelc", ComputeUnits::Cpu)?,
                frontend: MelFrontend::new(MEL_BINS),
            },
            decoder,
            decoder_path: dir.join(DECODER_MODEL),
            vocab,
            languages,
        })
    }

    /// Where the decoder runs, for logs.
    pub(super) fn runs_on(&self) -> &'static str {
        match self.decoder {
            TextDecoder::Own(_) => "Core ML encoder on the GPU, our decoder on the CPU",
            TextDecoder::CoreMl(_) => "Core ML (encoder on the GPU, decoder on the CPU)",
        }
    }

    /// One throwaway clip. The GPU compiles the encoder on its first run in
    /// every process, which takes about 2 s. Then the faster decoder is kept.
    pub fn warm_up(&mut self) -> Result<()> {
        self.transcribe(&tone(16_000), None, false)?;
        // Core ML failing its trial is no reason to lose a decoder that works.
        if let Err(error) = self.keep_faster_decoder() {
            log::warn!("Cohere Transcribe: could not compare the decoders: {error:#}");
        }
        Ok(())
    }

    /// Time our decoder against the Core ML one on this Mac, and switch to
    /// the Core ML one if it is faster.
    fn keep_faster_decoder(&mut self) -> Result<()> {
        let TextDecoder::Own(own) = &mut self.decoder else {
            return Ok(());
        };
        let prompt = self.vocab.prompt(&self.languages, None, false)?;
        let Some((cross, frames)) = self.audio.encode(&tone(10 * 16_000))? else {
            return Ok(());
        };
        let model = Model::load(&self.decoder_path, ComputeUnits::Cpu)?;
        let mut state = CoreMlDecoderState::new(frames)?;
        let core_ml = median_step(|step| {
            let logits = state.step(&model, &cross, step, prompt[0])?;
            std::hint::black_box(argmax(&logits));
            Ok(())
        })?;
        let mut streams = [own.start(decoder_audio(&cross, frames)?, &prompt)?];
        let awake = own.awake();
        // No token has the id -1: the stream never ends early.
        let ours = median_step(|_| own.step(&mut streams, -1))?;
        drop(awake);

        let keep = ours <= core_ml;
        log::info!(
            "Cohere Transcribe: a decoder step takes {:.2} ms with ours, {:.2} ms with Core ML: \
             using {}",
            ours.as_secs_f64() * 1e3,
            core_ml.as_secs_f64() * 1e3,
            if keep { "ours" } else { "Core ML" }
        );
        if !keep {
            self.decoder = TextDecoder::CoreMl(model);
        }
        Ok(())
    }

    /// The token ids of each clip, without the end token.
    fn tokens(&mut self, clips: &[&[f32]], prompt: &[i64; PROMPT_LEN]) -> Result<Vec<Vec<i64>>> {
        let end_of_text = self.vocab.end_of_text;
        match &mut self.decoder {
            TextDecoder::CoreMl(model) => clips
                .iter()
                .map(|clip| match self.audio.encode(clip)? {
                    Some((cross, frames)) => {
                        decode_with_core_ml(model, &cross, frames, prompt, end_of_text)
                    }
                    None => Ok(Vec::new()),
                })
                .collect(),
            TextDecoder::Own(decoder) => {
                decode_all(&mut self.audio, decoder, clips, prompt, end_of_text)
            }
        }
    }
}

impl AudioModels {
    /// Run the encoder and the projection on one clip: the eight [`CROSS`]
    /// arrays and the number of encoder frames that hold audio. `None` for a
    /// clip too short to have a frame.
    fn encode(&self, samples: &[f32]) -> Result<Option<(Vec<Array>, usize)>> {
        let (features, valid) = self
            .frontend
            .features(&fill_digital_silence(samples), MEL_FRAMES);
        if valid == 0 {
            return Ok(None);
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
        Ok(Some((cross, audio_frames(valid))))
    }

    /// [`AudioModels::encode`], copied out of Core ML for our decoder.
    fn encode_for_decoder(&self, samples: &[f32]) -> Result<Option<Audio>> {
        match self.encode(samples)? {
            Some((cross, frames)) => decoder_audio(&cross, frames).map(Some),
            None => Ok(None),
        }
    }
}

/// The [`CROSS`] arrays as our decoder reads them.
fn decoder_audio(cross: &[Array], frames: usize) -> Result<Audio> {
    let bits = cross
        .iter()
        .map(|array| {
            let (bits, shape) = array.read_f16_bits()?;
            ensure!(
                shape == CROSS_SHAPE,
                "cross attention array of shape {shape:?}"
            );
            Ok(bits)
        })
        .collect::<Result<Vec<Vec<u16>>>>()?;
    ensure!(bits.len() == CROSS.len(), "{} cross arrays", bits.len());
    let (keys, values) = bits.split_at(CROSS.len() / 2);
    let layers: Vec<(&[u16], &[u16])> = keys
        .iter()
        .zip(values)
        .map(|(keys, values)| (&keys[..], &values[..]))
        .collect();
    Audio::from_f16(&layers, AUDIO_FRAMES, frames)
}

/// Decode `clips` with our decoder. A second thread runs the Core ML models
/// clip after clip; this one advances every clip that is encoded, up to
/// [`MAX_STREAMS`] at a time, in one decoder step.
fn decode_all(
    audio: &mut AudioModels,
    decoder: &mut Decoder,
    clips: &[&[f32]],
    prompt: &[i64; PROMPT_LEN],
    end_of_text: i64,
) -> Result<Vec<Vec<i64>>> {
    let mut tokens = vec![Vec::new(); clips.len()];
    std::thread::scope(|scope| -> Result<()> {
        // One encoded clip may wait: each holds about 15 MB.
        let (sender, encoded) = mpsc::sync_channel::<Result<(usize, Option<Audio>)>>(1);
        // `&mut` because the Core ML models are not `Sync`: the thread gets
        // them for itself until the scope ends.
        let audio = &mut *audio;
        scope.spawn(move || {
            for (clip, samples) in clips.iter().enumerate() {
                // A panic in there becomes this call's error, like any other
                // failure: left alone it would panic the caller's thread when
                // the scope ends.
                let encoded = catch_unwind(AssertUnwindSafe(|| audio.encode_for_decoder(samples)));
                let result = encoded
                    .unwrap_or_else(|_| Err(anyhow!("the encoder thread panicked")))
                    .map(|audio| (clip, audio));
                let failed = result.is_err();
                // A closed channel means the decoder gave up.
                if sender.send(result).is_err() || failed {
                    return;
                }
            }
        });

        // Streams being decoded, and the clip each belongs to.
        let mut streams: Vec<Stream> = Vec::new();
        let mut clip_of: Vec<usize> = Vec::new();
        let mut encoding = true;
        let mut awake = None;
        while encoding || !streams.is_empty() {
            // Take what the encoder has ready; wait for it only when there
            // is nothing to decode (and let the worker threads sleep then).
            while encoding && streams.len() < MAX_STREAMS {
                let next = if streams.is_empty() {
                    awake = None;
                    encoded.recv().map_err(|_| mpsc::TryRecvError::Disconnected)
                } else {
                    encoded.try_recv()
                };
                match next {
                    Ok(result) => {
                        if let (clip, Some(audio)) = result? {
                            streams.push(decoder.start(audio, prompt)?);
                            clip_of.push(clip);
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => encoding = false,
                }
            }
            if streams.is_empty() {
                continue;
            }
            awake.get_or_insert_with(|| decoder.awake());
            decoder.step(&mut streams, end_of_text)?;
            let mut at = 0;
            while at < streams.len() {
                if streams[at].finished() {
                    let stream = streams.swap_remove(at);
                    if stream.cut_short {
                        warn_cut_short(stream.tokens.len());
                    }
                    tokens[clip_of.swap_remove(at)] = stream.tokens;
                } else {
                    at += 1;
                }
            }
        }
        Ok(())
    })?;
    Ok(tokens)
}

/// The median time of [`TRIAL_STEPS`] calls: one slow step (the first, or one
/// the system interrupted) does not decide.
fn median_step(mut step: impl FnMut(usize) -> Result<()>) -> Result<Duration> {
    let mut times = (0..TRIAL_STEPS)
        .map(|index| {
            let started = Instant::now();
            step(index).map(|()| started.elapsed())
        })
        .collect::<Result<Vec<_>>>()?;
    times.sort();
    Ok(times[TRIAL_STEPS / 2])
}

fn warn_cut_short(tokens: usize) {
    log::warn!(
        "Cohere Transcribe (Core ML): stopped at {tokens} tokens without an end token, \
         the end of this chunk may be missing"
    );
}

/// Greedy decode with the Core ML decoder model, one token per step.
fn decode_with_core_ml(
    decoder: &Model,
    cross: &[Array],
    audio_frames: usize,
    prompt: &[i64; PROMPT_LEN],
    end_of_text: i64,
) -> Result<Vec<i64>> {
    let mut state = CoreMlDecoderState::new(audio_frames)?;
    let mut tokens: Vec<i64> = Vec::new();
    let mut last = 0;
    for step in 0..CACHE_SLOTS {
        let token = prompt.get(step).copied().unwrap_or(last);
        let logits = state.step(decoder, cross, step, token)?;
        // Until the whole prompt is in, the scores mean nothing.
        if step + 1 < PROMPT_LEN {
            continue;
        }
        let next = argmax(&logits);
        if next == end_of_text {
            return Ok(tokens);
        }
        tokens.push(next);
        last = next;
    }
    warn_cut_short(tokens.len());
    Ok(tokens)
}

/// The inputs the Core ML decoder carries from step to step.
struct CoreMlDecoderState {
    input_id: Array,
    position_id: Array,
    cross_mask: Array,
    self_mask: Array,
    caches: Vec<Array>,
}

impl CoreMlDecoderState {
    fn new(audio_frames: usize) -> Result<Self> {
        let empty = vec![0u16; CACHE_SHAPE.iter().product()];
        Ok(Self {
            input_id: Array::from_i32(&[1, 1], &[0])?,
            position_id: Array::from_i32(&[1, 1], &[0])?,
            cross_mask: Array::from_f16_bits(
                &[1, 1, 1, AUDIO_FRAMES],
                &mask::<AUDIO_FRAMES>(audio_frames),
            )?,
            self_mask: Array::from_f16_bits(&[1, 1, 1, CACHE_SLOTS], &mask::<CACHE_SLOTS>(0))?,
            caches: CACHES
                .iter()
                .map(|_| Array::from_f16_bits(&CACHE_SHAPE, &empty))
                .collect::<Result<_>>()?,
        })
    }

    /// Feed `token` at position `step` and return the scores of the next one.
    fn step(
        &mut self,
        decoder: &Model,
        cross: &[Array],
        step: usize,
        token: i64,
    ) -> Result<Vec<f32>> {
        self.input_id.write_i32(&[token as i32])?;
        self.position_id.write_i32(&[step as i32])?;
        self.self_mask.set_f16_bits(step, ATTEND)?;
        autorelease_pool(|| {
            let mut inputs: Vec<(&str, &Array)> = vec![
                ("input_id", &self.input_id),
                ("position_id", &self.position_id),
                ("cross_attention_mask", &self.cross_mask),
                ("attention_mask", &self.self_mask),
            ];
            inputs.extend(CROSS.iter().copied().zip(cross));
            inputs.extend(CACHES.iter().map(|(input, _)| *input).zip(&self.caches));
            let outputs = decoder.predict(&inputs)?;
            let caches = CACHES
                .iter()
                .map(|(_, output)| outputs.array(output))
                .collect::<Result<_>>()?;
            let logits = outputs.array("logits")?.read_f32()?.0;
            self.caches = caches;
            Ok(logits)
        })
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
        self.transcribe_all(&[samples], language, clean)?
            .pop()
            .ok_or_else(|| anyhow!("no text for the clip"))
    }

    fn transcribe_all(
        &mut self,
        clips: &[&[f32]],
        language: Option<&str>,
        clean: bool,
    ) -> Result<Vec<String>> {
        let prompt = self.vocab.prompt(&self.languages, language, clean)?;
        let tokens = self.tokens(clips, &prompt)?;
        Ok(tokens.iter().map(|ids| self.vocab.decode(ids)).collect())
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
