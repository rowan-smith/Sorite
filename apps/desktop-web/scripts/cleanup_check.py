#!/usr/bin/env python3
"""012: shutdown and process cleanup.

Usage: cleanup_check.py BINARY

Runs the app's --compat mode (it shuts itself down when the checks finish),
records every descendant process seen while it runs, and fails if the app
exits non-zero or any recorded descendant is still alive shortly after exit.
A failed compatibility check makes the app exit with 1, so what it printed
is shown when this check fails.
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


def process_table() -> dict[int, tuple[int, str, int]]:
    """pid -> (ppid, name, start) for every process.

    `start` is the creation time on Windows (0 elsewhere). Windows keeps a
    child's parent id after the parent exits and reuses ids, so an unrelated
    process (a new session's csrss.exe or winlogon.exe on a CI runner) can
    name a dead app's id as its parent. Only processes created after their
    parent count as its children.
    """
    if os.name == "nt":
        out = subprocess.run(
            ["powershell", "-NoProfile", "-Command",
             "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; "
             "Get-CimInstance Win32_Process | ForEach-Object "
             "{ '{0} {1} {2} {3}' -f $_.ProcessId, $_.ParentProcessId, "
             "$_.CreationDate.ToFileTimeUtc(), $_.Name }"],
            capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60,
        ).stdout
    else:
        out = subprocess.run(["ps", "-A", "-o", "pid=,ppid=,comm="],
                             capture_output=True, text=True, timeout=30).stdout
    table = {}
    for line in out.splitlines():
        if os.name == "nt":
            parts = line.split(None, 3)
            if len(parts) >= 3 and all(p.isdigit() for p in parts[:3]):
                name = parts[3].strip() if len(parts) > 3 else ""
                table[int(parts[0])] = (int(parts[1]), name, int(parts[2]))
            continue
        parts = line.split(None, 2)
        if len(parts) >= 2 and parts[0].isdigit() and parts[1].isdigit():
            table[int(parts[0])] = (int(parts[1]), parts[2].strip() if len(parts) > 2 else "", 0)
    return table


def descendants(root: int, table: dict[int, tuple[int, str, int]], name: str) -> dict[int, str]:
    # The root id must still be the app: after it exits the id can be reused.
    if root not in table or Path(table[root][1]).stem != Path(name).stem:
        return {}
    found, frontier = {}, [root]
    while frontier:
        parent = frontier.pop()
        born = table[parent][2] if parent in table else 0
        for pid, (ppid, name, start) in table.items():
            if ppid == parent and pid not in found and pid != root and start >= born:
                found[pid] = name
                frontier.append(pid)
    return found


def webkit_services(table: dict[int, tuple[int, str, int]]) -> dict[int, str]:
    if sys.platform != "darwin":
        return {}
    return {p: n for p, (_, n, _) in table.items() if "com.apple.WebKit." in n}


def owners(app: int, left: dict[int, str]) -> None:
    """Whose the processes are that stayed: launchd owns every WebKit
    service, so its record of the responsible program is what tells the
    app's from those of another program on the same machine."""
    print(f"the app was {app}", file=sys.stderr)
    for pid in left:
        for command in (["ps", "-o", "pid=,lstart=,user=,command=", "-p", str(pid)],
                        ["sudo", "-n", "launchctl", "procinfo", str(pid)]):
            try:
                said = subprocess.run(command, capture_output=True, text=True, timeout=30).stdout
            except (OSError, subprocess.TimeoutExpired) as e:
                said = str(e)
            lines = [x for x in said.splitlines() if command[0] == "ps" or "responsible" in x]
            print("\n".join(lines) or f"{command[0]}: nothing about {pid}", file=sys.stderr)


def show(output: Path) -> None:
    """The end of what the app printed: which check failed, and why."""
    text = output.read_bytes()[-64 * 1024:].decode("utf-8", errors="replace")
    print(f"--- output of the app ---\n{text}\n--- end of output ---", file=sys.stderr)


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
        output = Path(tmp) / "output.txt"
        with output.open("wb") as out:
            proc = subprocess.Popen(
                [binary, "--config", str(Path(tmp) / "config"), "--compat", str(ws)],
                stdout=out, stderr=subprocess.STDOUT,
            )
        deadline = time.monotonic() + 180
        saw_app = False
        while proc.poll() is None and time.monotonic() < deadline:
            table = process_table()
            saw_app = saw_app or proc.pid in table
            seen.update(descendants(proc.pid, table, binary))
            seen.update({p: n for p, n in webkit_services(table).items() if p not in before})
            time.sleep(0.5)
        if proc.poll() is None:
            proc.kill()
            proc.wait()
            show(output)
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
        if left and sys.platform == "darwin":
            owners(proc.pid, left)
        if status != 0:
            show(output)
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
