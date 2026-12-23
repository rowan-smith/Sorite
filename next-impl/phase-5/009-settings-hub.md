# P5-009 — Unified Settings and Customisation hub

**Task identifier:** P5-009. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Provide one searchable settings popup opened from the cog, replacing scattered settings, theme and extension surfaces.

## Relevant architectural context

Phase 5 spec 7. Phase 3 035 delivers searchable settings and a shortcut editor; the Development Environment view exists from 013D.

## Dependencies and prerequisites

P5-005.

## Existing implementation to inspect or reuse

Settings model, scopes and schemas in ide-core; existing settings UI; keymap editor.

## Functional requirements

- Left navigation and scrollable content: Preferences (General, Workbench, Editor, Keymap); Personalisation (Themes, Extensions); Development (Languages and SDKs, Run Configurations, Terminal, Databases, AI and Models); System (Privacy and Trust, Performance, About).
- Search across all settings.
- Deep links from tools to the relevant section.
- Real persistence, validation, scope selection (user, workspace, project, language) where applicable, defaults and reset, and a clear note when a restart is needed.
- Live theme preview.
- No separate global settings, theme or extension windows remain.

## Architectural and integration requirements

- Sections are generated from the settings schema where possible; custom sections are the exception.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Secrets are never shown or exported; trust and permission changes keep their native confirmations.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No fake marketplace entries.

## Required automated and manual tests

- Search, deep links, scope precedence, invalid values, restart-required flags.
- Keyboard-only operation.
- Screenshot tests.

## Measurable acceptance criteria

- Every setting in the schema is reachable and searchable in the hub.
- Changing a setting in the hub and in the settings file gives the same result.

## Required documentation and ADR updates

- guides.
- architect.md.

## Known risks and limitations

- Schema coverage gaps; listed and closed here.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-009 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(009): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). The settings hub is generated from the settings schema of manifest format 4 (PF-013, audit R-27).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: the settings dialog with the fifteen categories, scopes and search (NF-023). The category list of U16 replaces the Preferences, Personalisation, Development, System grouping. Remaining here: deep links, search quality, live preview polish, review that every setting shows real configuration.

## Amendment 2026-12-23: verified hybrid intelligence

Reuse existing adaptive hybrid resource-mode settings and validated Economy/Adaptive/Full choices. Explain native fast paths, compiler activation/readiness, partial/unsupported context and measured latency trade-offs; no new defaults without owner review, no weaker semantic authority in any mode. Verify persistence and accessibility through existing settings tests.
