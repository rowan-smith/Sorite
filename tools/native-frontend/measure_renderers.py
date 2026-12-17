#!/usr/bin/env python3
"""NF-004 renderer evaluation: the native application (sorite) under each
renderer and presenter, measured from outside the process.

    DISPLAY=:99 python3 tools/native-frontend/measure_renderers.py \
        --glow /tmp/sorite-glow --wgpu /tmp/sorite-wgpu \
        --tools target/perf/release --out runs.json

Candidates (name: binary, environment):
  glow-mesh       eframe glow (OpenGL), editor drawn as one textured mesh
  glow-retained   eframe glow, editor drawn by the retained software surface
  wgpu-mesh       eframe wgpu (Vulkan if a driver exists, else OpenGL ES)
  wgpu-retained   eframe wgpu, retained surface

Metrics:
  startup   xready: spawn until the editor area shows a stable picture.
  memory    PSS of the process tree 12 s after start (anonymous, file,
            shared memory), small.rs and r900k.rs.
  cpu       CPU seconds of the tree: unfocused at rest (10 s), focused while
            the caret blinks (9 s after a key) and focused at rest (10 s,
            after the blink stopped).
  external  xlatency: key press handed to X until the row's pixels change.
  frames    --perf-typing 200 in r900k.rs: UI pass and frame CPU per frame,
            at the window size given by --sizes (points; scale 1).

Every figure is from the machine this runs on. On the development VM that
is a virtual machine with software rendering: never a hardware result.
"""
import argparse
import json
import os
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "apps/desktop-web/scripts"))
from compare import RUST_UNIT, cpu_ticks, rust_file, tree_pids  # noqa: E402

CANDIDATES = {
    "glow-mesh": ("glow", {"SORITE_RENDERER": "glow", "SORITE_PRESENTER": "mesh"}),
    "glow-retained": ("glow", {"SORITE_RENDERER": "glow", "SORITE_PRESENTER": "retained"}),
    "wgpu-mesh": ("wgpu", {"SORITE_RENDERER": "wgpu", "SORITE_PRESENTER": "mesh"}),
    "wgpu-retained": ("wgpu", {"SORITE_RENDERER": "wgpu", "SORITE_PRESENTER": "retained"}),
}


def rollup(pid, field):
    try:
        for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
            if line.startswith(field):
                return int(line.split()[1])
    except OSError:
        pass
    return 0


