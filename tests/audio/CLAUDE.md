# tests/audio - Audio Test Fixtures

## Fixtures

| File | Spec | Content | Used by |
|------|------|---------|---------|
| `test-1-2.wav` | 16 kHz, mono, 16-bit, ~2s, quiet (peak ~0.055) | A voice saying "Test one, two." | `test_transcribe_audio_file` (commands/transcription.rs), `transcription/tests.rs`, `minimal_test.rs` |
| `mandarin-sample.wav` *(local-only, not committed)* | 16 kHz, mono, 16-bit, ~4s | Any Mandarin sentence (e.g. TTS: 我想要一杯咖啡，谢谢。) | `qwen3_asr` `e2e_mandarin_fixture_s2t` (skips when absent). Generate: `edge-tts --voice zh-CN-XiaoxiaoNeural --text ... --write-media out.mp3` then `ffmpeg -i out.mp3 -ar 16000 -ac 1 -sample_fmt s16 mandarin-sample.wav` |
| `golden/cohere-mel-test-1-2.json` | Every 8th feature frame of `test-1-2.wav`, 6 decimals | Log-mel features from the Python reference | `cohere_transcribe/mel.rs` parity test. Regenerate: `python scripts/bench/cohere_transcribe.py mel-golden tests/audio/test-1-2.wav <out>` |
| `formats/test-1-2.{mp3,m4a,flac,ogg,mp4}` | ~2s each, derived from `test-1-2.wav` (FLAC is 8 kHz to stay small; MP4 has a black video track) | Same "Test one, two." in each container | `echo-audio` `decode::tests`, `cli/tests/transcode.rs` |
| `formats/truncated.mp3` | First 40% of `test-1-2.mp3` | Must decode partially, not error | `decode::tests::truncated_file_keeps_what_decoded` |

Regenerate the `formats/` files with `tests/audio/regen-formats.sh` (needs local
ffmpeg; outputs are committed because CI has none). Keep each under ~20 KB. Stereo /
44.1 kHz WAV coverage is built in-test with `hound`, not a fixture.

`test-1-2.wav` is the maintainer's (Dylan Hunt's) own voice, recorded for this
project and published with their consent under the repo license.

Expected transcript: **"Test one, two."** - if a pipeline change garbles this,
the change broke preprocessing (resample/downmix/normalize) or decoding.

The file is intentionally QUIET: it exercises peak normalization (the pipeline
normalizes to 0.8 peak via `echo_audio`). Don't replace it with a loud take.

## Running the fixture-based tests

```bash
# Real end-to-end transcription (ignored by default - loads the actual model):
cargo test -p echophrase test_transcribe_audio_file --lib -- --ignored --nocapture
# Platform expectation: CoreML on macOS, DirectML on Windows, CPU on Linux
# (see the per-platform assertions in commands/transcription.rs).
```

### Cohere Transcribe (opt-in, real model)

Needs the downloaded model and a local folder of fixtures that are not committed:

- `samples.json` and `audio/` from the `tests/` folder of
  [CohereLabs/cohere-transcribe-2.0-nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano)
  at revision `d99838e261282b5198596c33d7a106ca66230ff0` (FLEURS clips, CC-BY-4.0, about 16 MB)
- `bcn_weather.mp3` from the `hf-internal-testing/dummy-audio-samples` dataset

```bash
# Windows: use the staged runtime, and put its folder on PATH for DirectML.dll
export ORT_DYLIB_PATH=<repo>/src-tauri/resources/ort/directml/onnxruntime.dll
export ECHOPHRASE_COHERE_FIXTURES=<that folder>
cargo test -p echophrase --no-default-features --lib cohere_transcribe::e2e_tests -- --ignored --nocapture --test-threads=1
```

On Windows each test covers the CPU and DirectML; `ECHOPHRASE_TEST_PROVIDER=cpu` keeps most of them
off the GPU (not `directml_matches_cpu`, `switch_and_unload` and the ones with no provider loop). Settings go to a temp folder. A test whose
model or fixture is missing prints `SKIP` and passes, so read the output.

`bench_speech_models` (same module) prints load time and latency of Cohere Transcribe, Parakeet
and Qwen3-ASR for the WAVs in `ECHOPHRASE_BENCH_CLIPS`. Run it with `--release` on an idle machine.

## Hands-free LIVE E2E (no fixture - TTS through the speakers)

For verifying the real capture stack (mic -> in-memory buffer -> transcribe ->
paste) without a human speaking, drive the app with the record hotkey and
macOS text-to-speech:

```bash
# App must be running (bun run tauri:dev:mac). Terminal needs accessibility +
# the mic must be able to hear the speakers.
osascript -e 'tell application "System Events" to key code 105'  # F13: start
sleep 1
say -r 170 "Testing the unified in memory audio pipeline, one two three"
sleep 1
osascript -e 'tell application "System Events" to key code 105'  # F13: stop
sleep 5
pbpaste  # transcript lands on the clipboard via paste-at-cursor
```

Why this works: `key code 105` is F13 (the remapped Dictation key = default mac
record hotkey), and `say` produces real acoustic audio the microphone captures,
so the whole cpal/CoreAudio -> 16 kHz mono buffer -> model -> output path is
exercised exactly as a user would. Verify in-memory capture by confirming no
new `*.wav` files appear during the cycle.
