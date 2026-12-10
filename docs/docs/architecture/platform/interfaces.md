---
title: Interface definitions (proposed)
sidebar_label: Interfaces
---

# Interface definitions

:::warning[Mostly proposals, not code]

The shapes below show intent and constraints. Names, fields and signatures are settled by the package that implements each one, after inspecting the code at that time. Nothing here exists in the repository unless marked Existing in the table below.

:::

All shared types live in `ide-contracts` unless a comment says otherwise. They are owned, serialisable data with no behaviour beyond validation, except the runtime objects, which are never serialised.

## What exists (as built)

`crates/ide-contracts` exists since PF-002. Its `wire` module holds serialisable data and its `runtime` module holds process-local objects; the crate depends only on `serde`.

| Type | Status | Differences from the sketches below |
|---|---|---|
| `ExtensionId`, `QualifiedId`, `ContractId` | Existing | Also `TargetId`. One grammar each, at most 64 bytes (128 for qualified ids); serde refuses invalid text. The contract table in `ide-extensions` and manifest extension ids use these validators. |
| `ContractVersion`, `VersionRange` | Existing | `VersionRange` fields are private so an empty range cannot be built, also not from data. |
| `Origin`, `ProviderHeader` | Existing | `Origin::Extension { id }` is a struct variant. Used by the version control registry (`Registry::headers`). |
| `ExecutionTarget`, `ResourceId`, `Place`, `RelPath`, `RootId`, `DocumentId`, `LooseFileId`, `AppFileKind` | Existing | `ExecutionTarget::Named { id }` and `Place::Loose { id }` are struct variants; `Place::Application` names its kind `file`. The core's own `RootId` and `DocumentId` are not migrated yet. |
| `Sensitivity`, `Privilege`, `AccessClass`, `Scope` | Existing | Unused until PF-005. |
| `Budget`, `TimeBudget`, `CancelRequest` | Existing | `Budget.time` is a `TimeBudget`, not a `Duration`. |
| `CancelToken`, `Deadline` | Existing (runtime) | `CancelToken::child` added. The version control `Cancel` is this type; the AI and language-provider tokens wrap it and convert both ways. |
| `Caller`, `CallContext` | Existing (runtime) | `delegate` also takes the delegate's deadline and refuses chains longer than eight. No `Deserialize`, so neither can come from request data. |
| `CallerRecord` | Existing | New: the wire record of a caller for reviews and audit, since a `Caller` is never serialised. `Proposal.source` is a `CallerRecord`. |
| `ContractError` | Existing | `Limit { what }` holds a `String`; `Invalid { what, reason }` added for malformed input. |
| `Invalidation`, `RegistryKind` | Existing | `Registry { registry }` is a struct variant. Not emitted until PF-004. |
| `Proposal`, `Change`, `TextTarget`, `Expect`, `TextEdit`, `Position`, `WorkspacePath`, `FileVersion` | Existing | `WorkspacePath.path` is a `RelPath`; `FileVersion` is a length and a content hash. `Proposal::validate` checks bounds, overlapping edits and paths written twice. Not used by the engines until PF-008. |
| `TargetStatus`, `TargetState`, `Ide::target_status`, `Ide::targets`, `Ide::target_of` (`ide_core::targets`) | Existing (PF-006A) | `TargetState` is `Connected`, `Disconnected` or `Resynchronising` (from reconnection until the frontend takes the coalesced `Resync`). Only `Local` exists in products; `ide_core::testing::TestTarget` (feature `testing`) attaches a synthetic one. |
| `Cx`, `Subsystem` (`ide_core::subsystem`) | Existing (PF-006, PF-006A) | The four lifecycle steps of ADR 0054 plus `resync(cx, target)`, a default method that marks `Resync { target }`. |
| `RequestCx`, `Authorisation`, `InstallId`, `Provenance`, `Events` | Proposed | Added by the packages that need them (PF-004, PF-005, PF-013). |
| Everything in `ide-core` and `ide-ai` below | Proposed | |

## Identity and versions

