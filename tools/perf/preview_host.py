#!/usr/bin/env python3
"""P4H-008: what the preview host costs by itself, without the workbench.

Starts the host several times with one Markdown page, as the workbench
does, and prints one JSON report:

    greeting_ms   from the start of the program to its greeting (the
                  program is loaded, the engine's sandbox was checked)
    page_ms       from the start of the program to the page being loaded
    idle          processor time of the host and its engine's processes in
                  each window after the page was loaded, in ms per second

The first start is listed apart: the system has not read the engine yet.
Nothing is a limit; a hosted runner is a virtual machine.

Needs a display (on Linux `xvfb-run -a dbus-run-session --`: without a
session bus GTK starts one itself, which takes longer than the page) and
psutil on Windows and macOS.

    python3 tools/perf/preview_host.py apps/preview-host/target/release/sorite-preview-host
"""

from __future__ import annotations

import argparse
import json
import os
import statistics
import subprocess
import sys
import time

from preview_reclamation import LINUX, tree

#: Seconds after the page was loaded at which processor time is read.
WINDOWS = [0, 2, 6, 12, 32]

THEME = {
    "background": "#1e1e1e", "foreground": "#dddddd", "muted": "#888888", "link": "#6699ff",
    "code_background": "#222222", "border": "#333333", "current": "#2a2a2a",
    "font_size": 13.0, "dark": True,
}


def messages() -> str:
    page = '<h1 data-src="0">Title</h1>' + "".join(
        f'<p data-src="{i * 40 + 10}">Paragraph {i} with some text in it.</p>' for i in range(60)
    )
    return "".join(json.dumps(m) + "\n" for m in (
        {"t": "Place", "parent": None, "x": 0, "y": 0, "width": 640, "height": 720},
        {"t": "Visible", "shown": True},
        {"t": "Show", "generation": 1, "html": page, "theme": THEME, "reveal": None},
    ))


def cpu_ms(root: int) -> dict[int, float]:
    """Processor time of each process of the host's tree."""
    out = {}
    for pid in tree(root):
        try:
            if LINUX:
                # Ticks, not the threads' finer clocks: those lose the
                # time of a thread that has ended.
                with open(f"/proc/{pid}/stat") as stat:
                    fields = stat.read().rsplit(")", 1)[1].split()
                out[pid] = (int(fields[11]) + int(fields[12])) * 1000 / os.sysconf("SC_CLK_TCK")
            else:
                import psutil
                t = psutil.Process(pid).cpu_times()
                out[pid] = (t.user + t.system) * 1000
        except Exception as e:  # a process that ended, or that is refused
            print(f"process {pid} not read: {e}", file=sys.stderr)
    return out


def start(binary: str, idle: bool) -> dict:
    began = time.perf_counter()
    host = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    assert host.stdin and host.stdout
    out: dict = {}
    try:
        host.stdin.write(messages())
        host.stdin.flush()
        for line in host.stdout:
            message = json.loads(line)
            at = (time.perf_counter() - began) * 1000
            if message["t"] == "Hello":
                if message["sandbox"]["s"] != "Enforced":
                    sys.exit(f"the host refused: {line}")
                out["greeting_ms"] = round(at, 1)
            elif message["t"] == "Ready":
                out["page_ms"] = round(at, 1)
                break
        if "page_ms" not in out:
            sys.exit("the host ended without showing the page")
        if idle:
            loaded, before, out["idle"] = time.perf_counter(), cpu_ms(host.pid), []
            for a, b in zip(WINDOWS, WINDOWS[1:]):
                time.sleep(max(0.0, loaded + b - time.perf_counter()))
                now = cpu_ms(host.pid)
                used = sum(ms - before.get(pid, 0.0) for pid, ms in now.items())
                out["idle"].append({
                    "seconds": [a, b], "ms_per_s": round(used / (b - a), 2), "processes": len(now),
                })
                before = now
    finally:
        host.stdin.close()
        try:
            host.wait(timeout=10)
        except subprocess.TimeoutExpired:
            host.kill()
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("binary", help="sorite-preview-host")
    parser.add_argument("--starts", type=int, default=12)
    args = parser.parse_args()
    runs = [start(args.binary, False) for _ in range(args.starts)]
    later = runs[1:] or runs
    report = {
        "platform": sys.platform, "first": runs[0], "starts": len(later),
        **{
            key: {
                "median": statistics.median(r[key] for r in later),
                "min": min(r[key] for r in later), "max": max(r[key] for r in later),
            } for key in ("greeting_ms", "page_ms")
        },
        "idle": start(args.binary, True)["idle"],
    }
    print(json.dumps(report, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
