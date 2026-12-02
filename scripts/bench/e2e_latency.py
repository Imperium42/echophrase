"""End-to-end dictation latency benchmark (Windows). Run from repo root.

Measures: hotkey RELEASE -> first transcribed text pasted into a focused textbox.
Audio is real: WAV clips are played into VB-CABLE ("CABLE Input"), and the app
under test records from "CABLE Output". Works for any push-to-talk dictation
app (Echophrase, Handy, ...), so the comparison is app-agnostic.

Setup:
  conda create -n echobench -c conda-forge python=3.13 python-sounddevice pysoundfile numpy pywin32
  - Install VB-CABLE; point the app's microphone at "CABLE Output (VB-Audio Virtual Cable)".
  - Run ONE app at a time, bound to the same push-to-talk key (default F15).

Usage:
  conda run -n echobench python scripts/bench/e2e_latency.py clips
  conda run -n echobench python scripts/bench/e2e_latency.py run --label echophrase --runs 10
  conda run -n echobench python scripts/bench/e2e_latency.py report
  conda run -n echobench python scripts/bench/e2e_latency.py stages --label echophrase --log <Echophrase.log>

A locked Windows session cannot receive the paste, so `run` aborts there. Use
`run --headless` instead: it only drives the hotkey and the audio (no textbox,
no end-to-end number), which is enough for `stages` to report the app-side
stages.

`stages` (Echophrase only) joins the app's `[stop timing]` log lines to the
recorded runs by wall clock and prints the median time per stage, including the
two stages the app cannot see: key release -> stop command, and paste keystroke
-> text in the textbox. The release-build log is
%LOCALAPPDATA%/com.imperium42.echophrase/logs/Echophrase.log.
"""

import argparse
import ctypes
import json
import re
import statistics
import threading
import time
import tkinter as tk
from pathlib import Path

OUT_DIR = Path("scripts/bench/out")
CLIP_DIR = OUT_DIR / "clips"
RESULTS = OUT_DIR / "results.jsonl"

SENTENCES = [
    "The quick brown fox jumps over the lazy dog near the river bank.",
    "Please schedule the quarterly review meeting for next Thursday afternoon.",
    "Our team shipped the new release after fixing three critical bugs.",
    "Remember to buy milk, eggs, bread, and a bag of fresh coffee beans.",
    "The weather forecast says it will rain heavily over the weekend.",
    "She opened the laptop, checked her email, and replied to the client.",
    "Local speech recognition keeps your voice data on your own computer.",
    "The museum will extend its opening hours during the summer holidays.",
    "He practiced the piano every evening until the concert in December.",
    "Write a short summary of the article and send it to the editor.",
]
# Target clip lengths (seconds) -> sentence counts tuned for SAPI's default rate.
CLIP_SPECS = {"05s": 1, "15s": 3, "30s": 6, "60s": 12}

VK_F_BASE = 0x70  # VK_F1
VK_MENU = 0x12  # Alt
VK_ESCAPE = 0x1B
KEYEVENTF_KEYUP = 0x0002
GA_ROOT = 2


def vk_for(key: str) -> int:
    m = re.fullmatch(r"f(\d{1,2})", key.lower())
    if not m or not 1 <= int(m.group(1)) <= 24:
        raise SystemExit(f"Only F1-F24 hotkeys supported, got {key!r}")
    return VK_F_BASE + int(m.group(1)) - 1


def key(vk: int, up: bool) -> None:
    ctypes.windll.user32.keybd_event(vk, 0, KEYEVENTF_KEYUP if up else 0, 0)


def take_foreground(hwnd: int) -> bool:
    """Make `hwnd` the foreground window and confirm it. The app under test
    pastes into whatever has focus, so a run must never start without this.

    Windows refuses SetForegroundWindow from a process that is not already in
    the foreground (always the case when this script is started from a
    background job). A synthetic Alt tap lifts that lock.
    """
    user32 = ctypes.windll.user32
    user32.GetForegroundWindow.restype = ctypes.c_void_p
    user32.SetForegroundWindow.argtypes = [ctypes.c_void_p]
    for _ in range(3):
        if user32.GetForegroundWindow() == hwnd:
            return True
        key(VK_MENU, up=False)
        key(VK_MENU, up=True)
        user32.SetForegroundWindow(hwnd)
        time.sleep(0.1)
    return user32.GetForegroundWindow() == hwnd


