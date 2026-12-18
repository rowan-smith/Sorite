"""Tests for the `CI result` evaluation (ADR 0064, UP-002)."""

import unittest

from ci_result import evaluate

PLAN_OK = {"plan": {"result": "success", "outputs": {"tier": "fast", "reason": "branch push"}}}


def job(name, conclusion="success"):
    return {"name": name, "status": "completed", "conclusion": conclusion}


class CiResult(unittest.TestCase):
    def test_every_required_job_passing_passes(self):
        jobs = [job("Unsafe boundary check"), job("Rust (Linux)"), job("Real toolchains (opt-in tests)", "skipped")]
        report, failures = evaluate(PLAN_OK, ["Unsafe boundary check", "Rust (Linux)"], jobs)
        self.assertEqual(failures, [])
        self.assertIn("Real toolchains (opt-in tests): not applicable", report)

    def test_a_required_job_that_was_skipped_fails(self):
        jobs = [job("Unsafe boundary check"), job("Rust (Linux)", "skipped")]
        _, failures = evaluate(PLAN_OK, ["Unsafe boundary check", "Rust (Linux)"], jobs)
        self.assertEqual(failures, ["Rust (Linux): selected but skipped"])

    def test_a_missing_platform_leg_fails(self):
        jobs = [job("Unsafe boundary check"), job("Rust (macos-latest)")]
        _, failures = evaluate(
            PLAN_OK, ["Unsafe boundary check", "Rust (macos-latest)", "Rust (windows-latest)"], jobs
        )
        self.assertEqual(failures, ["Rust (windows-latest): selected but never ran"])

    def test_a_cancelled_leg_fails(self):
        jobs = [job("Unsafe boundary check"), job("Rust (windows-latest)", "cancelled")]
        _, failures = evaluate(PLAN_OK, ["Unsafe boundary check", "Rust (windows-latest)"], jobs)
        self.assertEqual(failures, ["Rust (windows-latest): selected but cancelled"])

    def test_plan_failure_fails(self):
        _, failures = evaluate({"plan": {"result": "failure"}}, None, [])
        self.assertEqual(failures, ["plan: failure"])

    def test_no_required_list_fails(self):
        _, failures = evaluate(PLAN_OK, None, [job("Rust (Linux)")])
        self.assertEqual(failures, ["the plan published no required jobs"])
        _, failures = evaluate(PLAN_OK, [], [job("Rust (Linux)")])
        self.assertEqual(failures, ["the plan published no required jobs"])

    def test_a_failed_job_the_plan_did_not_require_still_fails(self):
        needs = dict(PLAN_OK, docs={"result": "failure"})
        _, failures = evaluate(needs, ["Unsafe boundary check"], [job("Unsafe boundary check")])
        self.assertEqual(failures, ["docs: failure"])


if __name__ == "__main__":
    unittest.main()
