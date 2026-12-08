#!/usr/bin/env python3
"""004K: native keyboard navigation and input-method composition, end to end.

Like input_check.py, drives the real app through XTEST (xdotool), saves
with Ctrl+S and checks the bytes on disk after each step:

- word motion and selection (Ctrl+Left/Right, Ctrl+Shift+Right, Home,
  Shift+End, Delete), typing over a selection;
- dead keys through the GTK input method (xkb layout "us" variant "intl",
  dead_acute then e), the composition path European keyboards use;
- GTK's Unicode entry (Ctrl+Shift+U, hex digits, space): the input method
  shows pre-edit text and then commits, the same sequence of composition
  events as a CJK IME's single-candidate commit;
- Tab leaves the editor (no indent binding: keyboard users can tab out).

It does not exercise a real CJK input method (IBus, Fcitx), candidate
windows or multi-segment composition. Linux/X11 only. Restores the xkb
layout to "us" afterwards.

Usage: keyboard_ime_check.py BINARY [--label NAME] [--screenshot DIR]
"""
import argparse
import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from app_log import App, screenshot
from points import EDITOR_LINE_1


def xdo(*args: str) -> str:
    return subprocess.run(["xdotool", *args], capture_output=True, text=True, check=False).stdout.strip()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--label", default=None)
    ap.add_argument("--screenshot", default=None, help="save a screenshot while pre-edit text is shown")
    a = ap.parse_args()
    results = []

    def record(name: str, ok: bool, detail: str = "") -> None:
        if not ok:
            detail += screenshot(f"keyboard_ime_check-{len(results)}")
        results.append({"area": "keyboard-ime", "name": name, "ok": ok, "detail": "" if ok else detail})

    with tempfile.TemporaryDirectory() as tmp:
        ws = Path(tmp) / "ws"
        ws.mkdir()
        target = ws / "a.txt"
        target.write_bytes(b"alpha beta gamma\nsecond line\n")
        app = App([a.binary, "--config", str(Path(tmp) / "config"), str(target)])

        def save_and_read() -> bytes:
            xdo("key", "ctrl+s")
            # A save of unchanged text may not report; then the bytes decide.
            app.wait_for("document saved", 15)
            return target.read_bytes()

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
            if not app.wait_for("document opened"):
                record("document opens", False, app.tail())
                raise SystemExit
            time.sleep(1)
            geo = dict(line.strip().split(": ", 1) for line in xdo("getwindowgeometry", win).splitlines()[1:])
            ox, oy = (int(v) for v in geo["Position"].split(" ")[0].split(","))
            xdo("mousemove", str(ox + EDITOR_LINE_1[0] + 40), str(oy + EDITOR_LINE_1[1] + 40))
            time.sleep(0.2)
            xdo("mousemove", str(ox + EDITOR_LINE_1[0]), str(oy + EDITOR_LINE_1[1]))
            time.sleep(0.2)
            xdo("click", "1")
            time.sleep(0.5)

            xdo("key", "ctrl+Home")
            xdo("key", "ctrl+Right")
            xdo("type", "--delay", "40", "X")
            xdo("key", "End")
            xdo("key", "ctrl+Left")
            xdo("key", "ctrl+shift+Right")
            xdo("type", "--delay", "40", "G")
            data = save_and_read()
            record("Ctrl+Right/Left word motion, Ctrl+Shift+Right selection, type over selection",
                   data == b"alphaX beta G\nsecond line\n", repr(data))

            xdo("key", "Down")
            xdo("key", "Home")
            xdo("key", "shift+End")
            xdo("key", "Delete")
            data = save_and_read()
            record("Home, Shift+End, Delete", data == b"alphaX beta G\n\n", repr(data))

            subprocess.run(["setxkbmap", "-layout", "us", "-variant", "intl"], check=False)
            time.sleep(0.5)
            xdo("key", "dead_acute")
            time.sleep(0.2)
            xdo("key", "e")
            time.sleep(0.3)
            subprocess.run(["setxkbmap", "-layout", "us"], check=False)
            time.sleep(0.5)
            data = save_and_read()
            record("dead key (us intl: dead_acute, e) composes U+00E9", data == "alphaX beta G\né\n".encode(), repr(data))

            xdo("key", "ctrl+shift+u")
            time.sleep(0.3)
            xdo("type", "--delay", "80", "3b1")
            time.sleep(0.5)
            if a.screenshot:
                Path(a.screenshot).mkdir(parents=True, exist_ok=True)
                subprocess.run(["import", "-window", "root", str(Path(a.screenshot) / "preedit.png")], check=False)
            mid = target.read_bytes()
            xdo("key", "space")
            time.sleep(0.3)
            data = save_and_read()
            record("GTK Unicode entry (Ctrl+Shift+U 3b1 space): pre-edit, then commit of U+03B1",
                   data == "alphaX beta G\néα\n".encode() and mid == "alphaX beta G\né\n".encode(), repr(data))

            xdo("key", "Tab")
            time.sleep(0.3)
            xdo("type", "--delay", "40", "q")
            data = save_and_read()
            record("Tab moves focus out of the editor (no text inserted)", data == "alphaX beta G\néα\n".encode(), repr(data))
        except SystemExit:
            pass
        finally:
            subprocess.run(["setxkbmap", "-layout", "us"], check=False)
            app.stop()
    report = {"metric": "keyboard-ime", "runtime": a.label or Path(a.binary).name,
              "ok": bool(results) and all(r["ok"] for r in results), "results": results}
    print(json.dumps(report))
    for r in results:
        print(("ok   " if r["ok"] else "FAIL ") + r["name"] + (f" -- {r['detail']}" if r["detail"] else ""), file=sys.stderr)
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
