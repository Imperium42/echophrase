// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! One model window: audio to log-mel to encoder frames to tokens.
//!
//! Ported from FluidAudio (Apache-2.0,
//! <https://github.com/FluidInference/FluidAudio>): the TDT greedy decode and
//! its pending-token flush from `TdtDecoderV3.swift`, and the length handling
//! and empty-window recovery from `AsrManager+Pipeline.swift`. Translated
//! from Swift to Rust and modified (no language filter, no vocabulary bias,
//! no carried streaming state).
//!
//! The four models, all fixed shape, batch 1:
//!
//! | Model | In | Out |
//! |---|---|---|
//! | Preprocessor | `audio_signal [1,240000]`, `audio_length [1]` | `mel [1,128,1501]`, `mel_length [1]` |
//! | Encoder | `mel`, `mel_length` | `encoder [1,1024,188]`, `encoder_length [1]` |
//! | Decoder | `targets [1,1]`, `target_length [1]`, `h_in`, `c_in` `[2,1,640]` | `decoder [1,640,1]`, `h_out`, `c_out` |
//! | JointDecisionv3 | `encoder_step [1,1024,1]`, `decoder_step [1,640,1]` | `token_id`, `token_prob`, `duration` |
//!
//! TDT in one paragraph: at encoder frame `t` the joint network looks at the
//! frame and at the decoder's summary of the tokens so far, and answers with
//! a token (or blank) AND how many frames to skip. Blank never touches the
//! decoder. A real token is fed to the decoder (an LSTM), which produces the
//! summary for the next question. The joint model here already does the
//! argmax, so there are no logits to handle.

use std::sync::{Arc, Mutex, mpsc};

use anyhow::{Context, Result, anyhow, bail};

use super::EncoderUnits;
use super::chunking::{FRAME_SAMPLES, MODEL_SAMPLES};
use super::merge::Token;
use super::vocab::{VOCAB_SIZE, Vocab};
use crate::transcription::coreml::runtime::{
    Array, ComputeUnits, Model, Outputs, autorelease_pool,
};

/// Blank, and also the start-of-sequence token fed to the decoder first.
const BLANK: i32 = VOCAB_SIZE as i32;
const ENCODER_HIDDEN: usize = 1024;
const DECODER_HIDDEN: usize = 640;
const DECODER_LAYERS: usize = 2;
/// The joint's duration output is an index into `[0, 1, 2, 3, 4]` frames,
/// so the index is the frame count.
const MAX_DURATION: i32 = 4;
/// Tokens accepted on one frame before time is forced forward. Also the
/// number of extra joint calls the flush may make.
const MAX_SYMBOLS_PER_STEP: usize = 10;
const MAX_TOKENS_PER_WINDOW: usize = 150;
const FLUSH_BLANK_LIMIT: usize = 5;
/// Windows decoded at the same time. On an M5 Pro a 60 s clip takes 235 ms
/// with 1, 162 ms with 2, 139 ms with 3 and 138 ms with 4.
const PARALLEL_DECODERS: usize = 3;

/// An empty decode is retried only when the window holds at least 2 s ...
const RECOVERY_MIN_SAMPLES: usize = 32_000;
/// ... that is not silence (about -50 dBFS) ...
const RECOVERY_MIN_RMS: f64 = 0.003;
/// ... and a retry is accepted only with this mean confidence and token count.
const RECOVERY_MIN_CONFIDENCE: f32 = 0.7;
const RECOVERY_MIN_TOKENS: usize = 2;
/// Audio the `trimmed_tail` retry declares absent: 0.2 s.
const TRIMMED_TAIL_SAMPLES: usize = 3_200;

/// How one window is decoded.
#[derive(Clone, Copy, Debug)]
pub(super) struct WindowOptions {
    /// The recording ends with this window.
    pub is_last: bool,
    /// Run the pending-token flush after the main loop. Always for the last
    /// window; for an interior window when it ends in a pause.
    pub flush: bool,
    /// Global encoder frame of this window's frame 0.
    pub frame_offset: usize,
    /// Tokens before this global frame are decoded (they still feed the
    /// decoder) but not emitted.
    pub emit_after_frame: Option<usize>,
}

