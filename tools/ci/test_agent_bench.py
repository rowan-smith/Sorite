"""Checks of the Agent Effectiveness Benchmark infrastructure (P4H-018).
Only scripted programs run here: no model, no network."""

import argparse
import contextlib
import copy
import importlib.util
import io
import json
import os
import subprocess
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
IMAGE = os.environ.get("SORITE_BENCH_IMAGE")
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
    def trial(self, script, seconds=60, arm="baseline", adapter=None, python=sys.executable, **more):
        """One scripted trial of a Python program in the workspace."""
        doc = copy.deepcopy(bench.load())
        doc["tasks"][TASK]["seconds"] = seconds
        with tempfile.TemporaryDirectory() as tmp:
            options = dict(
                task=TASK, arm=arm, out=str(Path(tmp) / "out"), cache=tmp, adapter=adapter, sorite=adapter,
                model=None, scripted=True, client=None, repetition=1, start="cold", trust=False,
                container=None, network=None, pass_env=[], cpus=2, memory="1g",
                agent=[python, "-c", script, "{prompt}", "{workspace}", "{mcp}"],
            )
            args = argparse.Namespace(**options | more)
            record = bench.trial(args, doc)
            self.assertEqual(json.loads((Path(tmp) / "out" / "result.json").read_text()), record)
            return record

    def test_the_task_can_be_failed_and_solved(self):
        self.assertEqual(bench.prove(TASK, bench.load()["tasks"][TASK], Path("/nonexistent")), [])

    def test_a_solution_is_correct(self):
        record = self.trial(f"import subprocess; subprocess.run(['patch', '-p1', '-s', '-i', {str(SOLUTION)!r}], check=True)")
        self.assertTrue(record["verification"]["correct"], record)
        self.assertEqual(record["changed_files"], ["shop/prices.py"])
        self.assertIsNone(record["usage"], "not measured is not zero")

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

    def test_a_warm_start_lets_sorite_read_first_and_says_so(self):
        # A stand-in for the adapter: it leaves a mark in the folder for
        # caches, and answers the script it is given.
        adapter = (
            "#!/usr/bin/env python3\n"
            "import sys\n"
            "a = sys.argv\n"
            "assert a[-3:-1] == ['cli', 'script'] and '--trust' in a\n"
            "open(a[a.index('--caches') + 1] + '/mark', 'w').write('x')\n"
            "for line in open(a[-1]):\n"
            "    print(f'=== {line.removeprefix(\"settle \").split()[0]} ok (1.0 ms)\\nanswer')\n"
        )
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "adapter"
            path.write_text(adapter)
            path.chmod(0o755)
            agent = (
                "import json, os, sys\n"
                "server = json.load(open(sys.argv[3]))['mcpServers']['sorite-dev']['args']\n"
                "assert os.path.exists(server[server.index('--caches') + 1] + '/mark')\n"
            )
            record = self.trial(agent, arm="sorite", adapter=str(path), start="warm", trust=True)
        self.assertEqual(record["run"]["exit"], 0, record)
        self.assertEqual((record["sorite_start"], record["sorite_trusts_workspace"]), ("warm", True))
        self.assertEqual(set(record["sorite_warming"]["calls"].values()), {True})
        self.assertEqual(record["changed_files"], [])

    @unittest.skipUnless(IMAGE, "SORITE_BENCH_IMAGE names an image of container/Dockerfile")
    def test_a_container_holds_the_trial_and_nothing_else(self):
        secret = "SORITE_BENCH_TEST"
        os.environ[secret] = "handed over"
        self.addCleanup(os.environ.pop, secret)
        looks = (
            "import os, socket, subprocess, sys\n"
            "assert 'raises a TypeError' in open(sys.argv[1]).read()\n"
            "assert os.getcwd() == sys.argv[2] == '/trial/work' and os.getuid() != 0\n"
            "assert sorted(os.listdir('/trial')) == ['out', 'prompt.txt', 'supervise.py', 'work'], os.listdir('/trial')\n"
            "found = subprocess.run(['find', '/', '-name', 'reference.patch', '-o', '-name', 'hidden_check.py'],"
            " capture_output=True, text=True).stdout\n"
            "assert not found, found\n"
            f"assert os.environ[{secret!r}] == 'handed over'\n"
            "assert not [k for k in os.environ if 'TOKEN' in k or 'KEY' in k], os.environ\n"
            "try:\n    socket.create_connection(('1.1.1.1', 443), 3)\n    sys.exit('there is a network')\nexcept OSError:\n    pass\n"
            "try:\n    open('/etc/mark', 'w')\n    sys.exit('the system can be written')\nexcept OSError:\n    pass\n"
            "b = bytearray(64 << 20); b[::4096] = b'x' * len(b[::4096]); import time; time.sleep(1.5)\n"
            "path = 'shop/prices.py'; text = open(path).read(); open(path, 'a').write('# changed\\n')\n"
            "print('done')\n"
        )
        record = self.trial(looks, python="python3", container=IMAGE, pass_env=[secret])
        self.assertEqual(record["run"]["exit"], 0, record)
        self.assertEqual(record["changed_files"], ["shop/prices.py"])
        self.assertFalse(record["verification"]["correct"])
        self.assertGreater(record["run"]["resources"]["peak_pss_kib"], 60 * 1024)
        self.assertEqual(record["run"]["container"]["passed_variables"], [secret])
        self.assertNotIn("handed over", json.dumps(record["run"]))
        # A program that never ends goes with its container.
        record = self.trial("import time; time.sleep(600)", python="python3", container=IMAGE, seconds=2)
        self.assertEqual(record["run"]["ended"], "time limit")
        left = subprocess.run(["docker", "ps", "--all", "--quiet", "--filter", "name=bench-"], capture_output=True, text=True)
        self.assertEqual(left.stdout, "")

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


    def test_a_planted_link_cannot_redirect_the_check(self):
        with tempfile.TemporaryDirectory() as outside:
            kept = Path(outside) / "kept"
            kept.mkdir()
            (kept / "file").write_text("mine")
            record = self.trial(
                "import os, shutil\n"
                f"os.symlink({str(kept / 'file')!r}, 'hidden_check.py')\n"
                "shutil.rmtree('tests')\n"
                f"os.symlink({str(kept)!r}, 'tests')\n"
            )
            self.assertFalse(record["verification"]["correct"])
            self.assertTrue(record["verification"]["regression"]["passed"])
            self.assertEqual({p.name: p.read_text() for p in kept.iterdir()}, {"file": "mine"})

    def test_a_trial_can_run_elsewhere(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            self.assertEqual(bench.main(["prepare", "--task", TASK, "--out", str(out)]), 0)
            seen = {p.name for p in out.rglob("*")}
            self.assertFalse({"hidden_check.py", "repository_check.py", "reference.patch"} & seen)
            judge = ["judge", "--task", TASK, "--result", str(out / "work")]
            with contextlib.redirect_stdout(io.StringIO()) as text:
                self.assertEqual(bench.main(judge), 1)
            self.assertEqual(json.loads(text.getvalue())["changed_files"], [])
            subprocess.run(["patch", "-p1", "-s", "-i", str(SOLUTION)], cwd=out / "work", check=True)
            with contextlib.redirect_stdout(io.StringIO()) as text:
                self.assertEqual(bench.main(judge), 0)
            self.assertEqual(json.loads(text.getvalue())["changed_files"], ["shop/prices.py"])


CLAUDE = [
    {"type": "system", "subtype": "init", "claude_code_version": "2.1.358", "permissionMode": "acceptEdits",
     "tools": ["Bash", "mcp__sorite-dev__sorite__references__v1", "mcp__sorite-dev__sorite__outline__v1"],
     "mcp_servers": [{"name": "sorite-dev", "status": "connected"}]},
    {"type": "assistant", "message": {"id": "m1", "usage": {"input_tokens": 5, "output_tokens": 1}, "content": [
        {"type": "tool_use", "id": "t1", "name": "Bash", "input": {}}]}},
    # The same response again, with its second tool use.
    {"type": "assistant", "message": {"id": "m1", "usage": {"input_tokens": 5, "output_tokens": 1}, "content": [
        {"type": "tool_use", "id": "t1", "name": "Bash", "input": {}},
        {"type": "tool_use", "id": "t2", "name": "mcp__sorite-dev__sorite__references__v1", "input": {}}]}},
    {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "is_error": True, "content": "src\\a.rs"},
        {"type": "tool_result", "tool_use_id": "t2", "content": [{"type": "text", "text": "src/a.rs:1\nsrc/b.rs:2"}]}]}},
    {"type": "result", "subtype": "success", "num_turns": 2, "total_cost_usd": 0.25, "permission_denials": [],
     "usage": {"input_tokens": 1}, "modelUsage": {
        "big": {"inputTokens": 100, "outputTokens": 20, "cacheReadInputTokens": 3, "cacheCreationInputTokens": 4,
                "costUSD": 0.2, "costBasis": "list"},
        "small": {"inputTokens": 10, "outputTokens": 2, "cacheReadInputTokens": 0, "cacheCreationInputTokens": 0,
                  "costUSD": 0.05, "costBasis": "list"}}},
]


