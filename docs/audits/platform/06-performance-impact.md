# 06. Performance impact

- Audit: Platform Architecture and Extensibility Audit (cross-cutting)
- Pinned commit: `31db36cf45f9bdaf9911dc76a7c47f4102c9c910` (branch `claude/project-thread-yyz7ay`)
- Method: read-only. **No benchmark was run for this audit.** Every number below is quoted from the repository's own measurement pages and is labelled with its source. Those measurements were taken in a container with software rendering and are advisory ([AGENTS.md](../../../AGENTS.md): no numeric threshold is a gate). Statements about the cost of options that do not exist yet are reasoning, not measurement, and say so.

## Answer first

The architecture changes this audit recommends are cheap at run time if they follow one rule: **nothing new sits on the typing path**. Registries are start-up tables; typed events replace work the session host already does and should lower idle and per-job cost; one cancellation type and one access check are a few branches per request.

The expensive decision is the extension execution model, and it is constrained hard by a budget that is already exceeded: the default WebView build idles at about 249 MiB against a 150 MiB objective. There is no idle headroom for an always-on runtime of any kind. Whatever is chosen must cost nothing until used and must stop when idle, as language servers do today.

## Budgets and where the build stands

| Objective | Measured | Source |
|---|---|---|
| Idle memory, whole process tree: under 150 MiB (about 200 MiB at first) | WebView 249 MiB (host about 108, web process about 122, network process about 22); egui 103 to 105 MiB | [phase-2-5h.md](../../docs/roadmap/phase-2-5h.md) |
| WebKit's fixed floor before any Sorite script | about 233 MiB and about 330 ms | [ADR 0029](../../docs/adr/0029-frontend-roles-after-phase-2-5h.md) |
| Warm start under 300 ms | egui 89 to 114 ms to first frame; WebView about three times egui | [performance.md](../../docs/performance.md), phase-2-5h.md |
| Typing to frame p95 under 25 ms | Core keystroke 0.21 ms at 100 KB and 3.5 ms at 900 KB, almost all incremental reparse | performance.md |
| Language servers | rust-analyzer about 570 to 620 MiB, csharp-ls about 260 MiB, Pyright about 120 MiB; 97% of a mixed footprint; back to 10 to 20 MiB after idle shutdown | performance.md |
| AI service | under 2 MiB added; keystroke while streaming 0.043 ms | performance.md |
| Core alone, workspace open, no documents | about 7 MiB RSS | performance.md |

Reading: the core is small and fast. Memory is dominated by WebKit and by language servers. The core's own cost is not where the budget is lost, so platform infrastructure inside the core can be afforded; additional processes and runtimes cannot be afforded at idle.

## Findings

### P-1. The typing path is direct and must stay that way (strength, guardrail)

An edit is a method call on the owner thread into `ide-text`, followed by an incremental reparse on a worker with a keystroke parse budget ([lazy-loading.md](../../docs/architecture/lazy-loading.md)). No registry, event dispatch or provider call is involved, and decorations are computed for visible lines only with caps (2,000 per provider, lines over 4,096 characters skipped).

Guardrails for everything in 02 to 04:

- No extension or AI callback runs synchronously in `Ide::edit` or the replica update path.
- Consumers observe edits after the fact, by revision, through the bounded change feed (`crates/ide-core/src/replica.rs`: 4,096 entries or 4 MiB per document, 16 MiB total).
- The `DecorationProvider` trait takes `&Document` and runs in the paint path (`ide-core/src/decorations.rs:48`). It is safe for built-in regex rules. It must not become the contract for extension-computed decorations; those should be pushed asynchronously per visible range and revision, as LSP diagnostics and semantic tokens already are.

### P-2. Fingerprint polling in the session host costs work on every job (P1)

`Owner::pump` runs after every job and wake (`session-host/src/owner.rs:595`). It calls sixteen `report_*_changes` functions. The diagnostics check hashes every diagnostic message of every open document and walks the problems list (`session-host/src/diagnostics.rs:239`), although only when the core reported `Changed`. The semantic fingerprint is recomputed on every pump.

This cost was not measured here, and 2.5H found the bridge acceptable. Two properties still make it worth fixing:

