# P5-014 — Context menus, keyboard shortcuts and keymaps

**Task identifier:** P5-014. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Make every action reachable consistently by menu, palette and keyboard, with discoverable and editable shortcuts.

## Relevant architectural context

Owner brief section 8. Context menus through the command registry and a shortcut editor come from Phase 3 035.

## Dependencies and prerequisites

P5-009.

## Existing implementation to inspect or reuse

Command registry metadata, menus and `when` conditions; keymap storage.

## Functional requirements

- Review of every context menu for grouping, order, naming and availability rules.
- A default keymap per platform following native conventions, conflict detection, and optional familiar presets where licences allow.
- Shortcuts shown in menus, tooltips and the palette.
- Full keyboard reachability of every view, including rails, docks, trees and dialogs, with a visible focus indicator.

## Architectural and integration requirements

- Menus remain data from the command registry.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new commands unless a gap in reachability requires one.

## Required automated and manual tests

- Automated check that every registered command is reachable from the palette and has consistent labels.
- Keyboard-only workflow tests.

## Measurable acceptance criteria

- The corpus workflows can be completed without a pointer.

## Required documentation and ADR updates

- guides for keyboard use.

## Known risks and limitations

- Preset keymaps may carry licence or expectation issues.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: accessibility-testing, end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-014 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(014): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Menus, shortcuts and keymaps are produced from the command registry (PF-007).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: shared context menus, the command registry path and configurable shortcuts (UI-003, UI-005, NF-023). Remaining here: completeness review of menus and shortcuts across all views and the keymap page.

## Amendment 2026-12-18: defects carried from Phase 3 (P4-001 triage)

On macOS, ⌘⇥ for Next Editor collides with the system app switcher ([limitations](/docs/docs/roadmap/limitations.md#found-while-documenting-2026-12-17)).
