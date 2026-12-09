#!/usr/bin/env python3
"""Stage C measurements, every one taken from outside the applications so
that the boundary is the same for all of them.

    DISPLAY=:99 python3 experiments/native-frontend/scripts/measure_c.py --out runs.json

  startup   xready: process spawn until the editor area of the screen shows
            a stable picture with text (X framebuffer).
  memory    proportional set size of the process tree 12 s after start, per
            process, split into anonymous and file-backed.
  cpu       CPU seconds of the process tree over 10 s: unfocused, focused
            at rest (12 s after the last input), and focused while the
            caret blinks (the 9 s after a key press).
  external  xlatency: key press handed to the X server until the pixels in
            the caret's row change.

Applications run in turn within each repetition. All figures are from
whatever machine this runs on; on the development VM that is a virtual
machine with software rendering, never a hardware result.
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

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "apps/desktop-web/scripts"))
from compare import RUST_UNIT, cpu_ticks, rust_file, tree_pids  # noqa: E402

EXP = ROOT / "experiments/native-frontend/target/release"
# name: (binary, extra arguments, what it is)
APPS = {
    "egui": (ROOT / "target/release/axiom", [], "product: egui fallback workbench"),
    "web": (ROOT / "apps/desktop-web/src-tauri/target/release/sorite-web", [], "product: WebView workbench"),
    "native": (EXP / "sorite-native-exp", [], "experiment: editor only, egui host (Stage B)"),
    "direct": (EXP / "sorite-direct-exp", [], "experiment: editor only, bare window, retained surface"),
    "direct-full": (EXP / "sorite-direct-exp", ["--full-redraw"], "experiment: editor only, bare window, whole window redrawn"),
    "slice-egui": (EXP / "slice-egui", [], "experiment: workbench slice, egui"),
    "slice-iced": (EXP / "slice-iced", [], "experiment: workbench slice, Iced, default renderer (wgpu)"),
    "slice-iced-sw": (EXP / "slice-iced", [], "experiment: workbench slice, Iced, software renderer (tiny-skia)"),
    "slice-slint": (EXP / "slice-slint", [], "experiment: workbench slice, Slint, default renderer (FemtoVG, OpenGL)"),
    "slice-slint-sw": (EXP / "slice-slint", [], "experiment: workbench slice, Slint, software renderer"),
}
ENV = {
    "slice-iced-sw": {"ICED_BACKEND": "tiny-skia"},
    "slice-slint": {"SLINT_BACKEND": "winit-femtovg"},
    "slice-slint-sw": {"SLINT_BACKEND": "winit-software"},
}


def rollup(pid, field):
    try:
        for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
            if line.startswith(field):
                return int(line.split()[1])
    except OSError:
        pass
    return 0


def comm(pid):
    try:
        return Path(f"/proc/{pid}/comm").read_text().strip()
    except OSError:
        return "?"


def tree_memory(root):
    procs = [{"comm": comm(p), "pss_kib": rollup(p, "Pss:"), "anon_kib": rollup(p, "Pss_Anon:"),
              "file_kib": rollup(p, "Pss_File:"), "shmem_kib": rollup(p, "Pss_Shmem:")} for p in tree_pids(root)]
    procs = [p for p in procs if p["pss_kib"]]
    return {"pss_kib": sum(p["pss_kib"] for p in procs), "anon_kib": sum(p["anon_kib"] for p in procs),
            "file_kib": sum(p["file_kib"] for p in procs), "shmem_kib": sum(p["shmem_kib"] for p in procs),
            "processes": procs}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--apps", default="egui,web,native,direct,direct-full")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--only", default="", help="comma list of: startup,memory,cpu,external")
    ap.add_argument("--out")
    args = ap.parse_args()
    apps = [a for a in args.apps.split(",") if a]
    only = {o for o in args.only.split(",") if o}
    results = []

    def emit(record):
        results.append(record)
        print(json.dumps(record), flush=True)

    for a in list(apps):
        if not APPS[a][0].exists():
            emit({"app": a, "error": f"binary not built: {APPS[a][0]}"})
            apps.remove(a)

    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        ws = base / "ws"
        ws.mkdir()
        (ws / "small.rs").write_text(RUST_UNIT.format(i=1) * 4)
        rust_file(ws / "r900k.rs", 900_000)
        sub = ws / "src"
        sub.mkdir()
        for i in range(40):
            rust_file(sub / f"module_{i:02}.rs", 8_000)
        counter = iter(range(1_000_000))

        def launch(app, *a):
            cfg = base / f"cfg-{app}-{next(counter)}"
            cfg.mkdir()
            env = dict(os.environ)
            env.update(ENV.get(app, {}))
            binary, extra, _ = APPS[app]
            if app == "egui":
                env["AXIOM_CONFIG_DIR"] = str(cfg)
                return [str(binary), *a], env
            return [str(binary), "--config", str(cfg), *extra, *a], env

        def window():
            for _ in range(150):
                out = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "Sorite"],
                                     capture_output=True, text=True).stdout.split()
                if out:
                    return out[0]
                time.sleep(0.2)
            return None

        def with_window(app, file, body):
            cmd, env = launch(app, str(file))
            proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
            try:
                win = window()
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
            subprocess.run(["xdotool", "windowfocus", win], check=False)
            time.sleep(0.2)
            subprocess.run(["xdotool", "mousemove", "700", "400", "click", "1"], check=False)
            time.sleep(0.3)

        def want(name):
            return not only or name in only

        hz = os.sysconf("SC_CLK_TCK")

        def cpu_over(proc, seconds):
            before = cpu_ticks(tree_pids(proc.pid))
            time.sleep(seconds)
            return round((cpu_ticks(tree_pids(proc.pid)) - before) / hz, 3)

        if want("startup"):
            for f in ("small.rs", "r900k.rs"):
                for i in range(args.runs + 1):
                    for app in apps:
                        cmd, env = launch(app, str(ws / f))
                        out = subprocess.run([str(EXP / "xready"), "400", "100", "600", "300", "20000", "--", *cmd],
                                             capture_output=True, text=True, env=env, timeout=60).stdout
                        lines = [json.loads(l) for l in out.splitlines() if l.startswith("{")]
                        # The first repetition warms the file cache and is dropped.
                        if i and lines:
                            emit({"app": app, "workload": f"startup {f}", "run": i, **lines[0]})
                        time.sleep(0.5)

        if want("memory"):
            for f in ("small.rs", "r900k.rs"):
                for i in range(args.runs):
                    for app in apps:
                        def body(proc, win):
                            time.sleep(12)
                            return {"metric": "idle_memory", **tree_memory(proc.pid)}
                        emit({"app": app, "workload": f"idle memory {f}", "run": i, **with_window(app, ws / f, body)})

        if want("cpu"):
            for i in range(args.runs):
                for app in apps:
                    def unfocused(proc, win):
                        time.sleep(12)
                        return {"metric": "idle_cpu", "cpu_seconds": cpu_over(proc, 10), "window_s": 10}
                    emit({"app": app, "workload": "idle cpu, unfocused", "run": i, **with_window(app, ws / "small.rs", unfocused)})

                    def focused(proc, win):
                        time.sleep(3)
                        focus(win)
                        subprocess.run(["xdotool", "key", "Right"], check=False)
                        time.sleep(0.3)
                        blinking = cpu_over(proc, 9)
                        time.sleep(4)
                        rest = cpu_over(proc, 10)
                        return {"metric": "idle_cpu", "blinking_cpu_seconds": blinking, "blinking_window_s": 9,
                                "cpu_seconds": rest, "window_s": 10}
                    emit({"app": app, "workload": "idle cpu, focused", "run": i, **with_window(app, ws / "small.rs", focused)})

        if want("external"):
            for i in range(args.runs):
                for app in apps:
                    def body(proc, win):
                        time.sleep(6)
                        focus(win)
                        out = subprocess.run([str(EXP / "xlatency"), "0", "380", "1280", "40", "100", "120"],
                                             capture_output=True, text=True, timeout=300).stdout
                        lines = [json.loads(l.replace("NaN", "null")) for l in out.splitlines() if l.startswith("{")]
                        return lines[0] if lines else {"error": "no result"}
                    emit({"app": app, "workload": "external typing r900k.rs", "run": i, **with_window(app, ws / "r900k.rs", body)})

    if args.out:
        Path(args.out).write_text(json.dumps({"apps": {k: v[2] for k, v in APPS.items()}, "runs": results}, indent=1) + "\n")
    summarise(results)
    return 0


def summarise(results):
    groups = {}
    for r in results:
        if "error" in r:
            print("  error:", r.get("app"), r.get("workload"), r["error"])
            continue
        for k, v in r.items():
            if isinstance(v, (int, float)) and k not in ("run", "window_s", "blinking_window_s", "samples", "timeouts"):
                groups.setdefault((r["workload"], k), {}).setdefault(r["app"], []).append(v)
    print("\nSummary (median over runs)")
    last = None
    for (workload, key), by_app in sorted(groups.items()):
        if workload != last:
            print(workload)
            last = workload
        for app, vals in by_app.items():
            print(f"    {key:<26} {app:<12} {statistics.median(vals):>10.2f}   (n={len(vals)}, min {min(vals):.2f}, max {max(vals):.2f})")


if __name__ == "__main__":
    sys.exit(main())
