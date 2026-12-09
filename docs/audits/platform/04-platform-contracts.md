# 04. Shared platform contracts

- Audit: Platform Architecture and Extensibility Audit, workstream D (cross-cutting)
- Pinned commit: `31db36cf45f9bdaf9911dc76a7c47f4102c9c910` (branch `claude/project-thread-yyz7ay`)
- Method: read-only inspection. This document describes needs and constraints. It does not prescribe a crate layout or a runtime.

## Answer first

Of the eight pieces of shared infrastructure the owner lists, Sorite already has three in good shape (transactional edits, stale-result rejection, process lifecycle), has four in partial or duplicated form (command registration, cancellation, permissions, contribution registries), and lacks one (typed events). Service discovery as a general mechanism is not needed.

The right amount of new infrastructure is small: **four registries, one event outlet, one cancellation type, one access classification**. Each already exists somewhere in the code in a local form. The work is to make one version shared and to make first-party features use it. Nothing below puts a service or a bus on the typing path.

## Inventory

| Concern | Exists today | Where | Assessment |
|---|---|---|---|
| Command registration | Metadata registry, single availability check | `crates/ide-core/src/commands.rs` | Good metadata. No handler registration; dispatch is a `match` in the core and again in each frontend (02 B-4). |
| Typed events | Core: `IdeEvent` with six variants, mostly `Changed`. Session host: about 25 typed invalidation events derived by fingerprinting | `ide-core/src/session.rs:162`; `session-host/src/protocol.rs`; `session-host/src/owner.rs:595` | Missing in the core (D-2). |
| Service discovery | Direct fields on `Ide`; `IdeOptions` injection for language and VCS providers | `session.rs:244-278`, `:417` | Sufficient. A general service locator is not recommended (D-7). |
| Contribution registries | `ExtensionRegistry` and `ActiveContributions`; `ProviderRegistry`; VCS registry; `CommandRegistry`; `ToolRegistry`; `AiRegistry`; theme list; decorator list | six crates | Each is local and shaped differently (D-1). |
| Cancellation | Four types | `ide_languages::provider::CancelToken`, `ide_ai::CancelToken`, `ide_vcs::Cancel`, bare `Arc<AtomicBool>` in the core | Duplicated (D-3). |
| Permissions | Workspace trust and sharing with per-root epochs; `Authorization` proof; AI `Grants`; `CommandPermission`; `ToolAccess` | `ide-core/src/trust.rs`, `session.rs:237`, `ide-ai/src/permission.rs`, `commands.rs:129`, `ide-ai/src/tools.rs:33` | Strong mechanisms, four vocabularies (D-4). |
| Lifecycle management | Process supervision; language-service lifecycle with idle grace, caps and restarts; extension enable and disable | `crates/ide-process`, `ide-languages/src/lsp/manager.rs`, `ide-extensions/src/lib.rs` | Good for processes. No general "activate on demand, stop when idle" for subsystems (D-5). |
| Transactional workspace edits | Text proposals with preflight, review, journal and multi-file undo; resource transactions for file operations; local history | `ide-core/src/transaction.rs`, `resources.rs`, `history.rs`; [ADR 0016](../../docs/adr/0016-shared-edit-transactions.md), [ADR 0032](../../docs/adr/0032-local-history-and-resource-transactions.md) | The strongest shared contract in the code base (D-6). |
| Stale-result rejection | Revisions, permission and workspace epochs, service generations, `RequestTicket`, `JobId` | `ide-core/src/tickets.rs`, `background.rs`; [ADR 0014](../../docs/adr/0014-revision-safe-async-core.md) | Good and consistently applied. |
| Wire contract with skew detection | Generated TypeScript types and a digest checked in `hello` | `session-host/src/contract.rs`, `src-tauri/src/contract.rs`; [ADR 0033](../../docs/adr/0033-capability-and-command-contracts.md) | Good. It is the only place where core types are already forced into serialisable form. |

## Findings

### D-1. Registries exist per subsystem, with no common pattern for first-party registration (P0 as a decision, P1 to apply)

There are at least seven registries (see the inventory). Two of them, languages and version control, follow the same good pattern:

