# P4H-006 — Memory allocator evaluation

**Task identifier:** P4H-006. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P1.

## Objective

Run a controlled comparison of the platform allocators with mimalloc and any other justified candidate, and adopt a replacement only on measured benefit.

## Relevant architectural context

Phase 4H spec 3, approved controlled experiment. 004K found about 60 MiB of freed glibc arena memory retained by the host after large files; mimalloc was deferred until concurrent workloads existed.

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

phase-2-5-feasibility.md 004K memory section; memory_cycles.py; host and worker allocation patterns; deny.toml.

## Functional requirements

- Build variants selectable at build time only.
- Workloads: large documents, indexing, semantic analysis, workspace close and reopen cycles, long sessions, multi-threaded stress.
- Metrics: total, peak and retained process memory, fragmentation indicators, allocation throughput, contention, CPU and interaction latency.
- Per-platform results, since each OS allocator differs.
- Licence, maintenance, unsafe surface and cross-platform correctness review of each candidate.

## Architectural and integration requirements

- At most one allocator choice per platform is shipped; no runtime switching.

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

- No arena tuning through unsafe code without a written argument.

## Required automated and manual tests

- Full test suites under each variant on each OS.
- Long-run memory cycles.

## Measurable acceptance criteria

- A decision per platform with data: adopt, keep default, or defer, including rejected alternatives.

## Required documentation and ADR updates

- Ledger evaluation section.
- Proposed ADR if a replacement is adopted.
- dependencies.md.

## Known risks and limitations

- Gains on Linux may not transfer to macOS and Windows.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, rust-engineering.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-006 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(006): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unsafe policy (ADR 0064, UP-008)

- Measure on the native workbench (ADR 0044), not the retired WebView host numbers.
- Candidates in this order: allocate less on the large-document paths; `GLIBC_TUNABLES` set by the Linux launchers and stripped from supervised child environments; a replacement global allocator (mimalloc, normal dependency review); only then `mallopt`/`malloc_trim` as register entry E-05.
- E-05 is proposed to the owner only with ADR 0064 section 8 evidence: committed reproducible benchmark, safe baseline in the same run, p50/p95, and memory in each platform's own metric (PSS from `smaps_rollup` on Linux, private bytes and peak working set on Windows, physical footprint on macOS), never PSS where it does not exist, no regression in typing latency or startup, and a margin over the safe options that justifies the `unsafe`.
- Results are advisory and never a CI gate.

## Amendment 2026-12-24: controlled allocator comparison (owner)

Source: ledger extension-management-validation.md#em-016-owner. Compare glibc configurations (arena count, trimming), mimalloc and other justified alternatives under the P4H-001 workloads: throughput, contention with concurrent workers, input latency, peak and retained memory, and reclamation after indexing. Do not assume that one arena or another allocator is better. Known point: `MALLOC_ARENA_MAX=1` took the core from about 65 to 52 MiB; its cost under concurrency is unmeasured. ADR 0064 approval is still needed for unsafe allocator integrations (E-04, E-05).

## Amendment 2026-12-25: allocator experiment detail

Include EM-015 repeated 900 KB syntax/decorations workload: PSS up to 241 MiB, live heap returning to about 5 MiB; single-arena runs 82–98 MiB. The measured trim experiment reclaimed 11–14 MiB, not an approved production path. Follow UP-008 order: reduce duplicate allocations/worker churn first (009), compare default glibc and safe launcher-scoped arena settings, mimalloc and justified alternatives; trim only subject to ADR 0064. Measure with and without parse reuse to separate effects; p50/p95/p99 input/query/frame latency, throughput, contention, peak and retained memory, long-run cycles and cleanup. PSS alone is not leak evidence; Linux gains are not transferable by assumption. Preserve child-environment scrubbing and owner-reviewed production defaults.

## Measured by P4H-001 (2026-12-27)

Ledger: /docs/docs/roadmap/phase-4h-validation.md#p4h-001. Workloads: tools/perf/workloads.toml.

- With a folder open, 46 of the 57 MiB since Phase 3 came between `aa3c4b68` and `ab353cfe`. Most of it is free memory that the process keeps.
- Without a folder, the 5 MiB of heap between the same builds are the area the C library gives a new thread: with `MALLOC_ARENA_MAX=1` both builds have 37.8 and 37.9 MiB.
- An icon pack that was chosen and left keeps 4.9 MiB, with its tables and pictures empty (workload `icon_packs`, P4H-002).
