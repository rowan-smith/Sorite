---
title: Crate architecture (proposed)
sidebar_label: Crates
---

# Crate architecture

:::info[Status]

**Existing** at the PF-016 checkpoint (2026-12-11): `ide-contracts` (PF-002, [ADR 0050](../../adr/0050-platform-contracts-crate.md)), the ecosystem split of [ADR 0042](../../adr/0042-ecosystem-language-crates.md) (`ide-language-api` and six `ide-lang-*` crates, 013D and 014 to 017) and subsystem ownership inside `ide-core` ([ADR 0054](../../adr/0054-subsystem-ownership.md), PF-006; the remaining subsystems move when next changed, P4-040). All three ADRs are accepted. Extracting `ide-lsp`, `ide-syntax` and `ide-structured` stays **Deferred** until a consumer needs them.

:::

The proposal adds one small crate (`ide-contracts`), applies the ecosystem split already planned in ADR 0042, and fixes ownership inside `ide-core` without splitting it. Nothing is removed. The frontend crates of ADR 0044 (accepted in direction on 2026-12-10) are shown where they attach; they belong to the native frontend queue, not to this plan.

## Current structure

```mermaid
flowchart TD
  web[sorite-desktop-web + sorite-session-host] --> core[ide-core]
  egui[sorite-desktop] --> core
  perf[sorite-perf] --> core
  core --> lang[ide-languages]
  core --> schemas[ide-schemas] --> lang
  core --> vcs[ide-vcs]
  core --> debug[ide-debug]
  core --> term[ide-terminal]
  core --> ext[ide-extensions]
  core --> ai[ide-ai]
  core --> text[ide-text]
  lang --> text
  lang --> proc[ide-process]
  vcs --> proc
  debug --> proc
  term --> proc
  tc[ide-toolchains] --> proc
```

`ide-toolchains` exists since 013A and is not yet used by the core (013D connects it). `ide-contracts` exists since PF-002 (not shown): `ide-vcs`, `ide-ai`, `ide-languages` and `ide-extensions` depend on it, and it depends on nothing in the workspace.

## Proposed structure

```mermaid
flowchart TD
  subgraph L4[Frontends and adapters]
    web[sorite-desktop-web<br/>default until the switch]
    sh[sorite-session-host]
    egui[apps/desktop: native app]
    wb[ide-workbench + ide-editor-view<br/>native frontend queue]
  end
  subgraph L3[Composition]
    core[ide-core]
  end
  subgraph L2[Language composition and ecosystems]
    lang[ide-languages]
    rust[ide-lang-rust]
    net[ide-lang-dotnet]
    py[ide-lang-python]
    more[ide-lang-java, -javascript, -cpp]
    schemas[ide-schemas]
  end
  subgraph L1[Domain leaves]
    lapi[ide-language-api]
    tc[ide-toolchains]
    vcs[ide-vcs]
    debug[ide-debug]
    term[ide-terminal]
    ext[ide-extensions]
    ai[ide-ai]
  end
  subgraph L0[Foundations]
    con[ide-contracts]
    text[ide-text]
    proc[ide-process]
  end
  web --> sh --> core
  egui --> wb --> core
  wb --> con
  core --> lang & schemas & vcs & debug & term & ext & ai & tc
  lang --> rust & net & py & more
  rust & net & py & more --> lapi & tc
  lang --> lapi
  schemas --> lang
  lapi --> con & text
  tc & vcs & debug & term --> proc
  vcs & debug & ext & ai & tc --> con
  proc --> con
```

Arrows point down only. A crate may depend on its own layer only where an arrow is shown.

## Every change, with its reason

