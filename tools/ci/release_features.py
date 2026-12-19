#!/usr/bin/env python3
"""Product builds never enable test-only features (AG-006 decision, AG-007).

Agent debugger access exists only in controlled test builds until the
owner's acceptance at AG-012. Those builds are the ones compiled with
`ide-core`'s `testing` feature (or as tests). This check resolves the
normal and build dependency graph of every shipped binary, for every
target, and fails if any of them turns on a feature listed in FORBIDDEN.
Dev-dependencies (tests) may enable them.
"""

from __future__ import annotations

import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]

# (manifest, package) for every shipped binary.
PRODUCTS = [
    ("Cargo.toml", "sorite-desktop"),
    ("Cargo.toml", "sorite-preview-host"),
    ("apps/desktop-web/src-tauri/Cargo.toml", "sorite-desktop-web"),
]

# crate -> features a product build must never enable.
FORBIDDEN = {"ide-core": {"testing"}, "ide-process": {"test-hooks"}}

FEATURE_LINE = re.compile(r'([A-Za-z0-9_-]+) feature "([^"]+)"')


def enabled(tree: str) -> set[tuple[str, str]]:
    """(crate, feature) pairs named in `cargo tree -e features` output."""
    return {(m.group(1), m.group(2)) for m in FEATURE_LINE.finditer(tree)}


def violations(tree: str) -> list[str]:
    return sorted(
        f"{crate}/{feature}"
        for crate, feature in enabled(tree)
        if feature in FORBIDDEN.get(crate, set())
    )


def tree(manifest: str, package: str, crate: str) -> str:
    out = subprocess.run(
        [
            "cargo", "tree", "--locked", "--manifest-path", str(ROOT / manifest),
            "-p", package, "-e", "features,normal,build", "--target", "all",
            "-i", crate,
        ],
        capture_output=True, text=True, check=False,
    )
    if out.returncode != 0:
        # A product that does not depend on the crate at all is fine.
        if "did not match any packages" in out.stderr:
            return ""
        sys.exit(f"cargo tree failed for {package}:\n{out.stderr}")
    return out.stdout


def main() -> int:
    failed = []
    for manifest, package in PRODUCTS:
        for crate in FORBIDDEN:
            bad = violations(tree(manifest, package, crate))
            if bad:
                failed.append(f"{package} enables {', '.join(bad)}")
    if failed:
        print("A product build enables a test-only feature:", *failed, sep="\n  ")
        return 1
    print(f"release features: ok ({len(PRODUCTS)} products)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
