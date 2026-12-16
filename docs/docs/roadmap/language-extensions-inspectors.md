---
title: Language extensions and engineering inspectors
---

# Language extensions and engineering inspectors

- Requested by the owner on 2026-12-16 ("Sorite — Language Extensions and Engineering Inspectors").
- Audited at `2bdee650` on `claude/project-thread-yyz7ay`, with the native frontend branch `claude/project-thread-i1tcbp` at `cf59b78c` read for the native views. Work happens on the Phase 3 branch itself (owner instruction, 2026-12-16), alongside the Phase 3 queue (at 037) and the native frontend queue (NF-027/028).
- This page is the readiness audit, the plan and the implementation ledger. Deferred items are written into the existing roadmap packages (owner instruction, 2026-12-16), listed in [section 9](#9-roadmap-integration). No separate queue is created.

## 1. What exists today (verified in the code)

| Infrastructure | Where | What it gives these features |
| --- | --- | --- |
| Bundled declarative extensions, manifest format 5, compiled-in providers bound by contract | `crates/ide-extensions`, `crates/ide-core/src/session.rs` (`BUNDLED_EXTENSIONS`), ADRs 0055, 0070-0072, 0078 | A new language extension needs a manifest, an optional crate under `extensions/<category>/<name>` and one aggregation line |
| Language registration (id, file extensions, icon, file classification) | `LanguageContribution` in `crates/ide-extensions/src/manifest.rs` | Recognising `.sql` files needs no code |
| Tree-sitter highlighting, compiled-in grammars only | `crates/ide-languages/src/syntax.rs` (`GrammarId`, 13 grammars) | A new grammar is a change to the shared language registry crate; there is no grammar contribution point (P4-035) |
| Embedded highlighting | `syntax.rs` `markdown_injections` | Markdown fences and front matter only, hard-coded; no general injection contract |
| Diagnostics, outline, folding, completion and hover without a language server | `crates/ide-languages/src/structured`, `crates/ide-core/src/supporting.rs` (ADR 0043) | Core-owned and limited to JSON, JSONC, YAML, TOML, Markdown and line formats. **No contract lets an extension contribute in-process analysis.** Extension languages get these only through a language server |
| Language servers and declared adapters | `ServerProvider`, `crates/ide-core/src/declared_adapters.rs` (PF-014) | The only extension route to diagnostics, completion, symbols, folding and formatting |
| JSON Schema validation, completion and hover; bundled catalogue | `crates/ide-schemas`, `structured/schema.rs` | Drafts 4 to 2020-12 subset; no `$dynamicRef`; no OpenAPI schema bundled |
| Artifact inspection: provider contract, bounded inputs, inspection tree, symbols, read-only virtual documents, search, source anchors, native view | `crates/ide-artifacts`, `crates/ide-core/src/artifacts.rs`, native `artifact.inspect` command | Any file can be inspected by the first provider whose `sniff` accepts it; offline documents such as saved execution plans fit without new infrastructure |
| Compiler listings and disassembly | Phase 3 022-025: .NET metadata and IL (`extensions/languages/dotnet/src/assembly`), JVM class files (`extensions/languages/java/src/bytecode`), native assembly, LLVM IR and MIR (`ide-artifacts-native`), Python bytecode, JavaScript generated code and source maps | Most of the Compiler Inspector already exists |
| Debugger (threads, stacks, variables, child sessions) | `crates/ide-debug`, ADR 0066 | Runtime views for async and concurrency must build on this |
| Profiling (CPU profiles; memory, allocation, GC and contention are P2) | ADR 0088, Phase 3 031/032 | Memory and contention inspectors wait for those P2 items |
| Commands | single command path, manifest `contributes.commands` (insert-text actions only for declarative extensions) | Contextual inspector actions on non-file subjects need ADR 0080 subject contexts |
| Workspace tabs for non-file content | ADR 0080 (accepted in principle, **nothing implemented**), AW-002 | Inspector tabs wait for AW-002 |
| Comment toggling | **not implemented** in either frontend; no comment-token field in language contributions | SQL commenting waits for P4-023 |
| Database connections | P4-028/029 **gated on owner approval**; nothing implemented | Every connection-bound feature waits |
| Roslyn semantic access | csharp-ls over LSP only; no Roslyn analysis host | LINQ, DI, async and ORM static analysis cannot be compiler-backed today |

## 2. Capability and dependency matrix

Categories: **A** implement now; **B** partial now; **C** deferred pending named infrastructure; **D** needs investigation or owner approval. Complexity: S, M, L, XL.

### 2.1 SQL language extension (`sorite.sql`, `extensions/languages/sql`, crate `ide-lang-sql`)

| Capability | Cat. | Reuses | Missing | Unblocked by | Cx |
| --- | --- | --- | --- | --- | --- |
| Recognise `.sql` files as SQL (language id, icon, classification of `migrations/*.sql`) | **A** | manifest format 5 | none | done (ledger) | S |
| Syntax highlighting (and SQL fences in Markdown for free) | **D** | `GrammarId`, highlight cache | grammar dependency | owner decision D-2 (binary size) | S once approved |
| Dialect-aware parsing and syntax diagnostics | **D** | diagnostics store, structured-service pattern | in-process analyser contract | D-1 | M |
| Keyword and function completion (per dialect) | **D** | completion model | same contract | D-1 | M |
| Formatting | **D** | edit transactions | same contract; formatter dependency | D-1 | M |
| Statement navigation, document symbols, folding | **D** | outline, folds | same contract | D-1 | M |
| Commenting and indentation | **C** | none | comment toggle command, comment and indent rules in language contributions | P4-023 | S-M |
| Dialect selection and configuration | **C** | ADR 0074 declarative settings (EM-004A) | something that consumes the dialect | D-1 then the same package | S |
| External SQL language servers (Postgres Language Server, sqls, sql-language-server) | **D** | declared adapters | these servers open database connections from their own config, bypassing the P4-028 safeguards | D-3 | M |
| Schema-aware completion, table/column/relationship resolution, object navigation | **C** | none | P4-028 connections, P4-029 metadata | P4-029 (gated) | L |
| Query execution, connection-bound consoles, result inspection | **C** | HTTP client bounded results, virtual documents | P4-029; console tab type | P4-029, AW-002 | L |
| Live execution plans, index and query performance analysis | **C** | offline plan model (below) | P4-029 | P4-029 | M |
| Migration intelligence, schema comparison and refactoring | **C** | none | P4-029, P4-013 refactoring engine | P4-029, P4-013 | XL |

Dialects: PostgreSQL, SQL Server, SQLite, MySQL and MariaDB are the initial candidates. No coverage is claimed until each dialect has a fixture corpus (section 7). `sqlparser` 0.64 (Apache-2.0) has PostgreSQL, MS SQL, SQLite and MySQL dialects and no MariaDB dialect, so MariaDB would be "MySQL dialect, approximate". Oracle and DuckDB are deferred.

### 2.2 Execution plan visualisation (shared presentation, owned by `sorite.sql`)

| Capability | Cat. | Reuses | Missing | Unblocked by | Cx |
| --- | --- | --- | --- | --- | --- |
| Offline inspection of saved plans: PostgreSQL `EXPLAIN (FORMAT JSON)` and SQL Server showplan XML (`.sqlplan`) as a hierarchy with estimated and actual rows, cost, time, join strategy, scans, index use, sorts and aggregates | **A** | artifact provider contract, inspection tree, symbols, virtual documents, native artifact view | none | done (ledger) | M |
| Bottleneck identification from the plan's own numbers (largest exclusive time, or cost when untimed; row misestimates ≥ 10×) | **A** | same | none; labelled "from the plan's own figures" | done (ledger) | S |
| MySQL `EXPLAIN FORMAT=JSON`, SQLite `EXPLAIN QUERY PLAN` text | **B later** | same | fixtures; formats differ by server version | next SQL package | S each |
| Graphical plan diagram | **C** | none | a graph presentation component | P5 (with P4-031 architecture visualisation) | M |
| Navigation to the originating SQL and application source | **C** | source anchors | the plan does not record source; needs P4-029 execution history | P4-029 | M |
| Live retrieval (estimated, actual) | **C** | none | P4-029; actual plans execute the statement and need its confirmation rules | P4-029 | M |

### 2.3 Embedded language intelligence

| Capability | Cat. | Reuses | Missing | Unblocked by | Cx |
| --- | --- | --- | --- | --- | --- |
| SQL and other languages in Markdown fences | **C** | existing fence injection | the SQL grammar | D-2 | S |
| Highlighting SQL, regex, JSON etc. inside string literals of host languages | **D** | injection cache | an injection contract (host grammar queries, explicit annotations, recognised APIs), range mapping through escapes and interpolation | D-4 | L |
| Completion, diagnostics, formatting and navigation inside host strings | **D** | none | D-4 plus D-1 and position mapping for revisions | D-4 | XL |

Initial targets once approved: embedded SQL and regular expressions. Identification order: explicit annotation (comment or attribute), then recognised APIs from the semantic provider, then language-provider contributions; never a guess from the string's content alone without labelling it.

### 2.4 Inspectors

| Inspector and slice | Cat. | Owner (extension) | Reuses | Missing | Unblocked by | Cx |
| --- | --- | --- | --- | --- | --- | --- |
| **LINQ** static: pipeline, operators, element types, `IEnumerable`/`IQueryable`, deferred vs materialised, multiple enumeration | **D** then **C** | `sorite.csharp` (or a `sorite.dotnet-linq` framework module per P4-020) | csharp-ls | compiler-backed facts: a Roslyn analysis host (new executable) or the P4-002 semantic fact model | D-5, P4-002, P4-020 | L |
| LINQ provider and runtime: expression trees, EF Core translation (`ToQueryString`), executed SQL, round trips, N+1, plans, durations | **D** | `sorite.efcore` | debugger evaluation, plan model | runs application code; P4-026 evaluation, P4-028/029 | D-5, P4-026, P4-029 | XL |
| **Regex** (Rust dialect): structure, captures, bounded matching, replacement preview | **C** (engine ready to build) | new `sorite.regex` (`extensions/editor/regex`) | `regex-syntax`/`regex` already in the lockfile | a surface: tab type (AW-002) or tool view, and subject contexts to open it from a literal | AW-002, ADR 0080 §4 | M |
| Regex in .NET, Java, JavaScript and Python engines | **D** | same | none | authoritative matching needs each runtime (execution) or a reviewed engine port | D-6 | L |
| Catastrophic backtracking detection (backtracking engines) | **C** | same | static analysis labelled heuristic | with the regex package | M |
| **Dependency injection** (.NET): registrations, graph, lifetimes, missing, cycles, captive dependencies | **C** | `sorite.csharp` framework module | none | P4-020 (DI registrations are already in its scope), P4-006 indexes | L |
| **ORM** (EF Core): entities, mappings, navigations, tracking, migrations | **C** | `sorite.efcore` | none | P4-020 (EF Core entities and migrations, read-only), P4-015, P4-029 for tables | L |
| **Async**: static chains, blocking calls, cancellation | **C** | each language extension | hosted analysers (P4-016) e.g. Roslyn threading analysers | P4-016, P4-002 | L |
| Async runtime: tasks, awaiters, starvation | **C** | language debug adapters | debugger | P4-026 | L |
| **Concurrency**: threads, locks, channels, contention | **C** | language extensions | debugger threads, profiler | P4-026; contention profiles (ADR 0088 P2) in P4-025 | L |
| Static lock ordering and deadlock prediction | **D** | — | research; high false-positive risk | D-7 | XL |
| **Serialization**: mappings, naming policies, required fields, attributes | **C** | per framework module | none | P4-020/021/022 framework modules | M |
| Serialization previews that run application code | **D** | — | execution of workspace code | D-5 | M |
| **API contract**: standalone OpenAPI 3.0 validation, completion and hover | **B** | core schema catalogue (supporting files, ADR 0043) | none for 3.0 | done (ledger) | S |
| OpenAPI 3.1 | **C** | same | `$dynamicRef` support in the schema engine | P4-023 or a schema-engine package | S |
| Endpoint discovery and navigation, client/consumer relations, breaking changes | **C** | — | framework modules, cross-language relations, change impact | P4-020/021, P4-015, P4-030 | L |
| **Compiler**: .NET IL, JVM bytecode, assembly, LLVM IR, MIR, Python bytecode | **delivered** | existing | — | Phase 3 022-025 | — |
| Compiler: syntax tree viewer (Tree-sitter) | **C** | syntax trees | a surface | AW-002 | S |
| Compiler: Roslyn operation trees, generated source (source generators), javac/kotlinc IR | **D** | — | Roslyn host / compiler plugins | D-5, P4-020 | L |
| **Memory**: snapshots, retained graphs, allocations, GC | **C** | profiler | memory profiles are P2 in ADR 0088 | P4-025 | XL |

### 2.5 Cross-language inspectors (section 8 of the brief)

All are **C**, owned by the language or framework extension named, presented with shared components once two concrete inspectors exist:

| Language | Inspectors | Package |
| --- | --- | --- |
| C# / .NET | LINQ, EF Core, DI, async, IL (IL delivered) | P4-020, P4-026 |
| Java | streams, Spring, JPA (bytecode delivered) | P4-021 |
| Rust | iterator pipelines, traits, ownership (MIR delivered) | P4-022 |
| JavaScript / TypeScript | promises, async, types, serialization | P4-021 |
| Python | generators, decorators, ORM, async | P4-022 |
| C / C++ | templates, memory (listings delivered) | P4-022, P4-025 |
| SQL | query structure, schema, plans | this plan, P4-029 |

## 3. Ownership and source layout

- `extensions/languages/sql/` — `sorite.sql`: manifest, crate `ide-lang-sql` (offline plan inspector now; analysis after D-1). Aggregated by `ide-languages` behind a `sql` feature, as ADR 0078 allows for language ecosystems.
- `extensions/editor/regex/` — `sorite.regex` (future, after AW-002). Cross-language, so not inside one language extension.
- `.NET` inspectors stay in `sorite.csharp` until P4-020's framework module contract decides whether EF Core and LINQ become `sorite.efcore` / `sorite.dotnet-linq` modules.
- Shared presentation (plan trees, pipeline graphs) is extracted only when a second inspector needs it.
- Nothing here adds a crate under `/crates`, a runtime or a process boundary.

## 4. Implement now (A)

1. `sorite.sql` manifest-only language registration.
2. Offline execution plan inspector for PostgreSQL JSON and SQL Server showplan XML, with bottleneck and misestimate findings, as an artifact provider of `sorite.sql`.

## 5. Implement partially now (B)

1. OpenAPI 3.0 documents: validation, completion and hover through the bundled schema catalogue, selected by the document's `openapi: 3.0.x` field so 3.1 documents are never checked against the 3.0 schema. 3.1, endpoint discovery and contract compatibility stay deferred (above).

## 6. Owner decisions and gates

| Id | Decision | Recommendation |
| --- | --- | --- |
| D-1 | A contract for **in-process analysers contributed by bundled extensions** (diagnostics, outline, folding, completion, formatting for a language without a server), modelled on the core's structured service: own worker, revision-checked results, bounded, cancellable, deactivated with the extension. Needed for SQL parsing (`sqlparser`, Apache-2.0) and formatting (`sqlformat`, MIT/Apache-2.0). | Approve as a proposed ADR (next free number, 0095 at the time of writing; 0094 is the hosted Git ADR) owned with the Phase 3 thread, since it touches `ide-core` and `ide-language-api` |
| D-2 | **SQL grammar size.** `tree-sitter-sequel` 0.3.13 (MIT, the only maintained general SQL grammar) adds about **15.3 MB** to a stripped release binary (measured: 0.39 MB base, 15.7 MB with it; `tree-sitter-c-sharp` for comparison adds 7.2 MB). | Accept with a P4H-012 binary-size follow-up, or wait for a smaller grammar; highlighting stays off until decided |
| D-3 | External SQL language servers that connect to databases themselves | Refuse until P4-028 can supply connections; revisit for offline-only modes |
| D-4 | An **embedded language (injection) contract** in the syntax layer, with range mapping through escapes and interpolation | Fold into P4-023 as a proposed ADR; SQL and regex first |
| D-5 | A **Roslyn analysis host** (a Sorite-shipped .NET helper process) for compiler-backed LINQ, DI, async and operation trees, versus waiting for the P4-002 semantic fact model through csharp-ls | Decide inside P4-020; it is a new executable with the user's privileges |
| D-6 | Regex matching for non-Rust engines (needs each runtime or a port) | Defer; static structure only, labelled per dialect |
| D-7 | Static deadlock prediction | Research only; no commitment |

Nothing in this plan grants agents new privileges. Inspector findings reach agents later through the existing permission-checked capability queries (P4-033/034, AG-015), as read-only content queries.

## 6a. Owner decisions (2026-12-16)

The owner approved the audit on 2026-12-16 with these decisions. They bind the roadmap packages named.

| Id | Decision | Where it lands |
| --- | --- | --- |
| D-1 | **Approved in principle.** Prepare a proposed ADR for a generic, language-independent analysis contract for trusted bundled extensions, covering capability registration, lazy activation, cancellation, revision tracking, resource budgets, provider precedence, LSP coexistence and extension deactivation. Consider an eventual migration of the core's structured-language services to it, but do not do that migration yet. | [ADR 0095](../adr/0095-in-process-language-analysers.md) (proposed); P4-035 |
| D-2 | **Not accepted as a permanent 15.3 MB static increase.** Investigate separately packaged, lazily loaded grammars, lightweight lexical highlighting and smaller grammars. Measure installed footprint, executable size, start-up, resident memory, first-activation latency and editing performance separately. No unrestricted native plugin ABI. | P4-035, P4H-012 |
| D-3 | **Approved.** Refuse SQL servers that open database connections on their own. Reconsider servers whose offline-only operation can be enforced. Connection-bound features stay gated on P4-028/029. | P4-029 |
| D-4 | **Approved in principle.** Prepare a proposed ADR within P4-023 for a reusable embedded-language contract: host-language contributions, explicit annotations, semantic API recognition, virtual documents, source mappings, escaping, interpolation and revision-safe edits. Reuse existing language providers. SQL and regex are the first vertical slices. | [ADR 0096](../adr/0096-embedded-languages.md) (proposed); P4-023 |
| D-5 | **Investigation within P4-020, not implementation.** Compare reusing or extending csharp-ls, a shared Roslyn host and a dedicated helper. The semantic fact model stays the language-independent consumer interface, and compiler-backed analysis supplies facts to it. Load each solution, compilation state and index only once. Measure total resources, subprocesses included. A new executable, process boundary or workspace-code execution needs separate approval. | P4-020 |
| D-6 | **Phased, within the existing roadmap.** First Rust regex matching and dialect-specific static analysis. Then investigate authoritative matching through each language's runtime or verified compatible implementations. Matching is bounded (time, input, cancellation), isolated and names its engine. Approximate matching is never presented as authoritative. | P4-023, AW-002 |
| D-7 | **Research only.** Prefer narrow concurrency inspections whose correctness can be shown. No commitment to general deadlock prediction. | P4-016, P4-026 |

**Implementation acceptance** (2026-12-16): the SQL extension, offline plan inspector and OpenAPI 3.0 support are accepted, subject to normal CI and integration gates, with these conditions.

- Genuine SQL Server actual and estimated plan fixtures replace the hand-assembled one (done: SQL Server 2022 Developer Edition in a temporary container, authorised 2026-12-16, see the evidence notes).
- Findings are verified against parallel execution, repeated operators, and inclusive versus exclusive timing. Heuristic findings are never presented as definitive diagnoses.
- Missing-index suggestions are advisory and never executed.
- The deactivation gap stays in EM-008/011, which gain SQL-specific acceptance coverage.
- The extension-boundary regression is fixed with the Phase 3 thread without weakening the test (done in `48481a06`: `ide-hosting` became a shared contract crate).
- The full core, frontend and documentation suites pass in CI.
- Deferred work stays in the existing roadmap packages. Workspace trust, database connection, agent permission and debugger restrictions are unchanged.

## 7. Validation and performance requirements

- Lazy: the plan inspector runs only on an explicit inspect request; nothing runs at start-up or while unused; `sorite.sql` adds one manifest and no activation work.
- Bounded: input bytes, plan nodes, nesting depth, document bytes, wall time and cancellation are enforced through the artifact `Budget` and `Limits`; malformed and hostile plans (deep nesting, huge numbers, wrong types, billion-laughs XML) return errors, never panics.
- No database is contacted, nothing is executed, no network access.
- Tests use representative real plans (PostgreSQL 16 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` and SQL Server actual and estimated showplans), extension activation and disable, and fuzz-style malformed input.
- Per-dialect coverage is stated only from fixtures. No benchmark numbers are claimed beyond what is measured and recorded in the ledger.
- Dependencies: no new third-party crates for A and B items (`serde_json`, `roxmltree` are already workspace dependencies). D-1 and D-2 each bring one, reviewed for licence and maintenance with `deny.toml`.

## 8. Integration notes for the primary threads

- Phase 3 thread: one line in `BUNDLED_EXTENSIONS`, a `sql` feature and aggregation in `ide-languages`, one workspace member, one schema entry in `ide-schemas`. No contract, ADR or behaviour change to existing features. D-1 and D-4 are yours to own if approved.
- Native frontend thread: no change needed; plans open through the existing `artifact.inspect` command and artifact view. Future inspector tabs wait for AW-002.
- ADR numbers: none taken by this plan. D-1 would be the next free number.

## 9. Roadmap integration

Deferred items are recorded in these packages, each in an "Amendment (2026-12-16): language extensions and inspectors" section: P4-016, P4-020, P4-021, P4-022, P4-023, P4-025, P4-026, P4-029, P4-033, P4-034, P4-035, P4H-012, P5-011 and AW-002.

## 10. Implementation ledger

| Item | State | Commit | Evidence | What remains and what unblocks it |
| --- | --- | --- | --- | --- |
| Audit and plan | approved 2026-12-16 | `b9f6f82f` | this page, section 6a | — |
| Roadmap amendments | done | `b9f6f82f` | section 9 packages | — |
| `sorite.sql` language registration | accepted, subject to CI | `7f2144b0` | `crates/ide-extensions` registry, query and view tests (bundled manifests clean, `.sql` in the `languages` category) | Highlighting (D-2), analysis (D-1), comments (P4-023) |
| Offline execution plan inspector (PostgreSQL JSON, SQL Server showplan XML) | accepted, subject to CI | `7f2144b0`, `9afbd84b`, this commit | `extensions/languages/sql/tests/plans.rs` (19 tests); `crates/ide-core/tests/artifacts.rs` `a_saved_execution_plan_is_inspected_by_the_sql_module` | MySQL and SQLite formats; graphical plan (P5-011); live plans (P4-029). Disabling `sorite.sql` does not remove the inspector yet, the same gap as every bundled inspector (EM-008, EM-011) |
| OpenAPI 3.0 validation | accepted, subject to CI | `15112736` | `crates/ide-core/tests/supporting_files.rs` `openapi_documents_are_checked_by_their_declared_version` | 3.1 needs `$dynamicRef` (P4-023); endpoints and contracts (P4-020/021, P4-030) |
| SQL highlighting | investigating | | size measurement in D-2 | D-2 not accepted as a static increase; packaged or lazy grammars, lexical highlighting or a smaller grammar (P4-035, P4H-012) |
| SQL analysis (diagnostics, symbols, folding, completion, formatting, dialects) | in progress | | | ADR 0095 accepted with amendments; contract and SQL analyser next |
| Embedded languages | accepted, not started | | | ADR 0096 accepted with amendments, P4-023: Markdown migration first, then SQL and regex; after the next checkpoint |
| Inspectors (LINQ, regex, DI, ORM, async, concurrency, serialization, memory) | deferred | | | section 2.4; D-5 investigation in P4-020; D-6 regex phases in P4-023; D-7 research only |
| ADRs 0095 and 0096 | accepted with amendments | `e628a591`, this commit | `docs/docs/adr/` | |

### ADR acceptance (2026-12-16)

The owner accepted ADRs 0095 and 0096 with amendments, recorded in each ADR's "Amendments on acceptance" section:

- **0095:** cooperative cancellation with explicit input, output, retained-state and concurrency limits; deadlines discard results but do not stop code; one worker per analyser so a stalled one occupies at most one thread and is not scheduled again until it returns; host-owned, byte-capped retained state; results stamped with document revision, settings generation and activation generation; deterministic precedence per capability with an explicit diagnostics merge setting and source on every diagnostic; stale-result removal on server start, stop or capability change and on disable; panic catching is not a sandbox. SQL first, with SQL logic inside the extension and a dependency review before any parser is added. No structured-service migration.
- **0096:** UTF-8 byte offsets as the canonical unit; non-bijective source maps tested at boundaries, with affinity and unmappable positions; host interpolation kept apart from SQL parameters such as `$1`; interpolation never evaluated; provenance on every region; deterministic overlap and nesting (depth 2); edits refused unless the reconstructed literal validates, then one transaction and one undo step; aggregate document and workspace budgets; sharing and AI privacy inherited. Markdown first, then SQL and regex. Language servers for virtual documents stay a separate review.
- **SQL Server fixtures:** a temporary SQL Server 2022 Developer Edition container was authorised and used (evidence notes).
- **Plan metrics:** wall-clock, inclusive, exclusive and worker time are separate, with no statement-total invariant where figures overlap. Estimated costs are never shown as milliseconds.
- **Boundaries:** no database execution client, no executable extension runtime and no independent language-server framework.

**Next validation checkpoint:** after the ADR 0095 contract, the core `analysis` subsystem and the SQL analyser, with their tests and measurements. ADR 0096 work starts after that review.

### Evidence notes

- **Fixtures.** `pg16-*.json` were captured with `psql -XqAt -c "EXPLAIN (ANALYZE[, BUFFERS], FORMAT JSON) ..."` from a local PostgreSQL 16 server on 20,000 customers and 200,000 orders. They include parallel workers, a per-row subplan, an estimate-only CTE plan, an analysed materialised CTE scanned twice and a deliberate 85× misestimate. `mssql2022/` holds genuine estimated and actual showplans from SQL Server 2022 CU28 GDR (16.0.4335.5) Developer Edition, captured on synthetic data in a temporary container: four-table hash joins at degree 4 with batch mode, scans, a seek with a key lookup, sorts, aggregates, missing index suggestions and a sort spill. The image was pinned by digest, and the container had no network, explicit CPU, memory and process bounds, no host mounts and a password that was never written to the repository or printed. It was removed with its image after the capture. Its `README.md` records the version, the SQL and the procedure. The hand-assembled showplan was deleted. CI reads the files only.
- **Finding verification.** Wall-clock time, inclusive operator time, exclusive (own) time, derived self time and accumulated worker time are separate quantities in the model (`Timing`, `TimeScope`) and in the text. PostgreSQL reports per-loop time, so an operator's time is per-loop time × loops, which is its worker time when it runs below a Gather, and its average per process is that ÷ (workers launched + 1). A materialised CTE runs inside its CTE Scans, so for time it is left out of its parent's sum and taken off the scans, split evenly when it is scanned more than once. Estimated cost keeps PostgreSQL's opposite rule. SQL Server row mode times are inclusive and batch mode times are the operator's own. Its estimates cover a whole parallel branch, so actual rows are summed over threads before the comparison (on the genuine plan this turned a false 4× misestimate on every parallel scan into exact matches). The test that self values add up to the statement total runs only on serial plans and estimated costs. Parallel plans are tested for the opposite: self times are listed without shares of the statement and labelled as overlapping, and worker time is the per-process time × processes. Further tests cover loops (time = per-loop × loops, checked against the raw JSON), subplans, the CTE plan, and estimated plans, which never show a millisecond figure. Findings are worded as observations, never as a diagnosis. Missing-index suggestions are labelled advisory, with SQL Server's own impact estimate, and Sorite never creates them.
- **Hostile input.** Covered: DTD and entity expansion refused, JSON nesting past serde_json's limit, 200 nested operators, 300 nested XML operators, more than 10,000 operators, invalid UTF-8 and UTF-16, wrong types, and every 97th prefix of both real documents. Each returns an error, never a panic.
- **Bounds.** At most 10,000 operators and 128 levels per plan. Results also stay within the artifact `Limits`: items, document bytes and mappings, with `truncated` set when cut. Cancellation and the deadline are checked at every operator.
- **Measured.** Inspecting the 9-operator PostgreSQL plan took about 0.7 ms in a debug build (`examples/dump_plan.rs`, one run, 4-core cloud container). This is not a benchmark. No start-up work is added, because the provider is a zero-sized value that does nothing until an inspection is requested.
- **Not run locally.** These were not run: the full `ide-core` suite (the disk allowance filled while linking every test binary), and the WebView and native frontend suites. Run locally: the docs build, the `tools/ci` Python tests, `ide-lang-sql`, `ide-extensions`, `ide-languages` and `ide-schemas` in full, plus `ide-core` lib, `artifacts`, `extensions` and `supporting_files`, all passing, and clippy with `-D warnings` on the changed crates. CI covers the rest.
