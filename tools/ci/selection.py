#!/usr/bin/env python3
"""Select CI validation from the triggering event and the changed files.

Usage:
  selection.py plan  --event E [--ref R] [--draft] [--fork] [--tier T]
                  [--base SHA --head SHA | --changed FILE...] [--github-output PATH]
  selection.py test  --tier T --packages "a b" [--dry-run]
  selection.py check-tiers

The plan is printed as JSON and, with --github-output, written as step outputs.
Standard library only, so it runs before any toolchain is installed.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TIERS_FILE = Path(__file__).with_name("test-tiers.toml")
# Packages whose tests scan every crate's sources (`ide-toolchains`
# `path_lookups`: no PATH lookups outside the toolchain service). They run
# whenever any Rust package is tested, since a change anywhere can break them.
REPOSITORY_SCANS = {"ide-toolchains"}

# Paths that change nothing that is built or tested.
INERT_PREFIXES = ("next-impl/", ".skills/")
INERT_FILES = {"README.md", "AGENTS.md", "CLA.md", "CONTRIBUTING.md", "LICENSE", ".gitignore"}
# Dependency or licence policy: the dependency audit must run.
DEPENDENCY_FILES = {"Cargo.toml", "Cargo.lock", "deny.toml", "rust-toolchain.toml"}
ZERO_SHA = "0" * 40
# The Phase 2.5 WebView candidate: a separate Cargo workspace plus an npm
# package (ADR 0027). It depends on ide-core, so a change to ide-core or
# anything below it also re-validates the candidate.
WEB_PREFIX = "apps/desktop-web/"
WEB_CORE_DEPENDENCY = "ide-core"
# Test data generated from Rust rules outside the candidate that its page
# tests read (NF-028: indentation, folding and sticky-scroll vectors).
WEB_SHARED_DATA = ("crates/ide-workbench/tests/data/",)
# The isolated preview host (NF-021): its own Cargo package outside the
# workspace (it links the browser engine the workbench must not), built
# on the patched Wry of the WebView candidate and the preview channel.
PREVIEW_HOST_PREFIXES = ("apps/preview-host/", "apps/desktop-web/vendor/wry/")
PREVIEW_CHANNEL = "ide-preview-channel"
# The program that runs extensions (EM-016B): its own Cargo package, so that
# no interpreter is linked into Sorite. Its hostile tests run on all three
# systems whenever something they rely on changes.
EXTENSION_HOST_PREFIX = "apps/extension-host/"
EXTENSION_WORKER = "ide-extension-worker"

TIERS = ("none", "fast", "main", "deep", "extended")


class PlanError(Exception):
    pass


# --- workspace model ---------------------------------------------------------


def load_workspace(root: Path = ROOT) -> dict:
    """Return {package: {"dir": rel_dir, "deps": set, "tests": [names], "lib": bool}}."""
    manifest = tomllib.loads((root / "Cargo.toml").read_text())
    ws = manifest["workspace"]
    path_deps = {
        name: spec["path"]
        for name, spec in ws.get("dependencies", {}).items()
        if isinstance(spec, dict) and "path" in spec
    }
    packages = {}
    dir_to_name = {}
    for member in ws["members"]:
        data = tomllib.loads((root / member / "Cargo.toml").read_text())
        name = data["package"]["name"]
        dir_to_name[member] = name
        tests_dir = root / member / "tests"
        tests = sorted(p.stem for p in tests_dir.glob("*.rs")) if tests_dir.is_dir() else []
        packages[name] = {
            "dir": member,
            "raw": data,
            "tests": tests,
            "lib": (root / member / "src" / "lib.rs").exists(),
        }
    for name, pkg in packages.items():
        deps = set()
        for table in _dependency_tables(pkg.pop("raw")):
            for dep, spec in table.items():
                if not isinstance(spec, dict):
                    continue
                if spec.get("workspace"):
                    member = path_deps.get(dep)  # root-relative
                elif "path" in spec:
                    member = os.path.normpath(os.path.join(pkg["dir"], spec["path"]))
                else:
                    member = None
                if member is not None:
                    if member not in dir_to_name:
                        raise PlanError(f"{name}: path dependency {dep} is not a workspace member")
                    deps.add(dir_to_name[member])
        pkg["deps"] = deps
    return packages


def _dependency_tables(data: dict):
    for key in ("dependencies", "dev-dependencies", "build-dependencies"):
        if key in data:
            yield data[key]
    for target in data.get("target", {}).values():
        for key in ("dependencies", "dev-dependencies", "build-dependencies"):
            if key in target:
                yield target[key]


def dependants(packages: dict, changed: set) -> set:
    """Changed packages plus everything that depends on them, transitively."""
    result = set(changed)
    grew = True
    while grew:
        grew = False
        for name, pkg in packages.items():
            if name not in result and pkg["deps"] & result:
                result.add(name)
                grew = True
    return result


def load_tiers(packages: dict, path: Path = TIERS_FILE) -> dict:
    """Return {package: {"fast": [...], "deep": [...]}}; every target must be listed once."""
    tiers = tomllib.loads(path.read_text())
    unknown_tiers = set(tiers) - {"fast", "deep"}
    if unknown_tiers:
        raise PlanError(f"unknown tiers in {path.name}: {sorted(unknown_tiers)}")
    result = {name: {"fast": [], "deep": []} for name in packages}
    for tier in ("fast", "deep"):
        for name, targets in tiers.get(tier, {}).items():
            if name not in packages:
                raise PlanError(f"{path.name}: unknown package {name}")
            for target in targets:
                if target not in packages[name]["tests"]:
                    raise PlanError(f"{path.name}: {name} has no test target {target}")
                result[name][tier].append(target)
    for name, pkg in packages.items():
        listed = result[name]["fast"] + result[name]["deep"]
        missing = sorted(set(pkg["tests"]) - set(listed))
        if missing:
            raise PlanError(f"{path.name}: unclassified test targets in {name}: {missing}")
        twice = sorted({t for t in listed if listed.count(t) > 1})
        if twice:
            raise PlanError(f"{path.name}: {name} lists {twice} in more than one tier")
    return result


# --- planning ----------------------------------------------------------------


# Shared files whose change can be traced to particular packages by comparing
# the two versions (see `narrowed_owners`). Without both versions they still
# select everything.
NARROWABLE_FILES = ("Cargo.lock", "tools/ci/test-tiers.toml")


def _lock_key(entry: dict) -> tuple:
    return (entry["name"], entry.get("version", ""), entry.get("source", ""))


def lock_affected_members(base_text: str, head_text: str, packages: dict) -> set:
    """Workspace packages whose resolved dependency graph differs between two Cargo.lock files.

    An entry counts as changed when it was added, removed, or its checksum or
    dependency list differs. Every lock entry that reaches a changed entry,
    in either version, is affected; the result is the workspace members
    among them (entries without a source)."""
    graphs = []
    entries = []
    for text in (base_text, head_text):
        lock = tomllib.loads(text)
        found = {}
        for entry in lock.get("package", []):
            found[_lock_key(entry)] = (entry.get("checksum", ""), tuple(sorted(entry.get("dependencies", []))))
        entries.append(found)
        by_name = {}
        for key in found:
            by_name.setdefault(key[0], []).append(key)
        # Edges dependency -> dependant. A dependency string is "name",
        # "name version" or "name version (source)".
        reverse = {}
        for key, (_, deps) in found.items():
            for dep in deps:
                parts = dep.split(" ", 2)
                candidates = by_name.get(parts[0], [])
                if len(parts) > 1:
                    candidates = [c for c in candidates if c[1] == parts[1]]
                for target in candidates:
                    reverse.setdefault(target, set()).add(key)
        graphs.append(reverse)
    base, head = entries
    changed = {key for key in set(base) | set(head) if base.get(key) != head.get(key)}
    affected = set(changed)
    queue = list(changed)
    while queue:
        key = queue.pop()
        for reverse in graphs:
            for dependant in reverse.get(key, ()):
                if dependant not in affected:
                    affected.add(dependant)
                    queue.append(dependant)
    return {key[0] for key in affected if not key[2] and key[0] in packages}


def tier_affected_packages(base_text: str, head_text: str) -> set | None:
    """Packages whose test classification differs between two test-tiers.toml files.

    None when anything other than the [fast] and [deep] tables changed."""
    base, head = tomllib.loads(base_text), tomllib.loads(head_text)
    if {k: v for k, v in base.items() if k not in ("fast", "deep")} != {
        k: v for k, v in head.items() if k not in ("fast", "deep")
    }:
        return None
    result = set()
    for tier in ("fast", "deep"):
        old, new = base.get(tier, {}), head.get(tier, {})
        for name in set(old) | set(new):
            if sorted(old.get(name, [])) != sorted(new.get(name, [])):
                result.add(name)
    return result


def narrowed_owners(path: str, read, packages: dict) -> set | None:
    """Packages affected by a change to a NARROWABLE_FILES path, or None for all.

    `read(path, side)` returns the file's text at "base" or "head", or None
    when that version is unavailable (for example the file is new)."""
    if read is None:
        return None
    base_text, head_text = read(path, "base"), read(path, "head")
    if base_text is None or head_text is None:
        return None
    try:
        if path == "Cargo.lock":
            return lock_affected_members(base_text, head_text, packages)
        found = tier_affected_packages(base_text, head_text)
    except (tomllib.TOMLDecodeError, KeyError, TypeError):
        return None
    if found is None or not found <= set(packages):
        return None
    return found


def _is_plan_test(path: str) -> bool:
    """Unit tests of the CI tooling (tools/ci/test_*.py), which the Plan job runs."""
    folder, _, name = path.rpartition("/")
    return folder == "tools/ci" and name.startswith("test_") and name.endswith(".py")


def classify(paths: list[str], packages: dict, read=None) -> dict:
    """Map changed paths to affected packages and flags. Unknown paths widen to all.

    With `read` (see `narrowed_owners`), a change to Cargo.lock or the test
    tier table selects only the packages it affects."""
    owners = sorted(((pkg["dir"] + "/", name) for name, pkg in packages.items()), reverse=True)
    changed = set()
    everything = False
    docs = False
    dependencies = False
    web = False
    preview_host = False
    extension_host = False
    for path in paths:
        if path.startswith(("docs/", "tools/docs/")):
            docs = True
            continue
        if path.startswith(PREVIEW_HOST_PREFIXES):
            preview_host = True
        if path.startswith(WEB_SHARED_DATA):
            web = True
        if path.startswith(WEB_PREFIX):
            web = True
            continue
        if path.startswith(EXTENSION_HOST_PREFIX):
            extension_host = True
            dependencies = dependencies or path.endswith(("/Cargo.toml", "/Cargo.lock"))
            continue
        if path.startswith(PREVIEW_HOST_PREFIXES):
            continue
        if path in INERT_FILES or path.startswith(INERT_PREFIXES):
            continue
        if _is_plan_test(path):
            continue  # The Plan job runs these itself; no Rust job depends on them.
        if path in DEPENDENCY_FILES:
            dependencies = True
        if path in NARROWABLE_FILES:
            found = narrowed_owners(path, read, packages)
            if found is not None:
                changed |= found
                continue
        owner = next((name for prefix, name in owners if path.startswith(prefix)), None)
        if owner is not None:
            changed.add(owner)
            if path.endswith("/Cargo.toml"):
                dependencies = True
        else:
            # Shared configuration, workflows, CI tooling, extensions or an
            # unrecognised path: the impact is unclear, so test everything.
            everything = True
    affected = set(packages) if everything else dependants(packages, changed)
    web = web or everything or WEB_CORE_DEPENDENCY in affected
    preview_host = preview_host or everything or PREVIEW_CHANNEL in affected
    extension_host = extension_host or everything or EXTENSION_WORKER in affected
    return {
        "packages": affected,
        "docs": docs or everything,
        "dependencies": dependencies or everything,
        "web": web,
        "preview_host": preview_host,
        "extension_host": extension_host,
    }


def plan(
    event: str,
    ref: str = "",
    draft: bool = False,
    fork: bool = False,
    requested_tier: str | None = None,
    changed: list[str] | None = None,
    packages: dict | None = None,
    read=None,
) -> dict:
    """Decide what to run. `changed=None` means the changed files are unknown."""
    packages = packages if packages is not None else load_workspace()
    reason = ""
    if event == "schedule":
        tier, reason = "extended", "scheduled run"
    elif event == "workflow_dispatch":
        tier = requested_tier or "deep"
        if tier not in TIERS or tier == "none":
            raise PlanError(f"cannot request tier {tier!r}")
        reason = "requested run"
    elif event in ("pull_request", "merge_group"):
        if event == "pull_request" and draft and not fork:
            tier, reason = "none", "draft pull request: branch pushes run fast validation on the head commit"
        elif event == "pull_request" and draft:
            tier, reason = "fast", "draft pull request from a fork (no branch push run here)"
        else:
            tier, reason = "deep", "ready pull request: merge result"
    elif event == "push":
        if ref == "refs/heads/main":
            tier, reason = "main", "main branch"
        else:
            tier, reason = "fast", "branch push"
    else:
        raise PlanError(f"unsupported event {event!r}")

    whole = tier == "extended" or (event == "workflow_dispatch") or changed is None
    if whole:
        scope = {"packages": set(packages), "docs": True, "dependencies": True, "web": True,
                 "preview_host": True, "extension_host": True}
        if changed is None and not reason.endswith("run"):
            reason += "; changed files unknown, testing everything"
    else:
        scope = classify(changed, packages, read)
        if scope["packages"]:
            scope["packages"] |= REPOSITORY_SCANS & set(packages)

    selected = sorted(scope["packages"]) if tier != "none" else []
    rust = bool(selected)
    result = {
        "tier": tier,
        "reason": reason,
        "rust": rust,
        "packages": " ".join(selected),
        "linux_parts": linux_parts(tier, selected),
        "desktop_smoke": rust and tier in ("main", "deep", "extended") and "sorite-desktop" in selected,
        "other_os": rust and tier in ("deep", "extended"),
        "other_os_tests": rust and tier == "extended",
        # Clippy on Windows and macOS for every Rust change, whatever the
        # tier (ADR 0064): code behind platform conditions is only linted
        # there. Changes to lint tables, the unsafe register, CI tooling
        # or workflows count as Rust changes (they select every package).
        "platform_lint": rust,
        "real_toolchains": tier == "extended",
        # The advisory database changes over time, so ready PRs always audit.
        "dependencies": tier in ("deep", "extended") or (tier != "none" and scope["dependencies"]),
        # Pull requests and main build documentation in the docs workflows.
        "docs": tier in ("fast", "extended") and scope["docs"],
        "web": tier != "none" and scope["web"],
        "preview_host": tier != "none" and scope["preview_host"],
        "extension_host": tier != "none" and scope["extension_host"],
        # Kernel enforcement of agent tree limits in a real systemd user
        # session (ADR 0102, AG-012): whenever process containment may
        # have changed.
        "kernel_cgroup": rust and "ide-process" in selected,
    }
    result["required_jobs"] = required_jobs(result)
    return result


# The packages that draw, whose test programs take longest to build. A
# branch push that tests these and the core does so in two jobs: in one, it
# reached the 45 minutes of the job while its programs were still compiled,
# so nothing was cached either and the next push was no faster (push
# 53234695013 and 53250678014). The extended tier did the same later
# (53266904607), and the tests on Windows with its 60 minutes, so every tier
# and Windows divide them too.
WINDOW = frozenset({"ide-editor-view", "ide-workbench", "sorite-desktop", "sorite-workspace-host", "sorite-perf"})


def linux_parts(tier: str, selected: list[str]) -> list[dict]:
    """The legs of the Linux job: their names and which packages they test."""
    if "ide-core" in selected and WINDOW & set(selected):
        return [{"name": "Linux", "part": "core"}, {"name": "Linux, window", "part": "window"}]
    return [{"name": "Linux", "part": "all"}]


def part_of(part: str, selected: list[str]) -> list[str]:
    """The packages of `selected` that a leg tests. Each is in one leg."""
    if part == "all":
        return selected
    return [name for name in selected if (name in WINDOW) == (part == "window")]


# Job names as they appear in a run (matrix legs expanded). test_selection
# checks them against .github/workflows/ci.yml.
OTHER_OS = ("macos-latest", "windows-latest")
DOTNET_SDKS = ("10.0", "11.0")
# The legs of the real-toolchain job (matrix `slice` values in ci.yml).
REAL_TOOLCHAIN_SLICES = (
    "fuzz", "core", "python", "java", "javascript", "cpp", "tests-coverage",
    "dependencies-packages", "profiling", "debug-acceptance", "webview-acceptance",
)


def required_jobs(flags: dict) -> list[str]:
    """Every job (and matrix leg) the plan selected: `CI result` fails when
    one of them did not run and pass, so a skipped job never counts as
    success where it applied."""
    jobs = ["Unsafe boundary check"]
    if flags["rust"]:
        jobs += [f"Rust ({leg['name']})" for leg in flags["linux_parts"]]
    if flags["other_os"] or flags["platform_lint"]:
        jobs += ["Rust (macos-latest)", "Rust (windows-latest, checks)"]
    if flags["other_os"]:
        jobs += ["Rust (windows-latest)", "Rust (windows-latest, window)"]
    if flags["real_toolchains"]:
        jobs += [f"Real toolchains ({leg})" for leg in REAL_TOOLCHAIN_SLICES]
        jobs += [f".NET SDK {sdk} (opt-in tests)" for sdk in DOTNET_SDKS]
    if flags["dependencies"]:
        jobs.append("Licences and advisories")
    if flags["docs"]:
        jobs.append("Documentation build")
    if flags["web"]:
        jobs.append("WebView candidate (Linux)")
        if flags["other_os"]:
            jobs += [f"WebView candidate ({os})" for os in OTHER_OS]
    if flags.get("preview_host"):
        jobs.append("Preview host (Linux)")
    if flags.get("extension_host"):
        jobs += [f"Extension host ({os})" for os in ("ubuntu-24.04", *OTHER_OS)]
    if flags.get("kernel_cgroup"):
        jobs.append("Kernel cgroup limits (Linux, systemd)")
    return jobs


def git_reader(base: str, head: str):
    """A `read(path, side)` for `classify` that reads files from two commits."""
    # changed_files diffs base...head, so the old side is the merge base.
    try:
        base = subprocess.run(
            ["git", "merge-base", base, head], cwd=ROOT, check=True, capture_output=True, text=True,
        ).stdout.strip()
    except (subprocess.CalledProcessError, FileNotFoundError):
        return None
    revs = {"base": base, "head": head}

    def read(path: str, side: str) -> str | None:
        try:
            return subprocess.run(
                ["git", "show", f"{revs[side]}:{path}"],
                cwd=ROOT, check=True, capture_output=True, text=True,
            ).stdout
        except (subprocess.CalledProcessError, FileNotFoundError):
            return None

    return read


def changed_files(base: str, head: str) -> list[str] | None:
    """Files changed between two commits, or None when the range is unknown."""
    if not base or base == ZERO_SHA or not head:
        return None
    try:
        out = subprocess.run(
            ["git", "diff", "--name-only", f"{base}...{head}"],
            cwd=ROOT, check=True, capture_output=True, text=True,
        ).stdout
    except (subprocess.CalledProcessError, FileNotFoundError):
        return None  # e.g. force-push removed the old head: test everything
    return [line for line in out.splitlines() if line]


# --- test commands -----------------------------------------------------------


# Tests that start a real build and wait for it in a window. Beside the other
# window tests the build gets too little of a small machine (Windows: still
# compiling after 15 s, in runs 53209757512 and 53234740764). They run right
# after those, alone, with the same limits. The second one was still building
# after 15 s in run 53281738920.
ALONE = {"sorite-desktop": ("sorite", [
    "app::ui_tests::an_agents_build_is_approved_from_the_agents_window",
    "app::ui_tests::a_build_report_says_what_took_long_and_opens_its_files",
])}


def _apart(cmd: list[str], selected: list[str]) -> list[list[str]]:
    """`cmd`, and after it the tests of `selected` that run on their own."""
    if "--bins" not in cmd:
        return [cmd]
    alone = [ALONE[name] for name in selected if name in ALONE]
    if not alone:
        return [cmd]
    rest = [arg for _, tests in alone for t in tests for arg in ("--skip", t)]
    packages = cmd[: max(i for i, arg in enumerate(cmd) if arg == "-p") + 2]
    own = [[*packages, "--bin", binary, "--", "--exact", test] for binary, tests in alone for test in tests]
    return [[*cmd, "--", *rest], *own]


def test_commands(tier: str, selected: list[str], packages: dict | None = None) -> list[list[str]]:
    """The exact cargo commands for a tier and package selection."""
    packages = packages if packages is not None else load_workspace()
    tiers = load_tiers(packages)
    unknown = sorted(set(selected) - set(packages))
    if unknown:
        raise PlanError(f"unknown packages: {unknown}")
    if not selected or tier == "none":
        return []
    flags = [arg for name in selected for arg in ("-p", name)]
    if tier in ("fast", "main"):
        commands = []
        for name in selected:
            cmd = ["cargo", "test", "--locked", "-p", name, "--lib", "--bins"]
            if not packages[name]["lib"]:
                cmd.remove("--lib")
            for target in tiers[name]["fast"]:
                cmd += ["--test", target]
            commands += _apart(cmd, [name])
        return commands
    # What one `cargo test` would do, in parts: linked all at once, the test
    # programs filled the disk (extended 53234740764). The packages stay the
    # same in each part, so their features do too.
    targets = sorted({t for name in selected for t in packages[name]["tests"]})
    half = (len(targets) + 1) // 2
    parts = [["--lib", "--bins", "--examples"], targets[:half], targets[half:], ["--doc"]]
    if not any(packages[name]["lib"] for name in selected):
        parts = [["--bins", "--examples"], *parts[1:3]]
    commands = []
    for part in filter(None, parts):
        chosen = part if part[0].startswith("--") else [a for t in part for a in ("--test", t)]
        commands += _apart(["cargo", "test", "--locked", *flags, *chosen], selected)
    if tier == "extended":
        # Repeat timing-sensitive suites to surface intermittent failures.
        for name in selected:
            for target in tiers[name]["deep"]:
                for _ in range(4):
                    commands.append(["cargo", "test", "--locked", "-p", name, "--test", target])
    return commands


def workspace_flags(part: str) -> list[str]:
    """What a job of Windows or macOS builds and tests: everything, or one of
    the two halves that Windows is divided into."""
    if part == "all":
        return ["--workspace"]
    flag, first = ("-p", []) if part == "window" else ("--exclude", ["--workspace"])
    return [*first, *(arg for name in sorted(WINDOW) for arg in (flag, name))]


def workspace_commands(part: str = "all") -> list[list[str]]:
    """Every test of the workspace, as Windows and macOS run them, and after
    them the tests that run on their own. They were only apart on Linux at
    first: extended 53250731306 ran one beside the others on Windows."""
    everything = ["cargo", "test", *workspace_flags(part), "--locked"]
    alone = [own for name, own in ALONE.items() if part == "all" or (name in WINDOW) == (part == "window")]
    tests = [(binary, test) for binary, tests in alone for test in tests]
    rest = [arg for _, test in tests for arg in ("--skip", test)]
    return [[*everything, "--no-fail-fast", *(["--", *rest] if rest else [])],
            *([*everything, "--bin", binary, "--", "--exact", test] for binary, test in tests)]


# --- command line ------------------------------------------------------------


def write_outputs(result: dict, path: str) -> None:
    with open(path, "a", encoding="utf-8") as out:
        for key, value in result.items():
            if isinstance(value, bool):
                text = str(value).lower()
            elif isinstance(value, list):
                text = json.dumps(value)
            else:
                text = str(value)
            out.write(f"{key}={text}\n")


# Below this much free space the test programs that were run make way.
ROOM = 15 * 1000**3
# The same before half of all test programs is linked.
ROOM_FOR_HALF = 55 * 1000**3


def make_room(deps: Path, room: int = ROOM) -> int:
    """Delete test programs already run when the disk is getting full, and
    say how many. A command that needs one again links it again. Extended
    53106713888 filled the disk while it linked its last test program, after
    every test had passed."""
    if not deps.is_dir() or shutil.disk_usage(deps).free >= room:
        return 0
    old = [
        f
        for f in deps.iterdir()
        if f.suffix in ("", ".exe", ".pdb") and f.is_file() and f.stat().st_size > 10_000_000
    ]
    for f in old:
        f.unlink()
    free = shutil.disk_usage(deps).free // 1000**3
    print(f"made room: {len(old)} test programs deleted, {free} GB free", flush=True)
    return len(old)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("plan")
    p.add_argument("--event", required=True)
    p.add_argument("--ref", default="")
    p.add_argument("--draft", action="store_true")
    p.add_argument("--fork", action="store_true")
    p.add_argument("--tier")
    p.add_argument("--base", default="")
    p.add_argument("--head", default="")
    p.add_argument("--changed", nargs="*")
    p.add_argument("--github-output")
    t = sub.add_parser("test")
    t.add_argument("--tier", required=True, choices=TIERS)
    t.add_argument("--packages", required=True)
    t.add_argument("--part", choices=("all", "core", "window"), default="all")
    t.add_argument("--dry-run", action="store_true")
    for name in ("build-workspace", "test-workspace"):
        w = sub.add_parser(name)
        w.add_argument("--part", choices=("all", "core", "window"), default="all")
    sub.add_parser("check-tiers")
    args = parser.parse_args(argv)
    try:
        if args.command == "build-workspace":
            cmd = ["cargo", "build", *workspace_flags(args.part), "--all-targets", "--locked"]
            print("+ " + " ".join(cmd), flush=True)
            return subprocess.run(cmd, cwd=ROOT, check=False).returncode
        if args.command == "test-workspace":
            code = 0
            for cmd in workspace_commands(args.part):
                print("+ " + " ".join(cmd), flush=True)
                # All of them, as `--no-fail-fast` says.
                code = subprocess.run(cmd, cwd=ROOT, check=False).returncode or code
            return code
        if args.command == "check-tiers":
            load_tiers(load_workspace())
            print("every integration test target is classified")
            return 0
        if args.command == "plan":
            load_tiers(load_workspace())
            changed = args.changed if args.changed is not None else changed_files(args.base, args.head)
            # Compare the old and new versions of shared files only for a
            # real range; --changed lists have no versions to compare.
            read = git_reader(args.base, args.head) if args.changed is None and changed is not None else None
            result = plan(args.event, args.ref, args.draft, args.fork, args.tier or None, changed, read=read)
            print(json.dumps(result, indent=2))
            if args.github_output:
                write_outputs(result, args.github_output)
            return 0
        commands = test_commands(args.tier, part_of(args.part, args.packages.split()))
        for cmd in commands:
            print("+ " + " ".join(cmd), flush=True)
            if not args.dry_run:
                if os.environ.get("CI"):
                    many = cmd.count("--test") > 1 and args.tier in ("deep", "extended")
                    make_room(ROOT / "target/debug/deps", ROOM_FOR_HALF if many else ROOM)
                subprocess.run(cmd, cwd=ROOT, check=True)
        if not commands:
            print("no tests selected")
        return 0
    except PlanError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    except subprocess.CalledProcessError as error:
        return error.returncode or 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
