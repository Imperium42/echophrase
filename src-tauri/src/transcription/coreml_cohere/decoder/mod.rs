// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Our own decoder for Cohere Transcribe 2 Nano, on the CPU.
//!
//! It computes what the Core ML decoder model computes, from the same weight
//! file, several times faster. The Core ML model stays as the fallback.
//!
//! # Why the CPU, and why it is fast
//!
//! One decoder step multiplies one vector by every weight matrix once: 72 MB
//! of weights for 75 million multiplications. That is little arithmetic, so a
//! step costs what it costs to read the weights from memory, and no device
//! reads them faster than the memory bus delivers them. Measured on an M5 Pro
//! (2027-01-02), for the matrix passes of one step alone: 0.42 ms on five CPU
//! threads, against 0.72 ms as Metal compute kernels (which also pay to
//! submit work to the GPU every step). A whole step of this decoder takes
//! 0.6 ms; the Core ML model takes 1.5 ms. So:
//!
//! - **The weights stay as stored**: signed bytes with one scale per row.
//!   Nothing is expanded to floats, so a step reads 72 MB, not 288.
//! - **Activations become 16-bit integers** ([`Quantized`]), split in two
//!   bytes, and a row is two 8-bit dot products (`kernel::dots`, one
//!   instruction per 16 weights, four rows at a time). The sums are exact, so
//!   the result is the same on every Mac, at every thread count and in every
//!   batch.
//! - **A few threads spin** for the length of a decode (`kernel::Pool`), so
//!   the forty short loops of a step cost no thread wake-ups.
//! - **Several tokens share one pass over the weights**: the six prompt
//!   tokens, and one token for each clip of a long recording
//!   ([`Decoder::step`] takes every stream that is ready). Reading a row is
//!   the cost; using it four times is nearly free.
//! - **Attention looks at what exists**: the real audio frames and the tokens
//!   so far, where the Core ML model always reads 438 frames and 256 slots.
//!   The audio side stays in Float16 as the encoder produced it: half the
//!   memory to read per step, and nothing to convert per clip.
//!
//! # The model
//!
//! As the Core ML program has it (`model.mil`; `weights` pins its SHA-256):
//! four layers of width 1024, each self attention (8 query heads of 128 over
//! 4 key/value heads, rotary positions), cross attention over the audio
//! (8 heads) and a gated feed-forward (`silu(gate) * up`, then down), each
//! behind an RMS norm and added back. Queries and keys are RMS-normed per
//! head. The output head is the embedding matrix.
//!
//! The numbers differ slightly from Core ML's, which computes in Float16:
//! `tests::logits_match_the_core_ml_decoder` measures by how much.

mod kernel;
mod weights;

use std::path::Path;

use anyhow::{Result, bail, ensure};

pub(in crate::transcription) use self::kernel::Awake;
use self::kernel::Pool;
use self::weights::{HEAD, HEADS, KV_HEADS, LAYERS, Matrix, POSITIONS, VOCAB, WIDTH, Weights};

/// Tokens one [`Decoder::step`] processes at most; more wait for the next.
const MAX_SLOTS: usize = 16;
/// Matrix rows per unit of parallel work: four units per thread, so a slow
/// thread holds the others up little, and each unit long enough for the
/// memory prefetcher to follow (32-row units measured 25% slower).
fn grain(pool: &Pool, rows: usize) -> usize {
    (rows / (4 * pool.threads())).max(16).next_multiple_of(4)
}

// Constants of the Core ML program, which computes in Float16: these are the
// Float16 values it holds, not the round numbers they stand for. Written as
// exact fractions.
/// Added to the largest magnitude before a norm divides by it (about 1e-4).
const NORM_FLOOR: f32 = 839.0 / 8_388_608.0;
/// Added to the sum of squares in a norm (about 1e-3).
const NORM_EPSILON: f32 = 1049.0 / 1_048_576.0 + 1e-12;
/// Square root of the head width, for the per-head norms (about 11.3137).
const HEAD_GAIN: f32 = 11.3125;
/// Its inverse, the attention temperature (about 0.0884).
const ATTENTION_SCALE: f32 = 181.0 / 2048.0;

/// Most audio frames or positions one attention looks at.
const MAX_ATTENDED: usize = 512;

