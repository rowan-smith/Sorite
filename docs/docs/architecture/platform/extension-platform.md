---
title: Extension platform
sidebar_label: Extension platform
---

# Extension platform

:::info[Status]

Accepted in [ADR 0055](../../adr/0055-extension-platform.md). Manifest format 4 (host API range, `requires` and `conflicts`, permissions with reasons, per-workspace grants with native consent, activation events, limits), the typed lifecycle and install identity are **Existing** since PF-013, and Tier 1 declared language servers and debug adapters since PF-014 ([extensions](../extensions.md)); formats 1 to 3 still load. Views declared in manifests are **Proposed** (P4 packages). The executable runtime is **Open**: requirements and candidates are below, and no runtime is selected.

:::

An extension is a package of contributions to Sorite's typed registries. What it may contribute, and how much of the system it can reach, depends on its **tier**. Built-in features use the same registries with native handlers, so they pay nothing for the extension model.

## Tiers

```mermaid
flowchart LR
  T0[Tier 0: declarative data] --> R[Core registries]
  T1[Tier 1: declared adapters<br/>user-installed tools over standard protocols] --> R
  T2[Tier 2: executable logic<br/>runtime not selected] --> R
  T3[Tier 3: isolated custom views] -. messages to its own extension only .-> T2
  B[Built in: native handlers] --> R
```

| Tier | Contains | Runs code? | Status |
|---|---|---|---|
| Built in | First-party features registering native handlers | In process, trusted | Proposed (the registries) |
| 0. Declarative | Data the host interprets: themes, icons, keymaps, snippets, language and file mappings, grammar references, decoration rules, commands with fixed actions, settings schemas, menus, declarative views, workflows, toolchain probes, schema associations | No | Existing in part (formats 1 to 3) |
| 1. Declared adapters | Descriptions of how to start a tool the user already has, speaking a protocol Sorite already implements: language servers, debug adapters, later test and formatter protocols | A user-installed program, supervised, only in a trusted workspace | Existing for language servers and debug adapters (PF-014) |
| 2. Executable | Extension logic behind the contracts: providers, capability handlers, command handlers, view models | Yes, in a runtime | Open |
| 3. Custom views | An extension's own interface in an isolated surface | Yes, isolated from the workbench | Proposed as a boundary; built after Tier 2 |

Tiers 0 and 1 need no new runtime and cover a large part of the ecosystem: most language, debugger and theme extensions.

## What each contribution needs

