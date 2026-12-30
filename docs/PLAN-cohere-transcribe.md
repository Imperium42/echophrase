# Plan: Cohere Transcribe 2 Nano as a built-in model

Written 2026-12-30 on Windows 11 (RTX 5080), branch `feat/cohere-transcribe`.
Audience: the agent implementing this, then the reviewer. Delete this file when the work
has shipped; the durable parts move to `BENCHMARKS.md`, `KNOWN_ISSUES.md` and the docs site.

**Status 2026-12-30: Phases 1 to 7 are implemented.** Where the work contradicted this plan, the
text below was corrected and marked "(corrected)". The Rust numbers are in `BENCHMARKS.md`
("Cohere Transcribe 2 Nano beside the other models"). Open: Phase 8, the Mac run (8.3), the
manual checklist (8.4).

Everything under "Measured" was run for this plan with ONNX Runtime 1.24.4 and DirectML
1.15.4 (the versions `scripts/ensure-ort.mjs` pins). Everything under "Cohere's own claims"
is copied from Cohere and was not checked.

## 1. Recommendation

**Go, as an optional multilingual model. Not as the default.**

- Ship **Cohere Transcribe 2 Nano** (450M, Apache-2.0) from the
  `istupakov/cohere-transcribe-2.0-nano-onnx` export. Parakeet TDT stays the default.
- It is 2 to 6 times slower than Parakeet on this machine (125-165 ms against ~58 ms on a
  4.4 s clip, 600-650 ms against ~100 ms on 28.5 s), so it does not replace Parakeet for
  European languages.
- It looks like a clear upgrade over Qwen3-ASR 0.6B for the languages it covers: far faster in
  our harness, more accurate on a small sample, a smaller download, and it has a clean mode.
  It covers 14 languages against Qwen3-ASR's 52, so Qwen3-ASR stays.
- **Do not ship the 2B model.** Not measured (see 3.6 for why that was enough).
- **One blocker for GPU on Windows**, with a tested workaround: the published encoder fails
  on DirectML. See 3.3 and decision D1.

What is still open is listed in section 9. The first three phases do not depend on any of it.

## 2. Background

### 2.1 What the model is

Source: Cohere's announcement, <https://cohere.com/blog/transcribe-2> (2026-12-07), the model
card <https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano> and the files in that repo.

- Two sizes: `cohere-transcribe-2.0` (2B) and `cohere-transcribe-2.0-nano` (450M). "Nano" is
  only the size name.
- Architecture, in Cohere's words: "conformer-based encoder-decoder. New FastConformer variant
  (+RoPE, RMSNorm, SwiGLU) with GQA decoder". Log-mel in, text and timestamps out. Trained from
  scratch. Nano's decoder has 4 layers (from the export's `config.json`).
- 14 languages: English, French, German, Italian, Spanish, Portuguese, Greek, Dutch, Polish,
  Chinese (Mandarin), Japanese, Korean, Vietnamese, Arabic.
- Automatic language detection, or a fixed language. The model never reports which language
  it detected.
- Word-level timestamps and forced alignment (extra encoder outputs). Out of scope here.
- Two transcript modes: `verbatim` (default, keeps fillers and repeats) and `clean`.
- Apache-2.0. `model_type: cohere_asr_v2` in the Hugging Face `config.json`.
- Clips up to 35 s (`max_audio_clip_s: 35` in `processor_config.json`); the card says longer
  segments may skip speech.

### 2.2 Cohere's own claims (not verified by us)

| Benchmark (WER %, lower is better) | Transcribe 2 (2B) | Nano |
|---|---:|---:|
| Open ASR Leaderboard, English, 7-dataset average (blog) | 4.39 | 5.22 |
| Open ASR, six European languages, average (blog) | 2.55 | 3.77 |
| FLEURS, 14 languages, average, CER for zh/ja/ko (card) | 2.99 | 4.51 |
| Long-form, six English datasets (blog) | 7.77 | 8.20 |
| SwitchLingua code-switching (blog) | 7.05 | 14.91 |

FLEURS per language from the model card, for the three models we care about (WER %, CER for
ja, ko, zh):

| Model | Avg | en | es | fr | de | it | pt | nl | pl | el | ar | ja | ko | vi | zh |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| cohere-transcribe-2.0-nano | 4.51 | 3.95 | 2.68 | 4.31 | 3.68 | 1.73 | 3.55 | 4.80 | 5.44 | 7.38 | 4.35 | 4.17 | 2.67 | 5.54 | 8.83 |
| parakeet-tdt-0.6b-v3 | n/a | 4.84 | 3.43 | 4.81 | 5.01 | 2.75 | 4.60 | 7.49 | 7.14 | 34.76 | n/a | n/a | n/a | n/a | n/a |
| Qwen3-ASR-0.6B | 11.82 | 4.11 | 4.35 | 6.97 | 6.43 | 4.98 | 5.91 | 13.98 | 24.44 | 48.13 | 17.99 | 8.50 | 3.28 | 8.68 | 7.73 |

Other claims: speed figures are for H100/H200 servers (Nano "exceeds 20,000x real time") and
say nothing about a desktop. The card warns that automatic language detection is worse on
clips under 4 s ("+2.29 pp for Nano on Common Voice clips under 3 s") and advises passing the
language on short utterances. Nano makes twice the errors of the 2B on code-switched speech.
Neither page mentions ONNX, DirectML or CoreML.

### 2.3 What kind of model this is

It is an **attention-based encoder-decoder (AED)** speech model, also called speech
seq2seq (Hugging Face loads it with `AutoModelForSpeechSeq2Seq`): a mel-input audio encoder
plus a small autoregressive text decoder that cross-attends to it. Whisper and NVIDIA Canary
are the same class. onnx-asr, the library the export was made for, files it under
`_ConformerAED` with the type id `cohere-transcribe-2`.

For comparison, our other models: Parakeet TDT is a transducer (no per-token decoder pass over
the audio), and Qwen3-ASR is an audio LLM (encoder plus a 28-layer decoder-only LLM).

## 3. Measured

Sample sizes are small. Read every accuracy number here as "no sign of a problem", not as a
benchmark.

### 3.1 The exports

| Repo | Variants | Opset | Ops outside ai.onnx | Feature length input | Verdict |
|---|---|---|---|---|---|
| `istupakov/cohere-transcribe-2.0-nano-onnx` @ `6ce832f` | fp32, fp16, int8; single-file graphs | 20 | none | yes (`length`, returns `encoder_mask`) | **Chosen** |
| `ryusei-46/cohere-transcribe-2-nano-ONNX` @ `6166e6d` | q4, int8h; single-file | 17 | `com.microsoft::MatMulNBits` | no | Rejected: cannot use the fixed-shape trick (3.4) |
| `onnx-community/cohere-transcribe-2.0-nano-ONNX` @ `772ddbc` | fp32, q4, q4f16; external `.onnx_data` files, merged decoder | 18 | `com.microsoft::MatMulNBits` | no | Rejected unmeasured beyond op placement: same missing length input, multi-file, larger |

- `MatMulNBits` does run on the DirectML provider in ORT 1.24.4 (243 of 243 nodes placed on
  DirectML in the onnx-community q4 encoder), so it was not the reason to reject those.
