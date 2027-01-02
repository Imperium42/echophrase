// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! The decoder's weights, read out of the Core ML model the user already has.
//!
//! A compiled Core ML model is a folder with the program as text (`model.mil`)
//! and one file of tensors (`weights/weight.bin`). The program names each
//! tensor and says where its header is in the file; the header says where the
//! values are. Nothing here trusts either: the program must be the exact one
//! this decoder reimplements (SHA-256), every tensor must have the type and
//! shape the decoder expects, and every offset is checked against the file
//! size before it is used.
//!
//! The file layout is Core ML's "MIL blob" storage, documented in
//! coremltools (`mlmodel/src/MILBlob/Blob/StorageFormat.hpp`, BSD-3-Clause):
//! a 64-byte file header, then per tensor a 64-byte header (a marker, the
//! element type, the size in bytes, the offset of the values) and the values.

use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail, ensure};
use sha2::{Digest, Sha256};

/// The decoder program this engine reimplements: `model.mil` of
/// `q8/cohere_decoder_cache_external_v5_int8.mlmodelc` in
/// `FluidInference/cohere-transcribe-2.0-nano-coreml`. Another conversion may
/// compute something else from the same tensor names, so it is refused.
const PROGRAM_SHA256: &str = "96d840cbd1117078d602cf2b6015b641f9369322c4acd78f0f2d3f693aed0f86";

pub(super) const LAYERS: usize = 4;
pub(super) const WIDTH: usize = 1024;
pub(super) const VOCAB: usize = 16384;
/// Width of one attention head.
pub(super) const HEAD: usize = 128;
/// Query heads, in self and cross attention.
pub(super) const HEADS: usize = 8;
/// Key and value heads in self attention: two query heads share one.
pub(super) const KV_HEADS: usize = 4;
const MLP: usize = 3072;
/// Positions the rotation tables cover: prompt and text together.
pub(super) const POSITIONS: usize = 256;

/// Element types in a tensor header.
const FLOAT16: u32 = 1;
const INT8: u32 = 4;
const BLOB_MARKER: u32 = 0xDEAD_BEEF;
const HEADER_BYTES: usize = 64;

/// A weight matrix as stored: signed bytes, one scale per row.
/// `value[row][col] = scale[row] * byte[row][col]`.
pub(super) struct Matrix {
    pub(super) rows: usize,
    pub(super) cols: usize,
    /// Where the bytes are in [`Weights::bytes`], row after row.
    bytes: Range<usize>,
    pub(super) scale: Vec<f32>,
    /// Sum of each row's bytes, for [`super::Quantized`]'s offset.
    pub(super) row_sum: Vec<i32>,
}

pub(super) struct Layer {
    pub(super) self_norm: Vec<f32>,
    pub(super) self_q: Matrix,
    pub(super) self_q_norm: Vec<f32>,
    pub(super) self_k: Matrix,
    pub(super) self_k_norm: Vec<f32>,
    pub(super) self_v: Matrix,
    pub(super) self_out: Matrix,
    pub(super) cross_norm: Vec<f32>,
    pub(super) cross_q: Matrix,
    pub(super) cross_q_norm: Vec<f32>,
    pub(super) cross_out: Matrix,
    pub(super) mlp_norm: Vec<f32>,
    pub(super) mlp_gate: Matrix,
    pub(super) mlp_up: Matrix,
    pub(super) mlp_down: Matrix,
}

pub(super) struct Weights {
    /// The whole `weight.bin`.
    bytes: Vec<u8>,
    /// Token embeddings, and (the same matrix) the output head.
    pub(super) embedding: Matrix,
    /// Rotation per position, `[POSITIONS][HEAD]`.
    pub(super) cos: Vec<f32>,
    pub(super) sin: Vec<f32>,
    pub(super) layers: Vec<Layer>,
    pub(super) final_norm: Vec<f32>,
}