/// The decoder: weights and worker threads.
pub(in crate::transcription) struct Decoder {
    weights: Weights,
    pool: Pool,
    scratch: Scratch,
    /// Added to every step, to play a Mac this decoder is slow on.
    #[cfg(test)]
    delay: std::time::Duration,
}

/// What the cross attention reads of one clip: per layer, the keys and values
/// of the real audio frames, `[HEADS][frames][HEAD]`, as the Float16 bits the
/// Core ML projection returns (`kernel::Stored` reads them in place).
pub(in crate::transcription) struct Audio {
    frames: usize,
    keys: Vec<Vec<u16>>,
    values: Vec<Vec<u16>>,
}

impl Audio {
    /// From the Core ML projection's outputs: per layer the keys and the
    /// values as Float16 bits, `[HEADS][stored_frames][HEAD]`, of which the
    /// first `frames` of each head hold audio.
    pub(in crate::transcription) fn from_f16(
        layers: &[(&[u16], &[u16])],
        stored_frames: usize,
        frames: usize,
    ) -> Result<Self> {
        ensure!(layers.len() == LAYERS, "{} cross layers", layers.len());
        ensure!(
            (1..=stored_frames.min(MAX_ATTENDED)).contains(&frames),
            "{frames} audio frames of {stored_frames}"
        );
        let real = |bits: &[u16]| -> Result<Vec<u16>> {
            ensure!(
                bits.len() == HEADS * stored_frames * HEAD,
                "cross attention array of {} values",
                bits.len()
            );
            let mut real = Vec::with_capacity(HEADS * frames * HEAD);
            for head in bits.chunks_exact(stored_frames * HEAD) {
                real.extend_from_slice(&head[..frames * HEAD]);
            }
            // Float16 infinities and NaNs have every exponent bit set.
            // Counted without stopping early, which keeps the loop a vector
            // one.
            let bad = real.iter().filter(|&&bits| bits & 0x7C00 == 0x7C00).count();
            ensure!(
                bad == 0,
                "the encoder returned {bad} values that are not numbers"
            );
            Ok(real)
        };
        let mut audio = Self {
            frames,
            keys: Vec::with_capacity(LAYERS),
            values: Vec::with_capacity(LAYERS),
        };
        for (keys, values) in layers {
            audio.keys.push(real(keys)?);
            audio.values.push(real(values)?);
        }
        Ok(audio)
    }
}

/// One clip being decoded.
pub(in crate::transcription) struct Stream {
    audio: Audio,
    /// Self-attention keys and values per layer, `[KV_HEADS][POSITIONS][HEAD]`.
    keys: Vec<Vec<f32>>,
    values: Vec<Vec<f32>>,
    /// Positions filled so far.
    len: usize,
    /// Tokens the next step feeds: the prompt, then the last token decoded.
    pending: Vec<u32>,
    /// The text so far, as token ids.
    pub(in crate::transcription) tokens: Vec<i64>,
    finished: bool,
    /// Whether the decode ran out of positions before the end token.
    pub(in crate::transcription) cut_short: bool,
}

impl Stream {
    pub(in crate::transcription) fn finished(&self) -> bool {
        self.finished
    }
}

/// Buffers reused from step to step.
#[derive(Default)]
struct Scratch {
    /// Residual stream, `[slots][WIDTH]`.
    x: Vec<f32>,
    normed: Vec<f32>,
    quantized: Quantized,
    rows: Vec<f32>,
    q: Vec<f32>,
    k: Vec<f32>,
    v: Vec<f32>,
    mixed: Vec<f32>,
    out: Vec<f32>,
}

/// One token of a step: which stream, and where in it.
#[derive(Clone, Copy)]
struct Slot {
    stream: usize,
    position: usize,
    /// Whether the next token is read off this one (not for prompt tokens
    /// before the last).
    predicts: bool,
}

impl Decoder {
    /// Read the weights from the compiled Core ML decoder (`Name.mlmodelc`)
    /// and start the worker threads.
    pub(in crate::transcription) fn load(model: &Path) -> Result<Self> {
        Ok(Self {
            weights: Weights::load(model)?,
            pool: Pool::new(kernel::decode_threads())?,
            scratch: Scratch::default(),
            #[cfg(test)]
            delay: std::time::Duration::ZERO,
        })
    }

    #[cfg(test)]
    pub(in crate::transcription) fn slow_down(&mut self, delay: std::time::Duration) {
        self.delay = delay;
    }

