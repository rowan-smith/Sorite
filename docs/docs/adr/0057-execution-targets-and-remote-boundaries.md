# 0057: Execution targets and boundaries that keep remote development possible

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint, with the requirements recorded at the end. No remote transport is selected; that needs separate approval. Before: Proposed. Direction approved by the owner on 2026-12-10 with the requirements recorded at the end; formal acceptance is decided at the Phase 3 013E checkpoint. No remote development is implemented or approved by this record.
- Date: 2026-12-09
- Builds on [0012](./0012-process-supervision.md), [0028](./0028-rendering-runtime-independence.md) and [0030](./0030-multi-root-workspaces.md); specification: [remote development boundaries](../architecture/platform/remote.md); the architecture decision itself belongs to P4-039

## Context

WSL, SSH hosts, remote workspaces and development containers put the workspace, its tools and possibly its files on another machine. Sorite assumes one machine today. Contracts designed in Phase 3A could make that assumption permanent, for example by passing absolute local paths or by letting providers open files and start processes directly.

`ide-toolchains` (Phase 3 013A) already runs discovery against a replaceable `Host`, which is the first execution-target abstraction in the code.

## Decision

- Three roles are named: **local frontend** (rendering, input, native dialogs), **local platform host** (consent, trust store, credentials, settings, extension management, AI grants and provider calls, merged registries) and **workspace host** (files, watching, search, version control, toolchains, language servers, debug adapters, tasks, terminals, indexes). Today they are one process.
- An **`ExecutionTarget`** type exists in `ide-contracts` and is carried in the provider header and in process launch specifications. Only `Local` is implemented.
- Workspace paths on contracts are a **root id and a relative path**.
- Providers read the workspace through snapshots or the anchored reader and start processes through `ide-process`; they do not do either directly.
- Trust, grants and secrets belong to the platform host and are passed per call. Model provider calls originate on the user's machine.
- Manifests declare `runs_on`: ui or workspace.
- **Remote readiness is required of the contracts now** (owner amendment to ADR 0044, 2026-12-09): resource identity is a target and a place (a root id with a relative path, a loose-file token or an application file), opaque to frontends; a document identity outlives rename and reconnection; every read and edit names a revision; unsaved changes survive a lost connection; every workspace service is asynchronous; reconnection advances an epoch and produces one resynchronisation per area; and the local editor never waits synchronously on a workspace service. The frontend's side of this boundary is built by the native frontend queue (NF-008) using these shapes.
- A **test-only target with injected latency, dropped replies and disconnection** verifies the above without building a remote feature.
- Where authoritative documents live with a remote workspace is **left open** for P4-039.

## Alternatives considered

- **Ignore remote until P4-039.** No cost now; risks contracts that must be redesigned.
- **Design the remote architecture now.** Outside this exercise and premature without the assessment.
- **Choose a transport or agent now.** Not needed to keep the option open.

## Consequences

- A small amount of unused generality: one enum with one implemented value, and relative paths on contracts.
- P4-039 can add a target as a parameter of existing services.
- Workspace trust will need a target dimension when a second target exists.

## Validation

Package PF-011: the type exists and is threaded through launch specifications and provider headers with no behaviour change; a test asserts no provider contract type contains an absolute path field.

## Owner requirements on the approved direction (2026-12-10)

The owner approved the direction of this record with the following requirements. They bind the packages that implement it. Formal acceptance is decided at the 013E checkpoint.

- **Reconciled with ADR 0044.** Local unsaved editing state is immediately responsive and is **authoritative for the user's pending edits**: the text the user has typed and not yet saved lives where the user is editing, is never blocked by, overwritten by, or made to wait for a remote operation, and survives disconnection. This holds in every shape P4-039 may choose.
- **Left to P4-039:** remote persistence, semantic synchronisation with remote language services, conflict resolution between pending local edits and changes on the remote side, and any broader question of document authority. This record decides none of them.
- **One foundation, no duplicates.** The execution-target types, typed disconnection errors, resynchronisation events and the latency and disconnection test target are brought forward into package PF-006A so that the native frontend's workspace service boundary (NF-008) builds on them. NF-008 defines no target, identity or error type of its own.
- No remote transport is selected without separate approval.

## Stage B checkpoint (2026-12-11)

The owner accepted the architecture as delivered in Phase 3A Stage B (see the [Phase 3A validation ledger](../roadmap/phase-3a-validation.md)). Remote transport stays separately gated.
