// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Tests that need no model files. The comparison with the Core ML decoder
//! on real audio is in `coreml_cohere/tests.rs`.

use super::*;

/// Repeatable numbers in -1..1.
fn noise(len: usize, seed: u32) -> Vec<f32> {
    let mut state = seed.wrapping_mul(0x9E37_79B9) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        })
        .collect()
}

/// A matrix of `rows` by `cols` random bytes with a scale per row.
fn matrix(rows: usize, cols: usize) -> Weights {
    let bytes = noise(rows * cols, 7)
        .iter()
        .map(|&x| (x * 127.0) as i8 as u8)
        .collect();
    let scale = (0..rows).map(|row| 0.001 + row as f32 * 1e-5).collect();
    Weights::of_matrix(rows, cols, bytes, scale)
}

/// `matrix * x` in double precision.
fn exact(weights: &Weights, x: &[f32]) -> Vec<f64> {
    let matrix = &weights.embedding;
    (0..matrix.rows)
        .map(|row| {
            let sum: f64 = weights
                .row(matrix, row)
                .iter()
                .zip(x)
                .map(|(&w, &x)| f64::from(w as i8) * f64::from(x))
                .sum();
            sum * f64::from(matrix.scale[row])
        })
        .collect()
}

#[test]
fn quantized_products_are_close_to_the_exact_ones() {
    // Odd sizes: the kernel's tail and the leftover rows are part of it.
    let (rows, cols) = (37, 1000);
    let weights = matrix(rows, cols);
    let pool = Pool::new(3).expect("pool");
    for vectors in 1..=6 {
        // One vector much larger than the others: each has its own step.
        let mut x = noise(vectors * cols, 11);
        x[..cols].iter_mut().for_each(|value| *value *= 300.0);
        let mut quantized = Quantized::default();
        quantized.fill(&x, cols).expect("fill");
        let (mut by_row, mut out) = (Vec::new(), Vec::new());
        project(
            &weights,
            &pool,
            &weights.embedding,
            &quantized,
            &mut by_row,
            &mut out,
        )
        .expect("project");
        assert_eq!(out.len(), vectors * rows);
        for (vector, x) in x.chunks_exact(cols).enumerate() {
            let largest = x.iter().fold(0f32, |max, value| max.max(value.abs()));
            for (row, exact) in exact(&weights, x).into_iter().enumerate() {
                // Each of `cols` values is off by at most half a step.
                let bound = f64::from(largest) / 32767.0 / 2.0
                    * (cols * 127) as f64
                    * f64::from(weights.embedding.scale[row]);
                let got = f64::from(out[vector * rows + row]);
                assert!(
                    (got - exact).abs() <= bound + exact.abs() * 1e-6,
                    "{vectors} vectors, vector {vector}, row {row}: {got} for {exact}"
                );
            }
        }
    }
}

#[test]
fn a_vector_gets_the_same_result_alone_and_in_a_batch() {
    let (rows, cols) = (37, 1000);
    let weights = matrix(rows, cols);
    let x = noise(5 * cols, 3);
    let run = |threads: usize, x: &[f32]| {
        let pool = Pool::new(threads).expect("pool");
        let mut quantized = Quantized::default();
        quantized.fill(x, cols).expect("fill");
        let (mut by_row, mut out) = (Vec::new(), Vec::new());
        project(
            &weights,
            &pool,
            &weights.embedding,
            &quantized,
            &mut by_row,
            &mut out,
        )
        .expect("project");
        out
    };
    let together = run(4, &x);
    for (vector, alone) in x.chunks_exact(cols).enumerate() {
        for threads in [1, 2, 5] {
            // Bit for bit: the sums are integers.
            assert_eq!(
                run(threads, alone),
                together[vector * rows..(vector + 1) * rows],
                "vector {vector}, {threads} threads"
            );
        }
    }
}

#[test]
fn quantizing_refuses_values_that_are_not_numbers() {
    let mut quantized = Quantized::default();
    assert!(quantized.fill(&[1.0, f32::NAN, 0.5, 0.0], 4).is_err());
    assert!(quantized.fill(&[1.0, f32::INFINITY, 0.5, 0.0], 4).is_err());
    // All zeros is a vector like any other.
    quantized.fill(&[0.0; 4], 4).expect("zeros");
    assert_eq!(quantized.step, [0.0]);
}

#[test]
fn norm_gives_a_vector_the_length_of_its_gain() {
    let x = noise(HEAD, 5);
    let mut out = [0f32; HEAD];
    norm(&x, &[1.0; HEAD], HEAD_GAIN, &mut out);
    let length = out.iter().map(|v| f64::from(v * v)).sum::<f64>().sqrt();
    assert!((length - f64::from(HEAD_GAIN)).abs() < 0.01, "{length}");
    // The scale of the input does not matter, and zero stays zero.
    let scaled: Vec<f32> = x.iter().map(|v| v * 1000.0).collect();
    let mut again = [0f32; HEAD];
    norm(&scaled, &[1.0; HEAD], HEAD_GAIN, &mut again);
    for (a, b) in out.iter().zip(&again) {
        assert!((a - b).abs() < 1e-3, "{a} {b}");
    }
    norm(&[0.0; HEAD], &[1.0; HEAD], HEAD_GAIN, &mut out);
    assert_eq!(out, [0.0; HEAD]);
}