    /// Keep the worker threads ready until the guard is dropped. Hold it
    /// while calling [`Decoder::step`] in a loop, not while waiting for
    /// something else.
    pub(in crate::transcription) fn awake(&self) -> Awake {
        self.pool.awake()
    }

    /// A stream that decodes `audio` after `prompt`.
    pub(in crate::transcription) fn start(&self, audio: Audio, prompt: &[i64]) -> Result<Stream> {
        ensure!(
            !prompt.is_empty() && prompt.len() < POSITIONS && prompt.len() <= MAX_SLOTS,
            "prompt of {} tokens",
            prompt.len()
        );
        let pending = prompt
            .iter()
            .map(|&id| match u32::try_from(id) {
                Ok(id) if (id as usize) < VOCAB => Ok(id),
                _ => bail!("prompt token {id} is outside the vocabulary"),
            })
            .collect::<Result<_>>()?;
        let cache = || vec![vec![0f32; KV_HEADS * POSITIONS * HEAD]; LAYERS];
        Ok(Stream {
            audio,
            keys: cache(),
            values: cache(),
            len: 0,
            pending,
            tokens: Vec::new(),
            finished: false,
            cut_short: false,
        })
    }

    /// Feed every unfinished stream its next token (its whole prompt the
    /// first time) and read the following one off the result. A stream is
    /// finished once it yields `end_of_text` or runs out of positions.
    pub(in crate::transcription) fn step(
        &mut self,
        streams: &mut [Stream],
        end_of_text: i64,
    ) -> Result<()> {
        #[cfg(test)]
        std::thread::sleep(self.delay);
        let mut slots: Vec<Slot> = Vec::new();
        let mut tokens: Vec<u32> = Vec::new();
        for (index, stream) in streams.iter().enumerate() {
            if stream.finished || slots.len() + stream.pending.len() > MAX_SLOTS {
                continue;
            }
            for (at, &token) in stream.pending.iter().enumerate() {
                slots.push(Slot {
                    stream: index,
                    position: stream.len + at,
                    predicts: at + 1 == stream.pending.len(),
                });
                tokens.push(token);
            }
        }
        if slots.is_empty() {
            return Ok(());
        }
        let next = self.forward(streams, &slots, &tokens)?;
        for (slot, next) in slots.iter().filter(|slot| slot.predicts).zip(next) {
            let stream = &mut streams[slot.stream];
            stream.len = slot.position + 1;
            if i64::from(next) == end_of_text {
                stream.finished = true;
            } else {
                stream.tokens.push(i64::from(next));
                stream.pending = vec![next];
                if stream.len == POSITIONS {
                    stream.finished = true;
                    stream.cut_short = true;
                }
            }
        }
        Ok(())
    }

