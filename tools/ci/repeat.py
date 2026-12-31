#!/usr/bin/env python3
"""Run one command many times and keep what it says when it fails.

For failures seen once and not explained (P4H-014): each pass prints a
line, each failure its whole output, and the summary how often it failed.
It ends with an error when any pass failed, so nothing is hidden by the
passes around it. It repeats a command; it never tries again to get a pass.

Usage:
  repeat.py --times N [--minutes M] [--pass-minutes P] [--expect TEXT] [--show TEXT] -- COMMAND [ARG ...]

`--minutes` starts no further pass after that long. `--pass-minutes` ends a
pass that takes longer, and counts it as failed with the programs that ran
at that moment. A pass whose command ended while something it started still
holds its output has failed as well: that is a program left behind.
`--expect` is text every
pass has to print, such as "1 passed", so that a filter that matches no test
is a failure. `--show` prints the lines of a good pass that hold this text,
for what a test measured. Standard library only.
"""

from __future__ import annotations

import argparse
import os
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

# How long the output may stay open after the command itself has ended.
LEFT_OVER = 15.0


def programs() -> str:
    """Every program that runs now, with its parent and command line."""
    if os.name == "nt":
        ask = "Get-CimInstance Win32_Process | ForEach-Object { '{0} {1} {2} {3}' -f $_.ProcessId, $_.ParentProcessId, $_.CreationDate, $(if ($_.CommandLine) { $_.CommandLine } else { $_.Name }) }"
        command = ["powershell", "-NoProfile", "-NonInteractive", "-Command", ask]
    else:
        command = ["ps", "-eo", "pid,ppid,etime,args"]
    try:
        said = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, timeout=60)
        return said.stdout.decode("utf-8", "replace")
    except (OSError, subprocess.TimeoutExpired) as e:
        return f"(the running programs are not known: {e})"


def stacks() -> str:
    """Where the threads of the built programs are, on Windows with its
    debugger installed (as on GitHub's machines) and on macOS."""
    here = str(Path(__file__).resolve().parents[2] / "target")
    if os.name == "nt":
        debugger = r"C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe"
        ask = "Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -like '%s*' } | ForEach-Object { $_.ProcessId }"
        listing = ["powershell", "-NoProfile", "-NonInteractive", "-Command", ask % here.replace("'", "''")]
        look = [debugger, "-pv", "-lines", "-c", "~*k 60; qd", "-p"]
    elif sys.platform == "darwin":
        listing, look = ["pgrep", "-f", here], ["sample"]
    else:
        return ""
    said = []
    try:
        for pid in subprocess.run(listing, capture_output=True, timeout=60).stdout.decode().split()[:4]:
            seen = subprocess.run([*look, pid], stdin=subprocess.DEVNULL, capture_output=True, timeout=180)
            said.append(f"\n--- threads of {pid}:\n" + seen.stdout.decode("utf-8", "replace")[-60_000:])
    except (OSError, subprocess.TimeoutExpired) as e:
        said.append(f"\n(the threads are not known: {e})")
    return "".join(said)


def end(child: subprocess.Popen) -> None:
    """Ends the command and what it started, as far as still known."""
    if os.name == "nt":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(child.pid)], capture_output=True)
    else:
        try:
            os.killpg(child.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    child.kill()


def one_pass(command: list[str], limit: float) -> tuple[str, str]:
    """Runs it once. What went wrong, or nothing, and its output."""
    child = subprocess.Popen(
        command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=os.name != "nt"
    )
    parts: list[bytes] = []

    def read() -> None:
        while part := os.read(child.stdout.fileno(), 65536):
            parts.append(part)

    reader = threading.Thread(target=read, daemon=True)
    reader.start()
    why = ""
    try:
        code = child.wait(limit)
        reader.join(LEFT_OVER)
        if code:
            why = f"exit {code}"
        elif reader.is_alive():
            why = "a program it started still holds its output"
    except subprocess.TimeoutExpired:
        why = "not ended"
    if why == "not ended" or reader.is_alive():
        parts.append(b"\n--- running then:\n" + (programs() + stacks()).encode())
        end(child)
        child.wait()
    if not reader.is_alive():
        child.stdout.close()
    return why, b"".join(parts).decode("utf-8", "replace")


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--times", type=int, required=True)
    ap.add_argument("--minutes", type=float, default=30)
    ap.add_argument("--pass-minutes", type=float, default=5)
    ap.add_argument("--expect", default="")
    ap.add_argument("--show", default="")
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
        why, text = one_pass(command, a.pass_minutes * 60)
        took.append(time.monotonic() - begun)
        if not why and a.expect not in text:
            why = f"`{a.expect}` is not in its output"
        if not why:
            shown = [line for line in text.splitlines() if a.show and a.show in line]
            if shown:
                print("\n".join(f"pass {n}: {line.strip()}" for line in shown), flush=True)
            continue
        failed.append(n)
        print(f"--- pass {n}: {why} after {took[-1]:.1f} s\n{text}\n---", flush=True)
    said = f"{len(failed)} of {len(took)} failed"
    if failed:
        said += f" (passes {', '.join(map(str, failed))})"
    print(f"{said}; {min(took):.1f} to {max(took):.1f} s each: {' '.join(command)}", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
