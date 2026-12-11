# NF-018 — Checkpoint B: daily editing

**Task identifier:** NF-018. **Queue:** native frontend migration. **Priority:** P0. **Owner checkpoint: stop after this package.**

## Objective

Stop for the owner when the native application can be used for daily editing of the supported languages.

## Relevant architectural context

After this checkpoint, Phase 3 packages from 018 on build their views natively.

## Dependencies and prerequisites

NF-011 to NF-017.

## Existing implementation to inspect or reuse

The ledger, the hardware kit, the manual protocols, the parity list.

## Functional requirements

- Checkpoint protocol in full: review, CI extended tier on three systems, security and correctness assessment, measurements by scope against the WebView workbench and against checkpoint A, experimental builds, limitations.
- Parity list status for shell, files, editor, language features, search, terminal, tasks, debugger.
- Pending verification table updated; run the manual protocols where possible.
- A week-equivalent dogfooding script: the acceptance scenarios done by hand in the native application, differences recorded.
- Confirm the handover rule to Phase 3: which packages may now add native views, and how the two queues interleave.

## Architectural and integration requirements

- No new features in this package.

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

- The checks of the checkpoint protocol; no new tests are required beyond regression tests for findings fixed here.

## Measurable acceptance criteria

- Ledger checkpoint section complete.
- No critical issue carried forward.
- Stop. Do not start NF-019 without the owner's approval.

## Required documentation and ADR updates

- Ledger; specification status.
- Ledger section for NF-018.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Phase 3 and NF queues now touch the same application; the ownership table must be current.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: code-review, security, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-018 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(018): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The checkpoint also presents the unified UI: screenshots beside the reference, the U20 measures against the UI-001 baseline, the inventory status of unified-ui-validation.md, the list of older egui panels removed or still present, and an interim report under the U24 headings.

## Amendment 2026-12-11: UI-008 owner decisions

- Attribute the ~5 MiB idle memory increase measured at UI-008 (accepted provisionally; the objectives are not relaxed) with an allocation profile, and report it against the [UI-001 baseline](/docs/docs/roadmap/unified-ui-validation.md#ui-001-baseline).
- Add the notification-load benchmark deferred from UI-006 to the measurement kit and report it.
- Review whether the Project tool window's project fingerprint (`ef6967a`) can be replaced by an existing revision counter or typed invalidation, so the frame path stops scanning project state; do not add a new abstraction for it.
- Adopting Phase 3 018 run configurations natively (toolbar and configuration editor) comes after this checkpoint.
