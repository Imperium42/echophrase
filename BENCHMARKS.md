# Echophrase Benchmarks

## Why this matters

Echophrase is built on **Tauri + Rust** instead of Electron - and it shows.
The extracted app itself is just **34.2MB on Windows** - small enough that
updates ship and install fast instead of re-downloading a bloated Electron
runtime every release. On an RTX 5080, it idles at ~35.6W GPU / ~226MB RAM
with NVIDIA Parakeet-TDT 0.6B loaded and ready, and a single transcription only costs a
marginal **+7.8W and +4.3MB RAM** - barely a blip. Repeated back-to-back
transcriptions hold flat, not climbing (confirmed via a 5-utterance stress
check), so this is a sustainable, always-ready footprint rather than
something that degrades over a session.

For context: no competing dictation app (Wispr Flow, superwhisper, MacWhisper,
VoiceInk, Handy, Ratschn) publishes a comparable GPU-watt or per-utterance
VRAM benchmark, so this is more rigorous data than exists anywhere else in
this category. What *is* independently documented:
- **Idle RAM:** Wispr Flow (the closest bloated competitor - Electron-adjacent
  stack, though its exact framework isn't publicly confirmed) reportedly idles
  at ~800MB RAM vs. Echophrase's ~226MB.
- **Install size:** any Electron-based app inherits a ~150-200MB runtime floor
  (bundled Chromium + Node + V8) before a line of app code is added, with real
  apps commonly landing at 300-500MB installed. Echophrase's 34.2MB undercuts
  even that bare floor by ~4-6x, before comparing to a fully-built competitor.

That's real, verifiable data; where we don't have a like-for-like competitor
benchmark (GPU watts, per-utterance VRAM, or a confirmed/sourced Wispr Flow
install size), we say so below rather than overclaim.

**Hardware:** NVIDIA GeForce RTX 5080
**Model:** NVIDIA Parakeet-TDT 0.6B
**Tooling:** `sample-gpu.ps1` / `sample-proc.ps1` (this repo). GPU power/VRAM/util
via `nvidia-smi --query-gpu=... -lms <interval>` (one long-lived process, not
spawned per-sample); RAM/CPU via `Get-Process`. Sampler overhead is small
(one nvidia-smi process + cheap `Get-Process` reads) but not zero - treat
these as close estimates, not lab-isolated numbers. True CPU package wattage
isn't measured (Windows doesn't expose it without HWiNFO).

## TL;DR (2026-07-06)

| Phase | GPU Power | GPU VRAM | RAM | CPU |
|---|---|---|---|---|
| Idle (app closed) | ~21.9 W | 2690 MiB | - | - |
| App + model loaded (idle) | ~35.6 W | 5217 MiB | 226.6 MB | 0% |
| Transcribing one phrase (marginal peak) | +7.8 W | +31 MiB | +4.3 MB | 5% peak |

Single-utterance cost is small - a fraction of a watt-second and well under
200MB delta. See below for the full breakdown, an important memory-behavior
finding, and how this stacks up against competitors.

```mermaid
xychart-beta
    title "GPU VRAM by phase (MiB) - 2026-07-06"
    x-axis ["Idle", "App+Model", "Transcribing peak"]
    y-axis "VRAM (MiB)" 0 --> 6000
    bar [2690, 5217, 5374]
```

```mermaid
xychart-beta
    title "GPU Power by phase (W) - 2026-07-06"
    x-axis ["Idle", "App+Model", "Transcribing peak"]
    y-axis "Power (W)" 0 --> 50
    bar [21.9, 35.6, 43.94]
```

---

## 2026-07-06 - re-run with fixed %CPU methodology, fresh baseline

`sample-proc.ps1` was updated to compute real, comparable %CPU: delta
CPU-seconds ÷ delta wall-seconds ÷ logical core count (Task-Manager-style),
alongside the raw cumulative `cpu_seconds` counter. The 07-05 run below
predates this fix and only has cumulative seconds.

| Phase | GPU Power | GPU VRAM | GPU Util | RAM | CPU |
|---|---|---|---|---|---|
| Idle (app closed) | ~21.9 W avg | 2690 MiB | ~7.0% | n/a | n/a |
| App loaded (idle, not transcribing) | ~35.6 W avg | 5217 MiB | ~3% | 226.6 MB | 0% (2.891s cumulative, flat) |
| Transcribing - single-utterance marginal peak | +7.8 W (36.1→43.94 W) | +31 MiB (5343→5374 MiB) | up to 4% | +4.3 MB (386.4→390.7 MB) | 5% peak (+0.265s cumulative over ~7s window) |
| Transcribing - cumulative drift, first 2 utterances after launch | 35.6→43.94 W | 5217→5374 MiB (+157 MiB) | up to 5% | 226.6→390.7 MB (+164 MB) | 2.891s→3.703s cumulative |

**Idle floor moved between test sessions** (35.9W/3% util on 07-05 vs.
21.9W/7% util on 07-06) with the app confirmed closed both times - almost
certainly other system activity, not Echophrase. Treat "idle" as a moving
floor, not a constant, and always capture a fresh baseline per session.

### Memory behavior: not a leak

