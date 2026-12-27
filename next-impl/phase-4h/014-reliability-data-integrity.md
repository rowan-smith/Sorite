# P4H-014 — Reliability and data integrity under stress

**Task identifier:** P4H-014. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P0.

## Objective

Prove recovery and data integrity under long sessions and faults with the optimised build.

## Relevant architectural context

Owner brief section 7. P4-040 built the mechanisms; optimisation packages may have disturbed them.

## Dependencies and prerequisites

P4H-004 to P4H-013.

## Existing implementation to inspect or reuse

Fault-injection hooks; soak scripts; recovery paths.

## Functional requirements

- Repeat the fault-injection and soak suites on the optimised build on each OS.
- Extended sessions (at least eight hours scripted) with memory, handle and process tracking.
- Corrupted configuration and store recovery scenarios.
- Functional, security and accessibility regression runs.

## Architectural and integration requirements

- No new mechanisms unless a defect requires one.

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

- No feature work.

## Required automated and manual tests

- The suites themselves are the deliverable.

## Measurable acceptance criteria

- No data loss in any scenario; no unbounded growth in the long sessions; results recorded.

## Required documentation and ADR updates

- Ledger.
- limitations.md.

## Known risks and limitations

- Long runs on hosted runners are limited; may need the owner's hardware.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: concurrency-testing, end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-014 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(014): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** System-level hardening (009–014): security and data-integrity findings resolved or explicitly accepted by the owner. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-16: backlog P2-8 moved here (owner decision)

The owner approved moving backlog P2-8, the intermittent macOS IPC fuzz timeout, to this package at the Phase 3 039 review. Its status stays **unresolved and intermittent**. It is not fixed and not shown to be the runner.

- Occurrence: extended run 49671778867. One request to the WebView session host waited the full 20 s on macOS. The re-run passed. The cancelled attempt's logs have expired.
- Phase 3 039 investigation: on the macOS CI runners the whole `ipc_fuzz` binary took 1.5–4.1 s in seven runs. On the Linux development VM the slowest answer was 8–16 ms over ten runs, and 28–40 ms on one CPU shared with three busy loops. Details: `docs/docs/roadmap/phase-3-acceptance.md#p2-8`.
- Instrumentation (kept): `every_command_answers_malformed_and_hostile_payloads` names the command, the payload and the wait when a request gets no answer, and prints the five slowest commands with `--nocapture`.
- Unchanged: the 20 s limit and every assertion. Do not relax them to close this item.
- To close: reproduce on macOS (runner or physical) with the instrumentation, name the slow command and fix its cause. Alternatively, show with evidence that the runner caused it.

## Amendment 2026-12-27: open parts of Phase 4

From /docs/docs/roadmap/phase-4-validation.md#p4-043-assigned.

- Three failures seen once and not explained: `the_branch_selector_follows_the_repository` (Windows), the end status of the WebView window check (Linux), `an_agents_build_is_approved_from_the_agents_window` (Windows).

## Carried over from DS-016 (owner, 2026-12-27)

See /docs/docs/roadmap/docker-services-validation.md#ds-016-owner.

- Containers, networks and images that a run leaves when Sorite crashes: find them by their label at the next start and offer to remove them, never on their own.
- The password file of a registry sign-in that a crash interrupts: show that it goes, also when the same project is not opened again.
