#!/usr/bin/env python3
"""P4H-017: Sorite's own answers and a language server's, on the same
questions about a Rust workspace, held against the compiler.

    matched_answers.py REPO --bin target/debug [--symbols 23] [--seed 1] --out FILE

For a random sample of functions, methods and types it asks, through the
development adapter (tools/dev-mcp/dogfood.py):

    where is it declared   sorite.indexed_symbols, no language server
    where is it named      sorite.search_text, no language server
    where is it used       sorite.references, rust-analyzer

and takes the truth from rustc: in a copy, the declaration alone is marked
`#[deprecated]`, and the compiler then names every use of it, in all
targets but benchmarks. Code left out by `cfg` is in neither the compiler's nor the
server's answer. REPO must have its dependencies fetched; the language
server and the build run its code, so use an isolated machine only.
"""

from __future__ import annotations

import argparse
import json
import random
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DOGFOOD = ROOT / "tools/dev-mcp/dogfood.py"
#: The most a development session answers; five for each symbol.
SESSION_CALLS = 120
ITEM = re.compile(r"^(\s*)(?:pub(?:\([^)]*\))? )?(?:const |unsafe |async )*(fn|struct|enum) ([A-Za-z_]\w{3,})")


def declarations(repo: Path) -> list[dict]:
    """Free functions, methods of a type's own `impl`, structs and enums.
    A method of a trait is left out: a deprecated one is not reported."""
    files = subprocess.run(["git", "-C", str(repo), "ls-files", "*.rs"], capture_output=True, text=True, check=True).stdout.split()
    out = []
    for name in files:
        if "/tests/" in f"/{name}" or name.startswith(("fuzz", "benchsuite")):
            continue
        block = ""
        for number, line in enumerate((repo / name).read_text(encoding="utf-8").splitlines(), 1):
            if re.match(r"\S", line) and not line.startswith(("}", "/", "#")):
                block = line
            m = ITEM.match(line)
            if not m:
                continue
            method = len(m[1]) == 4 and m[2] == "fn"
            if m[1] and not (method and block.startswith("impl") and " for " not in block):
                continue
            if m[3] == "main":
                continue
            out.append({"kind": "method" if method else m[2], "name": m[3], "path": name, "line": number, "column": m.start(3) + 1})
    return out


def uses_by_the_compiler(repo: Path, work: Path, target: Path, item: dict) -> set[tuple[str, int]]:
    file = work / item["path"]
    before = file.read_text(encoding="utf-8")
    lines = before.splitlines(keepends=True)
    # On the declaration's own line, so that no line moves.
    at = item["line"] - 1
    indent = len(lines[at]) - len(lines[at].lstrip())
    lines[at] = lines[at][:indent] + '#[deprecated(note = "asked")] ' + lines[at][indent:]
    file.write_text("".join(lines), encoding="utf-8")
    try:
        run = subprocess.run(
            ["cargo", "check", "--offline", "--workspace", "--lib", "--bins", "--tests", "--examples", "--message-format", "json", "--target-dir", str(target)],
            cwd=work, capture_output=True, text=True)
    finally:
        file.write_text(before, encoding="utf-8")
    if run.returncode:
        raise RuntimeError(f"{item['name']}: the build failed\n{run.stderr[-600:]}")
    # A type's fields and variants are reported too. A variant counts where
    # the type is named with it, a field never names it.
    asked = re.compile(rf"use of deprecated (?:[\w ]+ `(?:[^`]*::)?{item['name']}`|[\w ]*variant `(?:[^`]*::)?{item['name']}::\w+`): asked")
    found = set()
    for line in run.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") != "compiler-message" or not asked.match(message["message"]["message"]):
            continue
        for span in message["message"]["spans"]:
            if span["is_primary"] and re.search(rf"\b{item['name']}\b", span["text"][0]["text"]):
                found.add((span["file_name"], span["line_start"]))
    return found


