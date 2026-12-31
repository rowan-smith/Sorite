#!/usr/bin/env python3
"""NF-005: the native editor as assistive technology sees it.

Launches the native app (sorite) on a file of 400 lines, then reads the
platform accessibility tree, the one screen readers use:

  Linux    AT-SPI (accessibility bus, python3-gi with Atspi 2.0); run under
           dbus-run-session with a display
  Windows  UI Automation (PowerShell, System.Windows.Automation)
  macOS    the AX API (pyobjc ApplicationServices); needs the accessibility
           permission for the process running this script

and checks that the editor is a text node named after the file whose text is
the document's text (tabs included, nothing the view inserts), that a line far
outside the viewport is readable at its document offset, and that a visible
character has a screen rectangle. This is the platform tree, not a screen
reader run: what a reader announces is not verified here (see the manual
protocol in docs/docs/testing/screen-reader-protocol.md).

Usage: a11y_tree_check.py BINARY

Exit status: 0 passed, 1 failed, 3 not verified (macOS without the
accessibility permission; the output says so).
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

LINES = 400
FAR_LINE = 350
NAME = "a11y_probe.rs"


def document() -> str:
    out = []
    for i in range(LINES):
        if i == 2:
            out.append("let greeting = \"שלום\";")
        else:
            out.append(f"line {i}\tvalue {i}")
    return "\n".join(out) + "\n"


def offset_of_line(text: str, line: int) -> int:
    """Offset in characters (code points; the probe text has one per grapheme)."""
    return sum(len(l) + 1 for l in text.split("\n")[:line])


def check_text(got: str | None, text: str, problems: list[str]) -> None:
    if got is None:
        problems.append("no text")
        return
    # The last line of a file that ends in a line break is an empty line;
    # a reader may see its own line break after it.
    if got not in (text, text + "\n"):
        first = next((i for i, (a, b) in enumerate(zip(got, text)) if a != b), min(len(got), len(text)))
        problems.append(
            f"text differs from the document at character {first}: "
            f"{got[max(0, first - 20):first + 20]!r} vs {text[max(0, first - 20):first + 20]!r} "
            f"({len(got)} vs {len(text)} characters)"
        )


# --- Linux: AT-SPI ---------------------------------------------------------

def enable_atspi() -> None:
    # Tell toolkits (AccessKit's Unix adapter) that assistive technology runs.
    for prop in ("IsEnabled", "ScreenReaderEnabled"):
        subprocess.run(["dbus-send", "--session", "--print-reply", "--dest=org.a11y.Bus", "/org/a11y/bus",
                        "org.freedesktop.DBus.Properties.Set", "string:org.a11y.Status", f"string:{prop}",
                        "variant:boolean:true"], capture_output=True, check=False)


def atspi_check(pid: int, text: str) -> list[str]:
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi

    def find(node, depth=0):
        if node is None or depth > 60:
            return None
        try:
            if node.get_role_name() in ("text", "entry", "document text") and node.get_text_iface() is not None \
                    and NAME in (node.get_name() or ""):
                return node
            for i in range(node.get_child_count()):
                found = find(node.get_child_at_index(i), depth + 1)
                if found is not None:
                    return found
        except Exception:  # a node went away while walking
            return None
        return None

    node = None
    deadline = time.time() + 60
    while node is None and time.time() < deadline:
        time.sleep(1)
        desktop = Atspi.get_desktop(0)
        for i in range(desktop.get_child_count()):
            app = desktop.get_child_at_index(i)
            if app is not None and app.get_process_id() == pid:
                node = find(app)
    if node is None:
        return [f"no text node named after {NAME} in the AT-SPI tree"]
    problems: list[str] = []
    count = Atspi.Text.get_character_count(node)
    print(f"editor: role {node.get_role_name()!r}, name {node.get_name()!r}, {count} characters")
    check_text(Atspi.Text.get_text(node, 0, count), text, problems)
    far = offset_of_line(text, FAR_LINE)
    line = Atspi.Text.get_string_at_offset(node, far + 2, Atspi.TextGranularity.LINE).content
    if f"line {FAR_LINE}\t" not in line:
        problems.append(f"line {FAR_LINE} (off screen) reads {line!r}")
    word = Atspi.Text.get_string_at_offset(node, far + 1, Atspi.TextGranularity.WORD).content
    if not word.startswith("line"):
        problems.append(f"word at line {FAR_LINE} reads {word!r}")
    ext = Atspi.Text.get_character_extents(node, 3, Atspi.CoordType.SCREEN)
    if ext.width <= 0 or ext.height <= 0:
        problems.append(f"character 3 has extents {ext.x},{ext.y} {ext.width}x{ext.height}")
    return problems


# --- Windows: UI Automation --------------------------------------------------

UIA_SCRIPT = r"""
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$pid0 = [int]$args[0]
$name = $args[1]
$A = [System.Windows.Automation.AutomationElement]
$cond = New-Object System.Windows.Automation.PropertyCondition($A::ProcessIdProperty, $pid0)
$windows = $A::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
$result = @{ found = $false; names = @() }
foreach ($w in $windows) {
  $all = $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($e in $all) {
    $result.names += $e.Current.Name
    if (-not $result.found -and $e.Current.Name -like "*$name*" -and $e.GetCurrentPropertyValue($A::IsTextPatternAvailableProperty)) {
      $tp = $e.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
      $doc = $tp.DocumentRange
      $result.found = $true
      $result.role = $e.Current.ControlType.ProgrammaticName
      $result.name = $e.Current.Name
      $result.text = $doc.GetText(-1)
      $r = $doc.Clone()
      $r.MoveEndpointByRange([System.Windows.Automation.Text.TextPatternRangeEndpoint]::End, $r, [System.Windows.Automation.Text.TextPatternRangeEndpoint]::Start)
      $r.ExpandToEnclosingUnit([System.Windows.Automation.Text.TextUnit]::Character)
      $result.firstChar = $r.GetText(-1)
      $result.rects = @($r.GetBoundingRectangles()).Count
      $l = $doc.Clone()
      $l.MoveEndpointByRange([System.Windows.Automation.Text.TextPatternRangeEndpoint]::End, $l, [System.Windows.Automation.Text.TextPatternRangeEndpoint]::Start)
      [void]$l.Move([System.Windows.Automation.Text.TextUnit]::Line, [int]$args[2])
      $l.ExpandToEnclosingUnit([System.Windows.Automation.Text.TextUnit]::Line)
      $result.farLine = $l.GetText(-1)
    }
  }
}
ConvertTo-Json -Compress -InputObject $result
"""


def uia_check(pid: int, text: str) -> list[str]:
    script = Path(tempfile.mkdtemp()) / "uia.ps1"
    script.write_text(UIA_SCRIPT, encoding="utf-8-sig")
    data: dict = {}
    deadline = time.time() + 60
    while not data.get("found") and time.time() < deadline:
        time.sleep(2)
        proc = subprocess.run(
            ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(script), str(pid), NAME,
             str(FAR_LINE)],
            capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=180,
        )
        if proc.returncode != 0:
            return [f"UI Automation script failed: {proc.stderr[-2000:]}"]
        data = json.loads(proc.stdout or "{}")
    if not data.get("found"):
        names = [n for n in data.get("names", []) if n][:80]
        return [f"no element with a text pattern named after {NAME}; names: {names}"]
    print(f"editor: {data.get('role')}, name {data.get('name')!r}, {len(data.get('text') or '')} characters")
    problems: list[str] = []
    # UI Automation clients see CR LF or LF depending on the provider.
    check_text((data.get("text") or "").replace("\r\n", "\n"), text, problems)
    if data.get("firstChar") != text[0]:
        problems.append(f"first character reads {data.get('firstChar')!r}")
    if not data.get("rects"):
        problems.append("the first character has no bounding rectangle")
    if f"line {FAR_LINE}\t" not in (data.get("farLine") or ""):
        problems.append(f"line {FAR_LINE} (off screen) reads {data.get('farLine')!r}")
    return problems


# --- macOS: AX -------------------------------------------------------------

def ax_check(pid: int, text: str) -> list[str] | None:
    """None when this process may not use the AX API (no permission)."""
    try:
        import ApplicationServices as AS
    except ImportError:
        return ["pyobjc-framework-ApplicationServices is not installed"]
    if not AS.AXIsProcessTrusted():
        return None

    def attr(el, name):
        err, value = AS.AXUIElementCopyAttributeValue(el, name, None)
        return value if err == 0 else None

    def find(el, depth=0):
        if el is None or depth > 60:
            return None
        role = attr(el, "AXRole")
        title = (attr(el, "AXTitle") or "") + (attr(el, "AXDescription") or "")
        if role in ("AXTextArea", "AXTextField") and NAME in title:
            return el
        for child in attr(el, "AXChildren") or []:
            found = find(child, depth + 1)
            if found is not None:
                return found
        return None

    app = AS.AXUIElementCreateApplication(pid)
    node = None
    deadline = time.time() + 60
    while node is None and time.time() < deadline:
        time.sleep(1)
        node = find(app)
    if node is None:
        return [f"no AXTextArea named after {NAME}"]
    problems: list[str] = []
    # AccessKit's macOS adapter answers the text attributes from the text
    # runs: the character count and strings for ranges (as VoiceOver asks).
    count = attr(node, "AXNumberOfCharacters") or 0
    whole = AS.AXValueCreate(AS.kAXValueCFRangeType, AS.CFRange(0, count))
    err, value = AS.AXUIElementCopyParameterizedAttributeValue(node, "AXStringForRange", whole, None)
    if err != 0:
        value = attr(node, "AXValue")
    print(f"editor: AX role {attr(node, 'AXRole')}, {count} characters")
    check_text(value, text, problems)
    far = offset_of_line(text, FAR_LINE)
    err, line_no = AS.AXUIElementCopyParameterizedAttributeValue(node, "AXLineForIndex", far + 2, None)
    if err != 0:
        problems.append(f"AXLineForIndex failed ({err})")
    rng = AS.AXValueCreate(AS.kAXValueCFRangeType, AS.CFRange(3, 1))
    err, bounds = AS.AXUIElementCopyParameterizedAttributeValue(node, "AXBoundsForRange", rng, None)
    if err != 0 or bounds is None:
        problems.append(f"AXBoundsForRange failed ({err})")
    return problems


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    binary = sys.argv[1]
    text = document()
    with tempfile.TemporaryDirectory() as tmp:
        file = Path(tmp) / NAME
        file.write_text(text, encoding="utf-8", newline="\n")
        env = dict(os.environ, SORITE_CONFIG_DIR=str(Path(tmp) / "config"))
        # First launch is done (Phase 3 038): this check drives the editor,
        # and the first-launch dialog would take its keys.
        (Path(tmp) / "config").mkdir(exist_ok=True)
        (Path(tmp) / "config" / "first-launch.toml").write_text(
            'at = 0\nversion = "check"\nskipped = true\n', encoding="utf-8")
        if sys.platform.startswith("linux"):
            enable_atspi()
        proc = subprocess.Popen([binary, "--caret", "steady", str(file)], env=env,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            if sys.platform == "win32":
                problems = uia_check(proc.pid, text)
            elif sys.platform == "darwin":
                problems = ax_check(proc.pid, text)
                if problems is None:
                    print("NOT VERIFIED: this process has no accessibility permission (macOS AX API)")
                    return 3
            else:
                problems = atspi_check(proc.pid, text)
            if proc.poll() is not None:
                problems.append(f"the app exited with status {proc.returncode}")
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                proc.kill()
    for p in problems:
        print(f"FAIL: {p}")
    if problems:
        return 1
    print("ok   document text, an off-screen line and character rectangles are in the platform tree")
    return 0


if __name__ == "__main__":
    sys.exit(main())