```rust
/// `publisher.extension`, lowercase; one validator for the whole workspace.
pub struct ExtensionId(Arc<str>);
/// `publisher.extension/local-name`: providers, commands, views, tools.
pub struct QualifiedId(Arc<str>);
/// `sorite.<area>.<name>`.
pub struct ContractId(Arc<str>);

pub struct ContractVersion { pub major: u16, pub minor: u16 }
/// Inclusive lower bound, exclusive upper major: `>=1.2, <3`.
pub struct VersionRange { pub min: ContractVersion, pub below_major: u16 }

pub enum Origin {
    BuiltIn,
    Extension(ExtensionId),
    /// Reached through an interoperability adapter (for example an external tool server).
    External { adapter: QualifiedId, name: String },
}

/// Shared by every provider registration.
pub struct ProviderHeader {
    pub id: QualifiedId,
    pub contract: ContractId,
    pub version: ContractVersion,
    pub origin: Origin,
    pub target: ExecutionTarget,
}
```

## Callers, access and scope

```rust
pub enum Caller {
    User,
    FirstParty(&'static str),
    Extension(ExtensionId),
    Agent { run: u64, provider: String, model: String },
}

pub enum Sensitivity {
    /// Names and structure: file lists, project graph, symbol names.
    Structure,
    /// Source text and diagnostics.
    Content,
    /// Version control history and author data.
    History,
    /// Terminal and task output, environment variable names.
    Runtime,
    /// Paused program state.
    Debugger,
}

pub enum Privilege { Process, Network, UnreviewedWrite, DebuggerControl, Secret }

pub enum AccessClass {
    Event,
    Query(Sensitivity),
    Command,
    Proposal,
    Privileged(Privilege),
}

/// What a call is authorised for: one workspace root at one epoch.
pub struct Scope { pub root: RootId, pub epoch: u64 }

pub enum ExecutionTarget {
    Local,
    /// A named, user-configured target (WSL distribution, SSH host, container).
    Named(TargetId),
}

/// Where a workspace resource is. Opaque to frontends, which show `display`.
/// Never an absolute path on a contract.
pub struct ResourceId { pub target: ExecutionTarget, pub place: Place }

pub enum Place {
    /// A file inside a workspace root.
    Workspace { root: RootId, path: RelPath },
    /// A file outside every root that the user opened explicitly (command
    /// line, file dialog, drop). The host that owns the file keeps the real
    /// path; the token is valid for the session and names nothing else.
    Loose(LooseFileId),
    /// A file Sorite owns: user settings, keybindings, a recovery copy.
    Application { kind: AppFileKind, name: String },
}

/// Identifies an open document for its lifetime. Survives rename, move and
/// reconnection; never encodes a path or a target.
pub struct DocumentId(u64);
```

## Runtime objects and wire types

`ide-contracts` keeps these apart (ADR 0050). The definitions below marked *runtime* are process-local and never serialised; everything else is wire data.

```rust
// runtime: valid inside one process only
pub struct CallContext {
    /// Who the request is ultimately for. Set by the host at the entry boundary.
    origin: Caller,
    /// Each party that passed the request on. Effective authority is the
    /// intersection over `origin` and every delegate.
    delegates: SmallVec<[Caller; 2]>,
    cancel: CancelToken,
    deadline: Deadline,
}
impl CallContext {
    /// Pass the request on. Authority can only narrow.
    pub fn delegate(&self, via: Caller) -> CallContext;
    // No public constructor from data, and no `Deserialize`.
}

// wire: what crosses a process boundary instead
pub struct TimeBudget { pub millis: u32 }
pub struct CancelRequest { pub ticket: u64 }

/// Assigned by the host at installation; grants are stored against it.
/// Never taken from the manifest.
pub struct InstallId(/* opaque */);
pub struct Provenance {
    pub source: InstallSource,          // local folder, local package, later: a registry
    pub digest: [u8; 32],               // of the installed content
    pub signer: Option<SignerId>,       // when signing exists; verified by the host
}
```

## Cancellation, deadlines and budgets

```rust
#[derive(Clone)]
pub struct CancelToken(/* shared flag and optional hooks */);
impl CancelToken {
    pub fn cancel(&self);
    pub fn is_cancelled(&self) -> bool;
    /// Runs once on cancellation; used to abort blocked I/O.
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static);
}

pub struct Deadline(pub Option<Instant>);

pub struct Budget {
    pub max_input_bytes: usize,
    pub max_output_bytes: usize,
    pub max_items: usize,
    pub timeout: Duration,
}

/// Travels with every provider and capability call.
pub struct RequestCx {
    pub caller: Caller,
    pub scope: Scope,
    pub cancel: CancelToken,
    pub deadline: Deadline,
    pub budget: Budget,
}
```

## Errors