RAM/VRAM jumped after the first couple of transcriptions (226.6→390.7 MB RAM,
5217→5374 MiB VRAM) and didn't fall back down - initially looked leak-like.
**Follow-up test:** ran several more utterances back-to-back with no restart.

| | RAM | GPU VRAM |
|---|---|---|
| Before the batch | 385.31 MB | ~5343 MiB |
| After ~5 more utterances | 385.48 MB | 5332 MiB |

Flat. RAM/VRAM plateau after the first couple of calls and stay there
regardless of how many more phrases follow - this is a one-time warm-up
buffer/cache, not a per-call leak. Good result.

**Caveat (2026-11-14): this only holds for short utterances.** A real Windows
install hit ~4.5 GB after a single 300 s recording (max_recording_time = 300),
then sat idle in the tray. The whole buffer goes to one `transcribe_samples` call,
and encoder activations grow superlinearly with length; ORT keeps the peak.
Repro (Linux, CPU EP, same parakeet-rs 0.3.4 / ort rc.12, looped audio, peak
RSS minus the 2.2 GB weights that DirectML keeps on the GPU instead):

| Audio length | Peak RSS delta over loaded model |
|---|---|
| 10 s | +0.3 GB |
| 60 s | +0.6 GB |
| 120 s | +0.8 GB |
| 300 s | +3.3 GB (retained after the call returns) |

Linux CPU EP is not DirectML, so treat the Windows number as "same shape",
not an exact match.

**Fix (2026-11-16): long audio is now chunked, and the model can be unloaded
after N idle minutes (opt-in setting, off by default).** Re-measured with the app's real `chunking.rs` on 293 s of
real English speech (Windows TTS, 633 known words), same machine and build:

| | Peak RSS | Time | Words matched | Accuracy vs reference |
|---|---|---|---|---|
| One 293 s call | 5423 MB | 27.1 s | 633/633 | 98.7% |
| 10 chunks of ~30 s | 2763 MB | 13.8 s | 633/633 | 98.6% |

The loaded model alone is ~2225 MB here, so the working-memory spike dropped
from about +3.2 GB to about +0.54 GB. The two transcripts differ by one token
(`9` vs `nine`). A looped Mandarin clip is useless for this check: Parakeet v3
is a European-language model and emits gibberish whose length varies per chunk.

## 2026-07-05 - original run (cumulative CPU-seconds only)

| Phase | GPU Power | GPU VRAM | GPU Util | RAM (working set) | Notes |
|---|---|---|---|---|---|
| Idle (app closed) | ~35.9 W avg | 3376 MiB | ~3% | n/a | system/GPU floor |
| App loaded (not transcribing) | ~36.3 W avg | 5988 MiB (+2612 MiB for model) | ~3% | 251.6 MB | 10s after launch |
| Transcribing (peak) | 44.16 W | 6138 MiB (+150 MiB) | up to 9% (brief) | 439.1 MB (+187 MB) | burst lasts ~2-3s |
| Model load spike (one-time) | 62.46 W | 6199 MiB | 13% | 288.09 MB | transient, during initial load |

CPU: cumulative process CPU-seconds rose ~0.43s over the ~3.5s transcription
burst (no %CPU column yet at this point - see 07-06 re-run above).

Full separated app-vs-model breakdown + charts:
[`reports/2026-07-05_1814_echophrase-benchmark.md`](reports/2026-07-05_1814_echophrase-benchmark.md)

### Raw sample logs (this repo root)
`logs_idle_gpu*.csv`, `logs_loaded_gpu*.csv`, `logs_loaded_proc*.csv`,
`logs_transcribe_gpu*.csv`, `logs_transcribe_proc*.csv`, `logs_launch_gpu.csv`,
`logs_launch_proc.csv` (versioned `_v2`/`_v3`/etc. suffixes are re-runs across
sessions, newest last).

---

## Competitor Research (2026-07-05)

Googled the top dictation/local-STT competitors for comparable benchmark data.
**No competitor in this category publishes a controlled GPU-watt or
per-utterance VRAM benchmark** - the numbers above appear more rigorous than
anything publicly available for this app class. Table below reflects what
actually surfaced near the top of Google, flagged by how solid the source is.

