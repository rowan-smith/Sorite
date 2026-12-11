# Extension management queue — Sorite

**Plan, decisions D1 to D9 and ADRs 0070 to 0072 approved by the owner on 2026-12-11 with amendments (plan section "Owner decision"), for staged implementation at the agreed checkpoints. EM-005A to EM-005C come from the owner's amendment after NF-013, approved on 2026-12-11 with clarifications together with ADR 0073 (see that ADR's "Owner decisions"). Both rainbow extensions are disabled by default; the real-Git disable test belongs to EM-009 and EM-013, not Stage A. EM-004A (extension-specific settings) was approved on 2026-12-11 with ADR 0074 and its clarifications; it is an explicit prerequisite of the settings part of EM-005, and EM-002, EM-004A and the ADR 0065 work share one format 5 schema.** Plan, audit, gap assessment, reconciliation and placement: /docs/docs/roadmap/extension-management.md. Specification: /docs/docs/architecture/platform/extension-management.md. Evidence: /docs/docs/roadmap/extension-management-validation.md (created by EM-001).

## Who works it and when (approved)

- Stage A (EM-001 to EM-006, with EM-005A to EM-005C): after the owner clears the Phase 3 stop that follows package 025, before 026, by the Phase 3 queue owner, who owns `ide-extensions` and `ide-core`. Native parts are built by the native frontend owner: EM-005 inside NF-022 as agreed, rendering and appearance settings of EM-005B in the NF package in progress when the core part lands and in NF-023, the capability-negotiated VCS views in NF-019. Current Phase 3 work is not interrupted.
- Stages B and C (EM-007 to EM-016): in Phase 4, before P4-035, by the Phase 4 queue owner. P4-035 then builds on format 5, the scopes and the diagnostics instead of redoing them.
- Stage D (EM-017, EM-018): only after an explicit owner decision on the runtime following P4-036. This approval selects no runtime.
- An owner review stop ends every stage (EM-006, EM-013, EM-016, EM-018).
- **Within this directory, always take the lowest remaining file** (004A sorts after 004; 005A, 005B, 005C after 005 and before 006). Identifiers EM-001 to EM-018, EM-004A and EM-005A to EM-005C are unique across queues.

## Standing rules

- One registry, one manifest model, one view: no separate manager for bundled functionality.
- Immediately achievable work (Stages A to C) never depends on an executable runtime; Stage D is conditional.
- Trust (bundled, official, verified) is derived from provenance, never declared.
- Disabled means dead: no registrations, processes, watchers, timers, tasks or caches. Compiled-in code is not claimed to be unloaded.
- Never fabricate per-extension resource numbers; show shared or unavailable instead.
- Preserve extension ids, settings, grants and workspace trust; disabling keeps configuration.
- Coordinate with the Phase 3, native frontend, unified UI and Docker services queues: core and contracts belong to the Phase 3 (later Phase 4) queue owner, native views to the native frontend owner on the unified UI components, `sorite.docker` and Services to the DS queue (which adopts the disable contract), appearance packs to ADR 0065 work. Do not duplicate them.
- Deactivation follows the owner's amendments: generations, late results dropped, idempotent and bounded, never 'disabled' while exclusive work runs, shared resources released not stopped, user-owned containers and external services never touched.
- Measure before and after (owner amendment 5); never move start-up cost into interaction.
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
- 004A — Extension settings model (`004A-extension-settings-model.md`)
- 005 — Native Extensions view (amendment to NF-022) (`005-native-extensions-view.md`)
- 005A — Decoration provider contract version 2 and nesting colour roles (`005A-decoration-contract-v2.md`)
- 005B — Bundled extensions Rainbow Brackets and Rainbow Indents (`005B-rainbow-extensions.md`)
- 005C — Provider-neutral VCS change markers (`005C-vcs-change-markers.md`)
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