```rust
pub enum ContractError {
    Cancelled,
    TimedOut,
    /// `needs` says what would allow it (a permission, trust, an approval).
    Denied { reason: String, needs: Option<String> },
    /// Computed for an older revision, epoch or generation.
    Stale,
    Unsupported,
    Limit { what: &'static str },
    Unavailable(String),
    /// The workspace host for this target is not connected. Local state is kept.
    Disconnected,
    /// The connection was lost while the operation ran. Not replayed automatically.
    Interrupted,
    Failed(String),
}
```

## Invalidations

```rust
/// Closed, coarse and content-free. Extended only by a contract version change.
pub enum Invalidation {
    Document { doc: DocumentId, revision: u64 },
    DocumentClosed { doc: DocumentId },
    Diagnostics { doc: Option<DocumentId> },
    Semantics { doc: DocumentId },
    Language { doc: DocumentId },
    Explorer,
    Roots,
    Permissions { root: RootId },
    Tasks,
    Debug,
    Terminals,
    Terminal { id: u64 },
    Search,
    History,
    Vcs,
    VcsDiff { documents: Vec<DocumentId> },
    Ai,
    Extensions,
    Registry(RegistryKind),
    Presentation,
    /// A workspace host reconnected or an epoch advanced: pull this area again.
    Resync { target: ExecutionTarget },
    /// Connection state of a target changed (connected, disconnected).
    Target { target: ExecutionTarget },
}

pub enum RegistryKind { Commands, Providers, Capabilities, Presentation }
```

In the core:

```rust
impl Ide {
    /// Background results are applied; the coalesced set since the last call is returned.
    pub fn poll(&mut self, now: Instant) -> Vec<Invalidation>;
}

/// Given to subsystems inside their context. Marking is a set insertion.
pub struct Events<'a> { /* ... */ }
impl Events<'_> { pub fn mark(&mut self, what: Invalidation); }
```

## Proposals

```rust
pub struct Proposal {
    pub title: String,
    pub source: Caller,
    pub explanation: String,
    pub evidence: Vec<String>,
    pub changes: Vec<Change>,
}

pub enum Change {
    Text { target: Target, expect: Expect, edits: Vec<TextEdit> },
    Create { path: WorkspacePath, content: Option<String> },
    CreateFolder { path: WorkspacePath },
    Move { from: WorkspacePath, to: WorkspacePath, expect: FileVersion },
    Copy { from: WorkspacePath, to: WorkspacePath, expect: FileVersion },
    Delete { path: WorkspacePath, expect: FileVersion },
}

/// A root id and a relative path; never an absolute path on a contract.
pub struct WorkspacePath { pub root: RootId, pub relative: String }

pub enum Expect { Revision(u64), File(FileVersion), Absent }
/// UTF-16 positions, as the editor and LSP use.
pub struct TextEdit { pub start: Position, pub end: Position, pub text: String }
```

## Commands (in `ide-core`)

```rust
pub enum CommandHandler {
    /// First party: called directly on the owner thread.
    Native(fn(&mut Ide, &Invocation) -> Result<CommandOutcome, ContractError>),
    /// From a manifest.
    Declarative(CommandAction),
    /// The frontend runs it; the core only checks availability.
    Frontend,
    /// An extension or external endpoint.
    Endpoint(EndpointId),
}

pub struct Invocation {
    pub cx: RequestCx,
    pub active: Option<DocumentId>,
    pub site: CommandSite,
    /// Validated against the command's argument schema.
    pub args: serde_json::Value,
}

impl CommandRegistry {
    pub fn register(&mut self, descriptor: CommandDescriptor, handler: CommandHandler, origin: Origin)
        -> Result<(), RegistryError>;
    pub fn unregister_origin(&mut self, origin: &Origin);
}
```

A native handler is a function pointer, so calling it does not borrow the registry and costs one indirect call.

## Capabilities: queries, tools and context sources (in `ide-core`)

```rust
pub enum CapabilityKind { Query, Tool, ContextSource }

pub struct CapabilityDescriptor {
    pub id: QualifiedId,
    pub version: ContractVersion,
    pub kind: CapabilityKind,
    pub title: String,
    /// Shown to users and, for tools, to models. Untrusted when the origin is not built in.
    pub description: String,
    pub input_schema: serde_json::Value,
    pub output: String,
    pub class: AccessClass,
    pub budget: Budget,
    pub origin: Origin,
}

pub enum Started { Done(Output), Pending }

pub enum CapabilityHandler {
    Native {
        start: fn(&mut Ide, call: CallId, cx: &RequestCx, input: &serde_json::Value)
            -> Result<Started, ContractError>,
        poll: fn(&mut Ide, call: CallId) -> Option<Result<Output, ContractError>>,
        cancel: fn(&mut Ide, call: CallId),
    },
    Endpoint(EndpointId),
}

pub struct Output {
    pub text: String,
    pub truncated: bool,
    /// Where the data came from: files and revisions, provider, repository.
    pub provenance: Vec<Provenance>,
}
```

