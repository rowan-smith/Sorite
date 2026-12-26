# P5-005 — Navigation rails, tool windows and layout persistence

**Task identifier:** P5-005. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Arrange tool windows on the Architect rails with consistent show, hide, resize, maximise and persistence behaviour.

## Relevant architectural context

Phase 5 spec 3. Dockable views, a right rail and per-workspace layouts exist (ADR 0040).

## Dependencies and prerequisites

P5-004.

## Existing implementation to inspect or reuse

dock.ts VIEWS registry, App renderView, layout persistence in ide-core.

## Functional requirements

- Left rail: Project, Search, Git and Tests at the top; Debug directly above Terminal at the bottom.
- Right rail: AI Assistant, Databases (only if the database capability is approved), Structure, Dependencies, Resources; bottom left empty.
- Clicking the active tool's icon hides its panel.
- Independent panel resizing, split editors, bottom-dock maximise and restore.
- Hiding a panel never ends its session (terminal, debug, tests, query).
- Generic bottom collapse buttons are removed.
- Layout persists per workspace and migrates from the earlier layout format.
- Users can still move views; the Architect arrangement is the default and the reset target.

## Architectural and integration requirements

- Hidden panels render nothing and subscribe to nothing.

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

- No floating windows.

## Required automated and manual tests

- Layout migration.
- Hide and show with live sessions.
- Keyboard access to rails and docks.
- Screenshot tests.

## Measurable acceptance criteria

- A debug session and a terminal survive hide, show and maximise.
- Counters show no bridge calls from hidden panels at idle.

## Required documentation and ADR updates

- architect.md.
- ADR 0040 amendment or a new proposed ADR.

## Known risks and limitations

- Existing users' layouts; migration preserves them and offers the new default.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-005 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(005): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Design system and workbench frame (001–005): visual direction, accessibility of the shared components and regression infrastructure confirmed by the owner before the views are rebuilt on them. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Rails and tool windows present views registered in the core presentation registry (PF-010); layout stays in the workbench model.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: activity bars, tool windows, dock, status bar and persistence (UI-004), reviewed at the UI-008 checkpoint. Remaining here: polish, layout edge cases, bar configuration usability. The checkpoint after this package reviews the polished frame rather than a first design.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Optional layout presets (traditional, conversation-first, hybrid) that only rearrange existing views, docks and editor groups; a preset never changes behaviour, enablement or authority (decision D11). Conversation tab and Agents window layout behaviour is refined here.

## Amendment 2026-12-26: carried from AG-019 and AW-014 (owner)

Source: /docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner, /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.

- References to symbols, diagnostics, tests and changes in a prompt, and attachments kept for each conversation tab.
