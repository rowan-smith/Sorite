#!/usr/bin/env python3
"""Generate the native frontend parity list and test inventory from the
WebView workbench at the current commit (NF-001).

Prints Markdown for docs/docs/roadmap/native-frontend-validation.md. Sources:
the core's built-in command registry (through the ide-workbench example
`parity_commands`), the page's local commands, views, prompts, context-menu
entries, empty and error states, native dialogs of the WebView host, and
the WebView test files. Re-run at the Phase 3 013E freeze commit and diff.

Usage: python3 tools/native-frontend/parity_list.py [--no-cargo] > out.md
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WEB = ROOT / "apps/desktop-web"
SRC = WEB / "src"


def esc(text: str) -> str:
    """Make text safe in an MDX table cell."""
    return (text.replace("|", "\\|").replace("{", "\\{").replace("}", "\\}")
            .replace("<", "&lt;").replace(">", "&gt;"))


def rel(p: Path) -> str:
    return p.relative_to(ROOT).as_posix()


def core_commands() -> list[str]:
    out = subprocess.run(
        ["cargo", "run", "-q", "--locked", "-p", "ide-workbench", "--example", "parity_commands"],
        cwd=ROOT, check=True, capture_output=True, text=True).stdout
    return [l for l in out.splitlines() if l.startswith("| `")]


def local_commands() -> list[tuple[str, str, str]]:
    rows = []
    pat = re.compile(r'localCommand\(\s*"([^"]+)",\s*"([^"]+)"(?:,\s*"([^"]+)")?')
    for f in sorted(SRC.rglob("*.ts*")):
        for m in pat.finditer(f.read_text(encoding="utf-8")):
            rows.append((m.group(1), m.group(2), m.group(3) or "View"))
    # Since PF-007 the page's commands are registered with the core as
    # frontend commands from the session host's table.
    table = WEB / "session-host/src/commands.rs"
    if table.exists():
        tuple_pat = re.compile(r'\(\s*"([a-z]+\.[A-Za-z.]+)",\s*"([^"]+)",\s*"([^"]+)",\s*&\[')
        for m in tuple_pat.finditer(table.read_text(encoding="utf-8")):
            rows.append((m.group(1), m.group(2), m.group(3)))
    seen, unique = set(), []
    for r in rows:
        if r[0] not in seen:
            seen.add(r[0])
            unique.append(r)
    return unique


def first_comment(f: Path) -> str:
    lines = []
    for line in f.read_text(encoding="utf-8").splitlines():
        if line.startswith("//"):
            lines.append(line.lstrip("/ ").strip())
        elif lines or line.strip():
            break
    text = " ".join(lines)
    return (text.split(". ")[0].rstrip(".") + ".") if text else ""


def views() -> list[tuple[str, str]]:
    return [(rel(f), first_comment(f)) for f in sorted((SRC / "workbench").glob("*.tsx"))]


def prompts() -> list[str]:
    text = (SRC / "workbench/Prompts.tsx").read_text(encoding="utf-8")
    return re.findall(r'kind: "([A-Za-z]+)"', text.split("\n\n")[0] if "kind:" in text.split("\n\n")[0] else text)


def native_confirms() -> list[tuple[str, str]]:
    rows = []
    for base in (WEB / "session-host/src", WEB / "src-tauri/src"):
        for f in sorted(base.rglob("*.rs")):
            text = f.read_text(encoding="utf-8")
            for m in re.finditer(r'Confirm\s*\{\s*title:\s*(?:"([^"]*)"|format!\("([^"]*)")', text):
                rows.append((rel(f), m.group(1) or m.group(2)))
            for m in re.finditer(r'confirm\(\s*&host,\s*"([^"]+)"', text):
                rows.append((rel(f), f"Confirm: {m.group(1)}"))
            for m in re.finditer(r'(Pick(?:Folder|File)|SaveFile)\s*\{\s*title:\s*(?:"([^"]*)"|format!\("([^"]*)")', text):
                rows.append((rel(f), f"{m.group(1)}: {m.group(2) or m.group(3)}"))
    return rows


def trust_texts() -> list[tuple[str, str]]:
    """User-visible strings in the page that speak of trust, consent or
    approval: banners, buttons and prompts the native views must keep."""
    rows = []
    pat = re.compile(r'(?:>|")([^<>"{}]*\b(?:[Tt]rust|[Aa]pprov|[Aa]llow|[Cc]onsent)[^<>"{}]*)(?:<|")')
    for f in sorted((SRC / "workbench").glob("*.tsx")):
        for m in pat.finditer(f.read_text(encoding="utf-8")):
            t = " ".join(m.group(1).split())
            if len(t) > 12 and " " in t and "(" not in t and not t.startswith(("//", "aria")):
                rows.append((rel(f), t))
    return sorted(set(rows))


def page_keys() -> list[tuple[str, str]]:
    """Keys the page handles itself, outside the core's key bindings."""
    rows = set()
    pat = re.compile(r'(?:e|event|ev)\.key\s*===\s*"([^"]+)"')
    for f in sorted(SRC.rglob("*.tsx")):
        keys = sorted(set(pat.findall(f.read_text(encoding="utf-8"))))
        if keys:
            rows.add((rel(f), ", ".join(keys)))
    return sorted(rows)


