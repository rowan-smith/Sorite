#!/usr/bin/env python3
"""P4H-012: build a program for distribution, the same way everywhere.

    release_build.py build  --package NAME --target TRIPLE --symbols DIR
                            [--manifest PATH] [--target-dir DIR] [--bin NAME]
                            [--keep-names]
    release_build.py trace  --symbols FILE [TRACE]
    release_build.py check  --program PATH --symbols DIR
    release_build.py compare ONE OTHER

`build` runs the release build with everything that makes two builds of one
commit the same (the commit time, and neutral names for the folders of this
machine), then puts what only a stack trace needs into files of their own
under DIR and leaves the program without it. It prints the program's path.
On Linux the code that Sorite runs at start and while typing is put together
(code_order.py). With --keep-names the functions' names stay in the program, for programs
that do not say after a failure where they were loaded (crash.rs).

`trace` reads a stack trace of a program without that information (from a
file, else standard input) and prints it with functions, files and lines.
FILE is the symbol file of the very same build. Linux and macOS; on Windows
put the `.pdb` file beside the program and repeat the failure.

`check` lets Sorite fail on purpose and says whether that can be read.

`compare` says whether two builds of a program are the same file, and if not
where they differ, with the text around it. Its exit code is 1 then.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import code_order  # noqa: E402
import devarchive  # noqa: E402

REPO = devarchive.REPO
# What apps/desktop/src/crash.rs writes after a failure.
POINT = re.compile(r"Trace point (0x[0-9a-f]+)")
CALLS = re.compile(r"^Calls:((?: 0x[0-9a-f]+)+)$", re.M)
ANCHOR = "crash::trace_point"


def remaps(target_dir: Path) -> list[tuple[str, str]]:
    """Folders of this machine and what the program shows instead. Where
    two fit, the later one counts, for rustc and for C compilers."""
    cargo = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    names = []
    # Where the sources of the standard library are installed, rustc shows
    # that folder; elsewhere it shows /rustc/COMMIT.
    sysroot = devarchive._run("rustc", "--print", "sysroot")
    commit = re.search(r"^commit-hash: (\w+)$", devarchive._run("rustc", "-vV") or "", re.M)
    if sysroot and commit:
        names.append((str(Path(sysroot) / "lib/rustlib/src/rust"), f"/rustc/{commit[1]}"))
    return [*names, (str(cargo), "/cargo"), (str(REPO), "/sorite"), (str(target_dir), "/target")]


def build_env(target: str, target_dir: Path, environ: dict, keep_names: bool = False) -> dict:
    env = dict(environ)
    env["SOURCE_DATE_EPOCH"] = str(devarchive.source_date_epoch())
    env["CARGO_INCREMENTAL"] = "0"
    env["CARGO_TARGET_DIR"] = str(target_dir)
    env.setdefault("SORITE_COMMIT", devarchive._run("git", "rev-parse", "HEAD") or "")
    names = remaps(target_dir)
    flags = env.pop("RUSTFLAGS", "").split()
    flags += [f"--remap-path-prefix={a}={b}" for a, b in names]
    if "windows" in target:
        # The time in the file's header becomes a digest of its contents.
        flags.append("-Clink-arg=/Brepro")
    else:
        maps = " ".join(f"-ffile-prefix-map={a}={b}" for a, b in names)
        env["CFLAGS"] = f"{env.get('CFLAGS', '')} {maps}".strip()
        env["CXXFLAGS"] = f"{env.get('CXXFLAGS', '')} {maps}".strip()
    if "apple" in target:
        env["ZERO_AR_DATE"] = "1"
        # rustc collects the lines into a .dSYM folder, then strips.
        env["CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO"] = "packed"
        env["CARGO_PROFILE_RELEASE_STRIP"] = "debuginfo" if keep_names else "symbols"
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    return env


def is_ordered(target: str, name: str) -> bool:
    """Whether the program's code is put in order: there is a list for it."""
    return "linux" in target and name == "sorite"


