#!/usr/bin/env python3
"""Hours of use in a real window, and what the program keeps (ADR 0119).

Runs `sorite --perf-workload soakMINUTES` over a folder made for it: large
files switched and edited, many files opened and closed, a search, terminal
output, another folder and back, then a pause. After each round the process
is looked at from outside: memory in use and its highest value, threads, open
files, programs it started, the processor time of the allocator's own threads, and how often threads waited.
Between rounds some files of the other folder change, so that its index has
work to do.

Usage (Linux, a display or xvfb-run):
  soak.py --app PATH --minutes N --out FILE [--files N]
  soak.py --summary FILE [FILE ...]

One JSON object per line in FILE. Figures are advisory and never a gate.
Standard library only.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def folders():
    """The generated folders of the window workloads."""
    path = ROOT / "apps/desktop-web/scripts/workloads.py"
    spec = importlib.util.spec_from_file_location("workloads", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def programs(pid: int) -> int:
    """How many programs run below `pid`."""
    parents: dict[int, list[int]] = {}
    for entry in Path("/proc").iterdir():
        if entry.name.isdigit():
            try:
                fields = (entry / "stat").read_text().rsplit(")", 1)[1].split()
            except OSError:
                continue
            parents.setdefault(int(fields[1]), []).append(int(entry.name))
    below, todo = 0, [pid]
    while todo:
        children = parents.get(todo.pop(), [])
        below += len(children)
        todo += children
    return below


def look(pid: int) -> dict:
    """One process as Linux shows it."""
    out: dict = {}
    for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
        key, _, rest = line.partition(":")
        if key in ("Pss", "Rss", "Private_Dirty", "Anonymous"):
            out[key.lower() + "_mib"] = round(int(rest.split()[0]) / 1024, 1)
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        key, _, rest = line.partition(":")
        if key == "VmHWM":
            out["highest_mib"] = round(int(rest.split()[0]) / 1024, 1)
        elif key == "Threads":
            out["threads"] = int(rest)
    out["open_files"] = len(os.listdir(f"/proc/{pid}/fd"))
    out["programs"] = programs(pid)
    tick = os.sysconf("SC_CLK_TCK")
    allocator = total = switches = 0
    for task in Path(f"/proc/{pid}/task").iterdir():
        try:
            stat = (task / "stat").read_text()
            status = (task / "status").read_text()
        except OSError:
            continue
        name = stat[stat.index("(") + 1 : stat.rindex(")")]
        fields = stat[stat.rindex(")") + 2 :].split()
        if name.startswith("jemalloc"):
            allocator += int(fields[11]) + int(fields[12])
        for line in status.splitlines():
            if line.startswith("voluntary_ctxt_switches"):
                switches += int(line.split()[1])
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    total = int(fields[11]) + int(fields[12])
    out["cpu_s"] = total / tick
    out["allocator_cpu_s"] = allocator / tick
    # Of the threads alive now.
    out["waits"] = switches
    return out


def run(app: str, minutes: int, out: Path, files: int) -> int:
    kit = folders()
    tmp = Path(tempfile.mkdtemp(prefix="soak-"))
    try:
        ws = tmp / "ws"
        kit.make_folder(ws)
        for i in range(files):
            d = tmp / "ws2" / f"part{i // 100:03}"
            d.mkdir(exist_ok=True)
            (d / f"unit{i:05}.rs").write_text(kit.rust_file(i, 60))
        cfg = tmp / "cfg"
        kit.make_config(cfg, ws, kit.Provider(1), True)
        env = {**os.environ, "SORITE_CONFIG_DIR": str(cfg)}
        proc = subprocess.Popen(
            [app, "--perf-workload", f"soak{minutes}", str(ws)],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env,
        )
        errors: list[str] = []
        threading.Thread(target=lambda: errors.extend(proc.stderr), daemon=True).start()
        rounds, now, ok = 0, {}, False
        with out.open("w") as to:
            for line in proc.stdout:
                if not line.startswith("{"):
                    continue
                said = json.loads(line)
                if said.get("progress") == "round":
                    now = look(proc.pid)
                elif said.get("metric") == "soak":
                    rounds += 1
                    to.write(json.dumps({"round": rounds, "seconds": said["seconds"], **now, "steps": said["steps"]}) + "\n")
                    to.flush()
                    for i in range(rounds % 7, files, 97):
                        path = tmp / "ws2" / f"part{i // 100:03}" / f"unit{i:05}.rs"
                        path.write_text(kit.rust_file(i + rounds * 100_000, 60))
                elif said.get("metric") == "workload":
                    ok = said["ok"]
                    to.write(json.dumps({"end": ok, "error": said["error"], "seconds": said["total_ms"] / 1000}) + "\n")
            code = proc.wait()
            if not ok or code:
                to.write(json.dumps({"end": False, "exit": code, "stderr": errors[-20:]}) + "\n")
        return 0 if ok and code == 0 else 1
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def summary(path: Path) -> str:
    rows = [json.loads(line) for line in path.read_text().splitlines()]
    end = [r for r in rows if "end" in r]
    rows = [r for r in rows if "round" in r]
    if not rows:
        return f"{path.name}: no round was completed, end {end}"
    part = max(1, len(rows) // 10)
    lines = [f"{path.name}: {len(rows)} rounds in {rows[-1]['seconds'] / 60:.0f} min, end {end}"]
    # The first rounds fill caches.
    first, last = rows[part : 2 * part] or rows, rows[-part:]
    for key in ("pss_mib", "anonymous_mib", "highest_mib", "threads", "open_files", "programs"):
        if key not in rows[-1]:
            continue
        a, b = (statistics.median(r[key] for r in x) for x in (first, last))
        lines.append(f"  {key}: {a:g} early, {b:g} at the end")
    lines.append(f"  processor {rows[-1]['cpu_s']:.0f} s, allocator threads {rows[-1]['allocator_cpu_s']:.1f} s")
    for step in rows[-1]["steps"]:
        a, b = (statistics.median(r["steps"][step]["p95_ms"] for r in x) for x in (first, last))
        lines.append(f"  {step} p95: {a:.1f} ms early, {b:.1f} ms at the end")
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--app")
    ap.add_argument("--minutes", type=int, default=180)
    ap.add_argument("--files", type=int, default=3000)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--summary", type=Path, nargs="+")
    a = ap.parse_args()
    if a.summary:
        for path in a.summary:
            print(summary(path))
        return 0
    if not a.app or not a.out:
        ap.error("--app and --out, or --summary")
    return run(a.app, a.minutes, a.out, a.files)


if __name__ == "__main__":
    sys.exit(main())