impl Weights {
    /// Read the weights from a compiled decoder model (`Name.mlmodelc`).
    pub(super) fn load(model: &Path) -> Result<Self> {
        let program_path = model.join("model.mil");
        let program = std::fs::read(&program_path)
            .with_context(|| format!("read {}", program_path.display()))?;
        let digest = hex::encode(Sha256::digest(&program));
        ensure!(
            digest == PROGRAM_SHA256,
            "{} is not the decoder this engine was written for (SHA-256 {digest})",
            program_path.display()
        );
        let program = String::from_utf8(program).context("model.mil is not text")?;
        let weights_path = model.join("weights").join("weight.bin");
        let bytes = std::fs::read(&weights_path)
            .with_context(|| format!("read {}", weights_path.display()))?;
        Self::parse(&program, bytes)
    }

    fn parse(program: &str, bytes: Vec<u8>) -> Result<Self> {
        let file = File {
            program,
            bytes: &bytes,
        };
        // Every linear layer in the program adds one of these, and the decoder
        // leaves the addition out: they must be zero.
        for (name, len) in [
            ("linear_0_bias_0_to_fp16", WIDTH),
            ("linear_1_bias_0_to_fp16", KV_HEADS * HEAD),
            ("linear_6_bias_0_to_fp16", MLP),
            ("linear_36_bias_0_to_fp16", VOCAB),
        ] {
            let bias = file.floats(name, &[len])?;
            ensure!(bias.iter().all(|&b| b == 0.0), "{name} is not zero");
        }

        let layers = (0..LAYERS)
            .map(|at| {
                let name = |part: &str| format!("layers_{at}_{part}");
                let norm = |part: &str, len| file.floats(&name(part), &[len]);
                let matrix = |part: &str, rows, cols| file.matrix(&name(part), rows, cols);
                Ok(Layer {
                    self_norm: norm("input_layernorm_weight_to_fp16", WIDTH)?,
                    self_q: matrix("self_attn_q_proj_weight_to_fp16_quantized", WIDTH, WIDTH)?,
                    self_q_norm: norm("self_attn_q_norm_weight_to_fp16", HEAD)?,
                    self_k: matrix(
                        "self_attn_k_proj_weight_to_fp16_quantized",
                        KV_HEADS * HEAD,
                        WIDTH,
                    )?,
                    self_k_norm: norm("self_attn_k_norm_weight_to_fp16", HEAD)?,
                    self_v: matrix(
                        "self_attn_v_proj_weight_to_fp16_quantized",
                        KV_HEADS * HEAD,
                        WIDTH,
                    )?,
                    self_out: matrix("self_attn_o_proj_weight_to_fp16_quantized", WIDTH, WIDTH)?,
                    cross_norm: norm("post_attention_layernorm_weight_to_fp16", WIDTH)?,
                    cross_q: matrix("encoder_attn_q_proj_weight_to_fp16_quantized", WIDTH, WIDTH)?,
                    cross_q_norm: norm("encoder_attn_q_norm_weight_to_fp16", HEAD)?,
                    cross_out: matrix(
                        "encoder_attn_o_proj_weight_to_fp16_quantized",
                        WIDTH,
                        WIDTH,
                    )?,
                    mlp_norm: norm("final_layernorm_weight_to_fp16", WIDTH)?,
                    mlp_gate: matrix("mlp_gate_proj_weight_to_fp16_quantized", MLP, WIDTH)?,
                    mlp_up: matrix("mlp_up_proj_weight_to_fp16_quantized", MLP, WIDTH)?,
                    mlp_down: matrix("mlp_down_proj_weight_to_fp16_quantized", WIDTH, MLP)?,
                })
            })
            .collect::<Result<Vec<Layer>>>()?;

        let weights = Self {
            embedding: file.matrix("embed_weight_to_fp16_quantized", VOCAB, WIDTH)?,
            cos: file.floats("cos_table_to_fp16", &[POSITIONS, HEAD])?,
            sin: file.floats("sin_table_to_fp16", &[POSITIONS, HEAD])?,
            final_norm: file.floats("norm_weight_to_fp16", &[WIDTH])?,
            layers,
            bytes: Vec::new(),
        };
        Ok(Self { bytes, ..weights })
    }

