#!/usr/bin/env python3
"""012: shutdown and process cleanup.

Usage: cleanup_check.py BINARY

Runs the app's --compat mode (it shuts itself down when the checks finish),
records every descendant process seen while it runs, and fails if the app
exits non-zero or any recorded descendant is still alive shortly after exit.
Standard library only; Linux and macOS use ps, Windows uses PowerShell CIM.

macOS note: WKWebView's WebContent/Networking processes are XPC services
owned by launchd, not children of the app, so there they are not in the
tree this script can see; the report says how many descendants it saw.
"""
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def process_table() -> dict[int, tuple[int, str]]:
    """pid -> (ppid, name) for every process."""
    if os.name == "nt":
        out = subprocess.run(
            ["powershell", "-NoProfile", "-Command",
             "Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId) $($_.ParentProcessId) $($_.Name)\" }"],
            capture_output=True, text=True, timeout=60,
        ).stdout
    else:
        out = subprocess.run(["ps", "-A", "-o", "pid=,ppid=,comm="],
                             capture_output=True, text=True, timeout=30).stdout
    table = {}
    for line in out.splitlines():
        parts = line.split(None, 2)
        if len(parts) >= 2 and parts[0].isdigit() and parts[1].isdigit():
            table[int(parts[0])] = (int(parts[1]), parts[2].strip() if len(parts) > 2 else "")
    return table


def descendants(root: int, table: dict[int, tuple[int, str]]) -> dict[int, str]:
    found, frontier = {}, [root]
    while frontier:
        parent = frontier.pop()
        for pid, (ppid, name) in table.items():
            if ppid == parent and pid not in found and pid != root:
                found[pid] = name
                frontier.append(pid)
    return found


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    binary = sys.argv[1]
    seen: dict[int, str] = {}
    with tempfile.TemporaryDirectory() as tmp:
        ws = Path(tmp) / "ws"
        ws.mkdir()
        (ws / "a.txt").write_text("a\n")
        proc = subprocess.Popen(
            [binary, "--config", str(Path(tmp) / "config"), "--compat", str(ws)],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        deadline = time.monotonic() + 180
        while proc.poll() is None and time.monotonic() < deadline:
            seen.update(descendants(proc.pid, process_table()))
            time.sleep(0.5)
        if proc.poll() is None:
            proc.kill()
            proc.wait()
            print(json.dumps({"metric": "cleanup", "ok": False, "error": "timed out"}))
            return 1
        status = proc.returncode
        left: dict[int, str] = {}
        for _ in range(10):  # up to 5 s grace for children to finish exiting
            table = process_table()
            # A pid counts as left over only if it still has the same name
            # (guards against pid reuse).
            left = {p: n for p, n in seen.items() if p in table and table[p][1] == n}
            if not left:
                break
            time.sleep(0.5)
    ok = status == 0 and not left
    report = {
        "metric": "cleanup", "ok": ok, "exit_status": status,
        "descendants_seen": sorted(set(seen.values())), "descendant_count": len(seen),
        "left_running": [f"{p} {n}" for p, n in sorted(left.items())],
    }
    print(json.dumps(report))
    print(f"exit {status}; saw {len(seen)} descendant(s); {len(left)} left running", file=sys.stderr)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
