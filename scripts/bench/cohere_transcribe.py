"""Cohere Transcribe 2 spike harness (ONNX Runtime; Windows, or macOS for CoreML). Run from repo root.

Reference implementation for the Rust backend planned in
docs/PLAN-cohere-transcribe.md: the same log-mel front end, decoder prompt and
greedy KV-cache loop, in numpy. It also produces the numbers in that plan and
the golden fixtures its tests compare against.

Setup (ORT must match scripts/ensure-ort.mjs: 1.24.4, which bundles DirectML 1.15.4;
on macOS install `onnxruntime==1.24.4` instead and use `--enc-ep coreml`):
  conda create -n cohere-spike -c conda-forge python=3.12 pip
  conda run -n cohere-spike pip install onnxruntime-directml==1.24.4 numpy soundfile \
      jiwer psutil huggingface_hub "tokenizers<1"

Model files (pinned revisions, see the plan):
  istupakov/cohere-transcribe-2.0-nano-onnx @ 6ce832f4e483165db459b89e41fddb5fa764778f
  CohereLabs/cohere-transcribe-2.0-nano     @ d99838e261282b5198596c33d7a106ca66230ff0
      (only tests/samples.json and tests/audio/*.wav, the reference transcripts)

Usage (MODEL = dir with the istupakov files, SRC = dir with the CohereLabs tests/):
  python scripts/bench/cohere_transcribe.py place  MODEL/encoder-model.onnx
  python scripts/bench/cohere_transcribe.py acc    MODEL SRC --enc encoder-model.onnx \
      --dec decoder-model.int8.onnx --enc-ep dml --dec-ep cpu
  python scripts/bench/cohere_transcribe.py bench  MODEL --enc encoder-model.onnx \
      --dec decoder-model.int8.onnx --enc-ep dml --dec-ep cpu --pad-seconds 40 \
      --clips scripts/bench/out/clips/05s.wav scripts/bench/out/clips/15s.wav \
              scripts/bench/out/clips/30s.wav
      (add --layout ryusei with --enc encoder_q4.onnx --dec decoder_int8.onnx for that export)
  python scripts/bench/cohere_transcribe.py bench-qwen QWEN_DIR --ep dml --clips ...
  python scripts/bench/cohere_transcribe.py mel-golden tests/audio/test-1-2.wav OUT.json
  python scripts/bench/cohere_transcribe.py patch-allowzero MODEL/encoder-model.fp16.onnx PATCHED.onnx
      (the published encoders fail on DirectML until this is applied; point `bench` and `acc`
       at a model dir holding the patched file when using --enc-ep dml)

`bench` appends one JSON line per run to scripts/bench/out/cohere.jsonl.
Mel filterbank math follows onnx-asr (MIT, github.com/istupakov/onnx-asr),
which is the library the istupakov export was made for.
"""

import argparse
import json
import os
import statistics
import subprocess
import sys
import time
import unicodedata

import numpy as np
import onnxruntime as ort

SR = 16000
N_FFT, WIN, HOP, PREEMPH, N_MELS = 512, 400, 160, 0.97, 128
LOG_GUARD = float(2**-24)
OUT_JSONL = os.path.join("scripts", "bench", "out", "cohere.jsonl")
DML = ["DmlExecutionProvider", "CPUExecutionProvider"]
CPU = ["CPUExecutionProvider"]
CJK = {"zh", "ja", "ko"}


