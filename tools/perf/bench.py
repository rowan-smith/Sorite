#!/usr/bin/env python3
"""Runs the workloads of workloads.toml on one or more builds of Sorite, in
turns, and writes every raw figure into one result file (P4H-001).

    bench.py list
    bench.py check
    bench.py run --build NAME=SORITE[,SORITE_PERF] [--build …] --machine virtual \\
        [--workloads baseline|compare|a,b] [--runs 10] [--fake-lsp PATH] --out FILE
    bench.py summary FILE [--against NAME]
    bench.py report FILE --against NAME --build NAME [--out FILE.md]

Builds are measured in turns, never one after the other: round 1 measures
A then B, round 2 B then A, so that a change of the machine's speed meets
both. `summary` prints medians with their spread and, against a named
build, how often the difference had the same direction. `report` holds one
build against a milestone and names what a person should look at, by
budgets.toml. Its exit code says whether there is a report, never whether
the figures are good.

Attribution: the program measured and its helpers are "own"; every other
process below it (language servers, shells, build tools) is "external".
Memory is PSS, which counts a shared page once. The peak is sampled every
quarter of a second, so a shorter peak can be missed.

It reuses the window driver (apps/desktop-web/scripts/workloads.py), the
conditions of the kit (tools/native-frontend/kit.py) and the pinned
repositories (tools/perf/corpus.py). Linux with a display (xvfb-run) only;
other systems use the kit. The figures are advisory and never a CI gate.
"""
import argparse
import importlib.util
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKLOADS = Path(__file__).with_name("workloads.toml")
BUDGETS = Path(__file__).with_name("budgets.toml")
FORMAT = 2
KINDS = {"app", "window", "perf", "corpus", "operations"}
FIXTURES = {"node_modules", "git_history"}
SETS = {"baseline", "compare"}
TIMEOUT = 1800
PLACE = re.compile(r"\{(\w+)\}")
PLACES = {"small", "r100k", "repository", "fake_lsp"}


