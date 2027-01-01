// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Window planning for audio longer than one model window.
//!
//! Ported from FluidAudio (Apache-2.0,
//! <https://github.com/FluidInference/FluidAudio>), `ChunkProcessor.swift`:
//! `silenceAlignedChunkStarts`, `planWindows`, `speechEndSamples`,
//! `adaptiveSpeechRmsThreshold` and `hasQuietTail`, in the configuration the
//! v3 model runs with (no mel context, no warm-up prefix, end-aligned final
//! window). Translated from Swift to Rust and modified.
//!
//! Pure functions over the samples: no Core ML types, so all of it is
//! unit-testable. Every position is a sample index into the recording and
//! every window boundary is a multiple of one encoder frame.

/// Samples per encoder frame (80 ms at 16 kHz).
pub(super) const FRAME_SAMPLES: usize = 1280;
/// Fixed model input: 15 s.
pub(super) const MODEL_SAMPLES: usize = 240_000;
/// Audio one window covers: 187 frames, 14.96 s.
pub(super) const CHUNK_SAMPLES: usize = 239_360;
/// Audio two neighbouring windows both decode: 25 frames, 2 s.
pub(super) const OVERLAP_SAMPLES: usize = 32_000;
/// Distance between plain window starts: 162 frames, 12.96 s.
pub(super) const STRIDE_SAMPLES: usize = CHUNK_SAMPLES - OVERLAP_SAMPLES;
/// A window start may move to a pause, but never so far that it shares less
/// than 6 frames with the window before it.
pub(super) const MIN_OVERLAP_SAMPLES: usize = 6 * FRAME_SAMPLES;

/// How far either side of the plain start a pause is looked for: 4 s.
const SILENCE_SEARCH_FRAMES: usize = 50;
/// How far either side a quieter spot is accepted when there is no pause: 0.5 s.
const VALLEY_SEARCH_FRAMES: usize = 6;
/// Energy relative to the local median below which a spot counts as a pause.
const SILENCE_RATIO: f32 = 0.05;
/// Same, for a spot that is only quieter than its surroundings.
const VALLEY_RATIO: f32 = 0.35;

/// RMS below the quietest real speech (about -66 dBFS).
const SPEECH_RMS_FLOOR: f32 = 0.0005;
/// The old fixed speech gate (about -42 dBFS), now the upper bound.
const SPEECH_RMS_CEILING: f32 = 0.008;
const SPEECH_RMS_REFERENCE_SCALE: f32 = 0.3;
const SPEECH_RMS_REFERENCE_PERCENTILE: f64 = 0.75;
/// Frames of quiet a window must end with to count as ending in a pause.
const QUIET_TAIL_FRAMES: usize = 6;

/// One window of the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Window {
    /// First sample this window emits tokens for.
    pub start: usize,
    /// Real audio in front of `start` that is decoded with its tokens
    /// suppressed. Only the last window has it: a short last window is filled
    /// backwards with audio instead of zero padding.
    pub warmup: usize,
    /// One past the last sample fed to the model.
    pub audio_end: usize,
    pub is_last: bool,
}

impl Window {
    /// First sample fed to the model.
    pub(super) fn context_start(&self) -> usize {
        self.start - self.warmup
    }

    /// Global encoder frame of the model's frame 0.
    pub(super) fn decode_start_frame(&self) -> usize {
        self.context_start() / FRAME_SAMPLES
    }

    /// Global encoder frame where the fed audio ends.
    pub(super) fn end_frame(&self) -> usize {
        self.audio_end / FRAME_SAMPLES
    }

    /// Tokens before this global frame are decoded but not emitted.
    pub(super) fn emit_after_frame(&self) -> Option<usize> {
        (self.warmup > 0).then_some(self.start / FRAME_SAMPLES)
    }
}

fn mean_square(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32
}

fn rms(samples: &[f32]) -> f32 {
    mean_square(samples).sqrt()
}

