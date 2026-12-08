#!/usr/bin/env python3
"""005: the host's native dialogs, driven like a user (xdotool).

Opens the app on workspace A, clicks "Open Folder…", cancels the GTK
chooser (nothing changes), opens it again, types the path of workspace B
and accepts; the file list shows B's files. Then clicks "Restricted": the
trust confirmation appears, Enter alone cancels (the default button), and
choosing "Trust Folder" trusts it. Checks the host's log. Linux/X11 only;
needs xdotool.

Usage: dialog_check.py BINARY
"""
import argparse
import os
import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from app_log import App, screenshot
from points import OPEN_FOLDER, TRUST_STATUS


def xdo(*args: str) -> str:
    return subprocess.run(["xdotool", *args], capture_output=True, text=True, check=False).stdout.strip()


def find_window(name: str, timeout: float = 30) -> str:
    """A mapped window whose title matches (a closed dialog may linger unmapped)."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        found = xdo("search", "--onlyvisible", "--name", name)
        if found:
            return found.splitlines()[0]
        time.sleep(0.3)
    return ""


def wait_gone(name: str, timeout: float = 10) -> bool:
    """True once no mapped window matches: GTK unmaps a dialog shortly
    after its answer, and a click before then would land on it."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        if not xdo("search", "--onlyvisible", "--name", name):
            return True
        time.sleep(0.2)
    return False


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    a = ap.parse_args()
    results = []

    def record(name: str, ok: bool, detail: str = "") -> None:
        if not ok:
            detail += screenshot(f"dialog_check-{len(results)}")
        results.append({"area": "dialogs", "name": name, "ok": ok, "detail": "" if ok else detail})

    with tempfile.TemporaryDirectory() as tmp:
        first = Path(tmp) / "first"
        second = Path(tmp) / "second"
        first.mkdir()
        second.mkdir()
        (first / "a.txt").write_bytes(b"a\n")
        (second / "b.txt").write_bytes(b"b\n")
        app = App([a.binary, "--config", str(Path(tmp) / "config"), str(first)])
        try:
            win = find_window("Sorite")
            if not win or not app.wait_for("frontend connected") or not app.wait_for("files listed"):
                record("window appears", False, app.tail())
                raise SystemExit
            time.sleep(1)

            geo = dict(line.strip().split(": ", 1) for line in xdo("getwindowgeometry", win).splitlines()[1:])
            ox, oy = (int(v) for v in geo["Position"].split(" ")[0].split(","))

            def open_chooser() -> str:
                xdo("windowactivate", "--sync", win)
                # "Open Folder…" in the toolbar.
                xdo("mousemove", str(ox + OPEN_FOLDER[0]), str(oy + OPEN_FOLDER[1]))
                time.sleep(0.2)
                xdo("click", "1")
                return find_window("Open Folder", 15)

            chooser = open_chooser()
            record("Open Folder shows the native chooser", bool(chooser), app.tail())
            if not chooser:
                raise SystemExit
            xdo("windowactivate", "--sync", chooser)
            xdo("key", "Escape")
            record("cancel answers no folder", app.wait_for("dialog answered: Folder(None)", 15), app.tail())
            gone = wait_gone("Open Folder")
            record("the chooser closes", gone, "still open\n" + app.tail())

            chooser = open_chooser()
            if not chooser:
                record("the chooser opens again", False, app.tail())
                raise SystemExit
            # Pick "second" in the list with the pointer, then click Open.
            # Typing a path (Ctrl+L) is avoided: under Xvfb GTK's location
            # completion sometimes loops on a disposed model and never answers.
            # The chooser starts in the parent folder, where the rows are
            # config, first, second (sorted by name).
            time.sleep(1)
            cgeo = dict(line.strip().split(": ", 1) for line in xdo("getwindowgeometry", chooser).splitlines()[1:])
            cx, cy = (int(v) for v in cgeo["Position"].split(" ")[0].split(","))
            cw, ch = (int(v) for v in cgeo["Geometry"].split("x"))
            xdo("mousemove", str(cx + 210), str(cy + 129))
            time.sleep(0.2)
            xdo("click", "1")
            time.sleep(0.5)
            if os.environ.get("DIALOG_SHOT"):
                subprocess.run(["import", "-window", "root", os.environ["DIALOG_SHOT"]], check=False)
            xdo("mousemove", str(cx + cw - 45), str(cy + ch - 24))
            time.sleep(0.2)
            xdo("click", "1")
            switched = app.wait_for("workspace switched to second", 20)
            for retry in ("Return", "alt+o"):
                if switched or not find_window("Open Folder", 1):
                    break
                # Some GTK versions navigate into the folder first.
                xdo("key", retry)
                switched = app.wait_for("workspace switched to second", 10)
            if os.environ.get("DIALOG_SHOT"):
                subprocess.run(["import", "-window", "root", os.environ["DIALOG_SHOT"] + ".after.png"], check=False)
            record("accepting a folder switches the workspace", switched, app.tail())
            record("the new folder's files are listed", app.wait_for("files listed: 1", 15), app.tail())

            # Trust: the page asks, the host confirms natively. The status bar
            # shows "Restricted" at the bottom left of the 800 px window.
            def ask_trust() -> str:
                xdo("windowactivate", "--sync", win)
                xdo("mousemove", str(ox + TRUST_STATUS[0]), str(oy + TRUST_STATUS[1]))
                time.sleep(0.2)
                xdo("click", "1")
                return find_window("Trust this folder", 15)

            confirm = ask_trust()
            record("trusting asks in a native dialog", bool(confirm), app.tail())
            if not confirm:
                raise SystemExit
            xdo("windowactivate", "--sync", confirm)
            xdo("key", "Return")
            record("Enter alone does not trust (Cancel is the default)",
                   app.wait_for("dialog answered: Confirmed(false)", 15), app.tail())
            confirm = ask_trust()
            if not confirm:
                record("the dialog opens again", False, app.tail())
                raise SystemExit
            xdo("windowactivate", "--sync", confirm)
            xdo("key", "alt+t")  # the "_Trust Folder" mnemonic
            granted = app.wait_for("permission changed: Trust granted", 15)
            if os.environ.get("DIALOG_SHOT") and not granted:
                subprocess.run(["import", "-window", "root", os.environ["DIALOG_SHOT"] + ".trust.png"], check=False)
            record("accepting trusts the folder", granted, app.tail())
            # The status bar now says "Trusted"; restricting needs no dialog.
            time.sleep(0.5)
            dialog = ask_trust() if granted else ""
            record("restricting again applies without a dialog",
                   not dialog and app.wait_for("permission changed: Trust revoked", 15), app.tail())
        except SystemExit:
            pass
        finally:
            app.stop()
    ok = all(r["ok"] for r in results) and bool(results)
    for r in results:
        print(f"{'ok  ' if r['ok'] else 'FAIL'} {r['name']}" + (f" -- {r['detail']}" if r["detail"] else ""))
    print(json.dumps({"metric": "dialog_check", "ok": ok, "results": results}))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
