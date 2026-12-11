---
name: code-review
description: Review changes for correctness, architecture, performance, security and maintainability.
---
# code review

- Inspect the actual diff, surrounding implementation, issue acceptance criteria and relevant ADRs. Do not review from a summary alone.
- Prioritise concrete correctness bugs, security issues, resource regressions, compatibility breaks and missing tests. Check ownership, cancellation and UI responsiveness for core changes.
- For any `unsafe`: the module and every called operation are in the register (`unsafe-exceptions.toml`, ADR 0064); the module has a `# Safety` section; each block holds one unsafe operation and a `SAFETY:` comment that states why it holds; the reviewer is not the author, and the review is recorded in the validation ledger.
- Assess unnecessary abstractions and dependencies, licence compatibility and documentation accuracy. Avoid subjective style churn when tooling already enforces conventions.
- For each finding give severity, file/location, failure scenario and a practical fix. Distinguish verified defects from hypotheses; do not invent findings.
- Run appropriate validation if available and report what was not run. Require evidence for performance claims and check documentation belongs under /docs/docs/.
- End with merge-blocking findings, non-blocking suggestions and residual risks. Do not approve or merge on the user's behalf unless authorized.
