#!/usr/bin/env python3
"""B6: read the experiment's editor through AT-SPI, the tree Linux screen
readers use. This is the platform tree, not a screen reader run.

    dbus-run-session -- python3 scripts/atspi_check.py target/release/sorite-native-exp

Needs a display, xdotool, an accessibility bus (at-spi2-core) and
python3-gi with Atspi 2.0.
"""
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

TEXT = "first line\nsecond שלום\nthird\n"


def find_text(node, depth=0):
    if node is None or depth > 40:
        return None
    try:
        if node.get_role_name() in ("text", "entry", "document text", "terminal") and node.get_text_iface() is not None:
            return node
        for i in range(node.get_child_count()):
            found = find_text(node.get_child_at_index(i), depth + 1)
            if found is not None:
                return found
    except Exception:
        return None
    return None


def main() -> int:
    binary = sys.argv[1]
    # Tell toolkits that assistive technology is running.
    for prop in ("IsEnabled", "ScreenReaderEnabled"):
        subprocess.run(["dbus-send", "--session", "--print-reply", "--dest=org.a11y.Bus", "/org/a11y/bus",
                        "org.freedesktop.DBus.Properties.Set", "string:org.a11y.Status", f"string:{prop}",
                        "variant:boolean:true"], capture_output=True, check=False)
    with tempfile.TemporaryDirectory() as tmp:
        file = Path(tmp) / "doc.txt"
        file.write_text(TEXT)
        proc = subprocess.Popen([binary, "--config", str(Path(tmp) / "config"), "--no-blink", str(file)],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=dict(os.environ))
        try:
            time.sleep(3)
            win = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "Sorite"],
                                 capture_output=True, text=True).stdout.split()
            if win:
                subprocess.run(["xdotool", "windowfocus", win[0]], check=False)
                subprocess.run(["xdotool", "mousemove", "700", "400", "click", "1"], check=False)
                subprocess.run(["xdotool", "key", "ctrl+Home"], check=False)
            node = None
            deadline = time.time() + 30
            while node is None and time.time() < deadline:
                time.sleep(1)
                desktop = Atspi.get_desktop(0)
                for i in range(desktop.get_child_count()):
                    app = desktop.get_child_at_index(i)
                    if app is not None and app.get_process_id() == proc.pid:
                        node = find_text(app)
            if node is None:
                print("FAIL: no text node for the editor in the AT-SPI tree")
                return 1
            problems = []
            count = Atspi.Text.get_character_count(node)
            text = Atspi.Text.get_text(node, 0, count)
            print(f"role {node.get_role_name()!r}, name {node.get_name()!r}, {count} characters")
            if not text.startswith(TEXT):
                problems.append(f"text is {text!r}")
            caret = Atspi.Text.get_caret_offset(node)
            if caret != 0:
                problems.append(f"caret at {caret}, expected 0")
            line = Atspi.Text.get_string_at_offset(node, 12, Atspi.TextGranularity.LINE)
            if "second" not in line.content:
                problems.append(f"line at offset 12 is {line.content!r}")
            subprocess.run(["xdotool", "key", "--delay", "60", "Down", "Right", "Right"], check=False)
            time.sleep(1)
            caret = Atspi.Text.get_caret_offset(node)
            if caret != len("first line\n") + 2:
                problems.append(f"caret at {caret} after Down Right Right, expected 13")
            subprocess.run(["xdotool", "key", "--delay", "60", "shift+Right", "shift+Right"], check=False)
            time.sleep(1)
            if Atspi.Text.get_n_selections(node) != 1:
                problems.append("no selection after Shift+Right")
            else:
                sel = Atspi.Text.get_selection(node, 0)
                got = Atspi.Text.get_text(node, sel.start_offset, sel.end_offset)
                if got != "co":
                    problems.append(f"selection is {got!r}, expected 'co'")
            subprocess.run(["xdotool", "type", "--delay", "60", "X"], check=False)
            time.sleep(1)
            text = Atspi.Text.get_text(node, 0, Atspi.Text.get_character_count(node))
            if "seXnd" not in text:
                problems.append(f"text after typing is {text!r}")
            ext = Atspi.Text.get_character_extents(node, 3, Atspi.CoordType.SCREEN)
            if ext.width <= 0 or ext.height <= 0:
                problems.append(f"character extents are {ext.x},{ext.y} {ext.width}x{ext.height}")
            for p in problems:
                print(f"FAIL: {p}")
            if not problems:
                print("ok   text, lines, caret, selection, edits and character extents are in the platform tree")
            return 1 if problems else 0
        finally:
            proc.terminate()
            proc.wait(timeout=10)


if __name__ == "__main__":
    sys.exit(main())
