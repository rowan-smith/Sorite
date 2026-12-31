"""What Microsoft's tools print, read by tools/perf/windows_heap.py, and what
the systems say to tools/perf/soak.py."""

import importlib.util
import unittest
from pathlib import Path

PERF = Path(__file__).resolve().parents[1] / "perf"


def load(name):
    spec = importlib.util.spec_from_file_location(name, PERF / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class Heap(unittest.TestCase):
    def setUp(self):
        self.heap = load("windows_heap")

    def test_the_heaps_are_added_up(self):
        text = """
  Heap     Flags   Reserv  Commit  Virt   Free  List   UCR  Virt  Lock  Fast
                    (k)     (k)    (k)     (k) length      blocks cont. heap
-------------------------------------------------------------------------------------
000001c2a5f50000 00000002    8176   5588   8176    108   157     4    0     37   LFH
000001c2a5c30000 00008000      64      4     64      2     1     1    0      0
-------------------------------------------------------------------------------------
"""
        self.assertEqual(self.heap.heaps(text), {"heaps": 2, "taken_kib": 5592, "free_kib": 110})
        self.assertIsNone(self.heap.heaps("Access is denied"))

    def test_a_listing_is_added_up_from_hexadecimal(self):
        text = "5320 bytes in 0x14 allocations (@ 0x00000428 + 0x00000018) by: BackTrace00053\n\tntdll!X\n"
        self.assertEqual(self.heap.in_use(text), {"in_use_kib": 20.8, "allocations": 20})
        self.assertIsNone(self.heap.in_use("nothing"))

    def test_what_became_more_comes_first_and_with_its_calls(self):
        text = """// Debug library initialized ...
+     100 (   300 -   200)      3 allocs\tBackTrace11
+       1 (     3 -     2)\tBackTrace11\tallocations

\tntdll!RtlAllocateHeap+1
\tsoak!small+2 (a.rs, 3)

-     900 (     0 -   900)      0 allocs\tBackTrace22
-       9 (     0 -     9)\tBackTrace22\tallocations

\tsoak!less+2

+    5320 (  5320 -     0)     20 allocs\tBackTrace33
+      20 (    20 -     0)\tBackTrace33\tallocations

\tsoak!large+2
"""
        got = self.heap.grown(text)
        self.assertEqual([(g["bytes"], g["blocks"], g["trace"]) for g in got], [(5320, 20, "BackTrace33"), (100, 1, "BackTrace11")])
        self.assertEqual(got[1]["calls"], ["ntdll!RtlAllocateHeap+1", "soak!small+2 (a.rs, 3)"])


class Window(unittest.TestCase):
    def test_sizes_and_times_of_macos(self):
        soak = load("soak")
        self.assertEqual([soak.mib(t) for t in ("512K", "85.2M", "1.5G")], [0.5, 85.2, 1536])
        self.assertEqual([soak.clock(t) for t in ("0:01.50", "2:03:04", "1-00:00:01")], [1.5, 7384, 86401])


if __name__ == "__main__":
    unittest.main()
