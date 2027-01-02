#!/usr/bin/env python3
"""Use the current Sorite build on a disposable copy of a repository.

    dogfood.py start <folder> [--repo <checkout>] [--trust] [--calls N] [--minutes N]
    dogfood.py sync  <folder>
    dogfood.py ask   <folder> list | describe TOOL | call TOOL [JSON] | status
    dogfood.py stop  <folder>

`start` copies the files Git tracks, and nothing else, into <folder>/work,
marks the copy as disposable and starts one Sorite on it that stays open
between commands (`sorite-dev-mcp cli session`). `sync` brings the copy up
to date after edits in the checkout. Nothing is ever copied back. `stop`
ends the session, prints what was used and removes the copy; the record of
calls stays in <folder>/calls.jsonl.

Untracked and ignored files are left out, so a local secret does not reach
the copy. The copy shares its content with the agent that runs this script,
which can read the checkout anyway. --trust lets language servers run the
copy's build scripts: only for code you would build yourself.
"""

import argparse
import json
import os
import shutil
import stat
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MARKER = ".sorite-dogfood-fixture"
MAX_FILES = 20_000


def tracked(repo: Path) -> list[str]:
    """Regular files Git tracks that exist in the checkout, plus new files
    that were staged. Links and submodules are left out."""
    out = subprocess.run(
        ["git", "-C", str(repo), "ls-files", "-z", "--stage"],
        check=True, capture_output=True,
    ).stdout.decode()
    found = []
    for entry in filter(None, out.split("\0")):
        meta, path = entry.split("\t", 1)
        if meta.startswith("100"):
            found.append(path)
    if len(found) > MAX_FILES:
        raise SystemExit(f"more than {MAX_FILES} tracked files")
    return found


def left_out(repo: Path) -> str:
    """A line naming new files that the copy does not have, or nothing.
    Without it an answer that lacks them looks complete."""
    out = subprocess.run(
        ["git", "-C", str(repo), "ls-files", "-z", "--others", "--exclude-standard"],
        check=True, capture_output=True,
    ).stdout.decode()
    new = sorted(filter(None, out.split("\0")))
    if not new:
        return ""
    more = f" and {len(new) - 5} more" if len(new) > 5 else ""
    return (f"\nnot in the copy, because Git does not track them: {', '.join(new[:5])}{more}"
            " (`git add -N` the ones to include, then `sync`)")


def sync(repo: Path, work: Path) -> tuple[int, int]:
    """Copy what changed and remove what Git no longer tracks. How many
    files were written and removed."""
    listing = work.parent / "copied.json"
    before = set(json.loads(listing.read_text())) if listing.is_file() else set()
    now, written = set(), 0
    for name in tracked(repo):
        source, target = repo / name, work / name
        try:
            info = source.lstat()
        except FileNotFoundError:
            continue
        # A tracked file may have been replaced by a link since.
        if not stat.S_ISREG(info.st_mode) or not within(source.parent, repo):
            continue
        now.add(name)
        data = source.read_bytes()
        if target.is_file() and target.read_bytes() == data:
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        written += 1
    gone = before - now
    for name in gone:
        (work / name).unlink(missing_ok=True)
    listing.write_text(json.dumps(sorted(now)))
    return written, len(gone)


def within(path: Path, root: Path) -> bool:
    return path.resolve().is_relative_to(root.resolve())


def adapter() -> Path:
    name = "sorite-dev-mcp" + (".exe" if os.name == "nt" else "")
    return Path(os.environ.get("SORITE_DOGFOOD_BIN", ROOT / "target/debug")) / name


def ask(folder: Path, args: list[str]) -> int:
    return subprocess.run([adapter(), "cli", "ask", str(folder / "session"), *args]).returncode


