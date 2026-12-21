#!/usr/bin/env python3
"""Unsafe boundary check (ADR 0064, UP-002): the supplementary control.

The compiler lints are the primary control. This check covers what they
cannot see, or could be switched off from:

- every first-party crate of every Cargo workspace resolves to the policy
  lint set, `unsafe_code = "forbid"` (or `deny` in a registered crate);
- no `unsafe` (block, fn, trait, impl, extern, attribute) and no override
  of a policy lint anywhere outside a registered module, in sources, tests,
  examples, benches, build scripts and tools. Macro crates are scanned
  including their string literals, because the lints do not see code that
  another crate's macro expands to;
- in a registered module, every function called inside an `unsafe` block
  is one of the entry's operations, a function defined in the same file
  (called unqualified or through `self::`),
  or one of a few `std` conversions (`SAFE_CALLS`), whatever its case;
  and a raw `syscall(` names one of the entry's `syscalls` first;
- the WebView's patches add no `unsafe`; no `.cargo/config.toml` or
  workflow lowers lints (`-A`, `--cap-lints`);
- the register (`unsafe-exceptions.toml`) is consistent: registered files
  exist, statuses are known, approved-in-principle crates are not
  depended on, suspend features are not enabled, every entry is on the
  register page.

Usage: unsafe_check.py [--root DIR]. Standard library only. Exit 1 with one
line per violation; fails too when it finds no crates or no sources.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[2]
REGISTER = "unsafe-exceptions.toml"
REGISTER_PAGE = "docs/docs/development/unsafe-exceptions.md"
STATUSES = {"candidate", "approved-in-principle", "approved", "suspended", "retired"}
# Statuses whose modules may hold `unsafe`.
ALLOWING = {"approved", "approved-in-principle", "suspended"}

REQUIRED_LINTS = {
    "rust": {"unsafe_code": "forbid", "unsafe_op_in_unsafe_fn": "deny"},
    "clippy": {
        "undocumented_unsafe_blocks": "deny",
        "missing_safety_doc": "deny",
        "multiple_unsafe_ops_per_block": "deny",
        "unnecessary_safety_comment": "deny",
        "unnecessary_safety_doc": "deny",
    },
}
POLICY_LINT_NAMES = {name for table in REQUIRED_LINTS.values() for name in table} | {"unsafe-code"}
LEVEL_RANK = {"allow": 0, "warn": 1, "deny": 2, "forbid": 3}


def excluded(path: str) -> bool:
    """Language-tool fixtures, vendored trees and build output."""
    parts = PurePosixPath(path).parts
    return any(p in ("fixtures", "vendor", "target", "node_modules") for p in parts)


# --- lexer -------------------------------------------------------------------


@dataclass
class Token:
    kind: str  # ident, punct, string
    text: str
    line: int


_IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
_RAW_STRING = re.compile(r'(?:b|c)?r(#*)"')


def tokens(text: str) -> list[Token]:
    """Rust tokens without comments; string literals kept as `string`."""
    out: list[Token] = []
    i, line, n = 0, 1, len(text)
    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
        elif c.isspace():
            i += 1
        elif text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
        elif text.startswith("/*", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if text.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif text.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                else:
                    line += text[i] == "\n"
                    i += 1
        elif (m := _RAW_STRING.match(text, i)) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            end = '"' + m.group(1)
            j = text.find(end, m.end())
            j = n if j < 0 else j + len(end)
            out.append(Token("string", text[m.end() : j - len(end)], line))
            line += text.count("\n", i, j)
            i = j
        elif c == '"' or (c in "bc" and text.startswith('"', i + 1) and (i == 0 or not text[i - 1].isalnum())):
            j = i + (1 if c == '"' else 2)
            start = j
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            out.append(Token("string", text[start:j], line))
            line += text.count("\n", i, j)
            i = j + 1
        elif c == "'":
            # A char literal ('a', '\n', '\u{1F600}') or a lifetime ('a).
            m = re.match(r"'(\\.|\\u\{[0-9a-fA-F]+\}|[^\\'])'", text[i:])
            if m:
                i += m.end()
            else:
                i += 1
        elif m := _IDENT.match(text, i):
            out.append(Token("ident", m.group(0), line))
            i = m.end()
        else:
            out.append(Token("punct", c, line))
            i += 1
    return out


# --- register ----------------------------------------------------------------


@dataclass
class Module:
    entry: str
    status: str
    file: str
    path: str  # "a::b", "" = whole file
    operations: set[str]
    syscalls: set[str] = field(default_factory=set)


# Calls inside an unsafe block that are neither foreign functions nor the
# unsafe operation itself: conversions and `std::mem::zeroed` for plain
# data out-parameters (each block still holds one unsafe operation, which
# the compiler lints enforce).
SAFE_CALLS = {"from", "into", "try_from", "zeroed", "size_of", "null", "null_mut", "cast"}


@dataclass
class Register:
    entries: list[dict] = field(default_factory=list)

    def modules(self) -> list[Module]:
        found = []
        for e in self.entries:
            for spec in e.get("modules", []):
                file, _, path = spec.partition("#")
                found.append(
                    Module(
                        e["id"], e["status"], file, path, set(e.get("operations", [])), set(e.get("syscalls", []))
                    )
                )
        return found

    def allowing_modules(self, file: str) -> list[Module]:
        return [m for m in self.modules() if m.file == file and m.status in ALLOWING]

    def crate_entry(self, crate_dir: str) -> dict | None:
        for e in self.entries:
            if e.get("crate") == crate_dir and e["status"] in ALLOWING:
                return e
        return None


def load_register(root: Path) -> tuple[Register, list[str]]:
    path = root / REGISTER
    if not path.exists():
        return Register(), [f"{REGISTER}: missing"]
    data = tomllib.loads(path.read_text())
    errors = []
    entries = data.get("exception", [])
    for e in entries:
        if e.get("status") not in STATUSES:
            errors.append(f"{REGISTER}: {e.get('id')}: unknown status {e.get('status')!r}")
        if e.get("status") in ("approved", "approved-in-principle") and not e.get("approved"):
            errors.append(f"{REGISTER}: {e.get('id')}: no approval date and source")
        if e.get("status") == "suspended" and not e.get("suspend_feature"):
            errors.append(f"{REGISTER}: {e.get('id')}: suspended without a suspend_feature")
    return Register([e for e in entries if e.get("status") in STATUSES]), errors


# --- crates and lints ---------------------------------------------------------


def manifests(root: Path, files: list[str]) -> dict[str, dict]:
    found = {}
    for f in files:
        if f.endswith("Cargo.toml") and not excluded(f):
            found[f] = tomllib.loads((root / f).read_text())
    return found


def workspace_of(manifest: str, all_manifests: dict[str, dict]) -> str | None:
    """The nearest manifest at or above `manifest` with a [workspace]."""
    path = PurePosixPath(manifest).parent
    while True:
        candidate = str(path / "Cargo.toml") if str(path) != "." else "Cargo.toml"
        data = all_manifests.get(candidate)
        if data is not None and "workspace" in data:
            return candidate
        if str(path) in (".", ""):
            return None
        path = path.parent


def resolved_lints(manifest: str, all_manifests: dict[str, dict]) -> dict[str, dict]:
    data = all_manifests[manifest]
    lints = data.get("lints", {})
    if lints.get("workspace") is True:
        ws = workspace_of(manifest, all_manifests)
        return all_manifests.get(ws, {}).get("workspace", {}).get("lints", {}) if ws else {}
    return lints


def level(value) -> str:
    return value.get("level", "") if isinstance(value, dict) else str(value)


def check_lints(root: Path, all_manifests: dict[str, dict], register: Register) -> tuple[list[str], list[str]]:
    errors, crates = [], []
    for manifest, data in sorted(all_manifests.items()):
        if "package" not in data:
            continue
        crate_dir = str(PurePosixPath(manifest).parent)
        crates.append(crate_dir)
        lints = resolved_lints(manifest, all_manifests)
        registered = register.crate_entry(crate_dir) is not None
        for group, table in REQUIRED_LINTS.items():
            for name, wanted in table.items():
                if name == "unsafe_code":
                    wanted = "deny" if registered else "forbid"
                got = level(lints.get(group, {}).get(name, "allow"))
                if registered and name == "unsafe_code":
                    ok = got == "deny"
                else:
                    ok = LEVEL_RANK.get(got, 0) >= LEVEL_RANK[wanted]
                if not ok:
                    errors.append(f"{manifest}: lint {group}::{name} is {got!r}, the policy needs {wanted!r}")
    return errors, crates


# --- source scan ---------------------------------------------------------------


def is_macro_crate(crate_data: dict) -> bool:
    return bool(crate_data.get("lib", {}).get("proc-macro"))


def scan_source(path: str, text: str, register: Register, scan_strings: bool = False) -> list[str]:
    """Violations in one Rust file."""
    toks = tokens(text)
    allowing = register.allowing_modules(path)
    errors: list[str] = []
    # Functions this file defines (its own unsafe helpers among them).
    own = {toks[k + 1].text for k in range(len(toks) - 1) if toks[k].text == "fn" and toks[k + 1].kind == "ident"}
    stack: list[tuple[str, int]] = []  # (module name, brace depth inside it)
    depth = 0
    unsafe_depth: list[int] = []  # depths of open unsafe blocks

    def current() -> str:
        return "::".join(name for name, _ in stack)

    def module_for(path_now: str) -> Module | None:
        for m in allowing:
            if m.path == "" or path_now == m.path or path_now.startswith(m.path + "::"):
                return m
        return None

    def next_module(k: int) -> str | None:
        """The module an attribute ending before token `k` applies to."""
        while k < len(toks):
            t = toks[k]
            if t.text == "#":  # another attribute
                d, k = 0, k + 1
                while k < len(toks):
                    d += {"[": 1, "]": -1}.get(toks[k].text, 0)
                    k += 1
                    if d == 0:
                        break
                continue
            if t.text == "pub":
                k += 1
                if k < len(toks) and toks[k].text == "(":
                    while k < len(toks) and toks[k].text != ")":
                        k += 1
                    k += 1
                continue
            if t.text == "mod" and k + 1 < len(toks):
                return toks[k + 1].text
            return None
        return None

    i = 0
    while i < len(toks):
        t = toks[i]
        inside = module_for(current())
        if t.kind == "string":
            if scan_strings and re.search(r"\bunsafe\b", t.text) and inside is None:
                errors.append(f"{path}:{t.line}: `unsafe` in a macro crate's generated code")
        elif t.text == "mod" and i + 2 < len(toks) and toks[i + 2].text == "{":
            stack.append((toks[i + 1].text, depth + 1))
        elif t.text == "{":
            depth += 1
        elif t.text == "}":
            if unsafe_depth and unsafe_depth[-1] == depth:
                unsafe_depth.pop()
            if stack and stack[-1][1] == depth:
                stack.pop()
            depth -= 1
        elif t.kind == "ident" and t.text == "unsafe":
            if inside is None:
                errors.append(f"{path}:{t.line}: `unsafe` outside a registered module")
            elif i + 1 < len(toks) and toks[i + 1].text == "{":
                unsafe_depth.append(depth + 1)
        elif t.kind == "ident" and t.text in ("allow", "expect", "warn") and i + 1 < len(toks) and toks[i + 1].text == "(":
            # An attribute lowering a policy lint.
            j, names, d = i + 1, [], 0
            while j < len(toks):
                d += {"(": 1, ")": -1}.get(toks[j].text, 0)
                if toks[j].kind == "ident":
                    names.append(toks[j].text)
                j += 1
                if d == 0:
                    break
            if set(names) & POLICY_LINT_NAMES:
                # Allowed on the registered module itself or inside it.
                target = next_module(j + 1)
                inner = current() + ("::" if current() and target else "") + (target or "")
                if inside is None and (target is None or module_for(inner) is None):
                    errors.append(f"{path}:{t.line}: a policy lint is lowered outside a registered module")
            i = j
            continue
        elif (
            unsafe_depth
            and inside is not None
            and t.kind == "ident"
            and i + 1 < len(toks)
            and toks[i + 1].text == "("
            and (i == 0 or toks[i - 1].text not in (".",))
        ):
            # A path-qualified call (`libc::close(`) is foreign even when the
            # file defines a function of the same name; only `self::` and
            # `Self::` reach the file's own functions.
            qualified = i >= 2 and toks[i - 1].text == ":" and toks[i - 2].text == ":"
            local = own if not qualified or (i >= 3 and toks[i - 3].text in ("self", "Self")) else set()
            if t.text not in inside.operations and t.text not in local | SAFE_CALLS | {"Some", "Ok", "Err", "Self"}:
                errors.append(f"{path}:{t.line}: `{t.text}` is not an operation of {inside.entry}")
            elif t.text == "syscall":
                # The first argument's last path segment is the syscall.
                j, first = i + 2, None
                while j < len(toks) and toks[j].text not in (",", ")"):
                    if toks[j].kind == "ident":
                        first = toks[j].text
                    j += 1
                if first not in inside.syscalls:
                    errors.append(f"{path}:{t.line}: syscall `{first}` is not one of {inside.entry}'s syscalls")
        i += 1
    return errors


def check_sources(root: Path, files: list[str], all_manifests: dict[str, dict], register: Register) -> tuple[list[str], int]:
    macro_dirs = {
        str(PurePosixPath(m).parent) + "/" for m, d in all_manifests.items() if "package" in d and is_macro_crate(d)
    }
    errors, count = [], 0
    for f in files:
        if not f.endswith(".rs") or excluded(f):
            continue
        count += 1
        text = (root / f).read_text(encoding="utf-8", errors="replace")
        errors += scan_source(f, text, register, scan_strings=any(f.startswith(d) for d in macro_dirs))
    return errors, count


def check_patches(root: Path, files: list[str], register: Register) -> list[str]:
    errors = []
    allowed = {p for e in register.entries if e["status"] in ALLOWING for p in e.get("patches", [])}
    for f in files:
        if not (f.startswith("apps/desktop-web/patches/") and f.endswith(".patch")) or f in allowed:
            continue
        for n, line in enumerate((root / f).read_text(errors="replace").splitlines(), 1):
            if line.startswith("+") and not line.startswith("+++"):
                if any(t.kind == "ident" and t.text == "unsafe" for t in tokens(line[1:])):
                    errors.append(f"{f}:{n}: the patch adds `unsafe`")
    return errors


LOWERING = re.compile(r"(^|\s|\")(-A\s*\S|--cap-lints|-W\s*unsafe|-Aunsafe)")


def check_config(root: Path, files: list[str]) -> list[str]:
    errors = []
    for f in files:
        name = PurePosixPath(f)
        is_cargo_config = name.parent.name == ".cargo" and name.name in ("config", "config.toml")
        is_workflow = f.startswith(".github/workflows/") and f.endswith((".yml", ".yaml"))
        if not (is_cargo_config or is_workflow):
            continue
        for n, line in enumerate((root / f).read_text(errors="replace").splitlines(), 1):
            if is_workflow and "RUSTFLAGS" not in line and "rustflags" not in line:
                continue
            if LOWERING.search(line):
                errors.append(f"{f}:{n}: lowers lints ({line.strip()})")
    return errors


def dependencies(data: dict) -> dict:
    deps = dict(data.get("dependencies", {}))
    for target in data.get("target", {}).values():
        deps.update(target.get("dependencies", {}))
    return deps


def check_register(
    root: Path, all_manifests: dict[str, dict], register: Register, files: list[str] | None = None
) -> list[str]:
    errors = []
    page = (root / REGISTER_PAGE).read_text() if (root / REGISTER_PAGE).exists() else ""
    names = {
        str(PurePosixPath(m).parent): d["package"]["name"] for m, d in all_manifests.items() if "package" in d
    }
    for e in register.entries:
        if e["id"] not in page:
            errors.append(f"{REGISTER}: {e['id']} is not on the register page {REGISTER_PAGE}")
        if e["status"] == "approved":
            for spec in e.get("modules", []):
                if not (root / spec.partition("#")[0]).exists():
                    errors.append(f"{REGISTER}: {e['id']}: {spec.partition('#')[0]} does not exist")
        crate = e.get("crate")
        # An entry approved in principle blocks dependants only once its code
        # is in the crate: a crate can hold an approved entry's modules next
        # to another entry that is not implemented yet.
        landed = any((root / spec.partition("#")[0]).exists() for spec in e.get("modules", []))
        # `dependants`: the only crates that may depend on the entry's crate,
        # whatever its status; for an entry approved in principle, the owner
        # approved its implementation including those dependants.
        allowed = set(e.get("dependants", []))
        if crate in names:
            for m, d in all_manifests.items():
                dependant = str(PurePosixPath(m).parent)
                if names[crate] not in dependencies(d) or dependant == crate:
                    continue
                if "dependants" in e and dependant not in allowed:
                    errors.append(f"{m}: depends on {names[crate]}, which exception {e['id']} allows only for {sorted(allowed)}")
                elif e["status"] == "approved-in-principle" and landed and dependant not in allowed:
                    errors.append(f"{m}: depends on {names[crate]}, whose exception {e['id']} is not approved yet")
        # `api` and `callers`: the entry's safe functions may be named only in
        # the listed files (outside the crate itself).
        api = set(e.get("api", []))
        if api and files is not None:
            callers = set(e.get("callers", []))
            for f in files:
                if not f.endswith(".rs") or excluded(f) or (crate and f.startswith(crate + "/")) or f in callers:
                    continue
                path = root / f
                if not path.exists():
                    continue
                named = {t.text for t in tokens(path.read_text()) if t.kind == "ident" and t.text in api}
                for name in sorted(named):
                    errors.append(f"{f}: calls {name} (exception {e['id']} allows it only in {sorted(callers)})")
        feature = e.get("suspend_feature")
        if e["status"] == "suspended" and feature and crate in names:
            for m, d in all_manifests.items():
                spec = dependencies(d).get(names[crate])
                if isinstance(spec, dict) and feature in spec.get("features", []):
                    errors.append(f"{m}: enables {feature}, which suspends exception {e['id']}")
            own = all_manifests.get(f"{crate}/Cargo.toml", {}).get("features", {}).get("default", [])
            if feature in own:
                errors.append(f"{crate}/Cargo.toml: {feature} is a default feature")
    return errors


def check(root: Path, files: list[str]) -> list[str]:
    register, errors = load_register(root)
    all_manifests = manifests(root, files)
    lint_errors, crates = check_lints(root, all_manifests, register)
    errors += lint_errors
    source_errors, count = check_sources(root, files, all_manifests, register)
    errors += source_errors
    errors += check_patches(root, files, register)
    errors += check_config(root, files)
    errors += check_register(root, all_manifests, register, files)
    if not crates:
        errors.append("no first-party crates found: the check would pass vacuously")
    if count == 0:
        errors.append("no Rust sources found: the check would pass vacuously")
    return errors


def tracked_files(root: Path) -> list[str]:
    out = subprocess.run(["git", "ls-files"], cwd=root, check=True, capture_output=True, text=True).stdout
    return [f for f in out.splitlines() if f and (root / f).is_file()]


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args(argv)
    files = tracked_files(args.root)
    errors = check(args.root, files)
    for error in errors:
        print(error)
    if errors:
        print(f"{len(errors)} unsafe policy violation(s); see ADR 0064", file=sys.stderr)
        return 1
    crates = sum(1 for f in files if f.endswith("Cargo.toml") and not excluded(f))
    print(f"unsafe boundary check passed ({crates} manifests)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