    /// Run `tokens` through the layers and return the most likely next token
    /// of every slot that predicts, in slot order.
    fn forward(
        &mut self,
        streams: &mut [Stream],
        slots: &[Slot],
        tokens: &[u32],
    ) -> Result<Vec<u32>> {
        let Self {
            weights,
            pool,
            scratch,
            ..
        } = self;
        let n = slots.len();
        let Scratch {
            x,
            normed,
            quantized,
            rows,
            q,
            k,
            v,
            mixed,
            out,
        } = scratch;

        // Embeddings.
        x.clear();
        for &token in tokens {
            let scale = weights.embedding.scale[token as usize];
            let row = weights.row(&weights.embedding, token as usize);
            x.extend(row.iter().map(|&byte| scale * f32::from(byte as i8)));
        }

        for (at, layer) in weights.layers.iter().enumerate() {
            // Self attention.
            norm_rows(x, WIDTH, &layer.self_norm, WIDTH_GAIN, normed);
            quantized.fill(normed, WIDTH)?;
            project(weights, pool, &layer.self_q, quantized, rows, q)?;
            project(weights, pool, &layer.self_k, quantized, rows, k)?;
            project(weights, pool, &layer.self_v, quantized, rows, v)?;
            for (index, slot) in slots.iter().enumerate() {
                let (cos, sin) = rotation(weights, slot.position);
                for head in q[index * WIDTH..][..WIDTH].as_chunks_mut::<HEAD>().0 {
                    let mut normed = [0f32; HEAD];
                    norm(head, &layer.self_q_norm, HEAD_GAIN, &mut normed);
                    rotate(&normed, cos, sin, head);
                    head.iter_mut().for_each(|value| *value *= ATTENTION_SCALE);
                }
                // The new key and value go into the cache first: a token
                // attends to itself, and to the prompt tokens before it that
                // are part of this same step.
                let stream = &mut streams[slot.stream];
                for head in 0..KV_HEADS {
                    let from = (index * KV_HEADS + head) * HEAD;
                    let to = (head * POSITIONS + slot.position) * HEAD;
                    let mut normed = [0f32; HEAD];
                    norm(
                        &k[from..from + HEAD],
                        &layer.self_k_norm,
                        HEAD_GAIN,
                        &mut normed,
                    );
                    rotate(&normed, cos, sin, &mut stream.keys[at][to..to + HEAD]);
                    stream.values[at][to..to + HEAD].copy_from_slice(&v[from..from + HEAD]);
                }
            }
            mixed.clear();
            mixed.resize(n * WIDTH, 0.0);
            {
                let (streams, q) = (&*streams, &*q);
                pool.for_each_chunk(mixed, HEAD, &|index, out| {
                    let (slot, head) = (slots[index / HEADS], index % HEADS);
                    let stream = &streams[slot.stream];
                    let cached = (head / 2) * POSITIONS * HEAD;
                    let count = (slot.position + 1) * HEAD;
                    attend(
                        &q[index * HEAD..][..HEAD],
                        &stream.keys[at][cached..cached + count],
                        &stream.values[at][cached..cached + count],
                        out,
                    );
                })?;
            }
            quantized.fill(mixed, WIDTH)?;
            project(weights, pool, &layer.self_out, quantized, rows, out)?;
            add(x, out);

            // Cross attention.
            norm_rows(x, WIDTH, &layer.cross_norm, WIDTH_GAIN, normed);
            quantized.fill(normed, WIDTH)?;
            project(weights, pool, &layer.cross_q, quantized, rows, q)?;
            {
                let (streams, q) = (&*streams, &*q);
                pool.for_each_chunk(mixed, HEAD, &|index, out| {
                    let (slot, head) = (slots[index / HEADS], index % HEADS);
                    let audio = &streams[slot.stream].audio;
                    let mut query = [0f32; HEAD];
                    norm(
                        &q[index * HEAD..][..HEAD],
                        &layer.cross_q_norm,
                        HEAD_GAIN,
                        &mut query,
                    );
                    query.iter_mut().for_each(|value| *value *= ATTENTION_SCALE);
                    let of_head = head * audio.frames * HEAD..(head + 1) * audio.frames * HEAD;
                    attend(
                        &query,
                        &audio.keys[at][of_head.clone()],
                        &audio.values[at][of_head],
                        out,
                    );
                })?;
            }
            quantized.fill(mixed, WIDTH)?;
            project(weights, pool, &layer.cross_out, quantized, rows, out)?;
            add(x, out);

            // Feed-forward.
            norm_rows(x, WIDTH, &layer.mlp_norm, WIDTH_GAIN, normed);
            quantized.fill(normed, WIDTH)?;
            gated(
                weights,
                pool,
                &layer.mlp_gate,
                &layer.mlp_up,
                quantized,
                rows,
                mixed,
            )?;
            let inner = layer.mlp_gate.rows;
            quantized.fill(mixed, inner)?;
            project(weights, pool, &layer.mlp_down, quantized, rows, out)?;
            add(x, out);
        }

        // Output head, for the slots that predict.
        normed.clear();
        for (index, _) in slots.iter().enumerate().filter(|(_, slot)| slot.predicts) {
            let mut row = [0f32; WIDTH];
            norm(
                &x[index * WIDTH..][..WIDTH],
                &weights.final_norm,
                WIDTH_GAIN,
                &mut row,
            );
            normed.extend(row);
        }
        quantized.fill(normed, WIDTH)?;
        scores(weights, pool, &weights.embedding, quantized, rows)?;
        let predicting = quantized.vectors;
        let mut best = vec![(f32::NEG_INFINITY, 0u32); predicting];
        for (token, scores) in rows.chunks_exact(predicting).enumerate() {
            for (best, &score) in best.iter_mut().zip(scores) {
                // Strictly greater: the first of equal scores wins.
                if score > best.0 {
                    *best = (score, token as u32);
                }
            }
        }
        ensure!(
            best.iter().all(|(score, _)| score.is_finite()),
            "the decoder produced scores that are not numbers"
        );
        Ok(best.into_iter().map(|(_, token)| token).collect())
    }

