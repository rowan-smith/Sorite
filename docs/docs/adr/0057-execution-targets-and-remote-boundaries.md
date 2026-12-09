# 0057: Execution targets and boundaries that keep remote development possible

- Status: Proposed. No remote development is implemented or approved by this record.
- Date: 2026-12-10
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