    /// For tests: weights that hold one matrix (as the embedding) and
    /// rotations that turn nothing.
    #[cfg(test)]
    pub(super) fn of_matrix(rows: usize, cols: usize, bytes: Vec<u8>, scale: Vec<f32>) -> Self {
        assert_eq!(bytes.len(), rows * cols);
        assert_eq!(scale.len(), rows);
        let row_sum = bytes
            .chunks_exact(cols)
            .map(|row| row.iter().map(|&byte| i32::from(byte as i8)).sum())
            .collect();
        Self {
            embedding: Matrix {
                rows,
                cols,
                bytes: 0..bytes.len(),
                scale,
                row_sum,
            },
            bytes,
            cos: vec![1.0; POSITIONS * HEAD],
            sin: vec![0.0; POSITIONS * HEAD],
            layers: Vec::new(),
            final_norm: vec![1.0; WIDTH],
        }
    }

    /// One row of a matrix, as the signed bytes stored.
    pub(super) fn row<'a>(&'a self, matrix: &Matrix, row: usize) -> &'a [u8] {
        let start = matrix.bytes.start + row * matrix.cols;
        &self.bytes[start..start + matrix.cols]
    }
}

/// The program text and the tensor file it points into.
struct File<'a> {
    program: &'a str,
    bytes: &'a [u8],
}

impl File<'_> {
    /// A quantized matrix: its bytes, its per-row scale, and a zero point that
    /// must be zero (the decoder does not subtract it).
    fn matrix(&self, name: &str, rows: usize, cols: usize) -> Result<Matrix> {
        let bytes = self.tensor(name, "quantized_data", "int8", &[rows, cols])?;
        let zero_point = self.tensor(name, "zero_point", "int8", &[rows])?;
        ensure!(
            self.bytes[zero_point].iter().all(|&z| z == 0),
            "{name} has a zero point"
        );
        let scale = self.tensor(name, "scale", "fp16", &[rows])?;
        let row_sum = self.bytes[bytes.clone()]
            .chunks_exact(cols)
            .map(|row| row.iter().map(|&byte| i32::from(byte as i8)).sum())
            .collect();
        Ok(Matrix {
            rows,
            cols,
            bytes,
            scale: floats(&self.bytes[scale]),
            row_sum,
        })
    }

    /// A Float16 constant, as `f32`.
    fn floats(&self, name: &str, shape: &[usize]) -> Result<Vec<f32>> {
        let values = floats(&self.bytes[self.tensor(name, "val", "fp16", shape)?]);
        ensure!(values.iter().all(|v| v.is_finite()), "{name} is not finite");
        Ok(values)
    }

    /// Where the values of `name`'s attribute `key` are in the file, after
    /// checking the program declares them with this type and shape and the
    /// file holds exactly that many.
    fn tensor(&self, name: &str, key: &str, kind: &str, shape: &[usize]) -> Result<Range<usize>> {
        let (code, width) = match kind {
            "fp16" => (FLOAT16, 2),
            "int8" => (INT8, 1),
            _ => bail!("element type {kind} is not one the decoder reads"),
        };
        let header = self
            .header_offset(name, key, kind, shape)
            .ok_or_else(|| anyhow!("model.mil has no {kind} {shape:?} `{key}` for {name}"))?;
        let field = |at: usize, len: usize| {
            header
                .checked_add(at)
                .and_then(|start| self.bytes.get(start..start.checked_add(len)?))
                .ok_or_else(|| anyhow!("{name}: header at {header} is outside the weight file"))
        };
        let u32_at = |at| field(at, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let u64_at = |at| {
            field(at, 8).and_then(|b| {
                let mut eight = [0u8; 8];
                eight.copy_from_slice(b);
                let value = u64::from_le_bytes(eight);
                usize::try_from(value).map_err(|_| anyhow!("{name}: offset {value} is too large"))
            })
        };
        field(0, HEADER_BYTES)?;
        ensure!(u32_at(0)? == BLOB_MARKER, "{name}: no tensor at {header}");
        ensure!(u32_at(4)? == code, "{name}: `{key}` is not {kind}");
        let (size, start) = (u64_at(8)?, u64_at(16)?);
        let expected = shape.iter().product::<usize>() * width;
        ensure!(
            size == expected,
            "{name}: `{key}` holds {size} bytes, expected {expected}"
        );
        let end = start
            .checked_add(size)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| anyhow!("{name}: `{key}` runs past the end of the weight file"))?;
        Ok(start..end)
    }

    /// The header offset the program gives for `name`'s attribute `key`:
    /// `<key> = tensor<kind, [shape]>(BLOBFILE(path = .., offset = ..(N)))` on
    /// the line that declares `name`.
    fn header_offset(&self, name: &str, key: &str, kind: &str, shape: &[usize]) -> Option<usize> {
        let declared = self.program.find(&format!("> {name} = "))?;
        let line = self.program[declared..].lines().next()?;
        let shape = shape
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let attribute = format!(
            "{key} = tensor<{kind}, [{shape}]>(BLOBFILE(path = tensor<string, []>\
             (\"@model_path/weights/weight.bin\"), offset = tensor<uint64, []>("
        );
        let digits = &line[line.find(&attribute)? + attribute.len()..];
        digits[..digits.find(')')?].parse().ok()
    }
}

