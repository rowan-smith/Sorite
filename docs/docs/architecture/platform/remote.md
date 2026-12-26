---
title: Remote development boundaries (proposed)
sidebar_label: Remote development
---

# Remote development boundaries

:::info[Status]

Accepted in [ADR 0057](../../adr/0057-execution-targets-and-remote-boundaries.md). **Existing**: the execution-target foundation (PF-006A: target states, epochs, the synthetic test target) and execution targets on process specifications and services (PF-011); every launch follows its folder's target (P4-039); only the local target launches anything. **No product build can work on another machine.** The architecture is decided in [ADR 0117](../../adr/0117-remote-development.md); a [WSL experiment](../../development/wsl-experiment.md) exists outside product builds.

:::

Remote development means the workspace, its tools and possibly its files live somewhere other than the machine showing the window: a WSL distribution, an SSH host, a container. The foundations must not assume that "the core", "the files" and "the tools" are on one machine.

## Three roles

```mermaid
flowchart LR
  subgraph local[User's machine]
    fe[Local frontend]
    ph[Local platform host]
  end
  subgraph remote[Workspace machine: local, WSL, SSH host or container]
    wh[Workspace host]
    tools[Language servers, debug adapters,<br/>tasks, terminals, VCS, toolchains]
  end
  fe <-- commands, queries, invalidations --> ph
  ph <-- contracts over a transport --> wh
  wh --> tools
```

Today all three roles run in one process. The contracts are drawn so that the line between the platform host and the workspace host can become a transport later.

| Responsibility | Local frontend | Local platform host | Workspace host |
|---|---|---|---|
| Windows, rendering, input, accessibility, native dialogs | Yes | | |
| Consent, trust and sharing decisions; the trust store | Shows them | **Owns** | Enforces what it is told, per call |
| Credentials, secrets, OS key store | | **Owns**; forwards a secret only for one approved call | Never stores |
| Settings, profiles, keymap, layout, themes | Renders | **Owns** | Receives the subset it needs |
| Extension installation, permissions, the registries' merged view | | **Owns** | Hosts `runs_on = "workspace"` extensions |
| UI extensions and custom views | Renders | Hosts `runs_on = "ui"` extensions | |
| AI: grants, previews, provider calls, audit | Renders | **Owns**. Model calls leave from the user's machine. | Answers queries and runs approved tools |
| Command registry and dispatch | Invokes | **Owns** the merged registry | Runs workspace-side handlers |
| Files, watching, exclusions, search | | | **Owns** |
| Version control | | | **Owns** (provider runs where the repository is) |
| Toolchain discovery and managed installs | | Shows and approves | **Owns** (`ide-toolchains` `Host` is this machine) |
| Language servers, debug adapters, tasks, terminals | | | **Owns** and supervises |
| Indexes (Phase 4) | | | **Owns** |
| Authoritative documents and undo | | **Open** | **Open** |

### What is settled: pending local edits

Reconciled with ADR 0044 at the owner's request. Whatever P4-039 decides, **local unsaved editing state is immediately responsive and is authoritative for the user's pending edits**. The text a user has typed and not saved lives where they are editing. It is never blocked by, overwritten by, or made to wait for a remote operation, and it survives disconnection.

Left to P4-039, and not decided here: remote persistence, semantic synchronisation with remote language services, how a conflict between pending local edits and a change on the remote side is resolved, and any broader question of document authority.

### The open question: where documents live

Two shapes are possible. [P4-039 compared them](../../roadmap/remote-development-assessment.md) and recommends the second ([ADR 0117](../../adr/0117-remote-development.md), proposed; the owner decides):

- **Tools remote, files local.** The platform host keeps the documents and reads files through a mount (the WSL case can work this way). Only process launches cross the boundary.
- **Workspace host owns files and documents.** The frontend's machine holds a replica, as the WebView editor does today with the core.

The replica protocol (Existing: incremental changes against a base revision, a bounded change feed, transaction ids for retries) was designed for a local process boundary and already tolerates latency and lost replies, so the second shape does not need a new editing model. This specification does not choose between them.

## What the foundations do now so remote stays possible

