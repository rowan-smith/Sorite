# NF-001 — Promote the view and model crates; queue, ledger and CI

**Task identifier:** NF-001. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Bring the experiment's host-independent crates into the product workspace unchanged in behaviour, and set up everything later packages rely on: ledger, parity list, pending verification table, CI tiers.

## Relevant architectural context

The feasibility experiment lives in `experiments/native-frontend` as its own Cargo workspace on branch claude/project-thread-hkfn62 (editor-view, core-bridge, host-egui, host-direct, host-iced, host-slint, webview-lab, xlatency). ADR 0044 promotes the view and the toolkit-free model; the Iced and Slint hosts stay as experiment records and are not promoted.

## Dependencies and prerequisites

ADR 0044 accepted in direction (2026-12-10). The owner's instruction to start the migration. No package dependency.

## Existing implementation to inspect or reuse

`experiments/native-frontend/editor-view` (view, layout, raster, tests); `experiments/native-frontend/core-bridge` (doc, session, slice, term, workbench); `experiments/native-frontend/scripts` and `xlatency`; tools/ci/test-tiers.toml and tools/ci/test_selection.py; docs/docs/development/dependencies.md; deny.toml.

## Functional requirements

- Create `crates/ide-editor-view` from `editor-view` and `crates/ide-workbench` from the session, tree, terminal-source and workbench model of `core-bridge`, with all their tests. Names are proposals; fix them here.
- `ide-editor-view` depends on no toolkit and not on `ide-core`. `ide-workbench` depends on `ide-core` and on no toolkit.
- Leave the experiment workspace in place, building against the promoted crates or frozen as a record; state which in the ledger.
- Create the ledger docs/docs/roadmap/native-frontend-validation.md with: status table, one section per package, the pending verification table, the requests-for-shared-crate-changes list.
- Turn the parity table of the specification into a line-by-line parity list in the ledger from the WebView workbench at the current commit: every command, view, shortcut, context-menu entry, trust or consent prompt, unattended-mode behaviour, and error and empty state. Mark it provisional until re-checked at the Phase 3 013E freeze commit.
- Inventory the WebView frontend's tests (Vitest, src-tauri and session-host integration tests, scripts) and map each group to the package that ports it.
- Dependency review entries for Parley, swash, fontique, AccessKit, softbuffer, unicode-bidi, unicode-segmentation: licence, maintenance, size.

## Architectural and integration requirements

- Add the crates to tools/ci/test-tiers.toml and the dependants lists of tools/ci/test_selection.py; CI Plan must pass.
- Commit both lockfile changes that result.
- No behaviour change in `apps/desktop`, `apps/desktop-web` or any shared crate.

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

- No change to the egui application's editor yet (NF-003).
- No new features in the promoted crates.
- No general-purpose toolkit work: a widget the workbench needs is in scope; layout engines, styling systems and widget sets for their own sake are not. Stop and ask the owner if the package seems to need one.
- No change to the WebView workbench (`apps/desktop-web`) except fixes agreed with the Phase 3 owner; it stays the default, buildable and tested.
- No stand-alone feasibility investigation; a concrete blocker is investigated inside this package and reported.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- All promoted tests pass in the product workspace on three systems.
- `cargo deny` passes with the new dependencies.

## Measurable acceptance criteria

- `cargo test --workspace --locked` passes including the promoted crates; clippy with warnings denied.
- The ledger exists with a provisional parity list and a test inventory.
- Nothing users can see has changed.

## Required documentation and ADR updates

- docs/docs/architecture: a page for the native frontend structure (crates, dependency direction), marked as in progress.
- docs/docs/development/dependencies.md.
- Sidebar entry for the ledger.
- Ledger section for NF-001.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- The parity list is large; missing lines surface late. Mitigate by generating it from the command table and view registry, not by hand.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: architecture, rust-engineering, ci-cd, test-selection, documentation.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-001 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(001): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
