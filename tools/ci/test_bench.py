"""Fast checks of the Phase 4H benchmark runner (P4H-001): its manifest,
its order, what it reads out of a report and how it judges a difference.
No Sorite is started and nothing uses the network."""

import importlib.util
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("bench", ROOT / "tools" / "perf" / "bench.py")
bench = importlib.util.module_from_spec(spec)
sys.modules["bench"] = bench
spec.loader.exec_module(bench)

LINUX = sys.platform == "linux"


class Manifest(unittest.TestCase):
    def test_is_valid(self):
        self.assertEqual(bench.problems(bench.load()), [])

    def test_every_workload_runs_or_says_why_not(self):
        doc = bench.load()
        run = set(bench.chosen(doc, "baseline"))
        self.assertEqual(run | {n for n, w in doc.items() if "not_run" in w}, set(doc))
        self.assertLess(set(bench.chosen(doc, "compare")), run)

    def test_covers_what_the_specification_names(self):
        said = " ".join(w["covers"] for w in bench.load().values()).lower()
        for needed in ("monorepository", "polyglot", "large .net", "gradle", "dependency trees", "rust workspace", "c and c++",
                       "initial and incremental indexing", "navigation", "rename", "concurrent language services", "package",
                       "git on a large history", "decompilation", "predictive debugging", "ai streaming", "multiple windows",
                       "splits", "large-document", "extended active", "extended idle", "cold start", "physical"):
            self.assertIn(needed, said)

    def test_problems_are_reported(self):
        found = "\n".join(bench.problems({
            "a": {"covers": "x", "kind": "magic"},
            "b": {"covers": "", "kind": "app", "sets": ["always"], "args": ["{nowhere}"]},
            "c": {"covers": "x", "kind": "corpus", "sets": ["compare"], "entry": "no-such"},
            "d": {"covers": "x", "not_run": " "},
        }))
        for text in ("a: kind", "b: does not say", "b: sets", "b: unknown place", "c: unknown entry", "d: not_run without"):
            self.assertIn(text, found)


class Figures(unittest.TestCase):
    def test_no_build_is_always_first(self):
        order = bench.turns(["a", "b", "c"], 6)
        firsts = [name for i, (_, name) in enumerate(order) if i % 3 == 0]
        self.assertEqual({n: firsts.count(n) for n in "abc"}, {"a": 2, "b": 2, "c": 2})

    def test_only_numbers_with_a_unit_are_read(self):
        got = bench.figures({"metric": "typing", "document_lines": 9, "after_s": 12, "ok_ms": True,
                             "frame_cpu": {"p95_ms": 2.5, "samples": 200}, "stages_ms": {"Session": 60}, "pss_kib": 5, "pss_mib_end": 7})
        self.assertEqual(got, {"pss_mib_end": 7, "frame_cpu.p95_ms": 2.5, "stages_ms.Session": 60, "pss_kib": 5})

    def test_a_report_keeps_steps_and_own_processes_apart(self):
        got = bench.rows({"results": [{"name": "open file", "file": "a.rs", "median_ms": 3.0}],
                          "memory": [{"name": "idle", "pss_mib": 300.04, "by_process": [
                              {"name": "sorite-perf", "pss_mib": 40.0}, {"name": "rust-analyzer", "pss_mib": 260.0}]}]})
        self.assertEqual(got, {"open file a.rs.median_ms": 3.0, "memory idle.pss_mib": 300.0, "memory idle.own_pss_mib": 40.0})

    def test_a_difference_is_clear_only_when_it_repeats(self):
        base = {r: 10.0 + r for r in range(10)}
        drift = bench.compare(base, {r: v + 1 for r, v in base.items()})
        self.assertEqual((drift["difference"], drift["same"], drift["clear"]), (1.0, 10, True))
        mixed = bench.compare(base, {r: v + (1 if r % 3 else -1) for r, v in base.items()})
        self.assertFalse(mixed["clear"])
        few = bench.compare({0: 1.0, 1: 1.0}, {0: 2.0, 1: 2.0})
        self.assertFalse(few["clear"], "two runs decide nothing")
        self.assertIsNone(bench.compare({0: 1.0}, {1: 1.0}), "never compared across rounds")


class FixturesMade(unittest.TestCase):
    def test_the_git_history_is_the_same_every_time(self):
        with tempfile.TemporaryDirectory() as d:
            heads = []
            for name in ("one", "two"):
                root = Path(d) / name
                bench.make_git_history(root, commits=320)
                git = lambda *a, root=root: subprocess.run(["git", *a], cwd=root, check=True, capture_output=True, text=True).stdout  # noqa: E731
                heads.append(git("rev-parse", "HEAD"))
                self.assertEqual(git("status", "--porcelain"), "")
            self.assertEqual(heads[0], heads[1])
            self.assertGreaterEqual(int(git("rev-list", "--count", "HEAD")), 310)
            self.assertEqual(len(git("rev-list", "--merges", "HEAD").split()), 3)

    @unittest.skipUnless(LINUX, "reads /proc")
    def test_a_tool_below_the_program_is_external(self):
        with tempfile.TemporaryDirectory() as d:
            program = Path(d) / "sorite-test"
            # A copy, not a link, so that its folder is its own.
            program.write_bytes(Path("/bin/sh").resolve().read_bytes())
            program.chmod(0o755)
            p = subprocess.Popen([str(program), "-c", "sleep 5; true"])
            try:
                deadline = time.time() + 5
                found = []
                # Until the shell's child has become `sleep`.
                while time.time() < deadline and [x["name"] for x in found][1:] != ["sleep"]:
                    found = bench.driver.processes(p.pid)
                    time.sleep(0.02)
                self.assertEqual([x["own"] for x in found], [True, False], found)
                self.assertGreater(sum(bench.pages(p.pid).values()), 0)
            finally:
                for x in found[1:]:
                    os.kill(x["pid"], signal.SIGKILL)
                p.kill()
                p.wait()


