# P4E-061 — Sorite Dependency Injection Explorer (`sorite.injection`)

**Task identifier:** P4E-061. **Phase:** Phase 4E — First-party extensions. **Priority:** P1 (*Proposed*). **Owner idea:** Sorite project conversation, 2026-12-19: owner explicitly selected Dependency Injection Explorer and requested specification and addition to Phase 4E, reusing existing functionality and consolidating overlap. Detailed design below is *Proposed*; no early implementation authorised.

## Objective

Cross-framework registrations, lifetimes and dependency graphs, integrated with the existing Sorite workbench and authoritative providers.

## Extension identity

- Id: `sorite.injection`; display name: Sorite Dependency Injection Explorer; category: `frameworks`; proposed directory: `/extensions/frameworks/dependency-injection/`.
- Bundled first-party; default enabled (*Proposed*); workspace enablement yes. Activation: Explicit DI inspector or supported registration navigation. No implicit external execution, connection, listener or data collection.

## Owner requirements

Deliver Dependency Injection Explorer with cross-framework registrations, lifetimes and dependency graphs. Reuse existing functionality and consolidate overlapping features; the following design details, priorities and provider choices are proposed.

## Relevant architectural context

Approved extension contracts/registries (ADR 0055, Phase 3A, ADRs 0070–0074, 0078); native unified UI and appearance roles (ADR 0065), credential store (ADR 0091), AI isolation (ADR 0092). Use host-mediated capability negotiation, source revisions and provider provenance.

## Dependencies and prerequisites

P4E-001; P4-020/021; P4E-002/016; optional P4E-066/069 contributions. Verify delivered capabilities against code and ledgers; retain existing approval gates. Optional contributions do not impose direct extension crate dependencies or circular prerequisites.

## Existing implementation to inspect or reuse

Inspect the prerequisites and their authoritative contracts before implementation; reuse existing editor/document/diagnostic, process, toolchain, test, artifact, graph, preview, connection and schema services wherever the functional requirements name them. If existing extension owns a feature, extend or consume its shared contract rather than create a second backend or registry.

## Functional requirements (*Proposed*)

- Shared projection of P4-020/021 DI facts: service/implementation, registration source, lifetime/scope, conditional/profile/keyed/generic registrations and consumer relationships. ASP.NET Core/.NET first; Spring and Angular through their own provider facts, no second DI analysis engine.
- Graph/tree with search, root/service filters, resolve interface-to-implementation candidates, navigate registration/consumer and explain provenance. Label static, evaluated and observed facts and active configuration; distinguish unknown, multiple and absent registrations.
- Use existing provider-backed inspections for cycles, missing registrations, captive dependencies and lifetime mismatches with framework-specific semantics (not .NET lifetime rules applied universally). Reuse Architecture renderer and Problems; no claims of complete runtime resolution.
- Optional evaluated container evidence only through explicit approved application execution using framework tooling; no automatic instantiation or arbitrary service resolution, credentials/secret values excluded.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers and decorations as applicable | `sorite.injection.*` | Register through approved host contracts; exact contribution IDs and native placement established from the existing workbench. Reuse existing tool windows/editor tabs and accessible list/table alternatives. |

## Architectural and integration requirements

- Bundled compiled-in Rust pattern, format 5 manifest, composition-root registration; use declarative contributions where sufficient. No executable extension runtime, no dependency on ide-core or another extension (ADR 0078).
- Manifest-declared settings and appearance roles, single command path, revision-aware document/undo, common decoration/layout budgets. Any new host contract is the smallest needed change owned by shared crate; review before consumers depend on it.
- Preserve existing state and core features when disabled. No parallel semantic engine, sampler, runner, connection pool, store or preview framework.

## Performance and resource requirements

- Disabled means no exclusive registrations, processes, watchers, timers, tasks or caches. Enabled but unused means no active background work, polling or connection. Reuse shared services; only active views subscribe.
- Heavy work off UI/session owner threads; cancellable generation-aware work, bounded queues/caches/input/output/streams with explicit overload behaviour. Honour viewport and large-document budgets.
- Record enabled/disabled startup, binary size, process-tree memory/CPU, activation and interaction latency, resource reclamation against Phase 4H; include tool/instrumentation overhead when applicable. Measurements advisory, never CI gates; deterministic safety checks may gate.

## Security and data-integrity requirements

Workspace trust, root and effect permissions enforced by Rust host; explicit network and execution consent; credential service, AI-off guarantees and no raw secrets in logs/ordinary settings/AI. Bound untrusted input size/depth/time and retention. No implicit installs, uploads, remote mutations or agent-driven external effects; exact target and revision checks, reviewed writes and undo where applicable. Treat configs, tools, previews, artifacts and imported reports as hostile. Do not claim cancellation rolls back external effects.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64. Record actual provider/platform coverage, CI vs physical evidence and unsupported capabilities; physical/owner checks in FINAL-000.

## Exclusions and scope boundaries

No duplicate foundational backend, unsupported capability fabrication, new executable extension runtime or general-purpose remote development. Provider-specific operations fail closed; advanced scope may be deferred only by owner decision.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, native light/dark and accessibility tests.
- Conditional/keyed/open generic .NET registrations, Spring profiles/scopes, Angular hierarchical injectors, cycles and dynamic registrations; fixture facts match provider; unsupported runtime paths remain unknown.

## Measurable acceptance criteria

- Feature-specific tests above pass, requirement-to-evidence trace, actual tool versions and honest coverage/limitations recorded.
- Existing state and authoritative features preserved; ADR 0078 boundary test passes, exclusive resources reclaimed after disable, performance measurements recorded.
- Real native screenshots demonstrate populated workflow and failure/unsupported state.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits under product-documentation.md.
- Phase 4E validation ledger, roadmap row, compatibility matrices; proposed ADRs for significant shared contract/tool/security decisions using next free number.
- Follow queue README checks and commit protocol; no implementation before Phase 4E authorisation.

## Open owner decisions

Proposed enabled; shared DI fact/projection contract, provider rollout and approved runtime capture scope.

**Proposed checkpoint:** owner review of shared contracts and/or execution/security validation before dependent or live slices; confirm at P4E-001.
