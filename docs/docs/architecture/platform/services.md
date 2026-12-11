---
title: Services and service connections
sidebar_label: Services (proposed)
---

# Services and service connections

:::info[Status]

**Proposed** with [ADR 0067](../../adr/0067-services-contribution-contracts.md) (Services contracts), [ADR 0068](../../adr/0068-service-connections-and-privileged-service-permissions.md) (connections and permissions) and [ADR 0069](../../adr/0069-hosting-first-party-executable-providers.md) (hosting before a runtime exists). Nothing on this page is implemented. Plan and gap assessment: [Docker services extension](../../roadmap/docker-services.md).

:::

The Services tool window shows resources that live outside the workspace and that the person manages from the IDE: containers and images first, later database servers, clusters or cloud resources. The core owns the window, the connections, the permission checks and every bound. A **service provider** supplies the resources and carries out operations. Docker (`sorite.docker`) is the first provider.

This page fixes the minimum shapes. It adds only what the Docker use cases need and what a second provider could reuse; nothing here names a Docker concept.

## Roles

```mermaid
flowchart LR
  F[Frontend<br/>Services tool window] -- pages, actions --> C[Core: Services subsystem<br/>connections, grants, bounds]
  C -- typed calls with a connection and a class --> P[Service provider<br/>sorite.docker]
  P -- structured argv --> X[ide-process]
  X --> E[(Engine on the connection's target)]
  C -- invalidations --> F
```

- **Frontend.** Draws pages of data with first-party components and sends action requests. It never sees a socket path, a credential or provider markup. A browser frontend is the same: it talks to the authoritative host, never to an engine.
- **Core (the authoritative host).** The `services` subsystem (ADR 0054) keeps connections, grants, subscriptions, streams and caches, validates every request and every reply, and cancels work when a grant or the trust of a root goes away.
- **Provider.** Answers typed calls for one connection at a time. It starts processes only through `ide-process` on the connection's execution target. It holds no state the core needs to stay correct.

## Model

```mermaid
flowchart TD
  K[Service kind: Docker] --> C1[Connection: Local Docker]
  K --> C2[Connection: Development server]
  C1 --> G1[Group: Containers]
  C1 --> G2[Group: Compose projects]
  G1 --> N1[Resource: api-1<br/>status running]
  G2 --> N2[Resource: shop<br/>project] --> N3[Resource: web<br/>service]
```

| Term | Meaning |
|---|---|
| **Service kind** | A registered provider family (`sorite.docker/engine`). Declares its connection kinds, resource kinds and actions as data. |
| **Connection** | One configured endpoint of a kind, with its own id, configuration, state, execution target and grants ([ADR 0068](../../adr/0068-service-connections-and-privileged-service-permissions.md)). |
| **Resource node** | One row: an opaque, provider-chosen `NodeId` stable across refreshes, a resource kind, a label, optional description, icon, status and up to eight cells. Groups are nodes too. |
| **Resource kind** | Declared by the provider (`container`, `image`, `compose-service`…). Decides the icon, which actions apply and which detail view opens. The core treats it as an opaque id. |
| **Action** | Declared data: id, title, icon, the kinds it applies to, where it appears (toolbar, context menu, inline), its **service class** (inspect, operate, destroy, execute), whether it needs confirmation and with what text, and how many nodes it accepts at once. |
| **Detail view** | Sections drawn by host components: key-value form, table, text, Markdown. Fields may be marked sensitive. |
| **Stream** | A bounded, line-oriented output tied to a node: logs, build output, progress. |
| **Metric series** | A bounded ring of numeric samples tied to a node: CPU, memory, network. |

## Contract `sorite.services.resources` 1.0

Data shapes live in `ide-contracts` (wire module); the provider trait is a runtime type in the same crate, so a provider crate depends on contract crates only (ADR 0069). Sketch, names to be fixed by DS-002:

