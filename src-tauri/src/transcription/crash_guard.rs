// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Do not auto-load a model that took the whole app down last time.
//!
//! A bad model (a custom import above all) can crash inside native ONNX Runtime
//! or GPU driver code. No Rust error handling sees that: the process is gone,
//! and the next start would load the same model and die again.
//!
//! So a marker file names the model while it is being loaded ([`begin`]) and is
//! cleared when that ends in any way the process survives, an error included. A
//! marker found at startup means the app died in between: that model is
//! *blocked* until the user picks "Try Again" ([`allow`]). Blocked models stay
//! in the file, so ignoring the prompt and restarting is safe too.
//!
//! Every deliberate exit (and update install) calls [`clear_in_flight`], so quitting while a model
//! loads does not count as a crash. A power cut or a killed process does; the
//! prompt says "closed unexpectedly", not "crashed", for that reason.
//!
//! Inactive until [`init`] runs, so tests and tools never write the file.

use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

/// Start of the error a blocked model returns. The frontend matches on it
/// (`stores/modelLoadBlock.ts`), so keep the two in step.
pub const BLOCKED_ERROR: &str = "MODEL_LOAD_BLOCKED";

const MARKER_FILE: &str = "model-loading.json";

/// A model by id and, for custom imports (which all share the id "custom"), by
/// folder, so importing a different model is not blocked by the bad one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    pub id: String,
    pub path: Option<String>,
}

impl ModelRef {
    /// The model `id`, with the current custom import's folder if it is one.
    pub fn from_settings(id: &str, settings: &crate::settings::AppSettings) -> Self {
        Self {
            id: id.to_string(),
            path: (id == "custom")
                .then(|| settings.custom_model_path.clone())
                .flatten(),
        }
    }
}

struct Guard {
    file: PathBuf,
    /// Took the app down in an earlier run; not loaded until allowed.
    blocked: Vec<ModelRef>,
    /// Being loaded right now.
    in_flight: Vec<ModelRef>,
}

impl Guard {
    fn open(dir: &Path) -> Self {
        let file = dir.join(MARKER_FILE);
        let blocked = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            blocked,
            in_flight: Vec::new(),
        }
    }

    /// Best-effort: a marker that cannot be written must not stop dictation.
    fn save(&self) {
        let models: Vec<&ModelRef> = self.blocked.iter().chain(&self.in_flight).collect();
        let result = if models.is_empty() {
            match std::fs::remove_file(&self.file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        } else {
            serde_json::to_vec(&models)
                .map_err(std::io::Error::other)
                .and_then(|json| std::fs::write(&self.file, json))
        };
        if let Err(e) = result {
            log::warn!("[crash_guard] could not update {:?}: {e}", self.file);
        }
    }

    fn begin(&mut self, model: &ModelRef) -> Result<(), String> {
        if self.blocked.contains(model) {
            return Err(blocked_message(&model.id));
        }
        self.in_flight.push(model.clone());
        self.save();
        Ok(())
    }

    fn end(&mut self, model: &ModelRef) {
        if let Some(i) = self.in_flight.iter().position(|m| m == model) {
            self.in_flight.remove(i);
            self.save();
        }
    }

    fn allow(&mut self, model: &ModelRef) {
        self.blocked.retain(|m| m != model);
        self.save();
    }

    fn clear_in_flight(&mut self) {
        if !self.in_flight.is_empty() {
            self.in_flight.clear();
            self.save();
        }
    }
}

/// Also what a CLI or MCP caller sees, so it says what to do next.
fn blocked_message(id: &str) -> String {
    format!(
        "{BLOCKED_ERROR}: Echophrase closed unexpectedly while loading the model '{id}' last \
         time, so it was not loaded. Open Echophrase to try it again or choose another model."
    )
}

static GUARD: Mutex<Option<Guard>> = Mutex::new(None);

/// Read what an earlier run left behind. Call once, before any model loads.
pub fn init(dir: &Path) {
    *GUARD.lock() = Some(Guard::open(dir));
}

/// Marks a model as being loaded until dropped.
#[derive(Debug)]
pub struct LoadMarker(ModelRef);

impl Drop for LoadMarker {
    fn drop(&mut self) {
        if let Some(guard) = GUARD.lock().as_mut() {
            guard.end(&self.0);
        }
    }
}

/// Hold the returned marker for as long as `model` could crash the process.
/// Errors, without touching the model, when it is blocked.
pub fn begin(model: &ModelRef) -> Result<LoadMarker, String> {
    if let Some(guard) = GUARD.lock().as_mut() {
        guard.begin(model)?;
    }
    Ok(LoadMarker(model.clone()))
}

