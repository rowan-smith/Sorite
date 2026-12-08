#!/usr/bin/env python3
"""012: shutdown and process cleanup.

Usage: cleanup_check.py BINARY

Runs the app's --compat mode (it shuts itself down when the checks finish),
records every descendant process seen while it runs, and fails if the app
exits non-zero or any recorded descendant is still alive shortly after exit.
Standard library only; Linux and macOS use ps, Windows uses PowerShell CIM.

macOS: WKWebView's WebContent/Networking processes are XPC services owned
by launchd, not children of the app, so there the script also counts every
com.apple.WebKit.* process that started during the run as the app's.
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
             "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; "
             "Get-CimInstance Win32_Process | ForEach-Object "
             "{ '{0} {1} {2}' -f $_.ProcessId, $_.ParentProcessId, $_.Name }"],
            capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60,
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


def webkit_services(table: dict[int, tuple[int, str]]) -> dict[int, str]:
    if sys.platform != "darwin":
        return {}
    return {p: n for p, (_, n) in table.items() if "com.apple.WebKit." in n}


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
        before = set(webkit_services(process_table()))
        proc = subprocess.Popen(
            [binary, "--config", str(Path(tmp) / "config"), "--compat", str(ws)],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        deadline = time.monotonic() + 180
        saw_app = False
        while proc.poll() is None and time.monotonic() < deadline:
            table = process_table()
            saw_app = saw_app or proc.pid in table
            seen.update(descendants(proc.pid, table))
            seen.update({p: n for p, n in webkit_services(table).items() if p not in before})
            time.sleep(0.5)
        if proc.poll() is None:
            proc.kill()
            proc.wait()
            print(json.dumps({"metric": "cleanup", "ok": False, "error": "timed out"}))
            return 1
        status = proc.returncode
        left: dict[int, str] = {}
        for _ in range(20):  # up to 10 s grace for children to finish exiting
            table = process_table()
            # A pid counts as left over only if it still has the same name
            # (guards against pid reuse).
            left = {p: n for p, n in seen.items() if p in table and table[p][1] == n}
            if not left:
                break
            time.sleep(0.5)
    # The process listing must at least have shown the app itself, or the
    # check proves nothing.
    ok = status == 0 and not left and saw_app
    report = {
        "metric": "cleanup", "ok": ok, "exit_status": status, "saw_app": saw_app,
        "descendants_seen": sorted({Path(n).name for n in seen.values()}), "descendant_count": len(seen),
        "left_running": [f"{p} {n}" for p, n in sorted(left.items())],
    }
    print(json.dumps(report))
    print(f"exit {status}; saw {len(seen)} descendant(s); {len(left)} left running", file=sys.stderr)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
