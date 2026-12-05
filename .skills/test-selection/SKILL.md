---
name: test-selection
description: Choose validation based on change impact without missing dependent subsystems.
---
# test selection

- Inspect changed files, dependency graph, affected contracts, shared configuration and existing CI. Map impact to relevant suites.
- Use fast checks on pushes and add deeper checks on ready PRs. A shared core, toolchain or dependency change may require broad validation.
- Documentation-only changes normally need documentation checks; website component changes also need browser/interaction checks where available. Do not skip executable code tests merely because a PR also changes docs.
- When impact is unknown, expand validation rather than assume safety. Allow maintainers to request full suites.
- Document selection decisions and skipped checks; ensure stable required status checks explicitly report not-applicable results.