| Change | Kind | Reason | When |
|---|---|---|---|
| `ide-contracts` | **Addition** | One home for types that four leaves currently duplicate (cancellation exists four times; ids three; see audit A-5). Needed on the wire by any isolated extension and by a remote host. | PF-002 |
| `ide-language-api` | **Extraction** from `ide-languages` | ADR 0042: the provider contract becomes a crate boundary. Amended: cancellation, ids and the capability header come from `ide-contracts` instead of living in a language-named crate. | 013D |
| `ide-lang-rust`, `ide-lang-dotnet`, `ide-lang-python` | **Extraction** from `ide-languages::provider` | ADR 0042: one crate per ecosystem, statically linked. Amended: named server constructors (`ServerConfig::rust_analyzer` and others) move here. | 013D |
| `ide-lang-java`, `ide-lang-javascript`, `ide-lang-cpp` | **Addition** | ADR 0042: new ecosystems are written in their own crates. `ide-lang-java` (014) and `ide-lang-javascript` (015) exist. | 014 to 016 |
| `ide-toolchains` | **Existing** since 013A | Becomes a dependency of the core and of the ecosystem crates. | 013D |
| `ide-languages` | **Narrowed** | Keeps the registry, bundled composition (one Cargo feature per ecosystem), the LSP client, syntax and structured documents. | 013D |
| `ide-lsp`, `ide-syntax`, `ide-structured` | **Deferred extraction** | Only when a consumer needs the part without the rest, as ADR 0042 says. `ide-schemas` needing `structured` is the first candidate; 013D measures and decides. | Open |
| `ide-process` gains a dependency on `ide-contracts` | **Dependency change** | For the shared cancellation token, deadline and `ExecutionTarget`. Its ecosystem environment prefixes are removed (audit A-4, S-9). | PF-002, PF-011 |
| `ide-vcs`, `ide-debug`, `ide-ai`, `ide-extensions`, `ide-toolchains` gain `ide-contracts` | **Dependency change** | Each drops its private cancellation, id validation or version type. `ide-extensions::contracts` keeps the contract table; shared types move down. | PF-002 |
| `ide-core` stops exposing `lsp_types` in its public types | **Dependency change** (visibility) | The proposal model becomes plain data in `ide-contracts`; LSP conversion stays at the LSP edge (audit D-6). | PF-008 |
| `ide-workbench`, `ide-editor-view`, a preview host | **Addition by the native frontend queue** (ADR 0044) | A toolkit-independent workbench model and editor view over the core. They consume the registries, invalidations and contract types defined here; the core never depends on them. | NF-001 onward |
| Application and tool packages renamed (`sorite-desktop`, `sorite-perf`) | **Rename** (done) | One product namespace before ids become public (audit A-6). Contribution and tool ids moved in PF-013; packages, executables and every other project-owned name in the 2026-12-17 hard rename. | PF-013 (ids); hard rename (rest) |
| Fake servers (`ide-fake-lsp`, `ide-fake-dap`, `ide-fake-proc`) | **Unchanged** | They stay beside the code they test (ADR 0042). | |
| No crate is removed | | | |

### Crates that are deliberately not created

