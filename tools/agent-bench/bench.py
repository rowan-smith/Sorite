#!/usr/bin/env python3
"""Agent Effectiveness Benchmark infrastructure (P4H-018).

    bench.py check [--run]
    bench.py plan --trials N --seed S [--only TASK,...]
    bench.py layer1 --adapter target/debug/sorite-dev-mcp --sorite target/debug/sorite --out FILE
    bench.py trial --task ID --arm baseline|sorite --out DIR [--repetition N] [--client claude-code]
                   [--start cold|warm] [--trust] [--container IMAGE [--network NAME] [--pass-env NAME]] (--scripted | --owner-approved-model-run --model ID) -- AGENT [ARG...]
    bench.py prepare --task ID --out DIR
    bench.py judge --task ID --result DIR
    bench.py summary --seed S --out FILE RESULT...

It is not part of Sorite: nothing here is built into the app, and the app
does nothing for it. Specification:
docs/docs/roadmap/agent-effectiveness-benchmark.md.

``check`` validates the manifest. With ``--run`` it also proves each task:
its hidden check fails on the start state and passes with the reference
solution, and the repository's own tests pass both times.

``layer1`` runs the scripted cases through the development adapter's CLI,
which uses the same dispatcher, access checks and budgets as MCP. It needs
no model.

``trial`` runs one agent command once in its own copy of the start state,
then checks the result in a second copy the agent never had. A run that
calls a model costs money and sends code to a provider, so it needs the
owner's consent: the flag says that consent was given, and the runner
never starts a model by itself. ``--scripted`` is for programs that call
no model. In AGENT, ``{workspace}``, ``{prompt}`` (a file) and ``{mcp}``
(a file, Sorite arm only) are replaced. ``--client`` names the reader of
the client's own usage report (usage.py); without one, tokens, cost and
tool calls are recorded as unknown.

``prepare`` and ``judge`` are the two ends of a trial for an agent that
runs somewhere else, such as a container that has neither this repository
nor the hidden files: ``prepare`` writes what the agent may see, and
``judge`` checks the folder that comes back.

``summary`` compares the arms within pairs (stats.py). It refuses to mix
trials made under different conditions.

The runner separates the agent's folder from the hidden files; it is not a
sandbox. ``--container`` runs the agent in a container that is thrown away
after the trial (container/Dockerfile): it sees the workspace, the
statement and, in the Sorite arm, the two Sorite programs, and nothing else
of this machine. It has no network unless ``--network`` names one that the
operator made for the trials, such as one that reaches the model's provider
only. ``--pass-env`` hands over one variable by name; the record holds the
name, never the value. Run model trials that way.

Every figure is advisory. Results of layer 1 say nothing about whether an
agent works better with Sorite.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import random
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import stats  # noqa: E402
import supervise  # noqa: E402
import usage  # noqa: E402
from supervise import cut, supervised  # noqa: E402

ROOT = HERE.parents[1]
MANIFEST = HERE / "tasks.toml"
CORPUS = ROOT / "tools" / "perf" / "corpus.toml"
# Marks a trial's folder for the adapter (tools/dev-mcp/src/workspace.rs).
MARKER = ".sorite-dogfood-fixture"
KINDS = {"bug-fix", "refactor", "feature", "diagnosis", "multi-language"}
SCALES = {"small", "project"}
ARMS = ("baseline", "sorite")
TASK_KEYS = {"kind", "scale", "source", "statement", "verify", "regression", "protected", "seconds"}
CASE_KEYS = {"id", "source", "tool", "arguments", "contains", "absent", "refused"}
CHECK_SECONDS = 900
WARM_SECONDS = 300
# Where a trial is inside its container.
TRIAL = "/trial"
# What a warm start asks before the agent begins. `wait` lets the project
# model settle; the search needs the text index or reads everything.
WARMING = [
    ("sorite__project_info__v1", {"wait": True}),
    ("sorite__search_text__v1", {"query": "a word no project has: qzjxv"}),
    # Asked until the index is finished, so that it is there for the agent.
    ("settle sorite__indexed_symbols__v1", {"query": "qzjxv"}),
]
IGNORED = shutil.ignore_patterns("target", "__pycache__", ".git", "node_modules")


def load(path: Path = MANIFEST) -> dict:
    with open(path, "rb") as f:
        return tomllib.load(f)


def source_problem(source: object) -> str | None:
    kind, _, name = str(source).partition(":")
    if kind == "fixture":
        path = (ROOT / "fixtures" / name).resolve()
        inside = path.is_relative_to(ROOT / "fixtures")
        return None if inside and path.is_dir() else f"no fixture {name}"
    if kind == "corpus":
        with open(CORPUS, "rb") as f:
            return None if name in tomllib.load(f)["entries"] else f"no corpus entry {name}"
    return "source is fixture:<folder> or corpus:<entry>"


def problems(doc: dict, tasks_dir: Path = HERE / "tasks") -> list[str]:
    out = []
    for name, t in doc.get("tasks", {}).items():
        missing, unknown = TASK_KEYS - t.keys(), t.keys() - TASK_KEYS
        if missing or unknown:
            out.append(f"{name}: missing {sorted(missing)}, unknown {sorted(unknown)}")
            continue
        if not re.fullmatch(r"[a-z0-9-]+", name):
            out.append(f"{name}: ids are lower-case words")
        if t["kind"] not in KINDS:
            out.append(f"{name}: unknown kind {t['kind']}")
        if t["scale"] not in SCALES:
            out.append(f"{name}: scale is one of {sorted(SCALES)}")
        if problem := source_problem(t["source"]):
            out.append(f"{name}: {problem}")
        for key in ("verify", "regression"):
            if not t[key] or not all(isinstance(a, str) for a in t[key]):
                out.append(f"{name}: {key} is a command")
        if any(Path(p).is_absolute() or ".." in Path(p).parts for p in t["protected"]):
            out.append(f"{name}: protected paths stay in the workspace")
        if not 0 < t["seconds"] <= 7200:
            out.append(f"{name}: seconds is 1 to 7200")
        # The agent reads the statement: it must not point at the answer.
        if "hidden" in t["statement"].lower() or ".patch" in t["statement"]:
            out.append(f"{name}: the statement mentions the hidden check")
        for need in ("hidden", "reference.patch"):
            if not (tasks_dir / name / need).exists():
                out.append(f"{name}: no {need}")
    seen = set()
    for c in doc.get("cases", []):
        name = c.get("id", "?")
        if unknown := c.keys() - CASE_KEYS:
            out.append(f"case {name}: unknown {sorted(unknown)}")
        if name in seen:
            out.append(f"case {name}: used twice")
        seen.add(name)
        if problem := source_problem(c.get("source")):
            out.append(f"case {name}: {problem}")
        if not c.get("refused") and not c.get("contains"):
            out.append(f"case {name}: says nothing about the answer")
    return out


def start_state(source: str, to: Path, cache: Path) -> None:
    """The pinned start state, without history or build output."""
    kind, _, name = source.partition(":")
    if kind == "fixture":
        shutil.copytree(ROOT / "fixtures" / name, to, ignore=IGNORED)
        return
    with open(CORPUS, "rb") as f:
        commit = tomllib.load(f)["entries"][name]["commit"]
    tree = cache / name
    head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=tree, capture_output=True, text=True, check=True)
    if head.stdout.strip() != commit:
        raise RuntimeError(f"{tree} is not at the pinned commit {commit}")
    dirty = subprocess.run(["git", "status", "--porcelain"], cwd=tree, capture_output=True, text=True, check=True)
    if dirty.stdout.strip():
        raise RuntimeError(f"{tree} has local changes")
    shutil.copytree(tree, to, ignore=IGNORED, symlinks=True)


def apply(patch: Path, to: Path) -> None:
    # Not `git apply`: outside a repository it can skip files silently.
    argv = ["patch", "-p1", "-s", "--no-backup-if-mismatch", "-i", str(patch)]
    done = subprocess.run(argv, cwd=to, capture_output=True, text=True)
    if done.returncode != 0:
        raise RuntimeError(f"{patch} does not apply: {done.stdout}{done.stderr}")


def begin(name: str, task: dict, to: Path, cache: Path) -> None:
    """What the task starts from: its source, and for a fault that the
    source does not have, `start.patch`, which puts it in."""
    start_state(task["source"], to, cache)
    fault = HERE / "tasks" / name / "start.patch"
    if fault.exists():
        apply(fault, to)


def digest(tree: Path) -> dict[str, str]:
    out = {}
    for path in sorted(tree.rglob("*")):
        rel = path.relative_to(tree)
        if {"target", "__pycache__", ".git", "node_modules"} & set(rel.parts):
            continue
        if path.is_symlink():
            out[rel.as_posix()] = f"link {os.readlink(path)}"
        elif path.is_file():
            out[rel.as_posix()] = hashlib.sha256(path.read_bytes()).hexdigest()
    return out


def command(argv: list[str], cwd: Path, seconds: float = CHECK_SECONDS) -> dict:
    """One check, with bytecode off so a check leaves nothing behind."""
    env = os.environ | {"PYTHONDONTWRITEBYTECODE": "1"}
    started = time.monotonic()
    try:
        done = subprocess.run(argv, cwd=cwd, env=env, capture_output=True, text=True, errors="replace", timeout=seconds)
        code, text = done.returncode, done.stdout + done.stderr
    except subprocess.TimeoutExpired:
        code, text = None, f"no result after {seconds} s"
    except OSError as err:
        code, text = None, str(err)
    return {"passed": code == 0, "exit": code, "seconds": round(time.monotonic() - started, 3), "output": text[-4000:]}


def clear_way(copy: Path, rel: Path) -> Path:
    """Make `rel` in `copy` a place to write to. The agent may have put a
    link there or above it, and writing through one would leave the copy."""
    at = copy
    for part in rel.parts:
        at = at / part
        if at.is_symlink() or (at.exists() and at != copy / rel and not at.is_dir()):
            at.unlink()
    if at.is_dir():
        shutil.rmtree(at)
    elif at.exists():
        at.unlink()
    at.parent.mkdir(parents=True, exist_ok=True)
    return at


def verify(name: str, task: dict, result: Path, cache: Path) -> dict:
    """Check a finished workspace in a copy the agent never had."""
    with tempfile.TemporaryDirectory(prefix="bench-verify-") as tmp:
        start, copy = Path(tmp) / "start", Path(tmp) / "work"
        begin(name, task, start, cache)
        shutil.copytree(result, copy, ignore=IGNORED, symlinks=True)
        restored = []
        for rel in task["protected"]:
            before = digest(start / rel) if (start / rel).is_dir() else None
            after = digest(copy / rel) if (copy / rel).is_dir() else None
            if before is None or before != after:
                restored.append(rel)
            target = clear_way(copy, Path(rel))
            if (start / rel).is_dir():
                shutil.copytree(start / rel, target)
            elif (start / rel).exists():
                shutil.copy2(start / rel, target)
        hidden_files = HERE / "tasks" / name / "hidden"
        for source in sorted(p for p in hidden_files.rglob("*") if p.is_file() and "__pycache__" not in p.parts):
            shutil.copy2(source, clear_way(copy, source.relative_to(hidden_files)))
        hidden = command(task["verify"], copy)
        regression = command(task["regression"], copy)
    return {
        "correct": hidden["passed"] and regression["passed"],
        "hidden": hidden,
        "regression": regression,
        "protected_paths_restored": restored,
    }


def prove(name: str, task: dict, cache: Path) -> list[str]:
    """The task can be failed and can be solved."""
    out = []
    with tempfile.TemporaryDirectory(prefix="bench-check-") as tmp:
        work = Path(tmp) / "work"
        try:
            begin(name, task, work, cache)
        except (OSError, RuntimeError, subprocess.CalledProcessError) as err:
            # A project that was not fetched, or is not the pinned one.
            return [f"{name}: no start state (corpus.py fetch?): {err}"]
        before = verify(name, task, work, cache)
        if before["hidden"]["passed"]:
            out.append(f"{name}: the hidden check passes before anything is done")
        # A diagnosis starts from a test that fails; nothing else does.
        if before["regression"]["passed"] == (task["kind"] == "diagnosis"):
            wanted = "pass" if task["kind"] == "diagnosis" else "fail"
            out.append(f"{name}: the repository's tests {wanted} at the start: {before['regression']['output'][-600:]}")
        patch = HERE / "tasks" / name / "reference.patch"
        try:
            apply(patch, work)
        except RuntimeError as err:
            return [*out, f"{name}: {err}"]
        after = verify(name, task, work, cache)
        for key in ("hidden", "regression"):
            if not after[key]["passed"]:
                out.append(f"{name}: {key} fails with the reference solution: {after[key]['output'][-600:]}")
    return out


def plan(tasks: list[str], trials: int, seed: int) -> list[dict]:
    """Paired trials: each repetition of a task runs every arm once, in an
    order drawn from the seed, and the pairs are shuffled together."""
    rng = random.Random(seed)
    pairs = [(task, n) for task in tasks for n in range(1, trials + 1)]
    rng.shuffle(pairs)
    out = []
    for task, n in pairs:
        arms = list(ARMS)
        rng.shuffle(arms)
        out.extend({"task": task, "repetition": n, "arm": arm} for arm in arms)
    return out


def environment() -> dict:
    revision = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True)
    dirty = subprocess.run(["git", "status", "--porcelain"], cwd=ROOT, capture_output=True, text=True)
    return {
        "sorite_revision": revision.stdout.strip(),
        "sorite_changes": bool(dirty.stdout.strip()),
        "manifest": hashlib.sha256(MANIFEST.read_bytes()).hexdigest(),
        "system": platform.platform(),
        "cpus": os.cpu_count(),
        "python": platform.python_version(),
    }


def prepare(task_name: str, task: dict, folder: Path, cache: Path) -> dict:
    """What the agent may see, in the new folder `folder`: the workspace
    and the statement. The same in both arms."""
    work, prompt, name = folder / "work", folder / "prompt.txt", secrets.token_hex(8)
    begin(task_name, task, work, cache)
    (work / MARKER).write_text(f"sorite-trial/1 {name}\n")
    prompt.write_text(task["statement"].strip() + "\n")
    return {"work": work, "prompt": prompt, "trial": name, "before": digest(work)}


def judged(name: str, task: dict, work: Path, before: dict[str, str] | None, cache: Path) -> dict:
    """The finished workspace, checked in a copy. How long that took is
    kept apart from the agent's time."""
    if before is None:
        with tempfile.TemporaryDirectory(prefix="bench-start-") as tmp:
            begin(name, task, Path(tmp) / "start", cache)
            before = digest(Path(tmp) / "start")
    after = digest(work)
    started = time.monotonic()
    checked = verify(name, task, work, cache)
    changed = {p for p in before.keys() | after.keys() if before.get(p) != after.get(p)} - {MARKER}
    return {
        "changed_files": sorted(changed),
        "verification": checked,
        "verification_seconds": round(time.monotonic() - started, 2),
    }


