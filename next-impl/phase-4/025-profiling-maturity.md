# P4-025 — Profiling maturity

**Task identifier:** P4-025. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P2.

## Objective

Extend profiling with memory and allocation views where runtimes support them, comparison, and persistent sessions.

## Relevant architectural context

Phase 4 spec 11. Phase 3 031–033 deliver CPU profiling per ecosystem and treat memory profiling as P2.

## Dependencies and prerequisites

Phase 3 031–033; P4-001.

## Existing implementation to inspect or reuse

Profiling core and providers; capture storage.

## Functional requirements

- Memory and allocation profiling for runtimes whose tools support it, per the P2 audit in Phase 3 037.
- Profile comparison with compatible-metadata checks.
- Persistent, named sessions with retention and deletion.
- Runtime diagnostics integration (counters, GC, threads) where available.
- Links from hotspots to source, tests and history.

## Architectural and integration requirements

- Reuses the shared result model; no profiler starts without an explicit action.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Captures are sensitive and local; never shared or sent to AI without explicit selection.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new sampling engines written by Sorite.

## Required automated and manual tests

- Real captures with known allocations per supported runtime.
- Malformed and huge captures.

## Measurable acceptance criteria

- Each runtime's supported profile kinds are listed in the matrices with evidence.

## Required documentation and ADR updates

- Compatibility matrices: profiling rows.

## Known risks and limitations

- OS attach permissions limit support; documented per platform.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: integration-testing, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-025 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(025): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: profiling sessions in the bottom dock; views as editor-workspace tabs (U14).**

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- **Memory Inspector:** snapshots, retained object graphs, allocation hotspots and GC information through the ecosystems' own tools (dotnet-gcdump/dotnet-counters, JFR, heaptrack/massif, tracemalloc), observed only; follows ADR 0088's P2 memory, allocation, GC and contention profiles.
- Contention profiles feed the **Concurrency Inspector** (observed contention).

## Amendment 2026-12-16: Phase 3 037 P2 deferrals (owner approved)

Approved by the owner at the Phase 3 037 final approval. These Phase 3 P2 requirements (031, 032, 033) were deferred here, not removed ([P2 coverage matrix](../../docs/docs/roadmap/phase-3-validation.md#037-p2)). Already delivered in Phase 3 and reused: the shared profile model with byte weights (`Unit::Bytes`) and V8 sampling heap profile import (037), CPU profiles for every ecosystem (031 to 033), comparisons refused across units.

**Requirements**

1. **Allocation profiling from a run configuration.** A profile kind (CPU or allocations) in profile run configurations and in the profiling contract (a new contract minor); Node `--heap-prof`, Python `memray` (where installed), JFR allocation samples. A provider that cannot record allocations refuses with the reason.
2. **JVM GC and allocations from Flight Recorder:** `jdk.ObjectAllocationSample` read as an allocation profile and GC pauses as a timeline, from the capture the JFR plan already records.
3. **.NET allocations, GC and runtime counters:** `dotnet-trace` GC providers, `dotnet-counters` and `dotnet-gcdump`, supervised and bounded like the CPU tools; missing tools say so (no installs).
4. **Heap retention:** V8 heap snapshots, Java `hprof` and `.gcdump` read with bounded parsers into a retained-size view (dominators, paths to roots), observed only.
5. **Native memory diagnostics:** `heaptrack` and Valgrind `massif` on Linux; other platforms report unavailable.
6. **Thread and contention profiling:** per-thread samples and JFR monitor/lock events shown as a thread timeline; capture formats without threads say so.
7. **Runtime counters** (GC counts, heap size, thread count, exceptions) where the runtime publishes them, sampled only while the view is open.

**Dependencies:** Phase 3 031 to 033 and 037; the native Profiler view (native frontend); P4-001. Item 1 precedes 2, 3 and 5.

**Acceptance:** a real capture with known allocations per supported runtime (Node, JVM, .NET, Python, native on Linux), mapped to source; malformed and oversized captures refused with reasons; heap snapshots bounded in memory and time; CPU, byte and count profiles never compared with each other; unavailable tools and platforms reported, never guessed; nothing runs or polls while the Profiler is hidden; captures stay local and are deleted with the profile.

## Amendment 2026-12-18: P4-001 reconciliation

Phase 3 032 deferred memory, GC and thread views for .NET and the JVM to this package (owner-approved).