/// How the model is told where the audio ends inside the padded input. All
/// false is the normal path. The flags are retries for a window that decodes
/// to nothing although it holds speech: Parakeet v3 has input cuts where the
/// joint never beats blank, and the result is on a knife edge with respect to
/// the length inputs.
#[derive(Clone, Copy, Debug, Default)]
struct LengthPolicy {
    /// Tell the encoder the whole padded mel is valid.
    encoder_full: bool,
    /// Tell the preprocessor the whole padded buffer is audio.
    preprocessor_full: bool,
    /// Declare the audio 0.2 s shorter and silence that tail.
    trimmed_tail: bool,
}

/// The retries, in the order they are tried. Trimming costs the last 0.2 s
/// of the window, so it comes last, alone and combined.
const RECOVERY_LADDER: [LengthPolicy; 5] = [
    LengthPolicy {
        encoder_full: true,
        preprocessor_full: false,
        trimmed_tail: false,
    },
    LengthPolicy {
        encoder_full: false,
        preprocessor_full: true,
        trimmed_tail: false,
    },
    LengthPolicy {
        encoder_full: false,
        preprocessor_full: false,
        trimmed_tail: true,
    },
    LengthPolicy {
        encoder_full: true,
        preprocessor_full: false,
        trimmed_tail: true,
    },
    LengthPolicy {
        encoder_full: false,
        preprocessor_full: true,
        trimmed_tail: true,
    },
];

struct Decoded {
    tokens: Vec<Token>,
    /// Tokens decoded but held back by `emit_after_frame`.
    suppressed: usize,
}

/// The decoder's output and LSTM state. These are the decoder's own output
/// arrays, passed straight back in as the next inputs: no copies.
struct DecoderState {
    summary: Array,
    h: Array,
    c: Array,
}

/// One window to decode. `samples` is the real audio (at most 240,000
/// samples); `declared_len` is the length the model is told, which is
/// `samples.len()` or that rounded up to a whole encoder frame.
pub(super) struct WindowJob<'a> {
    pub samples: &'a [f32],
    pub declared_len: usize,
    pub options: WindowOptions,
}

/// The encoder's answer for one window.
struct Encoded {
    /// `frame_count` rows of `ENCODER_HIDDEN` values.
    frames: Vec<f32>,
    frame_count: usize,
    /// Frames the encoder calls valid.
    encoder_len: usize,
    /// Frames the declared audio covers.
    audio_frames: usize,
}

/// The models plus the input arrays that are reused for every call.
pub(super) struct Pipeline {
    encoder: EncoderStage,
    /// Identical copies, so several windows can be decoded at once.
    decoders: Vec<DecoderStage>,
}

/// Audio to encoder frames: the preprocessor and the encoder.
struct EncoderStage {
    preprocessor: Model,
    encoder: Model,
    /// `audio_signal` `[1, 240000]`.
    audio: Array,
    /// `audio_length` `[1]`.
    audio_length: Array,
    /// The padded model input, kept to avoid a 1 MB allocation per window.
    padded: Vec<f32>,
}

/// Encoder frames to tokens: the decoder and the joint.
struct DecoderStage {
    decoder: Model,
    joint: Model,
    /// `encoder_step` `[1, 1024, 1]`.
    encoder_step: Array,
    /// `targets` `[1, 1]`.
    targets: Array,
    /// `target_length` `[1]`, always 1 (the model ignores it).
    target_length: Array,
    /// Zero LSTM state `[2, 1, 640]`, the input of every window's first
    /// decoder call. Never written after creation.
    zero_h: Array,
    zero_c: Array,
}

