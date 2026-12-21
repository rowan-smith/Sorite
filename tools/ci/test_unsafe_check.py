"""Tests for the unsafe boundary check: one seeded violation per rule."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

import unsafe_check

LINTS = """
[workspace.lints.rust]
unsafe_code = "forbid"
unsafe_op_in_unsafe_fn = "deny"

[workspace.lints.clippy]
undocumented_unsafe_blocks = "deny"
missing_safety_doc = "deny"
multiple_unsafe_ops_per_block = "deny"
unnecessary_safety_comment = "deny"
unnecessary_safety_doc = "deny"
"""

EXCEPTION_LINTS = LINTS.replace("workspace.lints", "lints").replace('"forbid"', '"deny"')

REGISTER = """
[[exception]]
id = "E-01"
status = "approved"
crate = "crates/private"
modules = ["crates/private/src/lib.rs#imp::sys"]
operations = ["GetAce", "LocalFree"]
approved = { date = "2026-12-11", source = "test" }

[[exception]]
id = "E-02"
status = "approved-in-principle"
crate = "crates/sys"
modules = ["crates/sys/src/lib.rs#"]
operations = ["ResumeThread"]
approved = { date = "2026-12-11", source = "test" }

[[exception]]
id = "E-03"
status = "candidate"
modules = ["crates/app/src/save.rs#"]
"""

PRIVATE = """
pub fn safe() {}

