#!/usr/bin/env python3
"""What a Linux program needs of the system it is started on (ADR 0120).

    baseline.py PROGRAM... [--glibc 2.34] [--json FILE]

For each program and library: the newest glibc it asks for and the functions
that need it, every library the system's loader has to find, and the oldest
kernel its note names. With --glibc the exit code is 1 when one needs a
newer glibc, or a library nobody expects.

This reads the files alone. A library a program opens while it runs does not
show here, and a program that starts is only shown by starting it. Needs
`readelf` from binutils.
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

# Parts of glibc and of the compiler's own library: on every system with
# glibc. WebKitGTK and what comes with it only for the preview host.
EVERYWHERE = re.compile(r"^(libc|libm|libdl|libpthread|librt|libgcc_s|ld-linux-[\w-]+)\.so\.\d+$")
PREVIEW = re.compile(
    r"^(libwebkit2gtk-4\.1|libjavascriptcoregtk-4\.1|libsoup-3\.0|libgtk-3|libgdk-3|libg(lib|object|io|module|thread)-2\.0"
    r"|libgdk_pixbuf-2\.0|libcairo(-gobject)?|libpango(cairo)?-1\.0|libatk-1\.0|libharfbuzz|libX11|libdbus-1|libz)\.so\.\d+$"
)
NEED = re.compile(r"\(NEEDED\)\s+Shared library: \[([^\]]+)\]")
SYMBOL = re.compile(r"\sUND\s+(\S+?)@(GLIBC_[\d.]+)")
KERNEL = re.compile(r"OS: Linux, ABI: ([\d.]+)")


def version(text: str) -> tuple[int, ...]:
    return tuple(int(part) for part in text.split("."))


def needs(dynamic: str, symbols: str, notes: str) -> dict:
    """From what `readelf` prints of the dynamic section, the dynamic
    symbols and the notes."""
    by_version: dict[str, set[str]] = {}
    for name, wanted in SYMBOL.findall(symbols):
        by_version.setdefault(wanted.removeprefix("GLIBC_"), set()).add(name)
    newest = max(by_version, key=version, default=None)
    kernel = KERNEL.search(notes)
    return {
        "glibc": newest,
        "because_of": sorted(by_version.get(newest, ())),
        "libraries": sorted(NEED.findall(dynamic)),
        "kernel_note": kernel[1] if kernel else None,
    }


def problems(name: str, found: dict, glibc: str) -> list[str]:
    out = []
    if found["glibc"] and version(found["glibc"]) > version(glibc):
        out.append(f"{name} needs glibc {found['glibc']} for {', '.join(found['because_of'])}; at most {glibc} is allowed")
    for library in found["libraries"]:
        if not (EVERYWHERE.match(library) or ("preview" in name and PREVIEW.match(library))):
            out.append(f"{name} needs {library}, which not every system has")
    return out


def read(program: Path) -> dict:
    def readelf(*args: str) -> str:
        return subprocess.run(["readelf", "--wide", *args, str(program)], check=True, capture_output=True, text=True,
                              env={"LC_ALL": "C", "PATH": "/usr/bin:/bin"}).stdout

    return needs(readelf("--dynamic"), readelf("--dyn-syms"), readelf("--notes"))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("program", type=Path, nargs="+")
    parser.add_argument("--glibc")
    parser.add_argument("--json", type=Path)
    args = parser.parse_args(argv)
    found = {p.name: read(p) for p in args.program}
    wrong = []
    for name, n in found.items():
        because = f" ({', '.join(n['because_of'][:4])}{', …' if len(n['because_of']) > 4 else ''})" if n["because_of"] else ""
        print(f"{name}: glibc {n['glibc']}{because}; kernel note {n['kernel_note']}; {', '.join(n['libraries'])}")
        if args.glibc:
            wrong += problems(name, n, args.glibc)
    if args.json:
        args.json.write_text(json.dumps(found, indent=2) + "\n")
    for line in wrong:
        print(line, file=sys.stderr)
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
