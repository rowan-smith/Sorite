# 0051: Typed contribution registries with first-party registration

- Status: Accepted by the owner on 2026-12-10, subject to the clarifications recorded at the end of this record
- Date: 2026-12-09
- Builds on [0005](./0005-extension-execution-model.md), [0015](./0015-language-provider-contracts.md), [0033](./0033-capability-and-command-contracts.md) and [0034](./0034-provider-neutral-version-control.md); audit findings B-2, B-4, D-1; specification: [shared contracts](../architecture/platform/shared-contracts.md)

## Context

The contract table lists every capability contract, but only two families have a provider trait and a registry (languages, version control). The rest are methods on the session and `match` statements: commands are dispatched by id in the core and again in each frontend; AI tools and context sources are closed enums; views are a constant in the page. About fifteen more contracts are queued for Phases 3 and 4. Built this way, none of them could be served by an extension later without redesign.

## Decision

**Every contribution point has a typed registry in the core, and first-party features register through it.**

- Four registries: **commands** (descriptor and handler), **providers** (per-domain traits sharing a header), **capabilities** (queries, tools, context sources) and **presentation** (views, status items, themes, settings sections). Four concrete types, not one generic one.
- A handler is **native** (a function called directly, used by built-in features, with no serialisation or isolation), **declarative** (a fixed action from a manifest), **frontend** (UI-only) or an **endpoint** (a proxy to an extension or adapter, added later).
- Every entry records its origin. Removing an origin removes its entries and cancels its in-flight calls.
- Provider contracts follow the shape rules: owned serialisable data, a request context with caller, cancellation and deadline, coarse calls, results tied to a revision or generation, changes as proposals, a declared access class.
- From acceptance, each package that introduces a contract provides a provider trait and registry and registers its first-party implementation through them.

## Alternatives considered

- **Keep the table descriptive and add registries when the runtime exists.** Cheapest now; every contract built meanwhile needs redesign.
- **One universal provider trait or generic contribution type.** Rejected by ADR 0033; specific contracts are why the existing two are good.
- **A service locator.** Hides dependencies and adds lookup to every call; subsystems are fields and need no discovery.

## Consequences

- A command, tool or view is added in one place.
- Built-in and third-party contributions are the same kind of thing to consumers, with different handlers and trust.
- Existing `match` dispatch is removed incrementally; behaviour does not change.
- Remaining Phase 3 and Phase 4 packages that introduce a contract gain one acceptance line.

## Validation

Packages PF-007, PF-009, PF-010 and PF-011: the bundled features register through each registry, the old dispatch is gone for migrated subsystems, and a synthetic second registrant in tests proves the registry is real, as the synthetic VCS provider does.

## Owner clarifications (2026-12-10)

The owner accepted this record with the following requirements. They are part of the decision.

- No extension, AI or contributed handler may block typing or rendering. Handlers are never invoked on those paths, and a handler that is not `Native` is always asynchronous with a deadline.
- A registration records its origin as established by the host that loaded it (ADR 0053). A contributor cannot state its own origin.
- Tier 1 manifest-declared adapters are approved (ADR 0055); they register through these registries like any other provider.
