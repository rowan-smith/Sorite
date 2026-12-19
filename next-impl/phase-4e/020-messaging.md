# P4E-020 — Sorite Messaging (`sorite.messaging`)

**Task identifier:** P4E-020. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** 2026-12-19, Sorite project conversation: "RabbitMQ, Kafka, NATS, Zenoh and service buses". The owner requested this extension and its addition to P4E. Zenoh explicitly added by the owner. Detailed scope below is proposed; decisions remain subject to owner review.

## Objective

Broker and Zenoh exploration, safe inspection, reviewed publishing/query/replay, message-flow and source navigation within Sorite, reusing shared intelligence and services.

## Extension identity

- Id: `sorite.messaging`; display name: Sorite Messaging; category: `services`; directory: `/extensions/services/messaging/` (category/directory proposed).
- Bundled first-party, default enabled (*Proposed*); workspace enablement yes. Lazy activation on relevant file/context or explicit command/view; no automatic external connection, execution or collection.

## Owner requirements

RabbitMQ, Kafka, NATS, Zenoh and service buses (P1). Implementation details and provider ordering below are proposed, not permission to begin early.

## Relevant architectural context

Use approved P4E contracts, shared registries, native unified UI, ADRs 0055, 0070–0074, 0078, 0065, 0091 and 0092. Optional integration is host-mediated, never a direct extension crate dependency.

## Dependencies and prerequisites

P4E-001; DS Stage A; P4-007–009/012/016; optional P4E-002/007/011/025. Confirm actual delivery from code and ledgers; gated dependencies remain gated.

## Existing implementation to inspect or reuse

Services connection/resource/stream and effect permissions; shared data viewer, semantic navigation, graph and schema contributions. Services tree, message inspector, Zenoh key-expression explorer, explicit subscribe/query/publish commands.

## Functional requirements (*Proposed*)

- Explicit connection/session profiles, endpoints, identity, TLS, credential references and capability negotiation. Multiple independent connections. Never automatically connect or discover remote peers.
- RabbitMQ exchanges, queues, bindings and consumers; Kafka topics, partitions, groups and lag; NATS subjects, JetStream streams and consumers; Azure Service Bus queues, topics and subscriptions. Other service buses proposed later. Preserve provider-specific semantics and freshness.
- **Zenoh is a first-class supported provider**, not a queue emulation. Support explicit peer/client/router session configuration, validated key expressions and selectors, observed publishers/subscribers/queryables, bounded sample streams, encoding, timestamps and QoS metadata where available. Explore authorised router/admin metadata read-only; storage discovery and query results where supported. Distinguish discovered, declared and observed entities; do not claim a complete key-space inventory. Support explicitly reviewed scoped subscriptions, queries and put operations; queryables can execute remote application behaviour, so queries are not automatically harmless reads. No admin-space writes, DELETE, implicit multicast scouting or wildcard subscriptions without explicit scope approval; initial slice excludes administrative mutations. Use supported Zenoh APIs and version-aware key-expression parsing, not an independent protocol stack. References: https://zenoh.io/docs/manual/abstractions/ and https://zenoh.io/docs/manual/access-control/.
- Bounded payload/header/metadata inspection with shared JSON/binary/schema previews. Distinguish genuine non-consuming browse from delivery, lock, ack, requeue, offset and delivery-count changes; refuse unsupported safe browse or separately review effects. No hidden consumption.
- Filter sampled messages, inspect dead-letter reasons, explicitly review publish/replay/redrive with exact target, routing key/subject, payload, count, duplicate/ordering risks and side effects. No automatic ack, purge, offset reset or destructive admin.
- Provider-backed producer/consumer and Zenoh publish/subscribe/queryable source navigation, observed/declared message-flow graphs; optional Protobuf/schema registry/AsyncAPI integration through shared contracts.
- Proposed slices: RabbitMQ vertical slice first, then Kafka, NATS, Zenoh and Azure Service Bus; each gets an independent capability matrix and real integration evidence or is labelled unverified.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers | `sorite.messaging.*` | Services connection/resource/stream and effect permissions; shared data viewer, semantic navigation, graph and schema contributions. Services tree, message inspector, Zenoh key-expression explorer, explicit subscribe/query/publish commands. Final IDs follow host registry conventions. |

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
- Separate connect, browse, subscribe, query, consume, publish, replay and admin effects; revalidate exact target and authorisation. No secrets or raw payloads in logs/AI. Bound wildcard scope, sample rates and query replies. No agent mutations. Cancel owned sessions only; uncertain effects reconciled.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64; record CI vs physical evidence, unsupported capabilities and deferred physical checks in FINAL-000.

## Exclusions and scope boundaries

No automatic remote mutation, autonomous remediation, new extension runtime or separate backend where shared infrastructure exists. Unsupported/provider-specific operations must fail closed. Additional scope requires owner review.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, accessibility and native light/dark tests.
- Fake providers and disposable RabbitMQ/Kafka/NATS/Zenoh fixtures; service bus emulator or approved sandbox. Test ACLs, safe-browse invariants, redelivery, offsets, malformed payloads, Zenoh selector matching and bounded wildcard streams, denied query/admin actions, session cleanup and stale target.

## Measurable acceptance criteria

- Safe browse does not change delivery/offset state in supported fixtures; Zenoh key-expression and query/reply fixtures match authoritative API behaviour; effectful actions require scoped approval; disable leaves external resources intact.
- Boundary test passes; no exclusive resources after disable; document actual measurements and limitations.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits; follow product-documentation.md.
- Validation ledger entry, roadmap status and compatibility matrix; proposed ADR for significant contract/provider/security choices using next free number.
- Follow queue README checks and commit protocol.

## Open owner decisions

Broker/client catalogue and licences, Zenoh client/version and discovery policy, service bus fixture, remote connection gates, default enablement.

**Proposed checkpoint:** owner review after validation, particularly external effects/security and shared contracts; confirm schedule at P4E-001.