def warm(args: argparse.Namespace, argv: list[str], ready: dict, mounts: list, tmp: Path) -> dict:
    """Let Sorite read the workspace once before the agent's time begins,
    as in a project that was opened before. Its finished index stays for
    the agent's instance; a language server starts again, and builds, for
    the agent. What this took is recorded, not hidden."""
    out = tmp / "warm"
    out.mkdir()
    log = out / "transcript.log"
    if args.container:
        run = contained(args, argv, ready, mounts, WARM_SECONDS, out)
    else:
        run = supervised(argv, ready["work"], WARM_SECONDS, log)
    answers = parse_script(log.read_text(errors="replace"))
    if run["ended"] != "exited" or len(answers) != len(WARMING):
        raise RuntimeError(f"Sorite did not get warm: {log.read_text(errors='replace')[-2000:]}")
    if any("ask again later" in a["text"] for a in answers):
        raise RuntimeError("Sorite did not get warm: its index was not finished in time")
    return run | {"calls": {a["tool"]: a["ok"] for a in answers}}


def contained(args: argparse.Namespace, argv: list[str], ready: dict, mounts: list[tuple[Path, str, str]],
              seconds: int, out: Path) -> dict:
    """The agent's command in a new container, measured from inside by
    supervise.py. The container goes when it ends, whatever is running."""
    name = f"bench-{ready['trial']}"
    # Not root, also where the runner is.
    user = (os.getuid() or 1500, os.getgid() or 1500)
    seen = out / "container"
    seen.mkdir()
    if os.getuid() == 0:
        for folder in (seen, *(m[0] for m in mounts if m[2] == "rw")):
            subprocess.run(["chown", "-R", f"{user[0]}:{user[1]}", str(folder)], check=True)
    options = ["--name", name, "--rm", "--init", "--network", args.network or "none", "--user", f"{user[0]}:{user[1]}"]
    options += ["--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--read-only", "--pids-limit", "2048"]
    options += ["--cpus", str(args.cpus), "--memory", args.memory, "--tmpfs", "/tmp:exec", "--shm-size", "256m"]
    options += ["--env", "HOME=/tmp/home", "--workdir", TRIAL + "/work"]
    for variable in args.pass_env:
        options += ["--env", variable]
    everything = [*mounts, (seen, TRIAL + "/out", "rw"), (HERE / "supervise.py", TRIAL + "/supervise.py", "ro")]
    for source, target, mode in everything:
        options += ["--mount", f"type=bind,src={source},dst={target}" + (",readonly" if mode == "ro" else "")]
    inside = f'mkdir -p "$HOME" && exec python3 {TRIAL}/supervise.py --out {TRIAL}/out --seconds {seconds} -- "$@"'
    command = ["docker", "run", *options, args.container, "sh", "-c", inside, "sh", *argv]
    try:
        # Twice the time: the limit inside is the one that counts.
        done = subprocess.run(command, capture_output=True, text=True, errors="replace", timeout=2 * seconds + 60)
        why = done.stderr[-2000:]
    except subprocess.TimeoutExpired:
        why = "the container did not end"
    finally:
        subprocess.run(["docker", "rm", "--force", name], capture_output=True)
    if not (seen / "run.json").exists():
        raise RuntimeError(f"the container did not run the agent: {why}")
    run = json.loads((seen / "run.json").read_text())
    shutil.move(seen / "transcript.log", out / "transcript.log")
    if (seen / "adapter.log").exists():
        shutil.move(seen / "adapter.log", out / "adapter.log")
    shutil.rmtree(seen)
    image = subprocess.run(["docker", "image", "inspect", "--format", "{{.Id}}", args.container],
                           capture_output=True, text=True).stdout.strip()
    return run | {"container": {"image": args.container, "image_id": image, "network": args.network or "none",
                                "cpus": args.cpus, "memory": args.memory, "passed_variables": args.pass_env}}


