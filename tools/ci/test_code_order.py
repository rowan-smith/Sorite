"""Tests of tools/packaging/code_order.py: the code that runs lies together."""

import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
import code_order

LINUX = platform.system() == "Linux" and platform.machine() == "x86_64"


class Names(unittest.TestCase):
    def test_the_list_is_sorted_readable_and_without_numbers_of_a_build(self):
        names = code_order.read(code_order.NAMES)
        self.assertGreater(len(names), 1000)
        self.assertEqual(names, sorted(set(names)))
        # They would be other ones after the next update of a dependency.
        self.assertFalse([n for n in names if n.startswith("_R") or code_order.NUMBERS.search(n)])

    @unittest.skipUnless(shutil.which("c++filt"), "needs c++filt")
    def test_a_name_is_the_same_whatever_the_crates_number_is(self):
        one, other = "_RNvCs1234_7mycrate3foo", "_RNvCskBfpTxNqCw9_7mycrate3foo.llvm.123456"
        self.assertEqual(code_order.readable([one, other, "calloc"]), ["mycrate::foo", "mycrate::foo", "calloc"])
        self.assertEqual(code_order.wanted([other, "calloc", "main"], ["mycrate::foo", "calloc"]), ["calloc", other])

    def test_arguments_in_a_file_are_read(self):
        with tempfile.TemporaryDirectory() as tmp:
            file = Path(tmp) / "args"
            file.write_text("-o\n/a\\ folder/sorite-0123456789abcdef\n")
            self.assertEqual(
                code_order.arguments(["-m64", f"@{file}"]), ["-m64", "-o", "/a folder/sorite-0123456789abcdef"]
            )


@unittest.skipUnless(LINUX and shutil.which("rustc") and shutil.which("cc"), "a real link on Linux x86_64")
class Link(unittest.TestCase):
    def build(self, folder: Path, output: str, names: Path) -> list[str]:
        """The order of the functions of a program in memory."""
        source = folder / "sorite.rs"
        body = "".join(
            f"#[inline(never)] pub fn part_{i}(x: u64) -> u64 {{ std::hint::black_box(x) * {i + 3} }}\n"
            for i in range(20)
        )
        calls = " + ".join(f"part_{i}(1)" for i in range(20))
        source.write_text(f'{body}fn main() {{ println!("{{}}", {calls}); }}\n')
        program = folder / output
        env = {**os.environ, "SORITE_CODE_ORDER": str(names)}
        cmd = ["rustc", "--edition=2024", "-Csymbol-mangling-version=v0", f"-Clinker={code_order.__file__}"]
        subprocess.run([*cmd, "-o", str(program), str(source)], check=True, env=env, cwd=code_order.NAMES.parent)
        self.assertEqual(subprocess.run([str(program)], capture_output=True, text=True).stdout, "250\n")
        found = code_order.functions([str(program)])
        plain = dict(zip(code_order.readable(list(found)), found))
        parts = [p for p in plain if re.search(r"::part_\d+$", p)]
        return sorted(parts, key=lambda p: found[plain[p]][0])

    def test_named_functions_come_first_in_sorite_and_nowhere_else(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            names = folder / "names"
            hot = ["sorite::part_13", "sorite::part_2", "sorite::part_7"]
            names.write_text("\n".join(["# a comment", *hot, "sorite::gone"]) + "\n")
            parts = self.build(folder, "sorite-0123456789abcdef", names)
            self.assertEqual(len(parts), 20)
            self.assertEqual(parts[:3], hot)
            self.assertNotEqual(self.build(folder, "build_script_build-0123456789abcdef", names)[:3], hot)

    def test_a_program_linked_without_it_is_noticed(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            source = folder / "a.c"
            # Two small functions with much between them.
            source.write_text(
                "int one(void) { return 1; }\n"
                '__asm__(".text\\n.skip 200000, 0x90\\n");\n'
                "int two(void) { return 2; }\nint main(void) { return one() + two() - 3; }\n"
            )
            program = folder / "a"
            subprocess.run(["cc", "-O0", "-o", str(program), str(source)], check=True)
            names = folder / "names"
            names.write_text("one\ntwo\n")
            with self.assertRaisesRegex(SystemExit, "not together"):
                code_order.check(program, names)


if __name__ == "__main__":
    unittest.main()