- The istupakov export is 3 days old (2026-12-27) and needs `onnx-asr >= 0.14.0`, which is
  not on PyPI yet (0.13.0 is the newest). Expect the repo to change: see the revision pin in
  Phase 1.
- Decoder interface of the chosen export (the simplest of the three): inputs `input_ids`
  `[batch, n]`, `encoder_embeddings` `[batch, frames, 8192]`, `encoder_mask`
  `[batch, frames]`, `decoder_mems` `[8, batch, past, 512]`; outputs `logits`
  `[batch, 1, 16384]`, `decoder_hidden_states` `[8, batch, past + n, 512]`. The first call
  passes the 6 prompt ids and an empty cache (`past = 0`).

### 3.2 Our pipeline reproduces the reference transcripts

`scripts/bench/cohere_transcribe.py` (new, numpy mel plus greedy decode, the reference for the
Rust port) against the transcripts Cohere ships in `tests/samples.json` (28 FLEURS test clips,
2 per language, 10 s and 25 s, produced with `transformers`):

| Variant | Where | Exact matches | Mean error against the reference transcript |
|---|---|---:|---:|
| fp32 encoder + fp32 decoder, language given, both modes | CPU | 55 of 56 | 0.00% (the miss is one punctuation mark) |
| fp32 encoder + fp32 decoder, auto language | CPU | 27 of 28 | 0.13% |
| fp32 encoder + int8 decoder | CPU | 27 of 28 | 0.13% |
| int8 encoder + int8 decoder | CPU | 23 of 28 | 0.42% |
| fp32 encoder (patched, 3.3) on DirectML + int8 decoder on CPU | DirectML | 27 of 28 | 0.17% |
| same, features padded to 40 s | DirectML | 27 of 28 | 0.13% |
| fp16 encoder (patched) on DirectML + int8 decoder on CPU, padded or not | DirectML | 27 of 28 | 0.13% |
| ryusei q4 encoder + q4 decoder | CPU | 17 of 28 | 1.8% |
| ryusei q4 encoder on DirectML + int8 decoder on CPU | DirectML | 19 of 28 | 0.8% |

So the mel front end, the prompt and the decode loop in the script are right, and the int8
decoder costs almost nothing. The plain int8 encoder drifts a little. The ryusei README
reports that a plain int8 encoder takes Japanese CER from 5.8 to 11.4%; our two Japanese
clips did not show it (same score as fp32), which with two clips proves nothing either way.

### 3.3 The published encoder does not run on DirectML

`encoder-model.onnx` and `encoder-model.fp16.onnx` both fail on the DirectML provider at the
first inference (or at session creation when the shapes are fixed):

```
Non-zero status code returned while running Reshape node. Name:'node_view_1'
... MLOperatorAuthorImpl.cpp(2853) ... 80070057 The parameter is incorrect.
```

Cause: the PyTorch exporter wrote `allowzero=1` on 139 of the 189 `Reshape` nodes, and those
reshapes also use `-1`. DirectML rejects that combination; the CPU provider accepts it.
Graph optimization level, `ep.dml.disable_graph_fusion` and fixing the batch dimension change
nothing. The decoders have the same attribute (40 nodes) and fail the same way, and there the
attribute is needed (the first step has a zero-length cache), so the decoder cannot go to
DirectML at all with this export. That costs nothing: see 3.4.

Workaround, tested: flip `allowzero` from 1 to 0 on the encoder's `Reshape` nodes. No encoder
tensor has a zero-sized dimension, so the meaning is unchanged. It can be done as a 139-byte
in-place patch of the published file with no re-serialization (file length unchanged):

| File | SHA256 as published | SHA256 after the 139-byte patch |
|---|---|---|
| `encoder-model.onnx` | `bc58341c88a9888b3e5c59a0b725817d1e1556c30cb420e541696ea84468d5bc` | `a7aba94786906f99a12d32f8cf4da2ea20069f7fcfcd1a286ad26d050ccc253f` |
| `encoder-model.fp16.onnx` | `70d47974de55cf7de246c4937fee8d99f558718cad954cd9630f37fa01abb953` | `0194194dce5db36b412f3a399ca957b44b1d19aed5cfdd6f64ab895e01526f69` |

Both patched files gave 27 of 28 exact matches on DirectML (table above). Other placement
notes for the fp32 encoder on DirectML: 2,815 nodes on DirectML, 154 on the CPU. The CPU ones
are shape arithmetic plus 4 `Gelu` nodes (opset 20 `Gelu` is not taken by DirectML here),
which adds 10 host/device copies. The fp16 encoder has no `Gelu` on the CPU.

### 3.4 Speed on Windows (RTX 5080, DirectML)

Median of 5 warm runs per clip, standalone Python harness (no app, no capture, no paste).
The three TTS clips are the ones `BENCHMARKS.md` uses (`scripts/bench/out/clips`); the two
real clips are FLEURS test clips from the Cohere repo. The machine was otherwise idle and the
ComfyUI queue was checked empty before and after every run; a few single cells were still
visibly disturbed and are not shown (a second pass of the same configuration replaced them).

| Configuration | 4.4 s TTS | 13.4 s TTS | 28.5 s TTS | 25.7 s real (en) | 24.7 s real (ja) |
|---|---:|---:|---:|---:|---:|
| **Nano: fp16 encoder on DirectML padded to 40 s, int8 decoder on CPU (4 threads)** | **125 ms** | **275 ms** | **605 ms** | 388 ms | 548 ms |
| Nano: fp32 encoder on DirectML padded to 40 s, int8 decoder on CPU (4 threads) | 164 ms | 329 ms | 655 ms | 452 ms | 587 ms |
| same, decoder on 2 threads | 182 ms | 395 ms | 807 ms | 556 ms | 771 ms |
| Nano: fp32 encoder on DirectML, NOT padded | 383 ms | 522 ms | 982 ms | 837 ms | 860 ms |
| Nano: CPU only, int8 encoder + int8 decoder | 335 ms | 604 ms | 1217 ms | 913 ms | 1078 ms |
| Nano, ryusei q4 encoder on DirectML (cannot pad) + its int8 decoder on CPU | 413 ms | 519 ms | 784 ms | 605 ms | 676 ms |
| Nano, ryusei q4 encoder and q4 decoder both on DirectML | 925 ms | 2231 ms | 3765 ms | 3500 ms | 3679 ms |
| Qwen3-ASR 0.6B int4, all sessions on DirectML (Python port of our backend) | 932 ms | 3183 ms | 8337 ms | 5616 ms | 5331 ms |
| Parakeet TDT 0.6B v3 (from `BENCHMARKS.md`, 2026-12-01, same machine and TTS clips, not re-run) | ~58 ms | ~74-79 ms | ~91-108 ms | - | - |

What this says:

