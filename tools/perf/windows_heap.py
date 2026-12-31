#!/usr/bin/env python3
"""Memory in use and memory kept, of a program on Windows (P4H-019).

Private memory that rises can be a leak, or memory that was given back and
that the heap keeps for later. From outside both look the same. This starts a
program and, again and again, writes down

- its private memory, as the task manager shows it;
- what its heaps have taken from the system, and what of that is free
  (`cdb`, `!heap -s`);
- with `--stacks`, every allocation in use with the calls that made it
  (`umdh`), and at the end which of them became more.

The tools are Microsoft's Debugging Tools for Windows; nothing is added to
the program. `--stacks` has Windows remember the calls of every allocation.
That makes the program larger and slower, so its private memory says nothing
about an ordinary run. Compare the sum of what is in use.

Usage (Windows, an administrator for --stacks):
  windows_heap.py --out FOLDER --every SECONDS [--stacks] -- PROGRAM [ARG...]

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


def heaps(text: str) -> dict | None:
    """The sums of `!heap -s` in KiB: address, flags, reserved, committed,
    virtual, free, and columns not used here."""
    rows = re.findall(r"^[0-9a-f]{8,16} [0-9a-f]{8}\s+(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s", text, re.M)
    if not rows:
        return None
    return {"heaps": len(rows), "taken_kib": sum(int(r[1]) for r in rows), "free_kib": sum(int(r[3]) for r in rows)}


def in_use(text: str) -> dict | None:
    """The sums of one `umdh` listing. Its numbers are hexadecimal."""
    rows = re.findall(r"^([0-9A-Fa-f]+) bytes in 0x([0-9A-Fa-f]+) allocations", text, re.M)
    if not rows:
        return None
    return {"in_use_kib": round(sum(int(r[0], 16) for r in rows) / 1024, 1), "allocations": sum(int(r[1], 16) for r in rows)}


def grown(text: str) -> list[dict]:
    """The entries of `umdh -d` that became more, the largest first. With
    `-d` the numbers are decimal."""
    head = re.compile(r"^([+-])\s*(\d+)\s*\(\s*(\d+)\s*-\s*(\d+)\)\s*(\d+) allocs\s+(BackTrace\w+)", re.M)
    count = re.compile(r"^([+-])\s*(\d+)\s*\(\s*\d+\s*-\s*\d+\)\s+BackTrace\w+\s+allocations", re.M)
    marks = list(head.finditer(text))
    out = []
    for mark, end in zip(marks, [m.start() for m in marks[1:]] + [len(text)]):
        rest = text[mark.end() : end]
        more = count.search(rest)
        calls = [line.strip() for line in rest.splitlines() if "!" in line]
        if mark[1] == "+":
            out.append({"bytes": int(mark[2]), "blocks": int(more[1] + more[2]) if more else None, "trace": mark[6], "calls": calls})
    return sorted(out, key=lambda g: -g["bytes"])


def ask(*argv: str, seconds: float = 300) -> str:
    env = os.environ | {"_NT_SYMBOL_PATH": SYMBOLS + os.environ.get("SORITE_SYMBOLS", "")}
    done = subprocess.run(argv, capture_output=True, text=True, errors="replace", timeout=seconds, env=env)
    return done.stdout + done.stderr


def private_kib(pid: int) -> int | None:
    text = ask("powershell", "-NoProfile", "-Command", f"(Get-Process -Id {pid}).PrivateMemorySize64").strip()
    return int(text) // 1024 if text.isdigit() else None


def watch(command: list[str], out: Path, every: float, stacks: bool) -> int:
    out.mkdir(parents=True)
    image = Path(command[0]).name
    if stacks:
        print(ask(str(TOOLS / "gflags.exe"), "/i", image, "+ust"), flush=True)
    # Beside the program: its own symbols.
    os.environ.setdefault("SORITE_SYMBOLS", ";" + str(Path(command[0]).resolve().parent))
    listings: list[Path] = []
    try:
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
                (out / "heaps.txt").write_text(text)
                row |= heaps(text) or {"heaps": None}
                if stacks:
                    listing = out / f"use-{len(listings):03}.txt"
                    said = ask(str(TOOLS / "umdh.exe"), f"-p:{program.pid}", f"-f:{listing}")
                    if listing.exists():
                        listings.append(listing)
                        row |= in_use(listing.read_text(errors="replace")) or {"in_use_kib": None}
                    else:
                        row["umdh"] = said[-500:]
                rows.write(json.dumps(row) + "\n")
                rows.flush()
                print(json.dumps(row), flush=True)
    finally:
        if stacks:
            ask(str(TOOLS / "gflags.exe"), "/i", image, "-ust")
    # The first listing is of a program that still fills its caches.
    if len(listings) >= 3:
        first = listings[len(listings) // 4]
        ask(str(TOOLS / "umdh.exe"), "-d", str(first), str(listings[-1]), f"-f:{out / 'grown.txt'}", seconds=1800)
        text = (out / "grown.txt").read_text(errors="replace") if (out / "grown.txt").exists() else ""
        print(f"\nMore in use in {listings[-1].name} than in {first.name}:")
        for g in grown(text)[:25]:
            print(f"\n+{g['bytes']} bytes in {g['blocks']} blocks more, {g['trace']}")
            print("\n".join("    " + call for call in g["calls"][:24]))
    for listing in listings[1:-1]:
        listing.unlink()
    return program.returncode


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--every", type=float, default=300)
    parser.add_argument("--stacks", action="store_true")
    parser.add_argument("command", nargs="+")
    args = parser.parse_args()
    if missing := [t for t in ("cdb.exe", "umdh.exe", "gflags.exe") if not (TOOLS / t).exists()]:
        parser.error(f"{', '.join(missing)} not found in {TOOLS}")
    return watch(args.command, args.out, args.every, args.stacks)


if __name__ == "__main__":
    sys.exit(main())
