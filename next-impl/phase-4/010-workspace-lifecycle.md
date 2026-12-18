# P4-010 — Workspace lifecycle: session restore, metadata reload and service unloading

**Task identifier:** P4-010. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Restore a workspace to where the user left it, refresh only what an external change affects, and release language services that are no longer needed.

## Relevant architectural context

Phase 4 spec 4.2. Layouts persist per workspace (ADR 0040); Phase 3 035 persists non-secret state; running tasks, debug sessions and terminals are never restored.

## Dependencies and prerequisites

P4-007, P4-008, P4-009.

## Existing implementation to inspect or reuse

ide-core layout persistence, recovery records, lifecycle docs (architecture/lifecycle.md); LSP lifecycle manager; Phase 3 030 service controls.

## Functional requirements

- Restore open documents, editor state (selections, folds, scroll), groups, project context and selected run configurations, lazily: only visible editors are loaded at start.
- Detect changed project metadata and build configuration while closed or running, and refresh affected projects and services only.
- Idle unloading of language services and evaluation hosts by policy (no open documents of that project for a configured time, or memory pressure), with transparent restart on next use.
- A reliable close: flush state, stop owned processes, release the index store.

## Architectural and integration requirements

- Restoration never starts a language service for a hidden editor.
- Unload decisions belong to the lifecycle owner and are visible in the resource monitor.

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

- No restoration of processes.
- No UI redesign.

## Required automated and manual tests

- Restart tests with moved, deleted and externally changed files.
- Metadata change while closed.
- Unload and transparent restart with requests in flight.
- Corrupt state file falls back to an empty session with a notice.

## Measurable acceptance criteria

- Warm start with twenty restored tabs loads only the visible ones, shown by a measurement.
- After an unload, the next request succeeds without user action.

## Required documentation and ADR updates

- architecture/lifecycle.md and lazy-loading.md.
- limitations.md.

## Known risks and limitations

- Unloading servers with slow warm-up harms responsiveness; policy defaults come from measurements and are configurable.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: rust-engineering, end-to-end-testing, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-010 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(010): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Project model and lifecycle (007–010): evaluated-model security, cross-platform project discovery and updated compatibility matrices. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: shell persistence (U4).** Restoration includes the unified layout: tool-window sizes and visibility, selected views, dock tab, editor groups and focus.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Session restore includes editor groups and tabs, and for contributed tab types (ADR 0080 decision 3) stores `(type, instance, restore token ≤ 512 bytes)`. Restoration creates inert placeholders only: nothing is activated, loaded or contacted until a placeholder is first shown, and then only its owning service resolves it. Placeholders of disabled extensions say so and stay inert (at most 16 per window). Depends additionally on AW-002. Tests: restoring 20 conversation tabs causes no extension activation, no provider contact and no network.

Carried from AW-008 (2026-12-18): conversation tabs (`sorite.ai.conversation`, instance = conversation id, or `new` for the unsaved draft, which is not restored) draw lazily and send nothing when shown (`conversation_tabs_page_history_and_ask_before_it_leaves` opens 20 and checks no request); restoring them with the layout, and the "20 restored conversation tabs make no network calls" acceptance, are this package's.
