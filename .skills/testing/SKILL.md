---
name: testing
description: Plan, implement or review tests and regression coverage.
---
# Testing strategy

- Inspect actual test conventions, CI and acceptance criteria. Select risk-based coverage with the test-selection skill; use specialized skills only when relevant.
- Prefer deterministic unit tests, focused integration tests and E2E smoke tests for critical user workflows. Add regression tests for bugs where practical. Include appropriate tests or explain why they are not needed.
- Cover malformed input, errors, cancellation, concurrency, stale state and boundaries as applicable. Use controlled fixtures and isolated workspaces; avoid secrets, external services and arbitrary sleeps.
- Follow /docs/docs/testing/ci-strategy.md: fast branch validation, deeper ready-PR validation, extended scheduled or requested checks. Draft PRs normally defer expensive suites.
- Build and run relevant tests before claiming verification. Report commands, results, skipped checks, residual risk and blockers. Never fabricate results or weaken assertions to make a failure pass.
- Required functional checks must pass before merge; performance targets and benchmarks are advisory only. Do not create hard performance CI or release gates.
- Use the skill index for unit, integration, E2E, property-based, fuzz, concurrency, visual, accessibility, cross-platform, performance and CI guidance. Keep reusable documentation under /docs/docs/.