def module(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    sys.modules[name] = m
    spec.loader.exec_module(m)
    return m


kit = module("sorite_kit", ROOT / "tools/native-frontend/kit.py")
corpus = module("sorite_corpus", ROOT / "tools/perf/corpus.py")
driver = module("sorite_workloads", ROOT / "apps/desktop-web/scripts/workloads.py")


# ---- the manifest -------------------------------------------------------------

def load(path: Path = WORKLOADS) -> dict:
    with path.open("rb") as f:
        return tomllib.load(f)


def pinned() -> dict:
    """Every pinned repository: the corpus, then those only its setup
    expectations name."""
    out = {name: e for name, e in corpus.load(corpus.SETUP).items() if e.get("url")}
    out.update(corpus.load()["entries"])
    return out


def problems(doc: dict) -> list[str]:
    out, entries = [], pinned()
    for name, w in doc.items():
        def bad(text: str, name=name) -> None:
            out.append(f"{name}: {text}")

        if not str(w.get("covers", "")).strip():
            bad("does not say what it covers")
        if "not_run" in w:
            if not str(w["not_run"]).strip():
                bad("not_run without a reason")
            if "kind" in w:
                bad("has both a kind and not_run")
            continue
        if w.get("kind") not in KINDS:
            bad(f"kind must be one of {sorted(KINDS)}")
            continue
        if not w.get("sets") or not set(w["sets"]) <= SETS:
            bad(f"sets must name some of {sorted(SETS)}")
        if w["kind"] in ("app", "perf") and not w.get("args"):
            bad("needs args")
        if w["kind"] in ("window", "operations") and not w.get("name"):
            bad("needs a name")
        if w["kind"] in ("corpus", "operations"):
            if ("entry" in w) == ("fixture" in w):
                bad("needs an entry or a fixture, not both")
            elif "entry" in w and w["entry"] not in entries:
                bad(f"unknown entry {w['entry']}")
            elif "fixture" in w and w["fixture"] not in FIXTURES:
                bad(f"unknown fixture {w['fixture']}")
        for text in [*w.get("args", []), *w.get("needs", [])]:
            for place in PLACE.findall(text):
                if place not in PLACES:
                    bad(f"unknown place {{{place}}}")
    return out


def chosen(doc: dict, wanted: str) -> list[str]:
    if wanted in SETS:
        return [n for n, w in doc.items() if wanted in w.get("sets", [])]
    names = wanted.split(",")
    unknown = [n for n in names if n not in doc]
    if unknown:
        raise SystemExit(f"unknown workloads: {', '.join(unknown)}")
    return names


# ---- fixtures -----------------------------------------------------------------

def make_node_modules(root: Path) -> None:
    """200 own files beside 2,000 installed packages of five files each."""
    for i in range(200):
        f = root / f"src/part{i % 10}/file{i}.ts"
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_text(f"import {{ render }} from 'pkg-{i}';\n\nexport function view{i}(): string {{\n  return render('{i}');\n}}\n")
    packages = {}
    for i in range(2000):
        d = root / f"node_modules/pkg-{i}"
        (d / "dist").mkdir(parents=True)
        version = f"1.{i % 40}.{i % 7}"
        needs = {f"pkg-{n}": "^1.0.0" for n in (2 * i + 1, 2 * i + 2) if n < 2000}
        (d / "package.json").write_text(json.dumps({"name": f"pkg-{i}", "version": version, "main": "dist/index.js",
                                                    "dependencies": needs}))
        (d / "README.md").write_text(f"# pkg-{i}\n\nGenerated.\n")
        for part in ("index.js", "index.d.ts", "extra.js"):
            (d / "dist" / part).write_text(f"export function render(x) {{ return `{i} ${{x}}`; }}\n" * 20)
        packages[f"node_modules/pkg-{i}"] = {"version": version, "dependencies": needs,
                                            "resolved": f"https://registry.npmjs.org/pkg-{i}/-/pkg-{i}-{version}.tgz"}
    direct = {f"pkg-{i}": "^1.0.0" for i in range(200)}
    (root / "package.json").write_text(json.dumps({"name": "deps", "version": "1.0.0", "dependencies": direct}, indent=2))
    (root / "package-lock.json").write_text(json.dumps(
        {"name": "deps", "version": "1.0.0", "lockfileVersion": 3, "requires": True,
         "packages": {"": {"name": "deps", "version": "1.0.0", "dependencies": direct}, **packages}}, indent=2))


def make_git_history(root: Path, commits: int = 50_000) -> None:
    """A repository of 1,000 files and `commits` commits, each changing one
    file; every hundredth is a merge. The same objects on every machine."""
    root.mkdir(parents=True)
    quiet = {"cwd": root, "check": True, "capture_output": True}
    subprocess.run(["git", "init", "-q", "-b", "main"], **quiet)
    feed = subprocess.Popen(["git", "fast-import", "--quiet"], cwd=root, stdin=subprocess.PIPE)
    assert feed.stdin

    def text(file: int, change: int) -> bytes:
        return "".join(f"pub fn unit_{file}_{n}() -> u32 {{\n    {change if n == change % 40 else 0}\n}}\n\n"
                       for n in range(40)).encode()

    def path(file: int) -> str:
        return f"src/m{file // 50:02}/f{file % 50:02}.rs"

    def commit(mark: int, message: str, parents: list[int], files: list[tuple[int, int]]) -> None:
        who = f"Person {mark % 23} <p{mark % 23}@example.invalid> {1_600_000_000 + mark * 600} +0000"
        out = [f"commit refs/heads/main\nmark :{mark}\nauthor {who}\ncommitter {who}\ndata {len(message)}\n{message}\n".encode()]
        if parents:
            out.append(f"from :{parents[0]}\n".encode())
        out += [f"merge :{p}\n".encode() for p in parents[1:]]
        for file, change in files:
            data = text(file, change)
            out.append(f"M 100644 inline {path(file)}\ndata {len(data)}\n".encode() + data + b"\n")
        feed.stdin.write(b"".join(out) + b"\n")

    commit(1, "First", [], [(f, 0) for f in range(1000)])
    for n in range(2, commits + 1):
        # The first file changes often, so that its lines have many owners.
        file = 0 if n % 50 == 0 else n * 7919 % 1000
        commit(n, f"Change {n}", [n - 1, n - 3] if n % 100 == 0 else [n - 1], [(file, n)])
    feed.stdin.close()
    if feed.wait() != 0:
        raise SystemExit("git fast-import failed")
    subprocess.run(["git", "reset", "-q", "--hard", "main"], **quiet)


class Fixtures:
    """What the workloads read, made once and used by every run."""

    def __init__(self, tmp: Path, cache: Path, fake_lsp: str | None):
        self.tmp, self.cache, self.fake_lsp = tmp, cache, fake_lsp
        self.made: dict[str, Path] = {}
        small, big = kit.samples(tmp)
        self.places = {"small": str(small), "r100k": str(big), "repository": str(ROOT), "fake_lsp": fake_lsp or ""}

    def fill(self, text: str) -> str:
        return PLACE.sub(lambda m: self.places[m[1]], text)

    def once(self, name: str, make) -> Path:
        if name not in self.made:
            path = self.tmp / name
            make(path)
            self.made[name] = path
        return self.made[name]

    def window(self) -> tuple[Path, object]:
        def make(path: Path) -> None:
            path.mkdir()
            driver.make_folder(path / "ws")

        folder = self.once("window", make) / "ws"
        if not hasattr(self, "provider"):
            self.provider = driver.Provider(2000)
        return folder, self.provider

    def repository(self, name: str) -> Path | None:
        """The checked-out repository, only at its pinned commit."""
        path = self.cache / name
        if not (path / ".git").exists():
            return None
        return path if corpus.git("rev-parse", "HEAD", cwd=path) == pinned()[name]["commit"] else None

    def folder(self, w: dict) -> Path | None:
        """The folder of an operations workload, which writes into it."""
        if "fixture" in w:
            # Not under its own name: a folder called node_modules is left out of every index.
            return self.once(f"made-{w['fixture']}-project", {"node_modules": make_node_modules, "git_history": make_git_history}[w["fixture"]])
        source = self.repository(w["entry"])
        if source is None:
            return None
        return self.once(f"copy-{w['entry']}", lambda p: shutil.copytree(source, p, symlinks=True))


# ---- one process and everything below it --------------------------------------

def pages(pid: int) -> dict[str, float]:
    """The PSS of one process by what the pages are, in MiB."""
    out = {"program": 0, "libraries": 0, "heap": 0, "other_files": 0, "shared": 0}
    exe = os.readlink(f"/proc/{pid}/exe")
    kind = "heap"
    for line in Path(f"/proc/{pid}/smaps").read_text().splitlines():
        if line.startswith("Pss:"):
            out[kind] += int(line.split()[1])
        elif re.match(r"[0-9a-f]+-[0-9a-f]+ ", line):
            name = line.split(None, 5)[5] if len(line.split(None, 5)) > 5 else ""
            kind = ("program" if name == exe else "libraries" if ".so" in name
                    else "shared" if name.startswith(("/dev/", "/memfd", "/SYSV"))
                    else "other_files" if name.startswith("/") else "heap")
    return {f"pages_{k}_mib": round(v / 1024, 1) for k, v in out.items()}


class Watch:
    """Samples a process tree until it ends."""

    def __init__(self, pid: int, pages_after: float | None = None):
        self.pid, self.pages_after = pid, pages_after
        self.peak = {"own": 0.0, "external": 0.0, "tree": 0.0}
        self.cpu: dict[int, tuple[bool, float]] = {}
        self.pages: dict[str, float] = {}
        self.programs: set[str] = set()
        self.ended = threading.Event()
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    def run(self) -> None:
        started = time.monotonic()
        while not self.ended.is_set():
            now = {"own": 0.0, "external": 0.0}
            for p in driver.processes(self.pid):
                now["own" if p["own"] else "external"] += p["pss_mib"]
                self.cpu[p["pid"]] = (p["own"], p["cpu_s"])
                if not p["own"]:
                    self.programs.add(p["name"])
            now["tree"] = now["own"] + now["external"]
            self.peak = {k: max(v, now[k]) for k, v in self.peak.items()}
            if self.pages_after and not self.pages and time.monotonic() - started >= self.pages_after:
                try:
                    self.pages = pages(self.pid)
                except OSError:
                    pass
            self.ended.wait(0.25)

    def stop(self) -> dict:
        self.ended.set()
        self.thread.join()
        cpu = {own: sum(s for o, s in self.cpu.values() if o is own) for own in (True, False)}
        return {"peak_own_pss_mib": round(self.peak["own"], 1), "peak_external_pss_mib": round(self.peak["external"], 1),
                "peak_tree_pss_mib": round(self.peak["tree"], 1), "whole_run_cpu_own_s": round(cpu[True], 2),
                "whole_run_cpu_external_s": round(cpu[False], 2), **self.pages}


def watched(argv: list[str], env: dict, pages_after: float | None = None) -> tuple[str, dict, list[str], str | None]:
    """Its output, what the watch saw, the external programs, an error."""
    p = subprocess.Popen(argv, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    watch = Watch(p.pid, pages_after)
    try:
        out, err = p.communicate(timeout=TIMEOUT)
        error = f"exit {p.returncode}: {err[-600:]}" if p.returncode else None
    except subprocess.TimeoutExpired:
        p.kill()
        out, _ = p.communicate()
        error = f"timed out after {TIMEOUT} s"
    return out, watch.stop(), sorted(watch.programs), error


# ---- figures ------------------------------------------------------------------

UNIT = re.compile(r"_(ms|s|mib|kib|per_s)(_(start|end|peak|before_close|after_idle))?$")
SKIP = {"after_s", "pid", "samples", "run"}


def figures(value, prefix: str = "") -> dict[str, float]:
    """Every number of a report that has a unit, under a flat name."""
    out: dict[str, float] = {}
    if isinstance(value, dict):
        for k, v in value.items():
            name = f"{prefix}.{k}" if prefix else k
            if isinstance(v, bool) or k in SKIP:
                continue
            if isinstance(v, (int, float)):
                if UNIT.search(k) or prefix.endswith("stages_ms"):
                    out[name] = v
            elif isinstance(v, dict):
                out.update(figures(v, name))
    return out


def rows(report: dict) -> dict[str, float]:
    """The figures of a `sorite-perf` report: each step by its name (and
    file), each memory point split into own and external processes."""
    out: dict[str, float] = {}
    for r in report.get("results", []):
        name = r["name"] + (f" {r['file']}" if "file" in r else "")
        out.update({f"{name}.{k}": v for k, v in figures(r).items()})
    for m in report.get("memory", []):
        if m.get("pss_mib") is None:
            continue
        out[f"memory {m['name']}.pss_mib"] = round(m["pss_mib"], 1)
        own = [p for p in m.get("by_process", []) if p["name"].startswith("sorite")]
        if all("pss_mib" in p for p in own) and own:
            out[f"memory {m['name']}.own_pss_mib"] = round(sum(p["pss_mib"] for p in own), 1)
    return out


# ---- running ------------------------------------------------------------------

def missing(w: dict, fx: Fixtures) -> str | None:
    """Why this workload cannot run here."""
    for need in w.get("needs", []):
        program = fx.fill(need)
        if not program or not (shutil.which(program) or Path(program).is_file()):
            return f"{need.strip('{}')} is not installed here" if program else f"{need.strip('{}')} was not given"
    if "entry" in w and fx.repository(w["entry"]) is None:
        return f"{w['entry']} is not fetched at its pinned commit"
    if w.get("cold") and os.geteuid() != 0:
        return "dropping the page cache needs root"
    return None


def read_whole(program: str) -> None:
    """Read `program` from disk into the page cache, front to back.

    How much of a program counts as its memory depends on how the system
    has cached the file: read in one go it is mapped in larger pieces than
    after a run has read it here and there. The same build had 54 or 70 MiB
    by that alone (P4H-001), so every run starts from the same state.
    """
    with open(program, "rb", buffering=0) as f:
        os.posix_fadvise(f.fileno(), 0, 0, os.POSIX_FADV_DONTNEED)
        while f.read(1 << 20):
            pass


def one(name: str, w: dict, build: dict, fx: Fixtures) -> dict:
    """One run: {"values": …} or {"error": …}."""
    kind = w["kind"]
    if kind in ("app", "window"):
        program = build["sorite"]
    else:
        program = build.get("perf")
        if not program:
            return {"skipped": "no sorite-perf given for this build"}
    if w.get("cold"):
        os.sync()
        Path("/proc/sys/vm/drop_caches").write_text("3\n")
    else:
        read_whole(program)
    if kind == "window":
        folder, provider = fx.window()
        if w["name"] == "windows":
            r = driver.run_windows("egui", program, folder, provider, fx.tmp)
        else:
            r = driver.run_one("egui", program, w["name"], folder, provider, fx.fake_lsp, fx.tmp)
        r.pop("marks", None)
        return {"values": figures(r)} if r.get("ok") else {"error": str(r.get("error"))}
    config = Path(tempfile.mkdtemp(prefix="cfg-", dir=fx.tmp))
    env = dict(os.environ, SORITE_CONFIG_DIR=str(config))
    if kind in ("app", "perf"):
        args = [fx.fill(a) for a in w["args"]]
        if kind == "perf" and "--json" not in args:
            args.append("--json")
    elif kind == "corpus":
        args = corpus.perf_args(pinned()[w["entry"]], fx.repository(w["entry"]), bool(w.get("trust")))
    else:
        args = ["--json", "--operations", str(fx.folder(w)), "--name", w["name"]]
        if w.get("annotate"):
            args += ["--annotate", w["annotate"]]
    out, seen, programs, error = watched([program, *args], env, w.get("pages_after"))
    shutil.rmtree(config, ignore_errors=True)
    if error:
        return {"error": error}
    values, notes = dict(seen), []
    if kind == "app":
        for line in out.splitlines():
            if line.startswith("{"):
                r = json.loads(line)
                if r.get("metric") in ("startup", "typing", "idle_memory"):
                    values.update(figures(r))
    else:
        try:
            report = json.loads(out)
        except json.JSONDecodeError:
            return {"error": f"output was not JSON: {out[-300:]}"}
        values.update(rows(report) or figures(report))
        notes = report.get("notes", [])
    result = {"values": values}
    if programs:
        result["external_programs"] = programs
    if notes:
        result["notes"] = notes
    return result


def turns(builds: list[str], runs: int) -> list[tuple[int, str]]:
    """The order: each round starts one build further on, so that no build
    is always the first."""
    return [(r, builds[(r + i) % len(builds)]) for r in range(runs) for i in range(len(builds))]


def build_facts(sorite: str, perf: str | None, tmp: Path) -> dict:
    size = Path(sorite).stat().st_size
    out = {"sorite": sorite, "sha256": kit.digest(sorite), "file_mib": round(size / 2**20, 1)}
    small = tmp / "stripped"
    if shutil.which("strip") and subprocess.run(["strip", "-o", str(small), sorite], capture_output=True).returncode == 0:
        out["stripped_mib"] = round(small.stat().st_size / 2**20, 1)
        small.unlink()
    if perf:
        out["perf"] = perf
    return out


def run(a) -> int:
    doc = load()
    issues = problems(doc)
    if issues:
        raise SystemExit("\n".join(issues))
    if not os.environ.get("DISPLAY"):
        raise SystemExit("no display: run it under xvfb-run -a -s '-screen 0 1280x800x24'")
    names = chosen(doc, a.workloads)
    tmp = Path(tempfile.mkdtemp(prefix="sorite-bench-"))
    driver.toolchain_settings = lambda binary: True
    builds: dict[str, dict] = {}
    results, notes = [], []
    try:
        for text in a.build:
            name, _, paths = text.partition("=")
            sorite, _, perf = paths.partition(",")
            for p in filter(None, (sorite, perf)):
                if not os.access(p, os.X_OK):
                    raise SystemExit(f"{name}: {p or 'no program'} cannot be run")
            builds[name] = build_facts(sorite, perf or None, tmp)
        fx = Fixtures(tmp, Path(a.cache).expanduser(), a.fake_lsp)

        def write() -> None:
            conditions = kit.conditions({n: b["sorite"] for n, b in builds.items()}, a.machine, {})
            conditions["build_profile"] = {"value": a.profile}
            conditions["renderer"] = {"value": "the app's own choice, see the terminal of --perf-startup"}
            out = {"format": FORMAT, "tool": "tools/perf/bench.py", "advisory": "never a CI gate", "conditions": conditions,
                   "builds": builds, "runs": a.runs, "not_run": notes, "results": columns(results)}
            save(out, a.out)

        for name in names:
            w = doc[name]
            reason = w.get("not_run") or missing(w, fx)
            if reason:
                notes.append({"workload": name, "reason": reason})
                print(f"{name}: not run: {reason}", flush=True)
                continue
            if w.get("cold") is None and w["kind"] in ("app", "perf", "corpus"):
                for b in builds.values():  # the first run reads the program from disk
                    one(name, w, b, fx)
            for round_, build in turns(list(builds), a.runs):
                r = one(name, w, builds[build], fx)
                results.append({"workload": name, "build": build, "round": round_, **r})
                print(f"{name} {build} {round_}: {r.get('error') or r.get('skipped') or 'ok'}", flush=True)
            write()
        write()
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return 1 if any("error" in r for r in results) else 0


# ---- the result file ----------------------------------------------------------

def columns(results: list[dict]) -> list[dict]:
    """The runs of one workload and build as one entry: each figure with
    its value in every round, `null` where a run had none. The same
    figures as one entry for each run, in a quarter of the space."""
    out: dict[tuple[str, str], dict] = {}
    for r in results:
        c = out.setdefault((r["workload"], r["build"]), {"workload": r["workload"], "build": r["build"], "rounds": [],
                                                       "values": {}, "said": []})
        at = len(c["rounds"])
        c["rounds"].append(r["round"])
        for metric, v in r.get("values", {}).items():
            c["values"].setdefault(metric, [None] * at).append(v)
        for v in c["values"].values():
            v += [None] * (at + 1 - len(v))
        c["said"].append({k: v for k, v in r.items() if k not in ("workload", "build", "round", "values")})
    for c in out.values():
        if not any(c["said"]):
            del c["said"]
    return list(out.values())


def runs_of(doc: dict) -> list[dict]:
    """`columns` undone: one entry for each run."""
    out = []
    for c in doc["results"]:
        for i, round_ in enumerate(c["rounds"]):
            values = {m: v[i] for m, v in c["values"].items() if v[i] is not None}
            out.append({"workload": c["workload"], "build": c["build"], "round": round_,
                        **({"values": values} if values else {}), **(c["said"][i] if "said" in c else {})})
    return out


def save(doc: dict, path: str) -> None:
    text = json.dumps(doc, separators=(",", ":"))
    Path(path).write_text(text.replace('{"workload"', '\n{"workload"') + "\n")


def read(path: str) -> dict:
    doc = json.loads(Path(path).read_text())
    if doc.get("format") != FORMAT:
        raise SystemExit(f"{path}: format {doc.get('format')}, this tool reads {FORMAT}")
    return {**doc, "results": runs_of(doc)}


# ---- reading it ---------------------------------------------------------------

def spread(values: list[float]) -> float:
    """Half the distance between the quartiles, as a share of the median."""
    if len(values) < 4 or not statistics.median(values):
        return 0.0
    q = statistics.quantiles(values, n=4)
    return (q[2] - q[0]) / 2 / abs(statistics.median(values))


def compare(base: dict[int, float], other: dict[int, float]) -> dict | None:
    """The differences of the runs made in the same round."""
    diffs = [other[r] - base[r] for r in base if r in other]
    if not diffs:
        return None
    middle = statistics.median(diffs)
    same = sum(1 for d in diffs if (d > 0) == (middle > 0) and d != 0)
    # A coin falls on one side in 9 or 10 of 10 throws about once in 50.
    return {"difference": middle, "same": same, "of": len(diffs), "clear": len(diffs) >= 6 and same >= 0.9 * len(diffs)}


def table(doc: dict) -> dict:
    out: dict = {}
    for r in doc["results"]:
        for metric, v in r.get("values", {}).items():
            out.setdefault((r["workload"], metric), {}).setdefault(r["build"], {})[r["round"]] = v
    return out


def summary(path: str, against: str | None, only: str | None, clear: bool) -> int:
    doc = read(path)
    names = list(doc["builds"])
    if against and against not in names:
        raise SystemExit(f"no build {against}; there are {', '.join(names)}")
    others = [n for n in names if n != against]
    head = ["Workload", "Figure", *([against] if against else []), *others]
    print("| " + " | ".join(head) + " |\n|" + "---|" * len(head))
    for (workload, metric), by in table(doc).items():
        if only and not re.search(only, f"{workload} {metric}"):
            continue
        cells, any_clear = [], False
        if against:
            v = list(by.get(against, {}).values())
            cells.append(f"{statistics.median(v):.4g} (±{spread(v):.0%})" if v else "")
        for n in others:
            v = list(by.get(n, {}).values())
            cell = f"{statistics.median(v):.4g}" if v else ""
            if v and not against:
                cell += f" ({min(v):.4g} to {max(v):.4g}, ±{spread(v):.0%})"
            c = compare(by.get(against, {}), by.get(n, {})) if against else None
            if c:
                any_clear |= c["clear"]
                cell += f" ({c['difference']:+.3g}, {c['same']}/{c['of']}{', clear' if c['clear'] else ''})"
            cells.append(cell)
        if not clear or any_clear:
            print(f"| {workload} | {metric} | " + " | ".join(cells) + " |")
    for r in doc.get("not_run", []):
        print(f"\nNot run: {r['workload']}: {r['reason']}")
    failed: dict[tuple[str, str, str], int] = {}
    for r in doc["results"]:
        if "error" in r:
            key = (r["workload"], r["build"], " ".join(r["error"].split())[:200])
            failed[key] = failed.get(key, 0) + 1
    for (workload, build, error), times in failed.items():
        print(f"\nFailed: {workload} {build}, {times} times: {error}")
    return 0


# ---- a report against a milestone ----------------------------------------------

PART = re.compile(r"\.(median|min|max|p95|p99)_\w+$")


def budgets(path: Path = BUDGETS) -> dict:
    """budgets.toml, refused when an entry could not judge anything."""
    doc = load(path)
    for kind, needs in (("change", {"figure", "share", "at_least", "why"}), ("target", {"figure", "most"})):
        for i, entry in enumerate(doc.get(kind, [])):
            if set(entry) != needs:
                raise SystemExit(f"budgets.toml: {kind} {i + 1} needs exactly {', '.join(sorted(needs))}")
            entry["figure"] = re.compile(entry["figure"])
    if not doc.get("change") or not doc["change"][-1]["figure"].search("anything at all"):
        raise SystemExit("budgets.toml: the last change must match every figure")
    return doc


def higher_is_better(metric: str) -> bool:
    return metric.endswith("_per_s")


def judge(name: str, base: dict[int, float], now: dict[int, float], rules: dict) -> dict | None:
    """What one figure did: worse, better or same, and why it counts.

    A change counts when it repeats, is larger than what either build
    varies by itself, and is over its allowance."""
    c = compare(base, now)
    if not c:
        return None
    before, after = statistics.median(base.values()), statistics.median(now.values())
    noise = max(spread(list(base.values())) * abs(before), spread(list(now.values())) * abs(after))
    rule = next(r for r in rules["change"] if r["figure"].search(name))
    allowed = max(rule["share"] * abs(before), rule["at_least"])
    size = abs(c["difference"])
    verdict = "same"
    if c["clear"] and size > noise and size > allowed:
        verdict = "better" if (c["difference"] > 0) == higher_is_better(name) else "worse"
    return {"name": name, "before": before, "after": after, "noise": noise, "allowed": allowed, "verdict": verdict, **c,
            "ranges": [(min(v.values()), max(v.values())) for v in (base, now)]}


def report_text(doc: dict, against: str, build: str, rules: dict) -> str:
    judged, alone = [], []
    figures_ = table(doc)
    for (workload, metric), by in figures_.items():
        name = f"{workload} {metric}"
        j = judge(name, by.get(against, {}), by.get(build, {}), rules)
        if j:
            judged.append(j)
        elif by.get(build):
            alone.append(name)
    out = [f"# {build} against {against}", ""]
    facts = doc["conditions"]
    said = {k: (v.get("value") if isinstance(v, dict) else v) for k, v in facts.items()}
    out += ["Advisory: nothing fails because of a figure here. How to look at one: "
            "docs/docs/development/benchmarking.md#flagged.", "",
            f"{doc['runs']} rounds in turns. Machine: {said.get('machine', 'not recorded')}.", ""]

    def rows_(verdict: str) -> list[str]:
        # The median, slowest and quickest of one step are one finding.
        groups: dict[str, list[dict]] = {}
        for j in judged:
            if j["verdict"] == verdict:
                groups.setdefault(PART.sub("", j["name"]), []).append(j)
        them = []
        for parts in groups.values():
            first = next((j for j in parts if ".median_" in j["name"]), parts[0])
            also = [PART.search(j["name"])[1] for j in parts if j is not first]
            them.append({**first, "name": first["name"] + (f" (also {', '.join(also)})" if also else "")})
        them.sort(key=lambda j: -abs(j["difference"]) / max(j["allowed"], 1e-9))
        if not them:
            return ["None.", ""]
        lines = [f"| Figure | {against} (range) | {build} (range) | Difference | Same direction | Allowed |", "|---|---|---|---|---|---|"]
        for j in them:
            (a, b), (c, d) = j["ranges"]
            lines.append(f"| {j['name']} | {j['before']:.4g} ({a:.4g} to {b:.4g}) | {j['after']:.4g} ({c:.4g} to {d:.4g}) "
                         f"| {j['difference']:+.3g} | {j['same']}/{j['of']} | {j['allowed']:.3g} |")
        return [*lines, ""]

    out += ["## To look at", "", *rows_("worse"), "## Better", "", *rows_("better"), "## Targets", ""]
    met = []
    for t in rules.get("target", []):
        for (workload, metric), by in figures_.items():
            if t["figure"].search(f"{workload} {metric}") and by.get(build):
                v = statistics.median(by[build].values())
                met.append(f"- {workload} {metric}: {v:.4g}, target {t['most']:g}: {'met' if v <= t['most'] else '**over**'}")
    out += [*(met or ["No figure with a target was measured."]), "", "## Not judged", ""]
    same = sum(j["verdict"] == "same" for j in judged)
    out.append(f"- {same} of {len(judged)} figures changed less than their allowance, less than they vary, or not in every round.")
    if alone:
        out.append(f"- {len(alone)} figures exist only in {build}: {', '.join(alone[:10])}{' and others' if len(alone) > 10 else ''}.")
    out += [f"- {r['workload']} was not run: {r['reason']}" for r in doc.get("not_run", [])]
    failed: dict[str, int] = {}
    for r in doc["results"]:
        for word in ("error", "skipped"):
            if word in r and r["build"] in (against, build):
                key = f"{r['workload']} on {r['build']}: {' '.join(r[word].split())[:200]}"
                failed[key] = failed.get(key, 0) + 1
    out += [f"- No figure, {n} times: {k}" for k, n in failed.items()]
    return "\n".join(out) + "\n"


def report(path: str, against: str, build: str, out: str | None) -> int:
    doc = read(path)
    for name in (against, build):
        if name not in doc["builds"]:
            raise SystemExit(f"no build {name}; there are {', '.join(doc['builds'])}")
    text = report_text(doc, against, build, budgets())
    if out:
        Path(out).write_text(text)
    else:
        print(text, end="")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("list")
    sub.add_parser("check")
    r = sub.add_parser("run")
    r.add_argument("--build", action="append", required=True, help="NAME=SORITE[,SORITE_PERF]")
    r.add_argument("--workloads", default="baseline", help="baseline, compare, or names")
    r.add_argument("--runs", type=int, default=10)
    r.add_argument("--machine", required=True, choices=["physical", "virtual", "ci-runner"])
    r.add_argument("--profile", default="release", help="how the builds were compiled")
    r.add_argument("--fake-lsp", help="ide-fake-lsp, for the language workload")
    r.add_argument("--cache", default=str(Path.home() / ".cache" / "sorite-corpus"))
    r.add_argument("--out", required=True)
    s = sub.add_parser("summary")
    s.add_argument("file")
    s.add_argument("--against", help="the build the others are compared with")
    s.add_argument("--only", help="a pattern for the workload and figure")
    s.add_argument("--clear", action="store_true", help="only differences with the same direction in 9 of 10 rounds")
    t = sub.add_parser("report")
    t.add_argument("file")
    t.add_argument("--against", required=True, help="the milestone's build")
    t.add_argument("--build", required=True, help="the build to judge")
    t.add_argument("--out", help="a Markdown file; printed when left out")
    a = ap.parse_args(argv)
    if a.cmd == "report":
        return report(a.file, a.against, a.build, a.out)
    if a.cmd == "run":
        return run(a)
    if a.cmd == "summary":
        return summary(a.file, a.against, a.only, a.clear)
    doc = load()
    issues = problems(doc)
    for i in issues:
        print(f"workloads.toml: {i}", file=sys.stderr)
    if a.cmd == "list":
        for name, w in doc.items():
            print(f"{name:<24}{w['covers']}" + (f"\n{'':<24}not run: {w['not_run']}" if "not_run" in w else ""))
    elif not issues:
        print(f"workloads.toml: ok ({len(doc)} workloads)")
    return 1 if issues else 0


if __name__ == "__main__":
    sys.exit(main())
