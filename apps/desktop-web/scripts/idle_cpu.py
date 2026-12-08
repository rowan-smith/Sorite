#!/usr/bin/env python3
"""004K: where idle CPU goes, per process and per thread.

For each variant, launches BINARY on a workspace with one small Rust file
open, waits SETTLE seconds, then counts user+system CPU ticks of every
thread in the app's process tree over WINDOW seconds (from
/proc/PID/task/TID/stat). Threads are grouped by process name and thread
name, with digits stripped so that worker pools add up. Variants select
the app's `--diag` switches and environment.

Usage: idle_cpu.py BINARY [--runs 3] [--settle 5] [--window 10] [--functions 40]
                          [--variant NAME=DIAG[:ENV=V,...]] ...
Without --variant a default set is measured. Prints JSON lines.
"""
import argparse
import json
import os
import re
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

DEFAULT_VARIANTS = [
    "default=",
    "no-blink=no-blink",
    "no-focus=no-focus",
    "no-blink-active-gutter=no-blink,no-active-line,no-gutter",
    "no-editor=no-editor",
    "blank=blank",
    "dmabuf-off=:WEBKIT_DISABLE_DMABUF_RENDERER=1",
    "dmabuf-off-no-blink=no-blink:WEBKIT_DISABLE_DMABUF_RENDERER=1",
    "dmabuf-off-blank=blank:WEBKIT_DISABLE_DMABUF_RENDERER=1",
]


def tree(root: int) -> list[int]:
    kids: dict[int, list[int]] = {}
    for d in Path("/proc").iterdir():
        if d.name.isdigit():
            try:
                ppid = int((d / "stat").read_text().rsplit(")", 1)[1].split()[1])
                kids.setdefault(ppid, []).append(int(d.name))
            except (OSError, ValueError, IndexError):
                pass
    out, stack = [], [root]
    while stack:
        p = stack.pop()
        out.append(p)
        stack.extend(kids.get(p, []))
    return out


def thread_ticks(pids: list[int]) -> dict[tuple[int, int], tuple[str, str, int]]:
    out = {}
    for pid in pids:
        try:
            pname = Path(f"/proc/{pid}/comm").read_text().strip()
            for t in Path(f"/proc/{pid}/task").iterdir():
                try:
                    stat = (t / "stat").read_text()
                    tname = stat[stat.index("(") + 1:stat.rindex(")")]
                    f = stat.rsplit(")", 1)[1].split()
                    out[(pid, int(t.name))] = (pname, tname, int(f[11]) + int(f[12]))
                except (OSError, ValueError):
                    pass
        except OSError:
            pass
    return out


def measure(binary: str, diag: str, env: dict, ws: Path, cfg: Path, settle: float, window: float) -> dict:
    cmd = [binary, "--config", str(cfg)]
    if diag:
        cmd += ["--diag", diag]
    cmd.append(str(ws / "small.rs"))
    proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
    try:
        time.sleep(settle)
        before = thread_ticks(tree(proc.pid))
        time.sleep(window)
        after = thread_ticks(tree(proc.pid))
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
    hz = os.sysconf("SC_CLK_TCK")
    groups: dict[str, float] = {}
    procs: dict[str, float] = {}
    for key, (pname, tname, ticks) in after.items():
        delta = (ticks - before.get(key, (pname, tname, 0))[2]) / hz
        g = f"{pname}/{re.sub(r'[0-9]+', '#', tname)}"
        groups[g] = groups.get(g, 0) + delta
        procs[pname] = procs.get(pname, 0) + delta
    return {"cpu_s": sum(procs.values()), "processes": procs, "threads": groups}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--settle", type=float, default=5)
    ap.add_argument("--window", type=float, default=10)
    ap.add_argument("--variant", action="append", default=[])
    ap.add_argument("--functions", type=int, default=40, help="size of small.rs: N four-line functions")
    a = ap.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        ws = Path(tmp) / "ws"
        ws.mkdir()
        (ws / "small.rs").write_text("".join(f"fn f{i}(x: u32) -> u32 {{\n    x + {i}\n}}\n\n" for i in range(a.functions)))
        for spec in a.variant or DEFAULT_VARIANTS:
            name, _, rest = spec.partition("=")
            diag, _, envs = rest.partition(":")
            env = dict(os.environ)
            for kv in filter(None, envs.split(",")):
                k, _, v = kv.partition("=")
                env[k] = v
            runs = [measure(a.binary, diag, env, ws, Path(tmp) / f"cfg-{name}-{i}", a.settle, a.window)
                    for i in range(a.runs)]
            med = lambda xs: statistics.median(xs) if xs else 0.0
            keys = sorted({k for r in runs for k in r["threads"]})
            threads = {k: round(med([r["threads"].get(k, 0.0) for r in runs]), 2) for k in keys}
            print(json.dumps({
                "variant": name, "diag": diag, "env": envs, "runs": a.runs, "window_s": a.window,
                "cpu_s_median": round(med([r["cpu_s"] for r in runs]), 2),
                "cpu_s_all": [round(r["cpu_s"], 2) for r in runs],
                "processes": {k: round(med([r["processes"].get(k, 0.0) for r in runs]), 2)
                              for k in sorted({k for r in runs for k in r["processes"]})},
                "top_threads": dict(sorted(((k, v) for k, v in threads.items() if v >= 0.02),
                                           key=lambda kv: -kv[1])[:12]),
            }), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
