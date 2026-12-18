# P4-029 — Database schema intelligence and SQL tooling

**Task identifier:** P4-029. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1 (gated).

## Objective

Provide lazy schema discovery and dialect- and schema-aware SQL editing and execution with bounded results.

## Relevant architectural context

Phase 4 spec 13.2 and 13.3. Gated with P4-028.

## Dependencies and prerequisites

P4-028.

## Existing implementation to inspect or reuse

Supporting-file intelligence; virtual documents; bounded result handling in search and HTTP client.

## Functional requirements

- Lazy metadata: databases, schemas, tables, views, columns, keys, indexes, constraints, routines and engine-specific objects, refreshed on request.
- SQL highlighting and dialect-aware, schema-aware completion bound to a connection.
- Execution with parameters, cancellation, paging, bounded result sets and history; query plan where the engine offers it.
- Filtering and sorting of results.
- Destructive statements (data definition, unbounded update or delete) need explicit confirmation; read-only mode is enforced at the connection where the engine supports it.
- A written investigation of EF Core and Hibernate mapping links, feeding P4-015.

## Architectural and integration requirements

- Results stream in pages through bounded bridge payloads.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Statement classification is a safety aid, not a guarantee; the confirmation text says so.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No visual explorer (Phase 5 011).
- No data editing grid beyond what is specified here.

## Required automated and manual tests

- Real engines from P4-028.
- Large results, long-running query cancel, malformed metadata.

## Measurable acceptance criteria

- A million-row result pages with bounded memory, shown by a measurement.

## Required documentation and ADR updates

- guides for databases.
- limitations.md.

## Known risks and limitations

- SQL dialect breadth; completion is best-effort and labelled.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: integration-testing, security, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-029 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(029): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). If the owner approves this gated package, database drivers are provider contracts under ADR 0051 (audit R-34), connections use the single outbound policy and redaction (PF-012), and credentials stay with the platform host.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the hierarchical tree of the Database tool window (U12); SQL consoles in the editor workspace; result grids in the bottom dock.** The hierarchy (data source, database, schemas, tables, views, functions, sequences) adapts to the engine; schema discovery is lazy; result grids use the shared virtualised table with bounded results.

## Amendment 2026-12-11: Docker services and Services foundations

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/docker-services.md; ADRs 0067, 0068, 0069; queue /next-impl/docker-services/). Schema browsing uses the Services resource tree and detail views from P4-028; query results and logs use Services streams. No parallel tree or stream mechanism.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- The `sorite.sql` extension (delivered: language registration and offline execution plan inspection) is where schema-aware completion, table/column/relationship resolution, object navigation, execution, connection-bound consoles (an AW-002 tab type), result inspection, live estimated and actual plans, index and query performance analysis, migration intelligence and schema comparison land. Actual plans execute the statement and follow this package's confirmation rules.
- Reuse the offline plan model (PostgreSQL JSON, SQL Server showplan XML) for live plans; add MySQL and SQLite formats with fixtures.
- Standalone SQL analysis (dialect-aware parsing, diagnostics, completion, formatting, symbols, folding) depends on owner decision D-1, not on this package; SQL highlighting on D-2 (grammar size).
- No separate database connectivity layer is built by the SQL extension; external SQL language servers that connect on their own stay refused (D-3).

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **D-3 approved:** SQL language servers that open database connections on their own are refused. A server whose offline-only operation Sorite can enforce may be reconsidered. Connection-bound features stay here, gated with P4-028.
- **Plan inspector acceptance:** missing-index suggestions from saved plans are advisory and never executed. Live plans reuse the offline model. Getting an actual plan runs the statement under this package's confirmation rules.

## Amendment (2026-12-16): genuine SQL Server plan fixtures

The offline plan inspector's SQL Server fixtures are now genuine SQL Server 2022 showplans, captured from a temporary, network-less Developer Edition container on synthetic data (`extensions/languages/sql/tests/fixtures/mssql2022/README.md`). That container was for fixtures only. It is not a database client, and live plans from a connection remain in this package, behind its approval.

## Amendment (2026-12-16): embedded SQL (ADR 0096)

Database-aware intelligence (table and column names, schema diagnostics) applies to SQL in annotated strings as well as `.sql` files. It goes through the same analyser and region path, and stays gated with this package. Diagnostics stay explicitly lexical until full syntax analysis exists.

## Amendment 2026-12-18: P4-001 reconciliation

Delivered in Phase 3 (language-extensions work): the `sorite.sql` language extension, embedded SQL regions and the SQL plan inspector, all without connections. Connections, introspection, execution, cancellation and results stay gated by the owner's database approval.