- a trait whose methods take data and a context and return data;
- a registry populated at construction from compiled-in providers plus `IdeOptions` injections;
- capability negotiation (`ProviderRole` and `CapabilitySet`; `Offer` and `Capability`);
- a synthetic second implementation in tests (the fake language server; the non-Git provider required by [ADR 0034](../../docs/adr/0034-provider-neutral-version-control.md)).

The other surfaces do not follow it: commands, views, status items, AI tools, AI context sources, decorations with logic, settings pages, test and package providers (planned). Each is a list of built-ins plus a `match`.

The decision needed is a rule, not a framework:

> Every contribution point has a registry in the core. First-party features register through it at start-up. The registry's item type follows the shape rules of 02 (owned data in and out, cancellable, generation-checked, classified). Extensions later feed the same registries through whichever execution model is chosen.

This is what makes "first-party features consume the same contribution contracts as third-party extensions" true without giving them the same trust or execution model: a first-party handler is a Rust closure registered at start-up; a third-party handler is a proxy that forwards to an isolated runtime. The registry and its consumers cannot tell them apart.

It is a P0 as a decision because Phase 3 018 to 036 will otherwise add eight more families in the built-in style. Applying it to existing surfaces is P1 and incremental.

Four registries cover the owner's surface table:

| Registry | Covers | Starting point |
|---|---|---|
| Commands (metadata and handlers) | commands, menus, keybindings, context menus | `CommandRegistry` plus a handler table replacing the `match` at `session.rs:3044` |
| Providers by contract id | languages, toolchains, debugging, testing, packages, databases, version control, integrations, AI model providers | `ProviderRegistry` and the VCS registry, generalised only as far as a shared id, version and capability header |
| Capabilities callable by AI and extensions (queries, tools, context sources) | AI tools and context, extension-to-extension calls | `ToolRegistry` and `ToolDef` |
| Presentation contributions (views, status items, decorations, themes, settings pages) | UI, themes, settings | `ActiveContributions`; the `VIEWS` constant in `apps/desktop-web/src/workbench/dock.ts` moved into the core |

Whether these are four types or one generic type is an implementation choice. The audit advises against a single generic "contribution" abstraction: the VCS and language contracts are good because they are specific.

### D-2. The core does not say what changed (P0 as a decision, P1 to implement)

Evidence is in 01 A-7: the core emits `IdeEvent::Changed`; the session host recomputes sixteen fingerprints after every job to work out which of about 25 typed events to send.

The session host's `Event` enum (`session-host/src/protocol.rs`) is in fact a well-designed event model. Its events are coarse invalidations that carry identity but not payload ("tasks changed", "diagnostics changed", "document X is at revision N", "VCS diff of these documents changed"), and the consumer pulls what it is showing. That is the correct model for an editor: cheap to emit, naturally coalesced, safe to drop and impossible to use as a data exfiltration channel, because the data still has to be fetched through a permission-checked query.

The problem is only where it lives. Moved into the core:

- each subsystem marks its own change when it mutates state (most already keep a generation or version counter: `roots_generation`, `workspace_epoch`, `ai.version()`, extension `generation()`, document revisions);
- `Ide::poll` returns the typed set;
- the session host forwards instead of fingerprinting; egui and any native workbench get the same events; AI and extensions get a filtered subscription.

What this must not become: a general publish and subscribe bus with arbitrary topics, payload-carrying events, synchronous listeners, or anything a keystroke has to pass through. Typing stays a direct call (`Ide::edit` and the replica path); the event is a flag set as a side effect and delivered on the next poll. The existing coalescing and cap (`MAX_EVENTS_PER_TURN = 64`) stay.

It is a P0 as a decision because every subsystem added without it adds another fingerprint to the adapter and another thing a non-WebView frontend cannot observe.

### D-3. One cancellation type (P1)

Four implementations of the same idea (01 A-5). `ide_ai::CancelToken` is the superset: it supports hooks that abort blocked I/O. Providers written against one cannot be cancelled by code holding another without adapters, and an isolated extension needs one wire representation (a request id plus a cancel message).

Recommendation: one token type in the shared contracts home, with an optional deadline, used by every provider contract. This is a mechanical change and is cheapest during the ADR 0042 extraction, which already moves `CancelToken` into `ide-language-api`. Moving it there would give a language-named crate to version control and AI; it belongs one level lower.

