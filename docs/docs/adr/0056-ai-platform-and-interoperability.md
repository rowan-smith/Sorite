# 0056: AI as a platform capability, with interoperability as a requirement

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint. No external AI protocol is selected; that needs separate approval. Before: Proposed. Direction approved by the owner on 2026-12-10; formal acceptance is decided at the Phase 3 013E checkpoint. No external agent or tool protocol is selected.
- Date: 2026-12-09
- Builds on [0008](./0008-ai-boundary.md), [0024](./0024-ai-adapters-and-context-engine.md), [0025](./0025-ai-editor-workflows.md), [0026](./0026-ai-tools-and-agent.md), [0051](./0051-contribution-registries.md) and [0053](./0053-caller-identity-and-access-classes.md); audit findings C-2 to C-8; specification: [AI platform](../architecture/platform/ai-platform.md)

## Context

The AI boundary is safe: the AI crate sees only data the host returns, sends are previewed and granted, changes are reviewed proposals. It is also closed: tools and context sources are enums spanning two crates, workflows and provider kinds are hard-coded, there are no events, the model cannot ask for a rename or a quick fix, and each frontend holds and polls the AI session. The audit listed interoperability with external agents and tool protocols as optional; the owner has raised it to a requirement.

## Decision

- **Tools and context sources are entries in the capability registry** (ADR 0051), with a JSON Schema, an access class, a budget and an origin. The existing eleven of each register first, unchanged.
- **Model providers, agents and workflows are registered**, keyed by id. A workflow is data: instruction template, context recipe, answer kind, allowed tools. An agent is a driver bound by one run lifecycle and its limits.
- **Semantic actions** (rename, apply a code action, organise imports, format) are exposed and return proposals.
- **Events** reach AI as filtered invalidations. Hooks are declarative triggers that offer a workflow; nothing is sent without the user's action or a scoped, expiring opt-in.
- **The core session owns AI orchestration**; frontends render it.
- **Interoperability is an architectural requirement.** Adapters in `ide-ai` work in two directions: exposing selected registry entries to an external agent, which becomes a caller with its own identity and grants; and registering an external tool server's tools with an External origin. Both run behind the access check. Each adapter's protocol is chosen by its own ADR when built; no protocol is a dependency of the core.
- **Unchanged defaults:** no shell, arbitrary command, version control write, install, publish, security setting or debugger control tool. AI cannot apply a proposal, and it cannot bypass trust, sharing, transaction validation or approval, because the registry is the only way in.

## Alternatives considered

- **An AI-only tool registry in Phase 3 036.** Works for AI; extensions would later need a second mechanism for the same thing.
- **Adopt one external protocol as the internal model.** Fast start; couples the core to a specification that is still moving.
- **Give agents commands directly.** Powerful; bypasses review and classification.

## Consequences

- Any subsystem or extension can offer a tool or context source.
- External agents and tool servers can be connected without redesign.
- Contributed tool descriptions and outputs are a prompt-injection path and are treated as untrusted, attributed text.
- `ToolInput`, `ContextRequest`, `AiCommand` and `ProviderKind` stop being closed enums.

## Validation

Packages PF-009 and PF-015, then Phase 3 036: existing AI tests pass unchanged after the migration; a synthetic contributed tool and context source; hostile tool metadata and output tests; an adapter seam exercised by an in-test fake in both directions.

## Owner requirements on the approved direction (2026-12-10)

The owner approved the direction of this record with the following requirements. They bind the packages that implement it. Formal acceptance is decided at the 013E checkpoint.

- Interoperability with external AI agents and tool protocols is **confirmed as an architectural requirement**. No protocol is selected, and none may be without separate approval.
- Control of the debugger by AI stays **excluded** for now.
- An agent's identity is established by the AI host (ADR 0053). An external agent or tool source cannot assert a caller, origin or grant, and its restrictions follow every nested call it causes.
- No AI callback, adapter or observer may block typing or rendering.
