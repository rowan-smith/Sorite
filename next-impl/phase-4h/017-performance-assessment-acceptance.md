# P4H-017 — Full performance assessment and Phase 4H acceptance

**Task identifier:** P4H-017. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P0.

## Objective

Produce the comprehensive performance assessment and stop for owner review.

## Relevant architectural context

Phase 4H spec 8 and 12.

## Dependencies and prerequisites

All Phase 4H packages complete or deferred by the owner.

## Existing implementation to inspect or reuse

All Phase 4H data.

## Functional requirements

- Rerun the full suite on the final build.
- Before and after comparisons for every adopted change and a record of unsuccessful experiments.
- Native hardware results where available.
- Resource breakdowns per workload.
- Functional, security and accessibility regression results.
- Updated advisory budgets.
- Architectural recommendation, remaining limitations and outstanding decisions.
- Experimental archives from the acceptance commit.

## Architectural and integration requirements

- Numbers are reported with environment and never extrapolated.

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

- No further optimisation.

## Required automated and manual tests

- Full CI on all platforms; the complete benchmark suite.

## Measurable acceptance criteria

- Every final deliverable of spec section 12 is present.

## Required documentation and ADR updates

- performance.md.
- Ledger acceptance report.
- remaining-roadmap.md status.

## Known risks and limitations

- Missing hardware leaves gaps that must be stated.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, documentation, code-review.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-017 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(017): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** End of Phase 4H. Phase 5 does not start without the owner's approval. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The assessment reports the unified UI's cost over time: the UI-001 baseline, each checkpoint and the post-Phase 4 build, as the before-and-after comparison U24 requires.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). The assessment includes the agentic workbench measurement plan (/docs/docs/roadmap/agentic-workbench-assessment.md#5-measurement-plan-advisory) and AW-013's results.

## Amendment 2026-12-17: physical-hardware parts deferred (ADR 0098)

Standing owner decision ([ADR 0098](/docs/docs/adr/0098-verification-policy-and-frontend-roles.md)). The physical-machine and owner-run parts of this package's acceptance move to the final Phase 5 production qualification checkpoint (FINAL-000). This package closes on its automated and CI evidence (CI runners and virtual machines, labelled as such). The deferred parts are deferred, not waived.

## Amendment 2026-12-25: EM-016 follow-up

Include a separate EM-016 regression-disposition table: matched idle/large-file memory, live versus retained allocations, duplicate parsing, startup/first frame, workspace switching and first VCS action. Compare independent candidate and combined results against the retained baseline with variation, trade-offs and platform limits; identify unresolved regressions and owner decisions rather than assuming savings. Confirm no semantic regressions, removed useful features, new unsafe exception or unapproved allocator/default changes. Reference P4H-018 deterministic/model evidence separately; do not claim agent productivity or block Phase 4H solely on unavailable/unauthorised model evaluations.

## From P4H-010 (2026-12-28)

- Native and provider answers on matched questions, with memory of the whole tree and independent checks of correctness (verified hybrid intelligence, 2026-12-23).
- One setting at a time for servers other than rust-analyzer, and modes such as Economy, Adaptive and Full (analyser feature ownership, 2026-12-23). For rust-analyzer: /docs/docs/roadmap/phase-4h-validation.md#p4h-010-rust.
- csharp-ls misses references of other target frameworks on Windows; compare a second server for more languages than C#.
- csharp-ls starting beside builds on Windows, now that builds give way and a server at work may start for up to 300 s.
- Default of `experiments.servers_load_less`: owner decision.

## From P4H-011 (2026-12-29)

- What a profiler or a counter collector adds to the program it watches, and what several shown monitor views cost.
- What the catalogue of recommended extensions costs, and the memory of the agents' and skills' pages after they are closed.

## From the owner's decisions of 2026-12-31

- The text index, on by default since then (/docs/docs/roadmap/phase-4h-validation.md#p4h-009-default): cost of building it cold, search with it warm, processor time, size on disk, and how the editor answers meanwhile.
- What P4H-019 found, and what of it is still open.
