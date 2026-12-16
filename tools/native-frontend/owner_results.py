#!/usr/bin/env python3
"""NF-027 owner-run verification: the checklist a person works through on a
physical machine, and the result file that goes back into the ledger.

    python3 tools/native-frontend/owner_results.py list [--session S]
    python3 tools/native-frontend/owner_results.py new --platform windows \
        --machine physical --tester NAME --build PATH_TO_BUILD-INFO.json \
        [--session S ...] --out results-windows.json
    python3 tools/native-frontend/owner_results.py mark results-windows.json S3 fail \
        --note "Orca said 'unlabelled' for the tab menu"
    python3 tools/native-frontend/owner_results.py summary results-windows.json
    python3 tools/native-frontend/owner_results.py selftest

Sessions: M measurements, S screen readers, I input methods, W real windows.
Every check starts `pending`; only a person marks it, on the platform named
in the file. A file from a virtual machine or a CI runner is recorded as
such and clears no pending row (NF-027 condition 2).
"""
import argparse
import json
import platform
import sys
from datetime import datetime, timezone
from pathlib import Path

FORMAT = 1
PLATFORMS = ["windows", "macos", "linux-x11", "linux-wayland"]
STATES = ["pending", "pass", "fail", "skip"]

# (id, session, title, what to do, what to expect). The steps of the
# screen-reader and input-method protocols are referred to by number.
CHECKS = [
    ("M1", "M", "Measurements, default renderer",
     "Run kit.py for both apps (see the kit page, step M).",
     "kit.py check passes; figures recorded against the advisory budgets."),
    ("M2", "M", "Measurements, glow renderer",
     "Repeat M1 with SORITE_RENDERER=glow.",
     "As M1; the result file names the glow renderer."),
    ("M3", "M", "Measurements, wgpu renderer",
     "Repeat M1 with SORITE_RENDERER=wgpu.",
     "As M1; the result file names the wgpu renderer."),
    ("M4", "M", "Start-up with a slow session, cold and warm",
     "slow_start.py make DIR, then slow_start.py perf --native BIN --dir DIR --runs 3, "
     "once after a restart of the machine (cold) and once straight after (warm); on Linux "
     "--cold as root drops the file cache instead of a restart.",
     "Each line has first_visible_frame_ms, usable_ms and splash_shown true; note the drive "
     "(SSD, HDD, network) and which runs were cold."),
    ("S1", "S", "Editor protocol steps 1-12",
     "Follow docs/docs/testing/screen-reader-protocol.md with this reader.",
     "Each step announces what the protocol names; note anything else."),
    ("S2", "S", "Large documents (protocol steps 2-5 on 20,000 lines)",
     "Read by line, say-all, Ctrl+End and Ctrl+Home in the large file.",
     "Reading continues in order without skips; decides a platform text provider."),
    ("S3", "S", "Welcome page",
     "Close the folder (or start with none). Tab through the page; open a recent project's menu with Shift+F10 or the Menu key.",
     "Buttons named New Project, Clone, Open Folder, Open Workspace; each recent project as 'Open <name>'; the menu's items read and Escape returns focus."),
    ("S4", "S", "Activity bars and tool windows",
     "Tab to the left bar; arrow through it; open Tests, Run and Notifications.",
     "Each tool announced as a tab with its selected state; the window's title read when it opens."),
    ("S5", "S", "Editor tabs and the tab menu",
     "Focus a tab; Shift+F10; arrow through the menu; Escape.",
     "Tab name with 'modified' or 'pinned'; menu items read in order (Save, Copy Path, Close Editor, Close Others...); focus back on the tab."),
    ("S6", "S", "Explorer tree and its menu",
     "Arrow through the Project tree, expand a folder, open its menu.",
     "Tree items with level and expanded state; menu items read; Find in Folder moves focus to Search."),
    ("S7", "S", "Command palette and pickers (popups)",
     "Ctrl+Shift+P (Cmd+Shift+P on macOS), type, arrow; then the line ending picker from the status bar.",
     "The field, then the selected item as it moves; the chosen item applied. Note popups announced late or not at all (checkpoint C limit)."),
    ("S8", "S", "Dialogs",
     "Open Settings, New Project (a tool template up to Review), and an AI preview if AI is set up.",
     "Title, each field's label, the default button; Escape closes and focus returns."),
    ("S9", "S", "Status bar",
     "Move to the status bar items (Tab or the reader's navigation).",
     "Each item read as a button with its text and description; activating Spaces opens the indentation picker."),
    ("S10", "S", "Notifications",
     "Cause an error (save over a read-only file) and a background operation (Discover tests).",
     "Announced without moving focus; the activity item reads the running operation."),
    ("S11", "S", "HTTP Requests, Documentation, Tests windows",
     "Send a request from a .http file; open a documentation page; run tests with coverage.",
     "Response status and headers read; documentation page read as text with links; test results and coverage summary read."),
    ("I1", "I", "Input-method protocol steps 1-11",
     "Follow docs/docs/testing/input-method-protocol.md with each input method.",
     "Each step behaves as the protocol says."),
    ("I2", "I", "Input methods in workbench fields",
     "Compose in the Welcome search, the New Project name field, the Settings search and the HTTP request editor.",
     "Pre-edit shown at the caret, candidates beside it, the commit inserted once."),
    ("W1", "W", "Scales 100, 150 and 200 %",
     "Run W2-W11 at each scale (move the window between displays once).",
     "Text sharp, nothing clipped or overlapping, hit targets where they are drawn."),
    ("W2", "W", "Docks, splitters and tab drag",
     "Resize each dock; drag a tab to another group and back.",
     "Sizes follow the pointer; the tab lands where dropped."),
    ("W3", "W", "Popups near window edges",
     "Open completion, the palette and a context menu near each window edge.",
     "Each stays readable; record any that is cut off (checkpoint C limit)."),
    ("W4", "W", "Context menus run on their entry",
     "Tab menu Close Others on a background tab; Explorer Copy Relative Path; Reveal in File Manager; Open in Terminal on a subfolder.",
     "Only that tab group changes; the path is copied; the file manager shows the item; the terminal starts in that folder."),
    ("W5", "W", "Welcome, New Project and Clone",
     "New Project with a file template; then cargo new or dotnet new (Review shows command, folder and destination before Run); Clone a small public repository.",
     "Nothing runs before Run; the project is made and not opened, trusted or started; Clone shows the provider's form."),
    ("W6", "W", "Recent projects across windows",
     "New Window; open a project there; pin, label and remove it from the first window's Welcome page.",
     "Both windows show the same list; changes appear in the other window."),
    ("W7", "W", "Status bar pickers",
     "Change line endings, language mode and indentation from the status bar.",
     "The file saves with the new endings; files like it get the language; the language's indentation changes."),
    ("W8", "W", "Coverage in the editor",
     "Import an lcov or Cobertura report; open a covered file; compare two reports; Clear Coverage.",
     "Gutter glyphs + ~ - on covered, partial and missed lines; the comparison lists changed lines; marks go away."),
    ("W9", "W", "Settings export and import",
     "Export settings to a file, change a setting, import the file.",
     "The setting returns; the notice lists applied, unchanged and skipped settings; no secret is in the file."),
    ("W10", "W", "Preview and panel hosts",
     "Open a Markdown preview and an extension web panel (PV-12, PV-13).",
     "The preview shows the page, follows the caret, and returns memory when closed. "
     "Linux: the panel works as the ledger's scripts. Windows and macOS: the preview "
     "opens in its own window; a panel shows its refusal naming WebRTC and loads nothing."),
    ("W11", "W", "Splash and first launch",
     "Start BIN with SORITE_CONFIG_DIR=DIR/config after slow_start.py make DIR (and --theme light "
     "for a second DIR); then start BIN with SORITE_CONFIG_DIR set to a new empty folder.",
     "The splash appears only while the tabs are still opening, opaque, in the theme's colours "
     "and sharp at this scale; it never blocks input past 3 s. The empty folder shows Welcome to "
     "Sorite once; Skip or Done is remembered after a restart."),
]


