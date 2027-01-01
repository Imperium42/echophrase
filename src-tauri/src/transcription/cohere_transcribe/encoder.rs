// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! The audio encoder: int8 on the CPU, or fp16 on DirectML.

use anyhow::{Context, Result, anyhow, ensure};
use half::slice::HalfFloatSliceExt;
use ndarray::Array1;
use ort::session::{
    HasSelectedOutputs, OutputSelector, RunOptions, Session, builder::GraphOptimizationLevel,
};
use ort::value::{DynValue, Tensor};
use std::path::Path;
use std::time::{Duration, Instant};

use super::config::CohereTranscribeConfig;
use super::mel::{HOP, MelFrontend};
use super::{MAX_CHUNK_SECS, SAMPLE_RATE, onnx_patch, tone};
use crate::models::COHERE_TRANSCRIBE_FP16_ENCODER;
use crate::transcription::execution_provider::{ExecutionProviderType, build_execution_providers};

/// The encoder for the CPU, on every platform.
const INT8_ENCODER: &str = "encoder-model.int8.onnx";

/// Length of the clip that decides whether DirectML and its padding are worth
/// it (5 s, a typical short dictation).
const CALIBRATION_SAMPLES: usize = 5 * SAMPLE_RATE;

/// A padded run up to this long is a GPU no CPU will beat, so the CPU encoder is
/// not even loaded (over a second). An RTX 5080 takes ~47 ms for the calibration
/// clip; the int8 encoder takes ~300 ms on that machine's desktop CPU.
const FAST_GPU: Duration = Duration::from_millis(150);

/// Whether the CPU encoder could be faster than what DirectML just measured.
fn may_lose_to_cpu(padded: Duration, unpadded: Duration) -> bool {
    padded > unpadded || padded > FAST_GPU
}

/// Time a clip padded and unpadded (`timed(true)` and `timed(false)`). A padded
/// run that would bring the CPU into play is repeated once and the better time
/// counts: one slow sample on a busy GPU must not decide the whole session.
fn time_both_shapes(
    mut timed: impl FnMut(bool) -> Result<Duration>,
) -> Result<(Duration, Duration)> {
    let padded = timed(true)?;
    let unpadded = timed(false)?;
    if !may_lose_to_cpu(padded, unpadded) {
        return Ok((padded, unpadded));
    }
    Ok((padded.min(timed(true)?), unpadded))
}

/// Encoder output cut to the valid frames, as decoder inputs.
pub struct EncodedAudio {
    pub embeddings: DynValue,
    pub mask: DynValue,
}

/// True when the model has an encoder built for this provider. Only DirectML
/// has one: on every other provider the whole model runs on the CPU. The
/// provider label asks this same rule (`execution_provider::runs_on`).
pub fn has_gpu_encoder(provider: ExecutionProviderType) -> bool {
    provider == ExecutionProviderType::DirectMl
}

pub struct Encoder {
    session: Session,
    /// The two outputs we read. The other two (timestamps) are large.
    outputs: RunOptions<HasSelectedOutputs>,
    frontend: MelFrontend,
    subsampling_factor: usize,
    /// Features are zero-padded to this many frames. 0 = not padded.
    pad_frames: usize,
    provider: ExecutionProviderType,
}

impl Encoder {
    /// The DirectML encoder when `provider` asks for it, the file is on disk and
    /// it works. Otherwise the CPU one: the model then runs slower, never not at all.
    pub fn load(
        model_dir: &Path,
        config: &CohereTranscribeConfig,
        provider: ExecutionProviderType,
    ) -> Result<Self> {
        let fp16_encoder = model_dir.join(COHERE_TRANSCRIBE_FP16_ENCODER);
        if has_gpu_encoder(provider) {
            if !fp16_encoder.is_file() {
                log::warn!(
                    "Cohere Transcribe: {COHERE_TRANSCRIBE_FP16_ENCODER} is not on disk, \
                     the encoder runs on the CPU"
                );
            } else {
                match Self::load_directml(&fp16_encoder, model_dir, config) {
                    Ok(encoder) => return Ok(encoder),
                    Err(e) => log::warn!(
                        "Cohere Transcribe: the DirectML encoder failed, using the CPU: {e:#}"
                    ),
                }
            }
        }
        Self::load_cpu(model_dir, config)
    }

    fn load_cpu(model_dir: &Path, config: &CohereTranscribeConfig) -> Result<Self> {
        let session = super::model::cpu_session(&model_dir.join(INT8_ENCODER), None)?;
        Self::new(session, config, 0, ExecutionProviderType::Cpu)
    }

