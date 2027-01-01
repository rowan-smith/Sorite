#!/usr/bin/env python3
"""Make `crates/ide-text/src/unicode/unicode.bin` from the Unicode data files.

    python3 tools/unicode/tables.py FOLDER          write the table
    python3 tools/unicode/tables.py FOLDER --check  say whether it is the same

FOLDER holds these files of one version from https://www.unicode.org/Public/:
ucd/UnicodeData.txt, ucd/Scripts.txt, ucd/CompositionExclusions.txt and
security/confusables.txt. The sections are described in
`crates/ide-text/src/unicode/mod.rs`, which reads them.
"""

import collections
import pathlib
import re
import struct
import sys

OUT = pathlib.Path(__file__).resolve().parents[2] / "crates/ide-text/src/unicode/unicode.bin"
CATEGORIES = [
    "Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Mc", "Me", "Nd", "Nl", "No", "Pc", "Pd", "Ps", "Pe",
    "Pi", "Pf", "Po", "Sm", "Sc", "Sk", "So", "Zs", "Zl", "Zp", "Cc", "Cf", "Cs", "Co", "Cn",
]  # fmt: skip
STEP = 128


def rows(path):
    for line in path.read_text(encoding="utf-8-sig").splitlines():
        line = line.split("#")[0].strip()
        if line:
            yield [field.strip() for field in line.split(";")]


def u24(n):
    return struct.pack("<I", n)[:3]


def varint(n):
    out = bytearray()
    while n >= 0x80:
        out.append(n & 0x7F | 0x80)
        n >>= 7
    out.append(n)
    return bytes(out)


def span(text):
    first, _, last = text.partition("..")
    return int(first, 16), int(last or first, 16)


def main():
    folder = pathlib.Path(sys.argv[1])
    data = [row for row in rows(folder / "UnicodeData.txt")]
    version = re.search(r"(\d+)\.(\d+)", (folder / "Scripts.txt").read_text()[:60])

    category = ["Cn"] * 0x110000
    names, ranges, pairs, classes = [], [], [], []
    first = None
    for row in data:
        code, name = int(row[0], 16), row[1]
        if name.endswith(", First>"):
            first = code
            continue
        start = first if name.endswith(", Last>") else code
        for c in range(start, code + 1):
            category[c] = row[2]
        if name.endswith(", Last>"):
            ranges.append((start, code, name[1:-7]))
        first = None
        if row[3] != "0":
            classes.append((code, int(row[3])))
        if row[5] and not row[5].startswith("<"):
            parts = [int(p, 16) for p in row[5].split()]
            pairs.append((code, parts[0], parts[1] if len(parts) > 1 else 0))
        # Controls have no name; their old one says what they are.
        name = row[10] if name == "<control>" else name
        if name and not name.startswith("<"):
            hexed = f"{code:04X}"
            if name.endswith("-" + hexed):
                name = name[: -len(hexed)] + "@"
            names.append((code, name.split(" ")))

    # Names: the words by how often they come, then for each character the
    # distance from the one before and its words.
    count = collections.Counter(word for _, words in names for word in words)
    words = sorted(count, key=lambda w: (-count[w], w))
    number = {word: n for n, word in enumerate(words)}
    texts = b"".join(w.encode() + b"\n" for w in words)
    entries, index, before = bytearray(), bytearray(), 0
    for n, (code, parts) in enumerate(names):
        if n % STEP == 0:
            index += u24(code) + u24(len(entries))
            before = code
        entries += varint(code - before) + varint(len(parts))
        entries += b"".join(varint(number[p]) for p in parts)
        before = code

    script = ["Unknown"] * 0x110000
    for where, name in rows(folder / "Scripts.txt"):
        start, end = span(where)
        script[start : end + 1] = [name] * (end + 1 - start)
    scripts = sorted(set(script))
    kinds, last = bytearray(), None
    for c in range(0x110000):
        kind = (CATEGORIES.index(category[c]), scripts.index(script[c]))
        if kind != last:
            kinds += u24(c) + bytes(kind)
            last = kind

    alike = bytearray()
    found = {}
    for source, target, *_ in rows(folder / "confusables.txt"):
        target = [int(t, 16) for t in target.split()]
        if " " not in source and len(target) == 1 and 0x20 < target[0] < 0x7F:
            found[int(source, 16)] = target[0]
    for code, target in sorted(found.items()):
        if code >= 0x80:
            alike += u24(code) + bytes([target])

    left_out = {int(row[0], 16) for row in rows(folder / "CompositionExclusions.txt")}
    starters = {code for code, _ in classes}
    decomposed = bytearray()
    for code, a, b in sorted(pairs):
        # Singletons, and what starts with a mark, never compose either.
        never = code in left_out or b == 0 or code in starters or a in starters
        decomposed += u24(code) + u24(a) + u24(b) + bytes([never])
    marks = b"".join(u24(code) + bytes([n]) for code, n in sorted(classes))

    sections = [
        f"{version[1]}.{version[2]}".encode(),
        "\n".join(scripts).replace("_", " ").encode(),
        b"".join(u24(a) + u24(b) for a, b, _ in ranges),
        "\n".join(name for _, _, name in ranges).encode(),
        bytes(kinds),
        bytes(alike),
        bytes(decomposed),
        marks,
        texts,
        bytes(index),
        bytes(entries),
    ]
    out = b"".join(struct.pack("<I", len(s)) for s in sections) + b"".join(sections)
    print([len(s) for s in sections], len(out))
    if "--check" in sys.argv:
        sys.exit(0 if OUT.read_bytes() == out else "the table differs")
    OUT.write_bytes(out)


if __name__ == "__main__":
    main()
