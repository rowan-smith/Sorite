# P5-004 — Top toolbar and application menu

**Task identifier:** P5-004. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Build the Architect top toolbar and hamburger menu on the existing command infrastructure.

## Relevant architectural context

Phase 5 spec 3. A run toolbar and command registry exist (Phase 3 011, 018); branch switching goes through the VCS operation framework with its safety checks.

## Dependencies and prerequisites

P5-002, P5-003.

## Existing implementation to inspect or reuse

Run toolbar, commandModel.ts, VCS operations dialog, global search and Quick Open, settings entry points.

## Functional requirements

- Toolbar order: Sorite logo, hamburger, separator, repository and branch selector, global search, run configuration selector, Run, Debug, separator, settings cog.
- Hamburger: File (New, Save, Save All), Open (file, project), Recent Projects, Close (editor, all editors, project), Invalidate Caches, Exit.
- Invalidate Caches asks for confirmation, clears indexes and derived caches only, and preserves source files, unsaved changes, settings and recovery data.
- Branch switching respects dirty state and the existing operation safety checks.
- Duplicate settings controls elsewhere are removed.
- Native menu bar conventions on macOS are kept where the platform expects them.

## Architectural and integration requirements

- Every item is a registered command with the same availability logic as the palette and shortcuts.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Cache invalidation never deletes anything outside Sorite's cache directories.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new backend operations.

## Required automated and manual tests

- Workflow tests for each menu item.
- Invalidate Caches with dirty buffers and recovery records present.
- Screenshot tests.

## Measurable acceptance criteria

- After Invalidate Caches, unsaved text, settings and recovery data are intact and indexes rebuild.
- Toolbar items and palette commands behave identically.

## Required documentation and ADR updates

- architect.md.
- guides.

## Known risks and limitations

- Toolbar width on small windows; overflow behaviour defined in the reference.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-004 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(004): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: the toolbar, application menu and Search Everywhere (UI-005), run controls (Phase 3 018), Power Save Mode and invalidate caches (P4-003, P4-004). Remaining here: polish, narrow-window behaviour, and any menu entry still missing from U5.
