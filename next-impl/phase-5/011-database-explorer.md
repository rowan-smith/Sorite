# P5-011 — Database explorer presentation

**Task identifier:** P5-011. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1 (gated).

## Objective

Present databases as a hierarchical explorer with connection-bound SQL consoles and results in the bottom dock.

## Relevant architectural context

Phase 5 spec 5. Depends on the database capability (P4-028, P4-029), which needs owner approval; if it was not approved or delivered, this package is recorded as blocked on that dependency and skipped. Nothing is simulated.

## Dependencies and prerequisites

P4-028, P4-029; P5-005, P5-009.

## Existing implementation to inspect or reuse

Database provider contract and minimal list; virtual documents; bounded results.

## Functional requirements

- A tree of multiple expandable data sources replacing connection cards.
- Toolbar: Add Data Source, Refresh, New SQL Console, Connect or Disconnect, separator, Collapse All, spacer, Explorer Options.
- Provider-specific databases, schemas, tables, views, columns, keys, indexes, constraints and routines, lazily loaded, with concise connection states.
- Shared connection dialog with provider-specific fields, secure credentials, Test Connection and Add or Save.
- Context menus, table inspection, connection-bound consoles with dialect intelligence, bounded results in the Data dock.
- Double-click a table opens data; single click runs nothing.
- Cancellation, read-only controls and destructive-operation safeguards preserved.
- No automatic connection at startup.

## Architectural and integration requirements

- Missing providers or features are shown as unavailable, never mocked.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Credentials stay in the OS store; production-labelled sources keep stronger confirmations.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new backend capability.

## Required automated and manual tests

- Workflow tests against SQLite and one server engine.
- Single versus double click.
- Screenshot tests.

## Measurable acceptance criteria

- No SQL is executed by selection alone, verified by test.
- Unsupported providers appear as dependencies in the ledger.

## Required documentation and ADR updates

- guides for databases.

## Known risks and limitations

- Gated; may not run.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-011 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(011): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Explorer, docks, settings and development tools (006–011): workflow review on the corpus and owner review of any proposed design deviations. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier, if database tooling was approved: the Database tool window, data-source editor, consoles and result grids (P4-028, P4-029). Remaining here: polish against U12. Still skipped with a recorded dependency if the capability was not approved.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md).

- A graphical execution plan diagram (the tree view is delivered through the artifact inspector) and result grids belong here, using shared components; plan nodes navigate to the originating SQL when P4-029 records it.