```rust
pub struct NodeId(String);            // opaque, at most 256 bytes, stable for the resource's life
pub struct ResourceKindId(String);    // declared by the provider

pub struct ResourceNode {
    pub id: NodeId,
    pub kind: ResourceKindId,
    pub label: String,
    pub description: Option<String>,
    pub icon: Option<String>,          // a name from the icon registry (ADR 0065), never a path
    pub status: Option<Status>,
    pub cells: Vec<Cell>,              // existing Cell type, at most MAX_CELLS
    pub has_children: bool,            // children are fetched lazily
}

/// A semantic tone, never a colour: themes colour it.
pub struct Status { pub label: String, pub tone: Tone }  // Tone: Neutral | Active | Success | Warning | Error | Busy

pub struct ChildrenRequest { pub parent: Option<NodeId>, pub filter: Filter, pub page: Option<String> }
pub struct Filter { pub text: Option<String>, pub facets: Vec<(String, String)> } // facets are declared by the kind
pub struct ChildrenPage { pub nodes: Vec<ResourceNode>, pub next: Option<String>, pub total: Option<u32> }

pub enum ServiceClass { Inspect, Operate, Destroy, Execute }

pub struct Detail { pub title: String, pub sections: Vec<DetailSection> }
pub enum DetailSection {
    Fields { title: String, rows: Vec<Field> },           // Field { key, value, sensitive: bool }
    Table  { title: String, columns: Vec<String>, rows: Vec<Vec<Cell>> },
    Text   { title: String, text: String },
    Markdown { title: String, text: String },             // rendered as text-safe Markdown, no HTML
}

pub enum ServiceChange {                                  // from a provider's watch
    Nodes { ids: Vec<NodeId> },                           // at most 256, else Subtree or All
    Subtree { root: NodeId },
    All,
}

/// Implemented by a service provider. Every method is asynchronous through
/// the core's job model: it is called on a worker, takes a CallContext with
/// a deadline and cancellation, and never blocks the owner thread.
pub trait ServiceProvider: Send + Sync {
    fn describe(&self) -> ServiceKindDescriptor;          // also expressible as manifest data
    fn test_connection(&self, cx: &CallContext, c: &ConnectionContext) -> Result<ConnectionInfo, ContractError>;
    fn children(&self, cx: &CallContext, c: &ConnectionContext, r: &ChildrenRequest) -> Result<ChildrenPage, ContractError>;
    fn detail(&self, cx: &CallContext, c: &ConnectionContext, node: &NodeId) -> Result<Detail, ContractError>;
    fn invoke(&self, cx: &CallContext, c: &ConnectionContext, action: &str, nodes: &[NodeId], args: &Value) -> Result<OperationHandle, ContractError>;
    fn watch(&self, cx: &CallContext, c: &ConnectionContext, sink: ChangeSink) -> Result<WatchHandle, ContractError>;
    fn open_stream(&self, cx: &CallContext, c: &ConnectionContext, node: &NodeId, stream: &str, sink: LineSink) -> Result<StreamHandle, ContractError>;
    fn sample(&self, cx: &CallContext, c: &ConnectionContext, nodes: &[NodeId], sink: SampleSink) -> Result<StreamHandle, ContractError>;
}
```

`ConnectionContext` is built by the core: the connection id, its execution target, the non-secret configuration, the granted classes and a way to obtain a named secret **for this call only**. The provider never stores it.

### What the core does with each call

| Step | Rule |
|---|---|
| Before the call | Check the connection's grant for the action's class (ADR 0068), the trust of any workspace root the request came from, the caller's authority (ADR 0053), and the action's node limit. Destroy and Execute classes are confirmed natively first. |
| During | Deadline and cancellation from the request; one in-flight `children` call per node, coalesced; per-connection concurrency limit (8). |
| After | Bound and clean the reply before any frontend sees it (same limits and control-character removal as PF-010 pages), drop actions that are not declared, mask sensitive fields, then cache. |
| Revocation | Withdrawing a grant, disabling the provider, losing trust or deleting the connection cancels every call, watch, stream and sampler of that connection and clears its cache. |

### Incremental updates

- A shown connection has **one watch** (for Docker, one `docker events` process). A change names nodes; the core invalidates those cache entries and marks `Invalidation::Services { connection }` with the set of changed node ids (coalesced, at most 256, else the subtree or the whole connection).
- Frontends re-request only expanded nodes that changed. A reconnection or an overflowing event queue is treated as `All` for that connection and advances its epoch, the same way a target resynchronises (ADR 0057).
- With no Services view shown for a connection, its watch stops after a grace period (30 s). Nothing polls while hidden.

### Streams and metrics

- **Streams** reuse the output channel store (PF-011): each stream is a channel `services/<connection>/<stream>` with the existing bounds (2,000 lines, 512 KiB), pulled by sequence number. A stream is opened by a shown view or an explicit follow action, and closed when its last viewer goes away (logs may keep a bounded tail). When the reader falls behind, the provider's sink applies backpressure: lines are dropped oldest-first and the gap is marked, never buffered without bound.
- **Metrics** are rings of at most 120 samples per series and at most 32 series per connection. Sampling runs only while a metrics view is shown, and stops within one interval of it being hidden.

### Bounds (proposed)