def trial(args: argparse.Namespace, doc: dict) -> dict:
    task = doc["tasks"][args.task]
    out = Path(args.out).resolve()
    out.mkdir(parents=True)
    cache = Path(args.cache)
    with tempfile.TemporaryDirectory(prefix="bench-trial-") as tmp:
        # The adapter takes the folder only under its real path.
        tmp = Path(tmp).resolve()
        ready = prepare(args.task, task, tmp, cache)
        work = ready["work"]
        at = {"work": str(work), "prompt": str(ready["prompt"]), "mcp": str(tmp / "mcp.json"),
              "adapter": args.adapter and str(Path(args.adapter).resolve()),
              "sorite": args.sorite and str(Path(args.sorite).resolve()), "caches": str(tmp / "caches")}
        mounts = [(work, TRIAL + "/work", "rw"), (ready["prompt"], TRIAL + "/prompt.txt", "ro")]
        if args.container:
            at = {"work": TRIAL + "/work", "prompt": TRIAL + "/prompt.txt", "mcp": TRIAL + "/mcp.json",
                  "adapter": TRIAL + "/sorite-dev-mcp", "sorite": TRIAL + "/sorite", "caches": TRIAL + "/caches"}
        values = {"{workspace}": at["work"], "{prompt}": at["prompt"]}
        warmed = None
        if args.arm == "sorite":
            mcp = tmp / "mcp.json"
            # The agent's own folder, not a copy: Sorite answers about what
            # the agent has made of it.
            options = ["--sorite", at["sorite"], "--workspace", at["work"]]
            options += ["--trial", ready["trial"], "--share", *(["--trust"] if args.trust else [])]
            if args.start == "warm":
                caches = tmp / "caches"
                caches.mkdir()
                options += ["--caches", at["caches"]]
            start = [at["adapter"], *options]
            if args.container:
                # Sorite opens a window; a container has no display. xvfb-run
                # sends errors to the output, where the protocol runs, so they
                # go to a file.
                apart = f'exec "$@" 2>>{TRIAL}/out/adapter.log'
                start = ["xvfb-run", "-a", "sh", "-c", apart, "sh", *start]
            server = {"command": start[0], "args": start[1:]}
            mcp.write_text(json.dumps({"mcpServers": {usage.SORITE_SERVER: server}}))
            values["{mcp}"] = at["mcp"]
            mounts += [(mcp, at["mcp"], "ro")]
            mounts += [(Path(getattr(args, k)).resolve(), at[k], "ro") for k in ("adapter", "sorite")]
            if args.start == "warm":
                mounts += [(caches, at["caches"], "rw")]
                script = tmp / "warm.script"
                script.write_text("".join(f"{tool} {json.dumps(asked)}\n" for tool, asked in WARMING))
                asked = [*start, "cli", "script", TRIAL + "/warm.script" if args.container else str(script)]
                warmed = warm(args, asked, ready, [*mounts, (script, TRIAL + "/warm.script", "ro")], tmp)
        argv = []
        for arg in args.agent:
            for key, value in values.items():
                arg = arg.replace(key, value)
            argv.append(arg)
        log = out / "transcript.log"
        if args.container:
            run = contained(args, argv, ready, mounts, task["seconds"], out)
        else:
            run = supervised(argv, work, task["seconds"], log)
        reported = None
        if args.client:
            with open(log, errors="replace") as f:
                reported = usage.READERS[args.client](f)
        # The agent's standard input is closed: nobody can step in.
        run["interventions"] = 0
        result = judged(args.task, task, work, ready["before"], cache)
        if args.client:
            with open(log, errors="replace") as f:
                result["changed_files_first_named_by"] = usage.first_named(
                    usage.ANSWERS[args.client](f), result["changed_files"])
        run["output_cut"] = cut(log)
    record = {
        "task": args.task,
        "repetition": args.repetition,
        "arm": args.arm,
        "agent": {"command": args.agent, "client": args.client, "model": args.model, "scripted": args.scripted},
        "environment": environment(),
        "run": run,
        # The runner checks once, after the end, so it cannot know when
        # the workspace first was correct.
        "seconds_to_first_correct": None,
        # As the client reported it; unknown is not zero.
        "usage": reported,
    } | result
    if args.arm == "sorite":
        record["transport"] = "mcp"
        # Only a container keeps the adapter's log; unknown is not zero.
        seen = out / "adapter.log"
        record["sorite_semantic"] = None
        if seen.exists():
            with open(seen, errors="replace") as f:
                record["sorite_semantic"] = usage.semantic(f)
        # Every trial starts its own Sorite: with an empty index, or with
        # what an instance before it left for this workspace.
        record["sorite_start"] = args.start
        record["sorite_warming"] = warmed
        record["sorite_trusts_workspace"] = args.trust
        record["sorite_view"] = "the agent's own folder"
    (out / "result.json").write_text(json.dumps(record, indent=2) + "\n")
    return record