| App | Stack | What's published | Source |
|---|---|---|---|
| **Wispr Flow** | Cloud-based, Electron-adjacent | ~800MB RAM, ~8% idle CPU (user-reported, anecdotal) | [Spokenly comparison](https://spokenly.app/blog/wispr-flow-vs-superwhisper-vs-macwhisper) |
| **superwhisper** | Native macOS (Swift), hybrid on/off-device | No published RAM/VRAM numbers | - |
| **MacWhisper** | Native macOS | File-based, not live dictation; no resource numbers | - |
| **VoiceInk** | Native macOS (Swift), GPLv3, 4.4k+ GitHub stars | No published RAM/VRAM numbers | [GetVoibe comparison](https://www.getvoibe.com/resources/superwhisper-vs-voiceink/) |
| **Handy** | Tauri (Rust) + whisper.cpp, MIT | Marketed as lightweight vs. Electron; no hard numbers | [HN launch](https://news.ycombinator.com/item?id=45399106), [Voibe review](https://www.getvoibe.com/resources/handy-review/) |
| **Ratschn** | Rust + Tauri + CoreML | Built explicitly to avoid "heavy Electron wrappers" (dev's words, not measured) | [Show HN](https://news.ycombinator.com/item?id=47313205) |

**Electron vs. Tauri, general** (consistent across independent 2026 blog
benchmarks, not lab-controlled):
- Idle RAM: Tauri ~30-50MB vs. Electron ~120-300MB
- Bundle size: Tauri often ~25x smaller
- Sources: [Rustify](https://rustify.rs/articles/rust-tauri-vs-electron-2026), [PkgPulse](https://www.pkgpulse.com/blog/best-desktop-app-frameworks-2026), [Hopp](https://www.gethopp.app/blog/tauri-vs-electron), [Tech Insider](https://tech-insider.org/tauri-vs-electron-2026/)

**Installed disk size, dictation competitors specifically:** no dictation app
in this category has a solidly-sourced install-size figure. A ~200MB Wispr
Flow disk-size claim exists but only in aggregated review/blog content, never
Wispr's own site or GitHub - flagged low-confidence, not used below.

**Electron runtime floor** (architecture-level, applies to any Electron-based
dictation competitor including Wispr Flow, regardless of exact install size):
bundled Chromium + Node + V8 adds ~150-200MB before any app code, with real
apps commonly landing at 300-500MB installed -
[Tech Insider](https://tech-insider.org/tauri-vs-electron-2026/),
[Forasoft](https://www.forasoft.com/blog/article/electron-desktop-app-development-guide-for-business),
[Coderio](https://www.coderio.com/blog/software-development/electron-framework-complete-guide/).
For a broader (non-dictation) sanity check, real installed Electron apps run
Slack ~650MB, Discord ~360MB, VS Code ~300MB -
[codenote.net 2026 audit](https://codenote.net/en/posts/famous-electron-apps-2026-research/).
Echophrase's 34.2MB undercuts even the bare ~150-200MB Electron floor by
~4-6x, before any app code is factored in for a real competitor. (Note:
"~800MB" is Wispr Flow's reported idle *RAM*, not install size - worth not
conflating the two, confirmed via follow-up research 2026-07-06.)

**Parakeet/Whisper VRAM context** (real technical benchmarks, but server/batch
inference - not single-utterance desktop use, so not a direct comparison):
- Parakeet-TDT-0.6B fp16 on NVIDIA L4: ~5.1GB flat VRAM at batch 1-32, jumping
  to ~7.1GB at batch=64 - [E2E Networks](https://www.e2enetworks.com/blog/benchmarking-asr-models-nvidia-l4-parakeet-whisper-nemotron)
- int8-quantized Parakeet: ~2GB during inference
- Whisper large-v3 fp16: ~3GB VRAM - [GigaGPU](https://gigagpu.com/whisper-vram-requirements/)
- No GPU-wattage figures found anywhere for Parakeet or whisper.cpp - Tom's
  Hardware's [18-GPU Whisper benchmark](https://www.tomshardware.com/news/whisper-audio-transcription-gpus-benchmarked)
  measures throughput (words/min), not power.

**Takeaway:** our ~44W burst peak (+8W over idle) and small VRAM/RAM deltas
per utterance are plausible given the batch-inference VRAM footprints above,
but that's "consistent with," not "confirmed by," a like-for-like benchmark -
nobody else measures this the way we just did. The Tauri+Rust choice tracks
with the general Electron-vs-Tauri resource gap (directionally solid, but
blog-sourced rather than academic), and echoes the same "avoid heavy Electron
wrappers" reasoning other Rust/Tauri dictation devs (Handy, Ratschn) cite for
their own apps.

---

## Release-to-text latency (2026-12-01)

How long from letting go of the hotkey until the text is in the target app.
Machine: RTX 5080, Windows 11, DirectML, ONNX Runtime 1.24.4, model warm.
Clips are Windows SAPI text-to-speech (clean, easy audio), 4.4 s / 13.4 s / 28.5 s.

**Status: every end-to-end number here is a 3 or 4 run preview.** Echophrase
is ahead of Handy on short dictations, by 1.9x to 2.5x at 4.4 s and 1.5x to
1.8x at 13.4 s. At 28.5 s the two sessions disagree: 1.1x ahead on 2026-12-01,
1.3x BEHIND on 2026-12-02 (both apps back to back on an untouched desktop, see
the next section). The README and the website claim "up to 2.5x" and say that
it is about level near 30 s.

What the comparison is, exactly:

- Each app on the model it was set to, not the same model on both. Echophrase:
  Parakeet TDT 0.6B v3 (multilingual) on DirectML. Handy 0.10.2: Parakeet
  Unified English 0.6B, Q8 GGUF, accelerator "auto", paste delay 60 ms
  (`paste_delay_ms`, as found in its settings).
- Hold-to-talk, the same clips played into both through a virtual audio cable,
  the same textbox, one machine, idle. Handy was measured a few hours before
  Echophrase's latest build.
- At 28.5 s there is no margin: 189-210 ms on 2026-12-01, 255-262 ms on
  2026-12-02, against Handy's 202-215 ms.

TODO:

- Find out why Echophrase's inference stage is sometimes 100-170 ms slower on
  an untouched desktop (next section), then decide on a GPU keep-warm during
  recording. Until then the 28.5 s result is "about level", not a win.
  Not built yet. Ideas, cheapest first: one dummy transcription when speech
  pauses (release usually follows within a few hundred ms; misses a release
  mid-word); one every few seconds, starting a few seconds into the recording
  (4.4 s clips were almost always fast and 28.5 s ones mostly slow, so the GPU
  seems to drop off after roughly 5-15 s; measure that first, it sets the
  interval). The kick must be a real-sized inference (~60 ms): a tiny ping on
  a second DirectML session did not keep the GPU up in the standalone tests.
  A kick still running at key release delays the paste by up to its length.

- Measure recordings longer than 30 s (the default recording cap is 30 s, the
  maximum 180 s; audio over 40 s is transcribed in chunks, which is a different
  code path).
- The 10-run comparison at all three lengths, both apps in one session.

### Both apps back to back on an untouched desktop (2026-12-02), 3 runs per clip

Hotkey release to text, ms, median (range). Build `ce58e06` (int8 decoder),
unlocked desktop, nobody at the machine, about 13 minutes for all three rows.
All 27 pastes landed and every transcript was exact.

| App | 4.4 s | 13.4 s | 28.5 s |
|---|---:|---:|---:|
| Echophrase, overlay on | 94 (92-262) | 115 (109-219) | 261 (255-262) |
| Echophrase, overlay off | 93 (82-96) | 201 (104-221) | 271 (195-296) |
| Handy 0.10.2 | 238 (217-238) | 206 (204-206) | 203 (202-206) |

Echophrase inference stage, median (`stages`): 60 / 80 / 228 ms with the
overlay on, 61 / 160 / 237 ms with it off. Every other stage matches the table
below, so all of the spread is inference.

- Echophrase has two speeds here. A run is either fast (82-115 ms at the two
  shorter lengths, 195 ms at 28.5 s) or 100-170 ms slower, and the slow ones
  are most of the 28.5 s runs (5 of 6). Handy does not move.
- Likely cause, NOT confirmed: the GPU clocks down while nothing draws, and
  the inference that follows a quiet recording runs before it ramps back up.
  The size matches the idle-gap effect measured in the standalone harness
  (see the int8 section), and right after the run `nvidia-smi` showed the GPU
  at 660 MHz (P5). The 2026-12-01 runs were on a desktop in use or on other
  sessions and did not show it.
- The overlay is not the cause: on and off behave the same.
- Follow-up the same day, 28.5 s clip, 4 runs each, `nvidia-smi` sampled every
  250 ms. As is: 137, 145, 211, 248 ms. With a small WebGL animation running
  in another window: 156, 158, 162, 164 ms. The GPU clock was NOT low at key
  release in any run (1700-2400 MHz), so "clocked down" is too simple. What
  did separate the runs was the reported performance state: P5 at release in
  both slow runs, P3 in all six others. Eight runs is thin, but a steady GPU
  load removed the slow runs, at the price of the fastest ones (contention).
  A keep-warm during recording looks worth building and measuring.
- A real dictation into an otherwise quiet desktop is this case, so treat the
  28.5 s numbers in the next table as the best case.

### End to end after the fixed-shape and key-release fixes, 3-4 runs per clip

Hotkey release to text in a textbox, median ms, same machine and method.

| App | 4.4 s | 13.4 s | 28.5 s |
|---|---:|---:|---:|
| Echophrase, fixed shape + fast key release (4 runs) | 110 | 146 | 195 |
| Echophrase, fixed shape only (3 runs) | 124 | 170 | 251 |
| Handy (3 runs, same session as the row above) | 210 | 213 | 215 |
| Echophrase before both (3 runs) | 268 | - | - |

Echophrase median per stage (`e2e_latency.py stages`), fixed shape only and
then with the fast key release:

| Stage | 4.4 s | 13.4 s | 28.5 s | 4.4 s | 13.4 s | 28.5 s |
|---|---:|---:|---:|---:|---:|---:|
| | fixed shape only | | | + fast key release | | |
| Hotkey release to stop command | 12 | 8 | 48 | 2 | 2 | 2 |
| Capture stop | 8 | 8 | 8 | 8 | 8 | 7 |
| Inference | 75 | 114 | 162 | 69 | 108 | 158 |
| Frontend | 14 | 13 | 14 | 16 | 14 | 15 |
| Keystroke | 13 | 13 | 12 | 12 | 12 | 12 |

- Inference was ~217 ms on the 4.4 s clip before the fixed shape.
- The "hotkey release to stop command" stage was never ours: `global-hotkey`
  polls for the key release every 50 ms on Windows, so the stop arrived 0-50 ms
  late (per run: 12, 10, 28, 49, 8, 4, 48, 44, 50 ms). The hold length fixes the
  poll phase, which is why the 28.5 s clip always drew ~48 ms. We now poll the
  held key every millisecond ourselves: 2 ms in all 12 runs. See KNOWN_ISSUES.md
  ("Windows: key release arrives up to 50 ms late").
- What is left grows with length: the decoder runs once per token (standalone:
  encoder a flat ~48 ms at the padded shape, decoder ~0.5 ms per token on
  DirectML, 158 calls = 81 ms on the 28.5 s clip).

### int8 decoder on the CPU (the first Model Update)

The decoder makes one call per token and reads all of its weights each time.
Per call, decoder alone (`decoder_joint-model*.onnx`, onnxruntime 1.32 CPU):

| Decoder | Where | 1 thread | 2 threads | 4 threads |
|---|---|---:|---:|---:|
| fp32, 72 MB | CPU | 1.89 ms | 1.20 ms | 0.82 ms |
| fp32, 72 MB | DirectML | ~0.5 ms | - | - |
| int8, 18 MB | CPU | 0.38 ms | 0.26 ms | 0.18 ms |

fp32 on the CPU is memory-bound (72 MB does not fit in cache); int8 does fit.
Whole inference, standalone, encoder padded on DirectML, median-ish of 5 runs:

| Decoder | 4.4 s | 13.4 s | 28.5 s |
|---|---:|---:|---:|
| fp32 on DirectML (before) | ~61 ms | ~95 ms | ~135 ms |
| int8 on CPU, 2 threads | ~58 ms | ~74-79 ms | ~91-108 ms |

In the app (4 runs per clip, the machine was in use during this run, so treat
it as rough; 3 of the 15 pastes missed the bench textbox):

| | 4.4 s | 13.4 s | 28.5 s |
|---|---:|---:|---:|
| Inference stage, fp32 on DirectML | 69 ms | 108 ms | 158 ms |
| Inference stage, int8 on CPU | 76 ms | 100 ms | 132 ms |
| Hotkey release to text, int8 on CPU | 114 ms | 159 ms (2 runs) | 180 ms |

- The gain is real only on long dictations: about 15% of the inference stage
  at 28.5 s, nothing measurable at 4.4 s (24 tokens).
- The app's inference stage varies by session, and the reason is not pinned
  down (the stage wraps the same `transcribe_samples` call as the standalone
  harness). Hotkey-only runs with no paste target measured 62-67 ms (5 s clip)
  and 102-109 ms (30 s clip), the same as the best standalone runs; with the
  overlay off 65-74 and 102-120 ms. Those runs were logged as "session
  locked", which was never verified (the bench had failed once to take the
  foreground and was not retried). On the desktop in use: 76 and 132 ms. On an
  untouched unlocked desktop (2026-12-02, section above): 60 and 228 ms, the
  same with the overlay on or off. Not tested: the main window hidden to tray.
- Standalone numbers in this file are back-to-back runs. After an idle gap the
  harness is erratic: with 5-25 s between runs the 4.4 s clip took 65-277 ms
  and the 28.5 s clip 135-332 ms (fp32 decoder). The GPU idles at ~260 MHz
  (P8; 2895 MHz under load, `nvidia-smi`) and the first work after a pause
  runs before it ramps up. A full inference every second during the gap keeps
  it at 63-67 / 133-148 ms; a busy CPU thread or a 1 ms ping on a second small
  DirectML session does not. The effect comes and goes between runs. The app
  did not show it on 2026-12-01 but most likely did on 2026-12-02 (untouched
  desktop, section above). No keep-warm has been added yet.
- Text was identical to the fp32 decoder on all five test clips (four TTS, one
  real voice). That is a small sample.
- CPU-only (encoder on CPU too): 28.5 s clip ~1640 ms with the fp32 decoder,
  ~1370 ms with int8.
- Existing installs get the file through the Model Update prompt (18 MB, no
  restart); new downloads include it. Measured once on this machine: click to
  reloaded model in about 5 s.
- Model load in the app with the fix: `from_pretrained` 2.7 s, warm-up at the
  40 s shape 0.5 s, the two timed runs that decide on padding 0.3 s (72 ms
  padded vs 219 ms unpadded), 3.6 s in total.

### End to end before any latency work, 4.4 s clip, 4 runs

| App | Median |
|---|---:|
| Echophrase 1.2.1 (Parakeet TDT 0.6B v3, DirectML) | ~355 ms |
| Handy (Parakeet Unified EN Q8 GGUF, Vulkan, 60 ms paste delay) | ~261 ms |

Measured with `scripts/bench/e2e_latency.py` (plays the clip into VB-CABLE, which
the app records from; presses and releases the push-to-talk key; timestamps the
first edit in a focused textbox). The script cannot run on a locked Windows
session: neither the hotkey nor the paste is delivered there.

### Inference only (no app, no audio capture, no paste)

Median of 3 warm runs per clip, same model files the app uses. **In the two
DirectML rows the 4.4 s clip was the first inference after the load**, which
is why it alone is fast; see the next section.

| Model | Provider | 4.4 s | 13.4 s | 28.5 s |
|---|---|---:|---:|---:|
| Parakeet TDT 0.6B v3 (parakeet-rs 0.3.4, shipped up to v1.2.1) | DirectML | 40 ms | 213 ms | 265 ms |
| Parakeet TDT 0.6B v3 (parakeet-rs 0.4.4) | DirectML | 44 ms | 240 ms | 280 ms |
| Parakeet TDT 0.6B v3 (parakeet-rs 0.4.4) | CPU | 283 ms | 658 ms | 1485 ms |

Two things follow from this:

- **Correction:** an earlier version of this section said inference is about
  40 ms of the ~355 ms end-to-end time on the short clip. That 40 ms was an
  artifact of the 4.4 s clip being the first shape the session saw. In the app
  no dictation matches the first shape, so inference was ~217 ms of the total
  (in-app stage medians: hotkey release to stop command 18 ms, capture stop
  6 ms, inference 217 ms, frontend 14 ms, keystroke 9 ms). Everything outside
  inference is about 50 ms.
- The first inference after a model load took ~1080 ms. The model load now
  runs a warm-up clip, so the first dictation no longer pays that.

### DirectML: only the first input shape is fast (2026-12-01)

Same machine. Session options: 1 intra-op thread, memory pattern off,
sequential execution. Standalone harness (no app).

A DirectML session runs the first input shape it sees on a fast path and
every other length on a slow one:

| Test (4.4 s clip) | Inference |
|---|---:|
| Same length as the first inference after load | ~45 ms |
| Any other length, first time or repeated | ~200-270 ms |
| Two lengths alternating | ~220-240 ms each |
| Same as the first length, 8 s idle between runs | ~40-45 ms (idle is not the cause) |

Length sweep after a 2.0 s first inference (parakeet-rs 0.3.4): 3 s 265 ms,
4.4 s 216, 6 s 200, 9 s 206, 13.4 s 221, 16 s 246, 20 s 245, 28 s 340. A flat
~200 ms floor, whatever the length. `ep.dml.disable_graph_fusion=1` and
`ep.dml.disable_memory_arena=1` changed nothing.

The fix: zero-pad the encoder features (not the audio) to one fixed 40 s
shape, pass the real length, stop decoding at `encoded_lengths`, and make the
warm-up at load the first inference. parakeet-rs 0.4.4 with our patch, median
of 5 runs:

| Clip | Unpadded (first shape: 1 s tone) | Padded to 40 s (first shape: 40 s) | Text vs unpadded |
|---|---:|---:|---|
| 2.0 s real voice (`tests/audio/test-1-2.wav`) | - | 60 ms | identical |
| 4.4 s TTS | 186 ms | 62 ms | identical |
| 13.4 s TTS | 226 ms | 90 ms | identical |
| 28.5 s TTS | 284 ms | 133 ms | identical |

Clips with added noise (-25 dBFS) also kept identical text (measured on the
0.3.4 patch: 75 / 104 / 150 ms at 4.4 / 13.4 / 28.5 s).

- **Padding the audio does not work.** Zero-padding and noise-floor padding the
  samples to 40 s both returned empty text on the real voice clip and on the
  noisy 4.4 s clip. Clean TTS passed and hid it.
- **GPU memory is not higher.** After load, warm-up and the three TTS clips, the
  process held 2,858 MB dedicated GPU memory padded to 40 s against 2,931 MB
  unpadded (`\GPU Process Memory\Dedicated Usage`). A 30 s pad measured the
  same 2,858 MB, so there is nothing to gain from a smaller pad.
- **On CPU the padding is a large loss**: the 4.4 s clip took ~209 ms unpadded
  and ~1640 ms padded to 40 s. DirectML is the Windows default and falls back
  to the CPU silently, so the app times a 5 s clip both ways at model load and
  keeps the padding only if it was not slower. CPU and CoreML never pad.
- An unpadded run between padded ones does not undo the fast padded shape
  (padded 67 ms, unpadded 243 ms, padded again 64 ms).
- **Running the decoder on the CPU is slower** (encoder padded on DirectML,
  `from_pretrained_with_joint_config`): 28.5 s clip 133 ms with the decoder on
  DirectML, 356 ms on 1 CPU thread, 173 ms on 4. 4.4 s clip: 64 / 96 / 81 ms.

Background and the code that enforces this: KNOWN_ISSUES.md ("DirectML: only
the first input shape is fast").

### Cohere Transcribe 2 Nano beside the other models (2026-12-30)

RTX 5080, Windows 11, ONNX Runtime 1.24.4, DirectML 1.15.4. The app's own Rust path
(`transcribe_source`, release build without LTO), no capture and no paste, one process per model,
all in one sitting on an idle machine. Median of 7 warm runs (test `bench_speech_models`). The TTS
clips are the ones used above; the real clips are read speech (FLEURS).

| Model | 4.4 s TTS | 13.4 s TTS | 28.5 s TTS | 10.0 s real (en) | 25.7 s real (en) | 24.7 s real (ja) |
|---|---:|---:|---:|---:|---:|---:|
| Parakeet TDT 0.6B v3 (DirectML, int8 decoder on CPU) | 58 ms | 74 ms | 95 ms | 64 ms | 86 ms | not supported |
| **Cohere Transcribe 2 Nano (encoder on DirectML)** | **144 ms** | **320 ms** | **703 ms** | **241 ms** | **483 ms** | **679 ms** |
| Cohere Transcribe 2 Nano (CPU only) | 308 ms | 619 ms | 1246 ms | 501 ms | 933 ms | 1102 ms |
| Qwen3-ASR 0.6B (automatic device) | 950 ms | 2722 ms | 6790 ms | 2056 ms | 4466 ms | 4755 ms |

| Model | Load + first 2 s clip | Dedicated GPU memory | RAM (process working set) |
|---|---:|---:|---:|
| Parakeet TDT 0.6B v3 | 4.1 s | 2,786 MB | 513 MB |
| Cohere Transcribe 2 Nano (encoder on DirectML) | 4.1-4.8 s | 1,247 MB | 0.6-0.75 GB, 1.6 GB peak while loading |
| Cohere Transcribe 2 Nano (CPU only) | 1.8 s | none | 1.2 GB |
| Qwen3-ASR 0.6B | 5.5 s | 5,853 MB | 2.2 GB |

- Unloading (model switch, idle unload) gives it all back: 0 MB of GPU memory and 168 MB of RAM left
  in the test process.
- Loads had a warm shader cache; a first load on a new GPU was not measured. About half a
  second of the Nano load is checking the 767 MB encoder's SHA256, which will be longer on a CPU
  without SHA instructions.
- Nano's encoder takes ~47 ms at its one padded shape and ~285 ms at any other. The rest is the
  decoder: about 5-6 ms per token on 4 CPU threads, so a slower CPU makes it slower. No laptop and
  no other GPU was measured.
- If DirectML has no usable GPU, the app keeps the int8 CPU encoder. Simulated by running the fp16
  encoder without DirectML: a 5 s clip took 4.2 s padded, 707 ms unpadded and 327 ms with int8. The
  CPU encoder is also tried when the padded run takes over 150 ms (slow or busy GPU), which adds
  over a second to that load. No slow GPU was measured.
- **Accuracy is a smoke test, not a benchmark:** 28 FLEURS clips, 2 per language, compared with
  Cohere's own transcripts of them. Exact on 27 of 28 with DirectML (0.16% mean error) and 26 of 28
  on the CPU (0.22%). Both write "29" for "二十九" in one Chinese clip; the CPU also gets one word of
  a French clip wrong. The Python reference makes the same changes with the same files.
- macOS: not measured. The model runs on the CPU there.

### Streaming model spike (transcribe while recording)

Candidate: `nemotron-labs-unified-asr-0.6b` (25 languages, offline + buffered
streaming, ONNX export from the `altunenes/parakeet-rs` Hugging Face repo, about
2.55 GB fp32, OpenMDW-1.1 license) through parakeet-rs 0.4.4 `ParakeetUnified`,
default streaming config (0.56 s chunks, 0.56 s right context, 5.6 s left
context). "Release" is the work left when the key is released: the last chunk
plus `flush()`.

| Provider | Mode | 4.4 s | 13.4 s | 28.5 s | Per 0.56 s chunk (median / max) |
|---|---|---:|---:|---:|---:|
| DirectML | TDT v3 batch (unpadded; 4.4 s was the first shape) | 44 ms | 240 ms | 280 ms | - |
| DirectML | Unified streaming, release | 245 ms | 584 ms | 566 ms | ~290 / ~330 ms |
| DirectML | Unified batch | 270 ms | 939 ms | 2215 ms | - |
| CPU | TDT v3 batch (today) | 283 ms | 658 ms | 1485 ms | - |
| CPU | Unified streaming, release | 463 ms | 678 ms | 630 ms | ~340 / ~400 ms |
| CPU | Unified batch | 311 ms | 845 ms | 1697 ms | - |

- On DirectML, streaming with this model is slower at release than TDT v3 batch
  at every length tested. Each chunk re-encodes a ~6.7 s window, so the GPU is
  busy about half the time while recording.
- On CPU, streaming is about even at 13 s and 2.4x faster at 28.5 s, and
  slower on short clips. The CPU here is fast; a slower one may not keep up
  with real time (a chunk has to finish in under 0.56 s).
- Word error rate on these clips was 0% everywhere except Unified batch at
  13.4 s (8.8%, a garbled sentence boundary). TTS audio is too easy to rank
  accuracy; NVIDIA's model card reports English WER of 4.68 full context vs
  5.68 at this streaming setting.
- parakeet-rs 0.4.4 pins `ort` to exactly 2.0.0-rc.15. It loaded our ONNX
  Runtime 1.24.4 and DirectML 1.15.4 without changes in the spike, and the
  opset 23 export ran on DirectML.

## Parakeet TDT v3 on Apple Silicon: CPU vs Core ML (2027-01-01)

One Apple M5 Pro (24 GB, macOS 27.0.1), release build, through the app's own loader (`bench_speech_models`), median of 7 warm runs. Clips are synthesized speech (`say -r 170`), so accuracy here is only a word-count sanity check, not a word error rate. CPU is ONNX Runtime; Core ML is `transcription/coreml_parakeet` with the encoder on the GPU.

| Clip | CPU | Core ML | Ratio |
|---|---:|---:|---:|
| 5 s | 89 ms | 35 ms | 2.5x |
| 15 s | 231 ms | 59 ms | 3.9x |
| 30 s | 453 ms | 101 ms | 4.5x |
| 60 s | 922 ms | 139 ms | 6.6x |
| 3 min 54 s | 3606 ms | 467 ms | 7.7x |

- The three longer Core ML rows were measured again on 2027-01-02, when windows started to be decoded in parallel (`PARALLEL_DECODERS`). One window at a time took 176, 291 and 1040 ms. The transcripts of 737 test clips did not change.
- Load plus first clip: 3.2 s CPU, 4.6 s Core ML.
- Peak process memory (`ri_lifetime_max_phys_footprint`): 2747 MB CPU, 198 MB Core ML. The Core ML figure may not count memory held on the GPU side.
- Not measured: other Macs, real recorded speech, a cold first load, clips over 4 minutes.

Repro: `ECHOPHRASE_BENCH_CLIPS=<dir of 16 kHz wavs> ECHOPHRASE_BENCH_MODEL=parakeet-tdt-0.6b-v3 cargo test -p echophrase --release --lib cohere_transcribe::e2e_tests::bench_speech_models -- --ignored --nocapture --test-threads=1` (needs `ORT_DYLIB_PATH`; the Core ML rows need the Model Update installed).

## Cohere Transcribe 2 Nano on Apple Silicon: CPU vs Core ML (2027-01-01)

Same machine, clips and method as the Parakeet section above. CPU is ONNX Runtime (int8); Core ML is `transcription/coreml_cohere` with the encoder on the GPU and the decoder on the CPU. Other apps were open (load average about 4).

| Clip | CPU | Core ML | Ratio |
|---|---:|---:|---:|
| 5 s | 139 ms | 79 ms | 1.8x |
| 15 s | 302 ms | 145 ms | 2.1x |
| 30 s | 605 ms | 250 ms | 2.4x |
| 60 s | 1235 ms | 513 ms | 2.4x |
| 3 min 54 s | 4799 ms | 1984 ms | 2.4x |

- Load plus first clip: 0.6 s CPU, 2.7 s Core ML (the GPU compiles the encoder once per process, about 1.8 s, during the load-time warm-up).
- Peak process memory: 1430 MB CPU, 296 MB Core ML. The Core ML figure may not count memory held on the GPU side.
- Transcripts: the same words as the CPU path on all five clips, in clean and verbatim mode. One comma differs in the longest.
- Not measured: other Macs, real recorded speech, other languages, a first load after a macOS update.

Repro: as above with `ECHOPHRASE_BENCH_MODEL=cohere-transcribe-2-nano`. Transcript comparison: the ignored test `coreml_cohere::tests::agrees_with_the_onnx_engine`.

### Our own decoder (2027-01-02)

The Core ML decoder model took most of the time (218 of 262 ms on the 30 s clip, 1.5 ms per token). `transcription/coreml_cohere/decoder` replaces it: the same computation from the same weight file, as integer arithmetic on the CPU's fast cores (design and reasons in that module's docs). The encoder and the cross-attention projection are still Core ML. Same machine, clips and method; both columns measured the same day, the Core ML decoder through `ECHOPHRASE_COREML_DECODER=1`.

| Clip | Core ML decoder | Our decoder | Ratio |
|---|---:|---:|---:|
| 5 s | 88 ms | 47 ms | 1.9x |
| 15 s | 154 ms | 82 ms | 1.9x |
| 30 s | 257 ms | 128 ms | 2.0x |
| 60 s | 524 ms | 193 ms | 2.7x |
| 3 min 54 s | 2057 ms | 542 ms | 3.8x |

- Run to run these move by about 5% (two runs: 47/48, 81/83, 125/132, 191/195, 536/548 ms).
- Where the time goes at 30 s: features 7 ms, encoder 24 to 31 ms, projection 3 ms, copying its output 1.4 ms, decoding 80 ms (137 steps of 0.59 ms). The encoder always runs its fixed 35 s shape, so a 5 s clip still pays 29 ms before the first token: that is the floor for short clips. The GPU is also slower after a pause: 24 ms back to back, 31 ms with 40 ms or more between runs.
- One step of the decoder reads 72 MB of weights. The matrix passes alone take 0.42 ms on five threads; the same passes as Metal compute kernels took 0.72 ms (and 0.91 ms when each step is submitted on its own), which is why the decoder is on the CPU. A whole step takes 0.59 ms on five threads (all five fastest cores of this Mac, the default) and 0.60 ms on eight.
- Long recordings gain more because the clips are encoded on a second thread while the decoder works, and the decoder advances up to four clips in one pass over the weights.
- Load plus first clip: 2.0 s with either decoder. Peak process memory: 339 MB at 5 s to 393 MB at 3 min 54 s (Core ML decoder: 276 to 307 MB). The difference is the 76 MB weight file, held in memory.
- Transcripts against the Core ML decoder (`coreml_cohere::tests::text_matches_the_core_ml_decoder`): 362 of 365 clips identical (the 5 bench clips and 360 short cuts, 17,857 words). The three differences are near ties: two in the last word of a clip cut mid-word ("spread." for "spreadsheet.", a dropped "it."), one "6.30" for "6 30".
- Scores against the Core ML decoder (`logits_match_the_core_ml_decoder`): over 551 steps the largest difference in any token's score is 0.22 (mean of the per-step largest 0.095), and the best token is the same in every step. Core ML computes in Float16; ours is exact integer sums of 16-bit activations.
- Other chips: the warm-up times 16 steps of both decoders and keeps the faster one (`keep_faster_decoder`), so a Mac where ours is slower stays on the Core ML decoder.
- Not measured: any other Mac (M1 to M4, or one with fewer fast cores), macOS 14 to 26, real recorded speech, other languages, a Mac under memory pressure or on battery in Low Power Mode.