    /// The scores of every token after `tokens`, fed to a fresh stream one
    /// step each. For tests: `[tokens.len()][VOCAB]`.
    #[cfg(test)]
    pub(super) fn logits(&mut self, audio: Audio, tokens: &[i64]) -> Result<Vec<Vec<f32>>> {
        let mut streams = [self.start(audio, &tokens[..1])?];
        let mut all = Vec::new();
        for &token in tokens {
            streams[0].pending = vec![u32::try_from(token)?];
            streams[0].finished = false;
            self.step(&mut streams, -1)?;
            all.push(self.scratch.rows.clone());
        }
        Ok(all)
    }
}

/// Square root of the model width, for the norms over a whole vector.
const WIDTH_GAIN: f32 = 32.0;

/// Vectors as 16-bit integers, each split into two signed bytes.
///
/// A value `x` of a vector becomes the integer `q = round(x / step)` with
/// `step = max|x| / 32767`, stored as `hi` and `lo` with
/// `q = 256 * hi + lo + 128`. A weight row then needs two byte dot products:
/// `sum(w * q) = 256 * sum(w * hi) + sum(w * lo) + 128 * sum(w)`.
///
/// The rounding error per value is at most `step / 2`, 1.5e-5 of the largest
/// value: less than the Float16 the Core ML model computes in can hold.
#[derive(Default)]
struct Quantized {
    /// Values per vector.
    len: usize,
    vectors: usize,
    hi: Vec<u8>,
    lo: Vec<u8>,
    /// Per vector.
    step: Vec<f32>,
}

impl Quantized {
    /// Quantize `values`, vectors of `len` one after another.
    fn fill(&mut self, values: &[f32], len: usize) -> Result<()> {
        self.len = len;
        self.vectors = values.len() / len;
        self.hi.resize(values.len(), 0);
        self.lo.resize(values.len(), 0);
        self.step.clear();
        let vectors = values.chunks_exact(len);
        let bytes = self
            .hi
            .chunks_exact_mut(len)
            .zip(self.lo.chunks_exact_mut(len));
        for (vector, (hi, lo)) in vectors.zip(bytes) {
            let largest = vector.iter().fold(0f32, |max, value| max.max(value.abs()));
            // `max` skips NaN, so look for it separately (without stopping
            // early, which keeps the loop a vector one).
            let nan = vector.iter().fold(false, |nan, value| nan | value.is_nan());
            ensure!(
                largest.is_finite() && !nan,
                "the decoder produced values that are not numbers"
            );
            let step = largest / 32767.0;
            let per_step = if step > 0.0 { 1.0 / step } else { 0.0 };
            self.step.push(step);
            for ((hi, lo), &value) in hi.iter_mut().zip(lo.iter_mut()).zip(vector) {
                // Within -32767..=32767 by construction; the cast saturates.
                let offset = ((value * per_step).round() as i32 + 0x8000) as u32;
                *hi = ((offset >> 8) as u8) ^ 0x80;
                *lo = (offset as u8) ^ 0x80;
            }
        }
        Ok(())
    }

    fn hi(&self, vector: usize) -> &[u8] {
        &self.hi[vector * self.len..][..self.len]
    }

    fn lo(&self, vector: usize) -> &[u8] {
        &self.lo[vector * self.len..][..self.len]
    }

    /// `out[row][vector]` = rows of `matrix` from `first` on times each
    /// vector, for as many rows as `out` holds.
    fn times_rows(&self, weights: &Weights, matrix: &Matrix, first: usize, out: &mut [f32]) {
        let n = self.vectors;
        let mut row = first;
        let mut out = out.chunks_exact_mut(n);
        // Groups of rows, each against groups of vectors (see `kernel::dots`).
        loop {
            let left = out.len();
            row += match (left, n) {
                (0, _) => return,
                (4.., 1) => self.times::<4, 1>(weights, matrix, row, 0, &mut out),
                (2.., 2) => self.times::<2, 2>(weights, matrix, row, 0, &mut out),
                (2.., 3) => self.times::<2, 3>(weights, matrix, row, 0, &mut out),
                (2.., 4) => self.times::<2, 4>(weights, matrix, row, 0, &mut out),
                _ => self.times_any(weights, matrix, row, &mut out),
            };
        }
    }

