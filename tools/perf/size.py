#!/usr/bin/env python3
"""What takes the space in a Linux program (P4H-012).

    tools/perf/size.py program PROGRAM...          its parts and archive size
    tools/perf/size.py packages MAP [--top N]      each package's share

The map is what the linker writes when the program is built with
`RUSTFLAGS="-C link-arg=-Wl,-Map=FILE"`. A generic function counts for the
package it was built in, which is where it is used, not where it is written.
Figures of the file; memory in use is another matter (bench.py).
"""

import argparse
import collections
import re
import struct
import sys
import zlib
from pathlib import Path

LINE = re.compile(r"^\s*([0-9a-f]+)\s+([0-9a-f]+)\s+([0-9a-f]+)\s+(\d+) ( *)(\S.*)$")
# `/x/libname-0123abcdef.rlib(…)`, `/x/program-0123.name-4567.name.89ab-cgu.0.rcgu.o`.
LIBRARY = re.compile(r"lib([A-Za-z0-9_]+)-[0-9a-f]{16}\.rlib")
UNIT = re.compile(r"([A-Za-z0-9_]+)\.[0-9a-z]+-cgu\.")

KINDS = (
    ("code", (".text", ".plt", ".init", ".fini")),
    ("unwinding", (".eh_frame", ".gcc_except_table")),
    ("addresses to correct at start", (".rela", ".relr")),
    ("constants", (".rodata", ".data.rel.ro", ".dyn", ".gnu", ".hash", ".got")),
    ("data", (".data", ".tdata", ".init_array", ".fini_array")),
    ("not loaded: lines for stack traces", (".debug", ".zdebug")),
    ("not loaded: names", (".symtab", ".strtab")),
)


def kind(section):
    for name, starts in KINDS:
        if section.startswith(starts):
            return name
    return "other"


def package(where):
    """The package an input of the linker belongs to."""
    found = UNIT.search(where) or LIBRARY.search(where)
    if found:
        return found.group(1)
    if "<internal>" in where:
        return "(linker)"
    return "(system)"


def shares(lines):
    """{package: {kind: bytes}} of the parts that are loaded."""
    out = collections.defaultdict(collections.Counter)
    section = None
    for line in lines:
        m = LINE.match(line)
        if not m:
            continue
        address, size, indent, rest = int(m[1], 16), int(m[3], 16), len(m[5]), m[6]
        if indent == 0:
            section = kind(rest) if address and not rest.startswith((".bss", ".tbss")) else None
        elif indent == 8 and section and ":(" in rest:
            out[package(rest.rsplit(":(", 1)[0])][section] += size
    return out


def sections(data):
    """(name, bytes in the file) of each section of a 64-bit ELF file."""
    if data[:6] != b"\x7fELF\x02\x01":
        raise ValueError("not a 64-bit Linux program")
    (table,) = struct.unpack_from("<Q", data, 0x28)
    size, count, names = struct.unpack_from("<HHH", data, 0x3A)
    rows = [struct.unpack_from("<IIQQQQ", data, table + i * size) for i in range(count)]
    base = rows[names][4]
    for name, what, _, _, _, length in rows:
        end = data.index(b"\0", base + name)
        yield data[base + name : end].decode(), 0 if what == 8 else length


def mb(n):
    return f"{n / 1e6:8.2f} MB"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    todo = parser.add_subparsers(dest="todo", required=True)
    todo.add_parser("program").add_argument("files", nargs="+", type=Path)
    by = todo.add_parser("packages")
    by.add_argument("map", type=Path)
    by.add_argument("--top", type=int, default=40)
    args = parser.parse_args()
    if args.todo == "program":
        for path in args.files:
            data = path.read_bytes()
            parts = collections.Counter()
            for name, length in sections(data):
                parts[kind(name)] += length
            print(f"{path}: {mb(len(data)).strip()}, packed {mb(len(zlib.compress(data, 6))).strip()}")
            for name, length in parts.most_common():
                print(f"  {mb(length)}  {name}")
        return
    with args.map.open(errors="replace") as lines:
        found = shares(lines)
    total = sum(sum(c.values()) for c in found.values())
    print(f"loaded parts: {mb(total).strip()} from {len(found)} packages")
    order = sorted(found.items(), key=lambda i: -sum(i[1].values()))
    for name, parts in order[: args.top]:
        size = sum(parts.values())
        detail = ", ".join(f"{k} {v / 1e6:.2f}" for k, v in parts.most_common(3))
        print(f"  {mb(size)} {size / total:6.1%}  {name}  ({detail})")


if __name__ == "__main__":
    sys.exit(main())