def split(program: Path, target: str, symbols: Path, keep_names: bool = False) -> Path:
    """Move the trace information of `program` to `symbols`."""
    symbols.mkdir(parents=True, exist_ok=True)
    if "windows" in target:
        # The linker already writes it to a file of its own.
        made = program.with_name(program.stem.replace("-", "_") + ".pdb")
        kept = symbols / made.name
        shutil.copy2(made, kept)
    elif "apple" in target:
        made = program.with_name(program.name + ".dSYM")
        kept = symbols / made.name
        shutil.rmtree(kept, ignore_errors=True)
        shutil.copytree(made.resolve(), kept)
    else:
        kept = symbols / (program.name + ".debug")
        run = lambda *cmd: subprocess.run([*map(str, cmd)], check=True)  # noqa: E731
        run("objcopy", "--only-keep-debug", program, kept)
        kept.chmod(0o644)
        run("strip", "--strip-debug" if keep_names else "--strip-all", program)
        # Its name and checksum, so that a debugger, and a trace of the
        # program itself, find it beside the program.
        run("objcopy", f"--add-gnu-debuglink={kept}", program)
    return kept


def build(a) -> Path:
    manifest = (REPO / a.manifest).resolve()
    target_dir = Path(a.target_dir or manifest.parent / "target").resolve()
    name = a.bin or a.package
    cmd = ["cargo", "build", "--release", "--locked", "--manifest-path", str(manifest),
           "-p", a.package, "--target", a.target, *(["--bin", a.bin] if a.bin else [])]
    env = build_env(a.target, target_dir, dict(os.environ), a.keep_names)
    if is_ordered(a.target, name):
        env[f"CARGO_TARGET_{a.target.upper().replace('-', '_')}_LINKER"] = code_order.__file__
        env["SORITE_CODE_ORDER"] = str(code_order.NAMES)
    subprocess.run(cmd, cwd=manifest.parent, check=True, env=env)
    program = target_dir / a.target / "release" / (name + (".exe" if "windows" in a.target else ""))
    kept = split(program, a.target, Path(a.symbols), a.keep_names)
    if is_ordered(a.target, name):
        code_order.check(kept, code_order.NAMES)
    return program


def dwarf(symbols: Path) -> Path:
    """The file with the lines: itself, or the one inside a .dSYM folder."""
    if symbols.is_dir():
        return next((symbols / "Contents/Resources/DWARF").iterdir())
    return symbols


def anchor_address(symbols: Path) -> int:
    out = subprocess.run(["nm", str(symbols)], capture_output=True, text=True, check=True).stdout
    # `crash::trace_point` in either of Rust's ways of writing names.
    crate, function = ANCHOR.split("::")
    wanted = re.compile(f"{len(crate)}{crate}{len(function)}{function}")
    for line in out.splitlines():
        parts = line.split()
        if len(parts) == 3 and wanted.search(parts[2]):
            return int(parts[0], 16)
    raise SystemExit(f"{symbols}: not the symbols of a Sorite program ({ANCHOR} is missing)")


def lookup(symbols: Path, addresses: list[int]) -> list[list[tuple[str, str]]]:
    """(function, file:line) of each address, inlined callers after it."""
    found = []
    llvm = shutil.which("llvm-symbolizer")
    for address in map(hex, addresses):
        if sys.platform == "darwin" and not llvm:
            # `function (in program) (file.rs:12)`
            out = subprocess.run(["atos", "-i", "-fullPath", "-o", str(symbols), address],
                                 capture_output=True, text=True, check=True).stdout
            found.append([(m[1], m[2]) for m in re.finditer(r"^(.*) \(in .*?\) \((.*:\d+)\)$", out, re.M)])
            continue
        cmd = ([llvm, "--demangle", "--inlines", "--output-style=GNU", "-f"] if llvm
               else ["addr2line", "-C", "-f", "-i"])
        out = subprocess.run([*cmd, "-e", str(symbols), address],
                             capture_output=True, text=True, check=True).stdout
        lines = [line for line in out.splitlines() if line]
        found.append([(f, at) for f, at in zip(lines[::2], lines[1::2]) if f != "??"])
    return found


def readable(trace: str, symbols: Path) -> str:
    symbols = dwarf(symbols)
    point, calls = POINT.search(trace), CALLS.search(trace)
    if not point or not calls:
        raise SystemExit("the trace has no `Trace point 0x…` and `Calls: 0x…`: there is nothing to look up")
    moved = int(point[1], 16) - anchor_address(symbols)
    # An address is where a call returns to; the call is just before it.
    addresses = [int(a, 16) - moved - 1 for a in calls[1].split()]
    out = []
    for number, found in enumerate(lookup(symbols, [max(a, 0) for a in addresses])):
        # Outside the program: a library of the system.
        for function, at in found or [("(system)", "")]:
            out.append(f"{number:4}: {function}" + (f"\n        at {at}" if at else ""))
    return trace[:calls.start()] + "\n".join(["Calls:", *out]) + trace[calls.end():]


