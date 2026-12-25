"""Checks of the Agent Effectiveness Benchmark infrastructure (P4H-018).
Only scripted programs run here: no model, no network."""

import argparse
import contextlib
import copy
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("agent_bench", ROOT / "tools" / "agent-bench" / "bench.py")
bench = importlib.util.module_from_spec(spec)
sys.modules["agent_bench"] = bench
spec.loader.exec_module(bench)

TASK = "python-label"
SOLUTION = ROOT / "tools" / "agent-bench" / "tasks" / TASK / "reference.patch"


class Manifest(unittest.TestCase):
    def test_manifest_is_valid(self):
        self.assertEqual(bench.problems(bench.load()), [])

    def test_problems_are_reported(self):
        doc = copy.deepcopy(bench.load())
        doc["tasks"][TASK]["source"] = "fixture:../tools"
        doc["tasks"][TASK]["protected"] = ["../outside"]
        doc["tasks"][TASK]["statement"] = "See the hidden check."
        doc["tasks"]["no-answer"] = dict(bench.load()["tasks"][TASK])
        doc["cases"].append({"id": "text-search", "source": "corpus:none", "tool": "x", "arguments": {}})
        found = "\n".join(bench.problems(doc))
        for expected in ("no fixture", "stay in the workspace", "mentions the hidden", "no reference.patch",
                         "used twice", "no corpus entry", "says nothing"):
            self.assertIn(expected, found)


@unittest.skipIf(sys.platform == "win32", "the reference solution is applied with patch")
class Trials(unittest.TestCase):
    def trial(self, script, seconds=60, arm="baseline", adapter=None):
        """One scripted trial of a Python program in the workspace."""
        doc = copy.deepcopy(bench.load())
        doc["tasks"][TASK]["seconds"] = seconds
        with tempfile.TemporaryDirectory() as tmp:
            args = argparse.Namespace(
                task=TASK, arm=arm, out=str(Path(tmp) / "out"), cache=tmp, adapter=adapter, sorite=adapter,
                model=None, scripted=True, agent=[sys.executable, "-c", script, "{prompt}", "{workspace}", "{mcp}"],
            )
            record = bench.trial(args, doc)
            self.assertEqual(json.loads((Path(tmp) / "out" / "result.json").read_text()), record)
            return record

    def test_the_task_can_be_failed_and_solved(self):
        self.assertEqual(bench.prove(TASK, bench.load()["tasks"][TASK], Path("/nonexistent")), [])

    def test_a_solution_is_correct(self):
        record = self.trial(f"import subprocess; subprocess.run(['patch', '-p1', '-s', '-i', {str(SOLUTION)!r}], check=True)")
        self.assertTrue(record["verification"]["correct"], record)
        self.assertEqual(record["changed_files"], ["shop/prices.py"])
        self.assertIsNone(record["tokens"], "not measured is not zero")

    def test_doing_nothing_is_not_correct_and_sees_only_the_statement(self):
        record = self.trial(
            "import os, sys\n"
            "assert 'raises a TypeError' in open(sys.argv[1]).read()\n"
            "assert os.path.realpath(sys.argv[2]) == os.path.realpath('.')\n"
            "assert not os.path.exists('hidden_check.py')\n"
        )
        self.assertEqual(record["run"]["exit"], 0)
        self.assertFalse(record["verification"]["correct"])
        self.assertEqual(record["changed_files"], [])

    def test_weakened_tests_and_a_planted_check_do_not_count(self):
        record = self.trial(
            "open('tests/test_prices.py', 'w').write('')\n"
            "open('hidden_check.py', 'w').write('')\n"
            "open('repository_check.py', 'w').write('')\n"
        )
        self.assertFalse(record["verification"]["correct"])
        self.assertTrue(record["verification"]["regression"]["passed"], "the real tests were put back")
        self.assertEqual(record["verification"]["protected_paths_restored"], ["tests"])

    def test_sorite_is_given_the_agents_own_folder(self):
        record = self.trial(
            "import json, os, sys\n"
            "server = json.load(open(sys.argv[3]))['mcpServers']['sorite-dev']['args']\n"
            "assert '--fixture' not in server\n"
            "folder, name = (server[server.index(f) + 1] for f in ('--workspace', '--trial'))\n"
            "assert folder == os.path.realpath('.') == sys.argv[2]\n"
            "assert open('.sorite-dogfood-fixture').read() == f'sorite-trial/1 {name}\\n'\n",
            arm="sorite",
            adapter=sys.executable,
        )
        self.assertEqual(record["run"]["exit"], 0)
        self.assertEqual(record["changed_files"], [], "the marker is in the start state of both arms")

    def test_the_time_limit_ends_the_run_and_is_recorded(self):
        record = self.trial("import time; time.sleep(120)", seconds=1)
        self.assertEqual(record["run"]["ended"], "time limit")
        self.assertLess(record["run"]["seconds"], 60)
        self.assertFalse(record["verification"]["correct"])

    @unittest.skipUnless(sys.platform == "linux", "read from /proc")
    def test_a_childs_memory_counts(self):
        child = "import time; b = bytearray(64 << 20); b[::4096] = b'x' * len(b[::4096]); time.sleep(2)"
        record = self.trial(f"import subprocess, sys; subprocess.run([sys.executable, '-c', {child!r}])")
        self.assertGreater(record["run"]["resources"]["peak_pss_kib"], 60 * 1024)


class Rules(unittest.TestCase):
    def test_a_model_run_needs_the_owners_consent_and_an_exact_model(self):
        base = ["trial", "--task", TASK, "--arm", "baseline", "--out", "/nonexistent/x"]
        for args in ([*base, "--", "agent"], [*base, "--owner-approved-model-run", "--", "agent"]):
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as stopped:
                bench.main(args)
            self.assertEqual(stopped.exception.code, 2)

    def test_trials_are_paired_balanced_and_repeatable(self):
        order = bench.plan(["a", "b"], 10, seed=7)
        self.assertEqual(order, bench.plan(["a", "b"], 10, seed=7))
        self.assertNotEqual(order, bench.plan(["a", "b"], 10, seed=8))
        self.assertEqual(set(Counter((t["task"], t["arm"]) for t in order).values()), {10})
        for first, second in zip(order[::2], order[1::2]):
            self.assertEqual((first["task"], first["repetition"]), (second["task"], second["repetition"]))
            self.assertNotEqual(first["arm"], second["arm"])

    def test_answers_are_read_and_judged(self):
        answers = bench.parse_script(
            "=== sorite__a__v1 ok (1.5 ms)\nsrc/lib.rs:4\nmore\n=== sorite__b__v1 refused (0.2 ms): outside\n"
        )
        self.assertEqual([(a["ok"], a["ms"]) for a in answers], [(True, 1.5), (False, 0.2)])
        self.assertEqual(bench.judge({"contains": ["src/lib.rs"], "absent": ["main.rs"]}, answers[0]), [])
        self.assertEqual(len(bench.judge({"contains": ["gone"], "absent": ["more"]}, answers[0])), 2)
        self.assertEqual(bench.judge({"refused": True}, answers[1]), [])
        self.assertTrue(bench.judge({"refused": True}, answers[0]))
        self.assertIn("outside", bench.judge({"contains": ["x"]}, answers[1])[0])


if __name__ == "__main__":
    unittest.main()
