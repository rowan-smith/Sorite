#!/usr/bin/env python3
"""P4H-012: put the code that Sorite runs at start and while typing together.

A program is read from disk in pages, and Linux reads several around each one
that is needed. The code that runs is a fifth of the program but was spread
over all of it, so nearly all of it was read and kept. `code-order.txt` names
that code; the linker puts it in one place. The program does the same, and
is as large as before.

    code_order.py collect --program FILE --out LIST CALLGRIND-FILE ...
    code_order.py check   --symbols FILE [--names LIST]

`collect` makes the list anew, from recordings of a release build with its
symbols (docs/docs/development/packaging.md#code-order says how). `check`
says how much of the list a build has, and how close together it is.

As the linker of a build (SORITE_CODE_ORDER names the list; set by
release_build.py) it passes everything on to the real one, `cc`, and adds
the order when Sorite itself is linked. Names in the list are the readable
ones: the compiler's own contain numbers that change with every dependency.
A name that is gone is left out, and new code lies where it did before.
Linux only. Standard library, `nm` and `c++filt`.
"""
from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

NAMES = Path(__file__).resolve().with_name("code-order.txt")
# cargo's name of the program before it is copied to its place.
PROGRAM = re.compile(r"^sorite-[0-9a-f]{16}$")
# What a page and the ones read with it hold.
PAGE = 4096
CODE = "tTwW"
# The crate's number, and the number of a copy that whole-program
# optimisation made.
NUMBERS = re.compile(r"\[[0-9a-f]+\]|\.llvm\.\d+$")


def readable(names: list[str]) -> list[str]:
    done = subprocess.run(["c++filt"], input="\n".join(names) + "\n", capture_output=True, text=True, check=True)
    out = done.stdout.splitlines()
    if len(out) != len(names):
        raise SystemExit(f"c++filt answered {len(out)} lines for {len(names)} names")
    return [NUMBERS.sub("", name) for name in out]


def functions(files: list[str]) -> dict[str, tuple[int, int]]:
    """The functions defined in `files`: name, address and size."""
    found = {}
    out = subprocess.run(["nm", "-P", "--defined-only", *files], capture_output=True, text=True, check=True).stdout
    for line in out.splitlines():
        parts = line.split(" ")
        if len(parts) >= 3 and parts[1] in CODE:
            size = int(parts[3], 16) if len(parts) > 3 and parts[3] else 0
            found.setdefault(parts[0], (int(parts[2], 16), size))
    return found


def wanted(defined: list[str], names: list[str]) -> list[str]:
    """Those of `defined` that are in the list, always in the same order."""
    asked = set(names)
    pairs = sorted((plain, name) for plain, name in zip(readable(defined), defined) if plain in asked)
    return [name for _, name in pairs]


def read(path: Path) -> list[str]:
    return [line for line in path.read_text(encoding="utf-8").splitlines() if line and not line.startswith("# ")]


def arguments(args: list[str]) -> list[str]:
    """What the linker is given, with the files that hold more of it."""
    out = []
    for arg in args:
        if arg.startswith("@") and os.path.isfile(arg[1:]):
            # rustc writes one argument on each line and escapes with `\\`.
            text = Path(arg[1:]).read_text(encoding="utf-8")
            out += [re.sub(r"\\(.)", r"\1", line) for line in text.splitlines()]
        else:
            out.append(arg)
    return out


def link(args: list[str], names: Path) -> int:
    given = arguments(args)
    output = Path(given[given.index("-o") + 1]) if "-o" in given else Path()
    extra = []
    if PROGRAM.match(output.name):
        inputs = [a for a in given if a.endswith((".o", ".rlib", ".a")) and os.path.isfile(a)]
        order = output.with_name(output.name + ".order")
        found = wanted(list(functions(inputs)), read(names))
        order.write_text("\n".join(found) + "\n", encoding="utf-8")
        # The list names functions that end up inlined or left out.
        extra = [f"-Wl,--symbol-ordering-file={order}", "-Wl,--no-warn-symbol-ordering"]
    return subprocess.run(["cc", *args, *extra]).returncode


def together(symbols: Path, names: Path) -> tuple[int, int, float, float]:
    """How many names of the list the program has, of how many, the MiB of
    their code, and the MiB of pages that have some of it."""
    listed = read(names)
    defined = functions([str(symbols)])
    found = wanted(list(defined), listed)
    pages, code = set(), 0
    for name in found:
        start, size = defined[name]
        code += size
        pages.update(range(start // PAGE, (start + max(size, 1) - 1) // PAGE + 1))
    has = len(set(readable(found)))
    return has, len(listed), code / 2**20, len(pages) * PAGE / 2**20


def check(symbols: Path, names: Path) -> None:
    has, listed, code, pages = together(symbols, names)
    said = f"{has} of {listed} listed functions are in the program: {code:.1f} MiB in {pages:.1f} MiB of pages"
    if pages > code * 1.25:
        raise SystemExit(f"the code is not together: {said}. Was the program linked before the list changed?")
    if has < listed * 0.8:
        said += "\nwarning: the list is old; make it anew (docs/docs/development/packaging.md#code-order)"
    print(said, file=sys.stderr)


def collect(program: Path, recordings: list[Path], out: Path) -> None:
    defined = functions([str(program)])
    seen = set()
    for path in recordings:
        with path.open(errors="replace") as lines:
            for line in lines:
                if line.startswith(("fn=", "cfn=")):
                    # `(12) name'2`: the number stands for the name after
                    # it was said once; `'2` is a call from itself.
                    name = re.sub(r"^\(\d+\)\s*", "", line.split("=", 1)[1].strip()).split("'")[0]
                    if name in defined:
                        seen.add(name)
        print(f"{path.name}: {len(seen)} functions so far", file=sys.stderr)
    if not seen:
        raise SystemExit("no function of the program is in the recordings; were they made with --demangle=no?")
    text = "\n".join(sorted(set(readable(sorted(seen)))))
    out.write_text(f"# Made by tools/packaging/code_order.py collect.\n{text}\n", encoding="utf-8")
    print(f"{out}: {len(seen)} functions", file=sys.stderr)


def main() -> int:
    if names := os.environ.get("SORITE_CODE_ORDER"):
        return link(sys.argv[1:], Path(names))
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    todo = ap.add_subparsers(dest="todo", required=True)
    c = todo.add_parser("collect")
    c.add_argument("--program", required=True, type=Path)
    c.add_argument("--out", type=Path, default=NAMES)
    c.add_argument("recordings", nargs="+", type=Path)
    k = todo.add_parser("check")
    k.add_argument("--symbols", required=True, type=Path)
    k.add_argument("--names", type=Path, default=NAMES)
    a = ap.parse_args()
    if a.todo == "collect":
        collect(a.program, a.recordings, a.out)
    else:
        check(a.symbols, a.names)
    return 0


if __name__ == "__main__":
    sys.exit(main())
