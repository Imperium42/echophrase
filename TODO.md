# TODO

Planned work that isn't scheduled yet. Shipped items move to `CHANGELOG.md`.

## Features

- **Official bilingual dictation (two languages at once, eg English + Chinese).**
  This already works unofficially on models that support code-switching
  (Qwen3-ASR covers both), but it has only had minimal testing. To make it official:
  - Test mixed English/Chinese (and other pairs) per model and document which models support it.
  - Add a bilingual test fixture to `tests/audio/`.
  - Make the post-processing steps language-aware (filler-word removal, number
    normalization and spoken "question mark" / "exclamation mark" are English-only today).
  - Say which models support it in the UI and the docs.

- **Recording overlay: macOS and Linux polish.** The pill ships (`src-tauri/src/overlay/`),
  verified on Windows and macOS (non-activating NSPanel there).
  - macOS: consider the native HUD vibrancy material behind the pill.
  - Linux/Wayland: compositors may ignore positioning and always-on-top; decide whether to
    default it off there.

- **Drop-a-file overlay (file to text).** A small floating drop zone plus a file picker: drop
  an audio file, get the transcript (copy / paste / save, same output modes as recording).
  - Reuse the existing file path (`transcribe_audio` / `AudioSource::File`, the same one
    `echophrase-cli transcribe` uses).
  - Needs a decoder first: only WAV is read today. Add MP3/M4A/AAC/OGG/FLAC (eg `symphonia`;
    check its license against `src-tauri/about.toml`) and resample through `echo_audio`.
  - Long files: Parakeet is chunked over 40s, Qwen3-ASR and Candle are not yet, so chunk or
    cap them. Show progress.
  - Shares the overlay research above (focus, click-through except the drop zone, Wayland).
  - Elevated windows: dragging from normal Explorer into an elevated app is blocked (see the
    admin item below).

- **Work in admin / secure-input windows.**
  - Windows: tell the user instead of failing silently. Before pasting, check if the focused
    window's process is elevated (no permission needed); if so, show "Copied - can't paste into
    admin windows". macOS equivalent: `IsSecureEventInputEnabled()` (password fields,
    Terminal's Secure Keyboard Entry).
  - Windows: optional "Run as administrator" setting, off by default (PowerToys-style).
    Relaunch elevated on toggle (one UAC prompt); start-with-Windows via a Task Scheduler task with
    highest privileges so login does not prompt. Cost: drag-and-drop from normal Explorer into an
    elevated window is blocked, so it would break the planned drop-a-file overlay. Say so in the hint.
  - Not viable: a `uiAccess` manifest (needs a signed exe under Program Files; we install
    per-user, and a uiAccess exe outside a secure location refuses to start).

## Optional

- **Publish the audio core to crates.io as `echophrase-audio`.** Not planned; only if someone
  asks to reuse it. It is `crates/echo-audio` today (sample math, resampling, WAV I/O,
  `AudioSource`, optional `cpal` capture) and its dependencies are all on crates.io.
  - Rename the crate from `echo-audio` first (a published name cannot change): the package
    name, the workspace dependency in the root `Cargo.toml`, `cli/`, `src-tauri/`, every
    `echo_audio::` import, and the "single source of truth" notes in `CLAUDE.md`.
  - Add `repository`, `readme`, `keywords` and `categories` to its `Cargo.toml`, plus a short
    crate README, then run `cargo publish --dry-run`.
  - Publishing is irreversible (a version can be yanked, never deleted) and adds semver and
    issue upkeep for a crate built for our own use.
