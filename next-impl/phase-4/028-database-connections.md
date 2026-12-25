# P4-028 — Database foundation: connections, credentials and safeguards

**Task identifier:** P4-028. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1 (gated).

## Objective

Introduce a modular database capability with secure connection profiles and safety controls for representative engines.

## Relevant architectural context

Phase 4 spec 13, marked a proposed addition subject to approval. **Owner approval is required before this package starts**; without it, 028 and 029 and Phase 5 package P5-011 are moved to the backlog and the queue continues at 030.

## Dependencies and prerequisites

Owner approval; Phase 3 013C (secure storage and consent patterns); P4-001.

## Existing implementation to inspect or reuse

Credential handling in VCS and AI (environment-only today); ide-process; capability contracts; deny.toml.

## Functional requirements

- A database provider contract and connection profile model: engine, host, database, authentication, TLS options, read-only flag, environment label (for example production) with stronger confirmations.
- Driver evaluation for PostgreSQL, MySQL, MariaDB, SQLite and SQL Server: pure-Rust drivers versus out-of-process helpers, licences, TLS, maintenance; SQLite and PostgreSQL first as the vertical slice.
- Secure credential storage through the OS keychain or secret service, with a clear fallback of prompting each time; never in workspace files or settings.
- Connect, disconnect, test, timeouts and cancellation.
- No connection is ever opened by opening a workspace.

## Architectural and integration requirements

- Drivers run off the owner thread; a crashed or hung driver cannot stall the session.
- Providers are optional modules and add nothing to startup.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Connection strings and results are sensitive: redacted in logs, excluded from AI unless the user selects metadata explicitly.
- Network consent names the host.
- Production-labelled connections default to read-only.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No schema browser or SQL tooling (P4-029).
- No UI beyond a minimal list (Phase 5 011).

## Required automated and manual tests

- Local containers or embedded engines in the extended tier; SQLite in the fast tier.
- TLS failure, wrong credentials, timeout, cancel.
- Secret storage unavailable.

## Measurable acceptance criteria

- Credentials never appear in any file under the workspace or in logs, checked by a test.
- The driver evaluation and licences are recorded.

## Required documentation and ADR updates

- Proposed ADR: database providers and credential storage.
- architecture/security.md.

## Known risks and limitations

- Secret-service availability on Linux varies.
- Driver dependencies are large; keep them optional features.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: security, architecture, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-028 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(028): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). If the owner approves this gated package, database drivers are provider contracts under ADR 0051 (audit R-34), connections use the single outbound policy and redaction (PF-012), and credentials stay with the platform host.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the Database entry of the right activity bar (U11, U12); the data-source editor is a shared modal; a Database settings page (U16).** Toolbar: add, edit and remove data source, connect and disconnect, refresh, open SQL console, more. The entry exists only once this capability is approved and delivered. Credentials go to the secure credential store and never to plain workspace settings; connection is lazy and asynchronous; connection results report through the notification service.

Owner decision 2026-12-11: the database interface is built here, with the feature. Until this package is delivered, database tooling appears only on the settings Experiments page as not implemented; when it is delivered, this package removes that entry or turns it into the feature's experimental switch.

## Amendment 2026-12-11: Docker services and Services foundations

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/docker-services.md; ADRs 0067, 0068, 0069; queue /next-impl/docker-services/). Database connections build on the Services foundations (DS-001 to DS-006), which run immediately before this package when database tooling is approved: connections are Services connections (identity, storage, states, execution target, grants), schemas and objects are Services resource trees, query output and logs are Services streams, credentials use the shared credential store, and permissions use the effect classes of ADR 0068 (Inspect reads, Operate changes data, Destroy drops or truncates, Execute runs arbitrary statements; an operation may need several). Do not build a second connection manager, resource tree, stream mechanism, permission system or secrets store. Database semantics stay in the database provider. The Database tool window uses the Services components.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. If this package is approved, database objects publish the `db.*` keys so packs can map them.

## Amendment 2026-12-25: what the Services foundations still lack for databases (DS-006)

Found while reviewing Stage A against this package (/docs/docs/roadmap/docker-services-validation.md#ds-006). Add these to the shared contract here, unless a Docker package needed them first:

- **An action has no input of its own.** A statement, a new name or a limit has nowhere to go. Extend `ServiceAction` with typed fields like those of a run type, shown in the confirmation; do not pass them through a side channel.
- **A stream carries lines only.** A result set needs columns, types and paging. Reuse the page bounds of resource lists; do not put a table into log lines.
- **The declared program is optional**, so a driver compiled into Sorite fits the provider interface. A driver that opens its own network connection needs the single outbound policy (PF-012); the program broker's address check does not cover it.
