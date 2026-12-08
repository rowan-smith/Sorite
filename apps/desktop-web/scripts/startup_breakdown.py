#!/usr/bin/env python3
"""004K: startup cost by stage.

Stages, each launched RUNS times with a fresh configuration directory:

  bare-wry     examples/bare_wry: tao + Wry + a static page, no Tauri
  tauri-blank  the candidate with --diag blank: Tauri, the core, the full
               JS bundle and the bridge handshake, then an empty page
  workbench    --diag no-editor: React workbench (file list, status bar),
               no editor mounted
  codemirror   --diag no-spans with a file: editor mounted on the document
               from the core, no syntax highlighting
  full         the candidate as shipped, with a file open

`ready` is two animation frames after the stage's last DOM change, as in
`--perf-startup`. Medians of every mark the stage prints, plus PSS of the
process tree at ready. Prints JSON lines.

Usage: startup_breakdown.py APP_BINARY BARE_BINARY [--runs 5] [--env K=V ...]
"""
import argparse
import json
import os
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path


def run(cmd: list[str], env: dict) -> dict | None:
    try:
        out = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=120).stdout
    except subprocess.TimeoutExpired:
        return None
    for line in out.splitlines():
        if line.startswith("{") and '"startup"' in line:
            return json.loads(line)
    return None


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("app")
    ap.add_argument("bare")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--label", default="")
    a = ap.parse_args()
    env = dict(os.environ)
    for kv in a.env:
        k, _, v = kv.partition("=")
        env[k] = v
    with tempfile.TemporaryDirectory() as tmp:
        ws = Path(tmp) / "ws"
        ws.mkdir()
        f = ws / "small.rs"
        f.write_text("".join(f"fn f{i}(x: u32) -> u32 {{\n    x + {i}\n}}\n\n" for i in range(40)))
        stages = {
            "bare-wry": lambda c: [a.bare],
            "tauri-blank": lambda c: [a.app, "--config", c, "--perf-startup", "--diag", "blank", str(ws)],
            "workbench": lambda c: [a.app, "--config", c, "--perf-startup", "--diag", "no-editor", str(f)],
            "codemirror": lambda c: [a.app, "--config", c, "--perf-startup", "--diag", "no-spans", str(f)],
            "full": lambda c: [a.app, "--config", c, "--perf-startup", str(f)],
        }
        for name, cmd in stages.items():
            results = [r for i in range(a.runs) if (r := run(cmd(str(Path(tmp) / f"cfg-{name}-{i}")), env))]
            keys = sorted({k for r in results for k, v in r.items() if k.endswith("_ms") or k == "pss_kib"})
            med = {k: round(statistics.median([r[k] for r in results if r.get(k) is not None]), 1)
                   for k in keys if any(r.get(k) is not None for r in results)}
            print(json.dumps({"label": a.label, "stage": name, "runs": len(results), **med,
                              "ready_ms_all": [r.get("ready_ms") for r in results]}), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
