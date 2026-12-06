#!/usr/bin/env python3
"""Run the same workloads on the egui app and the WebView candidate.

Advisory measurements for the Phase 2.5 feasibility assessment; never a CI
gate. Needs release builds of both apps and a display (Xvfb on headless
Linux):

    cargo build --release -p axiom-desktop             # repository root
    (cd apps/desktop-web && npm ci && npm run build && cd src-tauri && cargo build --release)
    DISPLAY=:99 python3 apps/desktop-web/scripts/compare.py --runs 10

Prints one JSON object per measurement, then a summary table.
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
EGUI = ROOT / "target/release/axiom"
WEB = ROOT / "apps/desktop-web/src-tauri/target/release/sorite-web"

RUST_UNIT = """/// Generated sample {i} for editor benchmarks.
pub fn function_{i}(input: &[u32]) -> u64 {{
    let mut total: u64 = 0;
    for (index, value) in input.iter().enumerate() {{
        if index % 3 == 0 {{
            total += u64::from(*value) * {i};
        }} else {{
            total ^= u64::from(*value).rotate_left(5);
        }}
    }}
    total
}}

"""


def rust_file(path: Path, target_bytes: int) -> None:
    out, i = [], 0
    size = 0
    while size < target_bytes:
        chunk = RUST_UNIT.format(i=i)
        out.append(chunk)
        size += len(chunk)
        i += 1
    path.write_text("".join(out))


def text_file(path: Path, target_bytes: int) -> None:
    line = "The quick brown fox jumps over the lazy dog; 0123456789 abcdefghij.\n"
    path.write_text(line * (target_bytes // len(line) + 1))


def run_json(cmd, env, timeout=120):
    proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, env=env)
    lines = [json.loads(l) for l in proc.stdout.splitlines() if l.startswith("{") and '"metric"' in l]
    if not lines:
        lines = [{"metric": "none", "error": f"no measurement (exit {proc.returncode})"}]
    return lines


def tree_pids(root: int) -> list[int]:
    children: dict[int, list[int]] = {}
    for d in Path("/proc").iterdir():
        if not d.name.isdigit():
            continue
        try:
            fields = (d / "stat").read_text().rsplit(")", 1)[1].split()
            children.setdefault(int(fields[1]), []).append(int(d.name))
        except (OSError, IndexError, ValueError):
            pass
    out, stack = [], [root]
    while stack:
        pid = stack.pop()
        out.append(pid)
        stack.extend(children.get(pid, []))
    return out


def cpu_ticks(pids: list[int]) -> int:
    total = 0
    for pid in pids:
        try:
            fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
            total += int(fields[11]) + int(fields[12])
        except (OSError, IndexError, ValueError):
            pass
    return total


def idle_cpu(cmd, env, settle=5.0, window=10.0) -> dict:
    proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
    try:
        time.sleep(settle)
        pids = tree_pids(proc.pid)
        before = cpu_ticks(pids)
        time.sleep(window)
        after = cpu_ticks(tree_pids(proc.pid))
        hz = os.sysconf("SC_CLK_TCK")
        return {"processes": len(pids), "cpu_seconds": (after - before) / hz, "window_s": window}
    finally:
        proc.send_signal(signal.SIGTERM)
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=10)
    ap.add_argument("--typing", type=int, default=300)
    ap.add_argument("--only", choices=["egui", "web"])
    args = ap.parse_args()
    results = []

    def emit(record):
        results.append(record)
        print(json.dumps(record), flush=True)

    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        ws = base / "ws"
        ws.mkdir()
        (ws / "empty").mkdir()
        (ws / "small.rs").write_text(RUST_UNIT.format(i=1) * 4)
        rust_file(ws / "r100k.rs", 100_000)
        rust_file(ws / "r900k.rs", 900_000)
        text_file(ws / "t1m.txt", 1_000_000)
        text_file(ws / "t10m.txt", 10_000_000)
        (ws / "longline.txt").write_text("x" * 1_000_000 + "\n")
        # Every launch gets a fresh, empty configuration directory, so no run
        # restores a session left by the previous one.
        env = dict(os.environ)
        configs = iter(range(1_000_000))

        def fresh_config(app: str) -> str:
            path = base / f"cfg-{app}-{next(configs)}"
            path.mkdir()
            return str(path)

        def egui_cmd(*a):
            env["AXIOM_CONFIG_DIR"] = fresh_config("egui")
            return [str(EGUI), *a]

        apps = {
            "egui": egui_cmd,
            "web": lambda *a: [str(WEB), "--config", fresh_config("web"), *a],
        }
        if args.only:
            apps = {args.only: apps[args.only]}
        for name, cmd in apps.items():
            for label, target in [("empty folder", ws / "empty"), ("small.rs", ws / "small.rs"),
                                  ("t1m.txt", ws / "t1m.txt"), ("t10m.txt", ws / "t10m.txt"),
                                  ("longline.txt", ws / "longline.txt")]:
                runs = args.runs if label in ("empty folder", "small.rs") else max(3, args.runs // 3)
                for i in range(runs):
                    for line in run_json(cmd("--perf-startup", str(target)), env):
                        emit({"app": name, "workload": f"startup {label}", "run": i, **line})
            for line in run_json(cmd("--perf-idle-memory", "5", str(ws / "small.rs")), env):
                emit({"app": name, "workload": "idle memory small.rs", **line})
            emit({"app": name, "workload": "idle cpu small.rs", **idle_cpu(cmd(str(ws / "small.rs")), env)})
            for f in ("r100k.rs", "r900k.rs"):
                for i in range(3):
                    for line in run_json(cmd("--perf-typing", str(args.typing), str(ws / f)), env, timeout=300):
                        emit({"app": name, "workload": f"typing {f}", "run": i, **line})
    summarise(results)
    return 0


def summarise(results):
    print("\nSummary (median over runs):")
    groups: dict[tuple, list] = {}
    for r in results:
        groups.setdefault((r["workload"], r["app"]), []).append(r)
    for (workload, app), rs in sorted(groups.items()):
        def med(key):
            vals = [r[key] for r in rs if isinstance(r.get(key), (int, float))]
            return round(statistics.median(vals), 1) if vals else None
        if workload.startswith("startup"):
            ready = med("first_frame_presented_ms") or med("ready_ms")
            print(f"  {workload:28} {app:5} ready {ready} ms  pss {med('pss_kib')} KiB  n={len(rs)}")
        elif workload.startswith("idle memory"):
            totals = [r for r in rs if r["metric"] == "idle_memory"]
            for r in totals:
                print(f"  {workload:28} {app:5} pss {r.get('pss_kib')} KiB rss {r.get('rss_kib')} KiB processes {r.get('processes')}")
        elif workload.startswith("idle cpu"):
            for r in rs:
                print(f"  {workload:28} {app:5} {r['cpu_seconds']} CPU s over {r['window_s']} s")
        else:
            print(f"  {workload:28} {app:5} " + json.dumps({k: v for k, v in rs[0].items() if isinstance(v, dict)}))


if __name__ == "__main__":
    sys.exit(main())
