// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! `[stop timing]` diagnostics: where the time goes between the stop command
//! and the paste keystroke.
//!
//! One trace is alive per recording stop. [`begin`] starts it, each stage calls
//! [`mark`] when it finishes, and [`finish`] logs a single summary line:
//!
//! ```text
//! [stop timing] audio=4.4s total=212ms begun_unix_ms=1796090667390 | recorder_lock=0 ... inference=180
//! ```
//!
//! Each stage number is the time spent since the previous mark, in milliseconds.
//! The wall-clock stamps (`begun_unix_ms` here, `sent_unix_ms` on the paste
//! line) let the bench harness line a recording up with its own key-release
//! and text-arrival times, which covers the stages Rust cannot see (hotkey
//! event to command, keystroke to text).
//! [`mark`] is a no-op when no trace is active, so shared code (the ONNX
//! backend, also used by open mic and file transcription) can call it freely.
//!
//! The paste keystroke is a separate command invoked from the frontend, so it
//! logs its own line; [`since_stop_returned`] gives it the frontend gap.
//! Compare runs with `scripts/bench/e2e_latency.py`.

use parking_lot::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Trace {
    started: Instant,
    started_wall: SystemTime,
    marks: Vec<(&'static str, Instant)>,
}

static TRACE: Mutex<Option<Trace>> = Mutex::new(None);
static LAST_RETURN: Mutex<Option<Instant>> = Mutex::new(None);

/// A paste later than this after the stop command returned is not part of the
/// same dictation (eg a manual paste from history), so no gap is reported.
const MAX_PASTE_GAP: Duration = Duration::from_secs(10);

/// Start a trace for one recording stop, replacing any unfinished one.
pub fn begin() {
    *TRACE.lock() = Some(Trace {
        started: Instant::now(),
        started_wall: SystemTime::now(),
        marks: Vec::new(),
    });
}

/// Milliseconds since the Unix epoch (0 if the clock is before it).
pub fn unix_ms(at: SystemTime) -> u128 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since_epoch| since_epoch.as_millis())
}

/// Record that `stage` just finished. No-op without an active trace.
pub fn mark(stage: &'static str) {
    if let Some(trace) = TRACE.lock().as_mut() {
        trace.marks.push((stage, Instant::now()));
    }
}

/// End the trace and log the summary line. `audio_samples` is the length of
/// the 16 kHz mono recording.
pub fn finish(audio_samples: usize) {
    let now = Instant::now();
    *LAST_RETURN.lock() = Some(now);
    if let Some(trace) = TRACE.lock().take() {
        log::info!("{}", format_summary(&trace, now, audio_samples));
    }
}

/// Time since the last stop command returned, for the paste log line.
/// `None` when no recent stop exists. Consumed on read.
pub fn since_stop_returned() -> Option<Duration> {
    let returned = LAST_RETURN.lock().take()?;
    Some(returned.elapsed()).filter(|gap| *gap <= MAX_PASTE_GAP)
}

fn format_summary(trace: &Trace, finished: Instant, audio_samples: usize) -> String {
    let audio_secs = audio_samples as f32 / echo_audio::TARGET_SAMPLE_RATE as f32;
    let total_ms = finished.duration_since(trace.started).as_millis();
    let stages: Vec<String> = trace
        .marks
        .iter()
        .scan(trace.started, |previous, (stage, at)| {
            let spent_ms = at.duration_since(*previous).as_millis();
            *previous = *at;
            Some(format!("{stage}={spent_ms}"))
        })
        .collect();
    format!(
        "[stop timing] audio={audio_secs:.1}s total={total_ms}ms begun_unix_ms={} | {}",
        unix_ms(trace.started_wall),
        stages.join(" ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_reports_time_spent_per_stage_not_cumulative() {
        let started = Instant::now();
        let trace = Trace {
            started,
            started_wall: UNIX_EPOCH + Duration::from_millis(1_500),
            marks: vec![
                ("capture_stopped", started + Duration::from_millis(5)),
                ("inference", started + Duration::from_millis(205)),
            ],
        };

        let line = format_summary(&trace, started + Duration::from_millis(210), 16_000 * 3);

        assert_eq!(
            line,
            "[stop timing] audio=3.0s total=210ms begun_unix_ms=1500 | capture_stopped=5 inference=200"
        );
    }

    #[test]
    fn summary_without_marks_still_reports_the_total() {
        let started = Instant::now();
        let trace = Trace {
            started,
            started_wall: UNIX_EPOCH,
            marks: Vec::new(),
        };

        let line = format_summary(&trace, started + Duration::from_millis(7), 0);

        assert_eq!(
            line,
            "[stop timing] audio=0.0s total=7ms begun_unix_ms=0 | "
        );
    }
}
