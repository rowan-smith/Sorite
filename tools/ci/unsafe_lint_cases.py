#!/usr/bin/env python3
"""Prove the unsafe-policy lints fire where `unsafe` can hide (ADR 0064, UP-002).

Builds a throwaway Cargo workspace whose lint table is copied from the
repository's root `Cargo.toml`, with one crate per way `unsafe` code can
reach a first-party crate:

  local-macro     a local `macro_rules!` that expands to an `unsafe` block
  external-macro  a macro from another crate that expands to one
  proc-macro      a proc-macro attribute that adds an `unsafe` function
  build-include   code a build script generates, pulled in with `include!`
  cfg-windows     an `unsafe` block behind `#[cfg(windows)]` (Windows only)
  clean           no `unsafe` at all: must pass, so a broken setup is seen

Each seeded crate must be refused: by `cargo clippy -- -D warnings` with
the `unsafe_code` lint, or, where the compiler cannot see it, by the
boundary check (`unsafe_check.py`). Today rustc does not apply
`unsafe_code` to code that another crate's `macro_rules!` or proc-macro
expands to, so for those two cases the boundary check, which scans
first-party macro crates (string literals included), is the control. The
clean crate must pass both. Run by CI on Linux, macOS
and Windows (`python3 tools/ci/unsafe_lint_cases.py`). Needs cargo and
clippy; standard library otherwise.
"""

from __future__ import annotations

import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

import unsafe_check

ROOT = Path(__file__).resolve().parents[2]

HELPER = """
#[macro_export]
macro_rules! read_byte {
    () => {
        unsafe { ::core::ptr::read(&0u8) }
    };
}
"""

ATTR = """
use proc_macro::TokenStream;

#[proc_macro_attribute]
pub fn with_unsafe(_args: TokenStream, item: TokenStream) -> TokenStream {
    format!("{item} pub fn injected() -> u8 {{ unsafe {{ ::core::ptr::read(&0u8) }} }}")
        .parse()
        .unwrap()
}
"""

CASES = {
    "local-macro": {
        "lib": """
macro_rules! read_byte {
    () => {
        unsafe { ::core::ptr::read(&0u8) }
    };
}

pub fn byte() -> u8 {
    read_byte!()
}
""",
        "deps": {},
    },
    "external-macro": {
        "lib": "pub fn byte() -> u8 {\n    helper::read_byte!()\n}\n",
        "deps": {"helper": "../helper"},
        "source": "helper/src/lib.rs",
    },
    "proc-macro": {
        "lib": "#[attr::with_unsafe]\npub fn plain() {}\n",
        "deps": {"attr": "../attr"},
        "source": "attr/src/lib.rs",
    },
    "build-include": {
        "lib": 'include!(concat!(env!("OUT_DIR"), "/generated.rs"));\n',
        "build": """
fn main() {
    let out = std::env::var("OUT_DIR").unwrap();
    std::fs::write(
        std::path::Path::new(&out).join("generated.rs"),
        "pub fn byte() -> u8 { unsafe { ::core::ptr::read(&0u8) } }\\n",
    )
    .unwrap();
}
""",
        "deps": {},
    },
    "cfg-windows": {
        "lib": """
#[cfg(windows)]
pub fn byte() -> u8 {
    unsafe { ::core::ptr::read(&0u8) }
}
""",
        "deps": {},
        "windows_only": True,
    },
    "clean": {"lib": "pub fn byte() -> u8 {\n    0\n}\n", "deps": {}, "clean": True},
}


def lint_table() -> str:
    """The root workspace's `[workspace.lints]`, as TOML text."""
    lints = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["lints"]
    lines = []
    for group, table in lints.items():
        lines.append(f"[workspace.lints.{group}]")
        lines += [f'{name} = "{level}"' for name, level in table.items()]
        lines.append("")
    return "\n".join(lines)


def package(name: str, deps: dict, lints: bool, proc_macro: bool = False, build: bool = False) -> str:
    text = f'[package]\nname = "{name}"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n'
    if build:
        text += 'build = "build.rs"\n'
    if proc_macro:
        text += "\n[lib]\nproc-macro = true\n"
    if deps:
        text += "\n[dependencies]\n" + "".join(f'{d} = {{ path = "{p}" }}\n' for d, p in deps.items())
    if lints:
        text += "\n[lints]\nworkspace = true\n"
    return text


def write(base: Path) -> None:
    # The repository's pinned toolchain, so the lints are the ones CI uses.
    (base / "rust-toolchain.toml").write_text((ROOT / "rust-toolchain.toml").read_text())
    members = ["helper", "attr", *CASES]
    (base / "Cargo.toml").write_text(
        '[workspace]\nresolver = "3"\nmembers = [' + ", ".join(f'"{m}"' for m in members) + "]\n\n" + lint_table()
    )
    for name, source, proc_macro in (("helper", HELPER, False), ("attr", ATTR, True)):
        (base / name / "src").mkdir(parents=True)
        # Third-party crates are not under the policy: no lint table.
        (base / name / "Cargo.toml").write_text(package(name, {}, False, proc_macro=proc_macro))
        (base / name / "src" / "lib.rs").write_text(source)
    for name, case in CASES.items():
        (base / name / "src").mkdir(parents=True)
        build = "build" in case
        (base / name / "Cargo.toml").write_text(package(name, case["deps"], True, build=build))
        (base / name / "src" / "lib.rs").write_text(case["lib"])
        if build:
            (base / name / "build.rs").write_text(case["build"])


def refused_by_lint(stderr: str) -> bool:
    return "unsafe-code" in stderr or "unsafe_code" in stderr


def main() -> int:
    windows = sys.platform == "win32"
    failures = []
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        write(base)
        files = [str(p.relative_to(base)).replace("\\", "/") for p in base.rglob("*") if p.is_file()]
        boundary = unsafe_check.check(base, files)
        for name, case in CASES.items():
            if case.get("windows_only") and not windows:
                print(f"{name}: skipped (runs on the Windows runner)")
                continue
            run = subprocess.run(
                ["cargo", "clippy", "--quiet", "-p", name, "--", "-D", "warnings"],
                cwd=base, capture_output=True, text=True,
            )
            if case.get("clean"):
                ok = run.returncode == 0 and not any(e.startswith(f"{name}/") for e in boundary)
                print(f"{name}: {'passes' if ok else 'FAILED'}")
                if not ok:
                    failures.append(f"{name}: the clean crate was refused, so the setup is broken:\n{run.stderr}")
                continue
            by_lint = run.returncode != 0 and refused_by_lint(run.stderr)
            source = case.get("source")
            by_check = bool(source) and any(e.startswith(source) and "unsafe" in e for e in boundary)
            how = "the unsafe_code lint" if by_lint else "the boundary check" if by_check else None
            print(f"{name}: {'refused by ' + how if how else 'NOT REFUSED'}")
            if how is None:
                failures.append(f"{name}: neither the lints nor the boundary check refused it:\n{run.stderr}")
    if failures:
        print("\n".join(failures), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
