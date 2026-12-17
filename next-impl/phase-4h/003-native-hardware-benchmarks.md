# P4H-003 — Native hardware benchmarking

**Task identifier:** P4H-003. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P0.

## Objective

Obtain or prepare reproducible physical-hardware results on Windows x64, macOS Apple Silicon, macOS Intel where available and Linux x64.

## Relevant architectural context

Phase 4H spec 9. No result so far comes from a physical machine; advisory budgets need real values.

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

native-benchmarks.md and native_bench.py; development archives workflow.

## Functional requirements

- A one-command benchmark kit run from a development archive, producing a result bundle with hardware, display resolution, refresh rate, GPU, memory and OS details.
- Coverage of startup, idle and active memory, CPU, input latency, frame pacing, indexing throughput, semantic latency and reclamation.
- A submission and review procedure for bundles from the owner's or contributors' machines.
- Results recorded per machine class; VM results are never extrapolated to hardware.

## Architectural and integration requirements

- The kit sends nothing anywhere; bundles are files the person chooses to share.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Bundles contain no source text, paths are relative or hashed, and the content is listed before saving.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No hardware purchases or paid device farms.

## Required automated and manual tests

- Kit dry run on the VM and on hosted runners for each OS.

## Measurable acceptance criteria

- Results exist for every platform where hardware was available, and the others are listed as outstanding with the kit ready.

## Required documentation and ADR updates

- development/native-benchmarks.md.
- performance.md hardware section.

## Known risks and limitations

- Depends on hardware access that only the owner can arrange.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, cross-platform-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-003 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(003): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-17: physical-hardware parts deferred (ADR 0098)

Standing owner decision ([ADR 0098](/docs/docs/adr/0098-verification-policy-and-frontend-roles.md)). The physical-machine and owner-run parts of this package's acceptance move to the final Phase 5 production qualification checkpoint (FINAL-000). This package closes on its automated and CI evidence (CI runners and virtual machines, labelled as such). The deferred parts are deferred, not waived.