/// Little-endian Float16 values as `f32`.
fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| half::f16::from_le_bytes(pair).to_f32())
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A tensor file with one Float16 tensor of `values` whose header is at 64.
    fn file_with(values: &[f32]) -> Vec<u8> {
        let mut bytes = vec![0u8; 64];
        bytes.extend(BLOB_MARKER.to_le_bytes());
        bytes.extend(FLOAT16.to_le_bytes());
        bytes.extend((values.len() as u64 * 2).to_le_bytes());
        bytes.extend(128u64.to_le_bytes());
        bytes.resize(128, 0);
        for &value in values {
            bytes.extend(half::f16::from_f32(value).to_le_bytes());
        }
        bytes
    }

    fn program(shape: &str, offset: &str) -> String {
        format!(
            "tensor<fp16, [{shape}]> w = const()[name = tensor<string, []>(\"w\"), \
             val = tensor<fp16, [{shape}]>(BLOBFILE(path = tensor<string, []>\
             (\"@model_path/weights/weight.bin\"), offset = tensor<uint64, []>({offset})))];\n"
        )
    }

    #[test]
    fn reads_a_tensor_the_program_declares() {
        let bytes = file_with(&[1.0, -0.5, 0.25]);
        let program = program("3", "64");
        let file = File {
            program: &program,
            bytes: &bytes,
        };
        assert_eq!(file.floats("w", &[3]).unwrap(), [1.0, -0.5, 0.25]);
    }

    #[test]
    fn refuses_what_does_not_match() {
        let bytes = file_with(&[1.0, -0.5, 0.25]);
        let good = program("3", "64");
        let read = |program: &str, bytes: &[u8], name: &str, shape: &[usize]| {
            File { program, bytes }.floats(name, shape).is_err()
        };
        assert!(!read(&good, &bytes, "w", &[3]));
        // Not declared, or declared with another shape.
        assert!(read(&good, &bytes, "v", &[3]));
        assert!(read(&good, &bytes, "w", &[4]));
        // Headers that are not in the file, or not a header.
        assert!(read(&program("3", "65"), &bytes, "w", &[3]));
        assert!(read(&program("3", "100"), &bytes, "w", &[3]));
        assert!(read(
            &program("3", "18446744073709551615"),
            &bytes,
            "w",
            &[3]
        ));
        assert!(read(&program("3", "x"), &bytes, "w", &[3]));
        // A shape the file does not hold.
        assert!(read(&program("4", "64"), &bytes, "w", &[4]));
        // Values that start or end outside the file.
        for offset in [131u64, u64::MAX, u64::MAX - 5] {
            let mut moved = bytes.clone();
            moved[80..88].copy_from_slice(&offset.to_le_bytes());
            assert!(read(&good, &moved, "w", &[3]), "{offset}");
        }
        // The wrong element type, and a truncated file.
        let mut int8 = bytes.clone();
        int8[68..72].copy_from_slice(&INT8.to_le_bytes());
        assert!(read(&good, &int8, "w", &[3]));
        assert!(read(&good, &bytes[..133], "w", &[3]));
        assert!(read(&good, &bytes[..100], "w", &[3]));
        // Values that are not numbers.
        assert!(read(&good, &file_with(&[1.0, f32::NAN, 0.0]), "w", &[3]));
    }

    #[test]
    fn another_program_is_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("model.mil"), "program(1.0)").expect("write");
        let error = Weights::load(dir.path()).err().expect("refused");
        assert!(error.to_string().contains("not the decoder"), "{error}");
        assert!(Weights::load(Path::new("/nonexistent/decoder.mlmodelc")).is_err());
    }
}
