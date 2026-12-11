# NF-019 — Version control views

**Task identifier:** NF-019. **Queue:** native frontend migration. **Priority:** P0.

## Objective

All version control user interface, natively, over the provider-neutral core.

## Relevant architectural context

Phase 3 006 to 010: status and badges, diff and staging, operations, history and annotations, merge, submodules, worktrees. The experiment's comparison view is unified and read-only; that is not accepted.

## Dependencies and prerequisites

NF-013, NF-018.

## Existing implementation to inspect or reuse

apps/desktop-web/src/workbench/vcs.ts, vcsOpsModel.ts, vcsHistoryModel.ts, mergeModel.ts, diffModel.ts, DiffView.tsx, MergePane.tsx, VcsHistory.tsx, VcsOperations.tsx; src/editor/changes.ts, annotations.ts; session-host vcs*.rs; ADRs 0034 to 0039.

## Functional requirements

- Changes view, status bar, explorer badges, ignore explanations.
- Side-by-side and unified diff with aligned scrolling, editing on the working side, staging and unstaging of files, hunks and lines.
- Operations with plan, impact and native confirmation; progress and cancellation.
- History graph, file history, revision details, annotations gutter.
- Three-way merge pane with take, edit and resolve; submodules and worktrees.
- Only provider-neutral interfaces in views; Git-only concepts appear as provider capabilities.

## Architectural and integration requirements

- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input. No view keeps state in egui memory that the model does not own.
- Views reach workspace services only through the core's interfaces and typed events: no local paths, `std::fs`, process handles or polling in the model or views (ADR 0044 section 7).
- Any text that can contain user content is shaped by the editor view's layout, not the toolkit's text engine.
- Every control is keyboard reachable and present in the accessibility tree with a role and a name.
- Shared crates (`ide-core` and below) are not changed unilaterally: write the request in the ledger and follow the ownership rules of the specification.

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

- Port the test cases of the version control models and the session-host vcs tests (including the synthetic provider) to the Rust model; a case that no longer applies is removed with a reason in the ledger.
- UI tests without a display (kittest) for the main flows, including keyboard-only operation and the accessibility tree of the view.
- Scene or picture snapshots in both themes.
- Run against the synthetic slow and disconnecting workspace of NF-008: the view shows pending, stale and disconnected states and never blocks input.
- Real-window check on three systems in the deep tier.

## Measurable acceptance criteria

- Every line of the parity list for version control is marked done with evidence, or carries an owner-accepted gap.
- The WebView workbench is unchanged and its tests still pass.
- No new warning, no skipped or weakened test.
- The comparison-view row of the correctness table is closed.

## Required documentation and ADR updates

- Version control guide.
- Ledger section for NF-019.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Diff alignment with soft wrap; large histories.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: rust-engineering, testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-019 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(019): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Depends additionally on UI-008. **Place: third entry of the left activity bar (U10); diff and merge in the editor workspace.** The tool window shows repository selection, current branch, staged and unstaged changes, stage and unstage, commit message and actions, fetch, pull and push, branches, stashes, history and conflict resolution, each only where the provider supports it (provider-neutral: Git-only concepts come from the Git provider). The toolbar branch selector (UI-005) and this tool window read one repository state. Operation progress and errors go through the notification service; destructive operations use the shared confirmation dialog.

## Amendment 2026-12-11: VCS change markers

Owner request after NF-013 (/docs/docs/roadmap/extension-management.md#amendment-after-nf-013; package EM-005C). Gutter marks are named **VCS change markers** in the user interface, settings and guides. The inline preview with Revert, annotations (blame), staging and change navigation are offered only when the repository's provider declares the capability (`change_actions`, history capabilities); nothing assumes a Git-style index or staging model. When a VCS provider is disabled, its markers, annotations and actions disappear (EM-009). Tests include the synthetic provider.