| Decision in this plan | Why it matters for remote |
|---|---|
| **`ExecutionTarget`** in `ide-contracts`, carried in the provider header and in every process launch specification. `Local` is the only value implemented. | A target becomes a parameter of existing services, as P4-039 requires, not a parallel implementation. |
| **Workspace paths on contracts are a root id and a relative path**, never an absolute local path. | An absolute path means nothing on another machine. Many core types already work this way (`RelPath`, the wire paths of multi-root workspaces). |
| **Provider and capability contracts are serialisable, asynchronous, cancellable and coarse.** | The same property that allows isolated extensions allows a network hop. |
| **Providers read the workspace through a bounded snapshot or the anchored reader**, never by opening paths themselves (Existing for language providers). | The reader can be served from the workspace host. |
| **The core emits invalidations**; consumers pull. | Coarse, coalesced events survive latency. Fingerprinting state across a network would not. |
| **Toolchain discovery runs against a replaceable `Host`** (Existing since 013A). | Discovery on a WSL distribution or SSH host is another `Host`. |
| **Manifest `runs_on`** distinguishes UI extensions from workspace extensions. | Decided at authoring time, so extensions do not need rewriting. |
| **Process supervision is behind `ide-process`** with typed launch specifications. | A remote supervisor can implement the same specification. |
| **Trust, grants and secrets are owned by the platform host** and passed per call as an authorisation. | A compromised or simply different remote machine never holds the user's standing permissions. |
| **AI provider calls originate on the user's machine.** | The sharing permission and the outbound policy are enforced where the user is. |
| **The session-host protocol is transport-independent** ([ADR 0028](../../adr/0028-rendering-runtime-independence.md), Existing). | The frontend link is already not tied to in-process calls. |

## Remote readiness required of every contract

The owner's amendments to [ADR 0044](../../adr/0044-native-workbench-and-editor.md) make remote readiness a requirement of the workspace service boundary now, not a later retrofit. The native frontend queue owns that boundary as seen by the frontend (its package NF-008). This specification fixes the shapes that boundary and every provider contract use, so both sides agree.

| Requirement | Shape in the contracts | Status |
|---|---|---|
| **Environment-aware resource identity** | `ResourceId` is a target and a place. A place is a root id with a relative path, or a session token for a single file the user opened outside every root, or a named application file (settings, keybindings, a recovery copy). It is opaque to the frontend, which shows a display string supplied with it. Absolute paths appear only inside the host that owns the file. A loose file grants access to that file only, never to its folder, and has no workspace trust. | Proposed (`ide-contracts`, PF-002). Root ids and relative paths are Existing. |
| **Document identity independent of location** | `DocumentId` identifies an open document for its lifetime and survives rename, move and reconnection. The resource it is bound to is an attribute that can change. | Existing for local documents (document ids in the core and the bridge). Proposed: the id never encodes a path or a target. |
| **Revision synchronisation** | Every read names the revision it saw; every edit names its base revision and a transaction id; a mismatch is a typed `Stale` answer with the current revision, never a silent merge. | Existing (replica protocol, tickets). Required of every new contract by invariant I-9. |
| **Unsaved changes** | Unsaved text is owned by the side that owns the document and is recoverable there. A lost connection never discards it: the document stays open and editable, marked disconnected, and saving is refused with a typed error until the workspace host is back. | Existing in the core (PF-006A): `SaveError::Target`, `OpenError::Target`, `FileOpError::Target` carry `Disconnected` or `Interrupted`; editing never consults the target. Which side owns the document is still the open question above. |
| **Asynchronous workspace services** | Every workspace service call (files, search, version control, toolchains, language services, tasks, terminals, debugging) is a request with a ticket and a later result or invalidation. None has a synchronous form on a contract. | Existing for most core services (worker and ticket pattern). Required of all by invariants I-1 and I-2. |
| **Reconnection** | A session with a workspace host has an epoch. After reconnection the epoch advances, results from the old epoch are dropped, and consumers receive one `Resync` invalidation per subsystem and pull again. Long operations report `Interrupted` and are not replayed automatically unless marked idempotent by their transaction id. | Existing in the core (PF-006A): per-target state and epoch (`Ide::target_status`), `Invalidation::Target` on every change, `Subsystem::resync` once per subsystem coalesced into one `Resync`, replies in flight at a disconnection reported `Interrupted`. |
| **The local editor never waits on a remote operation** | Typing, caret movement, selection, scrolling, rendering and undo of local edits read only local state. Nothing on those paths may block on a workspace service, local or remote. | Existing invariant for the local case; restated as I-1. The latency-injection test below enforces it. |

**Targets on launches and services (PF-011).** `ExecutionTarget` is a field of `ide_process::ProcessSpec`, of a language service's `ServiceKey` and of a debug `LaunchSpec`. Only `Local` launches; any other target is refused at launch with `SpawnError::Target`, never run here instead (the test target is registered to run locally). Language servers and debug adapters share one supervision policy (`ide_process::supervision`). When a target disconnects, its language servers are marked unavailable and never restarted in a loop, and its debug session ends; on reconnection the servers start again. The places that still assume a local target are listed in the [Phase 3A ledger](../../roadmap/phase-3a-validation.md#pf-011-provider-header-supervised-services-and-execution-targets).