/// Mean energy of the two frames centred on `center`, clamped to the file.
fn boundary_energy(samples: &[f32], center: usize) -> f32 {
    let start = center.saturating_sub(FRAME_SAMPLES);
    let end = samples.len().min(center + FRAME_SAMPLES);
    if end <= start {
        return 0.0;
    }
    mean_square(&samples[start..end])
}

struct Boundary {
    start: usize,
    score: f32,
    median: f32,
}

impl Boundary {
    fn is_below(&self, ratio: f32) -> bool {
        let threshold = if self.median > 0.0 {
            self.median * ratio
        } else {
            0.0
        };
        self.score <= threshold
    }
}

/// The quietest frame boundary within `radius` frames of `target_frame` that
/// is after `previous_start` and not after `latest_covered`.
fn best_boundary(
    samples: &[f32],
    target_frame: usize,
    radius: usize,
    previous_start: usize,
    latest_covered: usize,
    target_start: usize,
) -> Boundary {
    let lower = target_frame.saturating_sub(radius).max(1);
    let upper = ((samples.len() - 1) / FRAME_SAMPLES).min(target_frame + radius);

    let mut best_start = target_start;
    let mut best_score = f32::MAX;
    let mut scores = Vec::new();
    for frame in lower..=upper {
        let candidate = frame * FRAME_SAMPLES;
        if candidate <= previous_start || candidate > latest_covered {
            continue;
        }
        let score = boundary_energy(samples, candidate);
        scores.push(score);
        if score < best_score {
            best_score = score;
            best_start = candidate;
        }
    }
    if scores.is_empty() {
        return Boundary {
            start: target_start,
            score: f32::MAX,
            median: 0.0,
        };
    }
    scores.sort_by(f32::total_cmp);
    Boundary {
        start: best_start,
        score: best_score,
        median: scores[scores.len() / 2],
    }
}

/// Where each window starts. The plain layout is one start per stride; each
/// start moves to a pause within 4 s if there is one, else to a quieter spot
/// within 0.5 s, else stays put, so that seams fall between words when they can.
pub(super) fn window_starts(samples: &[f32]) -> Vec<usize> {
    let total = samples.len();
    let mut starts = vec![0];
    let mut previous = 0usize;
    let mut target = STRIDE_SAMPLES;

    while target < total {
        let target_frame = target / FRAME_SAMPLES;
        let latest_covered = previous + CHUNK_SAMPLES - MIN_OVERLAP_SAMPLES;
        let target_start = (target_frame * FRAME_SAMPLES)
            .max(previous + FRAME_SAMPLES)
            .min(latest_covered);

        let silence = best_boundary(
            samples,
            target_frame,
            SILENCE_SEARCH_FRAMES,
            previous,
            latest_covered,
            target_start,
        );
        let mut best = if silence.is_below(SILENCE_RATIO) {
            silence.start
        } else {
            let valley = best_boundary(
                samples,
                target_frame,
                VALLEY_SEARCH_FRAMES,
                previous,
                latest_covered,
                target_start,
            );
            if valley.is_below(VALLEY_RATIO) {
                valley.start
            } else {
                target_start
            }
        };
        if best <= previous {
            best = (previous + STRIDE_SAMPLES).min(total);
        }
        starts.push(best);
        previous = best;
        // The target keeps its own grid: it does not follow the moved start.
        target += STRIDE_SAMPLES;
    }
    starts
}

/// End of the last frame (walking back from the end of the file) that holds
/// anything above the speech floor. The whole length if nothing does.
pub(super) fn speech_end(samples: &[f32]) -> usize {
    let mut end = samples.len();
    while end > 0 {
        let frame_start = end.saturating_sub(FRAME_SAMPLES);
        if rms(&samples[frame_start..end]) >= SPEECH_RMS_FLOOR {
            return end;
        }
        end = frame_start;
    }
    samples.len()
}

