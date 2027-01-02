---
title: Shared platform contracts (proposed)
sidebar_label: Shared contracts
---

# Shared platform contracts

:::info[Status]

Accepted in ADRs [0050](../../adr/0050-platform-contracts-crate.md) to [0054](../../adr/0054-subsystem-ownership.md) and [0058](../../adr/0058-unified-proposals.md). All ten pieces are **Existing** since Phase 3A (PF-002 to PF-015); what each package left out is listed in its section of the [validation ledger](../../roadmap/phase-3a-validation.md).

:::

First-party features, extensions and AI integrations share ten pieces of infrastructure. Most exist already in a local form; the work is to make one version of each and have everything use it. Rust shapes are in [interface definitions](./interfaces.md).

## The rule behind all of them

> Every contribution point has a typed registry in the core. First-party features register native handlers at start-up. Extensions later register proxies through the same registry. Consumers cannot tell them apart, except by the recorded origin.

A native handler is a function pointer called directly: no serialisation, no process, no sandbox. A proxy forwards to whatever runtime is chosen later. This is how built-in features use the same contracts as third parties without paying for isolation.

## 1. Typed contribution registries

Four registries cover every surface. They are four concrete types, not one generic one.

| Registry | Holds | Consumers | Starting point (Existing) |
|---|---|---|---|
| **Commands** | Descriptor (title, category, icon, key, contexts, menus, permission) and a handler | Palette, menus, keys, toolbar, context menus, AI, extensions | `CommandRegistry` in `ide-core/src/commands.rs` |
| **Providers** | Implementations of a domain contract, keyed by contract id | The subsystem that owns the contract | `ProviderRegistry` (languages), the VCS registry |
| **Capabilities** | Queries, tools and context sources with a schema, class and limits | AI agents and workflows, extensions calling the host | `ToolRegistry` and `ContextRequest` in `ide-ai` |
| **Presentation** | Views, status items, themes, icon sets, decoration sets, settings sections | Frontends | `ActiveContributions`, the `VIEWS` constant in the page |

Each entry records its **origin**: built in, a named extension, or an external adapter. Disabling an extension removes its entries and cancels their in-flight calls (Existing behaviour for language bindings, generalised).

### Provider contracts stay specific

There is no universal provider trait ([ADR 0033](../../adr/0033-capability-and-command-contracts.md)). Each domain keeps its own trait (`LanguageProvider`, `VcsProvider`, and later test, package, profiler, database, debug-visualiser and integration providers). What they share is a small header: id, contract id and version, capabilities offered, origin, execution target.

