# Unified UI integration queue — Sorite

Prepared 2026-12-11 at the owner's request: build the unified interface as we go, bring what already exists onto it, and keep a polish pass at the end. Canonical requirements and plan: /docs/docs/roadmap/unified-ui.md. Design reference: /docs/static/design/sorite-ui-prototype.html (visual reference only; everything in it is simulated). Evidence: /docs/docs/roadmap/unified-ui-validation.md (created by 001).

This directory holds the **foundation and retrofit** packages UI-001 to UI-008. Everything else is delivered by the amended packages of the other queues (each has a section "Amendment 2026-12-11: unified UI integration") and polished by Phase 5.

## Who works it and when

- The owner of the native frontend queue works this queue, in the native frontend track: it changes `ide-workbench`, `apps/desktop` and nothing the Phase 3 queue owns.
- Order: finish the NF package in progress when this plan is adopted, then UI-001 to UI-008, then NF-013 onward. While UI-008 waits for the owner, NF-013 may proceed up to any decision the checkpoint could change; no other view package starts before the checkpoint is approved.
- **Start at 001, then the lowest remaining numbered file in THIS directory only.** Identifiers are UI-001 to UI-008, unique across queues.

## Standing rules

- The eleven rules for every package in /docs/docs/roadmap/unified-ui.md#rules.
- The standing owner decisions, ownership rules and worker protocol of /next-impl/native-frontend/README.md apply unchanged: egui is the toolkit, no general-purpose GUI framework, the WebView workbench stays the default and untouched until the owner approves the switch, shared crates change only by agreement with the Phase 3 owner, missing hardware adds a pending verification row and never blocks.
- The prototype is never a source of data, state or behaviour. A control exists only when a real service stands behind it; an incomplete capability is absent or marked unavailable with its reason.
- Owner decisions of 2026-12-11: native only; the HTML prototype is the reference; existing fonts are kept and the prototype's icons are implemented; database UI arrives with the database feature; settings ends with an Experiments page for experimental and not-yet-implemented features.
- New dependencies (for example the native macOS menu) are proposed with a licence, maintenance and size review and wait for the owner's approval.

## Checks

- `cargo fmt --all -- --check`; `cargo clippy --locked` with warnings denied and `cargo test --locked` for the affected workspace and crates (flags as CI uses them); the WebView checks whenever a shared crate changed; docs: `cd docs && npm ci && npm run build`. Classify new test targets in `tools/ci/test-tiers.toml`.
- Ledger entry per package; never fabricate; virtual-machine figures are labelled. Performance numbers are advisory and never a CI gate.
- Commit as `ui(NNN): …`, deleting the completed task file and its line below in the same commit. No merges, force pushes, tags, publishing or security-setting changes.
- Stop for owner review at 008 with the checkpoint protocol of /next-impl/README.md.

## Order

- 001 — Audit, feature inventory and baseline measurements (`001-audit-inventory-baseline.md`)
- 002 — Design tokens, Sorite Dark and Light, typography and icons (`002-tokens-themes-typography-icons.md`)
- 003 — Shared native components and interaction rules (`003-shared-components.md`)
- 004 — Shell retrofit: activity bars, tool windows, dock, status bar, persistence (`004-shell-retrofit.md`)
- 005 — Top toolbar, application menu and Search Everywhere (`005-toolbar-menu-search-everywhere.md`)
- 006 — Notification service, notification centre and shared progress (`006-notification-service-centre.md`)
- 007 — Retrofit of delivered native views (`007-retrofit-delivered-views.md`)
- 008 — Checkpoint: the unified frame (`008-checkpoint-unified-frame.md`)
  - **Checkpoint: stop for owner review.** Visual direction, shared components, shell and toolbar confirmed before more views are built on them.
