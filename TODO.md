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

- **File transcription: what is left.** Dropping a file on the main window and the
  "Transcribe file..." button shipped in v1.4.0 (MP3, M4A, FLAC, OGG, MP4 and more, decoded by
  `echo_audio`), and every backend now chunks long audio. Still open:
  - A small floating drop zone, so a file can be dropped without opening the main window.
    Shares the overlay research above (focus, click-through except the drop zone, Wayland).
  - Progress for long files: nothing shows how far a multi-chunk transcription has got.
  - The 2 hour cap (`transcription::MAX_FILE_SAMPLES`) stays until decoding streams into the
    chunked backends instead of loading the whole file first.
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
