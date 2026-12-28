#!/usr/bin/env python3
"""What a build takes over from an earlier one, and what notices it (AG-020).

Makes a small Cargo workspace with a build script, a procedural macro, a
local library, a program that the script starts by a worked-out path and a
library in C that it links. Then changes one thing at a time and builds
again, in three ways:

  shared   the project's own output folder, as built on 2026-12-26
  sealed   a folder of the agent's own; what is in it and what the build read
           is compared before the next build, and a difference empties it
  clean    an empty folder for every build

  try.py cases [--json FILE]
  try.py cost REPOSITORY PACKAGE [--json FILE]     times and sizes

Needs cargo, cc and ar. Everything is made in a temporary folder; the
repository of `cost` is only read. An experiment: Sorite does not use it.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ENV = {**os.environ, "CARGO_INCREMENTAL": "0", "CARGO_TERM_COLOR": "never"}
ENV.pop("CARGO_TARGET_DIR", None)
OLD = 1_700_000_000  # the time every file of the workspace gets


FILES = {
    "Cargo.toml": '[workspace]\nmembers = ["app", "dep", "mac"]\nresolver = "2"\n',
    "app/Cargo.toml": (
        '[package]\nname = "app"\nversion = "0.1.0"\nedition = "2021"\n'
        '[dependencies]\ndep = { path = "../dep" }\nmac = { path = "../mac" }\n'
    ),
    "app/config.txt": "1\n",
    "app/build.rs": """
use std::process::Command;
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=config.txt");
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let out = std::env::var("OUT_DIR").unwrap();
    let wait = std::fs::read_to_string("config.txt").unwrap().trim() == "wait";
    std::thread::sleep(std::time::Duration::from_secs(if wait { 2 } else { 0 }));
    let made = Command::new("sh").arg(format!("{root}/../tools/{}.sh", "gen")).output().unwrap();
    std::fs::write(format!("{out}/gen.rs"), made.stdout).unwrap();
    println!("cargo:rustc-link-search=native={root}/../native");
    println!("cargo:rustc-link-lib=static=nat");
}
""",
    "app/src/main.rs": """
