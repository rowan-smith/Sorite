# NF-014 — Language features in the editor

**Task identifier:** NF-014. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Show the core's language intelligence natively: everything Phase 3 012 and 013 delivered to the WebView editor.

## Relevant architectural context

semantics.ts and related views render what the core's semantics module provides (revision-bound requests, sessions, reviewed edits).

## Dependencies and prerequisites

NF-013.

## Existing implementation to inspect or reuse

apps/desktop-web/src/editor/semantics.ts, diagnostics.ts, inline.ts; src/workbench/Outline.tsx, Locations.tsx, Review.tsx; session-host semantics.rs, navigation.rs, diagnostics.rs; `ide-core` semantics, supporting, inspections.

## Functional requirements

- Diagnostics in the editor and gutter; hover; completion with documentation and snippet expansion; signature help.
- Inlay hints, semantic tokens over syntax highlighting, occurrences, code lenses (client allow-list kept).
- Outline view and breadcrumbs; go to definition, declaration, implementations, references; call and type hierarchy; locations list.
- Code actions, refactors, organise imports, rename; reviewed edits with file operations.
- Structured files: schema status and download prompt, completion and hover from schemas; Markdown links.
- Language status in the status bar.

## Architectural and integration requirements

- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input. No view keeps state in egui memory that the model does not own.
- Views reach workspace services only through the core's interfaces and typed events: no local paths, `std::fs`, process handles or polling in the model or views (ADR 0044 section 7).
- Any text that can contain user content is shaped by the editor view's layout, not the toolkit's text engine.
- Every control is keyboard reachable and present in the accessibility tree with a role and a name.
- Shared crates (`ide-core` and below) are not changed unilaterally: write the request in the ledger and follow the ownership rules of the specification.
- Popups are anchored through the model's placement; they never steal focus from the editor unless invoked.

## Performance and resource requirements

- Every queue, cache, job and buffer has a stated bound and overload behaviour.
- Nothing runs or polls while a view is hidden or the feature is unused; a hidden view builds nothing (assert with the model's counters).
- The editor never waits synchronously on a workspace service; every service call is asynchronous with cancellation, a pending state and a timeout.
- Measurements are advisory, recorded with the full conditions the specification lists (display resolution, scale, refresh rate, renderer, workload, physical or virtual); no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust, per-root permissions, sharing rules and approvals stay enforced in the core; this package adds no path around them and keeps every prompt the WebView workbench has.
- Confirmations are first-party modal dialogs: worded by the asking code, Cancel by default, one at a time, refused in unattended runs.
- Untrusted input (file content, tool output, provider replies) is size-, depth- and time-bounded; fonts are never loaded from a workspace.
- No workspace-controlled code or configuration is executed without the execution permission.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI from this package on.
- Record which evidence comes from CI runners, virtual machines and physical machines; never claim a platform that was not exercised.
- Where physical hardware, a platform, assistive technology or a tester is unavailable, add a row to the pending verification table in the ledger and continue; do not block and do not claim.

## Exclusions and scope boundaries

- No general-purpose toolkit work: a widget the workbench needs is in scope; layout engines, styling systems and widget sets for their own sake are not. Stop and ask the owner if the package seems to need one.
- No change to the WebView workbench (`apps/desktop-web`) except fixes agreed with the Phase 3 owner; it stays the default, buildable and tested.
- No stand-alone feasibility investigation; a concrete blocker is investigated inside this package and reported.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Port the test cases of semantics.ts and the session-host language tests (fake language server) to the Rust model; a case that no longer applies is removed with a reason in the ledger.
- UI tests without a display (kittest) for the main flows, including keyboard-only operation and the accessibility tree of the view.
- Scene or picture snapshots in both themes.
- Run against the synthetic slow and disconnecting workspace of NF-008: the view shows pending, stale and disconnected states and never blocks input.
- Real-window check on three systems in the deep tier.
- Acceptance scenarios with real toolchains for the bundled languages in the extended tier.

## Measurable acceptance criteria

- Every line of the parity list for language features is marked done with evidence, or carries an owner-accepted gap.
- The WebView workbench is unchanged and its tests still pass.
- No new warning, no skipped or weakened test.

## Required documentation and ADR updates

- Language guides where the interface differs.
- Ledger section for NF-014.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Timing-sensitive popups; test with the synthetic slow workspace.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: rust-engineering, language-intelligence, testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-014 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(014): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Depends additionally on UI-003. **Place: editor workspace (U8); Structure as a registered right tool window.** Completion, hover, signature help, code actions, reviewed edits and location lists share one popup and list style from the shared components; breadcrumbs sit in the row under the tabs; inlay hints, code lenses and semantic colours come from tokens; diagnostics use the success, warning and error roles. The outline registers through the presentation registry with contextual visibility. Go to definition and find references are registered commands reachable from the context menu, shortcuts and Search Everywhere.
