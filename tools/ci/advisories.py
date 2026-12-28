#!/usr/bin/env python3
"""The accepted security notices are the recorded ones, and still needed.

`deny.toml` may leave out a notice only when `tools/ci/advisories.toml` has
the owner's approval for it: by id, for one version of one crate, until a
date. After that date this check fails until the notice was looked at again.
It fails too when a lock file has another version of the crate than the one
that was accepted, or none any more: then the exception has to go.

    python3 tools/ci/advisories.py            # check the repository
"""

from __future__ import annotations

import datetime
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# The workspaces that `cargo deny` checks with `deny.toml` (ci.yml).
LOCKS = [
    "Cargo.lock",
    "apps/desktop-web/src-tauri/Cargo.lock",
    "apps/desktop-web/session-host/Cargo.lock",
    "apps/preview-host/Cargo.lock",
    "apps/extension-host/Cargo.lock",
]
LONGEST = datetime.timedelta(days=30)


def problems(deny: dict, accepted: list[dict], locks: list[dict], today: datetime.date) -> list[str]:
    found = []
    ignored = deny.get("advisories", {}).get("ignore", [])
    ids = [i.get("id") if isinstance(i, dict) else i for i in ignored]
    recorded = [a["id"] for a in accepted]
    for i in ids:
        if i not in recorded:
            found.append(f"deny.toml leaves out {i}, which has no approval in advisories.toml")
    for a in accepted:
        name = f"{a['id']} ({a['crate']} {a['version']})"
        if a["id"] not in ids:
            found.append(f"{name} is accepted but deny.toml does not name it: remove the record")
        if a["review_by"] - a["approved"] > LONGEST:
            found.append(f"{name}: the review is more than {LONGEST.days} days after the approval")
        if today > a["review_by"]:
            found.append(f"{name}: the review was due on {a['review_by']}; the owner decides again")
        versions = {p["version"] for lock in locks for p in lock.get("package", []) if p["name"] == a["crate"]}
        if a["version"] not in versions:
            found.append(f"{name} is not used any more: remove the exception")
        for other in sorted(versions - {a["version"]}):
            if tuple(map(int, other.split("-")[0].split("."))) < tuple(map(int, a["fixed"].split("."))):
                found.append(f"{name}: {a['crate']} {other} is affected too, and was not accepted")
    return found


def elsewhere() -> list[str]:
    """No other policy file may leave out a notice on its own."""
    files = subprocess.run(["git", "ls-files", "*deny.toml", "*audit.toml"], cwd=ROOT, capture_output=True, text=True, check=True)
    found = []
    for f in files.stdout.split():
        if f != "deny.toml" and not f.startswith("experiments/"):
            if tomllib.loads((ROOT / f).read_text()).get("advisories", {}).get("ignore"):
                found.append(f"{f} leaves out a notice; only deny.toml may")
    return found


def main() -> int:
    read = lambda f: tomllib.loads((ROOT / f).read_text())  # noqa: E731
    accepted = read("tools/ci/advisories.toml").get("accepted", [])
    found = problems(read("deny.toml"), accepted, [read(f) for f in LOCKS], datetime.date.today()) + elsewhere()
    for problem in found:
        print(problem)
    if not found:
        due = ", ".join(f"{a['id']} until {a['review_by']}" for a in accepted) or "none"
        print(f"accepted advisories: ok ({due})")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