| Contribution | Registry | Lowest tier | Notes |
|---|---|---|---|
| Language: file mapping, comments, brackets, snippets | Providers (language) | 0 | Existing in part |
| Language: grammar | Providers (language) | 0 with a bundled grammar; third-party grammars are Open | The safe form evaluated in PF-003 is a Tree-sitter grammar compiled to WebAssembly with limits ([grammars](../../roadmap/extension-runtime-evaluation.md#third-party-grammars-r-28)) |
| Language: semantics through a language server | Providers (language, semantic role) | 1 | The LSP client is generic (Existing) |
| Language: deep semantics without a server | Providers (language, semantic) | 2 | |
| Debugger through a debug adapter | Providers (debug) | 1 | The DAP client is generic (Existing) |
| Debug visualisers | Providers (debug visualiser) | 0 for declarative formatters, 2 for logic | Contract arrives with P4-026 |
| Test frameworks and runners | Providers (testing) | 0 for output parsers, 1 or 2 for discovery | Contract arrives with Phase 3 026 |
| Build systems and toolchains | Providers (toolchain, tasks) | 0: probes are data since 013A (Existing), tasks are argv templates | |
| Database providers | Providers (database) | 2 | Gated on the owner's decision (P4-028) |
| Project types and templates | Providers (templates) | 0 | Contract arrives with Phase 3 035 |
| Tool windows and panes | Presentation (views) | 0 declarative, 2 with logic, 3 custom | |
| Status bar items | Presentation | 0 | |
| Editor decorations | Presentation and Providers | 0 pattern rules (Existing), 2 computed per visible range | Never on the paint path |
| Themes, icons, typography, workbench appearance | Presentation | 0 | Safety-critical chrome (trust and conflict banners, permission prompts) is not themeable |
| Commands, menus, keybindings | Commands | 0 metadata and fixed actions (Existing), 2 handlers | |
| Settings and configuration | Presentation (settings sections) | 0 | Richer schema: enumerations, arrays, objects, per-language scope |
| AI providers | Providers (model) | 0 for a known wire format with a new endpoint, 2 for a new format | |
| AI tools, context, workflows, agents | Capabilities, workflows | 0 workflows, 2 tools and context, adapter for external agents | See [AI platform](./ai-platform.md) |
| External service integrations | Providers (integration), Commands | 2 | Network permission per host |

:::info Presentation registry (PF-010)
Views, activities, status items and settings sections now register in the core ([shapes](./interfaces.md#presentation-in-ide-core)). A declarative view names a registered query for its data; the core bounds and attributes every page, and frontends draw it as text. Since P4-035, manifests of format 6 add [views, tabs and status items](../extensions.md#surfaces) with text, a tree, a table or a query's answer; Markdown and forms are still open. Isolated views stay refused until an enforceable boundary exists.
:::

## Manifest (format 4)

Format 4 adds what any model beyond pure data needs. Formats 1 to 3 keep loading, upgraded in memory to format 4 with no permissions and start-up activation. Unknown fields stay errors.

:::note[What PF-013 implemented]
Everything in the example below except the `onContract`, `onDebug` and `onTask` events, which need an executable runtime. The [extensions reference](../extensions.md#manifest-reference) is the authoritative field list. The lifecycle below is the target; today an extension moves through Installed, Resolved, Inactive, Activating, Active, Deactivating, Failed and Disabled, and the idle and crash states arrive with a runtime.
:::

```toml
manifest_version = 4
id = "example.go"
name = "Go"
version = "1.2.0"
publisher = "example"

[host]
api = "^1"                       # host API range, separate from the manifest format
runs_on = "workspace"            # "ui" or "workspace": where logic runs with a remote workspace

requires = [{ id = "example.common", version = "^2" }]
conflicts = ["other.go"]

# What the extension needs. Shown before enabling; nothing else is reachable.
permissions = [
  "workspace.read",
  "process.launch:gopls",
  "process.launch:dlv",
]

# When it wakes. Declarative contributions never need this.
activation = ["onLanguage:go", "onCommand:example.go/test-package"]

[limits]                         # requested; the host applies its own maximum
memory_mib = 256
call_timeout_ms = 5000

[[contributes.capabilities]]
contract = "sorite.language.semantic"
versions = ">=3, <5"
provider = "example.go/gopls"

[[contributes.adapters]]         # Tier 1
id = "gopls"
kind = "language-server"
languages = ["go"]
tool = "gopls"                   # resolved by the toolchain service, never a path in the package
args = ["serve"]

[[contributes.views]]            # format 6
id = "tools"
title = "Go Tools"
dock = "left"
content = { query = "sorite.toolchain_snapshot" }   # drawn by host components
```

### Code of an extension (experimental) {#code}

Format 7 names it in a `[code]` table, with its SHA-256. It is built and tested, and **no product build runs any** (EM-016B, EM-017). An extension that has code is *Incompatible* as a whole wherever none can run: half of it would mislead.

| Moment | What happens |
|---|---|
| Installing | The review says that it has code of its own. An extension built into Sorite cannot have any this way |
| Turning it on | Nothing starts |
| First call, for example by a command with `action = { call = "count" }` | The file is compared with its SHA-256, and its process starts. It ends when unused for 30 seconds |
| The command's input | The active file's path and line, where the extension may know the folder's structure and the file may be shared. Never the text |
| The answer | In the Output view, below a line that says whose words they are. A path is shown only if it is one of the folder; nothing opens it |
| A failure | In the extension's history, in Sorite's words. After too many it stays off until the person turns it off and on |
| Turning it off, removing it, or changing a permission | Its calls and questions are dropped and its process ends. After turning it off, the manager says *stopping* until the process is gone |

The [Resources window](../resource-monitor.md) and the details page list the process as the extension's own, with memory and processor time. A `[limits]` table can lower what it gets, never raise it.

Rejected: a `[runtime]` table naming an entry point. Because unknown or unsupported fields fail loudly (Existing rule), a manifest written for a later runtime cannot load with weaker semantics.

### Identity

- An extension id is `publisher.name`. One validator, in `ide-contracts`.
- Built-in ids moved to `sorite.*` (PF-013). The alias table for the working name's ids was removed by the 2026-12-17 hard rename ([Names and identifiers](../../development/naming.md)).
- Ids become security principals once permissions attach to them, so a publisher is verified before any distribution channel exists ([security model](./security-model.md#extension-identity-and-package-integrity)).

## Lifecycle

```mermaid
stateDiagram-v2
  [*] --> Discovered
  Discovered --> Invalid: manifest fails
  Discovered --> Incompatible: host API or contract range
  Discovered --> Disabled: user or profile
  Discovered --> NeedsConsent: permissions not granted
  NeedsConsent --> Registered: user grants
  Discovered --> Waiting: requires not active
  Waiting --> Registered
  Discovered --> Registered: data contributions listed
  Registered --> Activating: activation event
  Activating --> Active
  Activating --> Failed: start error or timeout
  Active --> Idle: no calls, no views shown
  Idle --> Active: next event
  Idle --> Registered: idle grace elapsed, resources released
  Active --> Crashed: fault or budget breach
  Crashed --> Activating: backoff, within restart limit
  Crashed --> Failed: restarts used up
  Registered --> Disabled: user, revocation
  Active --> Disabled: user, revocation, permission change
```

| Step | Rule |
|---|---|
| Discovery | Bundled data, then the user's extension folder. Never the opened workspace (Existing). A workspace may recommend extensions; that is a suggestion shown to the user. |
| Registration | Descriptors enter the registries: commands, views, settings, bindings. Cost is a manifest parse and table inserts. No extension code runs. |
| Activation | On a declared event: `onLanguage`, `onCommand`, `onView`, `onContract`, `onDebug`, `onTask`, `onWorkspaceContains` (a bounded check of names, not a scan), `onProject:<kind>` and `onServiceKind:<id>` (EM-007; the existing Tier 0 set is `onStartup`, `onLanguage`, `onCommand`, `onView`, `onWorkspaceContains`, `onProject`, `onServiceKind`). `onStartup` is refused for Tier 2; bundled language extensions no longer use it. |
| Deactivation | When idle past the grace period, disabled, a permission is revoked, the workspace loses trust, a budget is breached or it crashes. In-flight calls are cancelled; its registry entries stay listed unless it is disabled. |
| Dependency resolution | `requires` with version ranges; cycles are refused; activation follows dependency order; `conflicts` blocks enabling both. |
| Compatibility | Host API range and per-contract ranges are checked at registration. A mismatch is Incompatible with the reason; other extensions still load (Existing behaviour). |
| Crash recovery | A crash or hang affects only that extension. Calls fail with a typed error, the user is told once, and restart follows the supervised-service policy (backoff, restart limit). Core state is safe because results are revision-checked and changes are proposals. |
| Uninstall and update | Explicit, native-confirmed actions (P4-035). An update that adds permissions needs consent again. |

## Permissions

Permissions are declared, shown before enabling, stored in the user's configuration (never in the workspace), and checked in the core at every call through the [access classification](./shared-contracts.md#5-caller-identity-and-access-classification).

| Permission | Allows | Class |
|---|---|---|
| `workspace.read` | Queries over files and documents through the anchored reader, inside the granted roots | Query (content) |
| `workspace.structure` | File names, project graph, symbols | Query (structure) |
| `workspace.propose` | Returning proposals | Proposal |
| `commands.run` | Invoking named commands | Command |
| `vcs.read`, `debug.read`, `terminal.read`, `tasks.read` | The matching sensitive queries | Query (history, debugger, runtime) |
| `process.launch:<tool>` | Starting that tool, resolved by the toolchain service | Privileged |
| `network:<host>` | Requests to that host through the single outbound client | Privileged |
| `ai.tools`, `ai.context`, `ai.workflows` | Contributing to the AI registries | (registration) |
| `ai.model` | Calling a model through the AI service, under the user's grants | Privileged |
| `ui.customView` | An isolated custom view | (registration) |
| `secrets:<name>` | One named secret from the OS store | Privileged |

Services are not in this table. What Sorite may do with a [service](./services.md#access) is allowed for each connection by the person, in four classes, and a manifest cannot ask for it. That permission replaces none of the ones above.

Two conditions must both hold for anything that executes or reads content: the **workspace** is trusted for it, and the **extension** holds the permission. Grants are bound to permission epochs, so revoking trust stops an extension the same way it stops a language server.

There is no permission for: reading outside workspace roots, writing files without review, arbitrary shell, changing trust or security settings, reading other extensions' data, or reaching the model provider's credentials.

### Installation identity and provenance

Direction approved with ADR 0055. Permissions attach to a **verified installation identity**, not to the `publisher.name` an extension declares for itself.

- The host assigns an `InstallId` at installation and records provenance: where the package came from, the digest of its content, and a verified signer when signing exists.
- Grants are stored against the `InstallId` and workspace. The declared `publisher.name` is a display and addressing name only.
- An update keeps grants only when the host can verify it continues the same installation (same source and, when available, same signer). Otherwise it is a new installation with no grants, even with an identical name.
- Two packages declaring the same name cannot both be active; the user resolves the clash, and neither inherits the other's grants.
- A local folder installation is identified by its location and digest: changing its content changes the digest, and any change to permissions, executables or launch configuration asks again.
- Signing, a registry and revocation are deferred by the owner. The identity record has room for a signer and a revocation check without a format change.

## Resource limits

- Per call: input bytes, output bytes, items, deadline (from the registry entry's budget).
- Per extension: concurrent calls, calls per interval, memory where the execution model can enforce it, restarts.
- Global: a cap on active extension hosts or instances, with the longest-idle eligible one stopped first (the language-service policy).
- A breach is reported to the user with the extension named, and counted in the diagnostics view.

## Declarative UI, with a path to custom interfaces

1. **Declarative views (Tier 0 and up).** An extension declares a view and its kind: tree, table, list, form, text or Markdown. Host components render it. Data comes from a capability query and refreshes on an invalidation. Actions are commands. This works in the native workbench and the WebView page without change, and extension data never reaches a frontend as markup.
2. **Composed views.** Sections, toolbars, filters, badges and progress built from the same components. Added as real extensions need them.
3. **Isolated custom views (Tier 3).** For interfaces the components cannot express. The extension's content runs in its own isolated surface (a separate WebView or process, never the workbench page), with a message channel only to its own extension logic and a strict content policy. It cannot call the session host. It needs `ui.customView`, shows attribution, and exists only while visible.

Tier 3 is specified as a boundary now so that nothing built earlier closes it off. Untrusted extension content needs an **enforceable** boundary on every platform, and a WebView control alone is not one: the four kinds of surface and the rules are in the [security model](./security-model.md#custom-content-and-preview-surfaces). With ADR 0044 accepted in direction, the surface is the isolated preview host of the native frontend queue (NF-021, with extension panels in NF-022). Extension-contributed Tier 3 views are enabled only after the runtime decision and the security review.

### Tier 1 declared adapters (approved)

A manifest may declare a user-installed language server or debug adapter. The rules, fixed by the owner:

1. The executable is resolved **only through the trusted toolchain service**. A manifest gives a tool name, never a path; nothing shipped in the package or found in the workspace is run.
2. Arguments are a **structured list**. There is no shell, no command string and no interpolation beyond a fixed documented set of variables.
3. Starting requires **explicit consent and workspace trust**. The prompt shows the resolved executable, its arguments, and that the program runs **with the user's full privileges and is not sandboxed**.
4. A **material change** to the resolved executable (path or content identity), the launch configuration or the requested permissions invalidates consent and requires reauthorisation.

Implemented by PF-014 as the owner fixed it; the fields are in the [extensions reference](../extensions.md#declared-adapters). An adapter registers a provider with `Origin::Extension` through the same registry and header as compiled-in providers, serves only languages its own extension contributes (so it never replaces a built-in provider), and runs under the same supervised-service policy, bounded transports and server-command allowlist as every language server. Its results are labelled third-party in the status bar and in diagnostics.

## Developer experience

| Piece | Purpose | Depends on the runtime? |
|---|---|---|
| **Contract descriptions** generated from `ide-contracts` and the provider contracts (machine-readable, versioned), as the TypeScript bridge types are generated today | The single source for SDKs and documentation | No |
| **`sorite-ext` command-line tool**: `new`, `validate`, `package`, `install --dev`, `test` | Authoring loop | `validate` and `package` no; `test` partly |
| **Manifest schema** for editor completion and validation (Sorite validates its own manifests with `ide-schemas`) | Authoring | No |
| **Development host**: run Sorite with one extension loaded from a folder, with verbose diagnostics and reload | Authoring | Reload for Tier 2 only |
| **Contract test kit**: a fake host that drives an extension through each contract it binds and checks the shape rules (time-outs, cancellation, stale results, limits), like the fake language server and debug adapter used today | Testing | Transport only |
| **Hostile-extension suite** in Sorite's own tests: hang, memory growth, forbidden access, malformed messages, crash | Host testing (P4-036) | Yes |
| **Extension diagnostics view**: state, permissions, contributions, calls, failures, time | Debugging (P4-035) | No |
| **Sample extensions**: the bundled language extensions are the reference for Tiers 0 and 1; one sample per contract for Tier 2 | Learning | Tier 2 samples yes |
| **Documentation** under `docs/docs/extensions/`: concepts, manifest reference, one page per contract, permissions, testing, publishing | Authoring guide (P4-035) | Language bindings only |

Language-specific SDKs are written after the runtime is chosen. Everything in the "No" rows can be built first and is useful for Tiers 0 and 1 immediately.

## Ecosystem objective

The platform should be able to host both open-source and proprietary third-party extensions, and an SDK that can be used separately from the application, where that is legally appropriate. This is a **design objective and not a licensing commitment**: it shapes the contracts (data-only, versioned, no linking against the core) so that the options stay open. The licensing questions it raises are listed in the [security model](./security-model.md#licensing-questions-for-the-owner-or-counsel) for later review.

## Distribution

| Stage | What | Status |
|---|---|---|
| Local folder | An extension is a folder in the user's extension directory | Existing |
| Local package | One archive with the manifest, content hashes and an optional signature; installed by an explicit native-confirmed action that lists contributions and permissions | Proposed (P4-035) |
| Integrity | Package hashes verified on install and on load; a changed file disables the extension | Proposed |
| Identity | Publisher keys, signatures and a trust list | Open; needs the owner's approval |
| Updates and revocation | Pinned versions, explicit updates, a local revocation list checked at load | Open; needs a source the owner approves |
| Registry or marketplace | Hosting, review, search | Not planned; needs separate approval ([remaining roadmap](../../roadmap/remaining-roadmap.md)) |

The package format carries a signature field from the start so that adding identity later does not change the format.

## Execution model candidates

WebAssembly components in a process of their own are the accepted direction for third-party code ([ADR 0116](../../adr/0116-executable-extension-runtime.md), 2026-12-26). No runtime is in the product. This section fixes what a runtime must satisfy and how candidates will be compared. The written evaluation is done ([PF-003](../../roadmap/extension-runtime-evaluation.md)); the [measured prototypes](../../roadmap/extension-runtime-prototypes.md) followed in P4-036.

### Requirements

| Id | Requirement |
|---|---|
| X-1 | The only way into the host is the registry surface, checked by the access classification. No core handles, no shared memory with core state. |
| X-2 | Nothing at idle: an inactive extension costs no process, thread or instance. Activation on demand, release when idle. |
| X-3 | No synchronous call from the typing or rendering path. Every call is asynchronous, cancellable and has a deadline. |
| X-4 | A hang, crash or memory growth is contained and the IDE stays responsive. |
| X-5 | Memory, time and concurrency limits can be enforced by the host. |
| X-6 | The real containment is stated to the user: fault isolation and security sandboxing are different claims. |
| X-7 | Runs on Linux x86_64, macOS arm64 and x64, Windows x64. |
| X-8 | Works when the workspace is remote: `runs_on` decides where logic runs. |
| X-9 | Compatible with `unsafe_code = "forbid"` for Sorite's own code (no new [unsafe exception](../../adr/0064-unsafe-rust-exception-policy.md)) and with dependency review. |
| X-10 | Licence of the runtime and of the SDK boundary is compatible with AGPL-3.0-or-later and the relicensing plan. This needs owner or legal review. |
| X-11 | Authors can debug and test extensions with ordinary tools. |
| X-12 | The contract descriptions can be generated for it. |

### Candidates

The written evaluation is in [extension runtime evaluation](../../roadmap/extension-runtime-evaluation.md) (PF-003, 2026-12-09). It checks third-party facts with their versions and dates, says what each candidate does not protect, and sets out the P4-036 measurement plan. Summary:

| Candidate | Security | Performance | Portability | Licensing | Finding |
|---|---|---|---|---|---|
| **Declarative only** (Tier 0, Existing) | No extension code; risk limited to host interpreters | Registration only | Everywhere | Data; SDK questions only | Kept; covers most theme and language mappings |
| **Declared protocol adapters** (Tier 1, approved) | Fault isolation by process; the tool has the user's privileges and is not sandboxed | One process per active adapter, as language servers | Wherever the user's tool runs | Nothing new in Sorite | Kept; covers most language and debugger extensions |
| **WebAssembly components with host calls** | Reach limited to imported host functions; the runtime itself is trusted code in Sorite's process unless hosted in a process | Per-instance memory, compile or cache time, copies for buffers; to be measured | One module everywhere; Wasmtime 51 is Tier 1 on x86_64 only, Tier 2 on macOS and Linux arm64 | Wasmtime is Apache-2.0 WITH LLVM-exception (review needed); Wasmer and wasmi are MIT or MIT/Apache | Prototype in P4-036 |
| **Supervised process with a versioned protocol** ([ADR 0005](../../adr/0005-extension-execution-model.md) direction) | Fault isolation by process; a sandbox only with an OS mechanism per platform | No idle cost if started on demand; runtime baseline per process; a round trip per call | Any language; the author ships or requires a runtime | Clearest separation technically; the legal effect is for counsel | Prototype in P4-036 |
| **Embedded restricted scripting** (Lua, Luau, Rhai) | Language-level restriction only; no fault isolation in the core process | Small; interpreter speed | Good | MIT or MIT/Apache | Not the general runtime; possible inside a process |
| **JavaScript runtime** (embedded or subprocess) | Embedded: no fault isolation and a large engine in process. Subprocess: as the process option; Node.js's permission model is a "seat belt", not a sandbox, by its own documentation | A substantial baseline per process or isolate; to be measured | Good as a subprocess | Engines are MIT or similar; embedded V8 is large | A language choice inside the process or WebAssembly options, not an architecture |
| **Script in the workbench page** | Weak: the page can call every bridge command | No extra process while a WebView frontend exists | Tied to a WebView frontend, which ADR 0044 removes from the default path | n/a | Not for extension logic; only the basis of isolated Tier 3 views |
| **Native dynamic libraries** | None | Best | Per platform, per compiler | n/a | Rejected (ADR 0005, ADR 0042) |

The candidates are not exclusive. A plausible end state combines Tier 1 adapters, one logic runtime, and isolated views. That is a possible outcome, not a decision.

### What the evaluation must measure

On physical hardware where available, with the existing drivers, for each candidate:

1. Whole-process-tree idle memory with zero, one and ten trivial extensions installed and inactive, then active.
2. Cold and warm activation time.
3. Round-trip latency for a small call and for a 64 KiB payload.
4. Typing latency while an extension subscribes to document changes and computes decorations for the visible range.
5. Containment and recovery for the hostile suite.
6. Binary size and start-up time with the runtime present and unused.

No number is stated here because none has been measured. The full plan, with sample counts, the hostile suite and the pass criteria the owner will be asked to set, is in the [evaluation](../../roadmap/extension-runtime-evaluation.md#measurement-plan-for-p4-036).