class Usage(unittest.TestCase):
    def read(self, messages):
        return bench.usage.claude_code(["noise", "{broken", *map(json.dumps, messages)])

    def test_the_clients_totals_are_taken_once(self):
        got = self.read(CLAUDE)
        self.assertEqual(got["tokens"], {"input": 110, "cache_write": 4, "cache_read": 3, "output": 22})
        self.assertEqual((got["cost_usd"], got["cost_basis"], got["models"]), (0.25, ["list"], ["big", "small"]))
        self.assertEqual(got["tool_calls"], {"Bash": 1, "mcp__sorite-dev__sorite__references__v1": 1})
        self.assertEqual((got["tool_calls_failed"], got["tool_calls_denied"]), (1, 0))
        self.assertEqual(got["tool_answer_bytes"], {"Bash": 8, "mcp__sorite-dev__sorite__references__v1": 21})
        answers = list(bench.usage.claude_code_answers(map(json.dumps, CLAUDE)))
        self.assertEqual(
            bench.usage.first_named(answers, ["src/a.rs", "src/b.rs", "new.rs"]),
            {"src/a.rs": "Bash", "src/b.rs": "mcp__sorite-dev__sorite__references__v1", "new.rs": None},
        )
        self.assertEqual((len(got["sorite_offered"]), len(got["sorite_used"])), (2, 1))
        self.assertEqual(got["servers"], {"sorite-dev": "connected"})

    def test_what_was_not_reported_is_unknown(self):
        # Ended at the time limit: calls were seen, totals were not.
        got = self.read(CLAUDE[:-1])
        self.assertEqual((got["tokens"], got["cost_usd"], got["ended"]), (None, None, None))
        self.assertEqual(sum(got["tool_calls"].values()), 2)
        # A crash reports zeros after the totals: the totals stand.
        crash = {"type": "result", "subtype": "error_during_execution", "total_cost_usd": 0, "modelUsage": {}}
        self.assertEqual(self.read([*CLAUDE, crash])["cost_usd"], 0.25)
        self.assertIsNone(self.read([CLAUDE[0], crash])["cost_usd"])
        self.assertTrue(all(v is None for v in self.read([]).values()), self.read([]))

    def test_a_client_that_reached_no_model_is_an_error(self):
        # As version 2.1.358 reports it when nobody is signed in.
        got = self.read([CLAUDE[0], {"type": "result", "subtype": "success", "is_error": True, "num_turns": 1,
                                     "api_error": "no_credential", "total_cost_usd": 0, "modelUsage": {}}])
        self.assertEqual((got["error"], got["tokens"], got["cost_usd"]), ("no_credential", None, None))
        trial = recorded("a", 1, "sorite", correct=False) | {"usage": got}
        self.assertEqual(bench.stats.outcome(trial), "client error")