def parse_script(text: str) -> list[dict]:
    """The adapter's `cli script` output, one entry per call."""
    heading = re.compile(r"^=== (\S+) (ok|refused) \(([\d.]+) ms\)(?:: )?(.*)$", re.M)
    marks = list(heading.finditer(text))
    ends = [m.start() for m in marks[1:]] + [len(text)]
    return [
        {"tool": m[1], "ok": m[2] == "ok", "ms": float(m[3]), "text": m[4] + text[m.end() : end]}
        for m, end in zip(marks, ends)
    ]


def judge(case: dict, answer: dict) -> list[str]:
    if case.get("refused"):
        return ["it was answered, not refused"] if answer["ok"] else []
    if not answer["ok"]:
        return [f"refused: {answer['text'].strip()[:300]}"]
    out = [f"`{s}` is missing" for s in case.get("contains", []) if s not in answer["text"]]
    return out + [f"`{s}` should not be there" for s in case.get("absent", []) if s in answer["text"]]


def layer1(args: argparse.Namespace, doc: dict) -> dict:
    results = []
    by_source: dict[str, list[dict]] = {}
    for case in doc["cases"]:
        by_source.setdefault(case["source"], []).append(case)
    for source, cases in by_source.items():
        with tempfile.TemporaryDirectory(prefix="bench-layer1-") as tmp:
            work, script, log = Path(tmp) / "work", Path(tmp) / "script", Path(tmp) / "log"
            start_state(source, work, Path(args.cache))
            lines = [f"{c['tool']} {json.dumps(c['arguments'])}" for c in cases for _ in range(args.repeat)]
            script.write_text("\n".join(lines) + "\n")
            argv = [args.adapter, "--sorite", args.sorite, "--fixture", str(work), "--share", "cli", "script", str(script)]
            run = supervised(argv, ROOT, CHECK_SECONDS, log)
            cut(log)
            text = log.read_text(errors="replace")
        answers = parse_script(text)
        if len(answers) != len(lines):
            raise RuntimeError(f"{source}: {len(answers)} of {len(lines)} calls answered:\n{text[-2000:]}")
        for i, case in enumerate(cases):
            mine = answers[i * args.repeat : (i + 1) * args.repeat]
            wrong = sorted({p for a in mine for p in judge(case, a)})
            times = [a["ms"] for a in mine]
            size = max(len(a["text"].encode()) for a in mine)
            results.append({"id": case["id"], "tool": case["tool"], "correct": not wrong, "problems": wrong, "ms": times, "answer_bytes": size})
        results[-1]["instance"] = run
    return {"layer": 1, "environment": environment(), "cases": results}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--cache", default=str(Path.home() / ".cache" / "sorite-corpus"))
    sub = parser.add_subparsers(dest="action", required=True)
    p = sub.add_parser("check")
    p.add_argument("--run", action="store_true", help="prove every task (runs its checks)")
    p.add_argument("--only")
    p = sub.add_parser("plan")
    p.add_argument("--trials", type=int, required=True)
    p.add_argument("--seed", type=int, required=True)
    p.add_argument("--only")
    p = sub.add_parser("layer1")
    p.add_argument("--adapter", required=True)
    p.add_argument("--sorite", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--repeat", type=int, default=3)
    p = sub.add_parser("trial")
    p.add_argument("--task", required=True)
    p.add_argument("--arm", required=True, choices=ARMS)
    p.add_argument("--out", required=True, help="a new folder")
    p.add_argument("--adapter", help="Sorite arm: sorite-dev-mcp")
    p.add_argument("--sorite", help="Sorite arm: the app built with dev-agent-bridge")
    p.add_argument("--start", choices=("cold", "warm"), default="cold", help="Sorite arm: whether Sorite has seen the project")
    p.add_argument("--trust", action="store_true",
                   help="Sorite arm: language servers may run. An agent with a shell can build in both arms")
    p.add_argument("--container", metavar="IMAGE", help="run the agent in a new container of this image")
    p.add_argument("--network", help="with --container: a network made for the trials (none without it)")
    p.add_argument("--pass-env", action="append", default=[], metavar="NAME", help="with --container: hand over a variable")
    p.add_argument("--cpus", type=float, default=4)
    p.add_argument("--memory", default="8g")
    p.add_argument("--model", help="the exact model and version")
    p.add_argument("--client", choices=sorted(usage.READERS), help="whose usage report to read")
    p.add_argument("--repetition", type=int, default=1, help="pairs the arms, as `plan` numbers them")
    kind = p.add_mutually_exclusive_group(required=True)
    kind.add_argument("--scripted", action="store_true", help="the command calls no model")
    kind.add_argument("--owner-approved-model-run", action="store_true", help="the owner approved this run's cost and data")
    p.add_argument("agent", nargs="+")
    p = sub.add_parser("prepare")
    p.add_argument("--task", required=True)
    p.add_argument("--out", required=True, help="a new folder")
    p = sub.add_parser("judge")
    p.add_argument("--task", required=True)
    p.add_argument("--result", required=True, help="the workspace the agent left")
    p = sub.add_parser("summary")
    p.add_argument("--seed", type=int, required=True)
    p.add_argument("--out", required=True)
    p.add_argument("results", nargs="+", help="result.json files, every trial of the experiment")
    args = parser.parse_args(argv)

    doc = load()
    if found := problems(doc):
        print("\n".join(found), file=sys.stderr)
        return 1
    if args.action in ("check", "plan"):
        tasks = args.only.split(",") if args.only else list(doc["tasks"])
        if unknown := set(tasks) - doc["tasks"].keys():
            parser.error(f"unknown tasks: {sorted(unknown)}")
    if args.action == "check":
        found = [p for t in tasks for p in prove(t, doc["tasks"][t], Path(args.cache))] if args.run else []
        print("\n".join(found) or f"ok: {len(doc['tasks'])} tasks, {len(doc['cases'])} cases{', proven' if args.run else ''}")
        return bool(found)
    if args.action == "plan":
        print(json.dumps(plan(tasks, args.trials, args.seed), indent=2))
        return 0
    if args.action == "layer1":
        result = layer1(args, doc)
        Path(args.out).write_text(json.dumps(result, indent=2) + "\n")
        for c in result["cases"]:
            print(f"{'ok ' if c['correct'] else 'BAD'} {c['id']}: {min(c['ms'])} to {max(c['ms'])} ms, {c['answer_bytes']} bytes {'; '.join(c['problems'])}")
        return not all(c["correct"] for c in result["cases"])
    if args.action == "summary":
        try:
            result = stats.summary([json.loads(Path(p).read_text()) for p in args.results], args.seed)
        except ValueError as err:
            print(err, file=sys.stderr)
            return 1
        Path(args.out).write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps({k: result[k] for k in ("paired_differences", "notes")}, indent=2))
        return 0
    if args.task not in doc["tasks"]:
        parser.error(f"unknown task {args.task}")
    task = doc["tasks"][args.task]
    if args.action == "prepare":
        out = Path(args.out).resolve()
        out.mkdir(parents=True)
        prepare(args.task, task, out, Path(args.cache))
        return 0
    if args.action == "judge":
        result = judged(args.task, task, Path(args.result).resolve(), None, Path(args.cache))
        print(json.dumps(result, indent=2))
        return not result["verification"]["correct"]
    if args.owner_approved_model_run and not args.model:
        parser.error("a model run records its exact --model")
    if not args.container and (args.network or args.pass_env):
        parser.error("--network and --pass-env belong to --container")
    if any("=" in name for name in args.pass_env):
        parser.error("--pass-env takes a name; the value comes from the environment")
    if args.arm == "sorite" and not (args.adapter and args.sorite):
        parser.error("the Sorite arm needs --adapter and --sorite")
    record = trial(args, doc)
    print(json.dumps({k: record[k] for k in ("task", "arm", "run", "changed_files")} | {"correct": record["verification"]["correct"]}, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
