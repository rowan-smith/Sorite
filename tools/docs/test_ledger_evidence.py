"""Tests for tools/docs/ledger_evidence.py: python3 tools/docs/test_ledger_evidence.py"""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ledger_evidence as e  # noqa: E402

LEDGER = """
## One package {#one}
Shown by `it_does_what_it_says` and `it_does_what_it_says`, with `a_function`.
## Another
`a_long_name_with…`, `a_test_that_was_renamed`, `it_was_only_run_by_hand`
"""


class Ledger(unittest.TestCase):
    def test_words_are_read_per_section_and_once(self):
        self.assertEqual(
            e.cited(LEDGER),
            {
                "one": ["it_does_what_it_says"],
                "Another": [
                    "a_long_name_with…",
                    "a_test_that_was_renamed",
                    "it_was_only_run_by_hand",
                ],
            },
        )

    def test_a_test_function_is_found_behind_other_attributes(self):
        source = (
            '#[cfg(unix)]\n#[test]\n#[ignore = "a tool"]\nfn it_runs() {}\n'
            "#[test] // why\nfn commented() {}\nfn helper() {}\n"
        )
        self.assertEqual(e.RUST.findall(source), ["it_runs", "commented"])

    def test_nothing_counts_that_no_log_shows(self):
        tests = {"it_does_what_it_says", "a_long_name_with_an_end", "it_was_only_run_by_hand"}
        seen = {
            "linux": {"it_does_what_it_says": "ok", "a_long_name_with_an_end": "ok"},
            "macos": {},
            "windows": {"a_long_name_with_an_end": "FAILED"},
        }
        got = e.judge(e.cited(LEDGER)["Another"], tests, seen)
        self.assertEqual(got["tests"], 2)
        self.assertEqual(got["passed"], {"linux": 1, "macos": 0, "windows": 0})
        self.assertEqual(got["failed"], {"windows": ["a_long_name_with…"]})
        self.assertEqual(got["never"], ["it_was_only_run_by_hand"])
        self.assertEqual(got["unknown"], ["a_test_that_was_renamed"])


if __name__ == "__main__":
    unittest.main()
