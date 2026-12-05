---
name: end-to-end-testing
description: Validate complete user workflows and application startup through real entry points.
---
# end to end testing

- Use observable user outcomes and realistic isolated workspaces. Start with launch, open, edit, save, close and shutdown smoke tests when those capabilities exist.
- Exercise critical workflows across actual subsystem boundaries; include recovery, undo, workspace trust and denied actions where relevant.
- Use stable semantic selectors or supported automation interfaces, readiness events and bounded waits. Avoid pixel coordinates and arbitrary sleeps.
- Capture useful logs or screenshots on failures without exposing secrets. Clean up spawned processes and temporary workspaces.
- Run smoke E2E on ready PRs and appropriate main verification; defer extensive suites to scheduled or explicitly requested runs. Do not invent GUI tooling before a framework is selected.
