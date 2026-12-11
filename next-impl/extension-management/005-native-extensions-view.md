# EM-005 — Native Extensions view (amendment to NF-022)

**Task identifier:** EM-005. **Queue:** extension management, Stage A. **Priority:** P1.

## Objective

Replace the native checkbox dialog with the unified-UI Extensions view. Implemented by the native frontend owner as part of NF-022 (or before it, if the owner prefers).

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-004; unified UI shared components (UI-003).

## Existing implementation to inspect or reuse

- apps/desktop/src/app.rs `Dialog::Extensions` (existing on the native branch); unified UI tokens and components; NF-022 file

## Functional requirements

- Compact toolbar: query field, chips for trust, status and categories, author and publisher pickers, sort menu, clear filters.
- List with name, version, trust badge, status, categories; details pane with dependencies, permissions, provenance and enable/disable.
- Consent can be given natively (removes 'approve it in the main (WebView) frontend').
- Settings > Extensions links to the view.

## Architectural and integration requirements

- Rendering only: the query, filters and decisions come from `ExtensionsView`.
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

- Snapshot tests in light and dark, keyboard-only use, screen-reader labels (AccessKit), narrow-width layout.

## Measurable acceptance criteria

- Every filter in the owner's brief reachable by chip and by text; accessibility checks pass.

## Required documentation and ADR updates

- NF ledger; screenshots in project files.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(005): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-11: extension-specific settings (ADR 0074, accepted 2026-12-11)

- Settings cog beside Enable/Disable, only when `has_settings`.
- Selecting it replaces the tool window frame with the extension's settings (EM-004A model); the frame header shows the breadcrumb *Extensions > [name] > Settings*; *Extensions* returns to the list with query, filters, sort, selection and scroll position restored. Tool window size and workbench layout unchanged; the settings view scrolls independently; changes apply immediately where supported; disabled extensions configurable without activation.
- Build the frame-replacement and breadcrumb navigation as a shared workbench component (reusing the unified UI breadcrumb model), not an Extensions-specific one; no modal window. Quick settings may use anchored popovers.
- The settings component is the same one NF-023 embeds under Settings > Extensions > [name]: controls for toggle, number and slider, text, choice, list (reorderable), colour and colour sequence; groups, search, scope selector, reset one, reset all with confirmation, validation messages, host previews.

## Amendment 2026-12-11: owner clarifications (ADR 0074 accepted)

- EM-004A is an explicit prerequisite of the settings part of this package (cog, settings frame).
- Returning to the list restores query, filters, sort, selection and scroll position (test).
- Accessibility: full keyboard navigation of the list, breadcrumb and settings; accessible colour controls (named values, text entry, contrast information); keyboard reordering of colour sequences; screen-reader labels for scope and source.
- The cog depends on visible configurable settings, not on enablement. Frame replacement and breadcrumb remain a reusable workbench component (a second tool window uses it in a test).
