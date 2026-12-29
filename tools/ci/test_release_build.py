"""P4H-012: a program without names still gives a readable stack trace, and
its build does not depend on the folder it is made in."""
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
import release_build  # noqa: E402

LINUX = "x86_64-unknown-linux-gnu"
PROGRAM = """
mod crash {
    #[inline(never)]
    pub fn trace_point() -> usize { std::hint::black_box(0) }
CALLS}
#[inline(never)]
fn inner(at: usize) -> u8 { [1u8, 2][std::hint::black_box(at)] }
#[inline(never)]
fn outer() -> u8 { inner(7).wrapping_add(1) }
fn main() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        crash::trace_point();
        eprintln!("Trace point {:#x}", crash::trace_point as fn() -> usize as usize);
        eprintln!("Calls:{}", crash::calls(&format!("{:#}", std::backtrace::Backtrace::force_capture())));
    }));
    println!("{}", outer());
}
"""
# The application's own way of finding the addresses.
SOURCE = (Path(__file__).resolve().parents[2] / "apps/desktop/src/crash.rs").read_text(encoding="utf-8")
PROGRAM = PROGRAM.replace("CALLS", "pub " + SOURCE[SOURCE.index("fn calls("):].split("\n}\n")[0] + "\n}\n")


def line_of(text: str) -> int:
    return 1 + PROGRAM[:PROGRAM.index(text)].count("\n")


@unittest.skipUnless(sys.platform == "linux" and shutil.which("rustc") and shutil.which("objcopy"),
                     "needs Linux, rustc and objcopy")
class TraceTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = Path(self.tmp.name)
        (self.dir / "main.rs").write_text(PROGRAM, encoding="utf-8")
        self.program = self.dir / "program"
        subprocess.run(["rustc", "--edition=2021", "-O", "-Cdebuginfo=line-tables-only", "-Cstrip=none",
                        "-o", self.program, "main.rs"], cwd=self.dir, check=True)
        self.symbols = release_build.split(self.program, LINUX, self.dir / "symbols")

    def crash(self) -> str:
        env = {**os.environ, "RUST_BACKTRACE": "1"}
        done = subprocess.run([self.program], capture_output=True, text=True, env=env, cwd="/")
        self.assertEqual(done.returncode, 101)
        return done.stderr

    def test_a_trace_of_addresses_becomes_functions_and_lines(self):
        trace = self.crash()
        self.assertNotIn("outer", trace)
        self.assertNotIn(b"outer", self.program.read_bytes())
        text = release_build.readable(trace, self.symbols)
        for function, line in (("inner", line_of("fn inner")), ("outer", line_of("fn outer")),
                               ("main", line_of("outer());"))):
            self.assertRegex(text, rf"\w+::{function}\S*\n\s+at \S*main\.rs:{line}\b")

    def test_the_symbol_file_beside_the_program_is_enough(self):
        shutil.copy2(self.symbols, self.dir)
        self.assertRegex(self.crash(), rf"outer\n\s+at \S*main\.rs:{line_of('fn outer')}\b")

    def test_symbols_of_something_else_and_a_trace_without_its_point_are_refused(self):
        with self.assertRaisesRegex(SystemExit, "Trace point"):
            release_build.readable("Calls: 0x55", self.symbols)
        other = Path(shutil.which("rustc")).resolve()
        with self.assertRaises((SystemExit, subprocess.CalledProcessError)):
            release_build.readable("Trace point 0x55\nCalls: 0x55", other)


class EnvironmentTests(unittest.TestCase):
    def test_no_folder_of_this_machine_is_left_without_a_neutral_name(self):
        env = release_build.build_env(LINUX, Path("/elsewhere/out"), {"RUSTFLAGS": "-Cforce-frame-pointers", "HOME": "/h"})
        flags = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
        self.assertEqual(flags[0], "-Cforce-frame-pointers")
        self.assertIn(f"--remap-path-prefix={release_build.REPO}=/sorite", flags)
        self.assertIn("--remap-path-prefix=/elsewhere/out=/target", flags)
        self.assertIn("-ffile-prefix-map=/elsewhere/out=/target", env["CFLAGS"])
        self.assertNotIn("RUSTFLAGS", env)
        self.assertTrue(env["SOURCE_DATE_EPOCH"].isdigit())

    def test_a_comparison_names_the_places_that_differ(self):
        one = bytearray(b"\0" * 9000)
        other = bytearray(one)
        other[10], other[30], other[8191], other[8192] = 1, 1, 1, 1
        self.assertEqual(release_build.differences(bytes(one), bytes(other)), [(10, 31), (8191, 8193)])
        self.assertEqual(release_build.differences(bytes(one), bytes(one)), [])


if __name__ == "__main__":
    unittest.main()