class SemanticUse(unittest.TestCase):
    """How language servers were used, from the adapter's log (made up)."""

    LOG = [
        "sorite-dev-mcp: opened",
        'sorite-dev-mcp call {"tool":"indexed_symbols","path":null,"wait":false,"ms":12.0,"refused":false,"bytes":100}',
        'sorite-dev-mcp call {"tool":"open_for_analysis","path":"a.rs","wait":true,"ms":45000.0,"refused":false,"bytes":200}',
        'sorite-dev-mcp call {"tool":"open_for_analysis","path":"a.rs","wait":true,"ms":9000.0,"refused":false,"bytes":200}',
        'sorite-dev-mcp call {"tool":"references","path":"a.rs","wait":false,"ms":50.0,"refused":false,"bytes":300}',
        'sorite-dev-mcp call {"tool":"open_for_analysis","path":"b.rs","wait":true,"ms":100.0,"refused":false,"bytes":200}',
        'sorite-dev-mcp call {"tool":"references","path":"c.rs","wait":false,"ms":1.0,"refused":true,"bytes":80}',
        "sorite-dev-mcp call {cut",
    ]

    def test_a_server_brought_up_for_nothing_is_counted(self):
        got = bench.usage.semantic(self.LOG)
        self.assertEqual(got["calls"], 6)
        self.assertEqual(got["refused"], 1)
        self.assertEqual((got["opened_for_analysis"], got["open_calls"], got["opens_without_use"]), (2, 3, 1))
        self.assertEqual(got["provider_wait_ms"], 54100.0)
        self.assertEqual(got["answer_bytes"], 1080)

    def test_correct_trials_stand_apart_and_unknown_is_not_zero(self):
        good = recorded("t", 1, "sorite") | {"sorite_semantic": bench.usage.semantic(self.LOG)}
        bad = recorded("t", 2, "sorite", correct=False) | {"sorite_semantic": None}
        got = bench.stats.semantic([good, bad])
        self.assertEqual(got["correct"]["provider_wait_ms"]["median"], 54100.0)
        self.assertEqual(got["other"]["trials"], 1)
        self.assertEqual(got["other"]["provider_wait_ms"], {"known": 0, "unknown": 1})


