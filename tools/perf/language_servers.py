#!/usr/bin/env python3
"""P4E-072: what a language server costs, and what one setting of it saves.

    language_servers.py CASE[,CASE...] [--variants A,B] [--rounds 2] [--idle 10] [--corpus DIR] --out FILE

A case is a server, a pinned project of tools/perf/corpus.toml and a question
whose answer is known to be complete once it stops growing: every use of one
type. Each run starts a new server with the arguments Sorite gives it, opens
one file and asks until the answer has been the same for some seconds.
Recorded, for the whole process tree:

    first_ms      first answer that is not empty
    right_ms      first answer equal to the one it settles on, once the tree
                  is also quiet; "slowest_ask_ms" is the longest single wait
    quiet_ms      when it had nothing more to do
    places        how many uses that is, and a digest of them
    diagnostics   problems reported for the open file
    hover_ms      a hover once it has settled
    peak, idle    memory (PSS, MiB) at the highest and after the idle time
    cpu_s         processor time until settled; idle_cpu_s while idle

Variants change one setting at a time and run in turns. The server and the
build tools it starts run the project's code: isolated machines only.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import queue
import statistics
import subprocess
import tempfile
import threading
import time
from pathlib import Path

HZ = os.sysconf("SC_CLK_TCK")
RA = lambda **o: {"init": o, "settings": {"rust-analyzer": o}}
PY = lambda **o: {"settings": {"python": {"analysis": o}}}
CASES = {
    "rust-analyzer": dict(
        project="rust-medium", file="crates/searcher/src/searcher/mod.rs", word="Searcher", line="pub struct Searcher {", language="rust",
        command=["rust-analyzer"],
        variants={
            "as Sorite starts it": {},
            "no cache priming": RA(cachePriming={"enable": False}),
            "no check on save": RA(checkOnSave=False),
            "no build scripts": RA(cargo={"buildScripts": {"enable": False}}),
            "no procedural macros": RA(procMacro={"enable": False}),
            "own targets only": RA(cargo={"allTargets": False}),
            "no native diagnostics": RA(diagnostics={"enable": False}),
            "cache of 32 syntax trees": RA(lru={"capacity": 32}),
        },
    ),
    "pyright": dict(
        project="python-medium", file="src/flask/app.py", word="Flask", line="class Flask(App):", language="python",
        command=["pyright-langserver", "--stdio"],
        # As Sorite sends them (extensions/languages/python).
        settings={"python": {"analysis": {"autoSearchPaths": True, "useLibraryCodeForTypes": True, "diagnosticMode": "openFilesOnly"}}},
        variants={
            "as Sorite starts it": {},
            "whole project": PY(diagnosticMode="workspace"),
            "no library code for types": PY(useLibraryCodeForTypes=False),
            "type checking off": PY(typeCheckingMode="off"),
        },
    ),
    "typescript": dict(
        project="js-small", file="source/types/options.ts", word="Options", line="export interface Options ", language="typescript",
        command=["typescript-language-server", "--stdio"],
        # The project's own compiler is not installed in the corpus.
        init={"tsserver": {"path": os.environ.get("SORITE_TSSERVER", "")}} if os.environ.get("SORITE_TSSERVER") else {},
        variants={
            "as Sorite starts it": {},
            "one server, no syntax server": {"init": {"tsserver": {"useSyntaxServer": "never"}}},
            "no automatic types": {"init": {"disableAutomaticTypingAcquisition": True}},
            "both": {"init": {"disableAutomaticTypingAcquisition": True, "tsserver": {"useSyntaxServer": "never"}}},
        },
    ),
    "clangd": dict(
        project="cpp-small", file="include/fmt/format.h", word="basic_memory_buffer", line="class basic_memory_buffer", language="cpp",
        command=["clangd", "--background-index", "--clang-tidy", "--log=error", "--compile-commands-dir={data}/build"],
        # Configured outside the project, before the clock starts.
        before=["cmake", "-S", "{root}", "-B", "{data}/build", "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON"],
        variants={
            "as Sorite starts it": {},
            "started again": {"again": True},
            "no background index": {"drop": ["--background-index"], "args": ["--background-index=false"]},
            "no clang-tidy": {"drop": ["--clang-tidy"], "args": ["--clang-tidy=false"]},
            "preambles in memory": {"args": ["--pch-storage=memory"]},
            "one worker": {"args": ["-j=1"]},
            "two workers": {"args": ["-j=2"]},
        },
    ),
    "csharp-ls": dict(
        project="dotnet-small", file="src/MediatR/IMediator.cs", word="IMediator", line="public interface IMediator", language="csharp",
        command=["csharp-ls"],
        variants={
            "as Sorite starts it": {},
            "workstation collector, conserving": {"env": {"DOTNET_gcServer": "0", "DOTNET_GCConserveMemory": "9"}},
        },
    ),
    "roslyn": dict(
        project="dotnet-small", file="src/MediatR/IMediator.cs", word="IMediator", line="public interface IMediator", language="csharp",
        command=["roslyn-language-server", "--stdio", "--telemetryLevel", "off", "--logLevel", "Warning"],
        settings={"projects": {"dotnet_enable_automatic_restore": False, "dotnet_enable_file_based_programs": False}},
        after=[("solution/open", {"solution": "{root}/MediatR.slnx"})],
        variants={
            "as Sorite starts it": {},
            "open files only": {"settings": {"csharp|background_analysis": {"dotnet_analyzer_diagnostics_scope": "openFiles", "dotnet_compiler_diagnostics_scope": "openFiles"}}},
            "workstation collector, conserving": {"env": {"DOTNET_gcServer": "0", "DOTNET_GCConserveMemory": "9"}},
            "no analysers": {"settings": {"csharp|background_analysis": {"dotnet_analyzer_diagnostics_scope": "none", "dotnet_compiler_diagnostics_scope": "openFiles"}}},
        },
    ),
    "jdtls": dict(
        project="java-small", file="gson/src/main/java/com/google/gson/stream/JsonReader.java", word="JsonReader", line="public class JsonReader", language="java",
        command=["jdtls", "-data", "{data}"],
        variants={
            "as Sorite starts it": {},
            "heap of 512 MiB": {"args": ["--jvm-arg=-Xmx512m"]},
            "no automatic build": {"init": {"settings": {"java": {"autobuild": {"enabled": False}}}}, "settings": {"java": {"autobuild": {"enabled": False}}}},
            "started again": {"again": True},
            "serial collector": {"args": ["--jvm-arg=-XX:+UseSerialGC"]},
        },
    ),
}


def merged(a: dict, b: dict) -> dict:
    return {**a, **{k: merged(a[k], v) if isinstance(v, dict) and isinstance(a.get(k), dict) else v for k, v in b.items()}}


def tree(root: int) -> dict[int, tuple[str, int]]:
    """Process id -> name and processor ticks, of `root` and everything below."""
    found, parents = {}, {}
    for entry in os.listdir("/proc"):
        if entry.isdigit():
            try:
                raw = Path(f"/proc/{entry}/stat").read_text()
            except OSError:
                continue
            name, rest = raw[raw.index("(") + 1 : raw.rindex(")")], raw[raw.rindex(")") + 2 :].split()
            parents.setdefault(int(rest[1]), []).append(int(entry))
            # Its own time and that of the children it waited for.
            found[int(entry)] = (name, sum(int(v) for v in rest[11:15]))
    out, todo = {}, [root]
    while todo:
        pid = todo.pop()
        if pid in found:
            out[pid] = found[pid]
        todo += parents.get(pid, [])
    return out


def pss(pids) -> float:
    total = 0
    for pid in pids:
        try:
            for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
                if line.startswith("Pss:"):
                    total += int(line.split()[1])
        except OSError:
            pass
    return total / 1024


class Server:
    def __init__(self, argv, cwd, env, settings):
        self.settings, self.next, self.answers, self.diagnostics = settings, 0, queue.Queue(), {}
        self.p = subprocess.Popen(argv, cwd=cwd, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, start_new_session=True)
        self.lock, self.peak, self.going = threading.Lock(), 0.0, True
        threading.Thread(target=self.read, daemon=True).start()
        threading.Thread(target=self.watch, daemon=True).start()

    def watch(self):
        while self.going:
            self.peak = max(self.peak, pss(tree(self.p.pid)))
            time.sleep(0.25)

    def send(self, message):
        body = json.dumps({"jsonrpc": "2.0", **message}).encode()
        with self.lock:
            self.p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
            self.p.stdin.flush()

    def read(self):
        out = self.p.stdout
        while True:
            length = None
            while (line := out.readline()) not in (b"\r\n", b""):
                if line.lower().startswith(b"content-length:"):
                    length = int(line.split(b":")[1])
            if length is None:
                return self.answers.put(None)
            m = json.loads(out.read(length))
            if "method" in m and "id" in m:
                result = None
                if m["method"] == "workspace/configuration":
                    result = [self.section(i.get("section") or "") for i in m["params"]["items"]]
                    if os.environ.get("SORITE_LOG"):
                        print("   asked for", [i.get("section") for i in m["params"]["items"]][:80], flush=True)
                self.send({"id": m["id"], "result": result})
            elif m.get("method") == "textDocument/publishDiagnostics":
                self.diagnostics[m["params"]["uri"]] = len(m["params"]["diagnostics"])
            elif "id" in m:
                self.answers.put(m)
            elif os.environ.get("SORITE_LOG") and m["method"] in ("language/status", "window/logMessage", "window/showMessage"):
                print("  ", m["method"], str(m["params"].get("message"))[:200], flush=True)

    def section(self, name):
        value = self.settings
        if name.count("|") and "." in name:
            # Roslyn: "csharp|group.option", or "group.option".
            group, option = name.rsplit(".", 1)
            return value.get(group, {}).get(option)
        for part in filter(None, name.split(".")):
            value = value.get(part) if isinstance(value, dict) else None
        return value

    def ask(self, method, params, timeout=180):
        self.next += 1
        self.send({"id": self.next, "method": method, "params": params})
        end = time.monotonic() + timeout
        while True:
            m = self.answers.get(timeout=max(0.01, end - time.monotonic()))
            if m is None:
                raise RuntimeError("the server ended")
            if m["id"] == self.next:
                return m.get("result")

    def end(self):
        self.going = False
        try:
            self.ask("shutdown", None, 5)
            self.send({"method": "exit"})
            self.p.wait(5)
        except Exception:
            pass
        try:
            os.killpg(self.p.pid, 9)
        except OSError:
            pass
        self.p.wait()


def one(case: dict, variant: dict, corpus: Path, idle: float, settle: float, limit: float) -> dict:
    root = (corpus / case["project"]).resolve()
    file = root / case["file"]
    text = file.read_text()
    line = next(i for i, l in enumerate(text.splitlines()) if l.startswith(case["line"]))
    at = {"line": line, "character": text.splitlines()[line].index(case["word"]) + 1}
    with tempfile.TemporaryDirectory(prefix="server-") as data:
        argv = [a.replace("{data}", data) for a in case["command"] if a not in variant.get("drop", [])] + variant.get("args", [])
        if case.get("before"):
            subprocess.run([a.replace("{data}", data).replace("{root}", str(root)) for a in case["before"]], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if variant.get("again"):
            session(case, variant, argv, root, file, text, at, 1, settle, limit)
        return session(case, variant, argv, root, file, text, at, idle, settle, limit)


def session(case, variant, argv, root, file, text, at, idle, settle, limit) -> dict:
    start = time.monotonic()
    s = Server(argv, root, {**os.environ, **variant.get("env", {})}, merged(case.get("settings", {}), variant.get("settings", {})))
    try:
        folder = {"uri": root.as_uri(), "name": root.name}
        s.ask("initialize", {
            "processId": os.getpid(), "rootUri": root.as_uri(), "rootPath": str(root), "workspaceFolders": [folder],
            "initializationOptions": merged(case.get("init", {}), variant.get("init", {})),
            "capabilities": {"workspace": {"configuration": True, "workspaceFolders": True, "didChangeConfiguration": {"dynamicRegistration": True}},
                             "window": {"workDoneProgress": True},
                             "textDocument": {"publishDiagnostics": {}, "references": {}, "hover": {"contentFormat": ["markdown"]}}},
        })
        s.send({"method": "initialized", "params": {}})
        if s.settings:
            s.send({"method": "workspace/didChangeConfiguration", "params": {"settings": s.settings}})
        for method, params in case.get("after", []):
            s.send({"method": method, "params": {k: v.replace("{root}", root.as_uri()) for k, v in params.items()}})
        uri = file.as_uri()
        s.send({"method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "languageId": case["language"], "version": 1, "text": text}}})
        first = since = last = None
        slowest, spent = 0.0, []

        def quiet() -> bool:
            """Less than a twentieth of a processor over the last seconds: an
            answer that stands still while the server works is not the end."""
            spent.append((time.monotonic(), sum(t for _, t in tree(s.p.pid).values()) / HZ))
            old = [x for x in spent if spent[-1][0] - x[0] >= 2]
            # Asking costs something too, so the asking pauses here.
            time.sleep(1)
            return bool(old) and spent[-1][1] - old[-1][1] < 0.1 * (spent[-1][0] - old[-1][0])

        while time.monotonic() - start < limit:
            asked = time.monotonic()
            try:
                found = s.ask("textDocument/references", {"textDocument": {"uri": uri}, "position": at, "context": {"includeDeclaration": True}}) or []
            except queue.Empty:
                found = []
            now = time.monotonic()
            slowest = max(slowest, now - asked)
            places = sorted({(f["uri"], f["range"]["start"]["line"], f["range"]["start"]["character"]) for f in found})
            if places and first is None:
                first = now
            if places != last:
                last, since = places, now
            elif places and now - since > settle and quiet():
                break
            time.sleep(0.25)
        ticks = sum(t for _, t in tree(s.p.pid).values())
        h = time.monotonic()
        s.ask("textDocument/hover", {"textDocument": {"uri": uri}, "position": at})
        hover = time.monotonic() - h
        time.sleep(idle)
        now = tree(s.p.pid)
        return {
            "first_ms": round(1000 * (first - start)) if first else None, "right_ms": round(1000 * (since - start)) if last else None,
            "quiet_ms": round(1000 * (h - start)), "slowest_ask_ms": round(1000 * slowest), "places": len(last or []),
            "digest": hashlib.sha256(json.dumps([(u.removeprefix(root.as_uri()), l, c) for u, l, c in last or []]).encode()).hexdigest()[:10],
            "diagnostics": s.diagnostics.get(uri), "hover_ms": round(1000 * hover, 1),
            "peak": round(s.peak, 1), "idle": round(pss(now), 1), "processes": sorted(n for n, _ in now.values()),
            "cpu_s": round(ticks / HZ, 2), "idle_cpu_s": round((sum(t for _, t in now.values()) - ticks) / HZ, 2),
        }
    finally:
        s.end()


def main() -> int:
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("cases")
    a.add_argument("--variants")
    a.add_argument("--rounds", type=int, default=2)
    a.add_argument("--idle", type=float, default=10)
    a.add_argument("--settle", type=float, default=4)
    a.add_argument("--limit", type=float, default=150)
    a.add_argument("--corpus", type=Path, default=Path.home() / ".cache/sorite-corpus")
    a.add_argument("--out", type=Path, required=True)
    a = a.parse_args()
    done = json.loads(a.out.read_text()) if a.out.exists() else {}
    for name in a.cases.split(","):
        case = CASES[name]
        for turn in range(a.rounds):
            for variant, change in case["variants"].items():
                if a.variants and variant not in a.variants.split(","):
                    continue
                try:
                    r = one(case, change, a.corpus, a.idle, a.settle, a.limit)
                except Exception as e:  # recorded, not hidden
                    r = {"failed": f"{type(e).__name__}: {e}"}
                done.setdefault(name, {}).setdefault(variant, []).append(r)
                a.out.write_text(json.dumps(done, indent=1) + "\n")
                print(name, "|", variant, "|", json.dumps(r), flush=True)
    for name in a.cases.split(","):
        print(f"\n{name}: middle values")
        for variant, runs in done[name].items():
            ok = [r for r in runs if "failed" not in r]
            mid = lambda k: statistics.median(v) if (v := [r[k] for r in ok if r.get(k) is not None]) else None
            print(f"  {variant:36}", *(f"{k}={mid(k)}" for k in ("right_ms", "quiet_ms", "places", "diagnostics", "hover_ms", "peak", "idle", "cpu_s", "idle_cpu_s")), "digests=" + ",".join(sorted({r["digest"] for r in ok})))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