### D-4. One access classification over the existing mechanisms (P1)

The mechanisms are sound and should be kept: per-root trust decisions and epochs ([ADR 0011](../../docs/adr/0011-trust-decisions-and-permission-epochs.md)), the `Authorization` proof re-checked before results are applied (`session.rs:237`), AI grants scoped to provider, model, endpoint, operation, paths and expiry.

What is missing is a shared vocabulary, so that a contract method can declare what it is and one policy can decide for any caller. The owner's five classes are the right vocabulary. Proposed meaning, mapped to what exists:

| Class | Meaning | Decided by | Existing basis |
|---|---|---|---|
| Event | Coarse invalidation, identity only | Subscription allowed if the matching query would be | none yet (D-2) |
| Query | Read state, returns bounded data | Scope (workspace root, path), sensitivity, sharing permission when the result leaves the machine | `ToolAccess::Read`, `ContextRequest`, `Permission::ExternalSharing`, the workspace-anchored reader |
| Command | Run a registered command as the user could | Command's own contexts and `CommandPermission`; consent when the caller is not the user | `CommandRegistry::availability` |
| Proposal | Return a change for review | Always allowed to propose; applying is the user's act | `EditProposal`, resource transactions, `ToolAccess::Propose` |
| Privileged | Start a process, use the network, write without review, read secrets, control the debugger | Explicit per-action approval bound to a fingerprint and epoch; workspace trust | `ToolAccess::Execute` with `ExecutionPlan`, `Permission::WorkspaceExecution` |

Two refinements the current code suggests:

- **Sensitivity for queries.** `ShareDebuggerState` exists because debugger values are more sensitive than source text. Terminal output, environment variables, version control history with author data and local history are similar. A small set of sensitivity labels on queries generalises the single special case.
- **Caller identity.** Today the caller is implicitly "the user" or "the AI agent". With extensions there are three kinds of caller (user, first-party feature, extension or AI). The classification should be evaluated per caller, which requires every registry call to carry one.

Detail and threats are in 05.

### D-5. Lifecycle: generalise "on demand, bounded, stop when idle" (P2)

The language-service manager implements exactly the lifecycle an extension host, a test runner or a database driver needs: start on first use, share, lease while a request is in flight, idle grace, hard cap with eviction, crash backoff, restart limit, whole-tree kill ([lazy-loading.md](../../docs/architecture/lazy-loading.md)). It is specific to LSP (`ide-languages/src/lsp/manager.rs`, 1,587 lines).

Separately, core subsystems are constructed eagerly in `Ide::new` (`session.rs:551-700`), including two worker threads and the three-thread background pool, and all active extensions contribute at start-up.

Recommendation: when the second supervised service kind appears (most likely the toolchain service of 013A, a test runner in 026, or a protocol adapter from 02 B-5), extract the policy part of the manager (keys, leases, grace, caps, backoff) so it can supervise any child service. Do not extract it before a second user exists; [ADR 0033](../../docs/adr/0033-capability-and-command-contracts.md) is right that structure without behaviour fixes boundaries too early.

### D-6. Transactions are already the shared write path; extend, do not replace (P1 for one coupling, otherwise strength)

Every non-typing text change goes through `EditProposal` with preflight, review, per-document undo and a cross-document journal; file operations go through resource transactions with the same checks. `ProposalSource` already distinguishes `User`, `LanguageServer` and `Ai`.

This is the write contract for extensions and AI, and it needs only three small things:

1. `ProposalSource` needs an `Extension(id)` case (and the review UI needs to show it).
2. A proposal should be able to combine text edits and resource operations. Today they are two engines (`transaction.rs`, `resources.rs`); a rename refactoring that moves a file needs both.
3. The proposal model should not depend on LSP types. `transaction.rs` imports `ide_languages::lsp::lsp_types` to convert workspace edits. The conversion belongs at the LSP edge; the proposal type itself should be Sorite's own plain data so that it can cross a process or sandbox boundary and so that the core does not expose `lsp_types` as part of its contract (01 A-5).

There is deliberately "no promise of atomicity across files" on disk (`transaction.rs:19`). That is an honest limit and does not need to change for extensibility.