    /// Load the patched fp16 encoder and check that it is worth running.
    ///
    /// DirectML runs only the FIRST input shape a session sees on its fast path
    /// (KNOWN_ISSUES.md), so every clip is padded to one shape and the first
    /// inference is at that shape. That is not a win everywhere: DirectML falls
    /// back to the CPU without an error on a machine with no usable GPU, and an
    /// integrated GPU can be slower than its own CPU. When either is possible the
    /// int8 CPU encoder is timed too and the faster one is kept.
    fn load_directml(
        fp16_encoder: &Path,
        model_dir: &Path,
        config: &CohereTranscribeConfig,
    ) -> Result<Self> {
        let pad_frames = fixed_shape_frames(config.subsampling_factor);
        let session = directml_session(fp16_encoder)?;
        let mut encoder = Self::new(session, config, pad_frames, ExecutionProviderType::DirectMl)?;

        let clip = tone(CALIBRATION_SAMPLES);
        encoder.timed(&clip).context("warm-up inference")?;
        let (padded, unpadded) = time_both_shapes(|pad| {
            encoder.pad_frames = if pad { pad_frames } else { 0 };
            encoder.timed(&clip)
        })?;
        encoder.pad_frames = if padded <= unpadded { pad_frames } else { 0 };
        log::info!(
            "Cohere Transcribe: encoder on DirectML, fixed-shape padding {} \
             ({pad_frames} frames): padded {padded:?} vs unpadded {unpadded:?}",
            if encoder.pad_frames > 0 { "on" } else { "off" }
        );
        if !may_lose_to_cpu(padded, unpadded) {
            return Ok(encoder);
        }

        let mut cpu = Self::load_cpu(model_dir, config)?;
        cpu.timed(&clip)?;
        let on_cpu = cpu.timed(&clip)?;
        let cpu_wins = on_cpu < padded.min(unpadded);
        log::warn!(
            "Cohere Transcribe: the GPU is slow, busy or missing. int8 on the CPU takes \
             {on_cpu:?}, so the encoder runs on the {}",
            if cpu_wins { "CPU" } else { "GPU" }
        );
        Ok(if cpu_wins { cpu } else { encoder })
    }

    fn new(
        session: Session,
        config: &CohereTranscribeConfig,
        pad_frames: usize,
        provider: ExecutionProviderType,
    ) -> Result<Self> {
        let outputs = OutputSelector::no_default()
            .with("encoder_embeddings")
            .with("encoder_mask");
        Ok(Self {
            session,
            outputs: RunOptions::new()?.with_outputs(outputs),
            frontend: MelFrontend::new(config.features_size),
            subsampling_factor: config.subsampling_factor,
            pad_frames,
            provider,
        })
    }

    /// Where the encoder ended up, which can differ from what the settings ask.
    pub fn provider(&self) -> ExecutionProviderType {
        self.provider
    }

    #[cfg(test)]
    pub fn pads(&self) -> bool {
        self.pad_frames > 0
    }

    /// Embeddings of 16 kHz mono samples. `None` for a clip shorter than one
    /// encoder frame (80 ms).
    pub fn encode(&mut self, samples: &[f32]) -> Result<Option<EncodedAudio>> {
        let (features, valid_frames) = self.frontend.features(samples, self.pad_frames);
        if valid_frames < self.subsampling_factor {
            return Ok(None);
        }
        let length = Array1::from_elem(1, valid_frames as i64);
        let outputs = self
            .session
            .run_with_options(
                ort::inputs![
                    "audio_signal" => Tensor::from_array(features)?,
                    "length" => Tensor::from_array(length)?,
                ],
                &self.outputs,
            )
            .context("Cohere Transcribe encoder inference failed")?;

        let (_, mask) = outputs["encoder_mask"].try_extract_tensor::<i64>()?;
        let shape = outputs["encoder_embeddings"].shape();
        ensure!(
            shape.len() == 3 && shape[0] == 1 && shape[1] as usize == mask.len(),
            "unexpected encoder output shape {shape:?}"
        );

        // The decoder re-reads the whole tensor for every token, so padded
        // frames would be paid for again and again.
        let valid = mask.iter().filter(|&&m| m != 0).count();
        let width = shape[2] as usize;
        let embeddings = leading_f32(&outputs["encoder_embeddings"], valid * width)?;
        Ok(Some(EncodedAudio {
            embeddings: Tensor::from_array(([1, valid, width], embeddings))?.into_dyn(),
            mask: Tensor::from_array(([1, valid], vec![1i64; valid]))?.into_dyn(),
        }))
    }