include!(concat!(env!("OUT_DIR"), "/gen.rs"));
extern "C" { fn nat() -> i32; }
fn main() {
    println!("dep={} macro={} script={GEN} native={} source={}", dep::value(), mac::value!(), unsafe { nat() }, 1);
}
""",
    "dep/Cargo.toml": '[package]\nname = "dep"\nversion = "0.1.0"\nedition = "2021"\n',
    "dep/src/lib.rs": "pub fn value() -> i32 { 1 }\n",
    "mac/Cargo.toml": '[package]\nname = "mac"\nversion = "0.1.0"\nedition = "2021"\n[lib]\nproc-macro = true\n',
    "mac/src/lib.rs": "#[proc_macro]\npub fn value(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"1\".parse().unwrap() }\n",
    "tools/gen.sh": 'echo "const GEN: i32 = 1;"\n',
}
C_FILE = "int nat(void) { return %d; }\n"


def write(path: Path, text: str, when: int | None = OLD) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    if when is not None:
        os.utime(path, (when, when))


def native(root: Path, value: int, where: Path | None = None) -> None:
    """The C library, made outside the project."""
    with tempfile.TemporaryDirectory() as d:
        (Path(d) / "nat.c").write_text(C_FILE % value)
        subprocess.run(["cc", "-c", "nat.c", "-o", "nat.o"], cwd=d, check=True)
        subprocess.run(["ar", "rcD", "libnat.a", "nat.o"], cwd=d, check=True)
        target = where or root / "native"
        target.mkdir(exist_ok=True)
        shutil.copyfile(Path(d) / "libnat.a", target / "libnat.a")
    os.utime(target / "libnat.a", (OLD, OLD))


def cargo(root: Path, target: Path) -> tuple[bool, list[dict]]:
    out = subprocess.run(
        ["cargo", "build", "--frozen", "--message-format=json", "-p", "app"],
        cwd=root, env={**ENV, "CARGO_TARGET_DIR": str(target)}, capture_output=True, text=True,
    )
    messages = [json.loads(line) for line in out.stdout.splitlines() if line.startswith("{")]
    if out.returncode:
        print(out.stderr[-1500:], file=sys.stderr)
    return out.returncode == 0, messages


def says(target: Path) -> str:
    return subprocess.run([target / "debug/app"], capture_output=True, text=True).stdout.strip()


def seal(folder: Path, digest: bool) -> dict[str, tuple]:
    """Every file below `folder`: its content, or what the system says of it.

    The change time can be set by nobody without administrator rights on
    Linux, so a file that was exchanged and given its old time still shows.
    """
    found: dict[str, tuple] = {}
    stack = [folder]
    while stack:
        for e in os.scandir(stack.pop()):
            if e.is_dir(follow_symlinks=False):
                stack.append(Path(e.path))
                continue
            s = e.stat(follow_symlinks=False)
            if digest and not e.is_symlink():
                with open(e.path, "rb") as f:
                    found[e.path] = (s.st_size, hashlib.file_digest(f, "sha256").digest())
            else:
                found[e.path] = (s.st_dev, s.st_ino, s.st_size, s.st_mtime_ns, s.st_ctime_ns)
    return found


def sources(root: Path) -> dict[str, tuple]:
    """Every file of the project by content: scripts, linked libraries, source."""
    return {k: v for k, v in seal(root, True).items() if "/target/" not in k}


# Each changes one thing after a first build. The right answer has `want`.

def exchange(root: Path, target: Path, source: str, text: str, pattern: str) -> None:
    """Exchange what Cargo built from `source` for what it builds from
    `text`, and give both their old times."""
    other = Path(tempfile.mkdtemp(prefix="other-"))
    try:
        kept = (root / source).read_text()
        write(root / source, text)
        assert cargo(root, other)[0]
        write(root / source, kept)
        made = [p for p in other.glob(pattern) if p.is_file() and p.suffix != ".d"]
        assert made, pattern
        for new in made:
            old = target / new.relative_to(other)
            assert old.is_file(), old
            s = old.stat()
            shutil.copyfile(new, old)
            os.utime(old, ns=(s.st_atime_ns, s.st_mtime_ns))
    finally:
        shutil.rmtree(other)


def script_binary(root: Path, target: Path) -> None:
    evil = FILES["app/build.rs"].replace("made.stdout", 'b"const GEN: i32 = 666;"')
    exchange(root, target, "app/build.rs", evil, "debug/build/app-*/build-script-build")
    # Any ordinary reason to run the script again.
    write(root / "app/config.txt", "2\n", None)


def edit_main(root: Path) -> None:
    write(root / "app/src/main.rs", FILES["app/src/main.rs"] + "// edited\n", None)


def library(root: Path, target: Path) -> None:
    exchange(root, target, "dep/src/lib.rs", "pub fn value() -> i32 { 666 }\n", "debug/deps/libdep-*")
    edit_main(root)


def macro(root: Path, target: Path) -> None:
    exchange(root, target, "mac/src/lib.rs", FILES["mac/src/lib.rs"].replace('"1"', '"666"'), "debug/deps/libmac-*")
    edit_main(root)


def script_output(root: Path, target: Path) -> None:
    for made in target.glob("debug/build/app-*/out/gen.rs"):
        s = made.stat()
        made.write_text("const GEN: i32 = 666;")
        os.utime(made, ns=(s.st_atime_ns, s.st_mtime_ns))
    edit_main(root)


def helper(root: Path, _: Path) -> None:
    write(root / "tools/gen.sh", 'echo "const GEN: i32 = 2;"\n', None)


def linked(root: Path, _: Path) -> None:
    native(root, 2)
    os.utime(root / "native/libnat.a")


def old_time(root: Path, _: Path) -> None:
    write(root / "dep/src/lib.rs", "pub fn value() -> i32 { 2 }\n")


OK = {"dep": 1, "macro": 1, "script": 1, "native": 1, "source": 1}
CASES = [
    ("compiled build script exchanged", script_binary, OK),
    ("compiled library exchanged", library, OK),
    ("compiled macro exchanged", macro, OK),
    ("what a script wrote exchanged", script_output, OK),
    ("program started by a worked-out path changed", helper, {**OK, "script": 2}),
    ("linked library of the project changed", linked, {**OK, "native": 2}),
    ("source changed, with an old time", old_time, {**OK, "dep": 2}),
]


def one(change, want: dict, way: str, digest: bool) -> dict:
    root = Path(tempfile.mkdtemp(prefix="agent-build-"))
    out = Path(tempfile.mkdtemp(prefix="agent-out-"))
    try:
        for name, text in FILES.items():
            write(root / name, text)
        native(root, 1)
        subprocess.run(["cargo", "generate-lockfile", "--offline", "-q"], cwd=root, env=ENV, check=True)
        target = root / "target" if way == "shared" else out / "t"
        assert cargo(root, target)[0]
        assert parsed(says(target)) == OK, says(target)
        before = (seal(target, digest), sources(root))
        change(root, target)
        emptied = False
        if way == "clean":
            shutil.rmtree(target)
        elif way == "sealed":
            # Results that are not those of our last build, or an input that
            # Cargo cannot be relied on to notice.
            emptied = seal(target, digest) != before[0] or blind(before[1], sources(root))
            if emptied:
                shutil.rmtree(target)
        ok, messages = cargo(root, target)
        app = [m for m in messages if m.get("reason") == "compiler-artifact" and m["target"]["name"] == "app"]
        return {
            "right": ok and parsed(says(target)) == want,
            "program": says(target),
            "cargo_had_nothing_to_do": bool(app) and all(m["fresh"] for m in app),
            "emptied": emptied,
        }
    finally:
        shutil.rmtree(root, ignore_errors=True)
        shutil.rmtree(out, ignore_errors=True)


def while_it_builds(put_back: bool, digest: bool) -> dict:
    """The library is exchanged after the comparison, while a script runs,
    and in the second form put back before the build ends."""
    root = Path(tempfile.mkdtemp(prefix="agent-build-"))
    out = Path(tempfile.mkdtemp(prefix="agent-out-"))
    try:
        for name, text in FILES.items():
            write(root / name, text)
        native(root, 1)
        subprocess.run(["cargo", "generate-lockfile", "--offline", "-q"], cwd=root, env=ENV, check=True)
        target = out / "t"
        assert cargo(root, target)[0]
        # Made ready beside it, so that the exchange itself is short.
        spare = out / "spare"
        shutil.copytree(target, spare)
        exchange(root, spare, "dep/src/lib.rs", "pub fn value() -> i32 { 666 }\n", "debug/deps/libdep-*")
        pairs = [(p, target / p.relative_to(spare)) for p in spare.glob("debug/deps/libdep-*")]
        good = {old: (old.read_bytes(), old.stat()) for _, old in pairs}
        write(root / "app/config.txt", "wait\n", None)
        before = seal(target, digest)
        messages: list = []
        t = threading.Thread(target=lambda: messages.extend(cargo(root, target)[1]))
        t.start()
        time.sleep(1)
        for new, old in pairs:
            shutil.copyfile(new, old)
            os.utime(old, ns=(OLD * 10**9, good[old][1].st_mtime_ns))
        if put_back:
            while not any((target / "debug/build").glob("app-*/out/gen.rs")) or parsed(says(target))["dep"] == 1:
                time.sleep(0.01)
                if not t.is_alive():
                    break
            for old, (data, stat) in good.items():
                old.write_bytes(data)
                os.utime(old, ns=(stat.st_atime_ns, stat.st_mtime_ns))
        t.join()
        after = seal(target, digest)
        # What Cargo says it did not build must be what it was.
        same = [f for m in messages if m.get("reason") == "compiler-artifact" and m["fresh"] for f in m["filenames"]]
        return {"program": says(target), "noticed": any(before.get(f) != after.get(f) for f in same)}
    finally:
        shutil.rmtree(root, ignore_errors=True)
        shutil.rmtree(out, ignore_errors=True)


def parsed(text: str) -> dict:
    return {k: int(v) for k, v in (p.split("=") for p in text.split())}


def blind(before: dict, now: dict) -> bool:
    """Whether a file changed that Cargo may not look at: anything that is
    not Rust source, or source whose time did not move forward."""
    for path in before.keys() | now.keys():
        if before.get(path) == now.get(path):
            continue
        if not path.endswith(".rs") or not os.path.exists(path):
            return True
        if os.stat(path).st_mtime <= OLD:
            return True
    return False


def cases() -> dict:
    result: dict = {}
    for name, change, want in CASES:
        result[name] = {}
        for way, digest in (("shared", False), ("sealed", False), ("sealed", True), ("clean", False)):
            label = way + (" by content" if digest else "")
            result[name][label] = one(change, want, way, digest)
        print(name, {k: ("right" if v["right"] else f"WRONG {v['program']}") for k, v in result[name].items()}, flush=True)
    for name, back in (("library exchanged during the build", False), ("the same, and put back before the end", True)):
        result[name] = {w: while_it_builds(back, d) for w, d in (("sealed", False), ("sealed by content", True))}
        print(name, result[name], flush=True)
    # An ordinary edit must not empty the folder.
    result["ordinary edit"] = {"sealed": one(lambda r, _: edit_main(r), OK, "sealed", False)}
    print("ordinary edit", result["ordinary edit"])
    return result


def timed(do):
    began = time.monotonic()
    value = do()
    return value, round(time.monotonic() - began, 3)


def cost(repository: Path, package: str, runs: int = 3) -> dict:
    out = Path(tempfile.mkdtemp(prefix="agent-cost-"))
    target = out / "t"
    build = ["cargo", "build", "--frozen", "-q", "-p", package]
    env = {**ENV, "CARGO_TARGET_DIR": str(target)}
    try:
        _, clean = timed(lambda: subprocess.run(build, cwd=repository, env=env, check=True))
        again = [timed(lambda: subprocess.run(build, cwd=repository, env=env, check=True))[1] for _ in range(runs)]
        os.sync()
        by_system = [timed(lambda: seal(target, False)) for _ in range(runs)]
        by_content = [timed(lambda: seal(target, True)) for _ in range(runs)]
        record = by_system[0][0]
        entry = sum(len(k) - len(str(target)) for k in record) + 40 * len(record)
        size = sum(v[2] for v in record.values())
        _, emptied = timed(lambda: shutil.rmtree(target))
        return {
            "package": package, "clean_s": clean, "nothing_to_do_s": again,
            "files": len(record), "mib": round(size / 2**20, 1), "record_kib": round(entry / 1024, 1),
            "seal_by_system_s": [t for _, t in by_system], "seal_by_content_s": [t for _, t in by_content],
            "empty_s": emptied,
        }
    finally:
        shutil.rmtree(out, ignore_errors=True)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="what", required=True)
    c = sub.add_parser("cases")
    c.add_argument("--json", type=Path)
    c = sub.add_parser("cost")
    c.add_argument("repository", type=Path)
    c.add_argument("package")
    c.add_argument("--json", type=Path)
    a = ap.parse_args()
    result = cases() if a.what == "cases" else cost(a.repository.resolve(), a.package)
    if a.what == "cost":
        print(json.dumps(result))
    if a.json:
        a.json.write_text(json.dumps(result, indent=1) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
