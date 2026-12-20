// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

/// In-process NVIDIA GPU probing via NVML.
///
/// Replaces `Command::new("nvidia-smi")` calls. Spawning `nvidia-smi.exe` on
/// Windows can fail with `STATUS_DLL_INIT_FAILED` (0xC0000142) when the driver
/// install is in a bad state (mismatched `nvml.dll` / `nvapi64.dll` / etc.),
/// and the resulting Windows Error Reporting popup cannot be suppressed from
/// the parent's `Command` API. NVML's `Nvml::init()` exhibits the same failure
/// mode as a NULL handle inside our process, no popup.
///
/// Stub on macOS (NVIDIA does not ship NVML there) and on Linux/WSL - all
/// functions return `None` / `false`. Linux is CPU-only (no CUDA), so nothing
/// needs the GPU name, and `dlopen("libnvidia-ml.so.1")` can SEGFAULT inside
/// the dynamic loader on WSL when the Windows NVIDIA driver and the stub in
/// `/usr/lib/wsl/lib` disagree. That kills the whole app and cannot be caught
/// in-process, so Linux never loads it (reproduced with a bare `dlopen` from
/// Python: exit 139; see KNOWN_ISSUES.md).
#[cfg(target_os = "windows")]
use std::sync::OnceLock;

#[cfg(target_os = "windows")]
use nvml_wrapper::Nvml;

/// Cached `Nvml` handle. `None` when the driver is missing, mismatched, or no
/// NVIDIA GPU is present. Initialized at most once per process.
#[cfg(target_os = "windows")]
fn nvml() -> Option<&'static Nvml> {
    static CACHED: OnceLock<Option<Nvml>> = OnceLock::new();
    CACHED
        .get_or_init(|| match Nvml::init() {
            Ok(n) => Some(n),
            Err(e) => {
                log::info!(
                    "[gpu_probe] NVML init failed (no NVIDIA GPU or broken driver): {}",
                    e
                );
                None
            }
        })
        .as_ref()
}

/// Returns `(name, vram_mb)` for GPU index 0, or `None` if no NVIDIA GPU is
/// reachable. Replaces the `nvidia-smi --query-gpu=name,memory.total` parse.
pub fn primary_gpu_info() -> Option<(String, u32)> {
    #[cfg(target_os = "windows")]
    {
        let nvml = nvml()?;
        let device = nvml.device_by_index(0).ok()?;
        let name = device.name().ok()?;
        let mem = device.memory_info().ok()?;
        // total is bytes; convert to MB the same way nvidia-smi --format=csv,nounits does.
        let vram_mb = (mem.total / 1024 / 1024) as u32;
        Some((name, vram_mb))
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}
