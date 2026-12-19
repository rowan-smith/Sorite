# P4E-069 — Sorite Spring Boot (`sorite.java.spring`)

**Task identifier:** P4E-069. **Phase:** Phase 4E — First-party extensions. **Priority:** P2 (*Proposed*). **Owner idea:** Sorite project conversation, 2026-12-19: owner explicitly selected Spring Boot and requested specification and addition to Phase 4E, reusing existing functionality and consolidating overlap. Detailed design below is *Proposed*; no early implementation authorised.

## Objective

Beans, injection, endpoints, configuration and application workflows, integrated with the existing Sorite workbench and authoritative providers.

## Extension identity

- Id: `sorite.java.spring`; display name: Sorite Spring Boot; category: `frameworks`; proposed directory: `/extensions/frameworks/spring-boot/`.
- Bundled first-party; default enabled (*Proposed*); workspace enablement yes. Activation: Spring project/contextual view or explicit runtime discovery. No implicit external execution, connection, listener or data collection.

## Owner requirements

Deliver Spring Boot with beans, injection, endpoints, configuration and application workflows. Reuse existing functionality and consolidate overlapping features; the following design details, priorities and provider choices are proposed.

## Relevant architectural context

Approved extension contracts/registries (ADR 0055, Phase 3A, ADRs 0070–0074, 0078); native unified UI and appearance roles (ADR 0065), credential store (ADR 0091), AI isolation (ADR 0092). Use host-mediated capability negotiation, source revisions and provider provenance.

## Dependencies and prerequisites

P4E-001; P4-021/037; P4E-061 DI projection; P4E-017 API contract; P4E-039; optional P4E-006/024. Verify delivered capabilities against code and ledgers; retain existing approval gates. Optional contributions do not impose direct extension crate dependencies or circular prerequisites.

## Existing implementation to inspect or reuse

Inspect the prerequisites and their authoritative contracts before implementation; reuse existing editor/document/diagnostic, process, toolchain, test, artifact, graph, preview, connection and schema services wherever the functional requirements name them. If existing extension owns a feature, extend or consume its shared contract rather than create a second backend or registry.

## Functional requirements (*Proposed*)

- Reuse Spring/Java tooling for beans, component scanning, injection qualifiers/scopes, conditional registrations and profiles; contribute DI facts with provenance and active configuration, no separate bean engine. Static conditions incomplete when evaluation required.
- Endpoint explorer for supported Spring MVC/WebFlux mappings, request metadata and OpenAPI association; generate editable request via shared HTTP format, never send automatically. Navigate configuration properties, profile files, bind targets, controllers/services and JPA relationships where provider supports.
- Reviewed project/template creation through Scaffolder; run configurations and health/Actuator metadata only from explicitly approved app/endpoint, no automatic startup, no secret-bearing environment/actuator dumps or admin operations.
- Expose static/evaluated/observed facts separately; optional migration/Request Journey/Dev Environments integrations through host, preserve framework version and build context.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers and decorations as applicable | `sorite.java.spring.*` | Register through approved host contracts; exact contribution IDs and native placement established from the existing workbench. Reuse existing tool windows/editor tabs and accessible list/table alternatives. |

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
- Spring Boot version fixtures, profiles/conditional beans, qualifiers, MVC/WebFlux mappings, JPA/provider gaps, secret redaction, denied launch/network, exact source nav; authoritative provider comparisons.

## Measurable acceptance criteria

- Feature-specific tests above pass, requirement-to-evidence trace, actual tool versions and honest coverage/limitations recorded.
- Existing state and authoritative features preserved; ADR 0078 boundary test passes, exclusive resources reclaimed after disable, performance measurements recorded.
- Real native screenshots demonstrate populated workflow and failure/unsupported state.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits under product-documentation.md.
- Phase 4E validation ledger, roadmap row, compatibility matrices; proposed ADRs for significant shared contract/tool/security decisions using next free number.
- Follow queue README checks and commit protocol; no implementation before Phase 4E authorisation.

## Open owner decisions

Proposed enabled; Spring tooling licences/versions, first endpoint coverage and Actuator allowlist; owner review for live discovery.

**Proposed checkpoint:** owner review of shared contracts and/or execution/security validation before dependent or live slices; confirm at P4E-001.
