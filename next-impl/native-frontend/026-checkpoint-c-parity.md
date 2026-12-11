# NF-026 — Checkpoint C: parity

**Task identifier:** NF-026. **Queue:** native frontend migration. **Priority:** P0. **Owner checkpoint: stop after this package.**

## Objective

Stop for the owner with feature parity shown line by line.

## Relevant architectural context

Parity can be declared with hardware, accessibility or input-method verification still pending; the default switch cannot (NF-027). Phase 5 targets the native frontend and does not start before this checkpoint.

## Dependencies and prerequisites

NF-019 to NF-025.

## Existing implementation to inspect or reuse

The ledger, parity list, test inventory, hardware kit, manual protocols.

## Functional requirements

- The parity list complete: every line done with evidence or an owner-accepted gap.
- The test inventory complete: every WebView test group ported, replaced or justified.
- Checkpoint protocol in full, including extended CI on three systems and experimental builds of both frontends from the same commit.
- Measurements by scope against the WebView workbench with identical workloads and recorded display conditions.
- Pending verification table current, with a plan for clearing each row.
- Correctness table of the specification: every row closed or accepted.
- Re-estimate of remaining effort.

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
- Stop. Do not start NF-027 without the owner's approval.

## Required documentation and ADR updates

- Ledger; specification; remaining-roadmap status.
- Ledger section for NF-026.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Declaring parity with silent gaps; the line-by-line list is the guard.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: code-review, performance, security, cross-platform-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-026 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(026): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Parity is shown on the unified shell. Additionally: every inventory line of unified-ui-validation.md is integrated, pending with a package named, or unavailable with its reason; no duplicate entry point remains; every older egui panel superseded by a unified view is removed (U22 step 9); the U20 measures are compared with the UI-001 baseline; an interim report under the U24 headings is presented.
