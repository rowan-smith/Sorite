---
name: release-engineering
description: Prepare reproducible artifacts, packaging, release validation and publishing.
---
# release engineering

- Verify the release source, version, changelog, supported platform targets and artifact provenance. Build from trusted reviewed commits or tags.
- Run applicable functional, packaging, installation, startup and security checks; verify artifact integrity, licenses and distribution rights.
- Prefer reproducible builds and reuse verified artifacts where compatible. Keep credentials and publishing permissions separate from untrusted validation.
- Prepare a pre-release performance assessment covering representative workloads, baseline comparisons, limitations and material regressions. This is a human-reviewed advisory report, not an automated release gate.
- Never make publishing depend on benchmark thresholds, benchmark job success or numerical performance budgets. The maintainer decides how to respond to assessment findings.
- Record validation results, known issues, rollback/recovery options and actual publication status. Do not claim a release exists until verified.