/// Audio to put in front of a short last window so it is full of real audio.
fn last_window_warmup(start: usize, total: usize, speech_end: usize) -> usize {
    let is_last = start + CHUNK_SAMPLES >= total;
    let speech_end = speech_end.min(total);
    if !is_last || start == 0 || speech_end <= start {
        return 0;
    }
    let remaining = speech_end - start;
    // Frame-aligned so the suppression boundary is an exact frame.
    let fill = CHUNK_SAMPLES.saturating_sub(remaining) / FRAME_SAMPLES * FRAME_SAMPLES;
    let available = start / FRAME_SAMPLES * FRAME_SAMPLES;
    available.min(fill)
}

/// Every window to decode, in order. Windows follow [`window_starts`] and
/// keep striding after them until one reaches the end of the file; that one
/// is the last, is back-filled with earlier audio when short, and stops at
/// the last speech-bearing frame instead of inside trailing silence.
pub(super) fn plan_windows(samples: &[f32]) -> Vec<Window> {
    let total = samples.len();
    if total == 0 {
        return Vec::new();
    }
    let starts = window_starts(samples);
    let speech_end = speech_end(samples);

    let mut plan = Vec::new();
    let mut index = 0usize;
    let mut start = starts[0];
    while start < total {
        let is_last = start + CHUNK_SAMPLES >= total;
        let warmup = last_window_warmup(start, total, speech_end);
        let visible = (CHUNK_SAMPLES - warmup).max(FRAME_SAMPLES);
        let reaches_end = start + visible >= total;
        let chunk_end = if reaches_end { total } else { start + visible };
        let audio_end = if reaches_end {
            chunk_end.min(speech_end)
        } else {
            chunk_end
        };
        if audio_end <= start {
            // Nothing but silence is left.
            break;
        }
        plan.push(Window {
            start,
            warmup,
            audio_end,
            is_last,
        });
        if is_last {
            break;
        }
        index += 1;
        start = match starts.get(index) {
            Some(&next) => next,
            None => start + STRIDE_SAMPLES,
        };
    }
    plan
}

/// Speech level gate scaled to the recording: 0.3 times the 75th percentile
/// of per-frame RMS (digital-silence frames left out), kept between the floor
/// and the ceiling. An absolute gate would never fire on a quiet recording.
pub(super) fn adaptive_speech_threshold(samples: &[f32]) -> f32 {
    let (frames, _) = samples.as_chunks::<FRAME_SAMPLES>();
    let mut levels: Vec<f32> = frames
        .iter()
        .filter_map(|frame| {
            let sum: f32 = frame.iter().map(|s| s * s).sum();
            (sum > 0.0).then(|| (sum / frame.len() as f32).sqrt())
        })
        .collect();
    if levels.is_empty() {
        return SPEECH_RMS_CEILING;
    }
    levels.sort_by(f32::total_cmp);
    let index =
        (levels.len() - 1).min((levels.len() as f64 * SPEECH_RMS_REFERENCE_PERCENTILE) as usize);
    (levels[index] * SPEECH_RMS_REFERENCE_SCALE).clamp(SPEECH_RMS_FLOOR, SPEECH_RMS_CEILING)
}