def slaney_fbanks(n_freqs, f_max, n_mels, mel_hz=True):
    """Slaney-scale, Slaney-normalized triangular filters, shape [n_freqs, n_mels]."""

    def hz_to_mel(f):
        f = np.asarray(f, dtype=np.float64)
        return np.where(f < 1000, 3 * f / 200.0, 15 + 27 * np.log(np.maximum(f, 1e-9) / 1000.0) / np.log(6.4))

    def mel_to_hz(m):
        return np.where(m < 15, 200 * m / 3.0, 1000 * np.power(6.4, (m - 15) / 27.0))

    freqs = np.linspace(0, SR // 2, n_freqs)
    pts = mel_to_hz(np.linspace(hz_to_mel(0.0), hz_to_mel(f_max), n_mels + 2))
    up = (freqs[:, None] - pts[:-2]) / (pts[1:-1] - pts[:-2])
    down = (pts[2:] - freqs[:, None]) / (pts[2:] - pts[1:-1])
    fb = np.maximum(0.0, np.minimum(up, down))
    return (fb * (2.0 / (pts[2:] - pts[:-2]))).astype(np.float32)


FB = slaney_fbanks(N_FFT // 2 + 1, SR / 2, N_MELS)


def mel(wave, pad_frames=0):
    """NeMo-style features. wave: float32 [N] -> ([1, 128, T] float32, [frames] int64).

    Preemphasis 0.97, zero-padded centered frames, symmetric Hann(400) centered in
    512, power spectrum, log(x + 2^-24), then per-feature mean / unbiased std over
    the valid frames only (N // 160). Frames past the valid length are zero.
    `pad_frames` zero-pads the FEATURES (not the audio) to a fixed T for DirectML.
    """
    n = len(wave)
    w = wave - PREEMPH * np.pad(wave, (1, 0))[:-1]
    w = np.pad(w, (N_FFT // 2, N_FFT // 2))
    frames = np.lib.stride_tricks.sliding_window_view(w, N_FFT)[::HOP]
    window = np.pad(np.hanning(WIN), ((N_FFT - WIN) // 2, (N_FFT - WIN) // 2))
    spec = np.abs(np.fft.rfft(frames * window, N_FFT)).astype(np.float32) ** 2
    logmel = np.log(spec @ FB + LOG_GUARD)
    flen = n // HOP
    valid = logmel[:flen]
    mean = valid.mean(axis=0, keepdims=True, dtype=np.float32)
    var = ((valid - mean) ** 2).sum(axis=0, keepdims=True) / (flen - 1)
    feats = np.zeros_like(logmel)
    feats[:flen] = (valid - mean) / (np.sqrt(var) + 1e-5)
    feats = feats.T[None].astype(np.float32)
    if pad_frames and feats.shape[2] < pad_frames:
        feats = np.pad(feats, ((0, 0), (0, 0), (0, pad_frames - feats.shape[2])))
    return feats, np.array([flen], dtype=np.int64)


def read_wav(path):
    import soundfile as sf

    w, sr = sf.read(path, dtype="float32", always_2d=True)
    w = w.mean(axis=1)
    if sr != SR:
        n = int(round(len(w) * SR / sr))
        w = np.interp(np.linspace(0, len(w) - 1, n), np.arange(len(w)), w).astype(np.float32)
    return w


def session(path, providers, threads=0):
    so = ort.SessionOptions()
    so.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
    if threads:
        so.intra_op_num_threads = threads
    if "Dml" in providers[0]:
        so.enable_mem_pattern = False
        so.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
    t = time.perf_counter()
    s = ort.InferenceSession(path, so, providers=providers)
    return s, time.perf_counter() - t


class Cohere:
    """istupakov export layout: encoder-model*.onnx, decoder-model*.onnx, vocab.txt, config.json."""

    def __init__(self, model_dir, enc, dec, enc_providers, dec_providers, dec_threads=0, enc_threads=0):
        self.cfg = json.load(open(os.path.join(model_dir, "config.json"), encoding="utf-8"))
        self.vocab = {}
        with open(os.path.join(model_dir, "vocab.txt"), encoding="utf-8") as f:
            for line in f:
                line = line.rstrip("\n")
                if line:
                    tok, idx = line.rsplit(" ", 1)
                    self.vocab[int(idx)] = tok
        self.tok = {t: i for i, t in self.vocab.items()}
        self.eos = self.tok["<|endoftext|>"]
        self.enc, self.t_enc_load = session(os.path.join(model_dir, enc), enc_providers, enc_threads)
        self.dec, self.t_dec_load = session(os.path.join(model_dir, dec), dec_providers, dec_threads)
        mems = next(x for x in self.dec.get_inputs() if x.name == "decoder_mems")
        self.cache_dtype = np.float16 if mems.type == "tensor(float16)" else np.float32
        emb = next(x for x in self.dec.get_inputs() if x.name == "encoder_embeddings")
        self.emb_dtype = np.float16 if emb.type == "tensor(float16)" else np.float32
        self.slots, self.kv = mems.shape[0], mems.shape[3]
        self.max_len = self.cfg.get("max_sequence_length", 512)
        self.trim = True

    def prompt(self, language=None, verbatim=True):
        """[space, startofcontext, startoftranscript, pnc, verbatim|clean, language|unklang]."""
        lang = self.cfg["language_slots"][language] if language else self.tok["<|unklang|>"]
        return [
            self.tok["\u2581"],
            self.tok["<|startofcontext|>"],
            self.tok["<|startoftranscript|>"],
            self.tok["<|pnc|>"],
            self.tok["<|verbatim|>" if verbatim else "<|clean|>"],
            lang,
        ]

    def detok(self, ids):
        out = bytearray()
        for i in ids:
            p = self.vocab[i]
            if p.startswith("<|") or p in ("<unk>", "<pad>"):
                continue
            if p.startswith("<0x") and len(p) == 6:
                out += bytes.fromhex(p[3:5])
            else:
                out += p.replace("\u2581", " ").encode("utf-8")
        return out.decode("utf-8", errors="replace").strip()

    def transcribe(self, wave, language=None, verbatim=True, pad_frames=0):
        t0 = time.perf_counter()
        feats, flen = mel(wave, pad_frames)
        t1 = time.perf_counter()
        emb, mask = self.enc.run(["encoder_embeddings", "encoder_mask"], {"audio_signal": feats, "length": flen})
        if self.trim:
            # Drop the padded frames before decoding: the decoder re-reads the whole
            # embeddings tensor on every token, so its cost grows with the frame count.
            valid = int(mask[0].sum())
            emb, mask = np.ascontiguousarray(emb[:, :valid]), np.ascontiguousarray(mask[:, :valid])
        if emb.dtype != self.emb_dtype:
            emb = emb.astype(self.emb_dtype)
        t2 = time.perf_counter()
        ids = np.asarray([self.prompt(language, verbatim)], dtype=np.int64)
        mems = np.empty((self.slots, 1, 0, self.kv), dtype=self.cache_dtype)
        out = []
        for _ in range(self.max_len - ids.shape[1]):
            logits, mems = self.dec.run(
                ["logits", "decoder_hidden_states"],
                {"input_ids": ids, "encoder_embeddings": emb, "encoder_mask": mask, "decoder_mems": mems},
            )
            nxt = int(logits[0, -1].argmax())
            if nxt == self.eos:
                break
            out.append(nxt)
            ids = np.asarray([[nxt]], dtype=np.int64)
        t3 = time.perf_counter()
        return self.detok(out), {
            "mel_ms": (t1 - t0) * 1e3,
            "enc_ms": (t2 - t1) * 1e3,
            "dec_ms": (t3 - t2) * 1e3,
            "total_ms": (t3 - t0) * 1e3,
            "tokens": len(out),
        }


class Ryusei:
    """ryusei-46 export layout: the encoder returns the cross-attention K/V, the decoder
    takes per-layer self-attention K/V. No length input, so features cannot be padded."""

    def __init__(self, model_dir, enc, dec, enc_providers, dec_providers, dec_threads=0, enc_threads=0):
        from tokenizers import Tokenizer

        self.enc, self.t_enc_load = session(os.path.join(model_dir, "onnx", enc), enc_providers, enc_threads)
        self.dec, self.t_dec_load = session(os.path.join(model_dir, "onnx", dec), dec_providers, dec_threads)
        self.tok = Tokenizer.from_file(os.path.join(model_dir, "tokenizer.json"))
        self.cross = [o.name for o in self.enc.get_outputs() if o.name.startswith("cross_")]
        self.present = [o.name for o in self.dec.get_outputs() if o.name.startswith("present_")]

    def transcribe(self, wave, language=None, verbatim=True, pad_frames=0):
        t0 = time.perf_counter()
        feats, flen = mel(wave)
        x = np.ascontiguousarray(feats[:, :, : int(flen[0])].transpose(0, 2, 1))
        if pad_frames and x.shape[1] < pad_frames:
            x = np.pad(x, ((0, 0), (0, pad_frames - x.shape[1]), (0, 0)))
        t1 = time.perf_counter()
        feed = dict(zip(self.cross, self.enc.run(self.cross, {"input_features": x})))
        t2 = time.perf_counter()
        tid = self.tok.token_to_id
        mode, lang = ("<|verbatim|>" if verbatim else "<|clean|>"), (f"<|{language}|>" if language else "<|unklang|>")
        ids = [tid(t) for t in ("\u2581", "<|startofcontext|>", "<|startoftranscript|>", "<|pnc|>", mode, lang)]
        past = {n.replace("present_", "past_"): np.zeros((1, 4, 0, 128), np.float32) for n in self.present}
        inp, out = np.asarray([ids], dtype=np.int64), []
        for _ in range(500):
            r = self.dec.run(["logits"] + self.present, {"input_ids": inp, **past, **feed})
            nxt = int(r[0][0, -1].argmax())
            if nxt == 3:
                break
            out.append(nxt)
            past = {n.replace("present_", "past_"): v for n, v in zip(self.present, r[1:])}
            inp = np.asarray([[nxt]], dtype=np.int64)
        t3 = time.perf_counter()
        return self.tok.decode(out, skip_special_tokens=True).strip(), {
            "mel_ms": (t1 - t0) * 1e3,
            "enc_ms": (t2 - t1) * 1e3,
            "dec_ms": (t3 - t2) * 1e3,
            "total_ms": (t3 - t0) * 1e3,
            "tokens": len(out),
        }


class Qwen:
    """Baseline: Python port of src-tauri/src/transcription/qwen3_asr (andrewleech int4 export)."""

    SYSTEM, USER, ASSISTANT, NL = 8948, 872, 77091, 198

    def __init__(self, d, providers, threads=0):
        from tokenizers import Tokenizer

        self.cfg = json.load(open(os.path.join(d, "config.json"), encoding="utf-8"))
        self.enc, t1 = session(os.path.join(d, "encoder.int4.onnx"), providers, threads)
        self.init, t2 = session(os.path.join(d, "decoder_init.int4.onnx"), providers, threads)
        self.step, t3 = session(os.path.join(d, "decoder_step.int4.onnx"), providers, threads)
        self.t_load = t1 + t2 + t3
        self.emb = np.memmap(os.path.join(d, "embed_tokens.bin"), dtype=np.float16, mode="r").reshape(-1, 1024)
        self.tok = Tokenizer.from_file(os.path.join(d, "tokenizer.json"))
        self.fb = slaney_fbanks(201, 8000.0, 128)

    def mel(self, a):
        w = np.pad(a, (200, 200), mode="reflect")
        fr = np.lib.stride_tricks.sliding_window_view(w, 400)[::160]
        spec = (np.abs(np.fft.rfft(fr * np.hanning(401)[:-1], 400)) ** 2)[:-1]
        lm = np.log10(np.maximum(spec @ self.fb, 1e-10))
        lm = np.maximum(lm, lm.max() - 8.0)
        return ((lm + 4.0) / 4.0).T[None].astype(np.float32)

    def transcribe(self, wave, max_tokens=512):
        st = self.cfg["special_tokens"]
        t0 = time.perf_counter()
        af = self.enc.run(["audio_features"], {"mel": self.mel(wave)})[0]
        t1 = time.perf_counter()
        ims, ime = st["im_start_token_id"], st["im_end_token_id"]
        ids = (
            [ims, self.SYSTEM, self.NL, ime, self.NL, ims, self.USER, self.NL, st["audio_start_token_id"]]
            + [st["audio_pad_token_id"]] * af.shape[1]
            + [st["audio_end_token_id"], ime, self.NL, ims, self.ASSISTANT, self.NL]
        )
        names = ["logits", "present_keys", "present_values"]
        logits, k, v = self.init.run(
            names,
            {
                "input_ids": np.asarray([ids], dtype=np.int64),
                "position_ids": np.arange(len(ids), dtype=np.int64)[None],
                "audio_features": af,
                "audio_offset": np.asarray([ids.index(st["audio_pad_token_id"])], dtype=np.int64),
            },
        )
        cur = int(logits[0, -1].argmax())
        out, pos = [cur], len(ids)
        while cur not in st["eos_token_ids"] and len(out) < max_tokens:
            e = np.asarray(self.emb[cur], dtype=np.float32)[None, None]
            logits, k, v = self.step.run(
                names,
                {"input_embeds": e, "position_ids": np.asarray([[pos]], dtype=np.int64), "past_keys": k, "past_values": v},
            )
            cur = int(logits[0, -1].argmax())
            out.append(cur)
            pos += 1
        t2 = time.perf_counter()
        if st["asr_text_token_id"] in out:
            out = out[out.index(st["asr_text_token_id"]) + 1 :]
        text = self.tok.decode(out, skip_special_tokens=True).strip()
        return text, {"enc_ms": (t1 - t0) * 1e3, "dec_ms": (t2 - t1) * 1e3, "total_ms": (t2 - t0) * 1e3, "tokens": len(out)}


def norm_text(s, lang):
    s = unicodedata.normalize("NFKC", s).lower()
    s = "".join(ch if not unicodedata.category(ch).startswith("P") else " " for ch in s)
    s = " ".join(s.split())
    return s.replace(" ", "") if lang in CJK else s


def gpu_dedicated_mb(pid):
    """Dedicated GPU memory of this process (the counter BENCHMARKS.md uses)."""
    cmd = (
        f"(Get-Counter '\\GPU Process Memory(pid_{pid}*)\\Dedicated Usage' -ErrorAction SilentlyContinue)"
        ".CounterSamples | Measure-Object CookedValue -Sum | ForEach-Object { [math]::Round($_.Sum / 1MB) }"
    )
    try:
        out = subprocess.run(["pwsh", "-NoProfile", "-C", cmd], capture_output=True, text=True, timeout=30).stdout.strip()
        return int(out) if out else None
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return None


COREML = ["CoreMLExecutionProvider", "CPUExecutionProvider"]


def providers(name):
    return {"dml": DML, "coreml": COREML}.get(name, CPU)


def cmd_place(a):
    so = ort.SessionOptions()
    so.log_severity_level = 0
    so.enable_mem_pattern = False
    so.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
    print(
        "ORT prints 'Node placements' to stderr (UTF-16 on Windows). No such section means "
        "every node went to the first provider. Redirect stderr to a file to read it.",
        flush=True,
    )
    s = ort.InferenceSession(a.onnx, so, providers=DML)
    print("LOADED", a.onnx, s.get_providers(), flush=True)


def cmd_acc(a):
    import jiwer

    m = Cohere(a.model, a.enc, a.dec, providers(a.enc_ep), providers(a.dec_ep), a.dec_threads, a.enc_threads)
    d = json.load(open(os.path.join(a.src, "tests", "samples.json"), encoding="utf-8"))
    pad = int(a.pad_seconds * SR / HOP) if a.pad_seconds else 0
    rows = []
    for s in d["samples"]:
        lang = s["language"]
        wav = read_wav(os.path.join(a.src, "tests", "audio", os.path.basename(s["audio"])))
        for mode in a.modes.split(","):
            want = s["outputs"][mode]["transcript"]
            hyp, t = m.transcribe(wav, None if a.auto_language else lang, mode == "verbatim", pad)
            f = jiwer.cer if lang in CJK else jiwer.wer
            rows.append(
                {
                    "file": os.path.basename(s["audio"]),
                    "lang": lang,
                    "mode": mode,
                    "exact": hyp == want,
                    "err_vs_reference_model": f(norm_text(want, lang), norm_text(hyp, lang)),
                    "err_vs_ground_truth": f(norm_text(s["reference"], lang), norm_text(hyp, lang)),
                    "hyp": hyp,
                }
            )
            print(f"{rows[-1]['file'][:28]:28s} {mode:8s} exact={rows[-1]['exact']}", flush=True)
    print(
        f"SUMMARY n={len(rows)} exact={sum(r['exact'] for r in rows)} "
        f"mean_err_vs_reference_model={np.mean([r['err_vs_reference_model'] for r in rows]):.4f} "
        f"mean_err_vs_ground_truth={np.mean([r['err_vs_ground_truth'] for r in rows]):.4f}"
    )
    if a.out:
        json.dump(rows, open(a.out, "w", encoding="utf-8"), ensure_ascii=False, indent=1)


def run_clips(label, transcribe, clips, runs, extra):
    import psutil

    proc = psutil.Process()
    os.makedirs(os.path.dirname(OUT_JSONL), exist_ok=True)
    for path in clips:
        wav = read_wav(path)
        text, _ = transcribe(wav)
        ts = [transcribe(wav)[1] for _ in range(runs)]
        row = {
            "label": label,
            "clip": os.path.basename(path),
            "seconds": round(len(wav) / SR, 1),
            "runs": runs,
            "total_ms_median": round(statistics.median(t["total_ms"] for t in ts), 1),
            "total_ms_min": round(min(t["total_ms"] for t in ts), 1),
            "total_ms_max": round(max(t["total_ms"] for t in ts), 1),
            "enc_ms_median": round(statistics.median(t["enc_ms"] for t in ts), 1),
            "dec_ms_median": round(statistics.median(t["dec_ms"] for t in ts), 1),
            "tokens": ts[0]["tokens"],
            "rss_mb": round(proc.memory_info().rss / 1e6),
            "gpu_dedicated_mb": gpu_dedicated_mb(proc.pid),
            "text": text,
            **extra,
        }
        with open(OUT_JSONL, "a", encoding="utf-8") as f:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
        print({k: v for k, v in row.items() if k != "text"}, flush=True)


def cmd_bench(a):
    cls = Ryusei if a.layout == "ryusei" else Cohere
    m = cls(a.model, a.enc, a.dec, providers(a.enc_ep), providers(a.dec_ep), a.dec_threads, a.enc_threads)
    m.trim = not a.no_trim
    pad = int(a.pad_seconds * SR / HOP) if a.pad_seconds else 0
    # Warm-up FIRST, at the padded shape: a DirectML session keeps only the first
    # input shape it sees on its fast path (KNOWN_ISSUES.md).
    t = time.perf_counter()
    m.transcribe(np.zeros(SR, dtype=np.float32) + 1e-4, "en", True, pad)
    warm = time.perf_counter() - t
    extra = {
        "enc": a.enc,
        "dec": a.dec,
        "enc_ep": a.enc_ep,
        "dec_ep": a.dec_ep,
        "dec_threads": a.dec_threads,
        "pad_seconds": a.pad_seconds,
        "enc_load_s": round(m.t_enc_load, 2),
        "dec_load_s": round(m.t_dec_load, 2),
        "warmup_s": round(warm, 2),
        "ort": ort.__version__,
    }
    print("load", extra, flush=True)
    run_clips(a.label or f"cohere:{a.enc}+{a.dec}", lambda w: m.transcribe(w, a.language, True, pad), a.clips, a.runs, extra)


def cmd_bench_qwen(a):
    m = Qwen(a.model, providers(a.ep), a.threads)
    t = time.perf_counter()
    m.transcribe(np.zeros(SR, dtype=np.float32) + 1e-4)
    extra = {"ep": a.ep, "load_s": round(m.t_load, 2), "warmup_s": round(time.perf_counter() - t, 2), "ort": ort.__version__}
    print("load", extra, flush=True)
    run_clips("qwen3-asr-0.6b", m.transcribe, a.clips, a.runs, extra)


def _varint(b, i):
    v = shift = 0
    while True:
        x = b[i]
        i += 1
        v |= (x & 0x7F) << shift
        shift += 7
        if x < 0x80:
            return v, i


def _fields(b, start, end):
    """Yield (field number, wire type, value start, value end) of one protobuf message."""
    i = start
    while i < end:
        key, i = _varint(b, i)
        field, wire = key >> 3, key & 7
        if wire == 0:
            v0 = i
            _, i = _varint(b, i)
            yield field, wire, v0, i
        elif wire == 2:
            n, i = _varint(b, i)
            yield field, wire, i, i + n
            i += n
        elif wire in (1, 5):
            n = 8 if wire == 1 else 4
            yield field, wire, i, i + n
            i += n
        else:
            raise ValueError(f"unexpected wire type {wire}")


def clear_reshape_allowzero(b):
    """Set allowzero=0 on every Reshape node, in place (no byte is added or removed).

    DirectML (ORT 1.24.4) rejects Reshape with allowzero=1. Field numbers: ModelProto.graph
    7, GraphProto.node 1, NodeProto.op_type 4 and .attribute 5, AttributeProto.name 1 and .i 3.
    """
    flipped = 0
    for f, wire, s, e in _fields(b, 0, len(b)):
        if f != 7 or wire != 2:
            continue
        for f2, wire2, s2, e2 in _fields(b, s, e):
            if f2 != 1 or wire2 != 2:
                continue
            op, attrs = None, []
            for f3, _, s3, e3 in _fields(b, s2, e2):
                if f3 == 4:
                    op = bytes(b[s3:e3])
                elif f3 == 5:
                    attrs.append((s3, e3))
            if op != b"Reshape":
                continue
            for s3, e3 in attrs:
                name, ipos = None, None
                for f4, wire4, s4, _ in ((f4, w4, s4, e4) for f4, w4, s4, e4 in _fields(b, s3, e3)):
                    if f4 == 1:
                        name = bytes(b[s4 : s4 + len(b"allowzero")])
                    elif f4 == 3 and wire4 == 0:
                        ipos = s4
                if name == b"allowzero" and ipos is not None and b[ipos] == 1:
                    b[ipos] = 0
                    flipped += 1
    return flipped


def cmd_patch_allowzero(a):
    import hashlib

    b = bytearray(open(a.src, "rb").read())
    before = hashlib.sha256(b).hexdigest()
    n = clear_reshape_allowzero(b)
    open(a.dst, "wb").write(b)
    print(f"flipped {n} bytes\nsha256 before {before}\nsha256 after  {hashlib.sha256(b).hexdigest()}")


def cmd_mel_golden(a):
    """Golden fixture for the Rust mel test: every 8th frame, 6 decimals."""
    feats, flen = mel(read_wav(a.wav))
    out = {
        "source": os.path.basename(a.wav),
        "frames": int(flen[0]),
        "n_mels": N_MELS,
        "frame_stride": 8,
        "features": [[round(float(x), 6) for x in feats[0, :, t]] for t in range(0, int(flen[0]), 8)],
    }
    json.dump(out, open(a.out, "w", encoding="utf-8"))
    print("wrote", a.out, "frames", out["frames"], "rows", len(out["features"]))


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = p.add_subparsers(dest="cmd", required=True)

    s = sub.add_parser("place", help="DirectML node placement of one graph")
    s.add_argument("onnx")
    s.set_defaults(fn=cmd_place)

    def common(s):
        s.add_argument("model")
        s.add_argument("--enc", default="encoder-model.onnx")
        s.add_argument("--dec", default="decoder-model.int8.onnx")
        s.add_argument("--enc-ep", choices=["dml", "coreml", "cpu"], default="cpu")
        s.add_argument("--dec-ep", choices=["dml", "coreml", "cpu"], default="cpu")
        s.add_argument("--enc-threads", type=int, default=0)
        s.add_argument("--dec-threads", type=int, default=2)
        s.add_argument("--pad-seconds", type=float, default=0.0)
        s.add_argument("--layout", choices=["istupakov", "ryusei"], default="istupakov")

    s = sub.add_parser("acc", help="compare against the reference transcripts in CohereLabs tests/samples.json")
    common(s)
    s.add_argument("src")
    s.add_argument("--modes", default="verbatim")
    s.add_argument("--auto-language", action="store_true")
    s.add_argument("--out")
    s.set_defaults(fn=cmd_acc)

    s = sub.add_parser("bench", help="load time, warm latency, memory")
    common(s)
    s.add_argument("--clips", nargs="+", required=True)
    s.add_argument("--runs", type=int, default=5)
    s.add_argument("--language", default=None)
    s.add_argument("--no-trim", action="store_true", help="decode over the padded frames too")
    s.add_argument("--label")
    s.set_defaults(fn=cmd_bench)

    s = sub.add_parser("bench-qwen", help="Qwen3-ASR 0.6B baseline on the same clips")
    s.add_argument("model")
    s.add_argument("--ep", choices=["dml", "coreml", "cpu"], default="dml")
    s.add_argument("--threads", type=int, default=0)
    s.add_argument("--clips", nargs="+", required=True)
    s.add_argument("--runs", type=int, default=5)
    s.set_defaults(fn=cmd_bench_qwen)

    s = sub.add_parser("mel-golden", help="write the golden mel fixture for the Rust parity test")
    s.add_argument("wav")
    s.add_argument("out")
    s.set_defaults(fn=cmd_mel_golden)

    s = sub.add_parser("patch-allowzero", help="write a copy of an encoder that loads on DirectML")
    s.add_argument("src")
    s.add_argument("dst")
    s.set_defaults(fn=cmd_patch_allowzero)

    a = p.parse_args()
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    a.fn(a)


if __name__ == "__main__":
    main()