def tree_memory(root):
    pids = tree_pids(root)
    f = lambda k: sum(rollup(p, k) for p in pids)  # noqa: E731
    return {"pss_kib": f("Pss:"), "anon_kib": f("Pss_Anon:"), "file_kib": f("Pss_File:"),
            "shmem_kib": f("Pss_Shmem:"), "processes": len(pids)}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--glow", required=True)
    ap.add_argument("--wgpu", required=True)
    ap.add_argument("--tools", required=True, help="folder with xready and xlatency")
    ap.add_argument("--candidates", default=",".join(CANDIDATES))
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--only", default="")
    ap.add_argument("--sizes", default="1920x1080", help="window sizes for frames")
    ap.add_argument("--window-size", default="", help="window size for the other metrics")
    ap.add_argument("--extra-env", default="", help="NAME=VALUE,... for every launch")
    ap.add_argument("--out")
    args = ap.parse_args()
    bins = {"glow": args.glow, "wgpu": args.wgpu}
    tools = Path(args.tools)
    cands = [c for c in args.candidates.split(",") if c]
    only = {o for o in args.only.split(",") if o}
    extra = dict(kv.split("=", 1) for kv in args.extra_env.split(",") if kv)
    results = []
    hz = os.sysconf("SC_CLK_TCK")

    def emit(record):
        results.append(record)
        print(json.dumps(record), flush=True)

    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        ws = base / "ws"
        ws.mkdir()
        (ws / "small.rs").write_text(RUST_UNIT.format(i=1) * 4)
        rust_file(ws / "r900k.rs", 900_000)
        counter = iter(range(1_000_000))

        def launch(cand, *a, size=None):
            cfg = base / f"cfg-{cand}-{next(counter)}"
            cfg.mkdir()
            build, env_over = CANDIDATES[cand]
            env = dict(os.environ)
            env.update(env_over)
            env.update(extra)
            env["SORITE_CONFIG_DIR"] = str(cfg)
            cmd = [bins[build]]
            size = size or args.window_size
            if size:
                cmd += ["--window-size", size]
            return [*cmd, *a], env

        def window(pid):
            # By process: a window of an earlier run must never be taken.
            for _ in range(150):
                out = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(pid), "--name", "Sorite"],
                                     capture_output=True, text=True).stdout.split()
                if out:
                    return out[0]
                time.sleep(0.2)
            return None

        def with_window(cand, file, body):
            cmd, env = launch(cand, str(file))
            proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
            try:
                win = window(proc.pid)
                if not win:
                    return {"error": "no window"}
                return body(proc, win)
            finally:
                proc.send_signal(signal.SIGTERM)
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                time.sleep(0.5)

        def focus(win):
            subprocess.run(["xdotool", "windowfocus", "--sync", win], check=False)
            time.sleep(0.2)
            subprocess.run(["xdotool", "mousemove", "700", "400", "click", "1"], check=False)
            time.sleep(0.3)

        def cpu_over(proc, seconds):
            before = cpu_ticks(tree_pids(proc.pid))
            time.sleep(seconds)
            return round((cpu_ticks(tree_pids(proc.pid)) - before) / hz, 3)

        def want(name):
            return not only or name in only

        if want("startup"):
            for f in ("small.rs", "r900k.rs"):
                for i in range(args.runs + 1):
                    for c in cands:
                        cmd, env = launch(c, str(ws / f))
                        out = subprocess.run([str(tools / "xready"), "400", "100", "600", "300", "20000", "--", *cmd],
                                             capture_output=True, text=True, env=env, timeout=60).stdout
                        lines = [json.loads(line) for line in out.splitlines() if line.startswith("{")]
                        if i and lines:  # the first repetition warms caches
                            emit({"candidate": c, "workload": f"startup {f}", "run": i, **lines[0]})
                        time.sleep(0.5)

        if want("memory"):
            for f in ("small.rs", "r900k.rs"):
                for i in range(args.runs):
                    for c in cands:
                        def body(proc, win):
                            time.sleep(12)
                            return {"metric": "idle_memory", **tree_memory(proc.pid)}
                        emit({"candidate": c, "workload": f"idle memory {f}", "run": i,
                              **with_window(c, ws / f, body)})

        if want("cpu"):
            for i in range(args.runs):
                for c in cands:
                    def unfocused(proc, win):
                        time.sleep(12)
                        return {"metric": "idle_cpu", "cpu_seconds": cpu_over(proc, 10), "window_s": 10}
                    emit({"candidate": c, "workload": "idle cpu, unfocused", "run": i,
                          **with_window(c, ws / "small.rs", unfocused)})

                    def focused(proc, win):
                        time.sleep(3)
                        focus(win)
                        subprocess.run(["xdotool", "key", "--window", win, "Right"], check=False)
                        time.sleep(0.3)
                        blinking = cpu_over(proc, 9)
                        time.sleep(4)
                        rest = cpu_over(proc, 10)
                        return {"metric": "idle_cpu", "blinking_cpu_seconds": blinking, "blinking_window_s": 9,
                                "cpu_seconds": rest, "window_s": 10}
                    emit({"candidate": c, "workload": "idle cpu, focused", "run": i,
                          **with_window(c, ws / "small.rs", focused)})

        if want("external"):
            for i in range(args.runs):
                for c in cands:
                    def body(proc, win):
                        time.sleep(6)
                        focus(win)
                        out = subprocess.run([str(tools / "xlatency"), "0", "380", "1280", "40", "100", "120"],
                                             capture_output=True, text=True, timeout=300).stdout
                        lines = [json.loads(line.replace("NaN", "null")) for line in out.splitlines()
                                 if line.startswith("{")]
                        return lines[0] if lines else {"error": "no result"}
                    emit({"candidate": c, "workload": "external typing r900k.rs", "run": i,
                          **with_window(c, ws / "r900k.rs", body)})

        if want("frames"):
            for size in [s for s in args.sizes.split(",") if s]:
                for i in range(args.runs):
                    for c in cands:
                        cmd, env = launch(c, "--perf-typing", "200", str(ws / "r900k.rs"), size=size)
                        try:
                            out = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=180).stdout
                        except subprocess.TimeoutExpired:
                            emit({"candidate": c, "workload": f"frames {size}", "run": i, "error": "timeout"})
                            continue
                        lines = [json.loads(line) for line in out.splitlines() if line.startswith("{")]
                        emit({"candidate": c, "workload": f"frames {size}", "run": i,
                              **(lines[-1] if lines else {"error": "no result"})})

    if args.out:
        Path(args.out).write_text(json.dumps({"candidates": {k: v[1] for k, v in CANDIDATES.items()},
                                              "runs": results}, indent=1) + "\n")
    summarise(results)
    return 0


def summarise(results):
    groups = {}
    for r in results:
        if "error" in r:
            continue
        groups.setdefault((r["workload"], r["candidate"]), []).append(r)
    keys = ["first_pixels_ms", "text_shown_ms", "pss_kib", "anon_kib", "shmem_kib", "cpu_seconds",
            "blinking_cpu_seconds", "median_ms", "p95_ms"]
    for (w, c), rs in sorted(groups.items()):
        parts = []
        for k in keys:
            vals = [r[k] for r in rs if isinstance(r.get(k), (int, float))]
            if vals:
                parts.append(f"{k}={statistics.median(vals):g}")
        for k in ("ui_pass", "frame_cpu"):
            vals = [r[k]["median_ms"] for r in rs if isinstance(r.get(k), dict)]
            if vals:
                parts.append(f"{k}_median_ms={statistics.median(vals):g}")
            vals = [r[k]["p95_ms"] for r in rs if isinstance(r.get(k), dict)]
            if vals:
                parts.append(f"{k}_p95_ms={statistics.median(vals):g}")
        print(f"{w:28} {c:14} " + " ".join(parts))


if __name__ == "__main__":
    raise SystemExit(main())