def recorded(task, repetition, arm, correct=True, seconds=10.0, cost=0.1, ended="exited", **agent):
    return {
        "task": task, "repetition": repetition, "arm": arm, "transport": "mcp",
        "agent": {"command": ["x"], "client": "claude-code", "model": "m", "scripted": False} | agent,
        "environment": {"manifest": "1", "sorite_revision": "r", "sorite_changes": False, "system": "s", "cpus": 4},
        "run": {"ended": ended, "seconds": seconds, "interventions": 0,
                "resources": {"peak_pss_kib": None, "cpu_seconds": 1.0}},
        "verification": {"correct": correct},
        "usage": {"tokens": {"input": 1, "output": 1}, "cost_usd": cost, "tool_calls": {"Bash": 3}},
    }


class Statistics(unittest.TestCase):
    def test_pairs_are_compared_and_failures_cost(self):
        trials = []
        for task, repetition in [(t, n) for t in "ab" for n in range(1, 6)]:
            # Task a: Sorite is always 2 s faster. Task b: never.
            trials.append(recorded(task, repetition, "baseline", correct=repetition > 1, seconds=10 + repetition))
            faster = 2 if task == "a" else 0
            trials.append(recorded(task, repetition, "sorite", seconds=10 + repetition - faster))
        got = bench.stats.summary(trials, seed=1)
        self.assertEqual(got, bench.stats.summary(trials, seed=1))
        base = got["arms"]["baseline"]
        self.assertEqual((base["trials"], base["outcomes"]), (10, {"correct": 8, "not correct": 2}))
        self.assertAlmostEqual(base["cost_usd_per_success"], 1.0 / 8)
        self.assertEqual(base["success_interval"], [0.49, 0.943])
        seconds = got["paired_differences"]["seconds"]
        self.assertEqual((seconds["pairs"], seconds["mean"], seconds["interval"]), (10, -1.0, [-1.0, -1.0]))
        correct = got["paired_differences"]["correct"]
        self.assertAlmostEqual(correct["mean"], 0.2)
        self.assertLessEqual(correct["interval"][0], 0.0, "two of ten pairs do not show a difference")
        memory = got["paired_differences"]["peak_pss_kib"]
        self.assertEqual((memory["pairs"], memory["unknown_pairs"]), (0, 10))
        self.assertNotIn("mean", memory)

    def test_an_arm_without_a_success_has_no_cost_per_success(self):
        got = bench.stats.summary([recorded("a", 1, "baseline", ended="time limit"), recorded("a", 1, "sorite")], 1)
        self.assertEqual(got["arms"]["baseline"]["outcomes"], {"time limit": 1})
        self.assertIsNone(got["arms"]["baseline"]["cost_usd_per_success"])
        self.assertEqual(got["arms"]["baseline"]["cost_usd_all_trials"], 0.1)
        self.assertIsNone(got["paired_differences"]["correct"]["interval"])
        self.assertIn("exploratory", " ".join(got["notes"]))
        # One unknown cost makes the arm's cost unknown.
        trials = [recorded("a", 1, "sorite"), recorded("a", 2, "sorite", cost=None)]
        self.assertIsNone(bench.stats.summary(trials, 1)["arms"]["sorite"]["cost_usd_all_trials"])

    def test_unequal_trials_are_not_mixed(self):
        one = recorded("a", 1, "baseline")
        for other in (recorded("a", 1, "sorite", model="n"), recorded("a", 1, "baseline"),
                      recorded("a", 1, "sorite") | {"environment": one["environment"] | {"sorite_revision": "q"}}):
            with self.assertRaises(ValueError):
                bench.stats.summary([one, other], 1)
        cli = recorded("a", 2, "sorite") | {"transport": "cli"}
        with self.assertRaisesRegex(ValueError, "MCP and CLI"):
            bench.stats.summary([recorded("a", 1, "sorite"), cli], 1)
        for key, value in (("sorite_start", "warm"), ("sorite_trusts_workspace", True)):
            with self.assertRaisesRegex(ValueError, "cold and warm"):
                bench.stats.summary([recorded("a", 1, "sorite"), recorded("a", 2, "sorite") | {key: value}], 1)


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
