"""Tests for tools/docs/matrix_evidence.py: python3 tools/docs/test_matrix_evidence.py"""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import matrix_evidence as m  # noqa: E402

STAMP = "2026-12-26T08:10:45.5996465Z "


class Results(unittest.TestCase):
    def test_a_name_is_read_without_its_modules_and_an_ignored_test_did_not_run(self):
        log = (
            f"{STAMP}test a::b::passes ... ok\n"
            "test fails ... FAILED\n"
            "test later ... ignored, needs a tool\n"
        )
        self.assertEqual(m.results(log), {"passes": "ok", "fails": "FAILED"})

    def test_a_result_after_other_output_belongs_to_its_test(self):
        log = (
            f"{STAMP}test builds ... The template was created.\n"
            f"{STAMP}  Restored\n"
            f"{STAMP}ok\n"
            f"{STAMP}test other ... running\n"
            f"{STAMP}test third ... ok\n"
            f"{STAMP}ok\n"
        )
        self.assertEqual(m.results(log), {"builds": "ok", "third": "ok"})

    def test_a_failure_in_any_log_of_a_system_counts(self):
        seen = m.merge([("linux", "test x ... FAILED"), ("linux", "test x ... ok")])
        self.assertEqual(seen["linux"], {"x": "FAILED"})
        self.assertEqual(seen["macos"], {})


class Cells(unittest.TestCase):
    def cell(self, *platforms):
        return {
            "evidence": ["test:a.rs::one", "test:b.rs::two", "doc:x.md#y"],
            "platforms": list(platforms),
        }

    def test_a_claim_needs_a_pass_on_that_system(self):
        seen = m.merge([("linux", "test one ... ok\ntest two ... ok")])
        got = m.look(self.cell("Linux x86_64 (CI runner)", "macOS arm64 (CI runner)"), seen)
        self.assertEqual(got["unsupported_claims"], ["macos"])
        self.assertEqual(got["unclaimed"], [])

    def test_a_development_machine_is_no_ci_claim(self):
        seen = m.merge([("linux", "test one ... ok")])
        got = m.look(self.cell("Linux x86_64 (development VM)"), seen)
        self.assertEqual(got["unsupported_claims"], [])
        self.assertEqual(got["never"], ["two"])
        # One of two is not all of it.
        self.assertEqual(got["unclaimed"], [])


if __name__ == "__main__":
    unittest.main()
