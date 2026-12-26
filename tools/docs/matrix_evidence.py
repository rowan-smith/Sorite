#!/usr/bin/env python3
"""Compare the language matrices with what CI really ran on each system.

A cell of docs/docs/roadmap/data/languages/*.json names its evidence tests
and, when verified, the platforms. `language_matrix.py` checks that those
tests exist. This program reads the logs of finished CI jobs and says where
each of them passed, so that a platform is only claimed when it was seen.

    python3 tools/docs/matrix_evidence.py linux=rust.log linux=java.log windows=...

Each argument is `<system>=<log file>`, with system linux, macos or windows.
Printed per cell: the systems on which every evidence test that ran passed,
tests that failed or never ran anywhere, and "Linux", "macOS" or "Windows"
claimed for a CI runner without a passing test there (exit status 1).

A test is recognised by its function name, as cargo prints it. A name that
several files define is reported, since a log cannot tell them apart.

Standard library only.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "docs/docs/roadmap/data/languages"
SYSTEMS = ("linux", "macos", "windows")
# The start of a cell's platform text, for claims about CI runners.
CLAIMS = {"linux": "Linux", "macos": "macOS", "windows": "Windows"}
RESULT = re.compile(r"\btest ((?:\w+::)*\w+)(?: - should panic)? \.\.\. (.*)$")
# With other output in between, the result can stand on a later line.
OUTCOME = re.compile(r"^(?:\S+Z )?(ok|FAILED)\b")
EVIDENCE = re.compile(r"^test:[^:]+::(\w+)$")
STAMP = re.compile(r"^\ufeff?\d{4}-\d\d-\d\dT[\d:.]+Z ")


def results(log: str) -> dict[str, str]:
    """Function name -> "ok" or "FAILED"; a failure outweighs a pass.

    Ignored tests did not run and are left out."""
    found: dict[str, str] = {}
    open_test = None
    for raw in log.splitlines():
        line = STAMP.sub("", raw)
        match = RESULT.search(line)
        if match:
            name, rest = match.group(1).rsplit("::", 1)[-1], match.group(2).strip()
            if rest.startswith("ignored"):
                open_test = None
                continue
            outcome = next((o for o in ("ok", "FAILED") if rest == o or rest.endswith(o)), None)
            if outcome is None:
                open_test = name
                continue
        else:
            late = OUTCOME.match(line)
            if not late or open_test is None:
                continue
            name, outcome = open_test, late.group(1)
        open_test = None
        if found.get(name) != "FAILED":
            found[name] = outcome
    return found


def merge(logs: list[tuple[str, str]]) -> dict[str, dict[str, str]]:
    """System -> function name -> outcome over all logs of that system."""
    seen: dict[str, dict[str, str]] = {s: {} for s in SYSTEMS}
    for system, text in logs:
        for name, outcome in results(text).items():
            if seen[system].get(name) != "FAILED":
                seen[system][name] = outcome
    return seen


def look(cell: dict, seen: dict[str, dict[str, str]]) -> dict:
    """What the logs say about one cell."""
    tests = [m.group(1) for e in cell.get("evidence", []) if (m := EVIDENCE.match(e))]
    passed = {
        s: [t for t in tests if seen[s].get(t) == "ok"] for s in SYSTEMS
    }
    failed = {s: [t for t in tests if seen[s].get(t) == "FAILED"] for s in SYSTEMS}
    claimed = {
        s
        for s in SYSTEMS
        for p in cell.get("platforms", [])
        if p.startswith(CLAIMS[s]) and "CI runner" in p
    }
    return {
        "tests": tests,
        "passed": passed,
        "failed": {s: t for s, t in failed.items() if t},
        "never": [t for t in tests if not any(t in seen[s] for s in SYSTEMS)],
        "unsupported_claims": sorted(s for s in claimed if tests and not passed[s]),
        "unclaimed": sorted(
            s for s in SYSTEMS if s not in claimed and tests and len(passed[s]) == len(tests)
        ),
    }


def main(argv: list[str]) -> int:
    logs = []
    for arg in argv:
        system, _, path = arg.partition("=")
        if system not in SYSTEMS or not path:
            print(f"expected <system>=<log file>, got {arg!r}", file=sys.stderr)
            return 2
        logs.append((system, Path(path).read_text(encoding="utf-8", errors="replace")))
    if not logs:
        print(__doc__, file=sys.stderr)
        return 2
    seen = merge(logs)
    wrong = 0
    for file in sorted(DATA.glob("*.json")):
        if file.name == "schema.json":
            continue
        data = json.loads(file.read_text(encoding="utf-8"))
        print(f"\n{data['name']}")
        for dimension, cell in data["cells"].items():
            got = look(cell, seen)
            total = len(got["tests"])
            counts = ", ".join(f"{s} {len(got['passed'][s])}/{total}" for s in SYSTEMS)
            print(f"  {dimension} ({cell['status']}): {counts if total else 'no test named'}")
            for system, tests in got["failed"].items():
                print(f"    failed on {system}: {', '.join(tests)}")
            if got["never"]:
                print(f"    in no log: {', '.join(got['never'])}")
            if got["unclaimed"]:
                print(f"    passed whole and not claimed: {', '.join(got['unclaimed'])}")
            if got["unsupported_claims"]:
                wrong += 1
                print(f"    CLAIMED WITHOUT A PASS: {', '.join(got['unsupported_claims'])}")
    print(f"\n{wrong} cells claim a CI runner on which none of their tests passed")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
