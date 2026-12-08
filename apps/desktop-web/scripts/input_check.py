#!/usr/bin/env python3
"""004E: real OS-level input against a Tauri host, end to end.

Launches the app on a fresh workspace, then uses xdotool (XTEST, the same
path as a physical keyboard and mouse) to open a file, type, use Enter,
Backspace and arrows, undo through the core, copy and paste through the X
clipboard, and save. Checks the bytes on disk. Linux/X11 only; needs xdotool
and a window manager-free or managed X display.

Usage: input_check.py BINARY [--label NAME]
"""
import argparse
import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from app_log import App, screenshot
from points import EDITOR_LINE_1, FIRST_FILE


def xdo(*args: str) -> str:
    return subprocess.run(["xdotool", *args], capture_output=True, text=True, check=False).stdout.strip()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--label", default=None)
    a = ap.parse_args()
    results = []

    def record(name: str, ok: bool, detail: str = "") -> None:
        if not ok:
            detail += screenshot(f"input_check-{len(results)}")
        results.append({"area": "input", "name": name, "ok": ok, "detail": "" if ok else detail})

    with tempfile.TemporaryDirectory() as tmp:
        ws = Path(tmp) / "ws"
        ws.mkdir()
        target = ws / "main.rs"
        target.write_bytes(b"fn main() {\n    let x = 1;\n}\n")
        app = App([a.binary, "--config", str(Path(tmp) / "config"), str(ws)])
        try:
            win = ""
            for _ in range(60):
                win = xdo("search", "--onlyvisible", "--name", "Sorite")
                if win:
                    break
                time.sleep(0.5)
            if not win:
                record("window appears", False, "no window within 30 s")
                raise SystemExit
            win = win.splitlines()[0]
            if not app.wait_for("frontend connected"):
                record("frontend connects", False, app.tail())
                raise SystemExit
            time.sleep(1)
            geo = dict(line.strip().split(": ", 1) for line in xdo("getwindowgeometry", win).splitlines()[1:])
            ox, oy = (int(v) for v in geo["Position"].split(" ")[0].split(","))

            def click(x: int, y: int) -> None:
                # Real motion first: some runtimes only track the pointer
                # from motion events.
                xdo("mousemove", str(ox + x + 40), str(oy + y + 40))
                time.sleep(0.2)
                xdo("mousemove", str(ox + x), str(oy + y))
                time.sleep(0.2)
                xdo("click", "1")

            # The file list renders after `list_files`; on a slow runner the
            # first click can still land before it, so click again if needed.
            app.wait_for("files listed")
            time.sleep(1)
            for _ in range(3):
                click(*FIRST_FILE)  # main.rs in the Explorer
                if app.wait_for("document opened", 15):
                    break
            else:
                where = xdo("getmouselocation") + " window " + xdo("getwindowgeometry", win)
                record("document opens", False, app.tail() + where)
                raise SystemExit
            time.sleep(1)
            click(*EDITOR_LINE_1)
            time.sleep(0.5)
            xdo("key", "End")
            xdo("type", "--delay", "40", " // ok")
            xdo("key", "ctrl+s")
            # A save of unchanged text may not report; then the bytes decide.
            app.wait_for("document saved", 15)
            data = target.read_bytes()
            record("click to open, click to place caret, type, Ctrl+S", data.startswith(b"fn main() { // ok\n"), repr(data[:40]))

            xdo("key", "Return")
            xdo("type", "--delay", "40", "zz")
            xdo("key", "BackSpace")
            xdo("key", "Down")
            xdo("key", "End")
            xdo("type", "--delay", "40", ";")
            xdo("key", "ctrl+s")
            # A save of unchanged text may not report; then the bytes decide.
            app.wait_for("document saved", 15)
            data = target.read_bytes()
            record("Enter, Backspace, Down, End", data == b"fn main() { // ok\nz\n    let x = 1;;\n}\n", repr(data))

            xdo("key", "ctrl+z")
            time.sleep(0.5)
            xdo("key", "ctrl+s")
            # A save of unchanged text may not report; then the bytes decide.
            app.wait_for("document saved", 15)
            data = target.read_bytes()
            record("Ctrl+Z undoes through the core", data == b"fn main() { // ok\nz\n    let x = 1;\n}\n", repr(data))

            xdo("key", "ctrl+Home")
            xdo("key", "shift+End")
            xdo("key", "ctrl+c")
            xdo("key", "ctrl+End")
            xdo("key", "ctrl+v")
            time.sleep(0.5)
            xdo("key", "ctrl+s")
            # A save of unchanged text may not report; then the bytes decide.
            app.wait_for("document saved", 15)
            data = target.read_bytes()
            record("copy and paste through the X clipboard", data.endswith(b"}\nfn main() { // ok"), repr(data[-30:]))
        except SystemExit:
            pass
        finally:
            app.stop()
    report = {"metric": "input", "runtime": a.label or Path(a.binary).name,
              "ok": bool(results) and all(r["ok"] for r in results), "results": results}
    print(json.dumps(report))
    for r in results:
        print(("ok   " if r["ok"] else "FAIL ") + r["name"] + (f" -- {r['detail']}" if r["detail"] else ""), file=sys.stderr)
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
