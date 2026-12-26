#!/usr/bin/env python3
"""Compare the tests a validation ledger names with what CI really ran.

A ledger says "done" and names tests. This program does not believe it: it
looks for each name in the code, and for a pass in the logs of finished jobs.

    python3 tools/docs/ledger_evidence.py phase-4-validation.md linux=rust.log windows=...

Printed per section of the ledger: how many tests it names, on which systems
they passed, and by name those that are not in the code any more, failed, or
are in no log. The exit status is 1 when one failed on a system.

A test is a word in backticks that is the name of a test function, or the
start of one before an ellipsis. Words of that shape that name no test are
listed too, because a renamed test looks the same.

Standard library only.
"""

from __future__ import annotations

import re
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from matrix_evidence import ROOT, SYSTEMS, merge  # noqa: E402

LEDGERS = ROOT / "docs/docs/roadmap"
SECTION = re.compile(r"^## (.*?)(?: \{#([\w-]+)\})?$")
# Test names here are sentences; shorter words are mostly functions.
WORD = re.compile(r"`([a-z][a-z0-9_]*…?)`")
RUST = re.compile(
    r"#\[(?:\w+::)?test[^\]]*\]\s*(?:(?:#\[[^\]]*\]|//[^\n]*)\s*)*(?:pub )?(?:async )?fn (\w+)"
)
PYTHON = re.compile(r"^\s*def (test_\w+)", re.M)
SKIP = {"target", "node_modules", ".git"}


def cited(ledger: str) -> dict[str, list[str]]:
    """Section -> the words in it that look like the name of a test."""
    found: dict[str, list[str]] = {}
    section = "(top)"
    for line in ledger.splitlines():
        if head := SECTION.match(line):
            section = head.group(2) or head.group(1)
        for word in WORD.findall(line):
            if word.count("_") >= 3 and word not in found.setdefault(section, []):
                found[section].append(word)
    return found


def defined(root: Path) -> set[str]:
    """Every test function in the code."""
    names: set[str] = set()
    for top in ("crates", "apps", "extensions", "experiments", "tools"):
        for folder, folders, files in (root / top).walk():
            folders[:] = [f for f in folders if f not in SKIP]
            for file in files:
                pattern = {".rs": RUST, ".py": PYTHON}.get(Path(file).suffix)
                if pattern:
                    text = (folder / file).read_text(encoding="utf-8", errors="replace")
                    names.update(pattern.findall(text))
    return names


def judge(words: list[str], tests: set[str], seen: dict[str, dict[str, str]]) -> dict:
    """What the code and the logs say about the words of one section."""
    out: dict = {"tests": 0, "passed": dict.fromkeys(SYSTEMS, 0), "unknown": [], "never": []}
    out["failed"] = defaultdict(list)
    for word in words:
        if word.endswith("…"):
            names = sorted(t for t in tests if t.startswith(word[:-1]))
        else:
            names = [word] if word in tests else []
        if not names:
            out["unknown"].append(word)
            continue
        out["tests"] += 1
        ran = False
        for system in SYSTEMS:
            results = {seen[system][n] for n in names if n in seen[system]}
            ran = ran or bool(results)
            if "FAILED" in results:
                out["failed"][system].append(word)
            elif results:
                out["passed"][system] += 1
        if not ran:
            out["never"].append(word)
    return out


def main(argv: list[str]) -> int:
    logs = []
    for arg in argv[1:]:
        system, _, path = arg.partition("=")
        if system not in SYSTEMS or not path:
            print(f"expected <system>=<log file>, got {arg!r}", file=sys.stderr)
            return 2
        logs.append((system, Path(path).read_text(encoding="utf-8", errors="replace")))
    if not logs:
        print(__doc__, file=sys.stderr)
        return 2
    sections = cited((LEDGERS / argv[0]).read_text(encoding="utf-8"))
    tests, seen = defined(ROOT), merge(logs)
    total, failed = 0, 0
    for section, words in sections.items():
        got = judge(words, tests, seen)
        total += got["tests"]
        counts = ", ".join(f"{s} {n}" for s, n in got["passed"].items())
        print(f"{section}: {got['tests']} tests; passed on {counts}")
        for system, names in got["failed"].items():
            failed += len(names)
            print(f"    failed on {system}: {', '.join(names)}")
        if got["never"]:
            print(f"    in no log: {', '.join(got['never'])}")
        if got["unknown"]:
            print(f"    no test of this name: {', '.join(got['unknown'])}")
    print(f"\n{total} tests named, {failed} failures")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