**How it is tested without a remote implementation.** Existing: `ide_core::testing::TestTarget` (feature `testing`). PF-006A (brought forward from PF-011 so that NF-008 builds on it and defines nothing of its own) adds a test-only execution target that wraps the local workspace services with injected latency, dropped replies and a forced disconnect. The editing workloads must hold their budgets under it, a disconnected document must keep its unsaved text, and reconnection must produce exactly one resynchronisation per subsystem. No transport, agent binary or remote feature is built.

## Scenarios

| Scenario | Workspace host is | Notes |
|---|---|---|
| WSL | A process inside the distribution, or the Windows process using the distribution as an execution target | Path translation and file-watching behaviour decide which. |
| SSH | A process on the remote host, started over the connection | Host identity is explicit, user-configured and confirmed natively (P4-039). |
| Remote workspace | As SSH, with files remote | The replica shape. |
| Development container | A process in the container, or the container as an execution target | Container definitions come from the workspace and are untrusted until the root is trusted (P4-038). |
| Local and remote language services together | Services carry their target; the service key gains the target | A local formatter and a remote server can serve one document. |
| Remote debugging, terminals, tasks | Launched by the workspace host's supervisor | Output and state reach the platform host as queries and invalidations. |

## Containers as a place for Sorite's tools {#containers}

Assessed in P4-038, from the code as it is. **Result: not delivered.** Sorite explains [development container definitions](../../guides/setup-and-capabilities.md#dev-containers) and starts nothing in a container.

| Needed | Today |
|---|---|
| A transport that starts a program in the container and owns its process tree | None. `ide-process` refuses every target but this machine. An engine's `exec` returns output and an exit code, but ending the client does not end the program inside, so supervision needs an answer first |
| Each launch goes to its folder's target | Yes since P4-039: [one rule](../../roadmap/remote-development-assessment.md#contract) for every process. Discovery and installs still mean this machine |
| Paths translated both ways | None. A server in the container knows `/workspaces/shop`, the editor knows the folder here. Requests, diagnostics, stack frames, coverage and task output all carry paths |
| Discovery inside the container | Possible: discovery already reads a replaceable `Host`; nobody has written one for a container |
| Consent for a new trust boundary | Trust is per folder **and** target. Building runs what the folder defines, and an image comes from a named registry. Both need their own question |

The first shape above (tools remote, files local) fits a container whose sources are mounted. The second fits one that keeps its sources in a volume. [P4-039](../../roadmap/phase-4.md) decides between them for every kind of target; a container should not get a design of its own.

**Order when it is approved:** the transport with ownership of the process tree, then path translation, then one task and one language server, then the rest of the table.

### Other engines {#other-engines}

Podman is the one assessed. It can be a further provider of [Services](./services.md); it should not be treated as Docker under another name.

- Its command line is close to Docker's. Microsoft's container documentation calls version 5 and later [mostly compatible](https://code.visualstudio.com/remote/advancedcontainers/docker-options).
- `podman compose` is [a thin wrapper](https://docs.podman.io/en/stable/markdown/podman-compose.1.html) that starts another program, `docker-compose` or `podman-compose`, whichever it finds. A provider has to find out which one, and the two do not behave the same.
- Without root, files of a mounted folder can belong to nobody inside the container unless the user is mapped (`--userns=keep-id`), as [another tool's notes](https://fgrehm.github.io/crib/contributing/implementation-notes) report. A development container on Podman needs that setting.

Nothing here was run: this machine has no Podman. A provider needs its own tests with the real program before Sorite says it works.

### Profiles for an environment {#environment-profiles}

There is no separate kind of profile. What differs between environments on this machine is already kept: a [run configuration](../../guides/tasks.md#run-settings) has its own variables, build configuration and adapter, and a project has [variables of its own](../../guides/setup-and-capabilities.md#project-variables) and one chosen toolchain. A profile for a container would add one field, the target. It comes with the first target that can start something, so that nobody can choose what does not work.

## Security notes specific to remote

- A remote target is a trust boundary. The platform host treats everything from it as untrusted input: bounded, validated, revision-checked.
- Nothing from a workspace file selects or adds a target silently.
- Workspace trust is per root **and** per target: trusting a folder locally does not trust the same path on a remote machine.
- Secrets are forwarded only for a specific approved call and never written to the remote disk by Sorite.

## Decisions avoided on purpose

- No transport, serialisation format or agent binary is chosen.
- No commitment to either document-ownership shape.
- No remote extension host design beyond the `runs_on` field.
