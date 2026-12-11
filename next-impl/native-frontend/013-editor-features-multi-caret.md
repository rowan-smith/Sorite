# NF-013 — Editor features and multi-caret correctness

**Task identifier:** NF-013. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Bring the editor to the WebView editor's feature level and make typing with several carets correct through the core.

## Relevant architectural context

The WebView editor's features are in src/editor (find.ts, folding.ts, guides.ts, sticky.ts, snippets.ts, conveniences.ts, split.ts, decorations.ts, changes.ts, annotations.ts). The core applies its typing rules to one selection only; with several carets the experiment sends plain replacements. The owner ruled multi-caret correctness a production requirement.

## Dependencies and prerequisites

NF-002, NF-010.

## Existing implementation to inspect or reuse

apps/desktop-web/src/editor/*.ts and tests; src-tauri/tests/typing_vectors.rs and tests/typing-vectors.json; `ide-core` editing and `ide_text` typing rules; session-host editing.rs; docs/docs/roadmap/backlog.md (core typing rules for several carets).

## Functional requirements

- Find and replace in file with the core's search; folding (server ranges, else indentation) with persistence; indent guides; rainbow brackets; sticky scroll; snippets with tab stops; templates and surround; line operations; format on save and range.
- Gutter: line numbers, folding marks, breakpoints, change marks, annotations.
- Decorations from the core: diagnostics, highlights, inlay hints, ghost text, code lenses' anchors.
- Multi-caret: the core applies auto-indent, bracket pairs, comment continuation and the other typing rules to every selection in one transaction. Where the WebView's CodeMirror behaviour differs from the single-caret rule, the WebView's behaviour is the reference and the difference is listed.
- Caret affinity survives undo, redo and external edits.
- Column selection and add-caret commands.

## Architectural and integration requirements

- Typing rules live in the core, never in the view.
- The core change for several carets is coordinated: request in the ledger, agreed with the Phase 3 owner, landed as agreed.

## Ownership and coordination

These touch code owned outside this queue. Follow the ownership table of the specification: write the request in the ledger, agree it, and do not change shared crates unilaterally.

- Core typing rules for several carets: shared crate change (`ide-core`, `ide-text`).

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

- Typing vectors extended with multi-caret cases generated from the WebView behaviour; both frontends pass them while both exist.
- Port the test cases of the listed editor modules.
- Property test: several carets against the core with undo and redo.

## Measurable acceptance criteria

- The multi-caret rows of the correctness table are closed.
- Every editor line of the parity list is done or an accepted gap.

## Required documentation and ADR updates

- Editor guide; limitations.
- Ledger section for NF-013.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- CodeMirror's multi-caret behaviours are many; enumerate them from its tests rather than by hand.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: rust-engineering, property-based-testing, testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-013 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(013): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Depends additionally on UI-003. **Place: editor workspace (U8).** Tab strip, split groups, find and replace widget, folding, guides, sticky scroll, snippets and multi-caret use the tokens and shared components; the editor chrome delivered by UI-007 is extended, not redrawn. Add a test that showing, hiding and resizing every tool window keeps document state, caret, selection, scroll, undo and focus.
