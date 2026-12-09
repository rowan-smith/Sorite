# NF-003 — The native application uses the editor view

**Task identifier:** NF-003. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Replace the egui application's own editor widget with the host-independent editor view over the core, with no loss of the behaviour the egui application has today.

## Relevant architectural context

`apps/desktop` (binary `axiom`) has its own editor in editor.rs. `experiments/native-frontend/host-egui` shows the view inside egui: scene as one mesh from the view's atlas, AccessKit nodes through a child `Ui`, input-method output, splits.

## Dependencies and prerequisites

NF-001. NF-002 may land before or after; this package must not depend on its changes.

## Existing implementation to inspect or reuse

`experiments/native-frontend/host-egui/src/app.rs` and tests/ui.rs; apps/desktop/src/editor.rs, app.rs, ui_tests.rs, acceptance_tests.rs; `ide-workbench` session.

## Functional requirements

- The egui application opens, edits, saves, splits and closes documents through the editor view and `ide-workbench`'s session.
- Everything the old widget did is kept: selections, multi-caret, undo and redo through the core, find, decorations the egui application showed (diagnostics, breakpoints, ghost text, guides), scroll and caret restore per tab.
- Remove the old editor widget once parity with it is shown; no second editor remains.

## Architectural and integration requirements

- Every edit is one core transaction applied by the core's typing rules; the view holds no text.
- The view is drawn through one presenter call so that NF-004 can change the renderer without touching views.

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

- The 924 typing vectors and the two-view property test pass through the application's editor.
- The egui application's existing ui_tests and acceptance_tests pass unchanged in intent; any rewritten test keeps its assertions.
- Injected input-method and AccessKit text tests from the experiment pass in the application.

## Measurable acceptance criteria

- `axiom` edits a 900 K file and a 100,000-character line; the old widget's file is deleted.
- Performance workloads of apps/desktop still run and their figures are recorded against the last egui baseline.

## Required documentation and ADR updates

- Architecture page for the native frontend: editor integration.
- ADR 0002 gets a note pointing to 0044.
- Ledger section for NF-003.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Hidden behaviours of the old widget; mitigate by running its tests first and listing differences.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: rust-engineering, testing, end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-003 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(003): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
