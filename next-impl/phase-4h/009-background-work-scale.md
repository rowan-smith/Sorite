# P4H-009 — Background work, indexing and search at scale, watcher efficiency

**Task identifier:** P4H-009. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P1.

## Objective

Verify and tune scheduling, cancellation, indexing, search and file watching on large repositories and long sessions.

## Relevant architectural context

Owner brief section 7. Coordinator and indexes come from Phase 4; the watcher has fixed budgets (2048 watched, 256 polled folders).

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

Index coordinator; watch.rs budgets; search service; background pools.

## Functional requirements

- Measure initial and incremental indexing, search and idle CPU on the large and monorepository workloads.
- Review priorities, yielding and cancellation latency under input.
- Tune watcher budgets and coalescing from measurements; assess recursive native watching where the OS provides it efficiently.
- Remove any polling found at idle.

## Architectural and integration requirements

- Bounds stay explicit; tuning changes defaults, not guarantees.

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

- No new index types.

## Required automated and manual tests

- Cancellation latency tests.
- Event-storm and overflow tests at scale.
- Idle activity assertions.

## Measurable acceptance criteria

- Input latency during indexing on the large workload is within the advisory budget or explained.
- Idle CPU after indexing completes returns to the idle baseline.

## Required documentation and ADR updates

- performance.md.
- architecture/indexing.md.

## Known risks and limitations

- Filesystem behaviour differs widely across platforms.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, concurrency-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-009 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(009): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Workloads include two concurrent agent runs with agent-owned test runs, measured over the whole process tree.

## Amendment 2026-12-17: Phase 3 advisory measurements not yet taken (owner decision, review MV-7)

The owner deferred the outstanding advisory measurements of Phase 3 039 to the Phase 4H packages. This package measures: file watcher, search and Git costs in a large mixed workspace. Advisory only, no numerical gate; VM and CI figures are labelled as such. This does not waive the physical-hardware verification, which is deferred to the end of Phase 5 (FINAL-000).

## Amendment 2026-12-17: language-server start under contention (MV-3)

Background builds, indexing and restores must stay within a bounded concurrency budget, so a starting language server is not starved. P4H-010 (amendment of the same date) owns the startup priority, the adaptive initialisation and the contention benchmark. This package provides the bounded background scheduling they rely on.

## Amendment 2026-12-19: adaptive indexing measurement and tuning (owner)

Comprehensive measurement and tuning of the adaptive, resource-aware indexing architecture established in P4-004 (see its 2026-12-19 amendment): CPU, memory pressure, interaction, battery and thermal inputs, priority order, idle versus interactive throughput, hysteresis and fairness (no oscillation, no starvation), and coordination with language services, builds, tests and debugging. Advisory numbers recorded with environment; no numeric CI gate.

## Carried from P4-005 (2026-12-19): index store size and the text index default

The text index (P4-005) is opt-in because its store file measured 1.2 to 5.7 times the source; on the largest entry the live entries were about 60% of the source and the rest was free pages left by the build's many small writes (a compacted copy was 43% smaller). Decide when and how the store compacts (redb compaction needs exclusive access, so it fits a coordinator restart or close), reduce postings size where cheap (forward entries, block encoding), measure again on the corpus including the manually fetched large entries, and revisit the `search.text_index` default with those numbers. Also time Quick Open from complete listings against the walk on the large entries (P4-005 tested the path but did not time it).

## Carried from P4-006 (owner, 2026-12-19): symbol index and the indexing foundation

