"""Tests of repeat.py."""

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path

import repeat


def run(*args: str) -> tuple[int, str]:
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = repeat.main(list(args))
    return code, out.getvalue()


class Repeat(unittest.TestCase):
    def test_every_pass_counts(self):
        with tempfile.TemporaryDirectory() as folder:
            seen = Path(folder) / "seen"
            script = (
                f"import pathlib, sys; p = pathlib.Path({str(seen)!r}); "
                "n = len(p.read_text()) if p.exists() else 0; p.write_text('x' * (n + 1)); "
                "print('pass', n); sys.exit(3 if n == 1 else 0)"
            )
            code, said = run("--times", "4", "--", sys.executable, "-c", script)
        self.assertEqual(code, 1)
        self.assertIn("1 of 4 failed (passes 2)", said)
        self.assertIn("pass 2: exit 3", said)
        self.assertIn("pass 1\n", said)
        self.assertNotIn("pass 0\n", said)

    def test_a_filter_that_matches_nothing_fails(self):
        code, said = run("--times", "1", "--expect", "1 passed", "--", sys.executable, "-c", "print('0 passed')")
        self.assertEqual(code, 1)
        self.assertIn("`1 passed` is not in its output", said)

    def test_the_time_ends_it_after_a_whole_pass(self):
        code, said = run("--times", "50", "--minutes", "0", "--", sys.executable, "-c", "")
        self.assertEqual(code, 0)
        self.assertIn("0 of 1 failed", said)


if __name__ == "__main__":
    unittest.main()
