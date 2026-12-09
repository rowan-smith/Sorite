# NF-011 — Shell: rails, docks, tabs, splits, status bar, palette, quick open, menus

**Task identifier:** NF-011. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Build the native workbench shell on the model: the frame every other view lives in.

## Relevant architectural context

The WebView shell is App.tsx with dock.ts, tabsModel.ts, CommandPalette.tsx, QuickOpen.tsx, ContextMenu.tsx, Splitter.tsx, the status bar and the run toolbar (Phase 3 task 011, ADR 0040). The egui application has a single sidebar.

## Dependencies and prerequisites

NF-007, NF-010.

## Existing implementation to inspect or reuse

apps/desktop-web/src/workbench/App.tsx, CommandPalette.tsx, QuickOpen.tsx, ContextMenu.tsx, Splitter.tsx, Prompts.tsx, languageStatus.ts; apps/desktop/src/app.rs, style.rs; the experiment's slice-egui.

## Functional requirements

- Left and right rails, three docks with splitters, show, hide, move, reorder, reset, distraction-free; layout stored per workspace.
- Tab strip per editor group: pin, drag, close, reopen, overflow; split groups.
- Status bar items (language, schema, version control, problems, caret position) from the model.
- Command palette, quick open (files, `#` symbols), prompts.
- Menu bar, native on macOS; context menus; popups that may leave the window where the platform allows.
- Run toolbar bound to existing task and debug commands.
- Labels that can hold user text (tab titles, paths) shaped by the editor view's layout with font fallback and emoji.

## Architectural and integration requirements

- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input. No view keeps state in egui memory that the model does not own.
- Views reach workspace services only through the core's interfaces and typed events: no local paths, `std::fs`, process handles or polling in the model or views (ADR 0044 section 7).
- Any text that can contain user content is shaped by the editor view's layout, not the toolkit's text engine.
- Every control is keyboard reachable and present in the accessibility tree with a role and a name.
- Shared crates (`ide-core` and below) are not changed unilaterally: write the request in the ledger and follow the ownership rules of the specification.
- Amend ADR 0040 for the Rust model (proposed).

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

- Port the test cases of dock.ts, tabsModel.ts and commandModel.ts to the Rust model; a case that no longer applies is removed with a reason in the ledger.
- UI tests without a display (kittest) for the main flows, including keyboard-only operation and the accessibility tree of the view.
- Scene or picture snapshots in both themes.
- Run against the synthetic slow and disconnecting workspace of NF-008: the view shows pending, stale and disconnected states and never blocks input.
- Real-window check on three systems in the deep tier.

## Measurable acceptance criteria

- Every line of the parity list for the shell is marked done with evidence, or carries an owner-accepted gap.
- The WebView workbench is unchanged and its tests still pass.
- No new warning, no skipped or weakened test.
- HiDPI and fractional scaling look correct on the machines available; otherwise pending.

## Required documentation and ADR updates

- Architecture page: shell.
- ADR 0040 amendment (proposed).
- Ledger section for NF-011.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Native menus and out-of-window popups differ per platform.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: rust-engineering, testing, accessibility-testing, visual-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-011 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(011): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