def clip_text(name: str) -> str:
    n = CLIP_SPECS[name]
    return " ".join((SENTENCES * 2)[:n])


def make_clips() -> None:
    import win32com.client

    CLIP_DIR.mkdir(parents=True, exist_ok=True)
    for name in CLIP_SPECS:
        stream = win32com.client.Dispatch("SAPI.SpFileStream")
        fmt = win32com.client.Dispatch("SAPI.SpAudioFormat")
        fmt.Type = 18  # SAFT16kHz16BitMono
        stream.Format = fmt
        path = CLIP_DIR / f"{name}.wav"
        stream.Open(str(path.resolve()), 3)  # SSFMCreateForWrite
        voice = win32com.client.Dispatch("SAPI.SpVoice")
        voice.AudioOutputStream = stream
        voice.Speak(clip_text(name))
        stream.Close()
        import soundfile as sf

        info = sf.info(str(path))
        print(f"{path}  {info.duration:.1f}s")


def find_cable(sd) -> int:
    for i, d in enumerate(sd.query_devices()):
        if "CABLE Input" in d["name"] and d["max_output_channels"] > 0:
            return i
    raise SystemExit("VB-CABLE 'CABLE Input' output device not found")


def load_clip(path: Path, rate: int):
    import numpy as np
    import soundfile as sf

    data, sr = sf.read(str(path), dtype="float32")
    if sr != rate:
        n = int(len(data) * rate / sr)
        data = np.interp(np.linspace(0, len(data) - 1, n), np.arange(len(data)), data)
    return data.astype("float32")


def wer(ref: str, hyp: str) -> float:
    r = re.findall(r"[a-z0-9']+", ref.lower())
    h = re.findall(r"[a-z0-9']+", hyp.lower())
    prev = list(range(len(h) + 1))
    for i, rw in enumerate(r, 1):
        cur = [i] + [0] * len(h)
        for j, hw in enumerate(h, 1):
            cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (rw != hw))
        prev = cur
    return prev[-1] / max(len(r), 1)


class Target:
    """Focused topmost textbox; records perf_counter of the first modification."""

    def __init__(self) -> None:
        self.root = tk.Tk()
        self.root.title("e2e-latency target")
        self.root.geometry("700x300+100+100")
        self.root.attributes("-topmost", True)
        self.text = tk.Text(self.root, wrap="word")
        self.text.pack(fill="both", expand=True)
        self.text.bind("<<Modified>>", self._on_mod)
        self.first_change: float | None = None
        self.last_change: float | None = None

    def _on_mod(self, _evt) -> None:
        now = time.perf_counter()
        if self.text.edit_modified():
            if self.first_change is None:
                self.first_change = now
            self.last_change = now
            self.text.edit_modified(False)

    def reset(self) -> None:
        self.text.delete("1.0", "end")
        self.text.edit_modified(False)
        self.first_change = None
        self.last_change = None
        self.root.focus_force()
        self.text.focus_set()

    def content(self) -> str:
        return self.text.get("1.0", "end").strip()

    def focus_text(self) -> None:
        self.root.focus_force()
        self.text.focus_set()

    def hwnd(self) -> int:
        user32 = ctypes.windll.user32
        user32.GetAncestor.restype = ctypes.c_void_p
        user32.GetAncestor.argtypes = [ctypes.c_void_p, ctypes.c_uint]
        return user32.GetAncestor(self.text.winfo_id(), GA_ROOT)


def call_on_ui(target: Target, fn):
    box: dict = {}
    done = threading.Event()

    def run():
        box["v"] = fn()
        done.set()

    target.root.after(0, run)
    done.wait()
    return box.get("v")