This is the existing `ToolDef`, `ToolHost::start_tool`, `poll_tool` and `cancel_tool`, made data-driven.

## Presentation (in `ide-core`)

```rust
pub struct ViewDescriptor {
    pub id: QualifiedId,
    pub title: String,
    pub icon: Option<String>,
    pub default_dock: Dock,
    /// Contexts in which the view is offered (workspace open, capability present).
    pub when: Vec<Condition>,
    pub content: ViewContent,
    pub origin: Origin,
}

pub enum ViewContent {
    /// Drawn by first-party frontend code, selected by id.
    BuiltIn,
    /// A model the frontend renders with host components.
    Declarative(ViewModelKind),
    /// An isolated surface owned by one extension. Needs the `ui.customView` permission.
    Isolated,
}

pub enum ViewModelKind { Tree, Table, List, Form, Text, Markdown }

pub struct StatusItemDescriptor {
    pub id: QualifiedId,
    pub side: Side,
    pub priority: i32,
    pub command: Option<QualifiedId>,
    pub origin: Origin,
}
```

A declarative view's data is pulled through a capability query and refreshed on `Invalidation::Presentation`; it is never pushed as markup.

## Subsystems (in `ide-core`)

```rust
/// Borrowed parts of the kernel a subsystem may use. No access to other subsystems.
pub struct Cx<'a> {
    pub documents: &'a Documents,
    pub roots: &'a Roots,
    pub access: &'a Access,
    pub background: &'a Background,
    pub events: Events<'a>,
    pub now: Instant,
}

pub trait Subsystem {
    fn poll(&mut self, cx: &mut Cx<'_>);
    fn permission_changed(&mut self, cx: &mut Cx<'_>, root: RootId);
    fn roots_changed(&mut self, cx: &mut Cx<'_>);
    fn shutdown(&mut self);
}
```

## Supervised services (extracted from the LSP manager)

```rust
pub struct ServicePolicy {
    pub idle_grace: Duration,
    pub max_running: usize,
    pub start_timeout: Duration,
    pub shutdown_timeout: Duration,
    pub max_restarts: u32,
    pub backoff: Duration,
}

pub enum ServiceState { Starting, Running, Stopping, Crashed, Failed }

/// One per kind of child service (language server, debug adapter, test runner, ...).
pub struct Services<K, S> { /* keys, leases, grace timers, restart counts */ }
```

## Access check (in `ide-core`)

```rust
impl Access {
    /// Authorise at dispatch.
    pub fn authorize(&self, caller: &Caller, class: &AccessClass, scope: &Scope, paths: &[WorkspacePath])
        -> Result<Authorization, ContractError>;
    /// Re-check before a result is applied or returned.
    pub fn still_valid(&self, authorization: &Authorization) -> bool;
}
```

`Authorization` exists today for workspace permissions; it gains the caller and class.

## AI (in `ide-ai` and the core)

```rust
pub struct ModelProviderDescriptor {
    pub id: QualifiedId,
    pub wire: String,
    pub capabilities: ModelCapabilities,
    pub origin: Origin,
}

pub struct AgentDescriptor {
    pub id: QualifiedId,
    pub title: String,
    pub driver: AgentDriver,
    pub origin: Origin,
}

pub enum AgentDriver {
    /// Sorite's own loop over a model provider.
    BuiltIn,
    /// An external agent reached through an interoperability adapter.
    External { adapter: QualifiedId },
}

pub struct WorkflowDescriptor {
    pub id: QualifiedId,
    pub title: String,
    pub when: Vec<Condition>,
    /// Context sources to gather, with budget shares.
    pub context: Vec<ContextRecipe>,
    pub instruction: String,
    pub answer: AnswerKind,
    /// Tools the run may use.
    pub tools: Vec<QualifiedId>,
    pub origin: Origin,
}
```

`AiProvider`, `AgentLimits`, `Grant` and `ContextBudget` exist today and keep their roles.
