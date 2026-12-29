"""P4H-012: what the size report counts, and for which package."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "perf"))
import size  # noqa: E402

MAP = """\
             VMA              LMA     Size Align Out     In      Symbol
          1000             1000       30     4 .rodata
          1000             1000       10     4         /t/deps/libregex-0123456789abcdef.rlib(regex.o):(.rodata.a)
          1010             1010       20     4         /t/deps/sorite-1.ide_core-2.ide_core.89ab-cgu.0.rcgu.o:(.rodata.b)
          1010             1010       20     1                 a_symbol_is_not_counted_again
          2000             2000        8     4 .text
          2000             2000        8     4         <internal>:(.text)
             0                0      100     1 .debug_line
             0                0      100     1         /t/deps/libregex-0123456789abcdef.rlib(regex.o):(.debug_line)
          3000             3000      100     1 .bss
          3000             3000      100     1         /t/deps/libregex-0123456789abcdef.rlib(regex.o):(.bss)
"""


class SizeTests(unittest.TestCase):
    def test_a_package_gets_what_is_loaded_from_the_file_and_once(self):
        found = {name: dict(parts) for name, parts in size.shares(MAP.splitlines()).items()}
        self.assertEqual(found, {"regex": {"constants": 0x10}, "ide_core": {"constants": 0x20},
                                 "(linker)": {"code": 8}})

    def test_other_files_are_refused(self):
        with self.assertRaises(ValueError):
            list(size.sections(b"MZ" + b"\0" * 100))


if __name__ == "__main__":
    unittest.main()
