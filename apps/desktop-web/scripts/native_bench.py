#!/usr/bin/env python3
"""004K: the WebView candidate's self-reported benchmarks, on any OS.

Runs the measurements the app reports by itself (no /proc needed), so the
same script works on Windows, macOS and Linux:

  startup   --perf-startup by stage: bare Wry example (if given), --diag
            blank, --diag no-editor, --diag no-spans, full (RUNS each)
  typing    --perf-typing 300 on a 100 KB and a 900 KB Rust file (3 each):
            keystroke to next animation frame, JS transaction, IPC round trip
  bridge    --perf-bridge: open latency by size, edit+undo, open/close cycles

Memory and idle CPU need OS tools; see the native benchmark instructions in
docs/docs/development/native-benchmarks.md. Prints one JSON object per
measurement, the first describing the machine. Standard library only.

Usage: native_bench.py APP [--bare BARE] [--runs 10] [--env K=V ...] [--app-arg ARG ...]
                           [--only startup,typing,bridge] [--label TEXT]
"""
import argparse
import json
import math
import os
import platform
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

RUST_UNIT = """/// Generated sample {i}.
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


def rust_file(path: Path, target: int) -> None:
    out, i = [], 0
    size = 0
    while size < target:
        unit = RUST_UNIT.format(i=i)
        out.append(unit)
        size += len(unit)
        i += 1
    path.write_text("".join(out), newline="\n")


def run(cmd: list[str], env: dict, timeout: float = 300) -> list[dict]:
    try:
        out = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=timeout).stdout
    except subprocess.TimeoutExpired:
        return [{"error": "timeout", "cmd": cmd[1:]}]
    return [json.loads(l) for l in out.splitlines() if l.startswith("{") and '"metric"' in l]


def machine() -> dict:
    return {"metric": "machine", "platform": platform.platform(), "machine": platform.machine(),
            "processor": platform.processor(), "cpus": os.cpu_count(), "python": platform.python_version()}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("app")
    ap.add_argument("--bare", help="examples/bare_wry binary")
    ap.add_argument("--runs", type=int, default=10)
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--only", default="startup,typing,bridge")
    ap.add_argument("--label", default="")
    ap.add_argument("--app-arg", action="append", default=[],
                    help="extra argument for every app launch, e.g. --app-arg=--renderer --app-arg=software")
    a = ap.parse_args()
    app = [a.app, *a.app_arg]
    env = dict(os.environ)
    for kv in a.env:
        k, _, v = kv.partition("=")
        env[k] = v
    only = set(a.only.split(","))
    emit = lambda r: print(json.dumps({"label": a.label, **r}), flush=True)
    emit(machine())
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        ws = root / "ws"
        ws.mkdir()
        small = ws / "small.rs"
        small.write_text("".join(f"fn f{i}(x: u32) -> u32 {{\n    x + {i}\n}}\n\n" for i in range(40)), newline="\n")
        rust_file(ws / "r100k.rs", 100_000)
        rust_file(ws / "r900k.rs", 900_000)
        n = 0

        def cfg() -> str:
            nonlocal n
            n += 1
            return str(root / f"cfg{n}")

        if "startup" in only:
            stages = {
                "bare-wry": (lambda: [a.bare]) if a.bare else None,
                "tauri-blank": lambda: [*app, "--config", cfg(), "--perf-startup", "--diag", "blank", str(ws)],
                "workbench": lambda: [*app, "--config", cfg(), "--perf-startup", "--diag", "no-editor", str(small)],
                "codemirror": lambda: [*app, "--config", cfg(), "--perf-startup", "--diag", "no-spans", str(small)],
                "full": lambda: [*app, "--config", cfg(), "--perf-startup", str(small)],
            }
            for name, cmd in stages.items():
                if cmd is None:
                    continue
                runs = [r for _ in range(a.runs) for r in run(cmd(), env, 120) if r.get("metric") == "startup"]
                ready = [r["ready_ms"] for r in runs]
                emit({"metric": "startup", "stage": name, "runs": len(runs),
                      "ready_ms_median": statistics.median(ready) if ready else None,
                      "ready_ms_p95": sorted(ready)[math.ceil(len(ready) * 0.95) - 1] if ready else None,
                      "samples": runs})
        if "typing" in only:
            for f in ("r100k.rs", "r900k.rs"):
                for _ in range(3):
                    for r in run([*app, "--config", cfg(), "--perf-typing", "300", str(ws / f)], env):
                        emit({"workload": f"typing {f}", **r})
        if "bridge" in only:
            bws = root / "bridge"
            bws.mkdir()
            rust_file(bws / "r100k.rs", 100_000)
            rust_file(bws / "r900k.rs", 900_000)
            (bws / "t1m.txt").write_text("The quick brown fox jumps over the lazy dog.\n" * 22_000, newline="\n")
            (bws / "t10m.txt").write_text("The quick brown fox jumps over the lazy dog.\n" * 220_000, newline="\n")
            for _ in range(3):
                for r in run([*app, "--config", cfg(), "--perf-bridge", str(bws)], env):
                    emit({"workload": "bridge", **r})
    return 0


if __name__ == "__main__":
    sys.exit(main())
