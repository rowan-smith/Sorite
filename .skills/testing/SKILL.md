---
name: testing
description: Plan, implement or review tests and regression coverage.
---
# testing

- Inspect existing test conventions and CI. Define observable acceptance criteria and risk-based coverage before choosing test layers.
- Prefer focused deterministic unit tests, integration tests for contracts, and end-to-end tests for critical user workflows. Add a failing regression test for bugs when practical.
- Cover malformed input, errors, cancellation, concurrency, stale state and boundary cases as relevant. Use controlled fixtures and temporary directories; avoid secrets and external services by default.
- Avoid arbitrary sleeps and flaky timing assumptions. Separate reproducible performance benchmarks from functional tests.
- Run the smallest relevant suite first, then broader checks when justified. Record exact commands, environment, pass/fail results and skipped checks.
- Do not weaken assertions or silently disable failing tests. Report blockers and residual coverage gaps; document reusable test guidance under /docs/docs/.