def checks(sessions: set[str] | None):
    return [c for c in CHECKS if sessions is None or c[1] in sessions]


def new(a) -> int:
    build = None
    if a.build:
        try:
            build = json.loads(Path(a.build).read_text())
        except (OSError, ValueError) as e:
            print(f"cannot read the build information: {e}")
            return 2
    doc = {
        "format": FORMAT,
        "tool": "tools/native-frontend/owner_results.py",
        "platform": a.platform,
        "machine": a.machine,
        "tester": a.tester,
        "created": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "os_version": platform.platform(),
        "build": build or {"unavailable": "no BUILD-INFO.json given"},
        "assistive": a.assistive or "",
        "checks": [
            {"id": i, "session": s, "title": t, "do": d, "expect": e,
             "state": "pending", "note": ""}
            for (i, s, t, d, e) in checks(set(a.session) if a.session else None)
        ],
    }
    Path(a.out).write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n")
    print(f"{len(doc['checks'])} checks written to {a.out}")
    return 0


def mark(a) -> int:
    path = Path(a.file)
    doc = json.loads(path.read_text())
    found = [c for c in doc["checks"] if c["id"] == a.id]
    if not found:
        print(f"no check {a.id} in {a.file}")
        return 2
    found[0]["state"] = a.state
    found[0]["note"] = a.note or found[0]["note"]
    path.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + "\n")
    return 0