- it grows with every subsystem (Phase 3 added eight VCS and history reporters);
- it grows with open documents and diagnostics, which is the wrong direction for large workspaces.

Core-emitted typed events (04 D-2) replace recomputation with a flag set at the point of mutation. This is the one recommendation in the audit expected to reduce steady-state work. It should be confirmed with the existing bridge workloads (`apps/desktop-web/src/perf/`, `tools/perf`).

### P-3. One owner thread serialises everything (P2 now, P1 once extensions or agents issue queries)

All state is owned by one thread; every frontend request is a boxed job on a 256-slot queue (`CHANNEL_CAPACITY`). This is simple and race-free, and heavy work already leaves the thread (file I/O, scans, VCS, syntax, LSP).

The risk is new callers. An agent or an extension issuing many read-only queries competes with typing for the same thread. The existing answer for the frontend is `Busy` and back-off. For background consumers the design should add:

- per-caller rate and concurrency limits at the registry;
- snapshot-based reads for bulk queries, so the owner thread only hands out an immutable snapshot (the rope makes this cheap: `TextSnapshot` is already used for saves and parsing) and the work happens elsewhere;
- priorities so that user input is never queued behind a background query.

No change is needed until such callers exist; the contracts should simply not assume synchronous access to `Ide`.

### P-4. Eager start-up work is small today and will grow with contributions (P2)

`Ide::new` (`crates/ide-core/src/session.rs:551-700`) does the following before a window can use the session: loads settings, profiles and trust; parses five bundled manifests and scans the user extension folder; builds the language and provider registries and the command registry; searches `PATH` for Git; starts the syntax worker, the structured-document worker and the three background workers; creates the watcher state.

Measured session creation plus opening a 500-file workspace is 0.17 ms median (performance.md), so none of this is a problem now. The pattern to watch:

- **All active extensions contribute at start-up.** For data this is cheap. With activation events (02 B-6), an extension that is not needed costs a manifest parse and nothing else.
- **Worker threads start before they are needed.** Five idle threads cost little memory but set the precedent; the language-service manager already shows the lazy form.
- **`find_git` at construction** is a synchronous `PATH` walk. On slow or network paths this is start-up latency. It could be deferred to the first repository probe.
- Tree-sitter grammars already compile lazily on first use.

### P-5. Duplicate state is bounded and deliberate, with one exception to watch (P2)

| State | Copies | Assessment |
|---|---|---|
| Document text | Core rope (authoritative); CodeMirror document in the page; the language server's copy | Inherent to a WebView editor and to LSP. 2.5H measured 592 MiB after opening 100 documents before hardening and 412 MiB after. A native editor view, if the feasibility work succeeds, removes the page copy. |
| Syntax tree | About 40 bytes per source byte, capped by the 1 MiB syntax limit | Bounded by policy. |
| Change feed for replicas | Up to 16 MiB total | Bounded. A second consumer (AI or extensions) should share this feed, not add another. |
| Diagnostics | Core per document; fingerprints in the session host; rendered copy in the page | Removed in part by P-2. |
| View models | Core state, then a wire struct per feature in `session-host` (11,649 lines of mostly conversion), then TypeScript models | Allocation per read. Acceptable; it is the price of the process boundary. |

No unbounded cache was found in the areas inspected. This was not a full allocation audit.

### P-6. Cost model of the extension execution options (reasoning, not measurement)

| Option | Idle cost when unused | Idle cost when active | Per-call cost | Start-up cost |
|---|---|---|---|---|
| Declarative | Manifest parse | None | None (data interpreted by the core) | Negligible |
| Declared protocol adapters | None | One process per adapter; for language servers this is already the dominant memory term (120 to 620 MiB measured for the three bundled ones) | JSON-RPC round trip, already used for all semantics | Process spawn and initialise (35 ms to 0.76 s measured for the bundled servers) |
| Out-of-process extension host | None if started on demand | Baseline of the host's runtime per process. Unmeasured; depends entirely on the runtime chosen and on whether extensions share a host | Serialisation plus a context switch per call; unsuitable for per-line or per-keystroke calls | Process spawn plus runtime initialisation |
| WebAssembly in process | Runtime linked into the binary (binary size and some start-up relocation even when unused, unless loaded lazily) | Per-instance linear memory plus compiled code | Near function-call cost for simple values; copying for strings and buffers | Module compilation, or a compiled-module cache on disk |
| Script in the workbench page | None extra while the WebView exists | Shares the page's heap, which is the most constrained budget in the system | In-page call; no IPC | Script evaluation |