**As built (PF-011).** Every provider registry carries an `ide_contracts::ProviderHeader` (id, contract id, version, origin, target): language providers (`sorite.language.provider`), version control providers (`sorite.vcs.provider`) and toolchain probe sets (`sorite.toolchain.probes`, one per ecosystem, named `sorite.toolchains/<ecosystem>`). Each registry admits a registration through `ProviderHeader::admit`: the same contract at a version no newer than the host implements, else the typed `ContractError::Version`. `Ide::provider_headers` returns the merged list for diagnostics. Admitting older major versions is a recorded follow-up: compatibility across major versions is to be reviewed before production acceptance ([security model](./security-model.md#follow-ups-before-production-acceptance)).

A provider contract must follow the **shape rules** so it can be served from outside the process later:

1. Inputs and outputs are owned, serialisable data.
2. Calls take a request context (caller, cancellation, deadline, scope) and may fail or time out without corrupting core state.
3. Calls are coarse: per operation or per visible range, never per keystroke or per line.
4. Results name the revision or generation they were computed for.
5. Changes are returned as proposals.
6. Each method declares an access class.

## 2. Command registration and dispatch

| Handler kind | Runs | Used by |
|---|---|---|
| Native | A function in the owning subsystem, called directly | First-party commands |
| Declarative | A built-in action from a manifest (`insert_text`, `insert_comment`, `set_editor_theme`, and later a small fixed set) | Declarative extensions (Existing) |
| Frontend | Nothing in the core; the frontend handles it (open a dialog, focus a view) | UI-only commands, declared as such |
| Endpoint | A proxy to an extension or external endpoint | Later |

Dispatch is one path (Existing): the core computes workspace, trust and editor context itself, checks availability and the access class for the caller, then runs the handler. A command is added in one place.

As built (PF-007):

- `CommandRegistry` (`ide-core/src/commands.rs`) holds every command with its handler, origin (`BuiltIn`, `Extension`, `Frontend`) and metadata, indexed by id. It lists built-ins, then extension commands, then frontend-local commands.
- First-party native handlers are a static table in `ide-core/src/command_handlers.rs`, each entry named for its owning subsystem. Built-ins not in the table are frontend commands. No `match` on a command id is left in the session.
- Registration rules: an id is registered once, whoever holds it (the error names both origins); an extension may register only declarative handlers, in its own `<extension id>/` namespace; a frontend only frontend handlers, never needing a trusted folder; `Endpoint` is refused (reserved). Removal is by the registering origin only, built-ins stay, and it marks `Registry{Commands}`.
- A frontend command's access class is always `Command`. A trusted folder stays its precondition; the privileged step it leads to (running a task, opening a terminal, starting a debugger) has its own check.
- `Ide::register_commands` and `Ide::unregister_command` are the public path. The WebView session host registers its own workbench commands there, so the page no longer appends a second list.
- Counters per origin (registrations, invocations, denials, failures), bounded to 64 origins plus one shared entry.
- Each frontend still carries out its own frontend commands (egui and the WebView each implement the ones they show). Typed command arguments are not built yet.

Commands may take typed arguments described by a schema, so AI and extensions can invoke them with validated input.

## 3. Typed invalidation events

The core emits a closed enum of **coarse invalidations**. An event says what changed and for which identity. It never carries content.

- Examples: document revision moved; diagnostics changed for a document; tasks changed; debugger state changed; VCS status changed; extension set changed; a registry changed.
- A subsystem marks an invalidation at the point where it mutates state (`Ide::mark`, crate-internal). Consumers drain the coalesced set with `Ide::take_invalidations` after an owner turn (Existing since PF-004, `ide-core/src/invalidations.rs`).
- Consumers pull what they show through queries, which are permission-checked.
- Delivery is bounded and coalesced per turn (Existing in the session host: 64 events per turn); save results are never dropped.
- Subscriptions are filtered by caller: a subscriber receives an event only if it could run the matching query.

The vocabulary is `ide_contracts::wire::Invalidation`. Since PF-004 the core marks tasks, terminals, the debugger, search, diagnostics, semantics, version control, local history, roots and the explorer; the session host maps each value to its existing wire event and no longer fingerprints those areas. The reporters that remain, and the package that removes each, are listed in the [Phase 3A ledger](../../roadmap/phase-3a-validation.md#pf-004-typed-invalidation-events-from-the-core).

:::info Rule for new subsystems
A new subsystem marks invalidations where it changes observable state. It never adds a fingerprint or a version counter that a frontend compares after every job.
:::

PF-011 raised the vocabulary to version 1.1 (`INVALIDATION_VERSION`): `Toolchains` (discovery, managed installs and choices), `Output { channel }` (new lines in an output channel) and `Registry { OutputChannels }` (a channel appeared or went away). Later versions added `Notifications` (1.2), `RunConfigurations` (1.3) `Appearance { slot }` (1.4, [appearance packs](../appearance-packs.md)) and `Artifacts` (1.5, [artifact inspection](../artifact-inspection.md)).

The set holds at most 256 distinct values. Identical values merge, `Document` keeps the latest revision, `VcsDiff` merges its document lists, and an overflow collapses the whole set into one `Resync` for the local target until it is drained. A consumer that pulls everything on `Resync` ends in the same state as one that saw every value (tested).

**Not built:** arbitrary topics, payload events, synchronous listeners, vetoes, or any event on the typing path. Document changes are observed through the bounded change feed (Existing, `replica.rs`), by revision, after the edit has been applied.

Delivery is bounded per consumer. On overflow a consumer's pending entries collapse into one `Resync` for the area, and its next pull returns the current state with its revision, so a missed event cannot leave it stale. Results are revision-aware and older ones are discarded. Delivery to extensions, AI and contributed observers is off the typing and rendering paths (accepted with ADR 0052).

## 4. Capability discovery

- The contract table (Existing, `ide-extensions/src/contracts.rs`) lists every contract, its version and whether this build implements it.
- Each registry can be listed with filters (by contract, origin, class, language, target). The frontend receives the table in `hello` (Existing); AI agents and extensions receive only the entries their caller may use.
- Providers negotiate what they offer (`CapabilitySet`, `Offer`: Existing). A missing capability is an explicit `Unsupported`, never a silent no-op.

### As built (PF-009)

- `CapabilityRegistry` (`ide-core/src/capabilities.rs`) holds every query, tool and context source with a `CapabilityDescriptor` (`ide-contracts`): id, version, contract, schema, access class, cost hints, limits and origin. Only native handlers run; declarative, frontend and endpoint handlers are refused at registration until a runtime or adapter is approved.
- The built-in entries are a table in `ide-core/src/capability_handlers.rs`: the 11 AI tools (unchanged ids, schemas and limits), 5 shared queries (outline, workspace symbols, version-control status and diff, resolved tools) and the 11 context sources.
- Three views of the same entries: the tool list an agent run sees (filtered by its grants each turn), the context sources collection asks in priority order, and `Ide::call_capability` for any caller with access. A proposal or privileged entry is never callable as a query.
- One call path for every caller: look up, access check with the registered class, the caller's limits, handler. Results are bounded and marked when cut; every call has a deadline and can be cancelled; a result for an older revision or permission epoch is returned as `Stale`.
- Background callers (agents, extensions) are held to calls in flight and calls per minute, and their scans queue behind the person's (I-10). Counters by origin and caller record calls, denials, failures, time and bytes.

### As built (PF-010)

- `PresentationRegistry` (`ide-core/src/presentation.rs`, `Ide` field `presentation`) lists the 13 built-in views, 3 activities and 13 status items with the ids the frontends already used; `tests/fixtures/presentation.txt` is the oracle. Shapes are in [Interfaces](./interfaces.md#presentation-in-ide-core).
- Contributions are namespaced, length-bounded plain text, at most 64 per origin, and refer only to registered commands and queries. Built-in content and isolated views are refused to contributors.
- Declarative data comes from a query through the capability registry, so it gets the access check, caller limits and accounting of PF-009, then is bounded and attributed by the core. Nothing is queried for a view no frontend shows.
- The session host exposes `presentation`, `view_data_request`, `view_data` and `view_data_release` with events `presentationChanged` and `viewDataChanged`; the WebView builds its view list from it and draws the tree kind; egui's View menu lists the core's views it draws.

## 5. Caller identity and access classification

Every registry call carries a **caller**:

| Caller | Examples |
|---|---|
| User | An action through a frontend |
| First party | A built-in subsystem acting on its own (format on save, a background refresh) |
| Extension | A named extension, with its granted permissions |
| Agent | An AI run, with its provider, model and grants |

Every registry entry declares a **class**:

| Class | Meaning | Decided by |
|---|---|---|
| Event | Coarse invalidation, identity only | Allowed if the matching query would be |
| Query | Reads state, returns bounded data, with a sensitivity label | Scope, sensitivity, and external sharing when the result leaves the machine |
| Command | Runs a registered command as the user could | The command's contexts and permission; consent when the caller is not the user |
| Proposal | Returns a change for review | Always allowed to propose; applying is the user's act |
| Privileged | Starts a process, uses the network, writes without review, reads secrets, controls the debugger | Workspace trust plus an explicit approval bound to a fingerprint and epoch |

The decision uses the mechanisms that exist: per-root trust and epochs, the `Authorization` proof re-checked before results apply, and scoped grants (the AI `Grant` shape, generalised to extensions). The effective permission is the more restrictive of the caller's and the entry's, so an extension cannot escalate through a first-party command.

`ToolAccess`, `Operation` and `CommandPermission` map onto this table and are retired as separate vocabularies.

### Who establishes identity, and how it survives nesting

Accepted with ADR 0053.

- The **trusted host** attaches caller, origin and access class where a request enters. Request data never does: there is no caller field on any bridge command, manifest entry, tool call or protocol message, and the types have no deserialisation path from untrusted input.
- Every call carries a **call context**: the originating caller and the chain of delegates. Effective authority is the **intersection** over the chain. A command that runs a command, a tool that issues a query and a first-party handler serving an extension or agent pass the context on unchanged.
- A first-party handler never lends its authority to the request it serves. Where it must exceed the originator (a fixed, named purpose such as producing a redacted summary), that is an explicit, audited elevation from a table checked by a test.
- A user confirmation is bound to the exact operation, caller chain and scope it was shown for, and is used once.
- Tests cover confused-deputy and privilege-escalation cases (PF-005).

### As built (PF-005)

`ide_core::access` holds the check. `Ide::check(cx, request)` takes a `CallContext` and a `Request` (class, optional path, optional root permission) and returns an `Authorization` bound to origin, class, root and epoch; `Ide::is_authorized` re-checks it. The caller axis is a fixed table:

| Caller | Event, query | Proposal | Command | Privileged |
|---|---|---|---|---|
| User, first party | Allowed | Allowed | Allowed | Allowed if the root allows it (trust for processes) |
| Agent | Allowed if the root allows sharing | Allowed if the root allows sharing | Denied | Process: only with the user's confirmation of that exact step; the rest denied |
| Extension | Denied (nothing is granted until PF-013) | Denied | Denied | Denied |

- **Confirmations** are minted by a frontend host after its native dialog (`Ide::confirm_for_user`) and consumed once by `Ide::check_confirmed`. They name the operation (a Git plan, a schema download, an agent's approved task plan), the caller chain and the root at its epoch; anything else is refused, a changed epoch as stale.
- **Elevations** are listed in `ELEVATIONS` (read-only version control and tool version probes, which run in restricted folders) and recorded in the audit log on first use.
- **Audit**: denials, commands, proposals, privileged steps and elevations, with caller, class and folder label, no content; the latest 256 per session (`Ide::access_audit`).
- **Classification**: every command and AI tool with its class is a reviewed table, `crates/ide-core/tests/fixtures/access-classes.txt`; a test fails when one is added or changes class.
- Routed through the check: command execution, AI tool calls, the agent's task runs, proposals applied by the user, version-control operations, task and debug launches, AI content sharing (`authorize_in`), schema downloads. Provider and model grants for AI requests stay in `ide-ai` and are checked before dispatch, as before.

### As built (AG-004): agent sessions

A call made in an [agent session](./agentic-operation.md) carries an `AgentBinding` (session id and generation) on its `CallContext`, set by the AI host and kept through every delegation. The check then applies the charter rule before the caller and root axes: the session must exist, belong to the agent caller's run, be at that generation, be active (or paused keeping reads, for reads), not expired, on the charter's provider and model, with the class in the charter, the target owned where the class acts on or reads an agent-owned session, budget left, and every chartered folder still open at its approved epoch. Then the policy: `access::agent_class_allowed` denies every operation class until the owner's AG-006 decision. Reads and proposals keep the table above, limited to the charter's folders; tasks (`Privileged(Process)`) are refused in a session because no class grants them yet; a debugger read without a class counts as `debug.observe.user`.

- `Request::agent_operation(class)` and `Request::acting_on(resource)` come from the entry's own descriptor, never from request data. Built-in commands with an agent operation descriptor (`commands::AGENT_OPERATIONS`: pause, step over, into and out, stop; all on the focused session, which the agent must own) are reached through it; every other command stays denied, and only built-ins may carry one.
- `Ide::agent_call` runs the check and then counts the call in the session, or counts the refusal and ends the session where the refusal or a refusal flood says so. AI tool calls, commands and registry queries in a session go through it.
- A call of a run that has a live session but lost the binding is refused; an agent operation outside any session is refused; external tools are refused in a session.
- Audit entries carry the agent session binding and operation class; every call in a session is recorded (not only denials), stale and cancelled calls as such.
- A subsystem's own check (through `Cx`) never sees agent sessions and so refuses a call that carries a binding: fail closed.

## 6. Cancellation, deadlines and resource limits

- One `CancelToken` with optional hooks to abort blocked I/O, and one `Deadline`. They replace four cancellation types.
- A **request context** travels with every provider and capability call: caller, cancel, deadline, scope, budget.
- Budgets are declared per entry (largest input, largest output, most items, time) and per caller (concurrent calls, calls per interval). Exceeding one is a typed `Limit` error, not a truncation the consumer cannot see.
- On the wire, cancellation is a request id plus a cancel message, as LSP and DAP already do.

Cancellation and deadlines exist in two forms that must not be confused. Inside a process they are runtime objects (`CancelToken`, a monotonic `Deadline`). Across a process boundary they are data: a cancel request naming a ticket, and a `TimeBudget` duration from which the receiving host derives its own deadline. Runtime objects are never serialised.

## 7. Versioned contracts

- A contract has a `major.minor` version. Minor versions add optional fields or methods; a major version may remove or change them.
- A provider or manifest binding states the range it supports. The host picks the highest version both sides support, or reports **Incompatible** with the reason.
- A removed major version is supported for a stated deprecation window, announced in the contract table.
- Manifest format, host API version and contract versions are three separate numbers (today `engine` covers the first two).
- The bridge contract keeps its digest (Existing).

## 8. Transactional workspace modifications

The transaction engine (Existing: [ADR 0016](../../adr/0016-shared-edit-transactions.md), [ADR 0032](../../adr/0032-local-history-and-resource-transactions.md)) is the only write path for anything that is not typing. Three changes make it the shared contract:

1. **Plain data.** `Proposal` moves to `ide-contracts` as Sorite's own serialisable type. LSP workspace edits are converted at the LSP edge.
2. **One proposal, both kinds of change.** Text edits and file operations (create, move, copy, delete) in one reviewed unit, so a refactoring that renames a file is a single proposal. The two existing engines keep their checks and run under one preflight.
3. **Source is a caller.** `ProposalSource` becomes the caller identity, so the review shows which extension or agent proposed the change.

Unchanged: preflight against expected revisions and file versions, review before apply, one undo step per document, the cross-document journal, no automatic save, and no promise of atomicity across files on disk.

### Mixed text and filesystem proposals

Accepted with ADR 0058, which has the full rules. In short: such a proposal is **not atomic** and is never described as atomic. Operations run in a fixed order (validate, journal, create, move and copy, text edits as one undo group, file replacements each by temporary file and rename, deletions last). Each file replacement is atomic; the whole is not. On failure the commit stops, completed steps are rolled back in reverse where that is safe, and every operation is reported as applied, not applied, rolled back or could not be rolled back. A bounded journal written before the first filesystem step lets the next start show an interrupted change to the user, who decides; nothing is replayed automatically.

### As built (PF-008)

- **One commit function.** `Ide::commit_proposal` takes the approving caller, the proposal, the accepted edits and the review. Every writer's proposal ends there: language-server edits and renames, AI edits and inline suggestions, local-history restore, version-control ignore rules, replace-all and templates. They already built the one core `EditProposal`, so their constructors stay and only the apply path moved.
- **Plain-data proposals.** `Ide::submit_proposal` converts the `ide-contracts` `Proposal`: root id and relative path to a path inside that root, UTF-16 positions, expected revisions and file versions checked now. A stale base is refused with `ContractError::Stale` and the current revisions and versions. Each path also passes the access check for the caller.
- **Review lifecycle.** A proposal is pending, then approved, rejected or expired. At most 4 are pending per caller and 16 in all, each for 30 minutes. Only `Caller::User` with no delegates may approve, so a proposer never approves its own proposal; no grant covers any kind of proposal yet. Submission, approval, rejection and expiry are in the access audit log.
- **Order.** File operations run created, then moved and copied, then deleted, in the given order within each kind. When two operations touch the same path (a language server may delete and recreate a file), the given order is kept because it is a dependency.
- **Closed files.** A commit never writes a file's text to disk. A closed file it edits becomes an unsaved buffer, as before, so there is no "replace a closed file" step. The one exception is an accepted [snapshot](../../guides/snapshots.md): its whole new text is written as a file operation (`ResourceOp::Write`), which keeps the text before it for undo and for a rollback after a crash.
- **Journal.** The entry lives in `<config>/recovery/changes/`. It is written and flushed before the first operation and marked after each one, with what each step did (so it can be undone) and, for deletions, whether local history keeps a copy. It is removed when the change completes or its rollback has run.
- **Failure and rollback.** The commit stops at the first failure. Completed operations are rolled back newest first, each only if what it made is unchanged, and the text transaction is undone. A deleted file of up to 16 MiB is put back from memory; a larger one, or one deleted before a crash, cannot be (local history keeps a copy when on). Every operation ends as applied, not applied, rolled back, or not rolled back with the reason.
- **Interrupted changes.** At the next start the person sees a notice, and `Ide::interrupted_changes` lists each change with its per-operation state. `resolve_interrupted_change` rolls back or keeps; nothing happens without that choice.
- **Undo.** Undoing a committed mixed proposal undoes its text and its operations together.

## 9. Subsystem lifecycle management

- **Subsystems** inside the core share a four-method lifecycle (`poll`, `permission_changed`, `roots_changed`, `shutdown`); see [crates](./crates.md#a-small-lifecycle-trait).
- **Supervised services** (language servers today; debug adapters, test runners, protocol adapters, an extension host later) share one policy extracted from the LSP manager: start on first use, share by key, lease while a request is in flight, idle grace, a hard cap with eviction of the longest-idle eligible service, crash backoff, a restart limit, whole-tree kill.
- **Extensions** activate on declared events and deactivate when idle, disabled, revoked, crashed or over budget; see [extension platform](./extension-platform.md#lifecycle).

## 10. Error handling and observability

- One error enum for contract calls: cancelled, timed out, denied (with the reason and what would allow it), stale, unsupported, over limit, unavailable, failed. Providers map their own errors into it; details stay in the message.
- Errors are values (Existing rule). A contribution that fails affects only its own result. Repeated failures trip the supervision policy.
- **Output channels** (PF-011, `ide_core::output`): bounded logs a frontend pulls by sequence number with `Ide::output_channels` and `Ide::output_since`. `notices` holds every core notice; `language/<server id>` holds a server's `window/logMessage` lines and its redacted stderr. Each channel keeps at most 2,000 entries and 512 KiB, an entry at most 2,000 bytes; at most 64 channels exist. A reader whose position was evicted is told so. A stream of a service is a channel too, `services/<connection>/<stream>`; its lines carry the service's own times, and lines that came too fast leave a gap in the numbers ([Services](./services.md#streams)).
- **Observability** is bounded and local: per origin, counts of calls, failures, time-outs, cancellations, time spent and peak memory where measurable; current activation state and why. It feeds the extension diagnostics view (P4-035), the resource monitor (Phase 3 030) and the AI audit log (Existing). No content is recorded and nothing is uploaded.

## What is deliberately absent

| Not built | Because |
|---|---|
| Service locator or dependency-injection container | Subsystems are fields; contribution points are registries. That is all the discovery a statically linked program needs. |
| Generic event bus | One closed invalidation enum is enough and can be reasoned about. |
| Hooks on the edit path | Typing must stay a direct call measured in fractions of a millisecond. |
| Universal provider trait or generic "contribution" type | Specific contracts are why the language and VCS ones are good. |
| Async runtime in the core | The thread, channel and waker model meets the measured budgets; protocols can be asynchronous on the wire and still be driven by the poll loop. |
| An abstraction with one user | Each extraction in the plan names its second consumer. |
