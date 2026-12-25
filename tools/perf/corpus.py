#!/usr/bin/env python3
"""Dogfooding corpus (P4-001): fetch, measure and run the pinned public
repositories in tools/perf/corpus.toml.

    corpus.py check
    corpus.py fetch --allow-network [--cache DIR] [--tier ci|manual|all] [--only ID,...]
    corpus.py measure [--cache DIR] [--tier ...] [--only ...]
    corpus.py run --perf target/release/sorite-perf --machine virtual|ci-runner|physical
                  --out runs.json [--cache DIR] [--tier ...] [--only ...] [--trust]
    corpus.py setup --perf target/release/sorite-perf [--cache DIR] [--only ...]

Repositories are never vendored. ``fetch`` needs ``--allow-network``: it
contacts the hosts in the manifest and nothing else, and checks out exactly
the pinned commit (shallow) into the cache folder (default
``~/.cache/sorite-corpus``), outside this repository.

Corpus repositories are untrusted. ``run`` opens them restricted, so no
language server, build tool or workspace program starts. ``--trust`` lets
the session start language services for semantic readiness; use it only on
an isolated runner (the extended CI tier or a throwaway VM).

``setup`` asks Sorite what each fetched repository needs (P4-037) and
compares it with the expectations written by hand in corpus-setup.toml. It
opens them restricted and never uses the network.

Every figure is advisory and recorded with the machine it came from.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "tools" / "perf" / "corpus.toml"
SETUP = ROOT / "tools" / "perf" / "corpus-setup.toml"
# What a C or C++ toolchain is called differs by machine.
COMPILERS = {"GCC", "Clang", "MSVC", "compiler"}
NOT_LANGUAGES = {"url", "commit", "loose", "notes"}
SIZES = {"small", "medium", "large"}
TIERS = {"ci", "manual"}
REQUIRED = ("url", "commit", "licence", "size", "ecosystems", "tier", "alternate", "open", "search", "file_query", "symbol")
GIT_TIMEOUT = 1800


def load(path: Path = MANIFEST) -> dict:
    with open(path, "rb") as f:
        return tomllib.load(f)


def problems(doc: dict) -> list[str]:
    out = []
    entries = doc.get("entries", {})
    if not entries:
        out.append("no entries")
    for name, e in entries.items():
        for key in REQUIRED:
            if key not in e:
                out.append(f"{name}: missing {key}")
        if not re.fullmatch(r"[0-9a-f]{40}", str(e.get("commit", ""))):
            out.append(f"{name}: commit must be a full SHA")
        if not str(e.get("url", "")).startswith("https://"):
            out.append(f"{name}: url must be https")
        if e.get("size") not in SIZES:
            out.append(f"{name}: size must be one of {sorted(SIZES)}")
        if e.get("tier") not in TIERS:
            out.append(f"{name}: tier must be one of {sorted(TIERS)}")
        for rel in e.get("open", []):
            if rel.startswith("/") or ".." in Path(rel).parts:
                out.append(f"{name}: open path {rel} must be relative inside the repository")
    for name, s in doc.get("sets", {}).items():
        for r in s.get("roots", []):
            if r not in entries:
                out.append(f"set {name}: unknown entry {r}")
        if len(s.get("roots", [])) < 2:
            out.append(f"set {name}: needs two roots or more")
        if s.get("tier") not in TIERS:
            out.append(f"set {name}: tier must be one of {sorted(TIERS)}")
    return out


def selected(doc: dict, tier: str, only: str | None) -> list[str]:
    names = [n for n, e in doc["entries"].items() if tier == "all" or e["tier"] == tier]
    if only:
        wanted = only.split(",")
        unknown = [w for w in wanted if w not in doc["entries"] and w not in doc.get("sets", {})]
        if unknown:
            raise SystemExit(f"unknown entries: {', '.join(unknown)}")
        names = [n for n in wanted if n in doc["entries"]]
    return names


def selected_sets(doc: dict, tier: str, only: str | None) -> list[str]:
    sets = doc.get("sets", {})
    if only:
        return [n for n in only.split(",") if n in sets]
    return [n for n, s in sets.items() if tier == "all" or s["tier"] == tier]


def git(*args: str, cwd: Path | None = None) -> str:
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True, timeout=GIT_TIMEOUT).stdout.strip()


def fetch_one(name: str, e: dict, cache: Path) -> str:
    dest = cache / name
    if (dest / ".git").exists():
        try:
            if git("rev-parse", "HEAD", cwd=dest) == e["commit"]:
                return "cached"
        except subprocess.CalledProcessError:
            pass
    dest.mkdir(parents=True, exist_ok=True)
    git("init", "-q", cwd=dest)
    # Workspace hooks and filters never run: no checkout hooks exist in a
    # fresh repository, and LFS smudging is off.
    git("-c", "filter.lfs.smudge=", "-c", "filter.lfs.process=", "fetch", "-q", "--depth", "1", e["url"], e["commit"], cwd=dest)
    git("-c", "filter.lfs.smudge=", "-c", "filter.lfs.process=", "-c", "core.hooksPath=/dev/null", "checkout", "-q", "--force", "FETCH_HEAD", cwd=dest)
    head = git("rev-parse", "HEAD", cwd=dest)
    if head != e["commit"]:
        raise SystemExit(f"{name}: checked out {head}, expected {e['commit']}")
    return "fetched"


def measure_one(name: str, e: dict, cache: Path) -> dict:
    dest = cache / name
    if not (dest / ".git").exists():
        return {"name": name, "missing": True}
    files = git("ls-files", "-z", cwd=dest).split("\0")
    files = [f for f in files if f]
    total = 0
    for f in files:
        try:
            total += (dest / f).lstat().st_size
        except OSError:
            pass
    missing = [rel for rel in e["open"] if not (dest / rel).is_file()]
    return {"name": name, "commit": e["commit"], "files": len(files), "mib": round(total / 1048576, 1), "missing_open_files": missing}


def perf_args(e: dict, path: Path, trust: bool) -> list[str]:
    args = ["--json", "--corpus", str(path)]
    for rel in e.get("open", []):
        args += ["--open", rel]
    for key, flag in (("search", "--search"), ("file_query", "--file-query"), ("symbol", "--symbol")):
        if e.get(key):
            args += [flag, str(e[key])]
    if trust:
        args.append("--trust")
    return args


def set_args(doc: dict, s: dict, cache: Path, trust: bool) -> list[str]:
    first, *rest = s["roots"]
    args = ["--json", "--corpus", str(cache / first)]
    for r in rest:
        args += ["--corpus-root", str(cache / r)]
    if s.get("search"):
        args += ["--search", s["search"]]
    if trust:
        args.append("--trust")
    return args


def environment(machine: str) -> dict:
    def sh(*cmd):
        try:
            return subprocess.run(cmd, capture_output=True, text=True, timeout=20).stdout.strip()
        except (OSError, subprocess.TimeoutExpired):
            return None

    cpu = None
    if Path("/proc/cpuinfo").exists():
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                cpu = line.split(":", 1)[1].strip()
                break
    mem = None
    if Path("/proc/meminfo").exists():
        first = Path("/proc/meminfo").read_text().split("\n", 1)[0]
        mem = round(int(first.split()[1]) / 1048576, 1)
    return {
        "machine": machine,
        "os": platform.platform(),
        "cpu": cpu,
        "cpus": os.cpu_count(),
        "memory_gib": mem,
        "sorite_commit": sh("git", "-C", str(ROOT), "rev-parse", "HEAD"),
        "python": platform.python_version(),
    }


def setup_differences(expected: dict, got: dict) -> list[str]:
    """What Sorite's summary says that the hand-written one does not, and
    the reverse. What is installed on this machine makes no difference."""
    needs: dict[str, set[str]] = {}
    loose = set()
    for lang in got["languages"]:
        for n in lang["needs"]:
            if n["for"] == "single files":
                loose.add(lang["language"])
            elif n["for"] in ("toolchain", "build"):
                tool = "compiler" if n["tool"] in COMPILERS else n["tool"]
                wanted = "undecided" if n["state"] == "undecided" else n["wanted"]
                needs.setdefault(lang["language"], set()).add(f"{tool} {wanted}".strip())
    out = []
    wanted_needs = {k: set(v) for k, v in expected.items() if k not in NOT_LANGUAGES}
    for language in sorted(needs.keys() | wanted_needs.keys()):
        have, want = needs.get(language, set()), wanted_needs.get(language, set())
        out += [f"{language}: not said: {n}" for n in sorted(want - have)]
        out += [f"{language}: not expected: {n}" for n in sorted(have - want)]
    if loose != set(expected.get("loose", [])):
        out.append(f"loose files: {sorted(loose)}, expected {sorted(expected.get('loose', []))}")
    notes = [text for _, text in got["notes"]]
    out += [f"no note about {w}" for w in expected.get("notes", []) if not any(w in t for t in notes)]
    if len(notes) != len(expected.get("notes", [])):
        out.append(f"notes: {notes}")
    return out


def compare_setup(perf: str, cache: Path, only: str | None) -> int:
    expected = load(SETUP)
    corpus = load()["entries"]
    wrong = compared = 0
    for name, want in expected.items():
        if only and name not in only.split(","):
            continue
        path, commit = cache / name, want.get("commit") or corpus[name]["commit"]
        if not (path / ".git").exists():
            print(f"{name}: not fetched, not compared")
            continue
        if git("rev-parse", "HEAD", cwd=path) != commit:
            print(f"{name}: another commit, not compared")
            continue
        got = run_perf(perf, ["--setup", str(path)], 300)
        found = [str(got["error"])] if "error" in got else setup_differences(want, got)
        compared += 1
        wrong += bool(found)
        print(f"{name}: " + ("; ".join(found) or f"as expected ({got['ms']} ms)"))
    print(f"{compared} compared, {wrong} different")
    return 1 if wrong or not compared else 0


def run_perf(perf: str, args: list[str], timeout: float) -> dict:
    try:
        p = subprocess.run([perf, *args], capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return {"error": f"timed out after {timeout:.0f} s"}
    if p.returncode != 0:
        return {"error": f"exit {p.returncode}", "stderr": p.stderr[-4000:]}
    try:
        return json.loads(p.stdout)
    except json.JSONDecodeError:
        return {"error": "output was not JSON", "stdout": p.stdout[-4000:]}


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("check")
    for name in ("fetch", "measure", "run", "setup"):
        p = sub.add_parser(name)
        p.add_argument("--cache", default=str(Path.home() / ".cache" / "sorite-corpus"))
        p.add_argument("--tier", choices=["ci", "manual", "all"], default="ci")
        p.add_argument("--only")
        if name == "fetch":
            p.add_argument("--allow-network", action="store_true", help="consent to contact the hosts in the manifest")
        if name == "setup":
            p.add_argument("--perf", required=True, help="sorite-perf")
        if name == "run":
            p.add_argument("--perf", required=True, help="sorite-perf (release build)")
            p.add_argument("--machine", required=True, choices=["virtual", "ci-runner", "physical"])
            p.add_argument("--out", required=True)
            p.add_argument("--trust", action="store_true", help="start language services (isolated runners only)")
            p.add_argument("--timeout", type=float, default=1800)
    a = ap.parse_args(argv)
    doc = load()
    issues = problems(doc)
    if a.cmd == "check" or issues:
        for i in issues:
            print(f"corpus.toml: {i}", file=sys.stderr)
        if not issues:
            print(f"corpus.toml: ok ({len(doc['entries'])} entries, {len(doc.get('sets', {}))} sets)")
        return 1 if issues else 0
    cache = Path(a.cache).expanduser()
    if cache.resolve().is_relative_to(ROOT):
        raise SystemExit("the cache folder must be outside the repository (corpus repositories are never vendored)")
    if a.cmd == "setup":
        return compare_setup(a.perf, cache, a.only)
    names = selected(doc, a.tier, a.only)
    if a.cmd == "fetch":
        if not a.allow_network:
            raise SystemExit("fetch contacts the hosts in corpus.toml; pass --allow-network to consent")
        needed = set(names)
        for s in selected_sets(doc, a.tier, a.only):
            needed.update(doc["sets"][s]["roots"])
        for n in sorted(needed):
            print(f"{n}: {fetch_one(n, doc['entries'][n], cache)}", flush=True)
        return 0
    if a.cmd == "measure":
        print(json.dumps([measure_one(n, doc["entries"][n], cache) for n in names], indent=2))
        return 0
    runs = {}
    for n in names:
        e = doc["entries"][n]
        path = cache / n
        if not (path / ".git").exists():
            runs[n] = {"error": "not fetched"}
            continue
        print(f"run {n}", file=sys.stderr, flush=True)
        runs[n] = {"entry": {k: e[k] for k in ("url", "commit", "size", "ecosystems")}, "measure": measure_one(n, e, cache),
                   "report": run_perf(a.perf, perf_args(e, path, a.trust), a.timeout)}
    for s in selected_sets(doc, a.tier, a.only):
        spec = doc["sets"][s]
        if not all((cache / r / ".git").exists() for r in spec["roots"]):
            runs[f"set:{s}"] = {"error": "a root is not fetched"}
            continue
        print(f"run set {s}", file=sys.stderr, flush=True)
        runs[f"set:{s}"] = {"roots": spec["roots"], "report": run_perf(a.perf, set_args(doc, spec, cache, a.trust), a.timeout)}
    out = {"tool": "corpus.py", "trusted": a.trust, "environment": environment(a.machine), "runs": runs}
    Path(a.out).write_text(json.dumps(out, indent=2) + "\n")
    print(f"wrote {a.out}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
