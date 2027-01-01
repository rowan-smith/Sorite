"""The check of documents that the WebView keeps (memory_cycles.py)."""
import importlib.util
import unittest
from pathlib import Path

PATH = Path(__file__).resolve().parents[2] / "apps/desktop-web/scripts/memory_cycles.py"
spec = importlib.util.spec_from_file_location("memory_cycles", PATH)
memory_cycles = importlib.util.module_from_spec(spec)
spec.loader.exec_module(memory_cycles)
judge = memory_cycles.judge


class Judge(unittest.TestCase):
    def test_kept_documents_fail_even_when_little_was_held_before(self):
        kept, _ = judge(60, 120, 31, 80)
        self.assertIn("keeps the closed documents", kept)

    def test_a_late_collection_warns_and_does_not_fail(self):
        kept, late = judge(157, 4, None, 80)
        self.assertEqual(kept, "")
        self.assertIn("not within 150 s", late)
        self.assertIn("after 64 s", judge(157, 4, 64, 80)[1])

    def test_an_ordinary_run_says_nothing(self):
        self.assertEqual(judge(20, 4, 30, 80), ("", ""))

    def test_without_figures_nothing_passes(self):
        self.assertTrue(judge(None, None, None, 80)[0])
        self.assertTrue(judge(20, None, 30, 80)[0])


if __name__ == "__main__":
    unittest.main()
