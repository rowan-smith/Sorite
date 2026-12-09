#!/usr/bin/env python3
"""Measure the egui app, the WebView app and the native editor experiment
under the same definitions, interleaved (one run of each in turn).

Advisory figures for the frontend feasibility ledger; never a CI gate.
Needs release builds of all three, a display (Xvfb on headless Linux) and
xdotool:

    cargo build --release -p axiom-desktop
    (cd apps/desktop-web && npm ci && npm run build && cd src-tauri && cargo build --release)
    (cd experiments/native-frontend && cargo build --release)
    DISPLAY=:99 python3 experiments/native-frontend/scripts/measure.py --out runs.json

Three latencies are kept apart (see the specification):
  application processing  reported by each app (--perf-typing), boundaries named per app
  frame submission        eframe's frame CPU time (egui, native); animation frames (WebView, approximation)
  external presentation   xlatency: XTEST key to changed pixels, identical for all three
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
from compare import RUST_UNIT, cpu_ticks, rust_file, run_json, text_file, tree_pids, tree_pss_kib  # noqa: E402

EXP = ROOT / "experiments/native-frontend/target/release"
BIN = {
    "egui": ROOT / "target/release/axiom",
    "web": ROOT / "apps/desktop-web/src-tauri/target/release/sorite-web",
    "native": EXP / "sorite-native-exp",
}
XLATENCY = EXP / "xlatency"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--apps", default="egui,web,native")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--typing", type=int, default=300)
    ap.add_argument("--only", default="", help="comma list of: startup,memory,cpu,typing,external,native")
    ap.add_argument("--out", default=None)
    args = ap.parse_args()
    apps = [a for a in args.apps.split(",") if BIN[a].exists()]
    missing = [a for a in args.apps.split(",") if a not in apps]
    only = set(filter(None, args.only.split(",")))
    results = []

    def emit(record):
        results.append(record)
        print(json.dumps(record), flush=True)

    for m in missing:
        emit({"app": m, "workload": "all", "error": f"binary not built: {BIN[m]}"})

    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        ws = base / "ws"
        ws.mkdir()
        (ws / "small.rs").write_text(RUST_UNIT.format(i=1) * 4)
        rust_file(ws / "r900k.rs", 900_000)
        (ws / "long100k.txt").write_text("first\n" + "abcdefghi " * 10_000 + "\nlast\n")
        text_file(ws / "t50m.txt", 50_000_000)
        many = ws / "many"
        many.mkdir()
        for i in range(50):
            rust_file(many / f"f{i:02}.rs", 20_000)
        counter = iter(range(1_000_000))

        def launch(app, *a):
            cfg = base / f"cfg-{app}-{next(counter)}"
            cfg.mkdir()
            env = dict(os.environ)
            if app == "egui":
                env["AXIOM_CONFIG_DIR"] = str(cfg)
                return [str(BIN[app]), *a], env
            return [str(BIN[app]), "--config", str(cfg), *a], env

        def perf(app, workload, *a, timeout=180, **extra):
            cmd, env = launch(app, *a)
            for line in run_json(cmd, env, timeout=timeout):
                emit({"app": app, "workload": workload, **extra, **line})

        def window():
            for _ in range(150):
                out = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "Sorite"],
                                     capture_output=True, text=True).stdout.split()
                if out:
                    return out[0]
                time.sleep(0.2)
            return None

        def with_window(app, file, settle, body, *flags):
            cmd, env = launch(app, *flags, str(file))
            proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
            try:
                win = window()
                time.sleep(settle)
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

        if want("startup"):
            for label, target, runs in [("small.rs", ws / "small.rs", args.runs), ("r900k.rs", ws / "r900k.rs", args.runs),
                                        ("long100k.txt", ws / "long100k.txt", 3), ("t50m.txt", ws / "t50m.txt", 3)]:
                for i in range(runs):
                    for app in apps:
                        perf(app, f"startup {label}", "--perf-startup", str(target), run=i)

        if want("memory"):
            for i in range(3):
                for app in apps:
                    perf(app, "idle memory, empty window", "--perf-idle-memory", "12", run=i)
                    perf(app, "idle memory, small.rs", "--perf-idle-memory", "12", str(ws / "small.rs"), run=i)
                    perf(app, "idle memory, r900k.rs", "--perf-idle-memory", "12", str(ws / "r900k.rs"), run=i)

        if want("cpu"):
            hz = os.sysconf("SC_CLK_TCK")

            def idle(app, state, label, *flags):
                def body(proc, win):
                    if state == "focused" and win:
                        focus(win)
                    time.sleep(12)
                    pids = tree_pids(proc.pid)
                    before = cpu_ticks(pids)
                    time.sleep(10)
                    pids = tree_pids(proc.pid)
                    return {"cpu_seconds": (cpu_ticks(pids) - before) / hz, "window_s": 10,
                            "pss_kib": tree_pss_kib(pids)["total"], "processes": len(pids)}
                emit({"app": app, "workload": label, "metric": "idle_cpu", **with_window(app, ws / "small.rs", 0, body, *flags)})

            for i in range(3):
                for app in apps:
                    idle(app, "unfocused", "idle cpu, unfocused")
                    idle(app, "focused", "idle cpu, focused")
                    if app == "native":
                        idle(app, "focused", "idle cpu, focused, caret not blinking", "--no-blink")
                        idle(app, "focused", "idle cpu, focused, caret blinking throughout", "--blink-forever")

        if want("typing"):
            for f in ("r900k.rs", "long100k.txt"):
                for i in range(3):
                    for app in apps:
                        perf(app, f"typing {f}", "--perf-typing", str(args.typing), str(ws / f), timeout=300, run=i)

        if want("external") and XLATENCY.exists():
            # (file, keys pressed after the click, rows of the screen watched)
            cases = [("r900k.rs", [], ("380", "40")),
                     # Put the caret at the end of the 100,000 character line.
                     ("long100k.txt", ["ctrl+Home", "Down", "End"], ("20", "200"))]
            for f, keys, (y, h) in cases:
                for i in range(3):
                    for app in apps:
                        def body(proc, win):
                            if not win:
                                return {"error": "no window"}
                            focus(win)
                            if keys:
                                subprocess.run(["xdotool", "key", "--delay", "150", *keys], check=False)
                                time.sleep(1)
                            out = subprocess.run([str(XLATENCY), "0", y, "1280", h, "100", "120"],
                                                 capture_output=True, text=True, timeout=300).stdout
                            lines = [json.loads(l.replace("NaN", "null")) for l in out.splitlines() if l.startswith("{")]
                            return lines[0] if lines else {"error": "no result"}
                        emit({"app": app, "workload": f"external typing {f}", "run": i,
                              **with_window(app, ws / f, 6, body)})

        if want("native") and "native" in apps:
            files = [str(p) for p in sorted(many.iterdir())]
            for i in range(3):
                perf("native", "tab switch, 50 documents", "--perf-tabs", "300", *files, run=i)
                perf("native", "scroll r900k.rs", "--perf-scroll", "300", str(ws / "r900k.rs"), run=i)
                perf("native", "idle memory, 50 documents opened", "--perf-idle-memory", "12", *files, run=i)
                perf("native", "idle memory, two views of small.rs", "--perf-idle-memory", "12", "--split", str(ws / "small.rs"), run=i)

    if args.out:
        Path(args.out).write_text(json.dumps(results, indent=1) + "\n")
    summarise(results)
    return 0


def pick(r):
    """The headline numbers of one record."""
    out = {}
    for key in ("first_frame_presented_ms", "ready_ms", "pss_kib", "cpu_seconds", "median_ms", "p95_ms", "capture_period_ms"):
        if isinstance(r.get(key), (int, float)):
            out[key] = r[key]
    for key in ("editor", "ui_pass", "frame_cpu", "js_transaction", "ipc_round_trip", "to_next_frame"):
        if isinstance(r.get(key), dict):
            out[f"{key}.p95_ms"] = r[key].get("p95_ms")
            out[f"{key}.median_ms"] = r[key].get("median_ms")
    return out


def summarise(results):
    print("\nSummary (median over runs)")
    groups = {}
    for r in results:
        if "error" in r:
            print(f"  {r.get('workload')}: {r.get('app')}: {r['error']}")
            continue
        for k, v in pick(r).items():
            if v is not None:
                groups.setdefault((r["workload"], r.get("metric", ""), k, r["app"]), []).append(v)
    last = None
    for (workload, metric, key, app), values in sorted(groups.items()):
        if (workload, metric) != last:
            print(f"{workload} [{metric}]")
            last = (workload, metric)
        print(f"    {key:28} {app:7} {statistics.median(values):10.2f}   (n={len(values)}, min {min(values):.2f}, max {max(values):.2f})")


if __name__ == "__main__":
    sys.exit(main())
