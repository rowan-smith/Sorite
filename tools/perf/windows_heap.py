#!/usr/bin/env python3
"""Memory in use and memory kept, of a program on Windows (P4H-019).

Private memory that rises can be a leak, or memory that was given back and
that the heap keeps for later. From outside both look the same. This starts a
program and, again and again, writes down

- its private memory, as the task manager shows it;
- what its heaps have taken from the system, and what of that is free
  (`cdb`, `!heap -s`);
- what of it is in use, by the size of the blocks (`!ext.heap -p -h`, every
  block of every heap), and at the end which sizes became more. Blocks that the heap
  keeps ready for one size do not count as in use here, and do not count as
  free above.

The debugger is Microsoft's (Debugging Tools for Windows); it only looks, and
nothing is added to the program. `umdh`, which names the calls behind every
allocation, was tried first: on the runners' Windows it listed 778 of some
ten thousand blocks and no call at all, so it is not used. `!heap -stat` was
second: there it prints the table of `!heap -s` once more, unless it is asked of
`ext.dll` by name, which also has what `!heap -p` used to be.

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


def sizes(text: str) -> dict[int, int]:
    """Blocks in use by their size. From `-p -h`: address, two sizes in units,
    flags, address and size for the program, state; a line with a star is a
    larger block that the ones below it are cut from. Without such lines from
    `-stat -h`: size, blocks, all bytes."""
    each = re.findall(
        r"^\s+[0-9a-f]{8,16} [0-9a-f]{4,} [0-9a-f]{4,}\s+\[\w+\]\s+[0-9a-f]{8,16}\s+([0-9a-f]+) - \(busy", text, re.M
    )
    found = [(int(size, 16), 1) for size in each] or [
        (int(size, 16), int(blocks, 16))
        for size, blocks, total in re.findall(r"^\s+([0-9a-f]+)\s+([0-9a-f]+)\s+-\s+([0-9a-f]+)\s+\([\d.]+\)", text, re.M)
        if int(size, 16) * int(blocks, 16) == int(total, 16)
    ]
    out: dict[int, int] = {}
    for size, blocks in found:
        out[size] = out.get(size, 0) + blocks
    return out


def grown(before: dict[int, int], after: dict[int, int]) -> list[tuple[int, int, int]]:
    """Sizes of which more is in use, the most bytes first: size, blocks
    more, bytes more."""
    more = [(size, n - before.get(size, 0), size * (n - before.get(size, 0))) for size, n in after.items()]
    return sorted((m for m in more if m[2] > 0), key=lambda m: -m[2])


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
    seen: list[dict[int, int]] = []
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
            look = lambda *what: ask(str(TOOLS / "cdb.exe"), "-pv", "-p", str(program.pid), "-c", ";".join([*what, "qd"]))
            text = look("!heap -s")
            found = heaps(text)
            ways = [f"!ext.heap {how}" for at in found for how in (f"-p -h {at}", f"-stat -h {at} -grp S 4000")]
            listed = look(*ways) if ways else ""
            # As it was printed, should this script read it wrongly. Every
            # block is a line, so only the first list is kept.
            (out / f"heaps-{len(seen):03}.txt").write_text(text)
            if not seen:
                (out / "blocks-000.txt").write_text(listed)
            row |= {"heaps": len(found) or None, "taken_kib": sum(t for t, _ in found.values()),
                    "free_kib": sum(f for _, f in found.values())}
            blocks = sizes(listed)
            seen.append(blocks)
            row |= {"in_use_kib": round(sum(s * n for s, n in blocks.items()) / 1024, 1) if blocks else None,
                    "blocks": sum(blocks.values()) or None}
            rows.write(json.dumps(row) + "\n")
            rows.flush()
            print(json.dumps(row), flush=True)
    # The first looks are at a program that still fills its caches.
    if len(seen) >= 3 and all((seen[len(seen) // 4], seen[-1])):
        print(f"\nIn use at look {len(seen) - 1}, more than at look {len(seen) // 4}:")
        for size, blocks, total in grown(seen[len(seen) // 4], seen[-1])[:25]:
            print(f"  {total:8} bytes: {blocks} blocks of {size}")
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
