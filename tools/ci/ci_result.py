#!/usr/bin/env python3
"""The `CI result` job: the one required check (ADR 0064, UP-002).

Passes only when the plan passed, no job failed or was cancelled, and every
job the plan selected (`required_jobs`, matrix legs by name) ran and
passed. A selected job that was skipped, cancelled or never appeared
fails the check: skipped is never success where the job applied. Jobs the
plan did not select may be skipped; each is listed as not applicable.

Inputs (environment): NEEDS (the `needs` context as JSON), REQUIRED (the
plan's `required_jobs` JSON list), GITHUB_REPOSITORY, GITHUB_RUN_ID,
GITHUB_RUN_ATTEMPT, GITHUB_TOKEN (to list this run's jobs and legs).
Standard library only.
"""

from __future__ import annotations

import json
import os
import sys
import urllib.request


def evaluate(needs: dict, required: list[str] | None, jobs: list[dict]) -> tuple[list[str], list[str]]:
    """(report lines, failures). `jobs` are this run's jobs from the API."""
    report, failures = [], []
    plan = needs.get("plan", {})
    if plan.get("result") != "success":
        failures.append(f"plan: {plan.get('result', 'missing')}")
        return report, failures
    if not required:
        failures.append("the plan published no required jobs")
        return report, failures
    by_name: dict[str, list[dict]] = {}
    for job in jobs:
        by_name.setdefault(job.get("name", ""), []).append(job)
    for name in required:
        runs = by_name.get(name, [])
        if not runs:
            failures.append(f"{name}: selected but never ran")
            continue
        # A re-run attempt lists the job once; take its latest conclusion.
        conclusion = runs[-1].get("conclusion") or runs[-1].get("status")
        report.append(f"{name}: {conclusion}")
        if conclusion != "success":
            failures.append(f"{name}: selected but {conclusion}")
    for job, data in needs.items():
        result = data.get("result")
        if result in ("failure", "cancelled") and not any(job in f for f in failures):
            failures.append(f"{job}: {result}")
    selected = set(required)
    for name, runs in sorted(by_name.items()):
        if name not in selected and runs[-1].get("conclusion") == "skipped":
            report.append(f"{name}: not applicable")
    tier = plan.get("outputs", {}).get("tier", "?")
    report.append(f"tier: {tier} ({plan.get('outputs', {}).get('reason', '')})")
    return report, failures


def run_jobs() -> list[dict]:
    repo = os.environ["GITHUB_REPOSITORY"]
    run = os.environ["GITHUB_RUN_ID"]
    attempt = os.environ.get("GITHUB_RUN_ATTEMPT", "1")
    jobs, page = [], 1
    while True:
        request = urllib.request.Request(
            f"https://api.github.com/repos/{repo}/actions/runs/{run}/attempts/{attempt}/jobs?per_page=100&page={page}",
            headers={
                "Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}",
                "Accept": "application/vnd.github+json",
            },
        )
        with urllib.request.urlopen(request, timeout=30) as response:
            batch = json.load(response)["jobs"]
        jobs += batch
        if len(batch) < 100:
            return jobs
        page += 1


def main() -> int:
    needs = json.loads(os.environ["NEEDS"])
    try:
        required = json.loads(os.environ.get("REQUIRED") or "null")
    except json.JSONDecodeError:
        required = None
    try:
        jobs = run_jobs()
    except Exception as error:  # noqa: BLE001 - any failure to look is a failure
        print(f"cannot list this run's jobs: {error}", file=sys.stderr)
        return 1
    report, failures = evaluate(needs, required, jobs)
    print("\n".join(report))
    if failures:
        print("failed:\n  " + "\n  ".join(failures), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
