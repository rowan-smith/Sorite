#!/usr/bin/env python3
"""NF-006: the native app's keyboard, input-method and clipboard paths in a
real window (X11), through XTEST (xdotool):

- word motion and selection, typing over a selection, saving with Ctrl+S;
- a dead key (xkb "us" variant "intl": dead_acute then e) and AltGr
  (Right Alt as ISO_Level3_Shift, AltGr+s = ß), which reach the editor as
  composed text, not as Ctrl+Alt shortcuts;
- a text field keeps Ctrl+A (the key map's when-context);
- the primary selection: selecting text offers it (read back with xclip),
  and a middle click pastes another program's primary selection.

It does not drive a real CJK input method (IBus, Fcitx) or candidate
windows: see the manual protocol (docs/docs/testing/input-method-protocol.md).

    xvfb-run -a -s "-screen 0 1280x800x24" python3 tools/native-frontend/keyboard_check.py target/debug/sorite

Needs xdotool, setxkbmap and xclip. Restores the "us" layout afterwards.
"""
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def xdo(*args: str) -> str:
    return subprocess.run(["xdotool", *args], capture_output=True, text=True, check=False).stdout.strip()


def main() -> int:
    binary = sys.argv[1]
    results: list[dict] = []

    def record(name: str, ok: bool, detail: str = "") -> None:
        results.append({"name": name, "ok": ok, "detail": "" if ok else detail})

    with tempfile.TemporaryDirectory() as tmp:
        target = Path(tmp) / "a.txt"
        target.write_bytes(b"alpha beta gamma\nsecond line\n")
        env = dict(os.environ, SORITE_CONFIG_DIR=str(Path(tmp) / "config"))
        # First launch is done (Phase 3 038): this check drives the editor,
        # and the first-launch dialog would take its keys.
        (Path(tmp) / "config").mkdir(exist_ok=True)
        (Path(tmp) / "config" / "first-launch.toml").write_text(
            'at = 0\nversion = "check"\nskipped = true\n', encoding="utf-8")
        proc = subprocess.Popen([binary, "--caret", "steady", str(target)], env=env,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

        def save_and_read(before: bytes | None = None) -> bytes:
            xdo("key", "--window", win, "ctrl+s")
            deadline = time.time() + 10
            while time.time() < deadline:
                time.sleep(0.2)
                data = target.read_bytes()
                if before is None or data != before:
                    time.sleep(0.2)
                    return target.read_bytes()
            return target.read_bytes()

        def keys(*names: str) -> None:
            for n in names:
                xdo("key", "--window", win, n)
                time.sleep(0.08)

        try:
            win = ""
            for _ in range(60):
                win = xdo("search", "--onlyvisible", "--pid", str(proc.pid))
                if win:
                    break
                time.sleep(0.5)
            if not win:
                record("window appears", False, "no window within 30 s")
                raise SystemExit
            win = win.splitlines()[0]
            time.sleep(2)
            xdo("windowfocus", "--sync", win)
            geo = dict(line.strip().split(": ", 1) for line in xdo("getwindowgeometry", win).splitlines()[1:])
            ox, oy = (int(v) for v in geo["Position"].split(" ")[0].split(","))
            w, h = (int(v) for v in geo["Geometry"].split("x"))
            # The middle of the window is the editor.
            cx, cy = ox + w // 2, oy + h // 2
            xdo("mousemove", str(cx), str(cy))
            xdo("click", "1")
            time.sleep(0.5)

            keys("ctrl+Home", "ctrl+Right")
            xdo("type", "--window", win, "--delay", "40", "X")
            keys("End", "ctrl+Left", "ctrl+shift+Right")
            xdo("type", "--window", win, "--delay", "40", "G")
            data = save_and_read(b"alpha beta gamma\nsecond line\n")
            record("word motion, selection, typing over a selection, Ctrl+S",
                   data == b"alphaX beta G\nsecond line\n", repr(data))

            # Primary selection: select "second" and read it back.
            keys("Down", "Home", "ctrl+shift+Right")
            time.sleep(0.5)
            primary = subprocess.run(["xclip", "-o", "-selection", "primary"], capture_output=True,
                                     text=True, timeout=5, check=False).stdout
            record("a selection is offered as the primary selection", primary == "second", repr(primary))

            keys("End")
            subprocess.run(["setxkbmap", "-layout", "us", "-variant", "intl"], check=False)
            time.sleep(0.5)
            keys("dead_acute", "e")
            # AltGr+s on us intl: ß (and not a Ctrl+Alt shortcut).
            xdo("keydown", "--window", win, "ISO_Level3_Shift")
            xdo("key", "--window", win, "s")
            xdo("keyup", "--window", win, "ISO_Level3_Shift")
            time.sleep(0.3)
            subprocess.run(["setxkbmap", "-layout", "us"], check=False)
            time.sleep(0.5)
            before = target.read_bytes()
            data = save_and_read(before)
            record("dead key (dead_acute, e) composes é; AltGr+s types ß",
                   data == "alphaX beta G\nsecond lineéß\n".encode(), repr(data))

            # Another program's primary selection, pasted with the middle button.
            clip = subprocess.Popen(["xclip", "-selection", "primary"], stdin=subprocess.PIPE)
            clip.communicate(b"PRIM", timeout=5)
            time.sleep(0.3)
            before = target.read_bytes()
            xdo("mousemove", str(cx), str(cy))
            xdo("click", "2")
            time.sleep(0.5)
            data = save_and_read(before)
            record("a middle click pastes the primary selection", b"PRIM" in data, repr(data))

            # The find field keeps Ctrl+A: after closing the bar, typing
            # inserts at the caret instead of replacing a whole-document
            # selection.
            before = target.read_bytes()
            keys("ctrl+f")
            time.sleep(0.3)
            xdo("type", "--window", win, "--delay", "40", "beta")
            keys("ctrl+a", "Escape")
            time.sleep(0.3)
            xdo("type", "--window", win, "--delay", "40", "Z")
            data = save_and_read(before)
            record("Ctrl+A in the find field stays in the field",
                   len(data) == len(before) + 1 and b"Z" in data, repr(data))
        except SystemExit:
            pass
        finally:
            subprocess.run(["setxkbmap", "-layout", "us"], check=False)
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
    ok = bool(results) and all(r["ok"] for r in results)
    print(json.dumps({"metric": "native-keyboard", "ok": ok, "results": results}))
    for r in results:
        print(("ok   " if r["ok"] else "FAIL ") + r["name"] + (f" -- {r['detail']}" if r["detail"] else ""),
              file=sys.stderr)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
