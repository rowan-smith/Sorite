#!/usr/bin/env python3
"""Runs one agent command and measures it (P4H-018).

    supervise.py --out DIR --seconds N -- COMMAND [ARG...]

Part of the trial runner (bench.py). It is a file of its own because it
also runs inside the container of a trial, where nothing else of the
benchmark may be: it knows no tasks and no answers. In DIR it leaves the
command's output, ``transcript.log``, and what was measured, ``run.json``.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

SAMPLE_SECONDS = 0.5
OUTPUT_LIMIT = 4 * 1024 * 1024


class Sampler(threading.Thread):
    """Peak memory and CPU time of a process tree (Linux `/proc`; other
    systems report nothing rather than a guess). PSS shares pages among
    their users, so a tree's sum counts them once. Children are found by
    parent, so one that detaches from the tree is not counted."""

    def __init__(self, pid: int):
        super().__init__(daemon=True)
        self.pid, self.stop = pid, threading.Event()
        self.peak_kib, self.samples, self.missed = 0, 0, 0
        self.cpu: dict[tuple[int, str], int] = {}

    def read(self) -> None:
        parents, ticks = {}, {}
        for entry in Path("/proc").iterdir():
            if not entry.name.isdigit():
                continue
            try:
                fields = (entry / "stat").read_text().rsplit(")", 1)[1].split()
            except (OSError, IndexError):
                continue
            pid = int(entry.name)
            parents.setdefault(int(fields[1]), []).append(pid)
            ticks[pid] = (fields[19], int(fields[11]) + int(fields[12]))
        tree, todo = [], [self.pid]
        while todo:
            pid = todo.pop()
            if pid in ticks:
                tree.append(pid)
                todo.extend(parents.get(pid, []))
        total = 0
        for pid in tree:
            start, used = ticks[pid]
            self.cpu[(pid, start)] = used
            try:
                rollup = Path(f"/proc/{pid}/smaps_rollup").read_text()
                total += int(re.search(r"^Pss:\s+(\d+)", rollup, re.M)[1])
            except (OSError, TypeError):
                self.missed += 1
        if tree:
            self.samples += 1
            self.peak_kib = max(self.peak_kib, total)

    def run(self) -> None:
        if not Path("/proc/self/smaps_rollup").exists():
            return
        while not self.stop.is_set():
            self.read()
            self.stop.wait(SAMPLE_SECONDS)

    def result(self) -> dict:
        self.stop.set()
        self.join()
        if not self.samples:
            return {"peak_pss_kib": None, "cpu_seconds": None, "samples": 0, "unread_processes": self.missed}
        hz = os.sysconf("SC_CLK_TCK")
        return {
            "peak_pss_kib": self.peak_kib,
            "cpu_seconds": round(sum(self.cpu.values()) / hz, 2),
            "samples": self.samples,
            "unread_processes": self.missed,
        }


def supervised(argv: list[str], cwd: Path, seconds: float, log: Path) -> dict:
    """Run `argv` in its own process group; end the group at the limit."""
    started = time.monotonic()
    options = {} if os.name == "nt" else {"start_new_session": True}
    with open(log, "wb") as out:
        child = subprocess.Popen(argv, cwd=cwd, stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT, **options)
        sampler = Sampler(child.pid)
        sampler.start()
        ended = "exited"
        try:
            child.wait(timeout=seconds)
        except subprocess.TimeoutExpired:
            ended = "time limit"
        used = sampler.result()
        # Whatever it left running in its group goes too.
        if os.name == "nt":
            child.kill()
        else:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        child.wait()
    return {"ended": ended, "exit": child.returncode, "seconds": round(time.monotonic() - started, 2), "resources": used}


def cut(log: Path) -> bool:
    """Keep the start of an output; whether anything was dropped."""
    if log.stat().st_size <= OUTPUT_LIMIT:
        return False
    with open(log, "r+b") as f:
        f.truncate(OUTPUT_LIMIT)
    return True


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--seconds", type=float, required=True)
    parser.add_argument("agent", nargs="+")
    args = parser.parse_args(argv)
    run = supervised(args.agent, Path.cwd(), args.seconds, args.out / "transcript.log")
    (args.out / "run.json").write_text(json.dumps(run) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
