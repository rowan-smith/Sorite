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
        found = {"000001c2a5f50000": (5588, 108), "000001c2a5c30000": (4, 2)}
        self.assertEqual(self.heap.heaps(text), found)
        # The debugger printed the table twice, and everything counted double.
        self.assertEqual(self.heap.heaps(text + text), found)
        self.assertEqual(self.heap.heaps("Access is denied"), {})

    def test_blocks_in_use_are_added_up_by_size(self):
        text = """
    _HEAP @ 1c2a5f50000
      HEAP_ENTRY Size Prev Flags            UserPtr UserSize - state
        000001c2a5f50740 0005 0000  [00]   000001c2a5f50750    00040 - (busy)
        000001c2a5f50790 0005 0005  [00]   000001c2a5f507a0    00040 - (busy)
        000001c2a5f507e0 0005 0005  [00]   000001c2a5f507f0    00040 - (free)
      * 000001c2a5f51000 0101 0005  [00]   000001c2a5f51010    01000 - (busy)
          000001c2a5f51040 0003 0101  [00]   000001c2a5f51050    00020 - (busy)
          000001c2a5f51070 0003 0003  [00]   000001c2a5f51080    00020 - (free)
"""
        got = self.heap.sizes(text)
        self.assertEqual(got, {0x40: 2, 0x20: 1})
        groups = """
 heap @ 000001c2a5f50000
    size     #blocks     total     ( %) (percent of total busy bytes)
    40 1a - 680  (50.00)
    1000 2 - 2000  (12.34)
"""
        self.assertEqual(self.heap.sizes(text + groups), got, "every block is better than groups, and not both")
        self.assertEqual(self.heap.sizes(groups), {0x40: 26, 0x1000: 2})
        self.assertEqual(self.heap.sizes("Access is denied"), {})

    def test_the_sizes_that_became_more_come_first(self):
        self.assertEqual(self.heap.grown({64: 10, 4096: 5}, {64: 12, 4096: 4, 100: 3}), [(100, 3, 300), (64, 2, 128)])


class Window(unittest.TestCase):
    def test_sizes_and_times_of_macos(self):
        soak = load("soak")
        self.assertEqual([soak.mib(t) for t in ("512K", "85.2M", "1.5G")], [0.5, 85.2, 1536])
        self.assertEqual([soak.clock(t) for t in ("0:01.50", "2:03:04", "1-00:00:01")], [1.5, 7384, 86401])


if __name__ == "__main__":
    unittest.main()
