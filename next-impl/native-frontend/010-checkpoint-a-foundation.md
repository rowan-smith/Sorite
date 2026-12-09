# NF-010 — Checkpoint A: foundation review

**Task identifier:** NF-010. **Queue:** native frontend migration. **Priority:** P0. **Owner checkpoint: stop after this package.**

## Objective

Stop for the owner with a reviewed foundation: editor in the native application, renderer choice, accessibility and input foundations, workbench model, service boundary, harness.

## Relevant architectural context

First owner checkpoint of the migration. Hardware, assistive technology and testers may not be available; by owner decision that does not block this checkpoint.

## Dependencies and prerequisites

NF-001 to NF-009.

## Existing implementation to inspect or reuse

The ledger; next-impl/README.md checkpoint protocol; the hardware kit of NF-009; the manual protocols of NF-005 and NF-006.

## Functional requirements

- Review of all foundation code against ADR 0044 and the specification's rules, including the forbidden-API check and the absence of toolkit types in the model.
- Full CI including the extended tier on three systems.
- Security and correctness assessment of the foundation; fuzzing results.
- Measurements by scope for the native application with the editor, against the WebView workbench with the same workloads: on physical hardware if available, otherwise virtual machine, labelled.
- Run the screen-reader and input-method protocols where testers exist.
- Update the pending verification table: every item not verified, with what is needed.
- Confirm or revise the renderer and caret decisions of NF-004.
- Re-check the parity list against the Phase 3 013E freeze commit if 013E has been reached; otherwise mark it still provisional.
- Experimental builds of both frontends from the checkpoint commit.
- List the owner decisions needed, including any shared-crate requests still open.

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

- The checkpoint section of the ledger is complete and honest about what is pending.
- No critical correctness, security or data-loss issue is carried forward.
- Stop. Do not start NF-011 without the owner's approval.

## Required documentation and ADR updates

- Ledger checkpoint section.
- Specification status line.
- Ledger section for NF-010.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Pressure to treat pending verification as done; the table exists to prevent that.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: code-review, security, performance, cross-platform-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-010 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(010): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