mod imp {
    /// # Safety
    #[allow(unsafe_code)] // E-01
    mod sys {
        pub fn call() {
            // SAFETY: test.
            unsafe { GetAce(0) };
        }
    }
}
"""


class Repo:
    """A throwaway repository: files by relative path."""

    def __init__(self) -> None:
        self.dir = tempfile.TemporaryDirectory()
        self.root = Path(self.dir.name)
        self.files: dict[str, str] = {}
        self.add("Cargo.toml", '[workspace]\nmembers = ["crates/*"]\n' + LINTS)
        self.add("unsafe-exceptions.toml", REGISTER)
        self.add("docs/docs/development/unsafe-exceptions.md", "E-01 E-02 E-03\n")
        self.crate("app", "pub fn run() {}\n")
        self.crate("private", PRIVATE, lints=EXCEPTION_LINTS)

    def add(self, path: str, text: str) -> None:
        self.files[path] = text
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)

    def crate(self, name: str, lib: str, lints: str = "\n[lints]\nworkspace = true\n", extra: str = "") -> None:
        self.add(f"crates/{name}/Cargo.toml", f'[package]\nname = "{name}"\n{extra}\n{lints}')
        self.add(f"crates/{name}/src/lib.rs", lib)

    def errors(self) -> list[str]:
        return unsafe_check.check(self.root, sorted(self.files))


class BoundaryCheck(unittest.TestCase):
    def setUp(self) -> None:
        self.fresh()

    def fresh(self) -> None:
        self.repo = Repo()
        self.addCleanup(self.repo.dir.cleanup)

    def assertOne(self, needle: str) -> None:
        errors = self.repo.errors()
        self.assertTrue(any(needle in e for e in errors), f"{needle!r} not in {errors}")

    def test_a_clean_repository_passes(self):
        self.assertEqual(self.repo.errors(), [])

    def test_unsafe_outside_a_registered_module_fails(self):
        for code in (
            "fn f() { unsafe { g() } }",
            "unsafe fn f() {}",
            "unsafe trait T {}",
            "unsafe impl Send for X {}",
            'unsafe extern "C" { fn g(); }',
            "#[unsafe(no_mangle)] fn f() {}",
        ):
            with self.subTest(code=code):
                self.repo.add("crates/app/src/lib.rs", code)
                self.assertOne("`unsafe` outside a registered module")

    def test_tests_examples_benches_and_build_scripts_are_scanned(self):
        for path in ("crates/app/tests/t.rs", "crates/app/examples/e.rs", "crates/app/benches/b.rs", "crates/app/build.rs"):
            with self.subTest(path=path):
                self.fresh()
                self.repo.add(path, "fn f() { unsafe {} }")
                self.assertOne(path)

    def test_comments_strings_and_lifetimes_are_not_code(self):
        self.repo.add(
            "crates/app/src/lib.rs",
            "// unsafe { }\n/* unsafe /* nested */ unsafe */\n"
            'const S: &str = "unsafe {";\nconst R: &str = r#"unsafe"#;\n'
            "fn f<'a>(x: &'a str) -> char { 'u' }\n",
        )
        self.assertEqual(self.repo.errors(), [])

    def test_lowering_a_policy_lint_fails_outside_the_module(self):
        for attr in (
            "#![allow(unsafe_code)]",
            "#[allow(clippy::undocumented_unsafe_blocks)] fn f() {}",
            "#[expect(unsafe_op_in_unsafe_fn)] fn f() {}",
        ):
            with self.subTest(attr=attr):
                self.repo.add("crates/app/src/lib.rs", attr)
                self.assertOne("lint is lowered")

    def test_the_registered_module_may_allow_and_use_unsafe(self):
        self.assertEqual(self.repo.errors(), [])
        # ...but not elsewhere in the same crate.
        self.repo.add("crates/private/src/lib.rs", PRIVATE + "\nfn g() { unsafe {} }\n")
        self.assertOne("crates/private/src/lib.rs:15")

    def test_calls_outside_the_operations_fail(self):
        self.repo.add("crates/private/src/lib.rs", PRIVATE.replace("GetAce(0)", "VirtualAlloc(0)"))
        self.assertOne("`VirtualAlloc` is not an operation of E-01")

    def test_lowercase_foreign_calls_are_checked_too(self):
        self.repo.add("crates/private/src/lib.rs", PRIVATE.replace("GetAce(0)", "libc::close_range_evil(0)"))
        self.assertOne("`close_range_evil` is not an operation of E-01")
        # Conversions and the file's own functions are not foreign calls.
        self.repo.add(
            "crates/private/src/lib.rs",
            PRIVATE.replace("GetAce(0)", "GetAce(u32::from(helper(0)))") + "\nfn helper(x: u8) -> u8 { x }\n",
        )
        self.assertEqual(self.repo.errors(), [])
        # A same-named local function does not hide a path-qualified foreign call.
        self.repo.add(
            "crates/private/src/lib.rs",
            PRIVATE.replace("GetAce(0)", "libc::close(0)") + "\nfn close(x: u8) -> u8 { x }\n",
        )
        self.assertOne("`close` is not an operation of E-01")
        self.repo.add(
            "crates/private/src/lib.rs",
            PRIVATE.replace("GetAce(0)", "self::close(0)") + "\nfn close(x: u8) -> u8 { x }\n",
        )
        self.assertEqual(self.repo.errors(), [])

    def test_a_raw_syscall_must_name_a_registered_syscall(self):
        register = REGISTER.replace('operations = ["GetAce", "LocalFree"]', 'operations = ["GetAce", "syscall"]\nsyscalls = ["SYS_close_range"]')
        self.repo.add("unsafe-exceptions.toml", register)
        self.repo.add("crates/private/src/lib.rs", PRIVATE.replace("GetAce(0)", "libc::syscall(libc::SYS_close_range, 3, 4, 5)"))
        self.assertEqual(self.repo.errors(), [])
        self.repo.add("crates/private/src/lib.rs", PRIVATE.replace("GetAce(0)", "libc::syscall(libc::SYS_ptrace, 0)"))
        self.assertOne("syscall `SYS_ptrace` is not one of E-01's syscalls")

    def test_crate_lints_must_resolve_to_the_policy(self):
        self.repo.crate("loose", "", lints="")
        self.assertOne("crates/loose/Cargo.toml: lint rust::unsafe_code")
        self.fresh()
        self.repo.crate("weak", "", lints=LINTS.replace("workspace.lints", "lints").replace('"forbid"', '"deny"'))
        self.assertOne("crates/weak/Cargo.toml: lint rust::unsafe_code is 'deny'")
        self.fresh()
        self.repo.crate("private", PRIVATE, lints=LINTS.replace("workspace.lints", "lints"))
        self.assertOne("crates/private/Cargo.toml: lint rust::unsafe_code is 'forbid', the policy needs 'deny'")

    def test_every_workspace_is_checked(self):
        self.repo.add("tools/other/Cargo.toml", '[workspace]\n[package]\nname = "other"\n')
        self.repo.add("tools/other/src/main.rs", "fn main() {}")
        self.assertOne("tools/other/Cargo.toml: lint rust::unsafe_code is 'allow'")

    def test_fixtures_and_vendored_code_are_skipped(self):
        self.repo.add("crates/app/tests/fixtures/x/src/lib.rs", "unsafe fn f() {}")
        self.repo.add("crates/app/tests/fixtures/x/Cargo.toml", '[package]\nname = "x"\n')
        self.repo.add("apps/desktop-web/vendor/wry/src/lib.rs", "unsafe fn f() {}")
        self.assertEqual(self.repo.errors(), [])

    def test_macro_crates_are_scanned_inside_strings(self):
        self.repo.crate(
            "macros",
            'pub fn expand() -> String { "unsafe { read() }".into() }\n',
            extra="[lib]\nproc-macro = true\n",
        )
        self.assertOne("`unsafe` in a macro crate's generated code")

    def test_patches_may_not_add_unsafe(self):
        self.repo.add("apps/desktop-web/patches/wry.patch", "--- a\n+++ b\n-safe()\n+unsafe { raw() }\n")
        self.assertOne("wry.patch:4: the patch adds `unsafe`")

    def test_config_that_lowers_lints_fails(self):
        self.repo.add(".cargo/config.toml", '[build]\nrustflags = ["--cap-lints", "warn"]\n')
        self.assertOne(".cargo/config.toml:2")
        self.fresh()
        self.repo.add(".github/workflows/ci.yml", "env:\n  RUSTFLAGS: -A unsafe_code\n")
        self.assertOne("ci.yml:2")
        self.fresh()
        self.repo.add(".github/workflows/ci.yml", "env:\n  RUSTFLAGS: -D warnings\n")
        self.assertEqual(self.repo.errors(), [])

    def test_candidate_entries_allow_nothing(self):
        self.repo.add("crates/app/src/save.rs", "fn f() { unsafe {} }")
        self.assertOne("crates/app/src/save.rs:1")

    def test_approved_in_principle_crates_may_not_be_depended_on(self):
        self.repo.crate("sys", "", lints=EXCEPTION_LINTS)
        self.assertEqual(self.repo.errors(), [])
        self.repo.crate("app", "", extra='[dependencies]\nsys = { path = "../sys" }\n')
        self.assertOne("depends on sys, whose exception E-02 is not approved yet")

    def test_listed_dependants_may_depend_on_an_entry_approved_in_principle(self):
        self.repo.add(
            "unsafe-exceptions.toml",
            REGISTER.replace('operations = ["ResumeThread"]', 'operations = ["ResumeThread"]\ndependants = ["crates/app"]'),
        )
        self.repo.crate("sys", "", lints=EXCEPTION_LINTS)
        self.repo.crate("app", "", extra='[dependencies]\nsys = { path = "../sys" }\n')
        self.assertEqual(self.repo.errors(), [])
        self.repo.crate("other", "", extra='[dependencies]\nsys = { path = "../sys" }\n')
        self.assertOne("which exception E-02 allows only for ['crates/app']")

    def test_an_entry_s_functions_may_be_called_only_from_its_callers(self):
        self.repo.add(
            "unsafe-exceptions.toml",
            REGISTER.replace(
                'operations = ["ResumeThread"]',
                'operations = ["ResumeThread"]\ndependants = ["crates/app"]\napi = ["sanitise"]\n'
                'callers = ["crates/app/src/supervisor.rs"]',
            ),
        )
        self.repo.crate("sys", "", lints=EXCEPTION_LINTS)
        self.repo.crate("app", "", extra='[dependencies]\nsys = { path = "../sys" }\n')
        self.repo.add("crates/app/src/supervisor.rs", "fn main() { sys::sanitise(); }")
        # A mention in a comment or a string is not a call.
        self.repo.add("crates/app/src/other.rs", '// sanitise\nfn f() { let _ = "sanitise"; }')
        self.assertEqual(self.repo.errors(), [])
        self.repo.add("crates/app/src/other.rs", "fn f() { sys::sanitise(); }")
        self.assertOne("crates/app/src/other.rs: calls sanitise")

    def test_an_entry_without_code_does_not_block_its_crate(self):
        # E-02 is approved in principle but its module is not written: the
        # crate may be depended on for an approved entry's code.
        self.repo.add(
            "unsafe-exceptions.toml",
            REGISTER.replace("crates/sys/src/lib.rs#", "crates/sys/src/windows/job.rs#"),
        )
        self.repo.crate("sys", "", lints=EXCEPTION_LINTS)
        self.repo.crate("app", "", extra='[dependencies]\nsys = { path = "../sys" }\n')
        self.assertEqual(self.repo.errors(), [])
        self.repo.add("crates/sys/src/windows/job.rs", "")
        self.assertOne("depends on sys, whose exception E-02 is not approved yet")

    def test_registered_files_must_exist_and_entries_be_on_the_page(self):
        self.repo.add(
            "unsafe-exceptions.toml",
            REGISTER.replace("crates/private/src/lib.rs#imp::sys", "crates/private/src/gone.rs#"),
        )
        self.assertOne("crates/private/src/gone.rs does not exist")
        self.fresh()
        self.repo.add("docs/docs/development/unsafe-exceptions.md", "E-01\n")
        self.assertOne("E-02 is not on the register page")

    def test_suspended_entries_need_their_feature_off(self):
        self.repo.add(
            "unsafe-exceptions.toml",
            REGISTER.replace('status = "approved-in-principle"', 'status = "suspended"\nsuspend_feature = "fast"'),
        )
        self.repo.crate("sys", "", lints=EXCEPTION_LINTS)
        self.repo.crate("app", "", extra='[dependencies]\nsys = { path = "../sys", features = ["fast"] }\n')
        self.assertOne("enables fast, which suspends exception E-02")

    def test_an_empty_tree_fails_rather_than_passing(self):
        errors = unsafe_check.check(self.repo.root, ["unsafe-exceptions.toml"])
        self.assertIn("no first-party crates found: the check would pass vacuously", errors)
        self.assertIn("no Rust sources found: the check would pass vacuously", errors)


if __name__ == "__main__":
    unittest.main()
