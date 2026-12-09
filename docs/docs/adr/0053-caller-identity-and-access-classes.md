# 0053: Caller identity and one access classification

- Status: Proposed
- Date: 2026-12-09
- Builds on [0007](./0007-workspace-trust.md), [0008](./0008-ai-boundary.md), [0011](./0011-trust-decisions-and-permission-epochs.md) and [0026](./0026-ai-tools-and-agent.md); audit findings C-5, D-4, S-2, S-3, S-7; specification: [security model](../architecture/platform/security-model.md)

## Context

Four vocabularies answer "what kind of access is this": workspace `Permission`, AI `Operation`, tool `ToolAccess` and `CommandPermission`. Each is sound locally. None knows who is calling: every session method assumes the user's frontend, and the AI path is distinguished only by entering through its own traits. With extensions and contributed tools, a caller could ask a more privileged first-party command to act for it.

## Decision

- Every registry call carries a **caller**: user, first party, a named extension, or an agent run.
- Every registry entry declares a **class**: event, query (with a sensitivity: structure, content, history, runtime, debugger), command, proposal, or privileged (process, network, unreviewed write, debugger control, secret).
- One **access check** in the core decides, using the existing mechanisms: per-root trust and epochs, the `Authorization` proof re-checked before results apply, and scoped grants in the shape AI grants have today.
- The effective permission is the more restrictive of the caller's and the entry's.
- Two axes must both hold: the workspace root allows it, and the caller holds the permission.
- `ToolAccess`, `Operation` and `CommandPermission` are mapped onto the classes and retired as separate vocabularies.
- A tool's class is assigned by the host at registration, never claimed at call time.

## Alternatives considered

- **Enforce at the outer edge of each runtime.** Simple per runtime; produces confused-deputy bugs and a different rule per runtime.
- **A flat list of capability strings per extension.** Familiar; loses scope, expiry and epoch binding, which the AI grants already show are needed.
- **Keep four vocabularies and add a fifth for extensions.** No migration; no single place to audit.

## Consequences

- Permission decisions are in one place and can be tested as a table.
- First-party calls pay a few comparisons; none are on the typing path.
- Sensitivity generalises today's single special case (debugger state).
- Existing AI behaviour is unchanged; its types become the shared ones.

## Validation

Package PF-005: a decision-table test over caller, class, trust and grant; the existing AI permission and command availability tests pass unchanged; negative tests for escalation through a first-party command.