| Not created | Why |
|---|---|
| A crate per core subsystem (`ide-tasks`, `ide-search`, `ide-history` and so on) | They share documents, trust, the background pool and the waker. Ownership is fixed inside the core first ([below](#core-subsystem-ownership)). A subsystem becomes a crate only when a dependency reason appears, as `ide-vcs` and `ide-toolchains` did. |
| `ide-test`, `ide-packages`, `ide-artifacts`, `ide-profiler` | [ADR 0033](../../adr/0033-capability-and-command-contracts.md): created by the package that first needs them (026, 028, 021, 031). |
| An extension host or SDK crate | Not by this plan. ADR 0116 chose the execution model later. The program is `apps/extension-host`, with its own lockfile; the messages and the author's side are `ide-extension-channel`, which names no runtime; `ide-extension-worker` starts, limits and ends the program. No product build contains them (EM-016B). |
| A remote agent crate | Not by this plan. The WSL experiment (P4-039A) has a program, `apps/workspace-host`, and a crate for the connection, `ide-remote`; no product build contains them. |
| A workbench model crate | `ide-workbench` is created by the native frontend queue (ADR 0044), not by this plan. |

## `ide-contracts` or `ide-api`?

Three placements were weighed.

| Option | For | Against |
|---|---|---|
| Grow `ide-extensions::contracts` | No new crate | Every leaf would depend on manifest parsing, `toml`, `semver` and `regex` to get a cancellation token. Wrong direction: extension loading is a consumer of contracts, not their owner. |
| Broaden `ide-language-api` | Already planned | Version control, AI, debugging and extensions would depend on a language crate for non-language types. |
| A new leaf, **`ide-contracts`** (recommended) | Dependency-free except `serde` and `thiserror`; each leaf takes only shared primitives | One more manifest |

The name `ide-contracts` is preferred to `ide-api`. "API" suggests the surface an extension author programs against, which will be a generated, versioned description for whichever runtime is chosen. This crate is the internal vocabulary that description is generated from.

**Contents (types and validation only):** qualified ids and contract ids; contract version and range; capability header; `CancelToken` and `Deadline`; `Caller`; `AccessClass` and `Sensitivity`; `Scope` (root and epoch); `Invalidation`; the plain-data `Proposal`; `ContractError`; `ExecutionTarget`; `Budget`. Shapes are in [interface definitions](./interfaces.md).

**Size guard:** no registries with behaviour, no I/O, no threads, no dependency on another Sorite crate. A test over `cargo metadata` enforces it. If logic appears here, it belongs somewhere else.

### Rules for `ide-contracts` (owner clarification, accepted with ADR 0050)

- It stays a minimal leaf: types and pure functions, no workspace dependency, no behaviour, and a type is added only when two crates need it.
- Two modules keep two kinds of type apart. `wire` holds serialisable contract data (ids, versions, `ResourceId`, `Invalidation`, `Proposal`, `ContractError`, `TimeBudget`). `runtime` holds process-local objects that are never serialised (`CancelToken`, a monotonic `Deadline`, the call context). Nothing in `wire` contains a `runtime` type; a host converts at each process boundary.
- Being in this crate does not make a type a public extension contract. Public contracts are those listed in the contract table, versioned and covered by the digest, and only once an SDK is approved.

## Permitted dependencies

| Crate | May depend on (Sorite crates) | Must never depend on |
|---|---|---|
| `ide-contracts` | none | anything |
| `ide-text` | none | anything |
| `ide-process` | `ide-contracts` | any language, protocol or UI |
| `ide-extensions` | `ide-contracts` | `ide-core`, languages, a runtime |
| `ide-ai` | `ide-contracts` | `ide-core`, files, processes |
| `ide-vcs`, `ide-debug`, `ide-terminal`, `ide-toolchains` | `ide-contracts`, `ide-process` | each other, languages, `ide-core` |
| `ide-language-api` | `ide-contracts`, `ide-text` | `ide-languages`, `ide-core`, an LSP or Tree-sitter implementation |
| `ide-lang-*` | `ide-language-api`, `ide-toolchains`, `ide-process`, `ide-contracts` | another `ide-lang-*`, `ide-languages`, `ide-core`, a frontend |
| `ide-languages` | `ide-language-api`, `ide-lang-*` (by feature), `ide-text`, `ide-process`, `ide-contracts` | `ide-core`, a frontend |
| `ide-schemas` | `ide-languages` (or `ide-structured` if extracted), `ide-contracts` | `ide-core` |
| `ide-core` | all of the above | egui, Tauri, Wry, a WebView, `tokio` |
| `sorite-session-host` | `ide-core`, `ide-contracts`, leaf crates for wire types | Tauri, a WebView |
| `ide-workbench`, `ide-editor-view` (native frontend queue) | `ide-core`, `ide-contracts`, `ide-text` | a GUI toolkit in the model; being depended on by `ide-core` |
| Frontends | `ide-core`, `ide-workbench`, session host | implementing editing, file or language logic |

The metadata test planned in ADR 0042 is extended to this whole table.

## Core subsystem ownership

### The problem

`pub struct Ide` has about 70 fields and roughly 390 public methods in 27 `impl` blocks. Feature files are child modules of `session.rs` through `#[path]`, so each can touch every field. There is nothing to confine a contribution to (audit A-2).

### The rule (proposed ADR 0054)

`Ide` is a **composition root**. It holds subsystems; it does not hold their state.

```mermaid
flowchart LR
  subgraph Ide
    platform[Platform: registries, events, access]
    kernel[Kernel: documents, roots, trust, settings, background, clock]
    s1[Languages and semantics]
    s2[Tasks]
    s3[Debugging and prediction]
    s4[Version control]
    s5[Search and symbols]
    s6[History and resources]
    s7[Terminals]
    s8[Toolchains]
    s9[AI]
    s10[Extensions]
  end
  s1 & s2 & s3 & s4 & s5 & s6 & s7 & s8 & s9 & s10 -- narrow context --> kernel
  s1 & s2 & s3 & s4 & s5 & s6 & s7 & s8 & s9 & s10 -- register, mark --> platform
```

- **Kernel.** The state everything needs: open documents, workspace roots, the trust store and epochs, settings, the background pools, the waker and the clock. Small and stable.
- **Platform.** The registries, the invalidation set and the access check.
- **Subsystems.** One struct each. It owns its fields privately, exposes typed methods, and receives a context that borrows only kernel parts and the event sink. It cannot reach another subsystem's fields. Where two subsystems must cooperate (debugging needs tasks to build), the composition root passes one a narrow trait or a value from the other.

| Subsystem | Owns | Today |
|---|---|---|
| Documents (kernel) | Open documents, revisions, replicas, change feeds, recovery | `documents`, `replica.rs`, `recovery.rs` fields on `Ide` |
| Workspace (kernel) | Roots, trust, exclusions, watcher | `roots`, `trust`, `exclusions`, `watch` |
| Languages | Language registry, providers, projects, LSP services, syntax, structured documents, schemas, semantics, inspections, templates | about 20 fields |
| Tasks | Task state and runs | `tasks::TaskState` |
| Debugging | Debug sessions, prediction | `debug::DebugState`, `prediction::PredictionState` |
| Version control | Repositories, status, diffs, history, operations, merge | `vcs::VcsState` |
| Search | Find in files, quick open, symbols | `search`, `symbols` |
| History and resources | Local history, resource transactions, the journal | `history`, `resources`, `journal` |
| Terminals | Terminal sessions | `terminals` |
| Toolchains | Selections, discovery snapshots | `selections`; `ide-toolchains` from 013D |
| AI | Service, sessions, agent runs, scans | held by each frontend today (`AiSession`); moves into the core |
| Extensions | Registry of records, activation state, contributions | `extensions`, `settings_contributions`, `capability_states` |
| Presentation | Themes, decorators, layout, view and status registries | `themes`, `theme`, `decorators` |

Several state holders already exist (`VcsState`, `TaskState`, `DebugState`). The step is moving their behaviour off `impl Ide` and narrowing what they can borrow.

### A small lifecycle trait

A common trait is justified for the few things the root must do to every subsystem, and currently does by hand:

- `poll`: take finished background results and mark invalidations;
- `permission_changed`: stop work in a root whose trust or sharing changed;
- `roots_changed`: drop state for a removed root;
- `shutdown`: stop workers and child processes.

Forgetting one of these calls for a new subsystem is a security or leak bug, so the root iterates. Everything else stays as typed methods on the concrete struct. This is not a generic service interface: nothing looks a subsystem up by name.

### As built (PF-006)

- `ide_core::subsystem` holds `Cx` and the `Subsystem` trait. `Cx` borrows only the access check (open folders, trust table, confirmations and audit), the invalidation set, the exclusion service, the waker and the turn's clock. `Ide::parts()` splits the session into a `Cx` beside the subsystems; `Ide` iterates them for each lifecycle step.
- The trait is the accepted ADR 0054 shape: `poll`, `permission_changed`, `roots_changed`, `shutdown`. `permission_changed` takes no root: the trust store does not say which folder changed, so a subsystem re-checks all its work through `cx.access`.
- Migrated: **terminals** (all behaviour), **tasks** (poll, cancellation, revocation, folder removal, workspace close, shutdown; starting queued runs stays with the root because a provider run may need project discovery), **version control** (discovery, status scheduling, back-off, focus folding, folder changes, shutdown; diff, history, operation and merge results stay in `Ide::vcs_tick` because they read documents). Public `Ide` methods are unchanged forwards.
- `ide_core::pool`: three bounded lanes for version control, `vcs-status` (2 workers, 32 queued), `vcs-read` (2, 64) and `vcs-write` (2, 16). Workers start on first use; a full lane refuses at once and the caller keeps the work dirty for the next refresh; a status flood never delays a read or a write the person asked for.
- Git is looked for the first time version control needs it (`GitProvider::lazy`), not at session creation.
- `Ide` has 69 fields (73 at the PF-001 baseline). Supporting-file state is one `SupportingState` field. `tests/subsystems.rs` fails when a field is added outside `tests/fixtures/ide-fields.txt`, or when a subsystem module reaches another.

### What is not a subsystem (P4-040) {#not-subsystems}

P4-040 moved the last parts that own background work and state of their own: debugging, prediction, text search, symbol search, tool discovery and tool installs. That makes 34 which are always there, and agent sessions and conversations, which are created on first use. Types that several of them name are values in neutral modules: `shared_ids`, `task_requests`, `debug_requests`, `search_job`, `launch_record`. The list of exceptions in `tests/subsystems.rs` is empty.

These stay with the root:

| Field | Reason |
|---|---|
| `services`, `semantic` | The language servers are owned by `ide-languages`, one per folder and language. Their answers are read together with documents and are dropped together (`reset_semantics`) whenever a server or a folder goes |
| `watch`, `documents`, `roots`, `trust`, `settings`, `background` | Kernel: every subsystem is given a view of them |
| `history`, `recovery`, `resources` | Records and files on disk, written through the shared pool. No worker or process of their own |
| `extension_packages`, `extension_suggestions`, `guidance`, `supporting` | They read what the root composes (projects, extensions, open documents). Leaving a folder drops their results and their workers' answers |
| One lookup at a time (related files, hierarchy, impact, structural search, unused code, architecture) | Their state is part of `semantic`. When a folder goes the root replaces all of it, so a late answer has nowhere to go; the worker itself reads on to its own limit. Those that wait longer also compare the permission epoch they were asked in |

### Migration without a big bang

1. New subsystems (from 014 onward) are written this way.
2. Existing ones move when a package next changes them, one at a time, with behaviour unchanged and their tests as the safety net.
3. `impl Ide` methods remain as thin forwards while frontends migrate, then are deprecated in groups.
4. No new `#[path]` child modules of `session.rs`.

## State ownership, concurrency and lifecycle

| Rule | Status |
|---|---|
| All mutable session state lives on one owner thread | Existing |
| Background work uses bounded pools; one-shot named threads are replaced by pool jobs (audit A-8) | Existing for version control (PF-006); other subsystems when they migrate |
| Results return as tagged jobs checked against revision, epoch and generation before they apply | Existing ([ADR 0014](../../adr/0014-revision-safe-async-core.md)) |
| Subsystems start their workers on first use, not at session construction | Existing for version control and the Git lookup (PF-006); the kernel's file-work pool still starts with the session |
| Bulk reads for background callers use immutable snapshots handed out by the owner thread | Proposed, PF-009 |
| Child processes are owned trees with deadlines and whole-tree kill | Existing ([ADR 0012](../../adr/0012-process-supervision.md)) |
| Supervised services share one lifecycle policy: on demand, leased, idle grace, capped, backoff | Existing for language servers; generalised in PF-011 |
| No async runtime in the core | Existing; kept |

## Frontend and session host boundary

- The core exposes commands, queries, proposals and invalidations. It never renders.
- `sorite-session-host` is an adapter: it validates untrusted input, converts to wire types and forwards events. It stops deriving state: since PF-004 the core's invalidations replace its fingerprint reporters for every area the core marks; the remainder is listed in the Phase 3A ledger.
- AI orchestration moves from the frontends into the core session (PF-015), so each frontend only renders it.
- View, status and command metadata come from the core's presentation registry. **The core says what exists** (descriptors, availability, origin); **the workbench model says where it is** (docks, tabs, focus, layout), as ADR 0044 defines for `ide-workbench`. The WebView page keeps working from the same registry until the default switch.
- After the 013E parity freeze the WebView workbench and its session host receive fixes only. Phase 3A changes to them are limited to keeping them building and behaving identically when a core interface changes.
- The bridge contract digest and generated types stay (Existing, ADR 0033).
