<div align="center">

<h1>
  <a href="https://echophrase.com"><img src="static/images/readme-title-icon.svg" alt="" width="44" height="44" align="absmiddle"></a>&nbsp;Echophrase
</h1>

### Just speak. It's already typed.

Tap or hold a hotkey, speak, and the text lands wherever your cursor is.<br>
Free, open-source, GPU-accelerated speech-to-text for Windows and Mac. Nothing leaves your machine.

https://github.com/user-attachments/assets/83d38f31-bd85-476e-9106-469763e6f3db

[**Download**](https://echophrase.com/download) &nbsp;&middot;&nbsp;
[**Quickstart**](https://docs.echophrase.com/quickstart) &nbsp;&middot;&nbsp;
[**Docs**](https://docs.echophrase.com) &nbsp;&middot;&nbsp;
[**Discord**](https://discord.com/invite/Er6NUcx)

[![License: MPL 2.0](https://img.shields.io/badge/license-MPL--2.0-brightgreen?style=for-the-badge)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/imperium42/echophrase-releases?include_prereleases&label=release&color=22d3ee&style=for-the-badge)](https://github.com/imperium42/echophrase-releases/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/imperium42/echophrase-releases/total?color=a855f7&style=for-the-badge)](https://github.com/imperium42/echophrase-releases/releases)

[![Windows](https://img.shields.io/badge/Windows-11-0078D4?logo=windows&logoColor=white)](#install)
[![macOS](https://img.shields.io/badge/macOS-14%2B%20Silicon-000000?logo=apple&logoColor=white)](#install)
[![Linux](https://img.shields.io/badge/Linux-build%20from%20src-FCC624?logo=linux&logoColor=black)](#build-from-source)

</div>

---

## Why Echophrase

- **It just works.** Install, press the hotkey, talk. GPU-accelerated without the compatibility hell: the GPU runtime ships inside the app and models download themselves. No CUDA, no Python, no driver installs.
- **Private by design.** Your voice is transcribed on your device and never leaves it. No account, no cloud, no telemetry. The only network traffic is model downloads and update checks.
- **Fast.** Up to 2.5x faster than Handy on short dictations; the gap shrinks as dictations get longer and is about level by 30s. Measured from letting go of the hotkey to pasted text ([numbers](#speed)).
- **Light.** Built with Tauri and Rust, not a bundled browser: a fraction of an Electron app's size and memory ([benchmarks](BENCHMARKS.md)).
- **100% free.** FOSS: every feature, no tiers, no trials, no usage limits. Open source under [MPL-2.0](LICENSE).

<p align="center"><img src="https://echophrase.com/images/og/home-open-source.png" width="598" alt="Echophrase: local, open source dictation for Windows and Mac"></p>

## Install

**[Download the installer](https://echophrase.com/download)** for Windows 11 or macOS 14+ (Apple Silicon). The app updates itself.

Prefer a package manager?

```bash
# macOS (Homebrew)
brew install --cask imperium42/tap/echophrase

# Windows (winget)
winget install Imperium42.Echophrase

# Windows (Scoop)
scoop bucket add echophrase https://github.com/imperium42/scoop-bucket
scoop install echophrase
```

| Platform | Status | GPU |
|---|---|---|
| **Windows 11** | Official, signed builds. Windows 10 should work but is not tested or officially supported. | DirectML (any DirectX 12 GPU), bundled |
| **macOS 14+ (Silicon)** | Official, signed and notarized builds. Intel Macs are not supported ([MAC.md](MAC.md)). | Core ML (GPU) for Parakeet TDT v3 after an optional Model Update, on macOS 14+; CPU for the other built-in models |
| **Linux** | Community-supported: [build from source](#build-from-source). No official binaries; PRs welcome. | CPU only today |

<details>
<summary><b>Why not the Mac App Store?</b></summary>

App Store apps must run in Apple's sandbox, and sandboxed apps can't send the synthetic keystroke
(Cmd+V) that pastes your transcript into the focused app. Auto-paste is the core feature, so
Echophrase ships outside the store, signed with a Developer ID and notarized by Apple.
</details>

## Speed

Speaking runs at ~150 words per minute; typing at ~40. Echophrase is at its fastest on quick
dictations under 30s: prompts to AI assistants, messages, notes.

Time from letting go of the hotkey to text appearing (median, Windows 11, RTX 5080):

| Dictation length | Echophrase | Handy | Result |
|---|---:|---:|---:|
| 4.4s | 94-110ms | 210-238ms | 1.9x-2.5x faster |
| 13.4s | 115-146ms | 206-213ms | 1.5x-1.8x faster |
| 28.5s | 195-261ms | 203-215ms | about level |

<details>
<summary><b>How this was measured</b></summary>

Early numbers: medians of two sessions, 3-4 runs per clip, each app on the model it was set to
(Echophrase: Parakeet TDT 0.6B v3 on DirectML; Handy 0.10.2: Parakeet Unified English 0.6B Q8).
Method, per-stage numbers and how to reproduce:
[BENCHMARKS.md](BENCHMARKS.md#release-to-text-latency-2026-12-01).
</details>

## Features

- **Global hotkey** - tap to start and stop, or hold while you talk, from any app
- **Paste at cursor** or copy to clipboard, with optional clipboard restore after pasting
- **Open mic** - hands-free dictation that detects when you speak
- **Local speech models** - auto-downloaded on first use, integrity-checked, [25+ languages](#models)
- **Grammar cleanup** - optional, on-device, after transcription
- **Bring your own model** - load any compatible ONNX speech model ([docs](https://docs.echophrase.com/features/custom-models))
- **CLI and MCP server** - script it, or let AI agents record and transcribe ([CLI](https://docs.echophrase.com/cli), [MCP](https://docs.echophrase.com/mcp-server))
- **JSON output** with timestamps and custom metadata
- **App interface** in English and Chinese (Simplified and Traditional); more translations welcome

## Models

Models download themselves from Hugging Face on first use (into `~/.cache/huggingface/hub/`).
Each keeps its own license:

| Model | Use | Size | Languages | License |
|-------|-----|------|-----------|---------|
| [NVIDIA Parakeet-TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) ([ONNX](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx); optional [Core ML](https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml) copy for the Mac GPU, 483 MB, converted by Fluid Inference) | Speech-to-text (default) | 2.6GB | 25 European | CC-BY-4.0 |
| [Qwen3-ASR 0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) ([ONNX](https://huggingface.co/andrewleech/qwen3-asr-0.6b-onnx)) | Speech-to-text | 2.0GB | 52, incl. Chinese | Apache-2.0 |
| [Cohere Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) ([ONNX](https://huggingface.co/istupakov/cohere-transcribe-2.0-nano-onnx); optional [Core ML](https://huggingface.co/FluidInference/cohere-transcribe-2.0-nano-coreml) copy for the Mac GPU, 454 MB, converted by Fluid Inference) | Speech-to-text | 0.5-1.3GB | 14, incl. Chinese, Japanese, Korean, Arabic | Apache-2.0 |
| [NVIDIA Parakeet Realtime EOU 120M](https://huggingface.co/nvidia/parakeet_realtime_eou_120m-v1) ([ONNX](https://huggingface.co/altunenes/parakeet-rs)) | Speech-to-text (Parakeet Lite) | 0.5GB | English | NVIDIA Open Model License |
| [T5-efficient-mini grammar correction](https://huggingface.co/visheratin/t5-efficient-mini-grammar-correction) | Grammar cleanup | 60MB | English | MIT |
| [Silero VAD v5](https://github.com/snakers4/silero-vad) | Voice activity detection (bundled) | 2MB | any | MIT |

**Bring your own model** ![Alpha](https://img.shields.io/badge/alpha-f59e0b?style=flat-square): you can also import your own ONNX speech-to-text model in
Settings > Custom ONNX Models. See [Custom Models](https://docs.echophrase.com/features/custom-models).

## Privacy

Your voice and your transcripts never leave your device. No account, no telemetry, no analytics. The only
network traffic is model downloads (Hugging Face) and update checks (CrabNebula). Details in
[TELEMETRY.md](TELEMETRY.md).

## Build from source

**Prerequisites:** [Rust](https://rustup.rs) (stable, 1.94+), [Bun](https://bun.sh), and the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.
[Node.js](https://nodejs.org) is also needed to run the frontend tests (vitest runs on Node).

```bash
git clone https://github.com/Imperium42/echophrase.git
cd echophrase
bun install
bun run tauri:dev        # auto-detects your platform
```

<details>
<summary><b>Platform setup, builds and checks</b></summary>

The first `tauri:dev` (or `tauri:build`) downloads the pinned, hash-verified ONNX Runtime the
releases ship. On Windows it lands in `src-tauri/resources/ort/directml/` (no config needed); on
Linux/WSL/macOS in a gitignored `.ort/` folder, with `ORT_DYLIB_PATH` written into your `env.yaml`
(created from `env.yaml.template`).

<details>
<summary><b>Linux system packages</b></summary>

```bash
# Ubuntu/Debian
sudo apt install build-essential curl wget file libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev libasound2-dev

# Fedora
sudo dnf install webkit2gtk4.1-devel openssl-devel curl wget file \
  libappindicator-gtk3-devel librsvg2-devel libxdo-devel alsa-lib-devel

# Arch
sudo pacman -S webkit2gtk-4.1 base-devel curl wget file openssl \
  appmenu-gtk-module libappindicator-gtk3 librsvg xdotool alsa-lib
```

On WSL, see [Building on WSL](https://docs.echophrase.com/developers/building#wsl). Linux runs on CPU; see
[ADR 0001: no CUDA](https://docs.echophrase.com/developers/decisions/0001-no-cuda) for why there is no CUDA path.
</details>

<details>
<summary><b>Windows</b></summary>

Install Visual Studio 2022 (or Build Tools) with the **Desktop development with C++** workload.
Then `bun run tauri:dev:windows`, or `scripts/win/dev.ps1`. The DirectML runtime is bundled at
build time; nothing else to install.
</details>

<details>
<summary><b>macOS</b></summary>

Xcode Command Line Tools (`xcode-select --install`), then `bun run tauri:dev:mac`.
</details>

<details>
<summary><b>Production build, checks and dev port</b></summary>

**Production build:** `bun run tauri:build` (output in `src-tauri/target/release/bundle/`).

**Checks** (the same ones CI runs on every PR):

```bash
bun run check && bun run lint && bun run test:run
cargo clippy --workspace --all-targets --no-default-features -- -D warnings
cargo test --workspace --no-default-features
```

**Dev port:** the Vite dev server uses `DEV_PORT` (default `8420`, HMR on `8421`). If that port is
taken, set `DEV_PORT` in your gitignored `env.yaml` instead of editing tracked files.
</details>

</details>

<details>
<summary><b>Linux and dev troubleshooting</b></summary>

- **System tray icon missing (Ubuntu/GNOME):** `sudo apt install gnome-shell-extension-appindicator && gnome-extensions enable appindicatorsupport@rgcjonas.gmail.com`
- **`gobject-2.0` / `pango` not found:** install the [Linux system packages](#build-from-source).
- **No microphone on WSL:** install `pulseaudio-utils` (the app captures through `parec`); see [Building on WSL](https://docs.echophrase.com/developers/building#wsl).
- **Debug panel (dev builds only):** click "Debug" (top-left) for logs and quick actions; F4 restores it after "Hide 5m".

More in the [troubleshooting docs](https://docs.echophrase.com/troubleshooting/common-issues).
</details>

## Contributing

Bugs and ideas go in [issues](https://github.com/Imperium42/echophrase/issues). Read
[CONTRIBUTING.md](CONTRIBUTING.md) before opening a PR, and [SECURITY.md](SECURITY.md) to report a
vulnerability privately. Architecture notes (for contributors and AI coding agents) are in
[CLAUDE.md](CLAUDE.md); workarounds for upstream bugs are in [KNOWN_ISSUES.md](KNOWN_ISSUES.md).

Questions, ideas or just want to chat? Join us on [Discord](https://discord.com/invite/Er6NUcx).

## Support the project

Echophrase is free: no ads, no upsells, no paid tier.

If Echophrase saves you time, a star helps others find it. You can also [hire me](https://imperium42.com) or buy me a coffee:

<a href="https://github.com/sponsors/imperium42"><img src="https://img.shields.io/badge/Sponsor%20on%20GitHub-ea4aaa?style=for-the-badge&logo=githubsponsors&logoColor=white" alt="Sponsor on GitHub"></a>

## License

Echophrase is open source under the [Mozilla Public License 2.0](LICENSE) (MPL-2.0). Third-party
code notices are in [ATTRIBUTION.md](ATTRIBUTION.md); model licenses are listed under [Models](#models).

The license covers the code, not the name: "Echophrase" and the logo are trademarks of
Imperium42 LLC, so forks must ship under a different name. See [TRADEMARKS.md](TRADEMARKS.md).

<div align="center">
<sub>Copyright &copy; 2025-2026 Imperium42 LLC &middot; Made with Rust, Tauri and too much coffee</sub>
</div>