### D-7. What not to build

The owner's warning about "every keystroke going through seventeen services and an event bus" is well founded, and the current code is firmly on the right side of it: an edit is a direct method call on the owner thread, and the measured keystroke cost is the incremental reparse ([performance.md](../../docs/performance.md)). To keep it that way:

- **No service locator or dependency-injection container.** Subsystems are fields; contribution points are registries. That is all the discovery needed in a statically linked program.
- **No general message bus.** One typed invalidation enum, emitted by the core, is enough (D-2).
- **No interception hooks on the edit path.** Extensions and AI observe revisions after the fact through the change feed (`replica.rs`); they do not get a veto or a transform on keystrokes. Format-on-save and similar remain explicit, bounded steps.
- **No universal provider trait.** [ADR 0033](../../docs/adr/0033-capability-and-command-contracts.md) already rejects it; the audit agrees.
- **No abstraction for a single user.** Each extraction above names its second consumer.
- **No asynchronous runtime adopted for the core for the sake of extensions.** The thread, channel and waker model meets the measured budgets. An extension protocol can be asynchronous on the wire and still be driven by the existing poll loop, as LSP and DAP are today.

### D-8. A home for shared contract types (P1)

The types that several leaves need and currently duplicate (01 A-5): cancellation token, qualified id and its validation, contract id and version, capability header, access class and caller identity, the typed event enum, the plain-data proposal model, error kinds.

They need one leaf location with no dependencies beyond `serde`. Options: grow `ide-extensions::contracts` into it, create a small dedicated crate, or make `ide-language-api` (ADR 0042) broader and rename it. The audit does not choose. It does recommend that the decision be taken at the 013D and 013E checkpoint together with ADR 0042, because that work is about to place several of these types.

Size guard: this location holds types and validation only. No registries with behaviour, no I/O, no threads. If it grows logic, it has become the "biblical enterprise abstraction layer".

### D-9. The wire contract is hand-maintained per feature (P2)

`session-host` exposes 181 bridge commands (`#[tauri::command]` count in `src-tauri/src/app.rs`), each with hand-written argument and result types in `contract.rs` and a wrapper module per feature (`vcs_history.rs`, `tasks.rs`, `debug.rs` and so on, 11,649 lines). The generated TypeScript and digest keep it honest, but every core feature costs a second, parallel API surface.

With registries (D-1) and core events (D-2), new features could reach the page through a small number of generic bridge calls (invoke command, run query, read view model) instead of a bespoke command each. This is a P2 because the current approach works and is well tested; it matters mostly if a native workbench has to reimplement the same 181-call surface.

## How the pieces relate

```mermaid
flowchart LR
  subgraph Callers
    U[User via frontend]
    F[First-party features]
    X[Extensions]
    A[AI agent and workflows]
  end
  subgraph Core["Core (owner thread)"]
    P[Access check:<br/>class, caller, scope, epoch]
    R[Registries:<br/>commands, providers,<br/>capabilities, presentation]
    T[Transactions:<br/>proposals, review, journal]
    E[Typed invalidation events]
    S[Subsystem state]
  end
  U & F & X & A --> P --> R
  R --> S
  R -- proposals --> T --> S
  S -- marks --> E
  E -- filtered --> U & X & A
```

This is the owner's conceptual target restated with what the repository already has: the access check, the transaction engine and most registries exist in local form. The typing path is not in the diagram because it does not pass through any of it.

## Summary of findings

| Id | Finding | Priority |
|---|---|---|
| D-1 | No common registration rule; first-party features bypass registries | P0 decision, P1 apply |
| D-2 | Typed events are derived in the frontend adapter, not emitted by the core | P0 decision, P1 implement |
| D-3 | Four cancellation types | P1 |
| D-4 | Four permission vocabularies; no shared access classification or caller identity | P1 |
| D-5 | On-demand lifecycle exists only for language servers | P2 |
| D-6 | Transaction engine is the right write contract; uses LSP types; text and resource operations are separate | Strength, P1 for the coupling |
| D-7 | Guardrails: no bus, no locator, no edit-path hooks | Guidance |
| D-8 | No home for shared contract types | P1 |
| D-9 | 181 bespoke bridge commands | P2 |
