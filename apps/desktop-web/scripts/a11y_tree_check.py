#!/usr/bin/env python3
"""Task 012: the workbench as assistive technology sees it.

Launches the app on a small folder, waits for the frontend, then reads the
platform accessibility tree, the one screen readers use:
  Linux    AT-SPI (needs an accessibility bus and python3-gi + Atspi 2.0)
  Windows  UI Automation (PowerShell, System.Windows.Automation)
and checks that the activity bar, the toolbar, the status bar and the
editor are exposed with their names and roles. This is the platform tree,
not a screen reader run: what a reader announces is not verified.

Usage: a11y_tree_check.py BINARY
"""
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from app_log import App  # noqa: E402

EXPECTED_BUTTONS = ["Explorer", "Search", "Run and Debug", "AI", "Commands…", "Panel", "Restricted"]


def atspi_tree(pid: int) -> list[tuple[str, str]]:
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi

    out: list[tuple[str, str]] = []
    desktop = Atspi.get_desktop(0)
    apps = [desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
    apps = [a for a in apps if a is not None and a.get_process_id() == pid]

    def walk(node, depth: int) -> None:
        if node is None or depth > 60 or len(out) > 20000:
            return
        try:
            out.append((node.get_role_name(), node.get_name() or ""))
            for i in range(node.get_child_count()):
                walk(node.get_child_at_index(i), depth + 1)
        except Exception:  # a node went away while walking
            return

    for app in apps:
        walk(app, 0)
    return out


UIA_SCRIPT = r"""
# Windows PowerShell writes the console code page unless told otherwise;
# names such as "Commands…" must arrive intact.
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$pid0 = [int]$args[0]
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $pid0)
$windows = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
$out = @()
foreach ($w in $windows) {
  $all = $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($e in $all) {
    $out += ,@($e.Current.ControlType.ProgrammaticName, $e.Current.Name)
  }
}
ConvertTo-Json -Compress -InputObject $out
"""


def uia_tree(pid: int) -> list[tuple[str, str]]:
    script = Path(tempfile.mkdtemp()) / "uia.ps1"
    script.write_text(UIA_SCRIPT)
    proc = subprocess.run(
        ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(script), str(pid)],
        capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120,
    )
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr)
    data = json.loads(proc.stdout or "[]")
    return [(str(r[0]).replace("ControlType.", "").lower(), str(r[1] or "")) for r in data]


def check(tree: list[tuple[str, str]]) -> list[str]:
    problems = []
    buttons = {name for role, name in tree if "button" in role}
    for name in EXPECTED_BUTTONS:
        if name not in buttons:
            problems.append(f"no button named {name!r}")
    editable = [n for role, n in tree if role in ("entry", "text", "edit", "document", "document text")]
    if not editable:
        problems.append("no editable text (the editor)")
    if not any(name == "main.rs" for _, name in tree):
        problems.append("the open file's tab is not exposed")
    return problems


def main() -> int:
    # Print names as UTF-8 whatever the console code page is.
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    binary = sys.argv[1]
    with tempfile.TemporaryDirectory() as tmp:
        ws = Path(tmp) / "ws"
        ws.mkdir()
        (ws / "main.rs").write_text("fn main() {\n    println!(\"hi\");\n}\n")
        env = dict(os.environ)
        # WebKitGTK and GTK expose AT-SPI only when asked to.
        env.setdefault("GTK_A11Y", "atspi")
        env.setdefault("NO_AT_BRIDGE", "0")
        app = App([binary, "--config", str(Path(tmp) / "config"), str(ws / "main.rs")], env)
        try:
            if not app.wait_for("frontend connected", 120):
                print(app.tail(30))
                print("FAIL: the frontend never connected")
                return 1
            tree: list[tuple[str, str]] = []
            problems = ["not read yet"]
            deadline = time.time() + 60
            while problems and time.time() < deadline:
                time.sleep(2)
                tree = uia_tree(app.proc.pid) if sys.platform == "win32" else atspi_tree(app.proc.pid)
                problems = check(tree)
            print(f"{len(tree)} accessible nodes")
            if problems:
                for role, name in tree[:400]:
                    print(f"  {role}: {name[:60]}")
                for p in problems:
                    print(f"FAIL: {p}")
                return 1
            print("ok   activity bar, toolbar, status bar, tab and editor are in the platform tree")
            return 0
        finally:
            app.stop()


if __name__ == "__main__":
    sys.exit(main())