impl Pipeline {
    pub(super) fn load(model_dir: &std::path::Path, encoder_on: EncoderUnits) -> Result<Self> {
        autorelease_pool(|| {
            Ok(Self {
                encoder: EncoderStage::load(model_dir, encoder_on)?,
                decoders: (0..PARALLEL_DECODERS)
                    .map(|_| DecoderStage::load(model_dir))
                    .collect::<Result<_>>()?,
            })
        })
    }

    /// Decode every window, and return their tokens in the same order.
    ///
    /// Tokens come back with global frames (`frame in window + frame_offset`).
    /// A window that decodes to nothing although it holds non-silent audio is
    /// retried with perturbed length inputs.
    ///
    /// Windows do not depend on each other, so this thread runs the encoder
    /// for one window after another while other threads decode the windows that
    /// are ready. The tokens are the same as one at a time.
    pub(super) fn transcribe_windows(
        &mut self,
        jobs: &[WindowJob],
        vocab: &Vocab,
    ) -> Result<Vec<Vec<Token>>> {
        for job in jobs {
            if job.samples.len() > MODEL_SAMPLES || job.declared_len > MODEL_SAMPLES {
                bail!(
                    "window of {} samples (declared {}) exceeds the model input of {MODEL_SAMPLES}",
                    job.samples.len(),
                    job.declared_len
                );
            }
        }
        let decoded = if let [job] = jobs {
            vec![self.run(job, LengthPolicy::default(), vocab)?]
        } else {
            self.run_overlapped(jobs, vocab)?
        };
        jobs.iter()
            .zip(decoded)
            .enumerate()
            .map(|(index, (job, first))| {
                self.recover_if_blank(job, first, vocab)
                    .with_context(|| format!("window {} of {}", index + 1, jobs.len()))
            })
            .collect()
    }

    /// The first pass over several windows, encoder and decoders overlapped.
    fn run_overlapped(&mut self, jobs: &[WindowJob], vocab: &Vocab) -> Result<Vec<Decoded>> {
        let Self { encoder, decoders } = self;
        // Bounded: a long recording must not queue every window's frames
        // (770 KB each) ahead of the decoders.
        let (sender, receiver) = mpsc::sync_channel::<(usize, Encoded)>(decoders.len());
        // Owned by the decoder threads alone: when they have all stopped on an
        // error the receiver goes too, and the encoder loop below ends.
        let receiver = Arc::new(Mutex::new(receiver));
        let mut results: Vec<Option<Decoded>> = jobs.iter().map(|_| None).collect();

        std::thread::scope(|scope| -> Result<()> {
            let workers: Vec<_> = decoders
                .iter_mut()
                .take(jobs.len())
                .map(|decoder| {
                    let receiver = Arc::clone(&receiver);
                    scope.spawn(move || -> Result<Vec<(usize, Decoded)>> {
                        let mut done = Vec::new();
                        loop {
                            // The lock is held while waiting, not while decoding.
                            let next = receiver
                                .lock()
                                .map_err(|_| anyhow!("a decoder thread panicked"))?
                                .recv();
                            let Ok((index, encoded)) = next else {
                                return Ok(done);
                            };
                            let decoded = autorelease_pool(|| {
                                decoder.greedy_decode(&encoded, &jobs[index].options, vocab)
                            })
                            .with_context(|| format!("window {} of {}", index + 1, jobs.len()))?;
                            done.push((index, decoded));
                        }
                    })
                })
                .collect();
            drop(receiver);

            let mut encoding = Ok(());
            for (index, job) in jobs.iter().enumerate() {
                match autorelease_pool(|| encoder.encode(job, LengthPolicy::default())) {
                    // Fails only when every decoder stopped; their error is
                    // collected below.
                    Ok(encoded) => {
                        if sender.send((index, encoded)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        encoding =
                            Err(error.context(format!("window {} of {}", index + 1, jobs.len())));
                        break;
                    }
                }
            }
            drop(sender);

            for worker in workers {
                let done = worker
                    .join()
                    .map_err(|_| anyhow!("a decoder thread panicked"))??;
                for (index, decoded) in done {
                    results[index] = Some(decoded);
                }
            }
            encoding
        })?;

        results
            .into_iter()
            .map(|decoded| decoded.context("a window was not decoded"))
            .collect()
    }

    /// One window under one policy, on this thread.
    fn run(&mut self, job: &WindowJob, policy: LengthPolicy, vocab: &Vocab) -> Result<Decoded> {
        autorelease_pool(|| {
            let encoded = self.encoder.encode(job, policy)?;
            self.decoders[0].greedy_decode(&encoded, &job.options, vocab)
        })
    }

    /// The tokens of a window's first decode, or of a retry when that came
    /// back empty although the window holds sound.
    fn recover_if_blank(
        &mut self,
        job: &WindowJob,
        first: Decoded,
        vocab: &Vocab,
    ) -> Result<Vec<Token>> {
        let blank = first.tokens.is_empty() && first.suppressed == 0;
        if !blank || !holds_sound(job.samples, job.declared_len) {
            return Ok(first.tokens);
        }
        for policy in RECOVERY_LADDER {
            let retry = self.run(job, policy, vocab)?;
            if is_credible(&retry.tokens) {
                tracing::info!(
                    "Core ML Parakeet: empty decode of {:.1} s recovered with {policy:?} ({} tokens)",
                    job.declared_len as f64 / 16_000.0,
                    retry.tokens.len()
                );
                return Ok(retry.tokens);
            }
        }
        Ok(first.tokens)
    }
}

impl EncoderStage {
    fn load(model_dir: &std::path::Path, encoder_on: EncoderUnits) -> Result<Self> {
        let encoder_units = match encoder_on {
            EncoderUnits::Gpu => ComputeUnits::Gpu,
            EncoderUnits::NeuralEngine => ComputeUnits::NeuralEngine,
        };
        Ok(Self {
            // The preprocessor's operations all map to the CPU anyway.
            preprocessor: Model::load(&model_dir.join("Preprocessor.mlmodelc"), ComputeUnits::Cpu)?,
            encoder: Model::load(&model_dir.join("Encoder.mlmodelc"), encoder_units)?,
            audio: Array::zeros_f32(&[1, MODEL_SAMPLES])?,
            audio_length: Array::from_i32(&[1], &[0])?,
            padded: vec![0.0; MODEL_SAMPLES],
        })
    }

