# 0052: The core emits typed invalidation events

- Status: Accepted by the owner on 2026-12-10, subject to the clarifications recorded at the end of this record
- Date: 2026-12-09
- Builds on [0014](./0014-revision-safe-async-core.md), [0028](./0028-rendering-runtime-independence.md) and [0029](./0029-frontend-roles-after-phase-2-5h.md); audit findings A-7, D-2, P-2; specification: [shared contracts](../architecture/platform/shared-contracts.md#3-typed-invalidation-events)

## Context

The core reports change as `IdeEvent::Changed`. The WebView session host works out what changed by recomputing sixteen fingerprints after every job and emits about 25 typed events from them. The egui app has no such events, a native workbench would have to rebuild them, and AI and extensions have nothing to subscribe to. Each new subsystem adds a fingerprint to a frontend adapter.

The session host's event vocabulary is itself well designed: coarse invalidations that carry identity and no payload, with consumers pulling what they show.

## Decision

- A closed **`Invalidation`** enum lives in `ide-contracts`. Variants are coarse and content-free.
- Each subsystem **marks** an invalidation where it mutates state. `Ide::poll` returns the coalesced set.
- The session host forwards them; its fingerprint reporters are removed one at a time.
- Subscriptions for extensions and AI are filtered by caller: an event is delivered only if the caller could run the matching query.
- Delivery stays bounded and coalesced per turn; save results are never dropped.
- New subsystems emit invalidations directly from acceptance of this ADR.
- **Not built:** arbitrary topics, payload-carrying events, synchronous listeners, vetoes, or anything on the typing path. Document changes are observed by revision through the existing bounded change feed.

## Alternatives considered

- **Keep fingerprinting.** No core change, but cost grows with subsystems and open documents, and no other consumer can observe changes.
- **A general publish and subscribe bus.** Flexible; impossible to bound or reason about, and a ready exfiltration channel if payloads are allowed.
- **Payload events.** Fewer round trips; bypasses permission checks and redaction, and couples consumers to internal state.

## Consequences

- Frontends, AI and extensions observe the same events.
- Steady-state work in the session host should fall; this is to be measured, not assumed.
- Adding an event is a contract change with a version.
- Subsystems must mark every mutation; a missed mark is a stale view, caught by the existing bridge tests during migration.

## Validation

Package PF-004: tasks, terminals and AI migrated first; bridge tests unchanged; a workload with many open documents shows owner-thread work per job independent of their number.

## Owner clarifications (2026-12-10)

The owner accepted this record with the following requirements. They are part of the decision.

- **Delivery is bounded** per consumer and per owner turn. When a consumer's pending set overflows, its entries collapse into a single `Resync` for the affected area, which obliges the consumer to pull that area again. Overflow never drops a change silently and never grows memory.
- **Resynchronisation is reliable**: after a `Resync` the consumer's next pull returns the current state with its revision, so a missed intermediate event cannot leave a consumer stale.
- **Results are revision-aware**: every pull names or returns the revision, epoch or generation it reflects, and a consumer discards results older than what it already holds.
- Event delivery to extensions, AI and contributed observers happens off the typing and rendering paths and can never delay them.

## Stage B checkpoint (2026-12-11)

The owner accepted the delivered invalidations and the documented remaining migrations (ledger PF-004). Invalidations for toolchain discovery and installs and for output channels, requested by the native frontend, come with PF-011 under a contract version change.