The owner approved the direction of ADRs 0099 to 0101 at the P4-006 checkpoint and asked that these carried requirements stay with this package (ledger /docs/docs/roadmap/phase-4-validation.md#p4-006-follow-ups):

- **Store compaction** (above), now also for the symbol index (0.2 to 0.33 KiB a declaration including free pages).
- **Cross-platform resource signals**: memory pressure, battery and thermal readings exist on Linux only (P4-004); Windows and macOS readings, or a recorded reason why not.
- **Adaptive worker and cache tuning**: the coordinator's constants (quiet window, dwell, batch sizes) and the symbol lookup's bounds (20,000 matches, 2,000 results), measured on the corpus.
- **Large-workspace lookup scalability**: a symbol lookup reads every stored declaration (25 to 30 ms for 83,000 on the VM). Measure on the manually fetched large entries and add a name-ordered family if a workspace with hundreds of thousands of declarations misses the interaction budget.
- **Memory reclamation**: closing a store returns memory to the allocator but not to the system on glibc (ADR 0100); measure resident size over open, index, close cycles.
- **Measured interaction latency**: first frame and typing while the symbol index builds on the large entries, native app, compared with the index off (P4-006 recorded a VM spot check).

## Amendment 2026-12-20: project model costs (owner decision at the P4-010 checkpoint)

Measure and bound project model rebuild costs at scale (P4-007 measured 11.9 ms for 4,096 projects on a VM; rebuilds happen on discovery, restarts and toolchain choices), and decide whether evaluated models (ADR 0104) are cached across restarts. P4-010 does not persist them.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Include P4-035 recommendations in large/multi-root dependency churn workloads. Measure event coalescing, affected-project recomputation, cancellation, cache/output/queue bounds and idle CPU; assert no per-extension recursive scans, polling or stale result publication. Reuse project/index invalidations.

## Amendment 2026-12-23: verified hybrid intelligence

Correct the Stage 1 discovered 10 s whole-solution reference timeout in shared LSP scheduling: operation-specific budgets, cancellable progress, partial results when supported, safe equivalent-request coalescing, bounded queues/backpressure, revision/context/generation protection. Test slow queries, cancellation/retries and supersession; avoid repeating expensive work, never globally raise all deadlines. Compare native/provider paths on matched correctness coverage, latency, cancellation waste and activation; retain authoritative fallback. See /docs/docs/architecture/adaptive-hybrid-intelligence.md.

### Reference search deadline: finding and design (ADR 0108 stages 1 and 2)

**Finding.** `TimeoutPolicy::timeout_for` gives every request 10 s except starting, commands and extension queries (60 s). The first whole-solution reference search for a widely used type needs 28 to 36 s on Newtonsoft.Json with either C# server. Sorite cancels it at 10 s, the person asks again, and the server starts over: three to six searches and up to 59 s for one answer.

**Design to implement and measure here.** Extend `TimeoutPolicy` and the LSP manager; add no second scheduler.

| Request | Class | Deadline | When it passes |
|---|---|---|---|
| Hover, completion, signature help, inlay hints, selection ranges | Interactive | 10 s, as today | Cancel; the answer has lost its use |
| Definition, outline, highlights, diagnostics | Navigation | 10 s once the project has loaded | Cancel and say so |
| References, implementations, hierarchies, workspace symbols, rename preparation | Search | None by itself; the person cancels | After 10 s show that it is still running, with Cancel |
| Background readers (exports, index facts) | Background | 60 s | Cancel; asked again only when the project's generation changes |

- **No repeated work:** an equal request (same operation, document revision, position, context and server generation) joins the one in flight. A repeat never cancels and restarts it.
- **Priority:** a search never blocks the interactive class. At most two searches and two background requests run in one server at a time; the rest wait in a bounded queue, and the oldest background request is dropped first.
- **Progress:** ask for `partialResultToken` where the server declares it, and show partial results as incomplete until the last one arrives.
- **Protection:** a late answer still passes the revision, generation, context and permission checks. An edit cancels only requests that depend on the edited text; a search that finishes for older text is shown as stale, not as current.
- **Unresponsive server:** without a deadline, liveness comes from an interactive request that passes its own deadline while a search runs. Then the person is offered a restart; Sorite does not restart by itself.

**Evidence to collect.** Time to the first and complete reference list, server CPU spent on cancelled searches (before and after), interactive p95 while a search runs, and queue bounds under repeated requests, on the medium corpus with both C# servers.

## Amendment 2026-12-23: change impact maturity and differentiation work off the owner thread (owner decision at the P4-034 checkpoint)

Source: owner decision 2026-12-23 (/docs/docs/roadmap/phase-4-validation.md#p4-034-owner). Change impact analysis stays experimental and off by default; separate owner approval is needed before it is enabled by default.

- **Change impact:** reuse the shared symbol index, project graph and the verified hybrid intelligence architecture. Progressively replace name-based matching with verified symbol relationships and compiler-backed evidence. Distinguish confirmed dependencies, approximate relationships and potential behavioural impact. Investigate alias resolution, re-exports, overloads, dynamic dependencies and framework relationships. Establish independently reviewed impact fixtures beside the historical co-change proxy (P4-030 measured precision 8.9% on Flask and 7.4% on axum). Measure precision, recall, latency and resource use for every supported language. Carry the text-index postings prefilter (P4-030).
- **Owner and UI threads:** citation checks read closed files on a worker and architecture graphs take their groups from the worker's rules since the P4-034 checkpoint. Remaining owner-thread work: building the unit graph for a boundary check (in memory, bounded by the unit and edge limits), one existence check of the rules file per root per model generation, and citation policy checks (in memory, one directory check per cited path). Measure these at scale, set explicit bounds where missing, and add regression tests that fail on owner-thread file reads.

## Amendment 2026-12-24: indexing memory (owner)

Source: ledger extension-management-validation.md#em-016-owner and #em-015-memory. Let the symbol index reuse the open document's syntax tree when the revision matches (never a tree of another revision), avoid parsing the same text twice and its temporary allocations, and review how long indexing workers live and what they keep. Verify the same declarations with and without reuse.

## Amendment 2026-12-25: parse ownership and performance safeguards

For the EM-015 duplicate parse (900 KB Rust file, about 35 MiB editor tree, core peak live heap rising 42 to 65 MiB), prefer reuse of immutable exact-revision syntax or derived symbol facts under existing document/syntax ownership and incremental index contracts, including P4-034B. Match canonical identity, content/snapshot revision, grammar/provider/version and context; never persist unsaved overlay content as disk index facts. No mutable tree shared across workers, stale/cancelled publication or editor blocking. If reuse is unsafe or too costly, evaluate bounded long-lived workers, incremental parsing and allocation lifetime; do not retain full trees merely to avoid parsing. Differential fresh-parse correctness, concurrent edits/close/reopen, generation, cancellation and reclamation tests; measure actual parse counts, heap peak, retained PSS, worker churn, indexing throughput and interaction latency. Profile workspace switch/first VCS owner-thread costs using existing invalidations. Coordinate allocator comparison with 006.

## Amendment 2026-12-25: agent text search on a large folder

Found by using Sorite on its own repository ([ledger](/docs/docs/roadmap/phase-4-validation.md#persistent-cli)): `sorite.search_text` walks files and stops after 32 MiB, before it reached the end of this repository, although the text index knows which files can match. Answer from the index where it is current, keep the bounds, and let the caller limit the search to a folder.

## Amendment 2026-12-26: carried from AG-019 and AW-014 (owner)

Source: /docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner, /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.

- Opening **Agents & Skills** at its limit hands 512 folders to the file watcher in one turn of 18 ms on the owner thread. Register them in batches.

## Measured by P4H-001 (2026-12-27)

Ledger: /docs/docs/roadmap/phase-4h-validation.md#p4h-001. Workloads: tools/perf/workloads.toml.

- The index starts a new set of threads for each batch, and gives way only to input in an editor: not to terminal output, a search or a language server that starts.
- The first index of Arrow takes 3.8 s (954 files a second), and a changed file is indexed 104 ms after it was written, 100 of them the watcher's wait.

## Measured by P4H-003 (2026-12-27)

- Ten idle seconds with one file open cost 1.5 % of a processor and seven frames (workload `idle`, software rendering).
- With 5,000 files opened a few seconds ago, three idle seconds cost 0.47 s of processor time, after a second under 20 ms (`sorite-perf --corpus`, step `idle`). Find out what starts so late.

## From P4H-004 (2026-12-27)

- Measure when the recommendations of extensions are ready after a start and after a folder opens, with and without stored project facts, apart from the first picture and the first key (amendment of 2026-12-23, owner).

## Owner decisions of 2026-12-28

Binding: /docs/docs/roadmap/phase-4h-validation.md#p4h-008-owner.

- Test the dropping of syntax trees (P4H-007) with several large documents switched and edited again and again. Measure what building them again costs and how memory churns. No answer may become wrong.
- With jemalloc, parsing a 900 KB file in the background after a key took longer: 7.6 instead of 5.2 ms (p95) with the preloaded library, 4.9 instead of 4.1 in the integrated build (P4H-006). Find the cause.

## Read before the start (2026-12-28)

- **Every symbol lookup parses every unsaved file again.** `declaration_lookup` (`indexing/mod.rs`) copies the text of each on the owner thread, and `DeclarationLookup::run` parses it, for each letter typed into the search. The editor has a tree of the same revision.
- **A saved file is parsed again by the index** (`declarations()` in `ide-languages`), which is the duplicate parse of EM-015.
- `declarations()` always begins with a parse. A second entry point that takes a tree would serve both. A tree may be used only for the grammar and the revision it was made from, and for the index only if the text on disk is that revision.
- `relations.rs` has an overlay of its own with the same pattern. `index_batch` starts new threads for each batch.
