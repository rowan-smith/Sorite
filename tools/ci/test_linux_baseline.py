"""What a Linux program asks of its system (tools/packaging/linux)."""
import importlib.util
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("linux_baseline", ROOT / "tools/packaging/linux/baseline.py")
baseline = importlib.util.module_from_spec(spec)
spec.loader.exec_module(baseline)

DYNAMIC = """
 0x0000000000000001 (NEEDED)             Shared library: [libgcc_s.so.1]
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [ld-linux-x86-64.so.2]
"""
SYMBOLS = """
    12: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND read@GLIBC_2.2.5 (2)
    13: 0000000000000000     0 FUNC    WEAK   DEFAULT  UND pidfd_spawnp@GLIBC_2.39 (9)
    14: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND hypot@GLIBC_2.35 (7)
    15: 0000000000000000     0 FUNC    GLOBAL DEFAULT  UND _Unwind_Resume@GCC_3.0 (4)
    16: 0000000000001000     0 FUNC    GLOBAL DEFAULT   12 own_function
"""
NOTES = "    OS: Linux, ABI: 3.2.0\n"


class Baseline(unittest.TestCase):
    def test_the_newest_version_and_its_reason_are_found(self):
        got = baseline.needs(DYNAMIC, SYMBOLS, NOTES)
        # Compared as numbers: 2.39 is newer than 2.5.
        self.assertEqual((got["glibc"], got["because_of"], got["kernel_note"]), ("2.39", ["pidfd_spawnp"], "3.2.0"))
        self.assertEqual(got["libraries"], ["ld-linux-x86-64.so.2", "libc.so.6", "libgcc_s.so.1"])

    def test_a_newer_glibc_and_an_unexpected_library_are_refused(self):
        got = baseline.needs(DYNAMIC, SYMBOLS, NOTES)
        self.assertEqual(len(baseline.problems("sorite", got, "2.34")), 1)
        self.assertEqual(baseline.problems("sorite", got, "2.39"), [])
        web = got | {"glibc": "2.34", "libraries": ["libwebkit2gtk-4.1.so.0"]}
        self.assertEqual(baseline.problems("sorite-preview-host", web, "2.34"), [])
        self.assertIn("not every system", baseline.problems("sorite", web, "2.34")[0])


if __name__ == "__main__":
    unittest.main()
