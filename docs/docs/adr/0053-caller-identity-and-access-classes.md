# 0053: Caller identity and one access classification

- Status: Accepted by the owner on 2026-12-10, subject to the clarifications recorded at the end of this record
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

## Owner clarifications (2026-12-10)

The owner accepted this record with the following requirements. They are part of the decision.

- **Established by the trusted host, never asserted by request data.** Caller identity, origin and access class are attached by the host at the boundary where a request enters (the frontend bridge for the user, the extension host for an extension, the AI host for an agent run). No field of a request, manifest, tool call, protocol message or model output can set or change them. Types that represent them have no deserialisation path from untrusted input.
- **Restrictions survive delegation.** Every call carries a call context holding the originating caller and the chain of delegates. The effective authority of a call is the intersection of the authority of every caller in the chain. A command that runs another command, a tool that issues a query, and a first-party handler acting on behalf of an extension or agent all pass the context on unchanged. A first-party handler never lends its own authority to the request it is serving.
- **Acting with first-party authority is explicit and narrow.** Where a first-party subsystem must do something the originator could not (for example, read a file to produce a redacted summary), that step is a named, audited elevation with a fixed purpose, listed in a table that a test checks. It is never implicit.
- **User confirmation binds to the request.** A confirmation is valid for the exact operation, caller chain and scope shown to the user, once.
- **Required tests:** confused-deputy cases (an extension or agent invoking a first-party command to obtain what it was denied; a declarative command sequence that ends in a privileged step; a tool result that names another tool) and privilege-escalation cases (forged caller fields, replayed authorisations, stale epochs, nested calls that drop the context).

## Stage B checkpoint (2026-12-11)

The owner accepted the architecture as delivered in Phase 3A Stage B (see the [Phase 3A validation ledger](../roadmap/phase-3a-validation.md)).
