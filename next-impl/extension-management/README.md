# Extension management queue — Sorite

**Proposed on 2026-12-11; awaiting the owner's review. Do not start any package until the owner approves the plan, its decisions D1 to D9 and ADRs 0070 to 0072.** Prepared at the owner's request ("Sorite: Extension Management and Platform Modularity"). Plan, audit, gap assessment, reconciliation and placement: /docs/docs/roadmap/extension-management.md. Specification: /docs/docs/architecture/platform/extension-management.md. Evidence: /docs/docs/roadmap/extension-management-validation.md (created by EM-001).

## Who works it and when (proposed, decision D8)

- Stage A (EM-001 to EM-006): after the Phase 3 checkpoint in progress, by the Phase 3 queue owner, who owns `ide-extensions` and `ide-core`. EM-005 is built by the native frontend owner inside NF-022.
- Stages B and C (EM-007 to EM-016): in Phase 4, before P4-035, by the Phase 4 queue owner. P4-035 then builds on format 5, the scopes and the diagnostics instead of redoing them.
- Stage D (EM-017, EM-018): only after the owner's runtime decision following P4-036.
- **Within this directory, always take the lowest remaining numbered file.** Identifiers EM-001 to EM-018 are unique across queues.

## Standing rules

- One registry, one manifest model, one view: no separate manager for bundled functionality.
- Immediately achievable work (Stages A to C) never depends on an executable runtime; Stage D is conditional.
- Trust (bundled, official, verified) is derived from provenance, never declared.
- Disabled means dead: no registrations, processes, watchers, timers, tasks or caches. Compiled-in code is not claimed to be unloaded.
- Never fabricate per-extension resource numbers; show shared or unavailable instead.
- Preserve extension ids, settings, grants and workspace trust; disabling keeps configuration.
- Coordinate with the Docker services queue (`sorite.docker`, Services contracts) and the appearance packs work (ADR 0065); do not duplicate them.
- Never interrupt Phase 3 or the native frontend queue.

## Checks

- `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates (flags as CI uses them). Docs: `cd docs && npm ci && npm run build`.
- Performance numbers are advisory and never a CI gate. Never fabricate a result.
- Commit as `em(NNN): …`, deleting the completed file and its line below in the same commit. No merges to main, force pushes, tags, releases or signing.

## Order

- 001 — Reconcile the plan with the repository and record a baseline (`001-reconcile-baseline.md`)
- 002 — Manifest format 5 metadata and trusted classification (`002-manifest-format-5.md`)
- 003 — Category vocabulary and the extension query (`003-categories-query.md`)
- 004 — Extensions view model in the core (`004-extensions-view-model.md`)
- 005 — Native Extensions view (amendment to NF-022) (`005-native-extensions-view.md`)
- 006 — Checkpoint A: metadata, classification and discovery (`006-checkpoint-a.md`)
  - **Checkpoint: stop for owner review.**
- 007 — Status model and lazy activation (`007-status-activation.md`)
- 008 — Disable contract and deactivation in every owning subsystem (`008-disable-contract.md`)
- 009 — Git as the bundled extension sorite.git (`009-git-bundled.md`)
- 010 — Themes, icon packs and keymaps as bundled packs (`010-themes-icons-keymaps.md`)
- 011 — AI provider kinds, toolchain probes, debug and test bindings (`011-ai-toolchains-debug-test.md`)
- 012 — Global and workspace enablement (`012-enablement-scopes.md`)
- 013 — Checkpoint B: first-party modularity and the disable contract (`013-checkpoint-b.md`)
  - **Checkpoint: stop for owner review.**
- 014 — Activation and failure diagnostics (`014-activation-diagnostics.md`)
- 015 — Resource measurement and attribution (`015-resource-attribution.md`)
- 016 — Checkpoint C: diagnostics and validation (`016-checkpoint-c.md`)
  - **Checkpoint: stop for owner review.**
- 017 — Runtime-hosted extensions in the manager (conditional) (`017-runtime-lifecycle.md`)
- 018 — Checkpoint D: final acceptance (`018-checkpoint-final.md`)
  - **Checkpoint: stop for owner review.**
