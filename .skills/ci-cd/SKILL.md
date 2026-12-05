---
name: ci-cd
description: Design efficient GitHub Actions validation, builds and deployment.
---
# ci cd

- Follow the canonical /docs/docs/testing/ci-strategy.md. Run fast checks on branch pushes; deeper integration and E2E checks on ready PRs; extended checks on demand or scheduled runs.
- Avoid duplicate push/PR checks where safe. Use cancellation for superseded validation, bounded timeouts, appropriate runner sizes and dependency caches with correct keys.
- Select tests conservatively using dependency impact. Required merge checks must produce a reliable result even when work is not applicable; do not use workflow path filters for a required check that must always report.
- Use least-privilege permissions, isolate untrusted PR code from publishing credentials, and publish only from trusted main or release contexts.
- Performance reports are advisory: never require benchmark thresholds or benchmark job success for merges, releases or deployment. Keep benchmark workflows independent of hard quality gates.
- Verify real workflow execution, build artifacts and deployment status where possible; do not equate committed YAML with successful CI.