- **The fixed-shape lesson applies.** The encoder takes ~70 ms (fp32) or ~47 ms (fp16) at one
  padded shape and 230-270 ms at any other. Padding the FEATURES to 40 s with the true
  `length` passed gave identical text on 7 of 7 clips on the CPU and unchanged accuracy on
  DirectML. This needs the `length` input, which only the istupakov export has: padding the
  ryusei encoder made it invent text ("... near the river bank. The dog is a little bit more
  aggressive. ...").
- **The decoder belongs on the CPU.** On DirectML it cost ~35 ms per token (ryusei q4); the
  istupakov decoder cannot load there at all. On the CPU the int8 decoder costs ~5 ms per
  token at 4 threads, and this is now the whole bottleneck: 90, 250 and 570 ms of the three
  TTS rows.
- **Trim the padded frames before decoding.** The decoder re-reads the whole
  `encoder_embeddings` tensor every token. Cutting the tensor and mask back to the valid
  frame count took the 4.4 s clip from 192 to 164 ms. The numbers above include it.
- The decoder cost is a property of this export (it unpacks an `[frames, 8192]` tensor per
  token). The ryusei decoder, which takes the cross-attention tensors ready-shaped, ran at
  ~3 ms per token. A faster decoder graph is the obvious later gain and is not in this plan.
- Qwen3-ASR's row comes from a Python port of `qwen3_asr/` that copies the KV cache through
  numpy every step, so the app may be faster than this. It was not measured in the app. Treat
  "several times slower than Nano" as likely and the exact factor as unknown.
- Parakeet was not re-run in this session. Its row is the documented app-equivalent path
  (padded encoder on DirectML, int8 decoder on CPU).

Load time and memory (same harness):

| Configuration | Session creation | Warm-up | Process RAM | Dedicated GPU memory |
|---|---:|---:|---:|---:|
| fp16 encoder (DirectML) + int8 decoder (CPU) | 1.4 s + 0.3 s | 0.5 s | ~740 MB | 1,241 MB |
| fp32 encoder (DirectML) + int8 decoder (CPU) | 2.0-2.4 s + 0.3 s | 0.5 s | ~800 MB | 2,040 MB |
| int8 encoder + int8 decoder, CPU only | 1.1 s + 0.3 s | 0.2 s | 0.9-1.2 GB | none |
| Qwen3-ASR 0.6B, DirectML | 3.3 s | 1.4 s | 0.9-1.5 GB | 3.5-5.8 GB |

Warm shader cache in every row; the cold first load on a new GPU was not measured.

### 3.5 Accuracy against the other models

Same 28 FLEURS clips, scored against the FLEURS reference text with a crude normalizer
(lowercase, punctuation removed, no number normalization), so the absolute values are
inflated and only the comparison means anything. One Portuguese clip is excluded because its
reference text does not match its audio (every model scores 92-96% on it). **27 clips, 2 per
language. This is a smoke test.**

| Group | Nano fp32 | Nano fp32 + int8 decoder | Nano int8 | Parakeet TDT v3 (fp32, onnx-asr 0.13 greedy) | Qwen3-ASR 0.6B int4 (auto language) |
|---|---:|---:|---:|---:|---:|
| 9 European languages (17 clips, WER) | 5.9% | 5.9% | 5.5% | 9.7% | 19.8% |
| zh, ja, ko (6 clips, CER) | 12.4% | 11.7% | 11.7% | not supported | 17.4% |
| ar, vi (4 clips, WER) | 8.6% | 8.6% | 8.6% | not supported | 17.2% |

Parakeet's Greek clips (28% and 35%) carry most of its gap; on the other European clips it
is level with Nano. Nano's Chinese output uses ASCII commas with full-width full stops.

Other behavior checked on the CPU:

- **Silence and noise return nothing.** White noise at -40 dBFS (3 s and 10 s), a 120 Hz hum
  and near-silence all produced a single `<|nospeech|>` token and empty text, with the
  language given or not. No fixed-string hallucination was seen (4 synthetic inputs).
- **Short clip.** `tests/audio/test-1-2.wav` (2 s, quiet) gives `Test one two.` in every
  mode, auto language or English. Note: no comma, where Parakeet gives `Test one, two.`.
- **Clean mode works**, see 6.

### 3.6 The 2B model

Not downloaded, not run. Ruled out on what is known:

- No export of it has a feature length input (istupakov has published only Nano), so on
  DirectML it would run on the slow unpadded path, which already costs Nano 230-350 ms before
  the decoder starts, with four times the weights.
- Size: 2.3 GB for the q4 encoder and decoder, 8.9 GB for fp32.
- Nano is already 2 to 6 times slower than Parakeet here.

Revisit only if a length-aware 2B export appears. Because the backend reads its dimensions
from `config.json` (Phase 2), such an export would need a registry entry and no new code.

### 3.7 Not verified

- **macOS / CoreML: nothing was measured.** See section 8 for the steps. Known from the
  onnx-asr source: it excludes CoreML for this decoder ("CoreML rejects the empty decoder
  cache on the first step"). Whether the encoder runs on CoreML, and whether it is faster
  than the CPU there, is unknown. A native CoreML conversion exists
  (`FluidInference/cohere-transcribe-2.0-nano-coreml`) but is not usable through ONNX Runtime.
- (Resolved: the Rust port, and Qwen3-ASR and Parakeet on the same day. See `BENCHMARKS.md`.)
- Cold DirectML shader compile time for this encoder on a new GPU.
- Other GPUs (AMD, Intel, older NVIDIA), and DirectML on arm64.
- Japanese accuracy of the int8 encoder beyond two clips.
- Clean mode outside English (the reference file has clean transcripts for all 14 languages,
  but on read speech, where clean and verbatim are the same text).
- Auto language detection on real short dictations (the card says under 4 s is weaker).

## 4. Decisions

Settled here (the implementer should not reopen these without a measurement):

- **Export:** `istupakov/cohere-transcribe-2.0-nano-onnx`, pinned to revision
  `6ce832f4e483165db459b89e41fddb5fa764778f`.
- **Files and SHA256** (all as published; text files are pinned too, which the manifest allows):

| File | Bytes | SHA256 | Used |
|---|---:|---|---|
| `encoder-model.int8.onnx` | 395,566,171 | `6dbf416a67c1fd426b4b14af46351da7ab04d6068db56160cd56c5e515dd9534` | CPU provider (all platforms) |
| `decoder-model.int8.onnx` | 93,081,543 | `294c0e8cbedd6e4a1dca5b35fb9a01e76ece91e398ca434f2ac2cbeef1a88598` | always, on the CPU |
| `encoder-model.fp16.onnx` | 767,187,574 | `70d47974de55cf7de246c4937fee8d99f558718cad954cd9630f37fa01abb953` | DirectML only (Phase 5, Windows) |
| `config.json` | 503 | `eb91ef4310ed2d7d7e3ec712c4c36c8cd5ac4abe832db1d67e0c8b2f3529402e` | always |
| `vocab.txt` | 207,432 | `21ab6cd6f8e45f78021764f2e904e66434ff3a82508463a7f0a218eada320899` | always |

  Not downloaded: `encoder-model.onnx` (fp32, 1.5 GB; slower and larger than fp16 on
  DirectML with the same accuracy), `decoder-model.onnx`, `decoder-model.fp16.onnx`,
  `alignment.json` (timestamps only).
- **Download size:** 489 MB on macOS and Linux, 1,256 MB on Windows.
- **Decoder always on the CPU**, 4 threads, on every platform. Do not add a provider switch
  for it.
- **macOS runs this model on the CPU** until section 8 has been run. CoreML is not attempted.
- **Not the default, and auto-selection is unchanged** (`model_selector.rs` still picks
  Qwen3-ASR for non-English locales). Changing that is decision D2.
- **Model id** `cohere-transcribe-2-nano`, display name `Cohere Transcribe 2 Nano`.
- **No timestamps, no beam search, no batching.**

For the user (the plan does not block on these until the phase named):

- **D1: how to get a DirectML-capable encoder. Decided: option 1.** The options were:
  1. *(recommended)* The app applies the 139-byte patch in memory at load and loads the
     session from memory. Upstream stays the download source, and both hashes in 3.3 are
     asserted, so a changed upstream file fails loudly. Cost: a ~70-line protobuf field
     walker and 767 MB of transient RAM during load.
  2. Host a patched copy under an Imperium42 Hugging Face repo. Simpler loader, but a new
     thing to host and keep, and Apache-2.0 requires marking the file as modified.
  3. Ask istupakov to republish with `allowzero=0` in the encoder and wait. Worth doing in
     any case (the user should write that issue themselves); it removes the workaround later.
  If none is chosen, ship Phases 1-4 and 6-8: the model then runs on the CPU on Windows
  (335 ms to 1.2 s on this desktop CPU, slower on laptops).
- **D2, after release:** whether Nano should replace Qwen3-ASR as the automatic pick for
  the non-English locales it covers. Needs the in-app Qwen3-ASR timing first.

## 5. Model type and "bring your own model"

**Answer: custom import cannot realistically support this class today, and it should not be
made generic now.**

Custom import takes one `.onnx` that accepts a raw 16 kHz waveform and returns text or CTC
tokens (`models/byo_validator.rs`, `transcribe_generic` in `onnx_backend.rs`, and the docs page
says so). An AED model needs five things that one file cannot carry: a mel front end with
exact parameters, two graphs, a vocabulary, a decoder prompt recipe, and a KV-cache calling
convention.

The last one is the real obstacle, and it was measured: the three Nano exports in 3.1 are the
same weights with three incompatible interfaces (one packed cache tensor; per-layer
`past_key_values.N.decoder.key` names; cross-attention tensors emitted by the encoder).
There is no "AED ONNX" standard to target. Keying on the Hugging Face `model_type`
(`cohere_asr_v2`) would not help either, since all three exports descend from it.

What does identify a loadable model is the **export layout**: a directory with a known
`config.json` `model_type` and known file names. The istupakov/onnx-asr convention is one
(`"model_type": "cohere-transcribe-2"`, `encoder-model*.onnx`, `decoder-model*.onnx`,
`vocab.txt`), and it is the same convention our Parakeet export already follows
(`nemo-conformer-tdt`).

Build now:

- The backend takes a **model directory**, not a model id, and reads `language_slots`,
  `decoder_layers`, `decoder_kv_size`, `features_size`, `subsampling_factor` and
  `max_sequence_length` from `config.json`. It rejects a directory whose `model_type` is not
  `cohere-transcribe-2`. Nothing about Nano is hardcoded, so a 2B or fine-tuned export in the
  same layout loads with no code change.
- The mel front end is a standalone function taking its parameters, so the next NeMo-family
  model can reuse it.

Leave room for, but do not build:

- Multi-file custom import (pick a Hugging Face repo, detect the layout from `config.json`,
  download the file set, route to the matching backend). The seam is the directory-based
  constructor above; the missing parts are the import UI, per-layout file lists and
  validation. Do not add a `ModelFamily` trait or enum for one member.
- Dispatch stays the existing prefix test (`starts_with("cohere-transcribe")`, next to
  `starts_with("qwen3-asr")`).

The custom-model docs and the in-app text stay correct as they are ("won't work with ...
mel input"). Add one sentence pointing to the built-in model (Phase 8).

## 6. Clean mode

### 6.1 How it is requested (verified)

The decoder prompt is 6 token ids. From `processor_config.json` (`prompt_template`), the
reference `decoder_prompt_ids` in `tests/samples.json`, and our own runs:

| Position | Token | Id |
|---|---|---:|
| 0 | `▁` (the SentencePiece space) | 13764 |
| 1 | `<\|startofcontext\|>` | 7 |
| 2 | `<\|startoftranscript\|>` | 4 |
| 3 | `<\|pnc\|>` | 5 |
| 4 | `<\|verbatim\|>` or `<\|clean\|>` | 221 or 222 |
| 5 | `<\|xx\|>` for a language, or `<\|unklang\|>` for auto | `language_slots[xx]`, or 21 |

Look the ids up in `vocab.txt` by token text; do not hardcode them. Decoding stops at
`<|endoftext|>` (3). `<|nospeech|>` (1) means no speech.

### 6.2 What it does (measured, fp32, CPU)

| Clip | Verbatim | Clean |
|---|---|---|
| `bcn_weather.mp3` (Cohere's own example, 11 s) | Yesterday it was, uh, 35 degrees in Barcelona, but today the temperature will go go down to minus, uh, 20 degrees. | Yesterday it was 35 degrees in Barcelona, but today the temperature will go down to minus 20 degrees. |
| AMI meeting, real spontaneous speech (7.8 s) | Have all these sort of using the same window, and so we can put a lot of and probably mutually, um, what's it, distinct. | Have all these sort of using the same window, and so we can put a lot of and probably mutually distinct. |
| AMI (7.9 s) | We've got a browser with, um, which comes up automatically with the transcription box and the topics, | We've got a browser with, which comes up automatically with the transcription box and the topics, |
| AMI (6.1 s, human transcript has "YEAH UH CHANGE") | Yeah, change the contents of the same window, like from transcription to summary, | (same) |

Both of Cohere's lines match the model card exactly. Results were the same with the language
given and with auto. Four clips, English only. So clean mode removes fillers ("uh", "um"),
repeated words ("go go") and at least some asides ("what's it"); it does not repair grammar
(the dangling "with,"), and verbatim mode already drops some fillers on its own.

### 6.3 UX: reuse "Remove Filler Words"

The existing toggle (Settings > Recording, `remove_filler_words`, default on) drives it. No
second switch. Checked against the points raised:

- **Default.** On, so Cohere users get clean transcripts by default. That matches the card
  ("clean ... suits dictation") and what the toggle already promises.
- **Where it applies.** The Rust backend reads `AppSettings::load().remove_filler_words`
  next to the language setting. The regex is applied only in the frontend today
  (`useRecording.ts`), for dictation, open mic and files transcribed in the app, so only the CLI
  and the MCP server get no filler removal with other models (corrected: this said file
  transcription too). With this model they will, because the mode is chosen inside
  `transcribe_source`. That is a behavior difference between models and goes in the docs.
- **Skip the regex when the model did the work.** With a clean-capable model selected, the
  frontend must not run `removeFillerWords`, on any path (dictation, open mic, files). Two
  reasons: it is English-only and its first pattern deletes `um` and `er`, ordinary words in
  several languages this model supports (already wrong for Parakeet there, which is a separate
  existing bug: see 10),
  and a second pass can only damage text the model already cleaned.
- **Live preview.** `useRealtimePreview.ts` also shows the finished text of ONNX models
  (`transcription-preview` event), so it uses `applyFillerWordSetting` too (corrected: this
  said ONNX models have no preview).
- **Languages.** The mode token is independent of the language token and the reference file
  has clean transcripts in all 14 languages, but effectiveness outside English is unverified.
- **Copy.** When the selected model has the flag, the toggle's hint changes to say the model
  does it (strings in Phase 7).

A model that supports this is marked with a new `supportsCleanMode` flag in
`src/lib/types/models.ts`, read the same way as `supportsLanguageHint`. No component checks
the model id.

## 7. Phases

Order matters: Phases 1 to 4 survive any later change of export variant or D1 outcome.
Follow `CLAUDE.md` throughout (no em or en dashes, three locales, settings search, background
test runs). Run `cargo fmt` and `cargo clippy --workspace --all-targets --no-default-features
-- -D warnings` before each commit that touches Rust.

### Phase 1: registry, download, settings plumbing

Files:

- `src-tauri/src/models/mod.rs`
  - Add `revision: Option<&'static str>` to `ModelRegistryEntry` (`None` on the existing
    entries, which keeps them on `main`).
  - Add the entry: id `cohere-transcribe-2-nano`, name `Cohere Transcribe 2 Nano`,
    `ModelBackend::Onnx`, `ModelCategory::Transcription`, `repo_id`
    `istupakov/cohere-transcribe-2.0-nano-onnx`, `revision`
    `Some("6ce832f4e483165db459b89e41fddb5fa764778f")`, `supports_eastern_languages: true`.
  - `model_files`: `encoder-model.int8.onnx`, `decoder-model.int8.onnx`, `config.json`,
    `vocab.txt`, plus on Windows only (`#[cfg(target_os = "windows")]` on a const slice)
    `encoder-model.fp16.onnx`. `expected_size_mb`: 1256 on Windows, 489 elsewhere.
    (Corrected: the fp16 file goes FIRST. Last, a download cancelled during it would read as
    complete and the model would stay on the CPU with no way to fetch the rest.)
- `src-tauri/src/models/checker.rs`: `ONNX_COHERE_TRANSCRIBE_2_NANO: OnnxChecker` requiring
  the four non-optional files. **Never the fp16 encoder** (same rule as Model Updates: the
  loader must work without it).
- `src-tauri/src/model_download/downloader.rs`: build the URL from
  `entry.revision.unwrap_or("main")` instead of the literal `main` (line ~155). The cache
  directory stays `snapshots/main`.
- `src-tauri/src/model_download/manifest.rs`: the five pins from section 4. Update the
  header comment's "Digests sourced from" note to mention revision-pinned entries.
- `src-tauri/src/settings/mod.rs`: add `|| id.starts_with("cohere-")` to
  `deserialize_model` (line ~180) and the new id to the round-trip test list (~1206).
  Without this the setting silently reverts to Parakeet on the next launch.
- `src/lib/types/models.ts`: add `'cohere'` to `ModelProvider`, add the optional
  `supportsCleanMode?: boolean` field, and the registry entry (mirror the Qwen3-ASR entry;
  `sizeBytes` per platform is not available in the frontend, so use the Windows figure
  1_256_000_000 and say "up to 1.3 GB"; `languages: '14 EU/APAC Languages'`;
  `supportsEasternLanguages: true`, `supportsLanguageHint: true`, `supportsCleanMode: true`,
  `isNew: true`; drop `isNew` from Qwen3-ASR). Check how `provider` is used for icons or
  grouping and follow the Qwen pattern (`src/lib/icons/registry.ts` if a logo is involved;
  do not add a Cohere logo unless a provider logo is already shown for others).

Acceptance:

- `cargo test -p echophrase manifest` and `settings` pass, including the existing test that
  every registry binary is pinned.
- A unit test asserts the download URL for the new entry contains
  `/resolve/6ce832f4e483165db459b89e41fddb5fa764778f/` and for Parakeet `/resolve/main/`.
- The model appears in the picker, downloads, verifies and shows as downloaded.

### Phase 2: the backend (CPU), `src-tauri/src/transcription/cohere_transcribe/`

Mirror `qwen3_asr/` (module layout, statics, `preload`, `unload`, error style). Port from
`scripts/bench/cohere_transcribe.py`, which is known to reproduce the reference transcripts.

- `config.rs`: `CohereTranscribeConfig::load(model_dir)`, the fields listed in section 5,
  and the `model_type` check.
- `mel.rs`: `MelFrontend::new(n_mels)` and `features(&self, audio, pad_frames) -> (Array3<f32>, usize)`
  (corrected: a struct, so the window, filters and FFT plan are built once).
  The exact recipe is in the docstring of `mel()` in the script: preemphasis 0.97; zero-pad
  256 samples each side; frames of 512 at hop 160; a symmetric Hann window of 400 centered in
  the 512 frame; power spectrum; Slaney-scale, Slaney-normalized 128-bin filterbank over
  0-8000 Hz (257 bins); `ln(x + 2^-24)`; then per mel bin subtract the mean and divide by
  (unbiased std + 1e-5), both computed over the first `len / 160` frames only; frames after
  that are zero. Output `[1, 128, T]` plus the valid frame count. Use `rustfft` (already a
  dependency). Do not reuse `qwen3_asr/mel.rs` (Whisper-style: different FFT size, padding,
  log and normalization) and do not import anything from `echo_audio` beyond sample access.
  No dither (the `transformers` extractor adds 1e-5 dither; NeMo and onnx-asr do not, and the
  transcripts match without it).
- `vocab.rs`: parse `vocab.txt` (`<token> <id>` per line, split on the LAST space; the token
  can itself be a space-like character), build the prompt (6.1), detokenize: skip tokens
  starting with `<|` and `<unk>`, `<pad>`; `<0xNN>` tokens are raw bytes; `▁` becomes a
  space; collect bytes, decode as UTF-8 lossily, trim. No `tokenizers` crate needed.
- `model.rs`: `CohereTranscribeModel { encoder, decoder, config, vocab }`,
  `load(model_dir)`, `transcribe(&mut self, samples, language: Option<&str>, clean: bool)`.
  - Encoder inputs `audio_signal` (f32 `[1, 128, T]`), `length` (i64 `[1]`); outputs
    `encoder_embeddings`, `encoder_mask`. Ignore `alignment_logits` and
    `word_boundary_logits` (do not request them).
  - Cut `encoder_embeddings` and `encoder_mask` to the valid frame count (the number of ones
    in the mask) before decoding.
  - Decode loop: first call `input_ids` = the 6 prompt ids and `decoder_mems` =
    `[8, 1, 0, 512]` (sizes from the session's input shape and `config.json`, zero-length
    third axis); then one token per call, feeding `decoder_hidden_states` back as
    `decoder_mems`. Greedy argmax over `logits[0, -1]`. Stop at `<|endoftext|>` or after
    `max_sequence_length - 6` tokens.
  - Create the `encoder_embeddings` and `encoder_mask` values ONCE and pass them by reference
    on every step; move the cache value from output to input as `qwen3_asr/model.rs` does.
    Copying a `[frames, 8192]` tensor per token would dominate the runtime.
  - Sessions: build like `qwen3_asr/model.rs::create_session` (shared ort environment,
    `GraphOptimizationLevel::Level3`), but in this phase both sessions are CPU: no
    `with_auto_device`, no execution providers. Decoder `with_intra_threads(4)`.
- `mod.rs`: `CohereTranscribeBackend` implementing `TranscriptionBackend`, cached model plus
  load lock like `CACHED_QWEN3` / `LOADING_QWEN3`, `preload(model_id)` ending in a 1 s
  warm-up, `unload()`.
  - Language: `AppSettings.language`; `auto` or empty means `None`. Map region forms
    (`zh-CN`, `zh-TW`, `zh-Hans`, `zh-Hant` to `zh`). A code that is not a key of
    `language_slots` (eg `ru`) logs once and falls back to auto. Do not copy Qwen3-ASR's
    "retry with the UI locale on empty output": empty here means the model saw no speech.
  - Clean: `remove_filler_words` setting (6.3).
  - Chunking: `chunking::plan_chunks_with(samples, 16_000, 28.0, 35.0, 5.0)`; one call for
    clips up to 35 s. Join with a space, or with nothing between Chinese or Japanese texts
    (corrected: decided from the characters, not the setting, so it also works with Auto).
  - Empty text (including `<|nospeech|>`) returns `silence::SILENCE_RESULT`.
- Wiring:
  - `transcription/mod.rs`: `pub mod cohere_transcribe;` and a
    `model_id.starts_with("cohere-transcribe")` branch in `transcribe_source` beside the
    Qwen3-ASR one, with a `transcribe_via_cohere` twin of `transcribe_via_qwen3`.
  - `commands/transcription.rs`: preload branch (~765) and `unload_model` (~907) call the
    new backend. Idle unload then works through `unload_model`.
- `KNOWN_ISSUES.md`: nothing yet (Phase 5 adds the DirectML entry).

Acceptance:

- Unit tests (no model, run in CI):
  - mel parity: features of `tests/audio/test-1-2.wav` against
    `tests/audio/golden/cohere-mel-test-1-2.json` (committed with this plan: every 8th frame,
    6 decimals; 204 frames) within 1e-3 absolute; frame count equal.
  - mel padding: `pad_frames` only appends zero frames and does not change the valid ones.
  - prompt ids for (auto, verbatim), (`en`, clean), (`zh`, verbatim) built from a small
    inline vocab; unsupported language falls back to `<|unklang|>`.
  - detokenizer: space marker, byte tokens forming a multi-byte character, special tokens
    skipped.
  - `vocab.txt` parsing of a line whose token contains a space.
  - config: wrong `model_type` is rejected.
- Opt-in tests (`#[ignore]`, skip with a message when the model or fixtures are absent):
  see section 8.
- `cargo test --workspace --no-default-features` passes on the machine (in the background).

### Phase 3: language list and model-aware settings UI

- `src/lib/types/settings.ts`: add `ar`, `el`, `nl`, `pl`, `vi` to `availableLanguages`
  (Qwen3-ASR's `normalize_language` already maps all five). The labels in that list are
  hardcoded English today; leave that as it is and note it under section 10.
- `ModelSection.svelte` shows the language select and the Chinese script toggle from the
  capability flags, so the new entry gets both with no component change. Verify, do not
  assume.
- Locale strings (all three files), suggested English:
  - `modelSettings.languageTooltip`: append "Short recordings are more reliable with a
    language picked."
  - Model description and hint are in `models.ts` (not localized today; follow that).
- Settings search: add `cohere`, `multilingual`, `chinese`, `japanese`, `korean`, `arabic`
  (native terms in the two Chinese files) to `settingsSearch.model` in all three locales.

Acceptance: the locale parity test and `settingsSearch.test.ts` pass; searching "cohere" in
Settings shows the model section.

### Phase 4: clean mode

- Backend: already reads the setting (Phase 2). Add the unit test that the prompt uses
  `<|clean|>` when `remove_filler_words` is true and `<|verbatim|>` when false.
- Frontend: a small helper (eg in `src/lib/types/models.ts`) `modelCleansTranscripts(modelId)`
  reading `supportsCleanMode`. Use it in `useRecording.ts` at both `removeFillerWords` call
  sites (~651, shared by dictation and files, and ~1255, open mic): skip the regex when it
  returns true (`applyFillerWordSetting` in `useTranscriptFormatter.ts`). Use the
  same helper in `useRealtimePreview.ts`.
- `RecordingSection.svelte`: when the selected model has the flag, the toggle hint uses a
  new key. Suggested English, `recordingSettings.removeFillerWordsHintModel`: "This model
  leaves out \"um\", \"uh\" and repeated words itself. Turn off to keep most of them."
  (Corrected: verbatim mode drops some fillers too, see 6.2.)
  Add the zh-TW and zh-CN strings.
- Settings search: add `clean`, `verbatim`, `disfluency`, `repeated words` to
  `settingsSearch.recording` in all three locales.

Acceptance:

- vitest: the helper; `useRecording` skips the regex for a clean-capable model and still
  runs it for Parakeet (extend the nearest existing test, or add one beside
  `useTranscriptFormatter`).
- Opt-in Rust test: `bcn_weather` clip gives the two exact strings in 6.2.

### Phase 5: DirectML encoder (Windows), needs D1

Assuming D1 option 1 (in-memory patch):

- `cohere_transcribe/onnx_patch.rs`: `fn clear_reshape_allowzero(bytes: &mut [u8]) ->
  Result<usize>`. Walk the protobuf wire format: top-level field 7 (`ModelProto.graph`),
  inside it field 1 (`GraphProto.node`), in each node read field 4 (`op_type`) and field 5
  (`attribute`); for `Reshape` nodes, in each attribute read field 1 (`name`) and field 3
  (`i`, varint); where the name is `allowzero` and the byte is 1, write 0. Skip every other
  field by its wire type and length. Nothing is resized. The reference implementation is
  `clear_reshape_allowzero` in `scripts/bench/cohere_transcribe.py` (the `patch-allowzero`
  subcommand), which produced the hashes in 3.3.
- Loader, when the provider is DirectML (same resolution `create_session` in `qwen3_asr`
  uses, plus `models::updates`-style "file present" check) and `encoder-model.fp16.onnx`
  exists: read the file, assert SHA256 `70d479...`, patch, assert the patch count is 139 and
  the SHA256 is `0194194d...`, then `commit_from_memory` with the DirectML provider. Any
  assertion failure logs and falls back to the int8 encoder on the CPU.
- The fp16 encoder returns `encoder_embeddings` as float16 and the int8 decoder wants
  float32. Convert once per clip after trimming. Add the `half` crate (check the newest
  version and its license against `src-tauri/about.toml`; it is MIT OR Apache-2.0) and ort's
  `half` feature on the Windows dependency line, or read the tensor as raw `u16` and convert
  by hand if the ort feature pulls in anything unwanted. A `Cargo.lock` change means the
  attribution files regenerate in the pre-commit hook.
- Fixed shape: pad the features to 3,504 frames (35 s, the chunk ceiling, plus the extra frame
  the front end produces, in whole encoder frames; at 3,500 a full 35 s chunk would miss the
  shape) with the true `length`, and make the warm-up the FIRST inference at that shape. Then apply the same
  self-check Parakeet has (`keep_padding_if_faster`): time one short clip padded and
  unpadded and keep padding only if it is not slower, because DirectML can fall back to the
  CPU silently. If padding loses, the int8 CPU encoder is timed as well and the faster one is kept.
  (Measured since: 3,504 and 4,000 frames take the same time and memory, and the text is as good.)
- CPU and macOS never pad and never load the fp16 file.
- `KNOWN_ISSUES.md`: new entry "DirectML: Reshape with allowzero=1 fails (Cohere Transcribe
  encoder)" with the error text, cause, the workaround and when to remove it.
- `CLAUDE.md`: add the model to the Model Support table and one paragraph on the patch and
  the fixed shape, next to the Parakeet DirectML notes.

If D1 is option 2, replace the patch module with a second registry file from the hosted repo
and keep everything else.

Acceptance:

- Unit test: the patch function on a tiny hand-built protobuf (one `Reshape` with
  `allowzero=1`, one with 0, one other op carrying an attribute named `allowzero`) flips
  exactly one byte and keeps the length.
- Opt-in test on Windows: provider resolves to DirectML, transcripts of the fixtures match
  the CPU path's within the tolerance in section 8, and the log shows the padded shape kept.
- Latency within 30% of the table in 3.4 on this machine (125 / 275 / 605 ms).

### Phase 6: benchmarks in the Rust path

- Add a `#[ignore]` timing test (or extend the nearest existing harness) that prints load
  time and per-clip latency for the three TTS clips, and run it for Nano, Parakeet and
  Qwen3-ASR in one session. This replaces the Python numbers and settles the two "not
  measured in the app" notes in 3.4.
- Move the final table into `BENCHMARKS.md` (new section, dated) with the sample-size
  caveats from this plan.

Acceptance: the section exists and its Nano row is from Rust.

### Phase 7: repo docs, changelog, licenses

- `README.md`: add the row to the model table (after Qwen3-ASR): name linked to the Cohere
  card, the ONNX link, "Speech-to-text", size ("0.5-1.3GB"), "14, incl. Chinese, Japanese,
  Korean, Arabic", "Apache-2.0".
- `CHANGELOG.md`: there is no `## [Unreleased]` section at the moment; create it above
  `[v1.4.1]`. One `### Added` bullet for users, eg: "New optional model: Cohere Transcribe 2
  Nano. 14 languages including Chinese, Japanese, Korean and Arabic, and it leaves out
  \"um\" and repeated words by itself when Remove Filler Words is on." Fold later fixes into
  that bullet. `### Developers`: the revision pin for model downloads and the new bench
  script.
- Licenses: no shipped file changes (the model is downloaded, not bundled), so
  `ATTRIBUTION.md` changes only if `half` is added. Model attribution lives on the website
  (`echophrase.com/attribution`): the user adds Cohere Transcribe 2 Nano (Apache-2.0, Cohere)
  and the ONNX export (Apache-2.0, istupakov) there. `TELEMETRY.md` needs no change
  (huggingface.co is already the listed destination).
- `tests/audio/CLAUDE.md`: document `golden/cohere-mel-test-1-2.json`, how to regenerate it
  (`python scripts/bench/cohere_transcribe.py mel-golden tests/audio/test-1-2.wav <out>`),
  and the local-only fixtures from section 8.
- `CLAUDE.md`: the 128-bin mel line in the pipeline list, the Key Backend Modules tree, the
  Model Support table, the "dispatch lives only in `transcribe_source`" note.
- `funding.json` mentions Qwen3-ASR in its description; add the model only if the
  description is a model list.
- No ADR: nothing existing breaks (new model, new optional registry field, an unchanged
  default). If D2 later changes auto-selection, that is still not breaking.

### Phase 8: public docs (list only; edited in the docs repo on its own branch)

Repo `D:/repos/.home/echophrase-docs`, `src/content/docs/`. Each English page has `zh-CN/`
and `zh-Hant/` copies that need the same change.

| Page | Change |
|---|---|
| `config/models.mdx` | Add the model: what it is for, 14 languages, sizes per platform, speed relative to Parakeet, clean mode. **Link the Cohere announcement (<https://cohere.com/blog/transcribe-2>) as the source**, and label any Cohere accuracy figure as Cohere's. |
| `features/transcription.mdx` | Mention it among the multilingual options, the 35 s chunking, language selection advice for short recordings. **Link the announcement as the source.** |
| `features/custom-models.mdx` | One sentence: mel-input encoder-decoder models are still not importable; Cohere Transcribe 2 Nano is built in instead. |
| `benchmarks.mdx` | The Rust-path numbers from Phase 6, with the sample-size caveat. |
| `config/settings.mdx` | "Remove filler words": with this model the model itself does it, and it then also applies to the CLI, MCP and file transcription. |
| `introduction.mdx`, `requirements.mdx`, `security.mdx` | Each names the model list or download sources once; add the model where Qwen3-ASR is named. |
| `developers/architecture/gpu-and-models.mdx` | The new backend, decoder on CPU, the DirectML patch and fixed shape. |
| `developers/deep-dives/model-load-baselines.mdx` | Load baseline row once measured in the app. |

English-only pages (`developers/`) have no translated copies.

## 8. Test plan

### 8.1 Automated, in normal CI (no download)

Listed under each phase's acceptance. They cover mel parity, padding, prompt building,
language fallback, detokenizing, config validation, the protobuf patch, URL pinning, manifest
pins, the settings round trip, locale parity, settings search and the regex skip.

### 8.2 Automated, opt-in (needs the 0.5-1.3 GB model)

`#[ignore]` tests in `cohere_transcribe/mod.rs`, same conventions as the Qwen3-ASR ones:
return early with a printed reason when `get_model_info("cohere-transcribe-2-nano")
.is_downloaded()` is false or a fixture is missing. Settings-dependent tests set
`ECHOPHRASE_CONFIG_DIR` to a temp directory. Never `--no-verify`, never in the foreground.

Run: `cargo test -p echophrase cohere --lib -- --ignored --nocapture` (Windows: with
`ORT_DYLIB_PATH` set as `scripts/win/test-transcription.ps1` does).

Fixtures:

- In the repo: `tests/audio/test-1-2.wav`.
- Local-only, from an env var `ECHOPHRASE_COHERE_FIXTURES` pointing at a download of the
  `tests/` folder of `CohereLabs/cohere-transcribe-2.0-nano` at revision
  `d99838e261282b5198596c33d7a106ca66230ff0` (FLEURS clips, CC-BY-4.0, about 16 MB, with
  `samples.json` holding the expected transcripts), plus `bcn_weather.mp3` from
  `hf-internal-testing/dummy-audio-samples` for clean mode. They are not committed: adding
  CC-BY audio to the repo is the user's call and is not needed.

| Test | Checks |
|---|---|
| `e2e_english_fixture` | `test-1-2.wav` gives "test one two" after lowercasing and removing punctuation |
| `e2e_reference_transcripts` | en, zh, ja, de clips (8 files) against `samples.json` `outputs.verbatim.transcript`: normalized error rate of 5% or less per clip and 0.5% or less on average, all 28 clips, both encoders (corrected from 2% per clip: the int8 encoder writes "29" for "二十九" in one short clip, in Python too). This is the fixture-transcript and the end-to-end mel check in one. |
| `e2e_auto_language` | the same zh and ja clips with language `auto` give the same script (CJK characters present, error rate 5% or less) |
| `e2e_clean_mode` | `bcn_weather.mp3`: the exact verbatim and clean strings from 6.2 |
| `long_audio_is_chunked` | the 25 s en clip concatenated 3 times (75 s) gives 3 chunks and a transcript whose word count is within 10% of 3 times the single clip |
| `silence_returns_no_speech` | 3 s of -40 dBFS noise gives `SILENCE_RESULT` |
| `switch_and_unload` | preload Nano, transcribe, `unload_model()`, preload Parakeet (if downloaded), transcribe, switch back; each transcribe succeeds and the cached model is gone after unload |
| `directml_matches_cpu` (Windows, Phase 5) | same clips on both paths agree within 2% |

The Python harness stays the cross-check when a Rust result looks wrong:
`python scripts/bench/cohere_transcribe.py acc <model dir> <CohereLabs dir> --enc ... --dec ...`.

### 8.3 What the user runs on the Mac (CoreML is unmeasured)

```bash
conda create -n cohere-spike -c conda-forge python=3.12 pip
conda run -n cohere-spike pip install onnxruntime==1.24.4 numpy soundfile jiwer psutil \
    huggingface_hub "tokenizers<1"
conda run -n cohere-spike hf download istupakov/cohere-transcribe-2.0-nano-onnx \
    --revision 6ce832f4e483165db459b89e41fddb5fa764778f --local-dir ~/cohere/model
conda run -n cohere-spike hf download CohereLabs/cohere-transcribe-2.0-nano \
    --revision d99838e261282b5198596c33d7a106ca66230ff0 --include "tests/*" --local-dir ~/cohere/src
# 1. CPU baseline (this is what the app will do on macOS)
conda run -n cohere-spike python scripts/bench/cohere_transcribe.py bench ~/cohere/model \
    --enc encoder-model.int8.onnx --dec decoder-model.int8.onnx --dec-threads 4 \
    --clips ~/cohere/src/tests/audio/en_us-1671__row_000110.wav \
            ~/cohere/src/tests/audio/en_us-1852__row_000300.wav
# 2. Does the encoder load and run on CoreML at all, and is it faster?
conda run -n cohere-spike python scripts/bench/cohere_transcribe.py bench ~/cohere/model \
    --enc encoder-model.onnx --dec decoder-model.int8.onnx --enc-ep coreml --dec-threads 4 \
    --clips ~/cohere/src/tests/audio/en_us-1671__row_000110.wav \
            ~/cohere/src/tests/audio/en_us-1852__row_000300.wav
# 3. If step 2 ran: is the text still right?
conda run -n cohere-spike python scripts/bench/cohere_transcribe.py acc ~/cohere/model ~/cohere/src \
    --enc encoder-model.onnx --dec decoder-model.int8.onnx --enc-ep coreml
```

Report back: whether step 2 errors (and the message), the `total_ms_median` lines of steps 1
and 2, and the `SUMMARY` line of step 3. If CoreML fails or is not at least 1.5 times faster
than step 1, macOS stays on the CPU and nothing changes. If it wins, a follow-up adds the
fp32 or fp16 encoder to the macOS file list. The first `hf download` fetches the whole
repo (3.2 GB), which includes the fp32 encoder step 2 needs.

### 8.4 Manual checklist at the end

Windows:

1. Settings > Model: Cohere Transcribe 2 Nano is listed with its size; download it; the
   progress bar completes and it becomes selectable.
2. Dictate one short English sentence and one of about 20 s. Text is right and arrives in
   well under a second.
3. Say a sentence with "um" and a repeated word. With Remove Filler Words on they are gone;
   turn it off and they stay. The toggle's hint mentions the model.
4. Language: pick Chinese or Japanese and dictate (or play) a sentence; then set Auto-detect
   and repeat. The Chinese script toggle is visible and converts the output.
5. Drop a file longer than a minute on the window. The whole file is transcribed.
6. Switch to Parakeet, dictate, switch back, dictate. No restart, no error.
7. Settings > Optimization: enable idle unload at 1 minute, wait, dictate again. It reloads.
8. Settings > GPU Acceleration: set CPU, dictate (slower, still right); set back.
9. Search "cohere" and "clean" in Settings: the model and recording sections appear.
10. `Echophrase.log`: no SHA256 mismatch, the DirectML patch count is 139, padding kept.

macOS (Apple Silicon): steps 1 to 7 and 9. Expect the CPU path: roughly a third of a second
to a second per dictation on an M-series chip is a guess, not a measurement, so note what you
see. Also confirm the app still launches and Parakeet on CoreML is unaffected.

## 9. Open items

| Item | Blocks | Whose |
|---|---|---|
| Upstream issue to istupakov about `allowzero=1` on DirectML | nothing | user (write it by hand) |
| CoreML steps in 8.3 | macOS GPU use only | user, on the Mac |
| D2: make Nano the automatic pick for the non-English locales it covers | nothing in this plan | user (the timing it needed is in `BENCHMARKS.md`) |
| Website model attribution entry | release | user |

## 10. Risks and things noticed

- **The export is new and unreleased tooling depends on it.** Mitigated by the revision pin
  and the SHA256 pins: an upstream change cannot alter what we download. If the pinned
  revision is ever deleted, downloads fail loudly and the fix is a new pin.
- **The patch is a workaround for a bug we do not own** (DirectML rejecting
  `allowzero=1`). It is asserted byte for byte, falls back to the CPU, and gets a
  `KNOWN_ISSUES.md` entry. Remove it when upstream republishes or when a newer DirectML
  accepts the attribute.
- **Speed on weaker hardware is unknown.** The decoder runs on the CPU, so a laptop CPU sets
  the pace: ~5 ms per token here could be 10-15 ms there, which makes a 30 s dictation take
  1-1.5 s. Still usable, and the model is optional.
- **Short clips with Auto-detect** may come out in the wrong language (Cohere's own caveat).
  The tooltip change in Phase 3 is the mitigation; do not silently override Auto.
- **Punctuation differs from Parakeet** (`Test one two.`), and Chinese comes with ASCII
  commas. Not bugs; mention in the model description if testers ask.
- **Existing bug, not introduced here:** the filler regex deletes real words in other
  languages: German `er` (he) and `um` (at, around), Portuguese `um` (a, one), Dutch `er`
  (there). It corrupts dictation in those languages on Parakeet and Qwen3-ASR today. Not fixed in this plan (it would
  change shipped behavior for the default model); it deserves its own small fix that makes
  the regex apply to English only.
- **Existing bug, fixed here because it broke this model's Japanese:** the Chinese script
  setting (default Traditional) also rewrote Japanese kanji (国 to 國). Text with kana is now
  left alone, for Qwen3-ASR too.
- **Existing bug, not fixed:** picking English as the spoken language does not survive a restart.
  `AppSettings::load` turns `en` back into `auto` on every start (meant as a one-time
  migration), which works against the "pick a language" advice in the tooltip.
- **Existing gap:** language names in the language select are hardcoded English.
- `tokenizers` 1.0 for Python removed `Tokenizer.decode`; the bench script pins
  `tokenizers<1`. The Rust crate (0.22) is unaffected, and the new backend does not use it.
- Model downloads other than this one still follow `main`. Pinning them too is a separate
  change.