class Summary(unittest.TestCase):
    def test_a_result_file_keeps_every_run(self):
        runs = [{"workload": "w", "build": "a", "round": 0, "values": {"x_ms": 1.0}, "notes": ["n"]},
                {"workload": "w", "build": "a", "round": 2, "error": "exit 1"},
                {"workload": "w", "build": "a", "round": 1, "values": {"x_ms": 2.0, "late_ms": 3.0}}]
        self.assertEqual(bench.runs_of({"results": bench.columns(runs)}), runs)

    def test_says_what_failed_and_what_did_not_run(self):
        import contextlib
        import io

        doc = {"builds": {"old": {}, "new": {}}, "not_run": [{"workload": "dotnet", "reason": "dotnet is not installed here"}],
               "results": [{"workload": "typing", "build": b, "round": r, "values": {"p95_ms": v + r / 10}}
                           for r in range(10) for b, v in (("old", 2.0), ("new", 3.0))]
               + [{"workload": "tabs", "build": "new", "round": 0, "error": "exit 1"}]}
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "r.json"
            bench.save({**doc, "format": bench.FORMAT, "results": bench.columns(doc["results"])}, str(path))
            text = io.StringIO()
            with contextlib.redirect_stdout(text):
                bench.main(["summary", str(path), "--against", "old"])
        self.assertIn("+1, 10/10, clear", text.getvalue())
        self.assertIn("Not run: dotnet", text.getvalue())
        self.assertIn("Failed: tabs new", text.getvalue())


class Report(unittest.TestCase):
    """The report on made-up runs whose differences are known."""

    RULES = "[[change]]\nfigure = '.'\nshare = 0.1\nat_least = 0.5\nwhy = 'x'\n[[target]]\nfigure = 'start_ms'\nmost = 5.0\n"

    def doc(self, before, after, metric="start_ms"):
        return {"builds": {"old": {}, "new": {}}, "runs": len(before), "conditions": {"machine": "virtual"},
                "not_run": [{"workload": "dotnet", "reason": "not here"}],
                "results": [{"workload": "w", "build": b, "round": r, "values": {metric: v}}
                            for b, values in (("old", before), ("new", after)) for r, v in enumerate(values)]}

    def verdict(self, before, after, metric="start_ms"):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "budgets.toml"
            path.write_text(self.RULES)
            rules = bench.budgets(path)
        doc = self.doc(before, after, metric)
        by = next(iter(bench.table(doc).values()))
        return bench.judge(f"w {metric}", by["old"], by["new"], rules)["verdict"], bench.report_text(doc, "old", "new", rules)

    def test_a_known_shift_is_named_and_none_is_not(self):
        steady = [10.0, 10.2, 9.9, 10.1, 10.0, 9.8, 10.1, 10.0, 9.9, 10.2]
        verdict, text = self.verdict(steady, [v + 3 for v in steady])
        self.assertEqual(verdict, "worse")
        self.assertIn("| w start_ms | 10 (9.8 to 10.2) | 13 (12.8 to 13.2) | +3 | 10/10 | 1 |", text)
        self.assertIn("target 5: **over**", text)
        self.assertIn("dotnet was not run: not here", text)
        self.assertEqual(self.verdict(steady, [v - 3 for v in steady])[0], "better")
        self.assertEqual(self.verdict(steady, steady[::-1])[0], "same")
        # Every time, but less than the allowance.
        self.assertEqual(self.verdict(steady, [v + 0.6 for v in steady])[0], "same")

    def test_more_each_second_is_better(self):
        steady = [100.0 + i % 3 for i in range(10)]
        self.assertEqual(self.verdict(steady, [v * 2 for v in steady], "files_per_s")[0], "better")
        self.assertEqual(self.verdict(steady, [v / 2 for v in steady], "files_per_s")[0], "worse")

    def test_noise_is_not_a_finding(self):
        wild = [5.0, 30.0, 8.0, 25.0, 6.0, 28.0, 7.0, 31.0, 9.0, 27.0]
        # Always more, and less than either build varies by itself.
        self.assertEqual(self.verdict(wild, [v + 4 for v in wild])[0], "same")
        # A large difference in half of the rounds only.
        steady = [10.0] * 10
        self.assertEqual(self.verdict(steady, [20.0, 5.0] * 5)[0], "same")

    def test_the_budgets_judge_every_figure(self):
        rules = bench.budgets()
        self.assertTrue(all(e["share"] > 0 and e["why"].strip() for e in rules["change"]))
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "budgets.toml"
            path.write_text(self.RULES.replace("'.'", "'^start'"))
            with self.assertRaises(SystemExit):
                bench.budgets(path)

    def test_flagged_figures_never_fail_the_command(self):
        with tempfile.TemporaryDirectory() as d:
            source, out = Path(d) / "r.json", Path(d) / "r.md"
            doc = self.doc([10.0] * 10, [90.0] * 10)
            bench.save({**doc, "format": bench.FORMAT, "results": bench.columns(doc["results"])}, str(source))
            self.assertEqual(bench.main(["report", str(source), "--against", "old", "--build", "new", "--out", str(out)]), 0)
            self.assertIn("## To look at\n\n| Figure", out.read_text())


if __name__ == "__main__":
    unittest.main()
