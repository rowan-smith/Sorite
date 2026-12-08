# 0029: Frontend roles after Phase 2.5H

- Status: Accepted 2026-12-09 by the owner, after reviewing the [Phase 2.5H report](../roadmap/phase-2-5h.md#h10--report-and-recommendation)
- Date: 2026-12-09
- Builds on [0027](./0027-webview-frontend-candidate.md) (WebView frontend) and [0028](./0028-rendering-runtime-independence.md) (Tauri 2 + Wry); amends the role of egui ([0002](./0002-ui-framework.md))

## Context

Tasks 005–013 brought the WebView workbench to functional parity with the egui app, and Phase 2.5H removed the costs that lived in Sorite's own code. The remaining gaps to the performance targets were all measured on a VM with software rendering. They are WebKit's fixed costs (about 233 MiB and 330 ms before any Sorite script runs) and painting, and only native hardware can show how large they really are. Keeping two full frontends feature-equal would double the cost of every UI change.

## Decision

| Question | Decision |
|---|---|
| WebView as the primary development frontend | **Approved** |
| WebView as the default experimental build | **Approved** |
| WebView as the default production frontend | **Pending** native hardware benchmarks |
| egui as a lightweight fallback | **Retained for now** |
| Developing every new UI feature twice | **Rejected** |
| Shared Rust core | **Retained** |
| Retiring egui immediately | **Rejected** |
| Another rendering framework migration | **Rejected** |

## Consequences

- **New UI work goes to the WebView frontend.** It lands in `apps/desktop-web`, over `sorite-session-host` and the shared core. It is not also built in egui.
- **egui is kept as a working fallback, not a second product line.** It gets fixes, security updates and the changes the shared core needs. It keeps building, its tests keep passing, and it stays the production default until the decision below. It may lack features added after this decision; that gap is accepted and documented, not closed by duplicate work.
- **Shared behaviour stays in Rust.** Text, undo, persistence, trust, AI approval, processes and language semantics remain in `ide-core` and the crates below it, so both frontends stay thin.
- **Experimental builds are WebView builds.** Development builds ([WebView development builds](../development/web-dev-builds.md)) are the WebView workbench. They stay unsigned and unpublished until distribution is approved separately.
- **The production default is decided on native hardware.** The [native-benchmark guide](../development/native-benchmarks.md) and the H09 builds are the tools for it. Switching the production default, and any later retirement of egui, needs a new owner decision (Task 014 or its successor).
- **No other rendering framework migration.** This applies to new frameworks and engines, including Servo (already deferred in 0028) and a return to an immediate-mode UI as the primary frontend.