    /// Preprocessor and encoder for one window under one policy.
    fn encode(&mut self, job: &WindowJob, policy: LengthPolicy) -> Result<Encoded> {
        let (samples, declared_len) = (job.samples, job.declared_len);
        // `trimmed_tail`: declare the audio 0.2 s shorter on a frame boundary
        // and silence the trimmed samples too. The declared length alone
        // leaves their mel frames in the input.
        let effective_len = if policy.trimmed_tail {
            let trimmed =
                RECOVERY_MIN_SAMPLES.max(declared_len.saturating_sub(TRIMMED_TAIL_SAMPLES));
            (trimmed / FRAME_SAMPLES * FRAME_SAMPLES).min(declared_len)
        } else {
            declared_len
        };
        let kept = samples.len().min(effective_len);
        self.padded[..kept].copy_from_slice(&samples[..kept]);
        self.padded[kept..].fill(0.0);
        let preprocessor_len = if policy.preprocessor_full {
            MODEL_SAMPLES
        } else {
            effective_len
        };

        self.audio.write_f32(&self.padded)?;
        self.audio_length.write_i32(&[preprocessor_len as i32])?;
        let features = self.preprocessor.predict(&[
            ("audio_signal", &self.audio),
            ("audio_length", &self.audio_length),
        ])?;
        let mel = features.array("mel")?;
        let mel_length = if policy.encoder_full {
            let mel_frames = mel.shape().last().copied().unwrap_or(0);
            Array::from_i32(&[1], &[mel_frames as i32])?
        } else {
            features.array("mel_length")?
        };
        let encoded = self
            .encoder
            .predict(&[("mel", &mel), ("mel_length", &mel_length)])?;

        // `encoder` is [1, hidden, time]. Reorder to one contiguous row per
        // frame, so loading a frame for the joint is a single copy.
        let (values, dims) = encoded.array("encoder")?.read_f32()?;
        let frame_count = match dims[..] {
            [1, ENCODER_HIDDEN, frames] if frames > 0 => frames,
            _ => bail!("unexpected encoder output shape {dims:?}"),
        };
        let mut frames = vec![0f32; values.len()];
        for (h, row) in values.chunks_exact(frame_count).enumerate() {
            for (t, &value) in row.iter().enumerate() {
                frames[t * ENCODER_HIDDEN + h] = value;
            }
        }
        let encoder_len = encoded.scalar_i32("encoder_length")?.max(0) as usize;
        let audio_frames = effective_len.div_ceil(FRAME_SAMPLES);

        Ok(Encoded {
            frames,
            frame_count,
            encoder_len,
            audio_frames,
        })
    }
}

impl DecoderStage {
    fn load(model_dir: &std::path::Path) -> Result<Self> {
        // Placement follows FluidAudio: these are tiny models called ~100
        // times per window, where the GPU does not help.
        let model = |name: &str| Model::load(&model_dir.join(name), ComputeUnits::NeuralEngine);
        Ok(Self {
            decoder: model("Decoder.mlmodelc")?,
            joint: model("JointDecisionv3.mlmodelc")?,
            encoder_step: Array::zeros_f32(&[1, ENCODER_HIDDEN, 1])?,
            targets: Array::from_i32(&[1, 1], &[BLANK])?,
            target_length: Array::from_i32(&[1], &[1])?,
            zero_h: Array::zeros_f32(&[DECODER_LAYERS, 1, DECODER_HIDDEN])?,
            zero_c: Array::zeros_f32(&[DECODER_LAYERS, 1, DECODER_HIDDEN])?,
        })
    }

