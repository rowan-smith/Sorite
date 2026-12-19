# P4E-021 — Sorite CI/CD (`sorite.cicd`)

**Task identifier:** P4E-021. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** 2026-12-19, Sorite project conversation: "Pipeline visualisation and failure investigation". The owner requested this extension and its addition to P4E. Detailed scope below is proposed; decisions remain subject to owner review.

## Objective

Pipeline intelligence, run/job graphs, logs/artifacts, failure-to-source navigation and reviewed actions within Sorite, reusing shared intelligence and services.

## Extension identity

- Id: `sorite.cicd`; display name: Sorite CI/CD; category: `build-tools`; directory: `/extensions/build-tools/cicd/` (category/directory proposed).
- Bundled first-party, default enabled (*Proposed*); workspace enablement yes. Lazy activation on relevant file/context or explicit command/view; no automatic external connection, execution or collection.

## Owner requirements

Pipeline visualisation and failure investigation (P1). Implementation details and provider ordering below are proposed, not permission to begin early.

## Relevant architectural context

Use approved P4E contracts, shared registries, native unified UI, ADRs 0055, 0070–0074, 0078, 0065, 0091 and 0092. Optional integration is host-mediated, never a direct extension crate dependency.

## Dependencies and prerequisites

P4E-001; Phase 3 037; P4-023/024/030/032; optional P4E-002/014. Confirm actual delivery from code and ledgers; gated dependencies remain gated.

## Existing implementation to inspect or reuse

Shared Git/hosted review provider, schema, test and task services; graph components; CI/CD tool window, run/log/artifact tabs, compare and reviewed action commands.

## Functional requirements (*Proposed*)

- Static workflow intelligence for GitHub Actions first, GitLab CI, Azure Pipelines, Bitbucket Pipelines and Jenkins progressively; schema, references and job dependencies, unresolved matrix/includes explicitly marked.
- Explicit repository/account connection; lazy paginated workflows, runs, jobs, steps, status, timings, triggering revision and dependency graphs. Active subscriptions only where supported, bounded backoff and stale/disconnected labels.
- Bounded logs, search/folding, failed-test and diagnostic extraction; navigate to exact source revision/path or display uncertainty. Compare comparable jobs/runs, correlate change-impact evidence without claiming causation.
- Artifact metadata and approved download, size/checksum checks where supported, safe preview of test reports. No automatic extraction or execution.
- Reviewed rerun, cancel and dispatch: exact provider, repository, run/ref and parameters; revalidate. Local reproduction proposes task and prerequisites for separate execution approval. No copying production secrets.
- First vertical slice read-only GitHub Actions failure-to-source navigation; other providers and mutations after review.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers | `sorite.cicd.*` | Shared Git/hosted review provider, schema, test and task services; graph components; CI/CD tool window, run/log/artifact tabs, compare and reviewed action commands. Final IDs follow host registry conventions. |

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
- Least-privilege scopes, separate read/download/action grants, hostile logs and annotations, sanitised paths, bounded archives, explicit remote and local execution consent; no agent mutations.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64; record CI vs physical evidence, unsupported capabilities and deferred physical checks in FINAL-000.

## Exclusions and scope boundaries

No automatic remote mutation, autonomous remediation, new extension runtime or separate backend where shared infrastructure exists. Unsupported/provider-specific operations must fail closed. Additional scope requires owner review.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, accessibility and native light/dark tests.
- Fake provider and approved disposable repositories: rate limits, pagination, exact revision mapping, malformed logs/annotations, traversal archives, revoked grants, stale run and dispatch target, cancellation.

## Measurable acceptance criteria

- Fixture statuses and failure mapping agree with provider; incorrect revision flagged; exact run approval enforced; no background polling while inactive.
- Boundary test passes; no exclusive resources after disable; document actual measurements and limitations.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits; follow product-documentation.md.
- Validation ledger entry, roadmap status and compatibility matrix; proposed ADR for significant contract/provider/security choices using next free number.
- Follow queue README checks and commit protocol.

## Open owner decisions

Provider rollout, client and auth scopes, default enablement, event strategy.

**Proposed checkpoint:** owner review after validation, particularly external effects/security and shared contracts; confirm schedule at P4E-001.
