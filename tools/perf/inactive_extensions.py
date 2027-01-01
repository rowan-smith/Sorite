#!/usr/bin/env python3
"""What many installed but inactive extensions cost together (P4E-001).

    xvfb-run -a -s '-screen 0 1280x800x24' \\
        tools/perf/inactive_extensions.py SORITE [--counts 0,50,200] [--rounds 5] [--out FILE]

Writes that many made-up extensions into a fresh settings folder and starts
the real program with one small file: once until it is usable, once to rest.
Each extension declares what a product extension does (five commands, two
groups of four settings, a decoration) and is active only after a command
that nothing runs. Counts are measured in turns, so that a change of the
machine's speed meets all of them.

It measures what an extension costs by being *declared*. The code of a
bundled extension is part of the program and shows in the program's size.
Linux with a display only; advisory, never a CI gate.
"""
import argparse
import json
import os
import statistics
import tempfile
from pathlib import Path

import bench

MANIFEST = """manifest_version = 5
id = "perf.inactive-{i:03}"
name = "Inactive {i}"
version = "0.1.0"
publisher = "perf"
description = "Made-up extension {i} for measuring what inactive extensions cost."
categories = ["productivity"]
license = "AGPL-3.0-or-later"
activation = ["onCommand:act-0"]

[host]
api = "^0.1"

[[contributes.decorations]]
id = "markers"
pattern = "\\\\bMARK{i}\\\\b"
style = "warning"
"""
COMMAND = """
[[contributes.commands]]
id = "act-{n}"
title = "Inactive {i}: Action {n}"
action = {{ insert_text = "MARK{i}" }}
"""
GROUP = """
[[contributes.setting_groups]]
id = "group-{g}"
title = "Group {g}"
order = {g}
"""
SETTING = """
[[contributes.settings]]
id = "choice-{n}"
title = "Choice {n}"
description = "What action {n} of extension {i} takes into account."
group = "group-{g}"
value = {{ bool = {{ default = false }} }}
"""


def manifest(i: int) -> str:
    parts = [MANIFEST.format(i=i)]
    parts += [COMMAND.format(i=i, n=n) for n in range(5)]
    parts += [GROUP.format(g=g) for g in (1, 2)]
    parts += [SETTING.format(i=i, n=n, g=1 + n % 2) for n in range(8)]
    return "".join(parts)


def install(config: Path, count: int) -> None:
    for i in range(count):
        folder = config / "extensions" / f"inactive-{i:03}"
        folder.mkdir(parents=True)
        (folder / "extension.toml").write_text(manifest(i))


def started(program: str, count: int, args: list[str], pages_after: float | None) -> dict[str, float]:
    with tempfile.TemporaryDirectory(prefix="inactive-") as tmp:
        # Apart: the folder of the opened file is indexed, and the made-up
        # manifests must not be.
        config, small = Path(tmp) / "config", Path(tmp) / "opened" / "small.rs"
        config.mkdir()
        small.parent.mkdir()
        install(config, count)
        small.write_text("fn main() {\n    println!(\"hello\");\n}\n")
        bench.read_whole(program)
        env = dict(os.environ, SORITE_CONFIG_DIR=str(config))
        out, seen, _, error = bench.watched([program, *args, str(small)], env, pages_after)
    if error:
        raise SystemExit(error)
    values = dict(seen)
    for line in out.splitlines():
        if line.startswith("{"):
            values.update(bench.figures(json.loads(line)))
    return values


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("sorite")
    p.add_argument("--counts", default="0,50,200")
    p.add_argument("--rounds", type=int, default=5)
    p.add_argument("--out", type=Path)
    a = p.parse_args()
    counts = [int(c) for c in a.counts.split(",")]
    raw: dict[int, list[dict[str, float]]] = {c: [] for c in counts}
    for r in range(a.rounds):
        for k in range(len(counts)):
            count = counts[(r + k) % len(counts)]
            values = {f"start.{n}": v for n, v in started(a.sorite, count, ["--perf-startup"], None).items()}
            values |= {f"rest.{n}": v for n, v in
                       started(a.sorite, count, ["--perf-idle-memory", "12"], 10).items()}
            raw[count].append(values)
    names = sorted(set.intersection(*(set(v) for runs in raw.values() for v in runs)))
    for name in names:
        print(name, *(f"{c}: {statistics.median(v[name] for v in raw[c]):.2f}" for c in counts), sep="  ")
    if a.out:
        a.out.write_text(json.dumps({"rounds": a.rounds, "raw": raw}, indent=1) + "\n")


if __name__ == "__main__":
    main()
