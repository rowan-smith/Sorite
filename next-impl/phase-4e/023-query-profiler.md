# P4E-023 — Sorite Query Profiler (`sorite.query-profiler`)

**Task identifier:** P4E-023. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** 2026-12-19, Sorite project conversation: "SQL execution plans and performance". The owner requested this extension and its addition to P4E. Detailed scope below is proposed; decisions remain subject to owner review.

## Objective

Execution plans, operator metrics, comparisons, evidence-based tuning hints and optional ORM correlation within Sorite, reusing shared intelligence and services.

## Extension identity

- Id: `sorite.query-profiler`; display name: Sorite Query Profiler; category: `databases`; directory: `/extensions/databases/query-profiler/` (category/directory proposed).
- Bundled first-party, default enabled (*Proposed*); workspace enablement yes. Lazy activation on relevant file/context or explicit command/view; no automatic external connection, execution or collection.

## Owner requirements

SQL execution plans and performance (P2). Implementation details and provider ordering below are proposed, not permission to begin early.

## Relevant architectural context

Use approved P4E contracts, shared registries, native unified UI, ADRs 0055, 0070–0074, 0078, 0065, 0091 and 0092. Optional integration is host-mediated, never a direct extension crate dependency.

## Dependencies and prerequisites

P4E-001; P4-028/029 gated; DS Stage A where applicable; optional P4E-002/015. Confirm actual delivery from code and ledgers; gated dependencies remain gated.

## Existing implementation to inspect or reuse

Existing database connections/providers, credentials, execution and SQL intelligence, graph and profiling views; Explain/Import Plan, reviewed actual profiling and compare commands.

## Functional requirements (*Proposed*)

- Provider-specific plan support for PostgreSQL, SQL Server, MySQL-compatible engines and SQLite; estimated plans and offline import first. Database-connected work waits for approved database tooling.
- Tree/graph and raw plan viewer: operators, estimated/actual rows, cost, timing, loops, I/O, memory where available; preserve units and inclusive/exclusive distinctions. Costs are not milliseconds and not comparable across engines.
- Actual execution profiling only after explicit review of statement, database, parameters, execution mode, timeout and effects. Initial actual profiling restricted to approved read-only development queries; reject writes or unknown effects. EXPLAIN ANALYZE can execute SQL; no automatic execution.
- Compare saved plans and measured runs with engine/version, schema, parameters redacted, cache/warmup and run conditions. Evidence-linked tuning hints and possible index candidates; no claims of guaranteed gains.
- Optional ORM/trace correlation and bounded sanitised query history/export; no automatic traffic capture.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers | `sorite.query-profiler.*` | Existing database connections/providers, credentials, execution and SQL intelligence, graph and profiling views; Explain/Import Plan, reviewed actual profiling and compare commands. Final IDs follow host registry conventions. |

## Architectural and integration requirements

- Compiled-in Rust extension, format 5 manifest, composition-root registration; no new executable runtime, no dependency on ide-core or another extension (ADR 0078).
- Manifest settings (ADR 0074), appearance roles and icons (ADR 0065), native registered views, keyboard and accessible list/table alternatives.
- Reuse shared connection, process, graph, document and intelligence services as applicable; no duplicate stores or registries. Record missing contracts and propose smallest shared change; stop for owner review before dependents consume changed contracts.
- Deliver vertical slices; optional providers degrade honestly when disabled; owner approval before deferring required scope.

## Performance and resource requirements

- Disable-is-dead: no registrations, processes, watchers, timers, tasks or caches. Unused: no polling or background work beyond bounded registration/discovery.
- Heavy work off UI and session owner threads; cancellable, generation-aware operations; bounded queues, caches, streams, parsing and outputs with stated overload behaviour.
- Measure enabled/disabled startup, memory, CPU, activation, interaction, executable size and resource reclamation against Phase 4H baseline, including subprocesses. Advisory measurements, never CI gates; deterministic resource-safety checks may gate.

## Security and data-integrity requirements

- Host-enforced workspace trust, per-root permissions, execution and network consent; credentials via ADR 0091; AI isolation ADR 0092; no required AI. Size/depth/time/retention limits for hostile inputs.
- Server authorisation plus exact target approval; verify even estimated-plan effects, do not assume read-only flags or rollback guarantee safety. No DDL or unknown-effect profiling, no agent execution; cancellation may not stop server work; reconcile. Redact params/plans.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64; record CI vs physical evidence, unsupported capabilities and deferred physical checks in FINAL-000.

## Exclusions and scope boundaries

No automatic remote mutation, autonomous remediation, new extension runtime or separate backend where shared infrastructure exists. Unsupported/provider-specific operations must fail closed. Additional scope requires owner review.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, accessibility and native light/dark tests.
- Disposable engine fixtures and offline plans, unsupported metrics, timing nesting, malformed/large plans, write refusal, stale target, timeout/cancellation, credentials and cleanup.

## Measurable acceptance criteria

- Plan facts match native fixtures, missing metrics honest, actual execution never unapproved, writes refused; no duplicate connection pools.
- Boundary test passes; no exclusive resources after disable; document actual measurements and limitations.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits; follow product-documentation.md.
- Validation ledger entry, roadmap status and compatibility matrix; proposed ADR for significant contract/provider/security choices using next free number.
- Follow queue README checks and commit protocol.

## Open owner decisions

Database approval, first engines, actual profiling policy, plan retention and default enablement.

**Proposed checkpoint:** owner review after validation, particularly external effects/security and shared contracts; confirm schedule at P4E-001.