class Sorite:
    def __init__(self, binaries: Path, folder: Path, repo: Path):
        self.folder = folder
        self.env = {**__import__("os").environ, "SORITE_DOGFOOD_BIN": str(binaries)}
        self.command("start", str(folder), "--repo", str(repo), "--trust", "--calls", str(SESSION_CALLS), "--minutes", "30")

    def command(self, *args: str) -> str:
        run = subprocess.run([sys.executable, str(DOGFOOD), *args], capture_output=True, text=True, env=self.env)
        return run.stdout + run.stderr

    def ask(self, tool: str, **args) -> tuple[str, float]:
        said = self.command("ask", str(self.folder), "call", f"sorite__{tool}__v1", json.dumps(args))
        m = re.search(r"call \d+: ([\d.]+) (ms|s)", said)
        if not m:
            raise RuntimeError(f"{tool} {args}: {said}")
        return said, float(m[1]) * (1 if m[2] == "ms" else 1000)


def places(said: str) -> set[tuple[str, int]]:
    return {(m[1], int(m[2])) for m in re.finditer(r"([\w./-]+\.rs):(\d+)", said)}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("repo", type=Path)
    parser.add_argument("--bin", type=Path, required=True)
    parser.add_argument("--symbols", type=int, default=23)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--out", type=Path, required=True)
    a = parser.parse_args()
    if a.symbols * 5 + 5 > SESSION_CALLS:
        parser.error(f"at most {(SESSION_CALLS - 5) // 5} symbols in one session")
    repo = a.repo.resolve()
    every = declarations(repo)
    sample = random.Random(a.seed).sample(every, min(a.symbols, len(every)))
    with tempfile.TemporaryDirectory(prefix="sorite-matched-") as tmp:
        work = Path(tmp) / "work"
        shutil.copytree(repo, work, ignore=shutil.ignore_patterns("target", ".git"))
        sorite = Sorite(a.bin.resolve(), Path(tmp) / "session", repo)
        try:
            # The index is made when the folder opens; a session has few calls.
            for _ in range(5):
                time.sleep(4)
                said, _ = sorite.ask("indexed_symbols", query=sample[0]["name"])
                if "still being built" not in said and "refused" not in said:
                    break
            for item in sample:
                said, item["declared_ms"] = sorite.ask("indexed_symbols", query=item["name"])
                item["declared_found"] = (item["path"], item["line"]) in places(said)
                said, item["text_ms"] = sorite.ask("search_text", query=item["name"])
                item["text"] = sorted(places(said))
                item["text_complete"] = not re.search(r"^\((?:stopped|more matches|files larger)", said, re.M)
            start = time.monotonic()
            for item in sample:
                sorite.ask("open_for_analysis", path=item["path"], wait=True)
                item["server_ready_after_s"] = round(time.monotonic() - start, 1)
                said, item["references_ms"] = sorite.ask("references", path=item["path"], line=item["line"], column=item["column"])
                item["references"] = sorted(places(said))
                item["references_said"] = "authoritative" if "authoritative" in said else said.strip()[-200:]
                sorite.ask("open_for_analysis", path=item["path"], release=True)
        finally:
            print(sorite.command("stop", str(sorite.folder)))
        for item in sample:
            item["compiler"] = sorted(uses_by_the_compiler(repo, work, Path(tmp) / "target", item))
    a.out.write_text(json.dumps({"repo": repo.name, "seed": a.seed, "declarations": len(every), "symbols": sample}, indent=1) + "\n", encoding="utf-8")
    report(sample)
    return 0


def report(sample: list[dict]) -> None:
    def held(name: str) -> str:
        right = missed = extra = 0
        for i in sample:
            at = (i["path"], i["line"])
            truth = {tuple(p) for p in i["compiler"]}
            said = {tuple(p) for p in i[name]} - {at}
            right, missed, extra = right + len(truth & said), missed + len(truth - said), extra + len(said - truth)
        return f"{right} of {right + missed} uses, {extra} other lines"
    print(f"declared: {sum(i['declared_found'] for i in sample)} of {len(sample)}, {statistics.median(i['declared_ms'] for i in sample):.0f} ms")
    cut = sum(not i["text_complete"] for i in sample)
    print(f"by text: {held('text')}, {cut} of {len(sample)} said to be cut short, {statistics.median(i['text_ms'] for i in sample):.0f} ms")
    print(f"by the server: {held('references')}, {statistics.median(i['references_ms'] for i in sample):.0f} ms, ready after {sample[0]['server_ready_after_s']} s")


if __name__ == "__main__":
    sys.exit(main())