def check(program: Path, symbols: Path) -> None:
    """The way a person's crash report is read, once."""
    wanted = ("fail_on_purpose", "failing_step", "crash.rs:")
    with tempfile.TemporaryDirectory() as tmp:
        # Away from the build's folder, where the program could find its
        # information by itself.
        copy = Path(tmp) / program.name
        shutil.copy2(program, copy)
        windows = program.suffix == ".exe"
        if windows:
            shutil.copy2(symbols / (program.stem.replace("-", "_") + ".pdb"), tmp)
        done = subprocess.run([str(copy), "--check-crash-trace"], capture_output=True, text=True,
                              encoding="utf-8", errors="replace", timeout=120, cwd=tmp,
                              env={**os.environ, "RUST_BACKTRACE": "full" if windows else "1"})
    if windows:
        text = done.stderr
    else:
        if wanted[0] in done.stderr:
            raise SystemExit(f"the program still holds its own names:\n{done.stderr}")
        kept = next(p for p in (symbols / (program.name + e) for e in (".debug", ".dSYM")) if p.exists())
        text = readable(done.stderr, kept)
    missing = [w for w in wanted if w not in text]
    if done.returncode == 0 or missing:
        raise SystemExit(f"exit {done.returncode}, not in the trace: {missing}\n{text}")
    print("ok: the trace names the functions and lines of the failure")


def differences(one: bytes, other: bytes) -> list[tuple[int, int]]:
    """(start, end) of the parts that differ, parts close together as one."""
    found: list[tuple[int, int]] = []
    step = 4096
    for block in range(0, min(len(one), len(other)), step):
        a, b = one[block:block + step], other[block:block + step]
        if a == b:
            continue
        for i, (x, y) in enumerate(zip(a, b), block):
            if x != y:
                if found and i - found[-1][1] < 64:
                    found[-1] = (found[-1][0], i + 1)
                else:
                    found.append((i, i + 1))
    return found


def compare(one: Path, other: Path, shown: int = 40) -> bool:
    a, b = one.read_bytes(), other.read_bytes()
    if a == b:
        print(f"the same: {len(a)} bytes, SHA-256 {devarchive.sha256_file(one)}")
        return True
    parts = differences(a, b)
    print(f"different: {len(a)} and {len(b)} bytes, {len(parts)} places")

    def text(data: bytes, start: int, end: int) -> str:
        near = data[max(0, start - 24):min(end, start + 48) + 24]
        return "".join(chr(c) if 32 <= c < 127 else "." for c in near)

    for start, end in parts[:shown]:
        print(f"  {start:#x} to {end:#x}\n    {text(a, start, end)}\n    {text(b, start, end)}")
    return False


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    todo = ap.add_subparsers(dest="todo", required=True)
    b = todo.add_parser("build")
    b.add_argument("--package", required=True)
    b.add_argument("--target", required=True)
    b.add_argument("--symbols", required=True, help="folder for the symbol files")
    b.add_argument("--manifest", default="Cargo.toml")
    b.add_argument("--target-dir")
    b.add_argument("--bin")
    b.add_argument("--keep-names", action="store_true")
    t = todo.add_parser("trace")
    t.add_argument("--symbols", required=True, type=Path)
    t.add_argument("trace", nargs="?", type=Path)
    c = todo.add_parser("check")
    c.add_argument("--program", required=True, type=Path)
    c.add_argument("--symbols", required=True, type=Path)
    two = todo.add_parser("compare")
    two.add_argument("one", type=Path)
    two.add_argument("other", type=Path)
    a = ap.parse_args()
    if a.todo == "compare":
        return 0 if compare(a.one, a.other) else 1
    if a.todo == "build":
        print(build(a))
    elif a.todo == "check":
        check(a.program, a.symbols)
    else:
        text = a.trace.read_text(encoding="utf-8") if a.trace else sys.stdin.read()
        sys.stdout.write(readable(text, a.symbols))
    return 0


if __name__ == "__main__":
    sys.exit(main())
