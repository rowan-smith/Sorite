"""Tests of repeat.py."""

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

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

    def test_a_good_pass_shows_what_it_measured(self):
        script = "print('took 3 ms'); print('other')"
        code, said = run("--times", "2", "--show", "took", "--", sys.executable, "-c", script)
        self.assertEqual(code, 0)
        self.assertIn("pass 2: took 3 ms\n", said)
        self.assertNotIn("other", said.splitlines()[0])

    def test_the_time_ends_it_after_a_whole_pass(self):
        code, said = run("--times", "50", "--minutes", "0", "--", sys.executable, "-c", "")
        self.assertEqual(code, 0)
        self.assertIn("0 of 1 failed", said)

    def test_a_pass_that_does_not_end_is_ended_and_says_what_ran(self):
        script = "import time; print('waits', flush=True); time.sleep(600)"
        code, said = run("--times", "2", "--pass-minutes", "0.02", "--", sys.executable, "-c", script)
        self.assertEqual(code, 1)
        self.assertIn("2 of 2 failed", said)
        self.assertIn("pass 1: not ended", said)
        self.assertIn("waits\n", said)
        self.assertIn("time.sleep(600)", said.split("running then")[1])

    def test_a_program_left_behind_fails_the_pass(self):
        child = "import time; time.sleep(601)"
        script = f"import subprocess, sys; subprocess.Popen([sys.executable, '-c', {child!r}]); print('done')"
        with mock.patch.object(repeat, "LEFT_OVER", 0.5):
            code, said = run("--times", "1", "--", sys.executable, "-c", script)
        self.assertEqual(code, 1)
        self.assertIn("a program it started still holds its output", said)
        self.assertIn("time.sleep(601)", said.split("running then")[1])


if __name__ == "__main__":
    unittest.main()
