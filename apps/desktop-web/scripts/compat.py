#!/usr/bin/env python3
"""004E: run the in-page engine compatibility checks in a Tauri host.

Usage: compat.py BINARY [--label NAME] [--env K=V ...]
Prints one JSON line (the frontend's report plus the runtime label) and a
readable summary on stderr. Needs a display (Xvfb on headless Linux).
"""
import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--label", default=None)
    ap.add_argument("--env", action="append", default=[])
    a = ap.parse_args()
    env = dict(os.environ)
    for kv in a.env:
        k, _, v = kv.partition("=")
        env[k] = v
    with tempfile.TemporaryDirectory() as tmp:
        ws = Path(tmp) / "ws"
        ws.mkdir()
        (ws / "a.txt").write_text("a\n")
        proc = subprocess.run(
            [a.binary, "--config", str(Path(tmp) / "config"), "--compat", str(ws)],
            capture_output=True, text=True, timeout=180, env=env,
        )
    report = None
    for line in proc.stdout.splitlines():
        if line.startswith("{") and '"compat"' in line:
            report = json.loads(line)
    if report is None:
        print(proc.stdout[-2000:], proc.stderr[-2000:], sep="\n", file=sys.stderr)
        report = {"metric": "compat", "ok": False, "results": [], "error": "no report"}
    report["runtime"] = a.label or Path(a.binary).name
    report["exit_status"] = proc.returncode
    print(json.dumps(report))
    for r in report["results"]:
        if not r["ok"]:
            print(f"FAIL {r['area']}: {r['name']} -- {r['detail']}", file=sys.stderr)
    passed = sum(r["ok"] for r in report["results"])
    print(f"{report['runtime']}: {passed}/{len(report['results'])} passed, exit {proc.returncode}", file=sys.stderr)
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