def bench(target: Target | None, args) -> None:
    import sounddevice as sd

    dev = find_cable(sd)
    rate = int(sd.query_devices(dev)["default_samplerate"])
    vk = vk_for(args.hotkey)
    clips = [c for c in CLIP_SPECS if not args.clips or c in args.clips]
    RESULTS.parent.mkdir(parents=True, exist_ok=True)
    time.sleep(1.0)
    hwnd = call_on_ui(target, target.hwnd) if target else None

    def abort(why: str) -> None:
        print(f"ABORT: {why}. Nothing more is sent; rerun with the target window left alone.", flush=True)
        target.root.after(0, target.root.destroy)

    for name in clips:
        audio = load_clip(CLIP_DIR / f"{name}.wav", rate)
        for run in range(-args.warmup, args.runs):
            if target is None:
                key(vk, up=False)
                time.sleep(args.preroll)
                sd.play(audio, rate, device=dev, blocking=True)
                time.sleep(args.tail)
                key(vk, up=True)
                row = {
                    "label": args.label,
                    "clip": name,
                    "run": run,
                    "warmup": run < 0,
                    "latency_ms": None,
                    "release_unix_ms": round(time.time() * 1000),
                    "headless": True,
                    "wer": None,
                    "text": "",
                    "ts": time.time(),
                }
                print(json.dumps({k: row[k] for k in ("label", "clip", "run")}), flush=True)
                if not row["warmup"]:
                    with RESULTS.open("a", encoding="utf-8") as f:
                        f.write(json.dumps(row) + "\n")
                time.sleep(args.headless_wait)
                continue
            if not take_foreground(hwnd):
                return abort("could not bring the target textbox to the foreground")
            call_on_ui(target, target.reset)
            time.sleep(0.3)
            key(vk, up=False)
            time.sleep(args.preroll)
            sd.play(audio, rate, device=dev, blocking=True)
            time.sleep(args.tail)
            # Focus may have moved during the clip; the paste must land here.
            if not take_foreground(hwnd):
                key(VK_ESCAPE, up=False)  # cancel the recording instead of pasting blind
                key(VK_ESCAPE, up=True)
                key(vk, up=True)
                return abort("lost the foreground during the clip and could not get it back")
            call_on_ui(target, target.focus_text)
            key(vk, up=True)
            t_release = time.perf_counter()
            release_wall = time.time()
            deadline = t_release + args.timeout
            while time.perf_counter() < deadline:
                last = target.last_change
                if last is not None and time.perf_counter() - last > args.settle:
                    break
                time.sleep(0.005)
            first = target.first_change
            text = call_on_ui(target, target.content)
            row = {
                "label": args.label,
                "clip": name,
                "run": run,
                "warmup": run < 0,
                "latency_ms": None if first is None else round((first - t_release) * 1000, 1),
                "release_unix_ms": round(release_wall * 1000),
                "wer": round(wer(clip_text(name), text), 3),
                "text": text,
                "ts": time.time(),
            }
            print(json.dumps({k: row[k] for k in ("label", "clip", "run", "latency_ms", "wer")}), flush=True)
            if not row["warmup"]:
                with RESULTS.open("a", encoding="utf-8") as f:
                    f.write(json.dumps(row) + "\n")
            time.sleep(args.gap)
    if target:
        target.root.after(0, target.root.destroy)


def pct(xs: list[float], p: float) -> float:
    xs = sorted(xs)
    k = (len(xs) - 1) * p
    lo = int(k)
    hi = min(lo + 1, len(xs) - 1)
    return xs[lo] + (xs[hi] - xs[lo]) * (k - lo)


def report() -> None:
    rows = [json.loads(l) for l in RESULTS.read_text(encoding="utf-8").splitlines() if l]
    rows = [r for r in rows if not r.get("headless")]  # no end-to-end number to report
    groups: dict = {}
    for r in rows:
        groups.setdefault((r["label"], r["clip"]), []).append(r)
    print("| App | Clip | Runs | Median ms | p95 ms | Missed | Mean WER |")
    print("|-----|------|-----:|----------:|-------:|-------:|---------:|")
    for (label, clip), rs in sorted(groups.items()):
        lat = [r["latency_ms"] for r in rs if r["latency_ms"] is not None]
        miss = len(rs) - len(lat)
        med = f"{statistics.median(lat):.0f}" if lat else "-"
        p95 = f"{pct(lat, 0.95):.0f}" if lat else "-"
        w = statistics.mean(r["wer"] for r in rs)
        print(f"| {label} | {clip} | {len(rs)} | {med} | {p95} | {miss} | {w:.1%} |")


