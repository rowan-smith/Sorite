# EM-005A — Decoration provider contract version 2 and nesting colour roles

**Task identifier:** EM-005A. **Queue:** extension management, Stage A. **Priority:** P2.

## Objective

Add the minimum reusable contract for computed editor decorations (ADR 0073, accepted 2026-12-11 with clarifications).

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-004.

## Existing implementation to inspect or reuse

- crates/ide-core/src/decorations.rs (`DecorationProvider`, `sorite.decorations` 1) (existing)
- contracts.rs, capability bindings (existing)
- theme roles and ADR 0065 appearance layering
- ide-workbench `rainbow_spans`, WebView guides.ts (to retire in EM-005B)

## Functional requirements

- `sorite.decorations` 2: compiled-in providers bound through `contributes.capabilities`; kinds `Foreground(role)` and `Guide { column, level, role, active }`; version 1 pattern providers unchanged.
- Role sequences `editor.bracketNesting.1-6` and `editor.indentNesting.1-6` in every bundled theme, with fallbacks and high-contrast values; user overrides through appearance settings.
- Decorations subsystem cache per provider: keyed by revision, valid incremental checkpoints or syntax nesting (never a guessed depth from a bounded lookback; unknown context omits the colouring until resolved), generation-tagged, cancellable; dropped on deactivation with one invalidation.
- New safe crate `ide-editor-decorations` behind a Cargo feature, no new dependency.

## Architectural and integration requirements

- A subsystem per ADR 0054; frontends render decorations, never compute them.
- Reuse the one registry, manifest model, contribution contracts and lifecycle; no second extension manager.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden; no new start-up work.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Trust, provenance and grants are derived by the Rust host, never from self-declared manifest data or a frontend.
- Workspace trust and per-root permissions are unchanged; disabling never revokes grants or deletes configuration.
- No extension code runs (ADR 0055); untrusted manifest input is size-, depth- and count-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No executable extension runtime; no marketplace, signing, registry or remote catalogue; no new process boundary.

## Required automated and manual tests

- Contract compatibility (version 1 and 2); cache bounds; stale generation results dropped; provider absent while its extension is inactive.

## Measurable acceptance criteria

- Visible-range decoration of a 900 KB file stays within today's frame budget (advisory); no full-document scan on scroll or edit.

## Required documentation and ADR updates

- ADR 0073 status; architecture/theming.md roles; decorations architecture.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(005A): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-11: owner clarifications (ADR 0073 accepted)

- The Rust provider implementation is authoritative; frontends render results only.
- Correctness: depth from valid checkpoints or the syntax tree's nesting; where correct context is unavailable, omit the affected decorations until it is resolved. Tests: large documents, deep nesting, multi-line strings and comments, edits before the viewport, rapid scrolling, stale generation results.
- Roles `editor.bracketNesting.1-6` and `editor.indentNesting.1-6` defined by every bundled theme including high-contrast ones, overridable by the user, following ADR 0065 layering.
- The `editor` category is approved (format 5 vocabulary from EM-002/EM-003).

## Amendment 2026-12-11: extension-specific settings (ADR 0074, accepted 2026-12-11)

- `Guide` gains `style` (`line` or `band`) and `opacity` (10 to 100) (ADR 0073 addition, accepted).
- Providers read their settings through the EM-004A API and invalidate only the state the changed keys affect.

## Amendment 2026-12-11: owner clarifications (ADR 0074 accepted)

- `Guide` style and opacity accepted (ADR 0073 addition, 2026-12-11).