| What | Bound | Overflow |
|---|---|---|
| Nodes per page | 500 (as PF-010) | `next` cursor |
| Cached nodes per connection | 20,000 | Least recently shown subtrees dropped |
| Pending change ids | 256 per connection | Collapses to `All` |
| Detail size | 256 KiB, 64 sections, 1,000 rows | Cut and marked truncated |
| Concurrent calls | 8 per connection, 32 overall | Queued, then refused with a typed error |
| Streams | 16 open per connection | Oldest unviewed closed |
| Operation history | 100 per connection | Oldest finished dropped |

## Connections

Connections are host state, not provider state ([ADR 0068](../../adr/0068-service-connections-and-privileged-service-permissions.md)).

```mermaid
stateDiagram-v2
  [*] --> Configured
  Configured --> NeedsGrant: no grant for this connection
  NeedsGrant --> Configured: person grants
  Configured --> Connecting: shown or used
  Connecting --> Connected
  Connecting --> Unavailable: engine not reachable
  Connected --> Unavailable: lost
  Unavailable --> Connecting: retry with backoff, or person asks
  Connected --> Idle: nothing shown past grace
  Idle --> Connecting: shown again
  Configured --> [*]: removed
```

- **Identity.** A `ConnectionId` assigned by the host, a display name, the service kind, the **connection kind** (declared by the provider: for Docker `socket`, `named-pipe`, `desktop`, `context`, and later `ssh`, `tcp-tls`, `wsl`), the execution target that reaches it, and the provider's non-secret configuration validated against the kind's declared fields.
- **Where it is stored.** User configuration, never the workspace. A workspace may *suggest* a connection (for example a Compose file); suggestions are shown, never applied.
- **Execution target.** Each connection names the target from which the engine is reached. It defaults to `Local`. It is independent of the workspace's target, so a local workspace may use a remote engine and the reverse.
- **Secrets.** Referenced by name; stored in the platform credential store (Phase 3 036). The provider receives a secret only inside one call's context.
- **Several at once.** Each connection has its own state, cache, watch, grants and limits.

## Lifecycle and cost

- Registering the provider is data: no process, thread or connection starts at IDE start-up (budget B-4: 64 KiB per inactive extension).
- The provider activates on `onView:services`, on one of its commands, or on a workspace containing a file it declares (bounded name check, not a scan), and only then can a connection connect.
- With no view shown, no follow open and no operation running, connections go Idle after the grace period and the provider deactivates after the extension idle grace, releasing processes and caches.

## Deployment modes

| Mode | Authoritative host | Engine reached from |
|---|---|---|
| Local | The desktop process | The local machine (`Local` target) |
| Remote | The platform host keeps connections and grants; calls run on the connection's target | That target (after P4-039) |
| Web | A backend that hosts the core; the browser renders pages | The backend's targets; never the browser |
| Cloud | As Web, with only connections the operator permits | Permitted infrastructure; host sockets are never exposed to cloud workspaces |

The same contract serves all four: frontends see only pages, details, streams and invalidations, and the provider sees only a `ConnectionContext`.

## Docker mapping (first consumer)

| Proposal item | Kind or action | Class | CLI (structured argv, JSON output) |
|---|---|---|---|
| Discovery | groups `containers`, `images`, `volumes`, `networks`, `compose-projects` | Inspect | `docker container ls --all --no-trunc --format json`, `docker image ls --format json`, `docker volume ls --format json`, `docker network ls --format json`, `docker compose ls --all --format json` |
| Updates | watch | Inspect | `docker events --format json` (one process per shown connection) |
| Inspect | detail | Inspect | `docker inspect --type <kind> <id>`; environment values sensitive by default |
| Start, stop, restart, pause, resume | container actions | Operate | `docker container start <id>`, likewise `stop`, `restart`, `pause`, `unpause` |
| Remove container, image, volume, network; prune | actions | Destroy (confirmed) | `docker container rm`, `docker image rm`, … |
| Logs | stream `logs` | Inspect | `docker container logs --follow --tail <n> --timestamps <id>` |
| Terminal | action | Execute | `docker container exec --interactive --tty <id> <shell>` in a provider terminal (DS-005) |
| Statistics | metrics | Inspect | `docker container stats --format json` (only while shown) |
| Compose | project and service kinds | as above | `docker compose --project-name <p> --file <f>… config --format json`, `ps`, `up --detach`, `stop`, `restart`, `build`, `logs --follow` |
| Build, pull, tag, push | image actions | Execute (build), Operate with network consent (pull, push) | `docker buildx build --progress rawjson …` or `docker build`, `docker image pull`, `tag`, `push` |

Docker Engine 29 accepts API 1.44 and newer by default (Docker, 2025-11-11), so DS-007 records the minimum CLI and engine versions it supports and reports anything older as unsupported rather than guessing.