STOP_LINE = re.compile(r"\[stop timing\] audio=\S+ total=(\d+)ms begun_unix_ms=(\d+) \| (.*)")
PASTE_LINE = re.compile(r"\[stop timing\] paste: sent_unix_ms=(\d+) \| (.*)")


def parse_stage_pairs(text: str) -> dict[str, float]:
    pairs = (item.split("=", 1) for item in text.split() if "=" in item)
    return {name: float(value) for name, value in pairs if value.isdigit()}


def stages(label: str, log_path: Path) -> None:
    lines = log_path.read_text(encoding="utf-8", errors="replace").splitlines()
    stops = [(int(m[2]), parse_stage_pairs(m[3])) for m in map(STOP_LINE.search, lines) if m]
    pastes = [(int(m[1]), parse_stage_pairs(m[2])) for m in map(PASTE_LINE.search, lines) if m]
    rows = [json.loads(l) for l in RESULTS.read_text(encoding="utf-8").splitlines() if l]
    rows = [r for r in rows if r["label"] == label and r.get("release_unix_ms")]
    rows = [r for r in rows if r["latency_ms"] or r.get("headless")]
    per_clip: dict[str, dict[str, list[float]]] = {}
    for r in rows:
        release = r["release_unix_ms"]
        # Headless runs have no landing time: accept the app's lines up to 5 s after release.
        landed = release + r["latency_ms"] if r["latency_ms"] else None
        until = landed if landed else release + 5000
        stop = next((s for s in stops if release - 50 <= s[0] <= until), None)
        paste = next((p for p in pastes if release <= p[0] <= until + 50), None)
        if not stop or not paste:
            continue
        row_stages = {"release->stop_cmd": stop[0] - release, **stop[1], **paste[1]}
        if landed:
            row_stages["keystroke->text"] = landed - paste[0]
            row_stages["TOTAL (bench)"] = r["latency_ms"]
        else:
            row_stages["release->keystroke"] = paste[0] - release
        for name, ms in row_stages.items():
            per_clip.setdefault(r["clip"], {}).setdefault(name, []).append(ms)
    clips = sorted(per_clip)
    if not clips:
        raise SystemExit(f"No runs labelled {label!r} matched a [stop timing] line in {log_path}")
    names = list(dict.fromkeys(name for clip in clips for name in per_clip[clip]))
    counts = ", ".join(f"{c}: {len(per_clip[c]['release->stop_cmd'])}" for c in clips)
    print(f"Median ms per stage, {label} (matched runs - {counts})")
    print("| Stage | " + " | ".join(clips) + " |")
    print("|-------|" + "|".join("-----:" for _ in clips) + "|")
    for name in names:
        cells = [f"{statistics.median(per_clip[c][name]):.0f}" if name in per_clip[c] else "-" for c in clips]
        print(f"| {name} | " + " | ".join(cells) + " |")


def main() -> None:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("clips")
    sub.add_parser("report")
    s = sub.add_parser("stages")
    s.add_argument("--label", required=True)
    s.add_argument("--log", required=True, type=Path)
    r = sub.add_parser("run")
    r.add_argument("--label", required=True)
    r.add_argument("--runs", type=int, default=10)
    r.add_argument("--warmup", type=int, default=1)
    r.add_argument("--clips", nargs="*")
    r.add_argument("--hotkey", default="f15")
    r.add_argument("--preroll", type=float, default=0.4, help="s held before audio starts")
    r.add_argument("--tail", type=float, default=0.3, help="s held after audio ends")
    r.add_argument("--settle", type=float, default=1.0, help="s of no edits = done")
    r.add_argument("--timeout", type=float, default=30.0)
    r.add_argument("--gap", type=float, default=1.5)
    r.add_argument("--headless", action="store_true", help="hotkey + audio only (locked session)")
    r.add_argument("--headless-wait", type=float, default=3.0, help="s to wait after release")
    args = ap.parse_args()
    if args.cmd == "clips":
        make_clips()
    elif args.cmd == "report":
        report()
    elif args.cmd == "stages":
        stages(args.label, args.log)
    elif args.headless:
        bench(None, args)
    else:
        target = Target()
        threading.Thread(target=bench, args=(target, args), daemon=True).start()
        target.root.mainloop()


if __name__ == "__main__":
    main()
