# P4E-024 — Sorite Request Journey (`sorite.request-journey`)

**Task identifier:** P4E-024. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** 2026-12-19, Sorite project conversation: "Semantic and runtime request tracing". The owner requested this extension and its addition to P4E. Detailed scope below is proposed; decisions remain subject to owner review.

## Objective

Evidence-aware static/observed request graphs, spans, database/message links and latency/source navigation within Sorite, reusing shared intelligence and services.

## Extension identity

- Id: `sorite.request-journey`; display name: Sorite Request Journey; category: `code-quality`; directory: `/extensions/code-quality/request-journey/` (category/directory proposed).
- Bundled first-party, default enabled (*Proposed*); workspace enablement yes. Lazy activation on relevant file/context or explicit command/view; no automatic external connection, execution or collection.

## Owner requirements

Semantic and runtime request tracing (P2). Implementation details and provider ordering below are proposed, not permission to begin early.

## Relevant architectural context

Use approved P4E contracts, shared registries, native unified UI, ADRs 0055, 0070–0074, 0078, 0065, 0091 and 0092. Optional integration is host-mediated, never a direct extension crate dependency.

## Dependencies and prerequisites

P4E-001; P4E-002/003/011/016; P4-007–009/012/024/025/030; after 020/023/025 where delivered; P4E-015 optional. Confirm actual delivery from code and ledgers; gated dependencies remain gated.

## Existing implementation to inspect or reuse

Shared semantic facts, API contract, graph, existing trace ingestion, test and profiler services; Request Journey editor tab, evidence inspector and contextual navigation commands.

## Functional requirements (*Proposed*)

- Start from endpoint, request, trace, handler, message or observed SQL; bounded graph/timeline of middleware, calls, database operations, outgoing requests, message flows and related tests.
- Distinguish static possible paths, observed trace/span edges, inferred correlations and gaps. Preserve evidence, confidence, freshness, revision and configuration; no claim of exhaustive execution.
- Reuse Observability ingestion; correlate explicit trace/span IDs, message IDs, links and provider SQL evidence. Timestamp proximity alone is hypothesis, not verification.
- Display latency, async/overlapping spans, errors and critical path where computable; do not sum overlapping timings or assume clocks synchronised. Navigate to recorded source revision.
- Progressive expansion, filters, side-by-side static/observed views, trace comparisons, sanitised exports, related test and impact evidence.
- First slice ASP.NET endpoint plus recorded local trace; optional EF Core, Query Profiler, Messaging (including Zenoh), Protobuf and Kubernetes contributions. Missing/disabled providers degrade cleanly. Schedule after contributing capabilities, not numeric order.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers | `sorite.request-journey.*` | Shared semantic facts, API contract, graph, existing trace ingestion, test and profiler services; Request Journey editor tab, evidence inspector and contextual navigation commands. Final IDs follow host registry conventions. |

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
- No automatic collection, instrumentation, launch, replay or network; approved trace sources, scope checks, redacted payloads/headers/SQL, no agent mutation or independent trace store.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64; record CI vs physical evidence, unsupported capabilities and deferred physical checks in FINAL-000.

## Exclusions and scope boundaries

No automatic remote mutation, autonomous remediation, new extension runtime or separate backend where shared infrastructure exists. Unsupported/provider-specific operations must fail closed. Additional scope requires owner review.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, accessibility and native light/dark tests.
- Async/missing spans, sampling, duplicate IDs, clock skew, dynamic branches, unrelated timestamps, source revision mismatch, disabled providers and bounded expansion.

## Measurable acceptance criteria

- Observed edges trace to evidence, static paths remain distinct, missing spans visible, no double counting; exact revision or uncertainty; disable releases exclusive resources only.
- Boundary test passes; no exclusive resources after disable; document actual measurements and limitations.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits; follow product-documentation.md.
- Validation ledger entry, roadmap status and compatibility matrix; proposed ADR for significant contract/provider/security choices using next free number.
- Follow queue README checks and commit protocol.

## Open owner decisions

Baseline trace mapping contract, optional provider scope, retention/redaction and default enablement.