def menu_labels() -> list[tuple[str, str]]:
    rows = []
    for f in sorted((SRC / "workbench").glob("*.ts*")):
        text = f.read_text(encoding="utf-8")
        if "MenuItem" not in text and "items.push" not in text:
            continue
        for m in re.finditer(r'label:\s*(?:"([^"]+)"|`([^`]+)`)', text):
            rows.append((rel(f), m.group(1) or m.group(2)))
    return rows


def states() -> list[tuple[str, str, str]]:
    rows = []
    pat = re.compile(r'className="(empty|error|notice|warning)[^"]*">([^<{]+)')
    for f in sorted((SRC / "workbench").glob("*.tsx")):
        for m in pat.finditer(f.read_text(encoding="utf-8")):
            rows.append((rel(f), m.group(1), " ".join(m.group(2).split())))
    return rows


def count(f: Path, pattern: str) -> int:
    return len(re.findall(pattern, f.read_text(encoding="utf-8"), re.M))


def tests() -> list[tuple[str, int]]:
    rows = [(rel(f), count(f, r'^\s*(?:it|test)\(')) for f in sorted((WEB / "tests").glob("*.test.ts"))]
    for base in (WEB / "src-tauri/tests", WEB / "src-tauri/src", WEB / "session-host/src"):
        for f in sorted(base.rglob("*.rs")):
            n = count(f, r'#\[test\]')
            if n:
                rows.append((rel(f), n))
    rows += [(rel(f), 0) for f in sorted((WEB / "scripts").glob("*")) if f.is_file()]
    return rows


def main() -> None:
    cargo = "--no-cargo" not in sys.argv
    print("#### Commands of the core's registry\n")
    print("| Id | Title | Category | Default shortcut | Listed in | Needs | Trust |")
    print("|---|---|---|---|---|---|---|")
    for row in core_commands() if cargo else []:
        print(row)
    print("\n#### Commands of the WebView page\n")
    print("| Id | Title | Category |")
    print("|---|---|---|")
    for i, t, c in local_commands():
        print(f"| `{i}` | {esc(t)} | {c} |")
    print("\n#### Views and components\n")
    print("| File | What it is |")
    print("|---|---|")
    for f, d in views():
        print(f"| `{f}` | {esc(d)} |")
    print("\n#### Keys the page handles itself\n")
    print("| Where | Keys |")
    print("|---|---|")
    for f, k in page_keys():
        print(f"| `{f}` | {k} |")
    print("\n#### Prompts in the page\n")
    print(", ".join(f"`{k}`" for k in prompts()))
    print("\n#### Native dialogs of the WebView host (confirmations and choosers)\n")
    print("| Where | Title |")
    print("|---|---|")
    for f, t in native_confirms():
        print(f"| `{f}` | {esc(t)} |")
    print("\n#### Trust, consent and approval texts in the page\n")
    print("| Where | Text |")
    print("|---|---|")
    for f, t in trust_texts():
        print(f"| `{f}` | {esc(t)} |")
    print("\n#### Context-menu entries\n")
    print("| Where | Entry |")
    print("|---|---|")
    for f, t in menu_labels():
        print(f"| `{f}` | {esc(t)} |")
    print("\n#### Empty, error and notice states\n")
    print("| Where | Kind | Text |")
    print("|---|---|---|")
    for f, k, t in states():
        print(f"| `{f}` | {k} | {esc(t)} |")
    print("\n#### Test files\n")
    print("| File | Cases |")
    print("|---|---|")
    for f, n in tests():
        print(f"| `{f}` | {n or 'script'} |")


if __name__ == "__main__":
    main()
