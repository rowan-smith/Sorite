# 0072: Extension deactivation, enablement scopes and resource attribution

- Status: Accepted by the owner on 2026-12-11 with the amendments below. Before: Proposed (2026-12-11).
- Date: 2026-12-11
- Builds on [0052](./0052-core-invalidation-events.md), [0053](./0053-caller-identity-and-access-classes.md), [0054](./0054-subsystem-ownership.md), [0055](./0055-extension-platform.md) and [0067](./0067-services-contribution-contracts.md); specification: [Extension management](../architecture/platform/extension-management.md#disable-contract)

## Context

Disabling an extension today removes its contributions and stops language work no active language owns. Other resources an extension can own (tasks, debug sessions, watchers, caches, Services operations, outbound calls) have no uniform teardown, nothing checks that a disabled extension does no work, and enablement is global only. The owner also asked for per-extension diagnostics without fabricated attribution.

## Decision

1. **Disabled means dead.** No registrations, activations, processes, watchers, timers, tasks or cache entries. Each subsystem holding per-extension state implements a deactivation step for what it owns, keyed by the qualified provider id prefix the core already uses (`ide-process` `Owner.provider`). A test per subsystem asserts it.
2. **A disable plan precedes every disable**: dependents to disable, active owned operations to stop or wait for, unsaved documents kept (falling back to plain text). Then: refuse new activation, cancel, terminate exclusively owned processes, remove watchers, release caches, unregister, mark invalidations. Configuration and grants are kept.
3. **Enablement scopes**: global (existing), workspace override in user configuration keyed by workspace (never read from the workspace; may enable only what is globally permitted and trusted), profile defaults. Dependencies resolve after scopes.
4. **Honest attribution.** Exact: activation reason and duration, errors, grants, owned processes with OS memory and CPU, owned tasks. Shared: a process or cache serving several extensions, listed with its owners. Unavailable: in-process memory without a reporting cache, in-process CPU, platforms not yet measured. Never estimated.
5. **Sampling only while shown**, at most once a second.
6. **Unloading code** is not claimed for compiled-in providers. A future executable runtime (P4-036) must support real unload, per-extension memory and CPU accounting and cancellation; these become evaluation criteria.

## Alternatives considered

- **Hide the UI on disable.** Rejected by the brief.
- **Restart to apply.** Simple but loses state and fails "without restart" (P4-035).
- **Estimate in-process memory per extension.** Unreliable; would violate the no-fabrication rule.
- **Workspace-file enablement.** Lets a cloned repository turn things on; contradicts trust (ADR 0053).

## Consequences

- Subsystems gain a small deactivation obligation and tests.
- Some numbers stay "unavailable" on macOS and Windows until safe measurement exists (no `unsafe`, ADR 0064).
- P4-035 no longer owns enablement scopes or the diagnostics view.

## Validation

EM-007, EM-008, EM-012 (scopes), EM-014 and EM-015 (diagnostics), EM-016 (checkpoint with measurements).

## Owner decisions (2026-12-11)

Accepted with decisions D1 to D9 of the plan and these amendments, which bind EM-007, EM-008, EM-012 and the checkpoints. The specification holds the detail.

1. **Enablement scopes.** Precedence is explicit (specification "Enablement scopes"). A workspace-specific user preference may override an ordinary global preference, never security restrictions, compatibility requirements, permissions or workspace trust. Workspace overrides stay in user-owned configuration.
2. **Deactivation correctness.** Once deactivation begins, new work is rejected. Results that arrive late from cancelled work or from an earlier activation generation cannot publish diagnostics, register capabilities, change workspace state or repopulate caches. Deactivation is idempotent, bounded and safe under rapid enable and disable cycles. An extension is not reported disabled while exclusively owned work is still running. Tests cover cancellation, timeouts, partial teardown failure and stale results.
3. **Shared resource ownership.** Disabling releases the extension's ownership of shared resources without interrupting other active extensions. Extension-owned runtime state is distinct from shared infrastructure, persisted indexes and preserved user configuration; reusable persistent data is not deleted unnecessarily. Disabling an integration never terminates user-owned containers, unrelated processes or external services.
4. **Lazy activation.** Project and service detection cannot form activation cycles. Lightweight declarative detection metadata stays available for enabled but inactive extensions; expensive provider initialisation happens only when required. Language discovery, syntax highlighting, project detection and workspace restoration behave as before.
5. **Performance validation.** Before and after measurements of cold and warm start, total process-tree memory, idle CPU, first-use activation latency, manager opening and filtering, deactivation, repeated enable and disable cycles and workspace switching. Start-up cost must not simply move into interactive latency; improvements are demonstrated, not assumed.
6. **Runtime boundary.** Approval does not select an executable extension runtime.