    /// Feed one token to the decoder. Runs once per accepted token, plus once
    /// with blank to start a window.
    fn decoder_step(&self, token: i32, h: &Array, c: &Array) -> Result<DecoderState> {
        self.targets.write_i32(&[token])?;
        let out = self.decoder.predict(&[
            ("targets", &self.targets),
            ("target_length", &self.target_length),
            ("h_in", h),
            ("c_in", c),
        ])?;
        Ok(DecoderState {
            summary: out.array("decoder")?,
            h: out.array("h_out")?,
            c: out.array("c_out")?,
        })
    }

    /// Ask the joint about one encoder frame: (outputs, token or blank,
    /// frames to advance).
    fn joint_step(&self, frame: &[f32], summary: &Array) -> Result<(Outputs<'_>, i32, usize)> {
        self.encoder_step.write_f32(frame)?;
        let out = self.joint.predict(&[
            ("encoder_step", &self.encoder_step),
            ("decoder_step", summary),
        ])?;
        let token = out.scalar_i32("token_id")?;
        let duration = out.scalar_i32("duration")?;
        if !(0..=BLANK).contains(&token) || !(0..=MAX_DURATION).contains(&duration) {
            bail!("joint model returned token {token}, duration bin {duration}");
        }
        Ok((out, token, duration as usize))
    }