    fn timed(&mut self, samples: &[f32]) -> Result<Duration> {
        let started = Instant::now();
        self.encode(samples)?;
        Ok(started.elapsed())
    }
}

/// The first `count` values of an f32 or f16 tensor, as f32 (what the decoder takes).
fn leading_f32(tensor: &DynValue, count: usize) -> Result<Vec<f32>> {
    if let Ok((_, values)) = tensor.try_extract_tensor::<f32>() {
        return Ok(values[..count].to_vec());
    }
    let (_, values) = tensor.try_extract_tensor::<half::f16>()?;
    Ok(values[..count].to_f32_vec())
}

/// The one encoder input length used on DirectML: enough for the longest chunk
/// (its frames plus the trailing one), in whole encoder frames.
fn fixed_shape_frames(subsampling_factor: usize) -> usize {
    let longest = MAX_CHUNK_SECS as usize * SAMPLE_RATE / HOP + 1;
    longest.next_multiple_of(subsampling_factor)
}

/// The fp16 encoder on DirectML, patched in memory (`onnx_patch.rs`).
fn directml_session(path: &Path) -> Result<Session> {
    let providers: Vec<_> = build_execution_providers(Some(ExecutionProviderType::DirectMl))
        .into_iter()
        // Without this a failed registration silently leaves everything on the CPU.
        .map(|provider| provider.error_on_failure())
        .collect();
    ensure!(!providers.is_empty(), "DirectML is not available here");

    let started = Instant::now();
    let mut model = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    onnx_patch::patch_fp16_encoder(&mut model)?;
    log::info!(
        "Cohere Transcribe: fp16 encoder read, verified and patched in {:?}",
        started.elapsed()
    );

    // DirectML supports neither intra-op threads, memory patterns nor parallel execution.
    let env = crate::setup::ort_runtime::ort_environment()?;
    Session::builder(&env)
        .map_err(|e| anyhow!("session builder: {e}"))?
        .with_execution_providers(providers)
        .map_err(|e| anyhow!("DirectML provider: {e}"))?
        .with_intra_threads(1)
        .map_err(|e| anyhow!("intra threads: {e}"))?
        .with_memory_pattern(false)
        .map_err(|e| anyhow!("memory pattern: {e}"))?
        .with_parallel_execution(false)
        .map_err(|e| anyhow!("parallel execution: {e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| anyhow!("optimization level: {e}"))?
        .commit_from_memory(&model)
        .map_err(|e| anyhow!("create the DirectML session: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cpu_is_timed_only_when_it_could_win() {
        let ms = Duration::from_millis;
        // Fast GPU: no extra load time.
        assert!(!may_lose_to_cpu(ms(47), ms(285)));
        // Slow integrated GPU, although padding helps it.
        assert!(may_lose_to_cpu(ms(900), ms(1100)));
        // No GPU: padding only costs time.
        assert!(may_lose_to_cpu(ms(4200), ms(700)));
        assert!(may_lose_to_cpu(ms(60), ms(40)));
    }

    #[test]
    fn a_slow_padded_run_gets_one_second_chance() {
        // Durations handed out in order, with the shape each was asked for.
        let measure = |times: &[(bool, u64)]| {
            let mut left = times.iter();
            let (padded, unpadded) = time_both_shapes(|pad| {
                let (expected, ms) = left.next().expect("one run too many");
                assert_eq!(pad, *expected);
                Ok(Duration::from_millis(*ms))
            })
            .unwrap();
            assert!(left.next().is_none(), "one run too few");
            may_lose_to_cpu(padded, unpadded)
        };
        // Fast GPU: two runs, as before.
        assert!(!measure(&[(true, 47), (false, 285)]));
        // One hiccup, slower than the limit or than the unpadded run.
        assert!(!measure(&[(true, 200), (false, 285), (true, 48)]));
        assert!(!measure(&[(true, 400), (false, 285), (true, 48)]));
        // Slow twice: the CPU gets its chance. A slower repeat changes nothing.
        assert!(measure(&[(true, 900), (false, 1100), (true, 880)]));
        assert!(measure(&[(true, 160), (false, 285), (true, 500)]));
    }

    #[test]
    fn fixed_shape_covers_the_longest_chunk() {
        let frames = fixed_shape_frames(8);
        assert_eq!(frames, 3504);
        // A longer chunk would run at its own, slow, shape.
        let longest_chunk = vec![0.0; MAX_CHUNK_SECS as usize * SAMPLE_RATE];
        let (features, _) = MelFrontend::new(128).features(&longest_chunk, frames);
        assert_eq!(features.shape()[2], frames);
    }
}