    /// One row against any number of vectors, four at a time.
    fn times_any(
        &self,
        weights: &Weights,
        matrix: &Matrix,
        row: usize,
        out: &mut std::slice::ChunksExactMut<'_, f32>,
    ) -> usize {
        let Some(out) = out.next() else { return 0 };
        let mut at = 0;
        while at < self.vectors {
            let mut rows = [&mut out[..]].into_iter();
            match self.vectors - at {
                1 => self.times_into::<1, 1>(weights, matrix, row, at, &mut rows),
                2 => self.times_into::<1, 2>(weights, matrix, row, at, &mut rows),
                3 => self.times_into::<1, 3>(weights, matrix, row, at, &mut rows),
                _ => self.times_into::<1, 4>(weights, matrix, row, at, &mut rows),
            }
            at += 4;
        }
        1
    }

    /// `R` rows from `row` against the `K` vectors from `at`, into the next
    /// `R` rows of `out`. Returns `R`.
    #[inline]
    fn times<const R: usize, const K: usize>(
        &self,
        weights: &Weights,
        matrix: &Matrix,
        row: usize,
        at: usize,
        out: &mut std::slice::ChunksExactMut<'_, f32>,
    ) -> usize {
        self.times_into::<R, K>(weights, matrix, row, at, out);
        R
    }

    #[inline]
    fn times_into<'o, const R: usize, const K: usize>(
        &self,
        weights: &Weights,
        matrix: &Matrix,
        row: usize,
        at: usize,
        out: &mut impl Iterator<Item = &'o mut [f32]>,
    ) {
        let sums = kernel::dots::<R, K>(
            std::array::from_fn(|r| weights.row(matrix, row + r)),
            std::array::from_fn(|k| self.hi(at + k)),
            std::array::from_fn(|k| self.lo(at + k)),
        );
        for (r, (sums, out)) in sums.into_iter().zip(out).enumerate() {
            let scale = matrix.scale[row + r];
            let offset = 128 * i64::from(matrix.row_sum[row + r]);
            for (k, (hi, lo)) in sums.into_iter().enumerate() {
                let sum = 256 * i64::from(hi) + i64::from(lo) + offset;
                out[at + k] = sum as f32 * (scale * self.step[at + k]);
            }
        }
    }
}

/// `rows[row][vector]` = `matrix` times each quantized vector, in parallel.
fn scores(
    weights: &Weights,
    pool: &Pool,
    matrix: &Matrix,
    x: &Quantized,
    rows: &mut Vec<f32>,
) -> Result<()> {
    ensure!(
        x.len == matrix.cols,
        "a vector of {} for {} columns",
        x.len,
        matrix.cols
    );
    let n = x.vectors;
    rows.clear();
    rows.resize(matrix.rows * n, 0.0);
    if n == 0 {
        return Ok(());
    }
    let grain = grain(pool, matrix.rows);
    pool.for_each_chunk(rows, grain * n, &|chunk, out| {
        x.times_rows(weights, matrix, chunk * grain, out);
    })
}

/// `out[vector][row]` = `matrix` times each quantized vector.
fn project(
    weights: &Weights,
    pool: &Pool,
    matrix: &Matrix,
    x: &Quantized,
    rows: &mut Vec<f32>,
    out: &mut Vec<f32>,
) -> Result<()> {
    scores(weights, pool, matrix, x, rows)?;
    by_vector(rows, x.vectors, out);
    Ok(())
}

