#!/usr/bin/env python3
"""Refuse the earlier working name outside historical records.

The project was renamed Sorite everywhere on 2026-12-17 (ADR 0097,
docs/docs/development/naming.md). This check reads every tracked file and
its path and fails when the old name appears, case-insensitively, outside
the allow-list below. Each allowed path says why: historical evidence keeps
the names used at the time, and a few tests prove the old ids are no longer
accepted.

    python3 tools/ci/legacy_branding.py            # check the repository
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# Spelled in two parts so this file does not need an exception for itself.
LEGACY = re.compile("ax" + "iom", re.IGNORECASE)

# Prefixes (folders end with "/") and exact paths, with the reason.
ALLOWED: dict[str, str] = {
    # Historical records: what was measured, decided or reviewed at the time.
    "docs/audits/": "audit reports of a pinned revision",
    "docs/docs/roadmap/data/": "recorded measurement data",
    "docs/docs/adr/": "accepted decision records keep their text; amendments explain the rename",
    "docs/docs/roadmap/phase-2-validation.md": "validation ledger",
    "docs/docs/roadmap/phase-2-hardening.md": "validation ledger",
    "docs/docs/roadmap/phase-2-5-feasibility.md": "feasibility record",
    "docs/docs/roadmap/phase-2-5-migration.md": "migration record",
    "docs/docs/roadmap/phase-2-5h.md": "performance hardening record",
    "docs/docs/roadmap/phase-3-validation.md": "validation ledger",
    "docs/docs/roadmap/phase-3a-validation.md": "validation ledger",
    "docs/docs/roadmap/phase-3-acceptance.md": "acceptance evidence of earlier revisions",
    "docs/docs/roadmap/phase-3-independent-review.md": "review of a pinned revision",
    "docs/docs/roadmap/native-frontend-validation.md": "validation ledger",
    "docs/docs/roadmap/unified-ui-validation.md": "validation ledger",
    "docs/docs/roadmap/extension-management-validation.md": "validation ledger",
    "docs/docs/performance.md": "measurements under the names of the time (noted on the page)",
    "docs/docs/roadmap/backlog.md": "P2-6 keeps its decided plan, marked done",
    "next-impl/phase-5-final/001-integrated-acceptance-readiness.md": "superseded amendment, marked so",
    "experiments/": "frozen feasibility experiments",
    # The rename itself.
    "docs/docs/development/naming.md": "the transition guide names the old folders and ids",
    "crates/ide-core/tests/extensions.rs": "proves old ids are not aliases",
    "crates/ide-extensions/src/diagnostics.rs": "proves old ids are not rewritten",
    "crates/ide-extensions/tests/registry.rs": "proves old ids are not aliases",
}


def allowed(path: str) -> bool:
    return any(path == p or (p.endswith("/") and path.startswith(p)) for p in ALLOWED)


def tracked(root: Path) -> list[str]:
    out = subprocess.run(
        ["git", "ls-files", "-z"], cwd=root, check=True, capture_output=True
    ).stdout
    return [p for p in out.decode("utf-8", "surrogateescape").split("\0") if p]


def findings(root: Path, paths: list[str]) -> list[str]:
    found = []
    for path in paths:
        if allowed(path):
            continue
        if LEGACY.search(path):
            found.append(f"{path}: the path uses the old name")
        try:
            data = (root / path).read_bytes()
        except (FileNotFoundError, IsADirectoryError):
            continue
        if b"\0" in data[:8192]:
            text = data.decode("latin-1")
        else:
            text = data.decode("utf-8", "replace")
        for number, line in enumerate(text.splitlines(), 1):
            if LEGACY.search(line):
                found.append(f"{path}:{number}: {line.strip()[:160]}")
    return found


def main() -> int:
    found = findings(ROOT, tracked(ROOT))
    for f in found:
        print(f"error: {f}")
    if found:
        print(
            f"{len(found)} use(s) of the earlier working name. Use Sorite names "
            "(docs/docs/development/naming.md); historical records belong in "
            "ALLOWED with a reason.",
            file=sys.stderr,
        )
        return 1
    print("legacy branding: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
