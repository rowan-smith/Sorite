#!/usr/bin/env python3
"""Run the bridge self-test in the real WebView against the real core.

Prepares a fresh restricted folder and configuration directory, runs
`sorite-web --selftest`, prints the report and checks the saved bytes.
Needs a display (use Xvfb on headless Linux). Exit status 0 only if every
case passed and the files on disk are as expected.
"""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
BINARY = Path(os.environ.get("SORITE_WEB", HERE.parent / "src-tauri/target/release/sorite-web"))

FILES = {
    "plain.txt": b"plain\n",
    "unicode.txt": b"",
    "lone-cr.txt": b"a\rb\nc",
    "crlf.txt": b"\xef\xbb\xbfone\r\ntwo\r\n",
    "rapid.txt": b"seed\n",
    "delayed.txt": b"",
    "conflict.txt": b"base\n",
    "undo.txt": b"",
    "bounded.txt": b"",
    "reload.txt": b"tail\n",
    "lost.txt": b"",
    "digest.txt": b"same length\n",
    "multi.txt": b"a\nb\nc\n",
    "find.txt": b"cat Cat\n",
    "views.txt": b"shared\n",
    "split.txt": b"split\n",
    "deco.txt": b"x TODO y\n",
    "life.txt": b"life\n",
    "sub/keep.txt": b"",
    "main.rs": b"fn main() {\n    let x = 1;\n}\n",
}
EXPECT_ON_DISK = {
    "crlf.txt": b"\xef\xbb\xbfzero\r\none\r\ntwo\r\n",
    "life.txt": b"life\n",
    "sub/life-copy.txt": b"edited life\n",
}


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        ws = base / "ws"
        ws.mkdir()
        (base / "outside.txt").write_bytes(b"secret\n")
        for name, data in FILES.items():
            (ws / name).parent.mkdir(parents=True, exist_ok=True)
            (ws / name).write_bytes(data)
        proc = subprocess.run(
            [str(BINARY), "--config", str(base / "config"), "--selftest", str(ws)],
            capture_output=True,
            text=True,
            timeout=180,
        )
        report = None
        for line in proc.stdout.splitlines():
            if line.startswith("{") and '"selftest"' in line:
                report = json.loads(line)
        if report is None:
            print(proc.stdout[-4000:], proc.stderr[-4000:], sep="\n")
            print("no self-test report", file=sys.stderr)
            return 1
        ok = bool(report.get("ok")) and proc.returncode == 0
        for case in report["results"]:
            mark = "ok  " if case["ok"] else "FAIL"
            print(f"{mark} {case['name']}" + (f" -- {case['detail']}" if case["detail"] else ""))
        for name, expected in EXPECT_ON_DISK.items():
            actual = (ws / name).read_bytes()
            good = actual == expected
            ok &= good
            print(f"{'ok  ' if good else 'FAIL'} saved bytes of {name}" + ("" if good else f" -- {actual!r}"))
        untouched = (base / "outside.txt").read_bytes() == b"secret\n"
        ok &= untouched
        print(f"{'ok  ' if untouched else 'FAIL'} file outside the workspace untouched")
        print("PASS" if ok else "FAIL", f"(exit status {proc.returncode})")
        return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
