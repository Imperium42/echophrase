// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Accelerated variants: the same model in the platform's own format, run on
//! the GPU or Neural Engine where the ONNX path runs on the CPU.
//!
//! One rule for every model: a variant is a Model Update
//! (`models/updates.rs`), so its files are only ever downloaded after the user
//! says yes (ADR 0025). When they are on disk and the chosen execution provider
//! uses them, the model's normal backend asks here first:
//!
//! - [`preload`] and [`transcribe`] return `None` when there is no variant for
//!   this model here, and the caller carries on with its own (ONNX) path.
//! - A variant that fails (or panics) while loading or transcribing is dropped for the rest of
//!   the session and the same `None` is returned, so a broken GPU path costs
//!   one log line, never a failed dictation. [`unload`] (a model reload) lets
//!   it try again.
//!
//! Today's variants are Parakeet TDT 0.6B v3 (`coreml_parakeet`) and Cohere
//! Transcribe 2 Nano (`coreml_cohere`), both on Apple Core ML. A new one is a new arm in `loader` plus its
//! `ModelUpdate` entry, and its backend asking here first.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;

/// A loaded variant. One thread at a time (the cache mutex serialises calls).
trait Variant: Send {
    fn transcribe(&mut self, samples: &[f32]) -> anyhow::Result<String>;
    /// Where it runs, for logs.
    fn runs_on(&self) -> &'static str;
}

struct Loaded {
    model_id: String,
    variant: Box<dyn Variant>,
}

static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

/// Set when a variant failed this session: stay on the normal path.
static FAILED: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "macos")]
impl Variant for super::coreml_cohere::CoreMlCohere {
    fn transcribe(&mut self, samples: &[f32]) -> anyhow::Result<String> {
        super::cohere_transcribe::transcribe_with_settings(self, samples)
    }
    fn runs_on(&self) -> &'static str {
        "Core ML (encoder on the GPU, decoder on the CPU)"
    }
}

#[cfg(target_os = "macos")]
impl Variant for super::coreml_parakeet::CoreMlParakeet {
    fn transcribe(&mut self, samples: &[f32]) -> anyhow::Result<String> {
        self.transcribe_samples(samples)
    }
    fn runs_on(&self) -> &'static str {
        "Core ML (GPU)"
    }
}

/// Loads a variant from the folder its files were downloaded to, warmed up, so
/// the load pays the first-run setup and not the first dictation.
#[cfg(target_os = "macos")]
type Loader = fn(&std::path::Path) -> anyhow::Result<Box<dyn Variant>>;

