# 0068: Service connections and privileged service permissions

- Status: Accepted by the owner on 2026-12-11 with the amendments below. Before: Proposed (2026-12-11). Built by DS-004 (2026-12-25) with a test service: storage, permission, endpoint check, withdrawal and consent. DS-005 added brokered programs (item 6), terminals and runs, which need the folder's trust as well (item 4). Reviewed at [checkpoint A](../roadmap/docker-services-validation.md#ds-006) (DS-006, 2026-12-25).
- Date: 2026-12-11
- Builds on [0053](./0053-caller-identity-and-access-classes.md) (caller identity and access classes), [0055](./0055-extension-platform.md) (permissions, installation identity), [0057](./0057-execution-targets-and-remote-boundaries.md) (execution targets) and [0067](./0067-services-contribution-contracts.md) (Services contracts); specification: [Services and service connections](../architecture/platform/services.md)

## Context

Access to a Docker daemon is a privileged capability: with a rootful daemon, anyone who can start a container with a host mount controls the host. Today's permissions cannot express this:

- Grants are per **workspace root**. A Docker connection is not inside any root and may not even be on the workspace's machine.
- `process.launch:docker` would let the holder run any `docker` command, so inspecting a container and wiping a host would be one grant.
- `Privilege` has `Process`, `Network`, `UnreviewedWrite`, `DebuggerControl` and `Secret`; none separates looking from changing from destroying from running code.

The proposal requires explicit authorisation per connection, separate inspection, execution and destructive capabilities, grants bound to installation, connection and execution target, revocation that cancels active work, no unrestricted socket access for untrusted extension code, and remote kinds behind the remote approval gates.

## Decision

1. **Connections are host state.** A `ConnectionId` is assigned by the host. A connection records its service kind, connection kind, execution target, non-secret configuration (validated against fields the provider declares) and secret references. It is stored in user configuration, never in a workspace, and a workspace can only suggest one.
2. **A new privilege, `Privilege::Service(ServiceClass)`**, with four classes:
   - `Inspect`: list, read details, logs and metrics. Sensitive values stay masked.
   - `Operate`: change state without losing data (start, stop, restart, pause, connect a network, pull or push an image with network consent for the registry host).
   - `Destroy`: remove or prune anything; always confirmed natively, listing what goes.
   - `Execute`: run code or a shell inside the service, or build from workspace content (terminal, exec, build, run, Compose up from a workspace file).
3. **A grant is `(InstallId, ConnectionId, ExecutionTarget, classes)`**, stored outside the workspace with an epoch. Inspect may be granted alone; the others are separate choices. Changing the connection's endpoint, target or kind, or a provider update without verified continuity (ADR 0055), withdraws the grant.
4. **Workspace-triggered work also needs workspace trust.** An action that reads or runs workspace content (a Dockerfile, a Compose file, an environment file) needs execution trust for that root *and* the connection grant.
5. **Revocation cancels.** Withdrawing a grant, disabling the provider, removing the connection or losing trust cancels every call, watch, stream, sampler and terminal of that connection.
6. **Engine access is brokered.** Only a provider the host trusts with the engine (first party, ADR 0069) talks to the engine, and only through `ide-process` with a structured argument list and no shell. A **third-party extension never receives socket, pipe or CLI access to an engine**; it may call the provider's declared operations through capabilities, each checked against its own grant. A third-party engine provider is possible only after the runtime and containment decisions, and its consent states that it is root-equivalent on a rootful daemon.
7. **Consent text is honest.** The first grant for a connection says what the daemon can do to its host ("a person with this access can control the computer running Docker"), which classes are asked for, and the connection's target.
8. **Remote kinds wait for P4-039.** Local Unix socket, Windows named pipe, Docker Desktop and contexts that resolve to those are local. SSH, TCP with TLS and engines inside a WSL distribution (without Docker Desktop) are remote kinds and are enabled only after the owner's remote decision; until then they are declared but refused with that reason.
9. **Nothing leaks.** Secrets are fetched from the platform store for one call only; argument lists, environment values, registry credentials and inspect output pass through redaction before any log, notification, diagnostic or AI context. Diagnostics name the connection, never its secret.

## Alternatives considered

- **Reuse `process.launch:docker`.** No new class; one grant equals root on the daemon's host.
- **Per-API-endpoint permissions.** Precise; unusable as consent and tied to one engine's API.
- **Give extensions the socket and trust them.** Simple; violates the proposal and ADR 0055's containment rules.

## Consequences

- `AccessClass` and the consent dialogs gain one privilege with four classes; the access check gains a connection dimension.
- Docker features that run workspace content need two approvals (trust and grant); this is intended.
- Remote Docker connections are visible early but usable only after P4-039.

## Validation

DS-004 (model, storage, grants, revocation, consent), the security tests of DS-021 (forbidden class, revoked grant mid-stream, changed endpoint, hostile provider replies, secrets in arguments and output) and the Phase 4 security review (P4-041).

## Owner decision (2026-12-11)

The owner approved the Docker services plan, decisions D1 to D9 and this record on 2026-12-11, subject to amendments. This is approval of the plan and the architectural direction only: implementation waits for the approved prerequisites (see the [plan](../roadmap/docker-services.md#owner-decision-2026-12-11)). No executable extension runtime is selected or approved by it. The amendments that bind this record:

- **Classes follow actual effects.** Inspect, Operate, Destroy and Execute are approved, but an operation is classified by what it actually does, and one operation may need several classes. Starting a container that is privileged, mounts host paths, adds devices or capabilities, uses host networking or host process namespaces, or mounts a Docker socket also needs **Execute** and is flagged as elevated in its confirmation; a Compose change that would remove or recreate containers, volumes or networks also needs **Destroy**.
- **The effective endpoint is resolved and checked.** Before any privileged operation the host resolves the endpoint the call will really reach (context, host, TLS material) and compares it with the one the grant was given for. A change made outside Sorite, for example an edited Docker context or connection setting, withdraws the grant.
- **No silent redirection.** Environment variables (`DOCKER_HOST`, `DOCKER_CONTEXT`, `DOCKER_CONFIG` and similar), CLI configuration, CLI plugins and programs found in a workspace cannot redirect an authorised operation; the CLI is resolved by the toolchain service and invoked with the endpoint named explicitly.
- **Confirmations are bound.** A destructive confirmation names the exact resources and operation; before execution the host re-validates that they are unchanged (same ids, same endpoint) and asks again otherwise.
- **Third parties never get the engine.** No unrestricted Docker CLI, socket or named-pipe access is exposed to third-party extensions.
- **AI has no execution access.** AI agents and tools get no Operate, Destroy or Execute access to services unless the owner approves it separately.
- **Grants add to, never replace, existing rules.** A connection grant does not bypass workspace trust, process, network, secret or any other existing permission.
- **Revocation is immediate.** It prevents new authorised calls at once, cancels local work and invalidates cached sensitive data for the connection.
- **Remote kinds stay gated** by P4-039.
