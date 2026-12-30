# Known Issues

Upstream bugs and platform quirks we work around in this repo.

Every entry here is a landmine: the workaround looks arbitrary in isolation, and
removing it "because it looks unnecessary" reintroduces a bug that is usually
silent. Before deleting a workaround, check whether the upstream issue is fixed
in the version we actually ship.

Add an entry when you work around a bug you do not own. Include the symptom, the
real cause, where the workaround lives, and what would let us drop it.

| Issue                                                                                                              | Area             | Status                   |
| ------------------------------------------------------------------------------------------------------------------ | ---------------- | ------------------------ |
| [data: URL truncated at `#`](#tauri-data-url-truncated-at-the-first-)                                              | Splash           | Open upstream            |
| [Titlebar buttons dead after show()](#tao-titlebar-buttons-unresponsive-on-linuxwayland)                           | Windowing        | Open upstream            |
| [WSLg render tearing](#wslg-dma-buf-renderer-tearing)                                                              | Linux/WSL        | Environment workaround   |
| [WSL: NVML dlopen segfaults the app](#wsl-dlopen-of-libnvidia-mlso1-segfaults-the-app)                            | Linux/WSL        | Workaround required      |
| [ORT static linking ABI](#ort-msvc-stl-abi-coupling-when-statically-linked)                                        | Transcription    | Resolved by load-dynamic |
| [Parakeet TDT drops sentences](#parakeet-tdt-collapses-tokens-without-timestampmodewords)                          | Transcription    | Workaround required      |
| [cpal pulls a conflicting windows-core](#cpal-can-resolve-a-conflicting-windows-core)                              | Windows build    | Held by Cargo.lock only  |
| [Tauri: new resource files not copied to dev exe](#tauri-new-resource-files-are-not-copied-next-to-the-dev-exe)    | Windows dev      | Workaround required      |
| [DirectML: System32 copy too old](#directml-the-copy-in-system32-is-too-old-for-ort-124)                           | Windows runtime  | Workaround required      |
| [DirectML: only the first input shape is fast](#directml-only-the-first-input-shape-is-fast)                       | Transcription    | Workaround required      |
| [DirectML: Reshape with allowzero=1 fails](#directml-reshape-with-allowzero1-fails)                                | Transcription    | Workaround required      |
| [tao panics after Windows ends the session](#tao-cannot-move-state-from-destroyed-after-wm_endsession)             | Windows shutdown | Workaround required      |
| [Linux: F13-F24 hotkeys don't register](#linux-f13-f24-hotkeys-dont-register-on-a-stock-keymap)                    | Linux hotkeys    | User keymap fix          |
| [WSLg: Ctrl+Shift+Space is reserved](#wslg-ctrlshiftspace-is-reserved-by-the-compositor)                           | WSL hotkeys      | Upstream, no fix         |
| [Windows: key release arrives up to 50 ms late](#windows-key-release-arrives-up-to-50-ms-late)                     | Windows hotkeys  | Workaround required      |
| [Windows: admin windows block paste](#windows-admin-elevated-windows-block-paste-and-injected-hotkeys)             | Windows input    | OS design, no fix        |
| [Windows: tray pin reset once on 1.0](#windows-tray-always-show-pin-reset-once-on-the-update-to-10)                | Windows tray     | One-time, by design      |
| [rollup-license-plugin: license file pick is random](#rollup-license-plugin-picks-a-license-file-in-readdir-order) | Attribution CI   | Workaround required      |

---

## Tauri: data: URL truncated at the first `#`

**Upstream:** [tauri-apps/tauri#15966](https://github.com/tauri-apps/tauri/issues/15966) (filed 2026-09-03, closed as not planned 2026-09-09; the maintainer's
reply was that a raw `data:text/html,<html>` string is not a valid way to build a data URL, so
the HTML must be percent-encoded by the caller. The fix PR #15969 was closed too.)
**Affects:** tauri 2.11.5 through 2.13.0 (re-checked on the 2.13 bump: `manager/webview.rs` still
re-serializes unencoded, and upstream does not plan to change it). Any `data:` URL webview in an app that declares a CSP.

**Symptom.** The splash window opens as a blank white rectangle. No error, no
warning, nothing in the log.

**Cause.** When `app.security.csp` is set, Tauri intercepts `data:` URLs in
`manager/webview.rs` (~L484-497): it decodes the base64, injects the CSP, then
re-serializes with `url.set_path(&format!("{},{}", mime::TEXT_HTML, document.html()))`.
The HTML goes back in raw, so the first `#` in the markup starts the URL
_fragment_ and the webview receives a document truncated at that byte. A hex
color at byte 86 cut our splash off mid-`<style>`.

**Workaround.** No `#` anywhere in `SPLASH_HTML`: `rgb()` colors, and CSS
`linear-gradient` bars instead of an SVG needing `fill="url(#g)"`.

**Enforced by:** `splash_html_has_no_hash` in `src-tauri/src/setup/splash.rs`.

**Drop it when:** Tauri percent-encodes that path (or keeps the base64). Re-check
`manager/webview.rs` on every Tauri upgrade. Then the SVG logo can come back.

---

## tao: titlebar buttons unresponsive on Linux/Wayland

**Upstream:** [tao#1046](https://github.com/tauri-apps/tao/issues/1046), [tauri#11856](https://github.com/tauri-apps/tauri/issues/11856)

**Symptom.** Minimize / maximize / close do nothing after a window is created
hidden and later shown.

**Cause.** GTK client-side decorations do not recalculate hit regions after a
`visible(false)` to `show()` cycle.

**Workaround.** Toggle resizability across two GTK idle cycles to force a
recalculation, pinning the size before and after to avoid a visible bounce.

**Enforced by:** `src-tauri/src/setup/window.rs` (see the `#[cfg(target_os = "linux")]`
block in `show_main_window`).

---

## WSL: dlopen of libnvidia-ml.so.1 segfaults the app

**Symptom.** On a WSL machine whose Windows NVIDIA driver and the WSL stub in
`/usr/lib/wsl/lib` disagree, the dev app starts, then dies with SIGSEGV about 5 s
later, right after the startup model check. No panic, no log line, WSL just
reports a captured crash. A bare `python3 -c "import ctypes;ctypes.CDLL('libnvidia-ml.so.1')"`
exits 139 on the same machine.

**Cause.** The segfault is inside glibc's dynamic loader (`_dl_relocate_object`)
while loading `libnvidia-ml.so.1`, reached from `nvml_wrapper::Nvml::init()` in
`gpu_probe.rs` (backtrace from gdb). A loader crash cannot be caught in-process.

**Workaround.** `gpu_probe` loads NVML on Windows only. Linux is CPU-only (no
CUDA), and the probe only feeds the GPU name and VRAM in the recording diagnostics.

**Enforced by:** the `#[cfg(target_os = "windows")]` gates in `src-tauri/src/gpu_probe.rs`.

**Drop when.** Never needed on Linux unless GPU acceleration lands there; then
probe in a subprocess instead of in-process.

---

## WSLg DMA-BUF renderer tearing

**Symptom.** Settings rows visibly vanish during a rapid pointer sweep plus
scroll. Looks like a CSS hover bug. It is not.

**Cause.** WebKitGTK's DMA-BUF renderer tears and flickers under WSLg.

**Workaround.** `WEBKIT_DISABLE_DMABUF_RENDERER=1` forces the legacy buffer path.

**Enforced by:** the `wsl:` block in `env.yaml` / `env.yaml.template`. Linux and
WSL only, inert elsewhere.

---

## ORT: MSVC STL ABI coupling when statically linked

**Upstream:** [pykeio/ort#361](https://github.com/pykeio/ort/issues/361)

**Symptom.** ABI mismatches on Windows when ONNX Runtime is linked statically.

**Workaround.** The `ort` crate uses the `load-dynamic` feature, loading
`onnxruntime.dll` / `.so` / `.dylib` at runtime through the C API. This is why
`ORT_DYLIB_PATH` must be set, and why `scripts/ensure-ort.mjs` exists.

**Enforced by:** `src-tauri/Cargo.toml` (see the comment above the `ort` dependency).

---

## DirectML: the copy in System32 is too old for ORT 1.24

**Upstream:** [DirectML version history](https://learn.microsoft.com/en-us/windows/ai/directml/dml-version-history),
[microsoft/DirectML Releases.md](https://github.com/microsoft/DirectML/blob/master/Releases.md),
real-world report: [lightonai/next-plaid#204](https://github.com/lightonai/next-plaid/issues/204)

**Symptom.** Windows ships its own `C:/Windows/System32/DirectML.dll`, but it lags far
behind the version ORT's DirectML build is made against. If `DirectML.dll` is not next to
`onnxruntime.dll`, ORT loads the inbox copy and ops fail (next-plaid#204: Win11 22H2/23H2
loaded inbox 1.8.0 and `MatMulIntegerToFloat` failed with `0x80070057`).

| Windows build                     | Inbox DirectML                            |
| --------------------------------- | ----------------------------------------- |
| Win10 1903 (18362)                | 1.0.0                                     |
| Win10 2004 (19041)                | 1.1.0                                     |
| Win11 21H2 (22000)                | 1.6.0                                     |
| Win11 22H2 / 23H2 (22621 / 22631) | 1.8.0                                     |
| Win11 24H2 (26100)                | 1.13.1                                    |
| 1.15.1-1.15.4                     | Redistributable (NuGet) only, never inbox |

Per Microsoft's version history, 1.15.4 is "Redistributable only | Microsoft.AI.DirectML.1.15.4".
The `Microsoft.ML.OnnxRuntime.DirectML` 1.24.4 nuspec depends on `Microsoft.AI.DirectML` 1.15.4.
So dropping older Windows versions does not help: even current Win11 (24H2) is too old.

**Workaround.** Bundle the NuGet `DirectML.dll` (1.15.4, ~18.5 MB) next to `onnxruntime.dll` and
preload it by absolute path before ORT starts. Do not "save installer size" by relying on System32.

**Enforced by:** `scripts/ensure-ort.mjs` (`directml` package pin) and
`src-tauri/src/setup/ort_runtime.rs::preload_ort_providers`.

**Code signing note.** Because the needed DirectML is redistributable-only, the installer has to
bundle Microsoft's (closed-source, Microsoft-signed) `DirectML.dll`. We asked SignPath Foundation
whether that counts under their "System Libraries" exception for free OSS signing:
[SignPath/fdn-website#29](https://github.com/SignPath/fdn-website/issues/29) (open, 2026-11-24).
DirectML stays bundled either way.

---

## DirectML: only the first input shape is fast

**Upstream:** ONNX Runtime DirectML execution provider (behavior measured, not documented).
Patch carried in our parakeet-rs fork, see "Enforced by".

**Symptom.** Nothing fails. Every transcription on a Windows GPU is just about 200 ms slower
than it has to be. Standalone, RTX 5080, DirectML 1.15.4, ORT 1.24.4, Parakeet TDT 0.6B v3,
4.4 s clip:

| Test                                            |            Inference |
| ----------------------------------------------- | -------------------: |
| Same length as the first inference after load   |               ~45 ms |
| Any other length, first time or repeated        |          ~200-270 ms |
| Two lengths alternating                         |     ~220-240 ms each |
| Same as the first length, 8 s idle between runs | ~40-45 ms (not idle) |

**Cause.** A DirectML session runs only the first input shape it sees on its fast path. Any
other audio length takes a slow path with a flat ~200 ms floor (3 s to 20 s clips all landed
at 200-265 ms). Dictations never repeat a length, so in practice every call was slow.
`ep.dml.disable_graph_fusion=1` and `ep.dml.disable_memory_arena=1` changed nothing.

**Workaround.** Give the encoder one shape, always: zero-pad the encoder FEATURES to 40 s
(4000 frames, the longest chunk `transcription/chunking.rs` produces), pass the real length so
the encoder masks the padding, stop decoding at `encoded_lengths`, and make the warm-up at
model load the first inference so that shape is the fast one. Result: ~62 ms at 4.4 s, ~90 ms
at 13.4 s, ~133 ms at 28.5 s, text identical to the unpadded path (numbers in `BENCHMARKS.md`).

**Do not pad the audio instead.** It is the obvious simpler fix and it is wrong: zero-padding
and noise-floor padding the samples to 40 s both returned EMPTY text on a real voice recording
and on a noisy clip (the per-utterance feature normalization gets skewed). Clean text-to-speech
clips passed and hid it.

**Padding is not always a win.** DirectML is the Windows default and falls back to the CPU
without an error when there is no usable GPU; on the CPU a 40 s input costs far more than it
saves. So the load path times one short clip both ways and keeps the padding only if it was
not slower (`keep_padding_if_faster`). CPU and CoreML never pad.

**Enforced by:** `src-tauri/src/transcription/onnx_backend.rs` (`FIXED_SHAPE_SECS`,
`load_parakeet_tdt`: `set_pad_frames` BEFORE `warm_up_parakeet_tdt`, then
`keep_padding_if_faster`) and the `set_pad_frames` patch in the parakeet-rs fork pinned in
`src-tauri/Cargo.toml` (`Imperium42/parakeet-rs`, branch `echophrase-patches`; the padding
commit is also alone on `fixed-shape-padding`. Drop the fork once upstream ships `set_pad_frames`
and `from_pretrained_with_decoder_joint`). Nothing fails if you remove any of it or reorder the warm-up; you only
lose the speed, so check the `[ONNX timing] fixed-shape padding on` log line after touching it.

---

## DirectML: Reshape with allowzero=1 fails

**Upstream:** ONNX Runtime DirectML execution provider (ORT 1.24.4, DirectML 1.15.4), triggered by
the [istupakov/cohere-transcribe-2.0-nano-onnx](https://huggingface.co/istupakov/cohere-transcribe-2.0-nano-onnx)
export (revision `6ce832f`). Not reported yet.

**Symptom.** The published Cohere Transcribe encoders load on DirectML and fail at the first
inference:

```
Non-zero status code returned while running Reshape node. Name:'node_view_1'
... MLOperatorAuthorImpl.cpp(2853) ... 80070057 The parameter is incorrect.
```

**Cause.** The PyTorch exporter wrote `allowzero=1` on 139 of the encoder's `Reshape` nodes, and
those also use `-1`. DirectML rejects the combination, the CPU provider accepts it.

**Workaround.** No encoder tensor has a zero-sized dimension, so `allowzero=0` means the same. The
app reads `encoder-model.fp16.onnx`, sets those 139 bytes to 0 in memory and loads the session
from memory. The file on disk stays as published. Its SHA256 and the number of patched nodes are
checked at every load (the SHA256 after the patch in an ignored test); on any difference, or if DirectML fails for another reason, the int8 encoder runs on
the CPU instead (slower, same text).

The decoder has the same attribute and needs it (its cache starts with a length of zero), so it
cannot be patched this way. It runs on the CPU, where it is faster anyway.

**Enforced by:** `src-tauri/src/transcription/cohere_transcribe/onnx_patch.rs` and `encoder.rs`.
The ignored test `directml_matches_cpu` fails if the encoder does not end up on DirectML.

**Drop it when:** the export is republished with `allowzero=0`, or the DirectML we bundle accepts
the attribute. Then load the file directly and update its pin in `model_download/manifest.rs`.

---

## Parakeet TDT collapses tokens without `TimestampMode::Words`

**Symptom.** Whole sentences silently disappear from a transcript. The classic
example: "He saves the world with his brother, Luigi" transcribes as "Luigi".

**Cause.** Without word timestamps the TDT decoder's beam search collapses
tokens.

**Workaround.** Always pass `TimestampMode::Words` to `transcribe_samples()`.

**Enforced by:** `src-tauri/src/transcription/onnx_backend.rs` (the comment and the
`transcribe_samples()` call in the parakeet transcribe path). Nothing fails if you drop it, so leave the comment in place.

---

## cpal can resolve a conflicting windows-core

**Status:** not currently broken, and not verified in this tree. Recorded as a
trap rather than an active bug - see the caveat below before acting on it.

**Symptom (reported).** Windows build failure from two incompatible
`windows-core` versions in the graph. Only shows up on **release-tag Windows
builds** - Linux dev and ordinary PR CI stay green, so it surfaces at the worst
possible moment.

**Cause (reported).** `cpal` 0.18.1 can resolve `windows-core` to 0.62.x, which
conflicts with the 0.61.x that `windows` 0.61.3 expects.

**Current state.** `Cargo.lock` resolves `windows-core` 0.61.2 next to
`cpal` 0.18.1, so the graph is consistent today. There is **no explicit pin in
any `Cargo.toml`**, and no commit has ever added one - the constraint is held
purely by the committed lockfile.

**What that means.** A `cargo update`, a lockfile regeneration, or a dependency
bump that re-resolves `windows-core` could reintroduce the conflict. If a
Windows release build suddenly fails on `windows-core`, check
`cargo tree -d -p windows-core` first, and pin `windows-core = "0.61.2"` in
`src-tauri/Cargo.toml` if two majors show up.

**Caveat.** The failure itself has not been reproduced here - this entry is
written from a prior report plus the lockfile state that matches it. Treat the
mechanism as plausible, not confirmed.

## Tauri: new resource files are not copied next to the dev exe

**Symptom.** Windows dev logs `[ort] bundled DirectML runtime missing: ...target/debug/resources/ort/directml/onnxruntime.dll`,
then ORT loads Windows' old inbox `C:\Windows\System32\onnxruntime.dll` by bare name and the
model preload hangs. Nothing errors.

**Cause.** `tauri-build` copies `bundle.resources` into `target/<profile>/` only when its build
script re-runs, and it only tracks files that existed last time. DLLs that `scripts/ensure-ort.mjs`
stages into `src-tauri/resources/ort/directml/` after a first build never reach `target/debug/`.

**Workaround.** In debug builds `select_ort_runtime()` (`src-tauri/src/setup/ort_runtime.rs`) falls
back to `CARGO_MANIFEST_DIR/resources/ort/directml/onnxruntime.dll`. Release builds are unaffected
(the bundler copies resources at package time). Don't remove the fallback.

---

## tao: "cannot move state from Destroyed" after WM_ENDSESSION

**Upstream:** [tauri-apps/tao#1310](https://github.com/tauri-apps/tao/issues/1310) (open),
fixed in tao 0.37.0 by [tauri-apps/tao#1157](https://github.com/tauri-apps/tao/pull/1157)
**Affects:** tao 0.35.x (tauri 2.11.x). We now ship tao 0.38 (tauri 2.13), which has the upstream
fix; the workaround stays, see "Drop it when". Windows only.

**Symptom.** The app crashes with `panicked at ... tao-0.35.3\src\platform_impl\windows\event_loop\runner.rs:371:
cannot move state from Destroyed` while Windows signs out, shuts down or restarts, or when an
installer's Restart Manager closes the app. Seen in the wild on 0.8.0-beta.74 and 0.9.1.

**Cause.** On `WM_ENDSESSION` tao calls `loop_destroyed()` (moving its runner to `Destroyed`) but
keeps pumping messages. The next event it dispatches calls `move_state_to` again and hits the
`(Destroyed, _) => panic!` arm. None of our quit paths are involved, so `shutdown::force_exit`
never ran.

**Workaround.** `lib.rs` `.run(...)` force-exits on a `RunEvent::Exit` (tao's `LoopDestroyed`)
that was NOT preceded by `RunEvent::ExitRequested`, so the process ends inside the event, before
tao can dispatch another one. Exits with an `ExitRequested` first (tauri `relaunch()` after an
update, `request_restart`) are left alone: tauri restarts only after the `Exit` callback returns,
and force-exiting there would kill every relaunch. Decision logic and tests:
`shutdown::exit_code_for_run_event`.

**Drop it when:** probably never outright. tao 0.37's fix calls `std::process::exit(0)`, which on
Windows still runs DLL detach for ORT/DirectML and can hang (see `shutdown.rs`), so our
`TerminateProcess` path stays the better exit. Re-checked on the tauri 2.13 bump (tao 0.38): on
`WM_ENDSESSION` tao calls `loop_destroyed()`, which dispatches `LoopDestroyed` (our `RunEvent::Exit`)
synchronously BEFORE its own `std::process::exit(0)`, so our force-exit still ends the process first.
Read from the tao source, not exercised with a real sign-out.

## Linux: F13-F24 hotkeys don't register on a stock keymap

**Upstream:** none (xkb default keymap + `global-hotkey` 0.8 X11 backend design)
**Affects:** Linux X11 (and XWayland). Macro keys, mouse buttons remapped to F13+.

**Symptom.** Recording F15 (or F13-F24) as the hotkey either records the wrong key or saves
"F15" but the hotkey never fires.

**Cause.** The default xkb keymap gives F13+ launcher keysyms instead of `F13`-`F24`
(`/usr/share/X11/xkb/symbols/inet`: `<FK13>` = `XF86Tools`, `<FK15>` = `XF86Launch6`, ...). So the
webview reports the launcher name in `event.key`, and `global-hotkey` (which grabs by looking up
the keycode that holds the `F15` keysym) finds no such keycode and fails to register.

**Workaround.** The recorder takes F1-F24 from the physical `event.code`
(`src/lib/utils/hotkeyKey.ts`), so it records `f15` correctly. Registration still needs the key to
carry the `F15` keysym, which only the user's keymap can provide, eg
`xmodmap -e "keycode 193 = F15"` (keycode = FK15 + 8 on evdev; check with `xev`) in a startup
script. On WSLg the RDP layer may not forward F13+ at all (untested).

**Drop it when:** `global-hotkey` can grab by keycode, or we read raw evdev input on Linux.

## WSLg: Ctrl+Shift+Space is reserved by the compositor

**Upstream:** WSLg's Weston RDP backend (`libweston/backend-rdp/rdprail.c`, pinned commit
`2318feca` in WSLg 1.0.71, see `/mnt/wslg/versions.txt`)
**Affects:** the Linux build under WSL only (dev setups). Native Windows is unaffected.

**Symptom.** The hotkey recorder stays on "Press keys..." for Ctrl+Shift+Space, and that combo
never works as a hotkey. Ctrl+Space and Shift+Space are fine. Logging shows the Control and Shift
keydowns arriving but never the Space.

**Cause.** The RDP backend unconditionally installs Ctrl+Shift+Space as its debug-key trigger
(`weston_install_debug_key_binding(b->compositor, MODIFIER_CTRL)`), so the compositor consumes
the Space before any client sees it. There is no config or env switch. Neither X11 nor Windows
`RegisterHotKey` reports the combo as taken, so our "in use" check can't detect it. After it,
Weston also swallows a following M, W or D (it writes a debug dump to `/mnt/wslg/weston.log`).

**Workaround.** Pick another combo under WSL. Settings > Hotkeys shows a WSL-only note only when it
happens: Ctrl+Shift held and released with no third key during a pick (the swallowed Space looks
exactly like that), or when Ctrl+Shift+Space is the saved hotkey (it is the default).

**Drop it when:** WSLg makes the debug binding optional or removes it.

## Windows: key release arrives up to 50 ms late

**Upstream:** `global-hotkey` 0.8.0 (under `tauri-plugin-global-shortcut`), by design since
[global-hotkey#176](https://github.com/tauri-apps/global-hotkey/issues/176).

**Symptom.** Nothing fails. With a hold-to-talk hotkey, the recording stops 0-50 ms after the
key is let go (25 ms on average), and so does the pasted text.

**Cause.** Windows' `RegisterHotKey` reports presses only. `global-hotkey` finds the release by
polling `GetAsyncKeyState` in a thread that sleeps 50 ms between checks (before 0.8.0 it did not
sleep and held a CPU core for the whole key hold).

**Workaround.** `src-tauri/src/hotkey_release.rs` runs on every shortcut press, finds the held
key and polls it every millisecond, then emits `hotkey-released` with the shortcut id.
`keyboardService.ts` passes it to the same release handler as the plugin's `Released` event. The
hold logic ignores whichever of the two arrives second, so the plugin's event stays as the
fallback (it is the only one when no single held key can be identified).

**Enforced by:** nothing fails if you remove it; hold-to-talk just gets slower again.
`e2e_latency.py stages` shows it as "Hotkey release to stop command" (numbers: BENCHMARKS.md).
Unit tests: `hotkey_release::tests`, and "fast key release from Rust" in
`keyboardService.test.ts`.

**Drop it when:** `global-hotkey` reports the release without a coarse poll (eg a low-level
keyboard hook, or a short interval).

---

## Windows: admin (elevated) windows block paste and injected hotkeys

**Upstream:** none (Windows User Interface Privilege Isolation, by design)
**Affects:** Windows, when an app running as administrator (eg an admin terminal) has focus.

**Symptom.** Paste-at-cursor does nothing in an admin window (the text is still on the
clipboard). A hotkey produced by software (mouse/macro-key remapping tools) may not fire at all.

**Cause.** UIPI silently drops simulated input (`SendInput`) from a normal process into a
higher-integrity window. Our paste is a simulated Ctrl+V (`commands/output.rs`, enigo), and
remapping tools generate their keys the same way. Our hotkey uses `RegisterHotKey`, which is
expected to fire for real keyboard presses over admin windows; a dead hotkey there usually means
the key was injected by a non-elevated remapping tool.

**Workaround.** None in-app. Run Echophrase (and/or the remapping tool) as administrator. A
`uiAccess` manifest would avoid it but requires a signed exe installed under Program Files, and we
install per-user to `AppData\Local`.

**Drop it when:** never (OS design), unless the install location changes.

## Windows: tray "always show" pin reset once on the update to 1.0

**Upstream:** none (Windows tray identity rules)
**Affects:** Windows installs that pinned the tray icon on a pre-1.0 version.

**Symptom.** After updating to 1.0.x the tray icon moves to the overflow (hidden icons) even
though it was pinned to the taskbar.

**Cause.** 1.0.0 gave the tray icon a fixed `NOTIFYICONDATA` GUID (`setup/tray.rs`,
`TRAY_ICON_GUID`) so the pin survives future updates and per-version install folders (Scoop).
Windows treats a GUID icon as a new identity, separate from the old exe-path + UID one the pin
was stored on, so it starts unpinned once.

**Workaround.** None needed after one re-pin (Settings > Personalization > Taskbar > Other
system tray icons). We deliberately don't write `IsPromoted` under
`HKCU\Control Panel\NotifyIconSettings` ourselves: undocumented, and it overrides a user choice.

**Drop it when:** pre-1.0 installs are gone.

## rollup-license-plugin picks a license file in readdir order

**Upstream:** `rollup-license-plugin` 3.x (`getLicenseFileName` in `dist/index.js`)
**Affects:** `bun run licenses:generate` and the CI "Attribution is current" check.

**Symptom.** "Attribution is current" fails intermittently with no dependency change: the
notice block for a dual-licensed npm package (`@tauri-apps/api`, `Apache-2.0 OR MIT`) flips
between the Apache-2.0 and MIT text, and a re-run passes.

**Cause.** The plugin returns the first `LICENSE*` file in `readdir()` order, which is not
sorted and varies by filesystem and install. `@tauri-apps/api` ships both `LICENSE_APACHE-2.0`
and `LICENSE_MIT`.

**Workaround.** `vite.config.js` passes `pickLicenseFile` (alphabetically first `LICENSE*`
file) through the plugin's typed `__mocks__.getLicenseFileName` hook, the only override it
exposes. Gated to the attribution build (`GEN_ATTRIBUTION=1`).

**Drop it when:** the plugin sorts its candidates or offers a real option for this.

---

## WebView2: Windows "Text size" zooms fixed-size windows

**Upstream:** WebView2 behavior, not a bug we can file against our code.
**Affects:** Windows, any small fixed-size window. Seen on the recording overlay.

**Symptom.** With Settings > Accessibility > Text size above 100%, the recording
overlay pill renders larger than its window and the right side (the X) is cut off.

**Cause.** WebView2 applies the OS text scale as a page zoom, but the window's
size is set in logical pixels that only follow the display DPI.

**Workaround.** `overlay::logical_size()` (`src-tauri/src/overlay/mod.rs`) reads
`HKCU\Software\Microsoft\Accessibility\TextScaleFactor` on every show and grows
the window by that factor. Handy's overlay does the same.

**Drop it when:** WebView2 exposes the text scale in a way the window size follows
automatically, or the overlay sizes itself from the page.

---

## tao: a transparent window turns opaque black after DWM restarts

**Upstream:** tao `event_loop.rs` carries the FIXME itself ("detect WM_DWMCOMPOSITIONCHANGED and
call DwmEnableBlurBehindWindow if necessary"). No upstream issue found (searched 2026-12-05).
**Affects:** tao 0.35 through 0.38 on Windows (Tauri 2.11.5 through 2.13.0), any `transparent(true)`
window. Our only one is the recording overlay.

**Symptom.** The recording overlay pill sits in an opaque black rectangle the size of its window.
It stays that way until the app restarts. Seen 2026-12-05 on a v1.3.0 install: the event log showed
`dwm.exe` crashing with NVIDIA driver errors (nvlddmkm 153) the evening before.

**Cause.** tao makes a window see-through with one `DwmEnableBlurBehindWindow` call (an empty blur
region) when the window is created. The setting is held by the Desktop Window Manager, so a new
`dwm.exe` (GPU driver reset, DWM crash) no longer has it. Measured on a healthy overlay: turning
the setting off from outside gives the same black box, turning it back on fixes it. A WebView2 GPU
process restart alone does NOT cause it. The DWM restart itself was not reproduced (it needs an
elevated kill of `dwm.exe`); it is inferred from the event log and the timing.

**Workaround.** `overlay::reapply_transparency()` (`src-tauri/src/overlay/mod.rs`) repeats tao's
call on every show, before `ShowWindow`. A DWM restart while the pill is on screen still leaves it
black until the next recording.

**Drop it when:** tao re-applies the blur region itself after DWM restarts.

---

## tao: `focused(false)` only applies to the first show

**Upstream:** tao `window_state.rs` (`MARKER_DONT_FOCUS` is cleared on first show).
**Affects:** tao 0.35 through 0.38 on Windows (Tauri 2.11.5 through 2.13.0; 0.38 still removes the
marker right after creating an unfocused window).

**Symptom.** None visible yet; found in review. The second and later `show()` of a
non-focusable window use `SW_SHOW`, which can activate it and pull focus away from
the app the user is dictating into, so paste-at-cursor lands in the wrong place.

**Workaround.** On Windows the recording overlay shows with
`ShowWindow(SW_SHOWNOACTIVATE)` and hides with `ShowWindow(SW_HIDE)` directly
(`platform_show` / `platform_hide` in `src-tauri/src/overlay/mod.rs`). Both
directions go through Win32 so tao's cached visible flag is never consulted.

**Drop it when:** tao keeps `SW_SHOWNOACTIVATE` for windows built with
`focused(false)` / `focusable(false)` on every show.