#[test]
fn rotation_turns_pairs_and_keeps_lengths() {
    let x: [f32; HEAD] = noise(HEAD, 9).try_into().expect("head");
    let mut out = [0f32; HEAD];
    rotate(&x, &[1.0; HEAD], &[0.0; HEAD], &mut out);
    assert_eq!(out, x, "no turn");
    // A quarter turn: (a, b) becomes (-b, a).
    rotate(&x, &[0.0; HEAD], &[1.0; HEAD], &mut out);
    for at in 0..HEAD / 2 {
        assert_eq!((out[at], out[at + HEAD / 2]), (-x[at + HEAD / 2], x[at]));
    }
}

#[test]
fn attention_averages_the_values_by_score() {
    let keys = [vec![0.0; HEAD], vec![1.0; HEAD], vec![0.0; HEAD]].concat();
    let values = [vec![1.0; HEAD], vec![2.0; HEAD], vec![6.0; HEAD]].concat();
    let mut out = [0f32; HEAD];
    // No preference: the mean.
    attend(&[0.0; HEAD], &keys, &values, &mut out);
    assert!(out.iter().all(|v| (v - 3.0).abs() < 1e-6), "{out:?}");
    // A strong preference for the second key: its value.
    attend(&[1.0; HEAD], &keys, &values, &mut out);
    assert!(out.iter().all(|v| (v - 2.0).abs() < 1e-6), "{out:?}");
    // Scores 0, ln 2, 0: weights 1/4, 1/2, 1/4.
    let query = [std::f32::consts::LN_2 / HEAD as f32; HEAD];
    attend(&query, &keys, &values, &mut out);
    assert!(out.iter().all(|v| (v - 2.75).abs() < 1e-5), "{out:?}");
    // The same from Float16 storage, as the audio side is kept.
    let f16 = |values: &[f32]| -> Vec<u16> {
        values
            .iter()
            .map(|&v| half::f16::from_f32(v).to_bits())
            .collect()
    };
    let mut from_f16 = [0f32; HEAD];
    attend(&query, &f16(&keys), &f16(&values), &mut from_f16);
    assert_eq!(from_f16, out);
}

#[test]
fn audio_keeps_the_real_frames_and_refuses_bad_input() {
    let stored = 5;
    let array: Vec<u16> = (0..HEADS * stored * HEAD)
        .map(|i| (i / HEAD) as u16)
        .collect();
    let layers = vec![(&array[..], &array[..]); LAYERS];
    let audio = Audio::from_f16(&layers, stored, 2).expect("audio");
    assert_eq!(audio.keys[0].len(), HEADS * 2 * HEAD);
    // Head 1 starts at stored frame 5, right after head 0's two real frames.
    assert_eq!(audio.keys[0][2 * HEAD], 5);

    assert!(Audio::from_f16(&layers, stored, 0).is_err(), "no frames");
    assert!(
        Audio::from_f16(&layers, stored, 6).is_err(),
        "too many frames"
    );
    assert!(
        Audio::from_f16(&layers[..3], stored, 2).is_err(),
        "a layer short"
    );
    assert!(
        Audio::from_f16(&layers, stored + 1, 2).is_err(),
        "wrong size"
    );
    let mut broken = array.clone();
    broken[7] = half::f16::NAN.to_bits();
    let layers = vec![(&broken[..], &array[..]); LAYERS];
    assert!(Audio::from_f16(&layers, stored, 2).is_err(), "not a number");
}

#[test]
fn a_stream_refuses_a_prompt_it_cannot_decode() {
    let decoder = Decoder {
        weights: matrix(4, 16),
        pool: Pool::new(1).expect("pool"),
        scratch: Scratch::default(),
        delay: std::time::Duration::ZERO,
    };
    let audio = || {
        let array = vec![0u16; HEADS * HEAD];
        Audio::from_f16(&[(&array[..], &array[..]); LAYERS], 1, 1).expect("audio")
    };
    assert!(decoder.start(audio(), &[]).is_err(), "empty");
    assert!(decoder.start(audio(), &[-1]).is_err(), "negative");
    assert!(
        decoder.start(audio(), &[VOCAB as i64]).is_err(),
        "past the end"
    );
    assert!(
        decoder.start(audio(), &[0; MAX_SLOTS + 1]).is_err(),
        "too long"
    );
    decoder.start(audio(), &[0, 5, 7]).expect("a prompt");
}
