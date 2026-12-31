#!/usr/bin/env python3
"""Private memory and heaps of a program on Windows over time (P4H-019).

Private memory that rises can be a leak, or memory that was given back and
that the heap keeps for later. From outside both look the same. This starts a
program and, again and again, writes down

- its private memory, as the task manager shows it;
- what its heaps have taken from the system, and what of that is free
  (`cdb`, `!heap -s`).

The debugger is Microsoft's (Debugging Tools for Windows); it only looks, and
nothing is added to the program. "Not free" is not the same as "in use": the
heap keeps blocks of common sizes ready and does not call them free. Which
blocks are in use nothing tells on the runners' Windows. `umdh` listed 778 of
some ten thousand blocks and no caller, `!heap -stat` and `!heap -p -h` printed
no block at all, `!ext.heap -stat` an empty table (2026-12-31).

Usage (Windows):
  windows_heap.py --out FOLDER --every SECONDS -- PROGRAM [ARG...]

Standard library only.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

TOOLS = Path(r"C:\Program Files (x86)\Windows Kits\10\Debuggers\x64")
SYMBOLS = r"srv*C:\symbols*https://msdl.microsoft.com/download/symbols"


def heaps(text: str) -> dict[str, tuple[int, int]]:
    """From `!heap -s`, for each heap what it has taken and what of that is
    free, in KiB. The columns are address, flags, reserved, committed, virtual,
    free, and some not used here. A heap listed twice counts once."""
    rows = re.findall(r"^([0-9a-f]{8,16}) [0-9a-f]{8}\s+\d+\s+(\d+)\s+\d+\s+(\d+)\s", text, re.M)
    return {at: (int(taken), int(free)) for at, taken, free in rows}


def ask(*argv: str, seconds: float = 300) -> str:
    env = os.environ | {"_NT_SYMBOL_PATH": SYMBOLS + os.environ.get("SORITE_SYMBOLS", "")}
    done = subprocess.run(argv, capture_output=True, text=True, errors="replace", timeout=seconds, env=env)
    return done.stdout + done.stderr


def private_kib(pid: int) -> int | None:
    text = ask("powershell", "-NoProfile", "-Command", f"(Get-Process -Id {pid}).PrivateMemorySize64").strip()
    return int(text) // 1024 if text.isdigit() else None


def watch(command: list[str], out: Path, every: float) -> int:
    out.mkdir(parents=True)
    # Beside the program: its own symbols.
    os.environ.setdefault("SORITE_SYMBOLS", ";" + str(Path(command[0]).resolve().parent))
    looks = 0
    with (out / "program.txt").open("w") as log, (out / "heap.jsonl").open("w") as rows:
        program = subprocess.Popen(command, stdout=log, stderr=log)
        started = time.monotonic()
        while True:
            try:
                program.wait(every)
                break
            except subprocess.TimeoutExpired:
                pass
            row = {"seconds": round(time.monotonic() - started), "private_kib": private_kib(program.pid)}
            # Looks only; the program goes on when the debugger is gone.
            text = ask(str(TOOLS / "cdb.exe"), "-pv", "-p", str(program.pid), "-c", "!heap -s;qd")
            found = heaps(text)
            # As it was printed, should this script read it wrongly.
            (out / f"heaps-{looks:03}.txt").write_text(text)
            looks += 1
            row |= {"heaps": len(found) or None, "taken_kib": sum(t for t, _ in found.values()),
                    "free_kib": sum(f for _, f in found.values())}
            rows.write(json.dumps(row) + "\n")
            rows.flush()
            print(json.dumps(row), flush=True)
    return program.returncode


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--every", type=float, default=300)
    parser.add_argument("command", nargs="+")
    args = parser.parse_args()
    if missing := [t for t in ("cdb.exe",) if not (TOOLS / t).exists()]:
        parser.error(f"{', '.join(missing)} not found in {TOOLS}")
    return watch(args.command, args.out, args.every)


if __name__ == "__main__":
    sys.exit(main())