def start(args: argparse.Namespace) -> int:
    folder, repo = Path(args.folder).absolute(), Path(args.repo).resolve()
    if folder.exists():
        raise SystemExit(f"{folder} exists; name a new folder")
    if folder.resolve().is_relative_to(repo):
        raise SystemExit("the copy is made outside the checkout")
    program = adapter()
    sorite = program.with_name("sorite" + program.suffix)
    for needed in (program, sorite):
        if not needed.is_file():
            raise SystemExit(
                f"{needed} is missing: cargo build -p sorite-desktop "
                "--features dev-agent-bridge -p sorite-dev-mcp"
            )
    folder.mkdir(mode=0o700, parents=True)
    folder = folder.resolve()
    work, trial = folder / "work", f"dogfood-{os.getpid()}"
    work.mkdir()
    began = time.monotonic()
    written, _ = sync(repo, work)
    (work / MARKER).write_text(f"sorite-trial/1 {trial}\n")
    (folder / "repo.txt").write_text(f"{repo}\n")
    # A build that replaces the program must not disturb a running session.
    for program_file in (program, sorite):
        shutil.copy2(program_file, folder / program_file.name)
    command = [
        str(folder / program.name), "--sorite", str(folder / sorite.name),
        "--workspace", str(work), "--trial", trial, "--share",
        "--calls", str(args.calls), "--minutes", str(args.minutes),
    ]
    if args.trust:
        command.append("--trust")
    command += ["cli", "session", str(folder / "session")]
    if sys.platform == "linux" and not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        command = ["xvfb-run", "-a", *command]
    with open(folder / "session.log", "wb") as log:
        process = subprocess.Popen(
            command, stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True
        )
    while not (folder / "session/state.json").is_file():
        if process.poll() is not None:
            print((folder / "session.log").read_text(), file=sys.stderr)
            return 1
        time.sleep(0.05)
    print(f"copied {written} files; ready after {time.monotonic() - began:.1f} s"
          + left_out(repo))
    return 0


def summary(calls: list[dict]) -> str:
    """What a session used, by tool."""
    tools: dict[str, list[dict]] = {}
    for call in calls:
        tools.setdefault(call["tool"], []).append(call)
    lines = [f"{len(calls)} calls, {sum(not c['ok'] for c in calls)} refused, "
             f"{sum(c['ms'] for c in calls) / 1000:.1f} s waiting, "
             f"{sum(c['bytes'] for c in calls) / 1024:.0f} KiB of answers"]
    for name, made in sorted(tools.items(), key=lambda t: -len(t[1])):
        ms = sorted(c["ms"] for c in made)
        lines.append(f"  {name}: {len(made)}, median {ms[len(ms) // 2]:.0f} ms, "
                     f"longest {ms[-1]:.0f} ms, refused {sum(not c['ok'] for c in made)}")
    return "\n".join(lines)


def stop(folder: Path) -> int:
    if not (folder / "repo.txt").is_file():
        raise SystemExit(f"{folder} was not made by this script")
    ask(folder, ["close"])
    ended = folder / "session/ended.txt"
    deadline = time.monotonic() + 30
    while not ended.is_file() and time.monotonic() < deadline:
        time.sleep(0.05)
    record = folder / "session/calls.jsonl"
    calls = [json.loads(line) for line in record.read_text().splitlines()] if record.is_file() else []
    if calls:
        shutil.copy2(record, folder / "calls.jsonl")
        print(summary(calls))
    if not ended.is_file():
        print("the session did not end in 30 s; nothing was removed", file=sys.stderr)
        return 1
    print(f"ended: {ended.read_text().strip()}")
    for name in ("work", "session"):
        shutil.rmtree(folder / name)
    for path in folder.iterdir():
        if path.name not in ("calls.jsonl", "session.log"):
            path.unlink()
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    new = commands.add_parser("start")
    new.add_argument("folder")
    new.add_argument("--repo", default=ROOT)
    new.add_argument("--trust", action="store_true")
    new.add_argument("--calls", type=int, default=120)
    new.add_argument("--minutes", type=int, default=30)
    for name in ("sync", "stop"):
        commands.add_parser(name).add_argument("folder")
    question = commands.add_parser("ask")
    question.add_argument("folder")
    question.add_argument("rest", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if args.command == "start":
        return start(args)
    folder = Path(args.folder).resolve()
    if args.command == "stop":
        return stop(folder)
    if args.command == "ask":
        return ask(folder, args.rest)
    repo = Path((folder / "repo.txt").read_text().strip())
    written, gone = sync(repo, folder / "work")
    print(f"{written} files written, {gone} removed{left_out(repo)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