    /// TDT greedy decode of one window's encoder frames, from a fresh decoder
    /// state. `&mut`: the input arrays are this stage's own.
    fn greedy_decode(
        &mut self,
        encoded: &Encoded,
        options: &WindowOptions,
        vocab: &Vocab,
    ) -> Result<Decoded> {
        let Encoded {
            ref frames,
            frame_count,
            encoder_len,
            audio_frames,
        } = *encoded;
        let mut decoded = Decoded {
            tokens: Vec::new(),
            suppressed: 0,
        };
        // Frames that hold real audio. The decoder stops there and never
        // reads the padding.
        let effective_len = encoder_len.min(audio_frames).min(frame_count);
        if encoder_len <= 1 || effective_len == 0 {
            return Ok(decoded);
        }
        let last_frame = effective_len - 1;
        let frame = |t: usize| &frames[t * ENCODER_HIDDEN..(t + 1) * ENCODER_HIDDEN];
        let emits = |global_frame: usize| {
            options
                .emit_after_frame
                .is_none_or(|first| global_frame >= first)
        };
        let probability = |out: &Outputs| -> Result<f32> {
            let prob = out.scalar_f32("token_prob")?;
            Ok(if prob.is_finite() {
                prob.clamp(0.0, 1.0)
            } else {
                0.0
            })
        };

        // Every window starts from zero state, primed with the start token.
        let mut state = self.decoder_step(BLANK, &self.zero_h, &self.zero_c)?;

        // `t` may run past the end; only the index used to read a frame is
        // clamped.
        let mut t = 0usize;
        let mut active = true;
        let mut last_emit_frame: Option<usize> = None;
        let mut emits_on_frame = 0usize;
        let mut accepted = 0usize;

        while active {
            // One pool per iteration: each prediction autoreleases its
            // outputs, and a window makes about a hundred of them.
            autorelease_pool(|| -> Result<()> {
                // `state.summary` is always the decoder's answer for the last
                // accepted token: blanks never update the decoder.
                let (mut out, mut token, mut duration) =
                    self.joint_step(frame(t.min(last_frame)), &state.summary)?;
                let mut is_blank = token == BLANK;

                // A second zero-duration token on the same frame would pin it.
                if !is_blank && duration == 0 && last_emit_frame == Some(t) && emits_on_frame >= 1 {
                    duration = 1;
                }
                if is_blank && duration == 0 {
                    duration = 1;
                }

                // The token's time is the frame the joint was asked about,
                // not `t` after the advance.
                let mut decided_at = t;
                t += duration;
                active = t < effective_len;

                // Skip blanks without touching the decoder.
                while active && is_blank {
                    decided_at = t;
                    (out, token, duration) =
                        self.joint_step(frame(t.min(last_frame)), &state.summary)?;
                    is_blank = token == BLANK;
                    if is_blank && duration == 0 {
                        duration = 1;
                    }
                    t += duration;
                    active = t < effective_len;
                }

                // A token whose duration runs past the end: the recording's
                // last window takes it, as the ONNX engine does. An interior
                // window leaves it to the flush below and the next window.
                let at_recording_end = options.is_last && decided_at < effective_len;
                if (active || at_recording_end) && !is_blank {
                    accepted += 1;
                    if accepted > MAX_TOKENS_PER_WINDOW {
                        active = false;
                        return Ok(());
                    }
                    let global_frame = decided_at + options.frame_offset;
                    if emits(global_frame) {
                        decoded.tokens.push(Token {
                            id: token as u32,
                            frame: global_frame,
                            prob: probability(&out)?,
                            duration: duration as u8,
                        });
                    } else {
                        decoded.suppressed += 1;
                    }
                    // Suppressed tokens still feed the decoder.
                    state = self.decoder_step(token, &state.h, &state.c)?;

                    if last_emit_frame == Some(decided_at) {
                        emits_on_frame += 1;
                    } else {
                        last_emit_frame = Some(decided_at);
                        emits_on_frame = 1;
                    }
                    if emits_on_frame >= MAX_SYMBOLS_PER_STEP {
                        t = (t + 1).min(last_frame);
                        emits_on_frame = 0;
                        last_emit_frame = None;
                    }
                }
                active = active && t < effective_len;
                Ok(())
            })?;
        }

        if !options.flush {
            return Ok(decoded);
        }

        // Pending-token flush: ask the joint a few more times around the last
        // frames, to recover a mark it held back (see `flush_accepts`).
        let readable = encoder_len.min(frame_count);
        let mut steps = 0usize;
        let mut blanks = 0usize;
        let mut final_t = t;
        let mut stop = false;
        while !stop && steps < MAX_SYMBOLS_PER_STEP && blanks < FLUSH_BLANK_LIMIT {
            autorelease_pool(|| -> Result<()> {
                let candidates = [
                    final_t.min(readable - 1),
                    last_frame.min(readable - 1),
                    effective_len.saturating_sub(2).min(readable - 1),
                ];
                let (out, token, duration) =
                    self.joint_step(frame(candidates[steps % 3]), &state.summary)?;
                if token == BLANK {
                    blanks += 1;
                } else {
                    let id = token as u32;
                    if !flush_accepts(
                        options.is_last,
                        vocab.is_punctuation(id),
                        vocab.starts_word(id),
                    ) {
                        stop = true;
                        return Ok(());
                    }
                    blanks = 0;
                    let global_frame = final_t.min(last_frame) + options.frame_offset;
                    if emits(global_frame) {
                        decoded.tokens.push(Token {
                            id,
                            frame: global_frame,
                            prob: probability(&out)?,
                            duration: duration as u8,
                        });
                    } else {
                        decoded.suppressed += 1;
                    }
                    state = self.decoder_step(token, &state.h, &state.c)?;
                }
                final_t = (final_t + duration.max(1)).min(effective_len);
                steps += 1;
                Ok(())
            })?;
        }
        Ok(decoded)
    }
}

/// Whether the flush may keep a token. It asks about frames that were already
/// decoded, so any new word it gets is a guess at what would have come next.
/// At the end of the recording only a mark is kept: accepting more made up
/// words when a recording stopped mid-sentence ("The doctor" became "The
/// doctors were a very"). An interior window may also finish the word in
/// progress; the next window decodes the same audio.
fn flush_accepts(is_last: bool, is_punctuation: bool, starts_word: bool) -> bool {
    is_punctuation || (!is_last && !starts_word)
}

/// Whether an empty decode deserves a retry: at least 2 s, and not silence.
fn holds_sound(samples: &[f32], declared_len: usize) -> bool {
    if declared_len < RECOVERY_MIN_SAMPLES {
        return false;
    }
    let energy: f64 = samples
        .iter()
        .take(declared_len)
        .map(|&s| f64::from(s) * f64::from(s))
        .sum();
    (energy / declared_len as f64).sqrt() >= RECOVERY_MIN_RMS
}

/// Whether a retry's tokens may replace an empty decode. The energy gate
/// lets music and noise through, and what the perturbed inputs coax out of
/// those must not be accepted blindly.
fn is_credible(tokens: &[Token]) -> bool {
    if tokens.len() < RECOVERY_MIN_TOKENS {
        return false;
    }
    let mean = tokens.iter().map(|t| t.prob).sum::<f32>() / tokens.len() as f32;
    mean >= RECOVERY_MIN_CONFIDENCE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(prob: f32) -> Token {
        Token {
            id: 1,
            frame: 0,
            prob,
            duration: 1,
        }
    }

    #[test]
    fn recovery_is_for_non_silent_windows_of_two_seconds() {
        assert!(holds_sound(&vec![0.01; 32_000], 32_000));
        assert!(!holds_sound(&vec![0.01; 31_999], 31_999), "under 2 s");
        assert!(!holds_sound(&vec![0.001; 32_000], 32_000), "silence");
        // Padding counts as audio when it is declared.
        assert!(!holds_sound(&vec![0.01; 2_000], 32_000));
    }

    #[test]
    fn the_flush_never_adds_words_at_the_end_of_the_recording() {
        let (mark, word_start) = (true, true);
        assert!(flush_accepts(true, mark, false));
        assert!(!flush_accepts(true, !mark, word_start));
        assert!(!flush_accepts(true, !mark, !word_start));
        // An interior window may finish its word, not start another.
        assert!(flush_accepts(false, mark, false));
        assert!(flush_accepts(false, !mark, !word_start));
        assert!(!flush_accepts(false, !mark, word_start));
    }

    #[test]
    fn a_retry_needs_two_confident_tokens() {
        assert!(is_credible(&[token(0.9), token(0.6)]));
        assert!(!is_credible(&[token(0.99)]), "one token is not enough");
        assert!(!is_credible(&[token(0.5), token(0.8)]), "mean under 0.7");
    }
}
