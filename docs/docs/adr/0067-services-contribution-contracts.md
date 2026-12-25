# 0067: Services contribution contracts

- Status: Accepted by the owner on 2026-12-11 with the amendments below. Before: Proposed (2026-12-11). Built so far: DS-002 (resources, actions, filters, details and the window), DS-003 (streams and metrics) and DS-004 (connections), all on 2026-12-25 with a test service. Reviewed at [checkpoint A](../roadmap/docker-services-validation.md#ds-006) (DS-006, 2026-12-25).
- Date: 2026-12-11
- Builds on [0051](./0051-contribution-registries.md) (registries), [0052](./0052-core-invalidation-events.md) (invalidations), [0054](./0054-subsystem-ownership.md) (subsystems), [0055](./0055-extension-platform.md) (extension platform) and [0057](./0057-execution-targets-and-remote-boundaries.md) (execution targets); specification: [Services and service connections](../architecture/platform/services.md); plan: [Docker services extension](../roadmap/docker-services.md)

## Context

The owner asked for a Docker extension and a reusable Services tool window that any extension can fill: hierarchical resources, connections, status, menus and toolbars, filtering, inspection, streaming logs, metrics and detail views.

The presentation registry (PF-010) already lets a contribution declare a view whose data comes from a registered query. Its tree pages hold a whole subtree at once, have no node identity across refreshes, no incremental update, no status, filter, toolbar, selection, detail pane, stream or metric, and refresh only on the closed list of core invalidation kinds. A Docker host with thousands of images and containers, changing every second, does not fit that model.

## Decision

1. **A Services subsystem in the core** (ADR 0054) owns the Services tool window's state: connections (ADR 0068), caches, subscriptions, streams, metric samplers and operation records. Frontends draw it with first-party components; there is no provider markup and no custom content.
2. **One provider contract, `sorite.services.resources` 1.0**, with data types in `ide-contracts`: lazy children by node with pages and a pushed-down filter, details made of form, table, text and Markdown sections, declared actions with a service class, operations with progress and cancellation, a watch that reports changed node ids, line streams and metric samples. The shapes are on the specification page.
3. **Kinds, actions, connection kinds and filters are data.** A provider declares them in its manifest (Tier 0); the core validates and enforces them. The core treats resource kinds as opaque ids and holds no knowledge of any service.
4. **Incremental by default.** A new invalidation `Services { connection }` carries a coalesced, bounded set of changed node ids (contract version change of `Invalidation`, as ADR 0052 requires). Overflow and reconnection collapse to "everything for that connection" and advance its epoch.
5. **Streams reuse output channels** (PF-011) and **metrics are bounded rings**. Both run only while something shows them, with backpressure by dropping the oldest data and marking the gap.
6. **Bounds are public constants** checked by the core on every reply (specification table), like the PF-010 limits.
7. **Reserved chrome stays reserved.** Trust, consent, destructive confirmations and connection grants are first-party dialogs; a provider cannot draw or theme them.
8. **No speculative generality.** Only shapes that Docker needs and a second consumer (database connections in P4-028, a future cluster provider) would plausibly reuse are added. Anything Docker-specific stays in the Docker package.

## Alternatives considered

- **Extend `TreePage` only (larger pages, more refresh kinds).** Small change; cannot express lazy expansion, stable identity, filters or streams without re-pulling whole trees.
- **A Docker tool window in the core.** Fastest; contradicts the owner's requirement that Docker stays outside the core and that the window is reusable.
- **Tier 3 custom view per provider.** Maximum flexibility; needs the isolated surface and a runtime, costs a process per view, and breaks browser and remote parity.

## Consequences

- The window works in the native workbench, a future browser frontend and with remote connections without change, because frontends only see bounded data.
- Database connections (P4-028, still gated) can reuse connections, details and streams instead of inventing their own.
- `Invalidation` and the presentation contract gain a minor version.
- The native frontend track must draw the new view kind (tree with lazy nodes, toolbar, filter, detail pane); it builds on NF-022's declarative components.

## Validation

Stage A of the [plan](../roadmap/docker-services.md): DS-002 and DS-003 implement the shapes with a synthetic provider (lazy tree of 100,000 nodes, a churn generator, a stream and a sampler), tests for every bound and for cancellation on revocation, and the checkpoint DS-006.

## Owner decision (2026-12-11)

The owner approved the Docker services plan, decisions D1 to D9 and this record on 2026-12-11, subject to amendments. This is approval of the plan and the architectural direction only: implementation waits for the approved prerequisites (see the [plan](../roadmap/docker-services.md#owner-decision-2026-12-11)). No executable extension runtime is selected or approved by it. The amendments that bind this record:

- **Reusable, not speculative.** Services stays usable by Docker, databases and future resource providers, but gains only what a real use case needs. It extends the existing presentation, command, output, notification, execution and permission infrastructure wherever that fits, instead of building parallel mechanisms.
- **Databases reuse it.** P4-028 and P4-029 (database tooling, still separately gated) build on the Services connections, resource trees, streams and permission classes. No second connection manager, resource tree, stream mechanism or permission system is built for databases.
- **No Docker terminology** in Services contracts, the core or frontends. The native frontend draws bounded data with the existing unified UI components.
- **Global resource limits** apply across connections, providers, operations, streams, metric series and pending jobs, in addition to the per-connection bounds; event floods are coalesced, hidden views are never polled, and inactive resources are released.
- **Cancellation is described honestly.** Cancelling a local process, cancelling an operation in the service and undoing a completed action are three different things; an operation's record says which of them happened, and an uncertain outcome is reported and reconciled with the service's actual state, never assumed.