/// `out[vector][row]` = `silu(gate . x) * (up . x)`: the inside of the gated
/// feed-forward, both matrices in one parallel loop.
fn gated(
    weights: &Weights,
    pool: &Pool,
    gate: &Matrix,
    up: &Matrix,
    x: &Quantized,
    rows: &mut Vec<f32>,
    out: &mut Vec<f32>,
) -> Result<()> {
    ensure!(
        x.len == gate.cols && x.len == up.cols && gate.rows == up.rows && x.vectors <= MAX_SLOTS,
        "feed-forward shapes"
    );
    let n = x.vectors;
    rows.clear();
    rows.resize(gate.rows * n, 0.0);
    let grain = grain(pool, gate.rows);
    pool.for_each_chunk(rows, grain * n, &|chunk, out| {
        // A few rows at a time, so the second matrix's results fit a small
        // buffer on the stack.
        const ROWS: usize = 32;
        let mut lifted = [0f32; ROWS * MAX_SLOTS];
        for (block, out) in out.chunks_mut(ROWS * n).enumerate() {
            let first = chunk * grain + block * ROWS;
            let lifted = &mut lifted[..out.len()];
            x.times_rows(weights, gate, first, out);
            x.times_rows(weights, up, first, lifted);
            for (gate, up) in out.iter_mut().zip(lifted.iter()) {
                *gate = *gate / (1.0 + (-*gate).exp()) * up;
            }
        }
    })?;
    by_vector(rows, n, out);
    Ok(())
}

/// Reorder `rows[row][vector]` into `out[vector][row]`.
fn by_vector(rows: &[f32], vectors: usize, out: &mut Vec<f32>) {
    out.clear();
    if vectors == 1 {
        out.extend_from_slice(rows);
        return;
    }
    for vector in 0..vectors {
        out.extend(rows.iter().skip(vector).step_by(vectors));
    }
}

fn add(x: &mut [f32], delta: &[f32]) {
    for (x, delta) in x.iter_mut().zip(delta) {
        *x += delta;
    }
}

/// The program's RMS norm of one vector, times `weight`:
/// `weight * x * gain / sqrt(sum(x^2))`, computed on `x / max|x|` the way the
/// program does to stay inside Float16.
fn norm(x: &[f32], weight: &[f32], gain: f32, out: &mut [f32]) {
    let largest = x.iter().fold(0f32, |max, value| max.max(value.abs()));
    let per_scale = 1.0 / (largest + NORM_FLOOR);
    let squares = dot(x, x) * (per_scale * per_scale);
    let factor = gain / (squares + NORM_EPSILON).sqrt() * per_scale;
    for ((out, x), weight) in out.iter_mut().zip(x).zip(weight) {
        *out = weight * (x * factor);
    }
}

/// [`norm`] of each vector of `len` in `x`.
fn norm_rows(x: &[f32], len: usize, weight: &[f32], gain: f32, out: &mut Vec<f32>) {
    out.clear();
    out.resize(x.len(), 0.0);
    for (x, out) in x.chunks_exact(len).zip(out.chunks_exact_mut(len)) {
        norm(x, weight, gain, out);
    }
}

/// The rotation tables' rows for one position.
fn rotation(weights: &Weights, position: usize) -> (&[f32], &[f32]) {
    let at = position * HEAD..(position + 1) * HEAD;
    (&weights.cos[at.clone()], &weights.sin[at])
}

/// Rotary position: `x * cos + (-second half of x, first half of x) * sin`.
fn rotate(x: &[f32; HEAD], cos: &[f32], sin: &[f32], out: &mut [f32]) {
    const HALF: usize = HEAD / 2;
    for at in 0..HALF {
        out[at] = x[at] * cos[at] - x[at + HALF] * sin[at];
        out[at + HALF] = x[at + HALF] * cos[at + HALF] + x[at] * sin[at + HALF];
    }
}

/// One attention head: the softmax of `query . key` over the keys, applied to
/// the values. `keys` and `values` hold vectors of [`HEAD`] one after another;
/// `query` already carries the attention temperature.
fn attend<T: kernel::Stored>(query: &[f32], keys: &[T], values: &[T], out: &mut [f32]) {
    let mut scores = [0f32; MAX_ATTENDED];
    let count = (keys.len() / HEAD).min(MAX_ATTENDED);
    let scores = &mut scores[..count];
    kernel::dot_rows(query, &keys[..count * HEAD], scores);
    let best = scores
        .iter()
        .fold(f32::NEG_INFINITY, |best, &s| best.max(s));
    let mut total = 0f32;
    for score in scores.iter_mut() {
        *score = (*score - best).exp();
        total += *score;
    }
    out.fill(0.0);
    kernel::add_rows(scores, &values[..count * HEAD], out);
    let per_total = 1.0 / total;
    out.iter_mut().for_each(|value| *value *= per_total);
}

/// Dot product in a fixed order, for the norms.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut product = [0f32];
    kernel::dot_rows(a, b, &mut product);
    product[0]
}

#[cfg(test)]
mod tests;
