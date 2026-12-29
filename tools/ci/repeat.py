#!/usr/bin/env python3
"""Run one command many times and keep what it says when it fails.

For failures seen once and not explained (P4H-014): each pass prints a
line, each failure its whole output, and the summary how often it failed.
It ends with an error when any pass failed, so nothing is hidden by the
passes around it. It repeats a command; it never tries again to get a pass.

Usage:
  repeat.py --times N [--minutes M] [--expect TEXT] -- COMMAND [ARG ...]

`--minutes` starts no further pass after that long. `--expect` is text every
pass has to print, such as "1 passed", so that a filter that matches no test
is a failure. Standard library only.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
import time


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--times", type=int, required=True)
    ap.add_argument("--minutes", type=float, default=30)
    ap.add_argument("--expect", default="")
    ap.add_argument("command", nargs=argparse.REMAINDER)
    a = ap.parse_args(argv)
    command = a.command[1:] if a.command[:1] == ["--"] else a.command
    if not command or a.times < 1:
        ap.error("a command, and at least one time")
    start, took, failed = time.monotonic(), [], []
    for n in range(1, a.times + 1):
        if took and time.monotonic() - start > a.minutes * 60:
            break
        begun = time.monotonic()
        done = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        took.append(time.monotonic() - begun)
        text = done.stdout.decode("utf-8", "replace")
        if done.returncode == 0 and a.expect in text:
            continue
        failed.append(n)
        why = f"exit {done.returncode}" if done.returncode else f"`{a.expect}` is not in its output"
        print(f"--- pass {n}: {why} after {took[-1]:.1f} s\n{text}\n---", flush=True)
    said = f"{len(failed)} of {len(took)} failed"
    if failed:
        said += f" (passes {', '.join(map(str, failed))})"
    print(f"{said}; {min(took):.1f} to {max(took):.1f} s each: {' '.join(command)}", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