/// Whether the last 6 frames of a window are all below the speech gate. The
/// model holds a sentence-final mark until the next speech starts, so a window
/// that ends in a pause has to be flushed or the mark is lost.
pub(super) fn has_quiet_tail(window: &[f32], threshold: f32) -> bool {
    if window.len() < QUIET_TAIL_FRAMES * FRAME_SAMPLES {
        return false;
    }
    // Whole frames counted from the end of the window.
    let (_, frames) = window.as_rchunks::<FRAME_SAMPLES>();
    frames
        .iter()
        .rev()
        .take(QUIET_TAIL_FRAMES)
        .all(|frame| rms(frame) < threshold)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic noise at a steady speech-like level.
    fn noise(len: usize, level: f32) -> Vec<f32> {
        let mut state = 0x2545_f491u32;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
            })
            .collect()
    }

    fn silence_at(samples: &mut [f32], center_sec: f64, half_width_sec: f64) {
        let from = ((center_sec - half_width_sec) * 16_000.0) as usize;
        let to = (((center_sec + half_width_sec) * 16_000.0) as usize).min(samples.len());
        samples[from..to].fill(0.0);
    }

    /// The invariants every plan must keep, whatever the audio.
    fn assert_plan_is_sound(samples: &[f32], plan: &[Window]) {
        let total = samples.len();
        let speech_end = speech_end(samples);
        assert!(!plan.is_empty());
        assert_eq!(plan[0].start, 0, "the first window starts the file");
        assert_eq!(plan[0].warmup, 0);
        for (i, window) in plan.iter().enumerate() {
            assert_eq!(
                window.start % FRAME_SAMPLES,
                0,
                "window {i} start on the frame grid"
            );
            assert_eq!(
                window.warmup % FRAME_SAMPLES,
                0,
                "window {i} warmup on the frame grid"
            );
            assert!(window.audio_end > window.start, "window {i} holds audio");
            assert!(window.audio_end <= total);
            let fed = window.audio_end - window.context_start();
            assert!(fed <= CHUNK_SAMPLES, "window {i} feeds {fed} samples");
            assert_eq!(
                window.is_last,
                i == plan.len() - 1,
                "only the final window is last"
            );
            if !window.is_last {
                assert_eq!(window.warmup, 0, "only the last window is back-filled");
                assert_eq!(fed, CHUNK_SAMPLES, "interior window {i} is full");
            }
        }
        for pair in plan.windows(2) {
            let (left, right) = (&pair[0], &pair[1]);
            assert!(right.start > left.start, "starts move forward");
            assert!(
                right.start + MIN_OVERLAP_SAMPLES <= left.audio_end,
                "windows at {} and {} overlap by less than 6 frames",
                left.start,
                right.start
            );
            assert!(
                left.audio_end - right.start <= CHUNK_SAMPLES - FRAME_SAMPLES,
                "a window must add new audio"
            );
        }
        // Emitted coverage has no hole: each window emits from its start, and
        // the next one starts before this one's audio ends.
        let last = plan[plan.len() - 1];
        assert!(
            last.audio_end >= speech_end,
            "speech up to its end is covered"
        );
    }

    #[test]
    fn geometry_matches_the_model() {
        assert_eq!(
            CHUNK_SAMPLES,
            (MODEL_SAMPLES - 160) / FRAME_SAMPLES * FRAME_SAMPLES
        );
        assert_eq!(CHUNK_SAMPLES / FRAME_SAMPLES, 187);
        assert_eq!(OVERLAP_SAMPLES / FRAME_SAMPLES, 25);
        assert_eq!(STRIDE_SAMPLES, 207_360);
    }

    #[test]
    fn steady_audio_gets_plain_strides() {
        // No pause and no valley anywhere: every start stays on the stride grid.
        let samples = noise(60 * 16_000, 0.1);
        let plan = plan_windows(&samples);
        assert_plan_is_sound(&samples, &plan);
        let starts: Vec<usize> = plan.iter().map(|w| w.start).collect();
        assert_eq!(starts, [0, 207_360, 414_720, 622_080, 829_440]);
        for pair in plan.windows(2) {
            if !pair[1].is_last {
                assert_eq!(pair[0].audio_end - pair[1].start, OVERLAP_SAMPLES);
            }
        }
    }

    #[test]
    fn plans_cover_all_audio_at_many_lengths() {
        for seconds in [
            15.1, 16.0, 27.9, 28.0, 30.0, 41.0, 60.0, 180.0, 240.0, 613.7,
        ] {
            let samples = noise((seconds * 16_000.0) as usize, 0.1);
            let plan = plan_windows(&samples);
            assert_plan_is_sound(&samples, &plan);
            assert_eq!(
                plan.last().unwrap().audio_end,
                samples.len(),
                "{seconds} s reaches the end"
            );
        }
    }

    #[test]
    fn a_start_moves_to_a_nearby_pause() {
        let mut samples = noise(40 * 16_000, 0.1);
        // The plain second start is 12.96 s. Put a pause 2 s before it.
        silence_at(&mut samples, 10.96, 0.3);
        let plan = plan_windows(&samples);
        assert_plan_is_sound(&samples, &plan);
        let start_sec = plan[1].start as f64 / 16_000.0;
        assert!(
            (10.66..=11.26).contains(&start_sec),
            "second window starts at {start_sec} s"
        );
    }

    #[test]
    fn a_far_pause_is_ignored() {
        let mut samples = noise(40 * 16_000, 0.1);
        silence_at(&mut samples, 6.0, 0.3); // nearly 7 s from the plain start
        let plan = plan_windows(&samples);
        assert_plan_is_sound(&samples, &plan);
        assert_eq!(plan[1].start, STRIDE_SAMPLES);
    }

    #[test]
    fn a_short_last_window_is_back_filled() {
        // 30 s: the plain last window would hold 4.08 s of audio and 10.9 s of padding.
        let samples = noise(30 * 16_000, 0.1);
        let plan = plan_windows(&samples);
        assert_plan_is_sound(&samples, &plan);
        let last = plan.last().unwrap();
        assert_eq!(last.start, 414_720);
        assert!(last.warmup > 0);
        // Filled to within one frame of a whole window.
        let fed = last.audio_end - last.context_start();
        assert!(
            fed > CHUNK_SAMPLES - FRAME_SAMPLES && fed <= CHUNK_SAMPLES,
            "fed {fed}"
        );
        assert_eq!(last.emit_after_frame(), Some(last.start / FRAME_SAMPLES));
        assert_eq!(
            last.decode_start_frame(),
            (last.start - last.warmup) / FRAME_SAMPLES
        );
        assert_eq!(plan[0].emit_after_frame(), None);
    }

    #[test]
    fn trailing_silence_is_not_decoded() {
        let mut samples = noise(34 * 16_000, 0.1);
        let speech_stops = 31 * 16_000;
        samples[speech_stops..].fill(0.0);
        assert_eq!(
            speech_end(&samples),
            speech_stops + FRAME_SAMPLES - speech_stops % FRAME_SAMPLES
        );
        let plan = plan_windows(&samples);
        let last = plan.last().unwrap();
        assert!(last.is_last);
        assert!(last.audio_end >= speech_stops, "no speech is cut");
        assert!(
            last.audio_end < speech_stops + 2 * FRAME_SAMPLES,
            "the silent tail is left out"
        );
    }

    #[test]
    fn a_silent_file_keeps_its_layout() {
        let samples = vec![0.0; 40 * 16_000];
        assert_eq!(speech_end(&samples), samples.len());
        let plan = plan_windows(&samples);
        assert_plan_is_sound(&samples, &plan);
    }

    #[test]
    fn speech_gate_follows_the_recording_level() {
        assert_eq!(
            adaptive_speech_threshold(&vec![0.0; 32_000]),
            SPEECH_RMS_CEILING
        );
        assert_eq!(
            adaptive_speech_threshold(&noise(32_000, 0.5)),
            SPEECH_RMS_CEILING
        );
        assert_eq!(
            adaptive_speech_threshold(&noise(32_000, 0.0001)),
            SPEECH_RMS_FLOOR
        );
        let quiet = adaptive_speech_threshold(&noise(32_000, 0.01));
        assert!(
            quiet > SPEECH_RMS_FLOOR && quiet < SPEECH_RMS_CEILING,
            "{quiet}"
        );
    }

    #[test]
    fn quiet_tail_needs_six_quiet_frames() {
        let mut window = noise(20 * FRAME_SAMPLES, 0.1);
        assert!(!has_quiet_tail(&window, 0.008));
        let len = window.len();
        window[len - 6 * FRAME_SAMPLES..].fill(0.0);
        assert!(has_quiet_tail(&window, 0.008));
        window[len - 5 * FRAME_SAMPLES - 10] = 0.9; // one loud sample in the sixth frame back
        assert!(!has_quiet_tail(&window, 0.008));
        assert!(
            !has_quiet_tail(&[0.0; 5 * FRAME_SAMPLES], 0.008),
            "too short to tell"
        );
    }
}
