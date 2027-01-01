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
| Dialect-aware lexical diagnostics (unclosed strings, comments, names; unbalanced parentheses) | **A** | analysis subsystem (ADR 0095) | none | done (ledger) | M |
| Full syntax diagnostics | **C** | the same analyser (ADR 0095) | a lazily loaded or isolated parser; none by default | P4-035 (owner decision 2026-12-16) | M |
| Keyword completion (per dialect) | **A** | completion model | none | done (ledger) | S |
| Formatting | **A** | edit transactions | none; checked statement by statement | done (ledger) | M |
| Statement navigation, document symbols, folding | **A** | outline, folds | none | done (ledger) | M |
| Commenting and indentation | **C** | none | comment toggle command, comment and indent rules in language contributions | P4-023 | S-M |
| Dialect selection and configuration | **A** | ADR 0074 declarative settings (EM-004A) | none (`sorite.sql.dialect`) | done (ledger) | S |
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
| SQL highlighting | lexical done (P4-035) | | [ledger](phase-4-validation.md#p4-035-lexical) | Grammar-based highlighting: packaged or lazy grammars, or a smaller one (P4H-012) |
| Analysis contract and core subsystem (ADR 0095) | done, at checkpoint | `0d85f649` | `crates/ide-core/tests/analysis.rs` (8), contract unit tests; [architecture](../architecture/language-analysers.md) | |
| SQL analyser: lexical diagnostics, outline, folding, keyword completion, checked formatting, five dialects | done, at checkpoint | `6e7ed565`, `059e623a`, `84d7f6e9`, `831cc8d9`; extended CI 49765906043 | `extensions/languages/sql/src/analysis/tests.rs` (16) on the dialect corpus `tests/fixtures/dialects/`; core end-to-end test; [evidence](#sql-analyser-evidence) | Full syntax diagnostics wait for the parser decision; schema-aware completion on P4-029; MariaDB, Oracle and DuckDB not covered |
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

### Parser decision (2026-12-16)

The owner accepted the lexer and checked-sqlformat approach as the default SQL implementation.

- **No default parser.** Neither sqlparser nor tree-sitter-sequel is added as a default dependency on the current evidence. Sorite will not build its own full SQL parser.
- **Syntax analysis stays outstanding.** Full dialect-aware syntax analysis is a Phase 4 requirement (P4-035). Lexical diagnostics are always described as lexical, never as syntax validation. A later advanced parser, loaded lazily or isolated, plugs into the same Analysis contract (ADR 0095).
- **Highlighting.** The first D-2 step is lightweight lexical highlighting from this lexer, built on the existing decoration architecture (ADR 0073) and measured (P4-035, P4H-012).
- **Formatting.** The conservative refusals and the statement size and depth limits are accepted. Verification also covers whitespace-sensitive syntax, executable comments, client commands and a cut-short lex (see the evidence below). A result that cannot be verified is never applied, and the existing regression cases stay.
- **Harness.** The comparison harness is in the repository with reproduction steps, and its parser dependencies stay outside the product's dependency graph. The measurements are advisory.

### SQL analyser checkpoint and formatting outcome (2026-12-16)

The owner accepted the SQL analyser checkpoint, subject to the unsafe-policy correction (8688e1d3, lint table for the harness crate) passing in CI: the push runs 49777671676 (b3f6c9b5) and 49778454380 passed with the unsafe check green. The documented limitations and the existing Phase 4 deferrals are accepted, and their placement is unchanged: lexical highlighting and full parser evaluation in P4-035, parser footprint in P4H-012, schema-aware intelligence in gated P4-029, SQL deactivation coverage in EM-008/011, embedded languages in P4-023. The lexer stays the default; no mandatory full parser or large statically linked grammar.

Before ADR 0096, the owner approved a small provider-neutral amendment to formatting, recorded in [ADR 0095](../adr/0095-in-process-language-analysers.md#amendment-formatting-outcome-2026-12-16-contract-313) (contract 3.13):

- `format` returns `FormatOutcome` (complete, partial with bounded skipped regions, unchanged, refused); the host adds cancelled, timed out and failed.
- The host checks skipped regions (bounded, valid, never touched by an edit), drops stale outcomes and their notices on the full stamp, cancels a running call whose text or settings moved on, applies edits as one undo step, and reports through one shared notification per document; `Ide::analysis_format_report` keeps the outcome for frontends and later AI consumers.
- SQL reports each unverifiable statement as a skipped region with its reason; whole-file refusals (lexical error, `DELIMITER`, cut-short lex) stay refusals.
- Tests: `ide-language-api` unit test for checks and normalisation; `ide-core` `tests/analysis.rs` (complete, partial, unchanged, refused, cancelled, timed out, stale with and without cooperative cancellation); `ide-lang-sql` outcome tests.
- Not covered by a dedicated test: a stale outcome caused by a settings change alone (the same stamp comparison as the revision case; the test analyser has no settings).

### ADR 0096 slice 1: contract and Markdown (2026-12-16)

- **Contract** (`crates/ide-language-api/src/embedded.rs`, re-exported as `ide_languages::embedded`):
  - regions with provenance (source, contributor, activation generation, host revision) and a target language and dialect;
  - source maps in UTF-8 bytes, built from verbatim, escape, hidden and placeholder segments. Positions map exactly, snapped by affinity (inside an escape or hidden run), or not at all (inside a placeholder or outside the region);
  - deterministic selection: precedence, then earlier start, then longer span; region size, count, decoded bytes and nesting bounds, with the dropped counts reported.
- **Markdown on the contract.** The fences (annotation: the info string) and front matter (built-in syntactic rule) are regions with identity maps. Highlighting maps region spans back through the map. Inline runs stay Markdown's own second grammar. `SyntaxTree::embedded_regions` lists the regions for a range.
- **Same behaviour.** `crates/ide-languages/tests/markdown_injections.rs` compares highlighting of a sample against a golden file that was recorded before the change. The existing syntax and supporting-file tests are unchanged and pass.
- **Slice 2a: literal codecs and edit write-back.** `LiteralCodec` in the contract. A host extension decodes its literals (text, source map, interpolation holes) and encodes text for an edit.
  - `edit_to_host` maps an edit back only at the region's revision. It refuses edits into a placeholder or hidden run, encodes the text with the codec, then decodes the rebuilt literal and checks it before anything is applied: the same delimiters, the expected text, and the same holes.
  - Rust (`extensions/languages/rust/src/literals.rs`) handles escaped strings and raw strings; byte and C strings are refused.
  - Python (`extensions/languages/python/src/literals.rs`) handles plain, raw, triple-quoted and f-strings. Each replacement field becomes an opaque placeholder and is never evaluated. Target parameters such as `$1` stay as written. Unknown escapes keep their backslash; named escapes are refused.
- **Slice 2b: regions from annotations.** A new provider role, `literals` (contract `sorite.language.literals`; provider contract 3.14), is served by `sorite.rust/literals` and `sorite.python/literals`.
  - `SyntaxTree::annotated_regions` finds `language=<id>` comments (optionally `dialect=<d>`) on the line before a literal, or a block comment just before it. It decodes the literal with the host codec and records the provenance. `language=none` leaves a literal alone, and an undecodable literal is skipped. The work is bounded: nodes visited, region size and count, and decoded bytes.
  - With no annotation, nothing is decoded; content alone never makes a region. Tests: `crates/ide-languages/tests/embedded_regions.rs`.
- **Slice 2c: virtual documents served by analysers.**
  - When a document's language has a `literals` provider, the core gives its codec to the syntax worker. After each parse, the worker reports the annotated regions with the highlights.
  - Each region whose language has an analyser (SQL today) runs as a region job on that analyser's worker, with the same deadlines, limits and failure counting as a real document. The annotation's dialect becomes the analyser's `dialect` setting.
  - A result is used only for the host revision and region text it was computed from, under a current stamp. Its diagnostics are mapped through the source map onto the host, with source `sql (embedded)`. One that ends inside a placeholder is dropped.
  - Limits: 64 analysed regions per document and 256 across open documents. The rest are counted as not analysed.
  - A virtual document has no id and never goes to a language server, an AI provider or a share, so it inherits its host's restrictions.
  - Test: `crates/ide-core/tests/analysis.rs`, `an_annotated_rust_string_is_checked_by_the_sql_analyser`. It covers the dialect from the annotation, mapping through an escape, an unannotated literal left alone, and an edit that clears the diagnostic.
- **Slice 2d: formatting inside a region.** `Ide::format_embedded_region(id, at)` runs the region analyser's formatter on the decoded text.
  - `edits_to_host` maps the edits into the literal. It encodes them with the host codec and validates them together by decoding the rebuilt literal, so the edits are applied all or nothing, as one undo step ("Format Embedded Code").
  - The outcome is reported like document formatting: one notification per document, and `Ide::embedded_format_report`. A stale answer is dropped.
  - Regions record the whole literal (`EmbeddedRegion::literal`). An edit that would touch a placeholder refuses the whole outcome.
  - Test: `an_embedded_region_is_formatted_through_its_literal`. It covers a complete format with escaped quotes, one undo step, a refused region with a lexical error, and a request away from any region.
  - Not yet a command. A palette entry and native UI need the NF queue.
- **Slice 2e: regular expressions (D-6, first phase).** A new bundled extension, `sorite.regex` (crate `ide-lang-regex`), contributes the language `regex` and an analyser.
  - It checks only the Rust `regex` engine, with `regex-syntax` (already in the product graph through `regex`, so no size is added). The engine comes from the annotation's `dialect=rust`, or from a Rust host when there is no dialect. The core now passes the host's language to region analysers as the `host_language` setting.
  - Other engines are not checked and get no diagnostics: approximating them would present guesses as facts. Nothing is matched or run.
  - A language with no extensions or file names is now accepted only when it names an analysis provider (it can only be embedded). Test: `crates/ide-extensions/tests/metadata.rs`, `a_language_without_files_needs_an_analyser_for_embedded_use`.
  - Test: `crates/ide-core/tests/analysis.rs`, `embedded_regexes_are_checked_only_by_their_own_engine`: an unclosed group in a Rust raw string is reported as "Rust regex: ..."; a Python pattern with the same mistake is found as a region but not checked.
  - Rust matching, replacement, test cases and an explanation came with the [Regex Playground](../guides/regex-playground.md) (P4E-009), with notes on what other engines do otherwise. Still to come in D-6: authoritative matching by the engines of other languages, proposed in [ADR 0121](../adr/0121-regex-engines-of-other-languages.md).
- **Slice 2f: highlighting inside regions.** The syntax worker now finds a document's annotated regions before highlighting, and `SyntaxTree::highlights_with_regions` highlights each region in its own language where a grammar is built in (JSON, YAML, TOML, JavaScript, TypeScript, Python, Rust and the others; annotation names use the fence spellings, such as `csharp`).
  - Spans map to the host through the source map, so an escaped quote is coloured as its escape sequence. A span that overlaps a placeholder is left out, so host code in an f-string keeps the literal's colour.
  - Markdown fences use the same code path, and the golden test is unchanged.
  - The bounds are those of Markdown's injections: regions in the visible window only, at most 512, 64 KiB each, cached by content.
  - SQL and regex have no grammar, so their literals looked as before; P4-035 added [lexical highlighting](phase-4-validation.md#p4-035-lexical).
  - Tests: `crates/ide-languages/tests/embedded_regions.rs`, `annotated_regions_are_highlighted_in_their_own_language` and `placeholders_keep_the_literal_colour`.
- **Slice 2g: completion inside regions.** With the caret inside an annotated literal, completion asks the region's analyser (SQL keywords today) instead of the host's.
  - The word being completed is taken in the decoded text, so an escape such as `\n` just before it is not part of it.
  - Each item's insertion is written into the literal through the host codec and validated like any region edit, by decoding the rebuilt literal. Items the literal cannot hold are left out. At most 200 items are checked.
  - The answer is used only for the same host revision, region and caret, under the analyser's current stamp. A caret inside an escape or an interpolation, or a region whose analyser offers no completion (regex), falls back to the host's own completion.
  - Edit validation now decodes only the literal, not the whole file, so its cost follows the literal's size. Codecs are documented as reading nothing outside the literal.
  - Test: `crates/ide-core/tests/analysis.rs`, `completion_inside_an_annotated_literal_comes_from_its_language`.
- **Slice 2h: Python implicit concatenation.** An annotation before `("SELECT id " "FROM t")` (adjacent strings, possibly across lines in brackets, with comments or line continuations between them) now names one region: the parts' texts joined, f-string fields still placeholders.
  - What lies between two parts (the closing quote, blanks, comments, the next prefix and opening quote) is a hidden run in the source map, so nothing maps into it and no edit lands there.
  - An insertion must be spelled the same way in every part, or it is refused. A part with a quote inside an f-string field is refused rather than guessed at. At most 256 parts are decoded.
  - Hidden runs: an edit that only ends at one now stays on its own side and is allowed; an edit that spans one is still refused (`SourceMap::crosses_opaque`).
  - Tests: `ide-lang-python` unit tests `concatenated_strings_are_one_region_with_hidden_joins` and `edits_into_concatenations_need_one_spelling`; `crates/ide-languages/tests/embedded_regions.rs` `python_concatenations_are_one_region`; `crates/ide-core/tests/analysis.rs` `a_python_concatenation_is_checked_as_one_statement`.
  - Concatenation with `+` or across variables is not followed. That needs the semantic fact model (P4-002).
- **Measurements (advisory).** Produced by `cargo run --release -p ide-languages --example embedded_cost` on the cloud container (4 vCPU Xeon at 2.1 GHz, a VM, not owner hardware). The input is a 10,000-line Rust file with 0 to 2,000 annotated literals, alternately SQL and JSON. Times are medians of 41 runs.

  | Annotated | Keystroke parse | Region scan | Regions | Retained | 100-line highlight | With regions |
  |---|---|---|---|---|---|---|
  | 0 | 1.13 ms | 0.06 ms | 0 | 0 | 233 µs | 242 µs |
  | 64 | 1.15 ms | 0.36 ms | 64 | 29 KB | 187 µs | 192 µs |
  | 512 | 1.33 ms | 2.38 ms | 512 | 234 KB | 190 µs | 215 µs |
  | 2,000 | 1.99 ms | 3.80 ms | 512 (limit) | 234 KB | 188 µs | 195 µs |

  - The first measurement found the region scan walking the whole tree on every keystroke: about 15 ms even with no annotations. It now searches the text for `language=` first and looks at the tree only around each hit, finding children by byte. Past the region limit, annotations are counted without being decoded.
  - Typing still parses as before. The region scan runs on the syntax worker after the parse, never on the UI thread.
  - Highlighting with regions is measured warm, with snippets cached by content.
  - Analysis of the regions (at most 64 per document) runs on the analyser's own worker, as documented for SQL. A new test, `only_comments_before_a_literal_annotate_it`, keeps annotation text inside strings and after literals from counting.
- **Closeout additions (after the acceptance below).**
  - The regex analyser now reports a pattern for an unsupported engine as a hint, `Not checked: the <engine> regex engine is not supported`, with code `unchecked-engine`. It covers the whole pattern, so an unchecked pattern is told apart from one that passed (which has no diagnostics).
  - SQL diagnostics start with `Lexical:`. No SQL diagnostic claims a syntax check (test `lexical_errors_are_reported_where_they_start` in `ide-lang-sql`).
  - New Unicode-boundary regression test `edits_respect_unicode_boundaries` (`ide-lang-rust`).

### ADR 0096 acceptance (2026-12-16) {#adr-0096-acceptance}

The owner accepted the contract, the Markdown migration and the SQL and regex slices (1 and 2a to 2h above), subject to the final reconciled extended CI evidence. **Reconciled extended CI: run 49815167811 on a2573ab5 (contains this work up to 8eafc6a2), all 24 jobs green on Linux, Windows and macOS, including the documentation build.**

- **Implementation amendments approved:**
  - A language without file types may be registered when it provides an analyser for embedded use.
  - An edit ending at a hidden concatenation boundary stays within its own literal piece. Edits crossing hidden joins stay refused.
- **Regression coverage kept:**

  | Behaviour | Tests |
  |---|---|
  | Insertion affinity | `escapes_snap_by_affinity_and_placeholders_are_unmappable` (`ide-language-api`) |
  | Escaped delimiters | `edits_are_encoded_mapped_and_validated` (Rust); `edits_keep_quotes_braces_and_holes` (Python); `an_embedded_region_is_formatted_through_its_literal` (core) |
  | Unicode boundaries | `edits_respect_unicode_boundaries` (Rust) |
  | Interpolation preservation | `f_string_fields_are_opaque_placeholders`, `edits_keep_quotes_braces_and_holes` (Python) |
  | Stale revisions | `edits_are_encoded_mapped_and_validated` (Rust, `Stale`); `a_stale_format_is_dropped_with_no_notice` (core) |
  | Adjacent literal pieces | `concatenated_strings_are_one_region_with_hidden_joins`, `edits_into_concatenations_need_one_spelling` (Python); `python_concatenations_are_one_region`; `a_python_concatenation_is_checked_as_one_statement` (core) |
  | Atomic undo | `an_embedded_region_is_formatted_through_its_literal`, `several_edits_are_validated_together` |

- **Performance.** The region-discovery measurements above are accepted as an advisory baseline. The architecture and resource bounds stay as they are, and further optimisation needs measured evidence first.
- **Rules.** Unsupported regex engines are told apart from validated expressions. SQL diagnostics stay explicitly lexical until full syntax analysis exists. External language servers for virtual documents stay separately gated.
- **Native frontend.** The NF thread may add the "Format Embedded Code" command using `Ide::format_embedded_region` and the shared command registry. Delivered on the native frontend branch in 307afb0 (not yet merged here):
  - command `language.formatEmbeddedCode` in the palette, the main menu and the editor context menu, formatting at the caret;
  - the core test `an_embedded_region_is_formatted_through_its_literal` also runs the command;
  - native test `format_embedded_code_runs_from_the_editor_context_menu`;
  - the WebView gets the command from the shared registry.
- **Remaining requirements**, kept in existing packages. P4-023 and the embedded-language specification are not complete.

  | Requirement | Package |
  |---|---|
  | Semantic API recognition | P4-023 with the P4-002 fact model |
  | More host-language literal codecs (JavaScript, Java, C#, C++) | P4-023 |
  | Embedded outlines and nested symbols | P4-023 |
  | Expression concatenation (`+`, across variables) | P4-023 with P4-002 |
  | SQL and regex highlighting | [delivered lexically](phase-4-validation.md#p4-035-lexical) by P4-035 (D-2) |
  | More regex engines (dialect analysis, authoritative matching) | P4-023, AW-002 (D-6) |
  | Database-aware SQL intelligence | P4-029 (gated) |
  | Extension deactivation coverage (`sorite.sql`, `sorite.regex`, literals providers) | EM-008, EM-011 |
  | Aggregate workspace resource and lifecycle verification | P4-023 with P4H-010 |
  | Language servers for virtual documents | separate review |

- **Phase 3 acceptance.** This work, the revised formatting contract (3.13), source-map safety, resource limits and CI evidence go into the independent Phase 3 acceptance reconciliation. Feature work has stopped. No further Phase 4 package starts until separately authorised.

### SQL analyser evidence

The owner chose option 3 on 2026-12-16: a lightweight dialect-aware lexer plus sqlformat as the first slice, with the lexer limited to lexical diagnostics, statement boundaries, outline, folding and keyword completion, and a comparison with sqlparser 0.64 before the checkpoint. The figures come from the harness in `tools/perf/sql-analysis/` (run `./run.sh`), in a 4-core cloud container, from release builds with `strip = true`. They are one machine's figures, not benchmarks. The harness is its own Cargo workspace, excluded from the product's, so its parser dependencies never reach a product build. A re-run after the verification changes gave the same picture. sqlparser on the 500,000-statement input varied most between runs (median 6.0 s and 7.3 s), and its idle RSS read 2,696 and 3,008 KiB.

:::warning The lexer is not a syntax checker
It reports none of the eight syntax errors in the comparison set (`SELEC 1`, `SELECT FROM WHERE`, `SELECT a b c FROM t`, ...). That is by design. Full syntax analysis stays an outstanding requirement until the parser decision.
:::

**Binary size** (stripped, one binary that reads a file):

| Variant | Size | Added |
| --- | --- | --- |
| Base | 0.43 MB | |
| Lexer and keywords | 0.47 MB | +0.04 MB |
| Lexer and sqlformat | 0.64 MB | +0.21 MB |
| sqlparser 0.64 (`std` only, any dialect) | 6.69 MB | +6.25 MB |
| Tree-sitter 0.27 and tree-sitter-sequel 0.3.13 | 13.90 MB | +13.47 MB |

**Start-up and idle memory** (the same binaries, doing nothing):

| Variant | Warm start, median of 300 | Cold start, median of 15 (page cache dropped) | Idle RSS |
| --- | --- | --- | --- |
| Base | 1.36 ms | 3.60 ms | 2,132 KiB |
| Lexer and sqlformat | 1.35 ms | 3.75 ms | 2,288 KiB |
| sqlparser | 1.53 ms | 5.43 ms | 2,696 KiB |

In the IDE the analyser adds no start-up work: it is built when the first SQL document opens, and its worker stops when the last one closes.

**Analysis cost** (one call on a 2 MiB-stack worker, as in the IDE; median of 5; peak memory is the rise in the process's high-water mark):

| Input | Lexer (whole analyser) | sqlparser, whole file | sqlparser, per statement |
| --- | --- | --- | --- |
| Dialect sample (1.5 KB) | 0.15 ms, 0.5 MiB | 0.4 ms, 3 MiB | 0.7 ms, 3.3 MiB |
| 2,000 statements (276 KiB) | 6.5 ms, 2.5 MiB | 71 ms, 57 MiB | 51 ms, 7.7 MiB |
| 4 MiB (the input limit, 29,929 statements) | 104 ms, 31 MiB | 1,061 ms, 803 MiB | 730 ms, 75 MiB |
| 500,000 one-line statements (4.8 MiB, over the input limit, run directly) | 192 ms, 107 MiB | 6,018 ms, 6.7 GiB | 1,370 ms, 101 MiB |
| One 2 MB string | 6.7 ms | 12 ms | 18 ms |
| 100,000 nested parentheses | 4.8 ms, no diagnostic | "recursion limit exceeded" | the same |

Per statement means each statement the lexer found is parsed alone, which is what an analyser would need in order to report more than the first error. Formatting a 4 MiB file takes about 1.1 s, mostly in sqlformat, inside the 2 s deadline on this machine. Fixes made because of these runs: block tracking no longer allocates per word (the lexer's peak on 4 MiB fell from 73 to 27 MiB), and a lex cut short at its token limit no longer reports the statement it stopped in.

**Diagnostics on valid SQL** (the dialect corpus `tests/fixtures/dialects/`, 35 statements that each dialect accepts):

| Dialect | Lexer | sqlparser 0.64 (that dialect) | tree-sitter-sequel (error nodes) |
| --- | --- | --- | --- |
| PostgreSQL | 0 | 1 (`DO $$ ... $$`) | 8 |
| SQL Server | 0 | 2 (`CLUSTERED` in a column, procedure parameters) | 7 |
| SQLite | 0 | 1 (`PRAGMA foreign_keys = ON`) | 6 |
| MySQL | 0 | 2 (`COMMENT "..."`, `CREATE PROCEDURE ... BEGIN`) | 1 |

The lexer's misses are every syntax error, by design. One gap is known: inside a T-SQL procedure without `BEGIN ... END`, the body's statements are listed as statements of their own. On these samples sqlparser would show 6 errors in valid code, and Tree-sitter 22, so neither is fit to report syntax errors in these dialects unchecked.

**Pathological input** is bounded in all three: nesting is counted, not recursed (depth cap 256, then counted), errors stop at 200, tokens at 2 million, and cancellation is checked every 4,096 steps. sqlformat is not bounded on its own: its output grows with the square of the nesting, and 100,000 nested parentheses exhausted the container's memory in the harness. Formatting now leaves out statements nested deeper than 32 levels or over 256 KiB.

**Formatting checks.** On the dialect samples sqlformat would have changed more than whitespace in 8 of 35 statements: it split `@@ROWCOUNT`, `@@TRANCOUNT`, `0x1F`, `U&'...'` and `E'...'`, padded `[body]` and the string `'\'`, and reflowed two dollar-quoted bodies. Each was caught by re-lexing, and that statement was left as written. MySQL files with `DELIMITER` are refused whole.

After the parser decision, verification was strengthened. The tests are in `analysis/tests.rs`:
- **Whitespace-sensitive syntax.** Neighbouring operator tokens, and a word directly before a string, must keep touching or keep apart as in the original. The lexer also keeps these as single tokens: PostgreSQL `@>`, `#>>` and `?|`, psql `:'name'`, sqlcmd `$(name)` and T-SQL `#temp`.
- **Comments.** Block comments must match byte for byte. Executable comments and optimizer hints are never formatted.
- **Client commands.** Client command lines (sqlcmd, psql, mysql backslash commands, SQLite dot-commands) are statement boundaries and are left as written. A word that would land at the start of a line and turn into a command (`GO`) fails the re-lex.
- **Cut-short lexes.** A lex cut short at a limit, of the input or of the result, is never formatted.

**Overlap with a Tree-sitter SQL grammar.** Both would supply statement ranges, outline and folding. A grammar adds highlighting and error-tolerant trees, but on these samples its error nodes are not usable as diagnostics, and it costs 13.5 MB in the binary. The lexer already classifies every token (keyword or name, string, number, parameter, comment, operator), which is the input that lightweight lexical highlighting would need (one of the D-2 options, P4-035/P4H-012). Not built: highlighting stays a D-2 decision.

**Dependency review** (ADR 0095 amendment 10):

| Crate | Licence | Maintenance | Malformed input | Size | Resources |
| --- | --- | --- | --- | --- | --- |
| `sqlformat` 0.5.1 (with `winnow`, `unicode_categories`) | MIT OR Apache-2.0 | 0.5.1 released 2026-11-30, 0.5.0 2025-10, 0.4.0 2025-09 | never fails; can change tokens, so every result is re-lexed and checked | +0.17 MB | quadratic in nesting; bounded by the caps above |
| `sqlparser` 0.64 (not added) | Apache-2.0 | 0.64 released 2026-11-09; about one release every two to four months | returns the first error; recursion limit 50 by default | +6.25 MB | about 200 bytes of AST per input byte on these files |

**Recommendation for the parser decision.** Keep the lexer as the always-on layer, and do not add sqlparser as a default dependency now. On this evidence it would:

- add 6.25 MB to the binary;
- use 10 to 30 times the lexer's time and memory per file;
- report errors in valid code in every dialect tested;
- stop at the first error unless it is run per statement.

If syntax diagnostics are wanted, the option to evaluate is sqlparser run per statement, only for the dialect the user chose, labelled as "sqlparser (dialect)" and off by default. It should be packaged or loaded lazily under the D-2 work rather than linked statically. Full syntax analysis is recorded as outstanding until that decision.

### Evidence notes

- **Fixtures.** `pg16-*.json` were captured with `psql -XqAt -c "EXPLAIN (ANALYZE[, BUFFERS], FORMAT JSON) ..."` from a local PostgreSQL 16 server on 20,000 customers and 200,000 orders. They include parallel workers, a per-row subplan, an estimate-only CTE plan, an analysed materialised CTE scanned twice and a deliberate 85× misestimate. `mssql2022/` holds genuine estimated and actual showplans from SQL Server 2022 CU28 GDR (16.0.4335.5) Developer Edition, captured on synthetic data in a temporary container: four-table hash joins at degree 4 with batch mode, scans, a seek with a key lookup, sorts, aggregates, missing index suggestions and a sort spill. The image was pinned by digest, and the container had no network, explicit CPU, memory and process bounds, no host mounts and a password that was never written to the repository or printed. It was removed with its image after the capture. Its `README.md` records the version, the SQL and the procedure. The hand-assembled showplan was deleted. CI reads the files only.
- **Finding verification.** Wall-clock time, inclusive operator time, exclusive (own) time, derived self time and accumulated worker time are separate quantities in the model (`Timing`, `TimeScope`) and in the text. PostgreSQL reports per-loop time, so an operator's time is per-loop time × loops, which is its worker time when it runs below a Gather, and its average per process is that ÷ (workers launched + 1). A materialised CTE runs inside its CTE Scans, so for time it is left out of its parent's sum and taken off the scans, split evenly when it is scanned more than once. Estimated cost keeps PostgreSQL's opposite rule. SQL Server row mode times are inclusive and batch mode times are the operator's own. Its estimates cover a whole parallel branch, so actual rows are summed over threads before the comparison (on the genuine plan this turned a false 4× misestimate on every parallel scan into exact matches). The test that self values add up to the statement total runs only on serial plans and estimated costs. Parallel plans are tested for the opposite: self times are listed without shares of the statement and labelled as overlapping, and worker time is the per-process time × processes. Further tests cover loops (time = per-loop × loops, checked against the raw JSON), subplans, the CTE plan, and estimated plans, which never show a millisecond figure. Findings are worded as observations, never as a diagnosis. Missing-index suggestions are labelled advisory, with SQL Server's own impact estimate, and Sorite never creates them.
- **Hostile input.** Covered: DTD and entity expansion refused, JSON nesting past serde_json's limit, 200 nested operators, 300 nested XML operators, more than 10,000 operators, invalid UTF-8 and UTF-16, wrong types, and every 97th prefix of both real documents. Each returns an error, never a panic.
- **Bounds.** At most 10,000 operators and 128 levels per plan. Results also stay within the artifact `Limits`: items, document bytes and mappings, with `truncated` set when cut. Cancellation and the deadline are checked at every operator.
- **Measured.** Inspecting the 9-operator PostgreSQL plan took about 0.7 ms in a debug build (`examples/dump_plan.rs`, one run, 4-core cloud container). This is not a benchmark. No start-up work is added, because the provider is a zero-sized value that does nothing until an inspection is requested.
- **Extended CI for the analyser checkpoint.** Run 49765906043 was on `ed6eb687`. It covered Rust on Linux, Windows and macOS, the WebView candidate on all three, 10 real-toolchain legs, both .NET SDKs, licences and the docs build. Every job passed except the unsafe boundary check. That check found that the harness workspace lacked the policy lints (ADR 0064 applies there too). This was fixed in `8688e1d3`, and `tools/ci/unsafe_check.py` passes locally (49 manifests). The run before it, 49756194037 on `07087084`, found the missing `providers.analysis` in the manifest schema (fixed in `402bd462`). It also hit a writer-audit entry, fixed by the Phase 3 thread in `acf9b865`, and resource-monitor regressions that were that thread's (`acf9b865`, `2f4e19b2`). No assertion was weakened.
- **Not run locally.** These were not run: the full `ide-core` suite (the disk allowance filled while linking every test binary), and the WebView and native frontend suites. Run locally: the docs build, the `tools/ci` Python tests, `ide-lang-sql`, `ide-extensions`, `ide-languages` and `ide-schemas` in full, plus `ide-core` lib, `artifacts`, `extensions` and `supporting_files`, all passing, and clippy with `-D warnings` on the changed crates. CI covers the rest.