/// The engine for `model_id`'s variant. Every `ModelUpdate` with a `source`
/// needs one here (a test checks it).
#[cfg(target_os = "macos")]
fn loader(model_id: &str) -> Option<Loader> {
    match model_id {
        "parakeet-tdt-0.6b-v3" => Some(load_parakeet),
        "cohere-transcribe-2-nano" => Some(load_cohere),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn load_parakeet(dir: &std::path::Path) -> anyhow::Result<Box<dyn Variant>> {
    use super::coreml_parakeet::{CoreMlParakeet, EncoderUnits};
    // The GPU measured faster than the Neural Engine warm (30 s clip:
    // 119 ms vs 135 ms) and loads in 4 s where the Neural Engine takes 11.
    let mut engine = CoreMlParakeet::load(dir, EncoderUnits::Gpu)?;
    engine.warm_up()?;
    Ok(Box::new(engine))
}

#[cfg(target_os = "macos")]
fn load_cohere(dir: &std::path::Path) -> anyhow::Result<Box<dyn Variant>> {
    // The repo keeps several builds; ours is in `q8`.
    let mut engine = super::coreml_cohere::CoreMlCohere::load(&dir.join("q8"))?;
    engine.warm_up()?;
    Ok(Box::new(engine))
}

/// Load `model_id`'s variant, or `None` when it has none that applies here
/// (not this platform, files not downloaded, or the user chose the CPU).
fn load_variant(model_id: &str) -> Option<anyhow::Result<Box<dyn Variant>>> {
    #[cfg(target_os = "macos")]
    {
        let load = loader(model_id)?;
        let provider = super::onnx_backend::get_preferred_provider();
        let dir = crate::models::updates::installed_coreml_dir(model_id, provider)?;
        Some(load(&dir))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = model_id;
        None
    }
}

/// Make sure `model_id`'s variant is the loaded one. `None`: use the normal path.
fn ensure_loaded<'a>(slot: &'a mut Option<Loaded>, model_id: &str) -> Option<&'a mut Loaded> {
    if FAILED.load(Ordering::SeqCst) {
        *slot = None;
        return None;
    }
    // Asked on every call, not only at load: when the user switches to the CPU
    // the loaded variant must stop being used, or the badge and the loader
    // would disagree until the next reload.
    if !applies(model_id) {
        *slot = None;
        return None;
    }
    if slot.as_ref().is_none_or(|l| l.model_id != model_id) {
        *slot = None;
        let started = std::time::Instant::now();
        match guarded(|| load_variant(model_id).transpose()).transpose()? {
            Ok(variant) => {
                log::info!(
                    "[Accelerated] {} loaded on {} in {:.2}s",
                    model_id,
                    variant.runs_on(),
                    started.elapsed().as_secs_f64()
                );
                *slot = Some(Loaded {
                    model_id: model_id.to_string(),
                    variant,
                });
            }
            Err(e) => {
                give_up(model_id, "load", &e);
                return None;
            }
        }
    }
    slot.as_mut()
}

/// Whether `model_id` has a variant that the chosen provider uses right now.
fn applies(model_id: &str) -> bool {
    #[cfg(test)]
    if model_id == tests::FAKE_MODEL {
        return true;
    }
    let provider = super::onnx_backend::get_preferred_provider();
    crate::models::updates::installed_coreml_dir(model_id, provider).is_some()
}

/// Whether the model's own (CPU) files are on disk to fall back to.
fn has_cpu_copy(model_id: &str) -> bool {
    #[cfg(test)]
    if model_id == tests::FAKE_MODEL {
        return tests::FAKE_HAS_CPU_COPY.load(Ordering::SeqCst);
    }
    crate::models::get_model_info(model_id).is_some_and(|entry| entry.own_files_downloaded())
}

/// Run an engine call, with a panic in it as an `Err`. The engine may be left
/// half-updated, so the caller drops it on any error. Works in release builds
/// only while the profile unwinds, which `lib.rs` checks at compile time.
fn guarded<T>(call: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    catch_unwind(AssertUnwindSafe(call))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("the engine panicked")))
}

fn give_up(model_id: &str, step: &str, error: &anyhow::Error) {
    // With the model's own files deleted (Settings > Optimization) there is no
    // CPU path to hand over to: keep the variant eligible, so the next call
    // loads it again, where switching it off would end dictation for the session.
    let has_fallback = has_cpu_copy(model_id);
    if has_fallback {
        FAILED.store(true, Ordering::SeqCst);
    }
    log::warn!(
        "[Accelerated] {model_id}: {step} failed ({}): {error:#}",
        if has_fallback {
            "using the CPU for the rest of this session"
        } else {
            "no CPU copy on disk, the GPU version is tried again next time"
        }
    );
}

/// Load the variant ahead of the first dictation. `Some(())`: it is loaded and
/// the caller must not load its own copy of the model. `None`: carry on.
pub fn preload(model_id: &str) -> Option<()> {
    let mut slot = LOADED.lock();
    ensure_loaded(&mut slot, model_id).map(|_| ())
}

/// Transcribe 16 kHz mono samples with the variant. `None`: the caller runs
/// its own path (no variant here, or it just failed).
pub fn transcribe(model_id: &str, samples: &[f32]) -> Option<String> {
    let mut slot = LOADED.lock();
    let loaded = ensure_loaded(&mut slot, model_id)?;
    match guarded(|| loaded.variant.transcribe(samples)) {
        Ok(text) => Some(text),
        Err(e) => {
            give_up(model_id, "transcription", &e);
            *slot = None;
            None
        }
    }
}