What can be said without measuring:

- **Sharing versus isolation is the main memory trade.** One host per extension isolates faults and multiplies baselines. A shared host is cheap and lets one extension stall the rest.
- **The WebView page is the worst place to add memory.** It is already the largest and least controllable term.
- **The binary has grown** from 94 MiB to 125 MiB between the baseline and Phase 2 (performance.md). An embedded runtime adds to this and to cold start; the effect on warm start is unknown.
- **Chattiness decides latency more than the runtime does.** The shape rules in 02 (coarse-grained, per visible range, asynchronous) matter more for performance than the choice between a process and WebAssembly.

What must be measured before choosing (proposed content of the P4-036 evaluation):

1. Idle whole-tree memory with zero, one and ten trivial extensions loaded, for each candidate.
2. Cold and warm activation time of one extension.
3. Round-trip latency for a small call and for a 64 KiB payload.
4. Typing latency with an extension that subscribes to document changes and computes decorations for the visible range.
5. Recovery time and core impact when the extension hangs or crashes.
6. Binary size and start-up time of the IDE with the runtime linked but unused.

These should run through the existing drivers (`tools/perf`, the WebView workloads) on physical hardware, which the roadmap already lists as an open owner decision.

### P-7. Build performance (P2, unmeasured)

From 01 A-9: two workspaces compile the core twice; all grammars and ecosystems build unconditionally; dependencies are optimised in debug builds; three fake servers build with the workspace. ADR 0042 plans to measure build times in 013D and 013E. Recommendations for that measurement:

- record clean and incremental times for a one-line change in an ecosystem provider, in `ide-core` and in `ide-text`, for both workspaces;
- record them before the extraction, so the split's effect is known and not assumed;
- consider a shared target directory or a single workspace with the WebView crates behind a feature or a `default-members` exclusion, which the root manifest's comment says was avoided so that CI need not install WebKitGTK. This is a trade-off for the owner, not a clear win.

### P-8. Cost of the recommended platform contracts

| Recommendation | Run-time cost | Notes |
|---|---|---|
| Registries with first-party registration (04 D-1) | Built once at start-up; a hash lookup per command or tool invocation, replacing a string `match` | Start-up cost proportional to the number of registrations; should be confirmed to stay within the current session-creation time |
| Core typed events (04 D-2) | One flag or small set insertion per mutation; removes fingerprinting | Expected net reduction |
| One cancellation type (04 D-3) | None | |
| Access classification and caller identity (04 D-4) | A few comparisons per registry call; none on the typing path | |
| Plain-data proposal model (04 D-6) | One conversion at the LSP edge, already performed today | |
| Subsystem ownership inside the core (01 A-2) | None at run time | Compile-time and review benefit |
| Ecosystem crates (ADR 0042) | None at run time, as the ADR states | Build-time effect to be measured |
| Generic bridge calls (04 D-9) | Neutral; fewer commands, same payloads | |

None of these needs an asynchronous runtime, a new thread or a new process.

## Summary of findings

| Id | Finding | Priority |
|---|---|---|
| P-1 | Typing path is direct; keep contributions off it | Strength, guardrail |
| P-2 | Fingerprint polling grows with subsystems and documents | P1 |
| P-3 | Single owner thread will need limits and snapshot reads for background callers | P2, P1 with extensions |
| P-4 | Eager start-up is cheap now; needs activation events before code-bearing extensions | P2 |
| P-5 | Duplicate state is bounded; share the change feed | P2 |
| P-6 | No idle headroom for an always-on runtime; choose by measurement | P0 input to the runtime decision |
| P-7 | Build cost unmeasured; double compilation | P2 |
| P-8 | Recommended contracts are cheap and off the hot path | Context |
