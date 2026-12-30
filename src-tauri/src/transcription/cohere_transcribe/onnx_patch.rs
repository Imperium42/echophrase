// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! In-memory fix that lets the published fp16 encoder run on DirectML.
//!
//! The export has `allowzero=1` on 139 `Reshape` nodes that also use `-1`, a
//! combination DirectML rejects. No encoder tensor has a zero-sized dimension,
//! so `allowzero=0` means the same. Only those 139 bytes change; the file on
//! disk stays as published. See KNOWN_ISSUES.md ("DirectML: Reshape with
//! allowzero=1 fails").

use anyhow::{Result, anyhow, ensure};
use sha2::{Digest, Sha256};
use std::ops::Range;

/// SHA256 of `encoder-model.fp16.onnx` as published.
const PUBLISHED_SHA256: &str = "70d47974de55cf7de246c4937fee8d99f558718cad954cd9630f37fa01abb953";
const PATCHED_NODES: usize = 139;

/// Patch the published fp16 encoder in place. An error means the bytes are not
/// exactly the file this was tested with, and must not be loaded.
///
/// The patched bytes are not hashed again (it costs half a second or more per
/// load): the same input and the same count give the same output, which the
/// ignored test below checks on the real file.
pub fn patch_fp16_encoder(model: &mut [u8]) -> Result<()> {
    let sha256 = sha256(model);
    ensure!(
        sha256 == PUBLISHED_SHA256,
        "SHA256 of the fp16 encoder is {sha256}, expected {PUBLISHED_SHA256}"
    );
    let patched = clear_reshape_allowzero(model)?;
    ensure!(
        patched == PATCHED_NODES,
        "patched {patched} Reshape nodes, expected {PATCHED_NODES}"
    );
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// Protobuf field numbers from onnx.proto.
const MODEL_GRAPH: u64 = 7;
const GRAPH_NODE: u64 = 1;
const NODE_OP_TYPE: u64 = 4;
const NODE_ATTRIBUTE: u64 = 5;
const ATTRIBUTE_NAME: u64 = 1;
const ATTRIBUTE_INT: u64 = 3;

/// Set `allowzero` from 1 to 0 on every `Reshape` node of a serialized ONNX
/// model. Nothing is resized. Returns how many nodes changed.
fn clear_reshape_allowzero(model: &mut [u8]) -> Result<usize> {
    let mut offsets: Vec<usize> = Vec::new();
    for graph in values(model, 0..model.len(), MODEL_GRAPH)? {
        for node in values(model, graph, GRAPH_NODE)? {
            let is_reshape = values(model, node.clone(), NODE_OP_TYPE)?
                .into_iter()
                .any(|op_type| &model[op_type] == b"Reshape");
            if !is_reshape {
                continue;
            }
            for attribute in values(model, node, NODE_ATTRIBUTE)? {
                let is_allowzero = values(model, attribute.clone(), ATTRIBUTE_NAME)?
                    .into_iter()
                    .any(|name| &model[name] == b"allowzero");
                if is_allowzero {
                    let ints = values(model, attribute, ATTRIBUTE_INT)?;
                    offsets.extend(
                        ints.iter()
                            .filter(|v| model[(*v).clone()] == [1])
                            .map(|v| v.start),
                    );
                }
            }
        }
    }
    for &offset in &offsets {
        model[offset] = 0;
    }
    Ok(offsets.len())
}

/// Byte ranges of the values of field `wanted` in the message at `message`.
/// Other fields are skipped by their wire type.
fn values(bytes: &[u8], message: Range<usize>, wanted: u64) -> Result<Vec<Range<usize>>> {
    let mut found = Vec::new();
    let mut at = message.start;
    while at < message.end {
        let (key, start) = varint(bytes, at)?;
        let (start, end) = match key & 7 {
            0 => (start, varint(bytes, start)?.1),
            1 => (start, start + 8),
            2 => {
                let (length, start) = varint(bytes, start)?;
                let end = usize::try_from(length)
                    .ok()
                    .and_then(|length| start.checked_add(length))
                    .ok_or_else(|| anyhow!("field length overflow at byte {at}"))?;
                (start, end)
            }
            5 => (start, start + 4),
            wire_type => anyhow::bail!("unexpected wire type {wire_type} at byte {at}"),
        };
        ensure!(end <= message.end, "field at byte {at} is cut off");
        if key >> 3 == wanted {
            found.push(start..end);
        }
        at = end;
    }
    Ok(found)
}

/// Read a varint at `at`: its value and the offset after it.
fn varint(bytes: &[u8], at: usize) -> Result<(u64, usize)> {
    let mut value = 0u64;
    for (i, &byte) in bytes.iter().skip(at).take(10).enumerate() {
        value |= u64::from(byte & 0x7F) << (7 * i);
        if byte < 0x80 {
            return Ok((value, at + i + 1));
        }
    }
    Err(anyhow!("bad varint at byte {at}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A length-delimited field.
    fn field(number: u8, value: &[u8]) -> Vec<u8> {
        assert!(value.len() < 0x80);
        [&[number << 3 | 2, value.len() as u8], value].concat()
    }

    fn node(op_type: &str, attribute: &str, value: u8) -> Vec<u8> {
        let attribute = [
            field(1, attribute.as_bytes()),
            vec![3 << 3, value],
            // AttributeProto.type = INT, and a fixed32 field to skip.
            vec![0xA0, 0x01, 2, 2 << 3 | 5, 1, 1, 1, 1],
        ]
        .concat();
        let node = [
            field(1, b"input"),
            field(4, op_type.as_bytes()),
            field(5, &attribute),
        ]
        .concat();
        field(1, &node)
    }

    #[test]
    fn flips_only_allowzero_of_reshape_nodes() {
        let nodes = |first: u8| {
            [
                node("Reshape", "allowzero", first),
                node("Reshape", "allowzero", 0),
                node("Other", "allowzero", 1),
                node("Reshape", "axis", 1),
            ]
        };
        let encode = |first: u8| {
            let graph = [nodes(first).concat(), field(2, b"g")].concat();
            // The graph is longer than 127 bytes: two length bytes.
            let length = [graph.len() as u8 & 0x7F | 0x80, (graph.len() >> 7) as u8];
            [&[1 << 3, 10, 7 << 3 | 2][..], &length, &graph].concat()
        };
        let mut bytes = encode(1);
        assert_eq!(clear_reshape_allowzero(&mut bytes).unwrap(), 1);
        assert_eq!(bytes, encode(0));
        assert_eq!(clear_reshape_allowzero(&mut bytes).unwrap(), 0);
    }

    #[test]
    fn malformed_input_is_an_error_not_a_panic() {
        // Cut off, a length past the end, a group wire type, an endless varint.
        for bytes in [
            &[7 << 3 | 2][..],
            &[7 << 3 | 2, 50, 1],
            &[7 << 3 | 3],
            &[0xFF; 12],
            &[
                7 << 3 | 2,
                0xFF,
                0xFF,
                0xFF,
                0xFF,
                0xFF,
                0xFF,
                0xFF,
                0xFF,
                0xFF,
                1,
            ],
            &[2 << 3 | 5, 1],
        ] {
            assert!(clear_reshape_allowzero(&mut bytes.to_vec()).is_err());
        }
    }

    /// The whole patch on the published file. Skips when it is not on disk.
    #[test]
    #[ignore]
    fn the_real_encoder_patches_to_the_tested_bytes() {
        const PATCHED_SHA256: &str =
            "0194194dce5db36b412f3a399ca957b44b1d19aed5cfdd6f64ab895e01526f69";
        let path = crate::models::get_model_info("cohere-transcribe-2-nano")
            .and_then(|entry| entry.resolve_model_dir())
            .map(|dir| dir.join(crate::models::COHERE_TRANSCRIBE_FP16_ENCODER))
            .filter(|path| path.is_file());
        let Some(path) = path else {
            println!("SKIP: the fp16 encoder is not downloaded");
            return;
        };
        let mut model = std::fs::read(path).unwrap();
        patch_fp16_encoder(&mut model).unwrap();
        assert_eq!(sha256(&model), PATCHED_SHA256);
    }

    #[test]
    fn an_unknown_file_is_refused() {
        let error = patch_fp16_encoder(&mut [0u8; 16]).unwrap_err();
        assert!(format!("{error:#}").contains("SHA256"), "{error:#}");
    }
}