pub fn is_blocked(model: &ModelRef) -> bool {
    GUARD
        .lock()
        .as_ref()
        .is_some_and(|guard| guard.blocked.contains(model))
}

/// "Try Again": the next load may run. If it crashes too, it is blocked again.
pub fn allow(model: &ModelRef) {
    if let Some(guard) = GUARD.lock().as_mut() {
        guard.allow(model);
    }
}

/// The app is exiting on purpose: whatever is loading did not crash it.
pub fn clear_in_flight() {
    // try_lock: this runs on exit paths, which must never wait on a stuck thread.
    if let Some(mut guard) = GUARD.try_lock_for(std::time::Duration::from_millis(200))
        && let Some(guard) = guard.as_mut()
    {
        guard.clear_in_flight();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, path: Option<&str>) -> ModelRef {
        ModelRef {
            id: id.to_string(),
            path: path.map(str::to_string),
        }
    }

    #[test]
    fn a_load_that_ends_leaves_nothing_behind() {
        let dir = tempfile::tempdir().expect("temp dir");
        let bad = model("custom", Some("a"));
        let mut guard = Guard::open(dir.path());
        guard.begin(&bad).expect("not blocked");
        assert!(dir.path().join(MARKER_FILE).exists());
        guard.end(&bad);
        assert!(!dir.path().join(MARKER_FILE).exists());
        assert!(Guard::open(dir.path()).blocked.is_empty());
    }

    #[test]
    fn a_load_that_never_ended_is_blocked_until_allowed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let bad = model("custom", Some("a"));
        Guard::open(dir.path()).begin(&bad).expect("not blocked");

        // Restarting without answering the prompt keeps it blocked.
        for _ in 0..2 {
            let error = Guard::open(dir.path()).begin(&bad).expect_err("blocked");
            assert!(error.starts_with(BLOCKED_ERROR));
        }

        // Try Again, and it crashes again: blocked again.
        let mut guard = Guard::open(dir.path());
        guard.allow(&bad);
        guard.begin(&bad).expect("allowed");
        assert!(Guard::open(dir.path()).begin(&bad).is_err());

        // Try Again, and it loads: forgotten.
        let mut guard = Guard::open(dir.path());
        guard.allow(&bad);
        guard.begin(&bad).expect("allowed");
        guard.end(&bad);
        assert!(Guard::open(dir.path()).begin(&bad).is_ok());
    }

    #[test]
    fn other_models_still_load_and_do_not_unblock_the_bad_one() {
        let dir = tempfile::tempdir().expect("temp dir");
        let bad = model("custom", Some("a"));
        Guard::open(dir.path()).begin(&bad).expect("not blocked");

        let mut guard = Guard::open(dir.path());
        for good in [
            model("parakeet-tdt-0.6b-v3", None),
            model("custom", Some("b")),
        ] {
            guard.begin(&good).expect("a different model");
            guard.end(&good);
        }
        assert!(Guard::open(dir.path()).begin(&bad).is_err());
    }

    #[test]
    fn quitting_mid_load_is_not_a_crash() {
        let dir = tempfile::tempdir().expect("temp dir");
        let slow = model("qwen3-asr-0.6b", None);
        let mut guard = Guard::open(dir.path());
        guard.begin(&slow).expect("not blocked");
        guard.clear_in_flight();
        assert!(Guard::open(dir.path()).begin(&slow).is_ok());
    }

    #[test]
    fn a_damaged_marker_file_blocks_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(MARKER_FILE), b"{ half").expect("write");
        assert!(Guard::open(dir.path()).blocked.is_empty());
    }

    const CRASH_DIR_ENV: &str = "ECHOPHRASE_CRASH_GUARD_TEST_DIR";

    /// Not a test by itself: the process `a_real_process_abort_is_detected` kills.
    #[test]
    fn crash_child() {
        let Some(dir) = std::env::var_os(CRASH_DIR_ENV) else {
            return;
        };
        init(Path::new(&dir));
        let _marker = begin(&model("custom", Some("a"))).expect("not blocked");
        std::process::abort();
    }

    #[test]
    fn a_real_process_abort_is_detected() {
        let dir = tempfile::tempdir().expect("temp dir");
        let status = std::process::Command::new(std::env::current_exe().expect("test exe"))
            .args([
                "--exact",
                "transcription::crash_guard::tests::crash_child",
                "--nocapture",
            ])
            .env(CRASH_DIR_ENV, dir.path())
            .stderr(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .status()
            .expect("run child");
        assert!(!status.success());
        assert!(
            Guard::open(dir.path())
                .begin(&model("custom", Some("a")))
                .is_err()
        );
    }
}