/// Whether `model_id` runs from its variant when loaded with `provider`: the
/// files are installed and the variant has not failed this session. The
/// provider label asks this, so it says GPU exactly when the loader uses it.
pub fn available(model_id: &str, provider: super::ExecutionProviderType) -> bool {
    !FAILED.load(Ordering::SeqCst)
        && crate::models::updates::installed_coreml_dir(model_id, provider).is_some()
}

/// Whether `model_id` is loaded from its variant right now.
pub fn is_active(model_id: &str) -> bool {
    LOADED
        .lock()
        .as_ref()
        .is_some_and(|l| l.model_id == model_id)
}

/// Drop the loaded variant and forget an earlier failure, so a model reload
/// (or a Model Update that just installed the files) starts clean.
pub fn unload() {
    *LOADED.lock() = None;
    FAILED.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) const FAKE_MODEL: &str = "m";
    pub(super) static FAKE_HAS_CPU_COPY: AtomicBool = AtomicBool::new(true);

    struct Panics;
    impl Variant for Panics {
        fn transcribe(&mut self, _: &[f32]) -> anyhow::Result<String> {
            panic!("a bug in the engine")
        }
        fn runs_on(&self) -> &'static str {
            "fake"
        }
    }

    /// The build refuses `panic = "abort"` too (`lib.rs`), but pull requests
    /// build no release profile, so this is what fails there.
    #[test]
    fn release_builds_can_catch_a_panic() {
        let manifest = include_str!("../../../Cargo.toml");
        assert!(manifest.contains("\npanic = \"unwind\""));
        assert!(!manifest.contains("\npanic = \"abort\""));
    }

    struct Fake(bool);
    impl Variant for Fake {
        fn transcribe(&mut self, _: &[f32]) -> anyhow::Result<String> {
            if self.0 {
                Ok("hello".into())
            } else {
                Err(anyhow::anyhow!("gpu went away"))
            }
        }
        fn runs_on(&self) -> &'static str {
            "fake"
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn every_variant_the_app_can_download_has_an_engine() {
        for update in crate::models::updates::MODEL_UPDATES {
            if update.source.is_some() {
                assert!(
                    loader(update.model_id).is_some(),
                    "{} downloads files nothing loads",
                    update.id
                );
            }
        }
    }

    // One test: the cache and the failure flag are process-wide.
    #[test]
    fn a_failing_variant_hands_over_to_the_normal_path_until_a_reload() {
        unload();
        let put = |works| {
            *LOADED.lock() = Some(Loaded {
                model_id: "m".into(),
                variant: Box::new(Fake(works)),
            })
        };

        put(true);
        assert!(is_active("m"));
        assert_eq!(transcribe("m", &[0.0]).as_deref(), Some("hello"));

        put(false);
        assert_eq!(transcribe("m", &[0.0]), None, "the caller falls back");
        assert!(!is_active("m"), "the broken variant is dropped");
        put(true);
        assert_eq!(transcribe("m", &[0.0]), None, "and stays off this session");

        unload();
        put(true);
        assert_eq!(transcribe("m", &[0.0]).as_deref(), Some("hello"));

        // A panic is a failure like any other.
        *LOADED.lock() = Some(Loaded {
            model_id: "m".into(),
            variant: Box::new(Panics),
        });
        assert_eq!(transcribe("m", &[0.0]), None, "the caller falls back");
        assert!(!is_active("m"), "the broken variant is dropped");
        unload();

        // With the CPU copy deleted there is nothing to hand over to: the
        // variant stays eligible and works again on the next call.
        FAKE_HAS_CPU_COPY.store(false, Ordering::SeqCst);
        put(false);
        assert_eq!(transcribe("m", &[0.0]), None);
        put(true);
        assert_eq!(transcribe("m", &[0.0]).as_deref(), Some("hello"));
        FAKE_HAS_CPU_COPY.store(true, Ordering::SeqCst);
        unload();
    }
}