def summary_text(doc) -> str:
    counts = {s: 0 for s in STATES}
    for c in doc["checks"]:
        counts[c["state"]] = counts.get(c["state"], 0) + 1
    machine = doc["machine"]
    lines = [
        f"### {doc['platform']}, {machine} machine, {doc.get('tester') or 'unnamed tester'}",
        "",
        f"Build: {json.dumps(doc['build'])}. OS: {doc['os_version']}."
        + (f" Assistive technology: {doc['assistive']}." if doc.get("assistive") else ""),
        "",
    ]
    if machine != "physical":
        lines += ["Not a physical machine: these results clear no pending row.", ""]
    lines += [", ".join(f"{k} {v}" for k, v in counts.items()), "",
              "| Check | Result | Note |", "|---|---|---|"]
    for c in doc["checks"]:
        note = c["note"].replace("|", "\\|")
        lines.append(f"| {c['id']} {c['title']} | {c['state']} | {note} |")
    return "\n".join(lines) + "\n"


def summary(a) -> int:
    print(summary_text(json.loads(Path(a.file).read_text())), end="")
    return 0


def list_checks(a) -> int:
    for (i, s, t, d, e) in checks(set(a.session) if a.session else None):
        print(f"{i}  {t}\n    do:     {d}\n    expect: {e}")
    return 0


def selftest() -> int:
    ids = [c[0] for c in CHECKS]
    assert len(ids) == len(set(ids)), "duplicate check ids"
    assert all(c[1] in "MSIW" and all(c[2:]) for c in CHECKS)
    import tempfile
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "r.json"
        ns = argparse.Namespace(build=None, platform="linux-x11", machine="virtual",
                                tester="t", assistive="", session=["S"], out=str(out))
        assert new(ns) == 0
        doc = json.loads(out.read_text())
        assert {c["session"] for c in doc["checks"]} == {"S"}
        assert all(c["state"] == "pending" for c in doc["checks"])
        assert mark(argparse.Namespace(file=str(out), id="S3", state="fail", note="a|b")) == 0
        assert mark(argparse.Namespace(file=str(out), id="X9", state="pass", note=None)) == 2
        text = summary_text(json.loads(out.read_text()))
        assert "clear no pending row" in text and "| S3 Welcome page | fail | a\\|b |" in text, text
    print("owner_results selftest: ok")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    ls = sub.add_parser("list")
    ls.add_argument("--session", action="append", choices=list("MSIW"))
    n = sub.add_parser("new")
    n.add_argument("--platform", required=True, choices=PLATFORMS)
    n.add_argument("--machine", required=True, choices=["physical", "virtual", "ci-runner"])
    n.add_argument("--tester", default="")
    n.add_argument("--assistive", help="screen reader or input methods and their versions")
    n.add_argument("--build", help="BUILD-INFO.json from the development build archive")
    n.add_argument("--session", action="append", choices=list("MSIW"))
    n.add_argument("--out", required=True)
    m = sub.add_parser("mark")
    m.add_argument("file")
    m.add_argument("id")
    m.add_argument("state", choices=STATES)
    m.add_argument("--note")
    s = sub.add_parser("summary")
    s.add_argument("file")
    sub.add_parser("selftest")
    a = ap.parse_args()
    return {"list": list_checks, "new": new, "mark": mark, "summary": summary,
            "selftest": lambda _: selftest()}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
