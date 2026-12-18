# 02. Extension architecture

- Audit: Platform Architecture and Extensibility Audit, workstream B
- Pinned commit: `31db36cf45f9bdaf9911dc76a7c47f4102c9c910` (branch `claude/project-thread-yyz7ay`)
- Method: read-only inspection. No runtime was prototyped and no option below was measured; where a cost is quoted it is the repository's own figure and the source is named.

## Answer first

Sorite today has a careful **declarative manifest system** and a **closed world of compiled-in providers**. It does not yet have an extension architecture in the sense the owner describes: a third party cannot add a language, a tool window, a debugger, a test runner, an AI tool or an integration without changing Sorite's source.

That is a deliberate, documented position ([ADR 0005](../../docs/adr/0005-extension-execution-model.md), [ADR 0015](../../docs/adr/0015-language-provider-contracts.md), [ADR 0033](../../docs/adr/0033-capability-and-command-contracts.md)), and the foundations under it are good. The risk is sequencing: the roadmap adds about fifteen more capability contracts in Phase 3 and Phase 4 before the executable runtime is even evaluated (P4-036, priority P2, near the end of Phase 4). Every one of those contracts will be shaped by its only consumer, in-process Rust code with full access to `Ide`. Retrofitting them for an isolated extension later is the "generational refactoring arc" the owner wants to avoid.

The audit does not recommend choosing a runtime now. It recommends deciding the **shape rules** contracts must follow so that any of the candidate runtimes remains possible, and making first-party features register through the same registries a runtime would later feed.

## What exists

| Piece | Where | State |
|---|---|---|
| Manifest formats 1 to 3, strict validation, unknown fields rejected, size limits | `crates/ide-extensions/src/manifest.rs` | Implemented, well tested |
| Discovery from bundled data and `<config>/extensions`, never from the workspace | `crates/ide-extensions/src/lib.rs` (`discover`, `MAX_DISCOVERED = 256`) | Implemented |
| Lifecycle: invalid, incompatible, disabled, waiting on `requires`, active; enable and disable without restart | `ExtensionState`, `set_enabled`, [extensions.md](../../docs/architecture/extensions.md) | Implemented |
| Compatibility: semver `engine` against `EXTENSION_API_VERSION = 0.1.0` | `manifest.rs:30` | Implemented |
| Contract table: 30 ids with version, owner, consumers and status | `crates/ide-extensions/src/contracts.rs` (`CONTRACTS`) | Implemented as a table |
| Bindings from a manifest to a compiled-in provider | `CapabilityContribution`, `capability_bindings()` | Implemented for language roles |
| Compiled-in injection points | `IdeOptions::providers`, `vcs_providers`, `extra_extensions` (`crates/ide-core/src/session.rs:256-276`) | Implemented |
| Five bundled extensions using the public format | `extensions/*/extension.toml`, embedded by `BUNDLED_EXTENSIONS` (`session.rs:113-119`) | Implemented |
| Executable runtime | [ADR 0005](../../docs/adr/0005-extension-execution-model.md) proposes out-of-process JSON-RPC; backlog P2-1; roadmap P4-036 | Not started |

Declarative contributions available to a third party today: editor themes, file-to-language mappings onto a built-in grammar, regex decorations, commands with one of two built-in actions (`InsertText`, `SetEditorTheme`; `manifest.rs:329`), and typed settings (bool, integer, string).

## Findings

### B-1. Bundled features already use the public manifest format (strength)

`axiom.rust`, `axiom.csharp` and `axiom.python` are ordinary manifests that bind compiled-in providers. Disabling one stops its language services and unregisters its settings. This is the "first-party consumes the same contribution contract" idea, already working for one surface. It should be the template for every other surface.

### B-2. The contract table names contracts; it does not implement a mechanism (P0)

`ContractSpec` holds `id`, `version`, `title`, `owner: &'static str`, `consumers: &'static [&'static str]` and a status (`contracts.rs:24-37`). Owner and consumers are prose. Only two families have real Rust contracts behind the ids:

- `sorite.language.*`: the `LanguageProvider` trait and `ProviderRegistry` (`crates/ide-languages/src/provider/mod.rs:351`, `:476`);
- `sorite.vcs.*`: the `VcsProvider` trait and registry (`crates/ide-vcs/src/provider.rs:58`).

Everything else that is marked Implemented (`sorite.semantic.advanced`, `.inspections`, `.refactor`, `sorite.theme`, `sorite.decorations`, `sorite.commands`) is a set of methods on `Ide` with no provider trait and no registration. A binding to those contracts has nothing to bind to.

This is the central gap. The table gives the appearance of a platform (ids, versions, Unsupported states) while new features continue to be wired by direct calls. It is a P0 because each of the planned contracts (`sorite.testing`, `.packages`, `.profiler`, `.docs`, `.artifacts`, `.execution.suggestions`, `.project.templates`, `.ai.tools`, `.ai.context`) will be built in the next two phases, and the cheapest time to give them a registration mechanism is before they exist.

### B-3. Extension surface coverage

Legend: **Open** means a third party can contribute without changing Sorite. **Seam** means a trait or registry exists but only compiled-in code can use it. **Closed** means hard-wired.

| Surface | State | Evidence |
|---|---|---|
| Languages: file mapping, highlighting | Open, limited to built-in grammars | `LanguageContribution.grammar`; `GrammarId` is a closed enum (`ide-languages/src/syntax.rs`) |
| Languages: completion, diagnostics, refactoring, semantics | Seam | Only through a compiled-in provider that returns an LSP `ServerConfig`. The LSP client is generic, but a manifest "cannot name a program" ([extensions.md](../../docs/architecture/extensions.md)). User settings cannot name a server either (`LanguageSettings` holds only indentation and format-on-save, `ide-core/src/config.rs:672`); the only override is the egui command line (`apps/desktop/src/app.rs:221`). |
| UI: panes and tool windows | Closed | Views are a constant array in the page (`apps/desktop-web/src/workbench/dock.ts`, `VIEWS`), rendered by a 2,827-line `App.tsx`. [ADR 0040](../../docs/adr/0040-docked-views-and-workspace-layout.md) persists layout by view id but defines no contribution contract. |
| UI: status bar items | Closed | No registry in the core or session host. |
| UI: editor decorations | Open for regex patterns; Seam for code | `DecorationProvider` trait (`ide-core/src/decorations.rs:48`) takes `&Document`, so it is in-process only. |
| Themes: editor colours and syntax | Open | `ThemeContribution` |
| Themes: application chrome, typography, icons | Closed | `AppTheme` is built-in light and dark only ([theming.md](../../docs/architecture/theming.md)); the reason given (extensions must not hide trust banners) is sound but excludes all chrome theming. No icon theme concept. |
| AI: providers and models | Open by configuration | Four `ProviderKind` values; any OpenAI-compatible endpoint works from settings. No way to add a different wire protocol without source changes (`ide-ai/src/registry.rs:144`, `default_factory`). |
| AI: tools, agents, workflows, context | Closed | `ToolInput` is a closed enum of 11 tools (`ide-ai/src/tools.rs:156`); see 03. |
| Debugging: adapters | Seam | `ide-debug` is a generic DAP client, but a `LaunchPlan` comes only from a compiled-in provider (`provider/mod.rs:333`, `debug_plan`). |
| Debugging: visualisers | Closed | None. |
| Toolchains: SDK discovery, build systems | Seam | Provider methods `discover_toolchain`, `toolchain_candidates`, `tasks`; Phase 3 013A to 013E add a shared service. |
| Tasks | Open by configuration | User-defined argv tasks in settings; provider tasks are compiled in. |
| Testing: discovery, runners, coverage | Planned, Seam | `sorite.testing`, `.coverage` are Unsupported until 026 and 027. Today test results come from provider output parsers. |
| Databases | None | Gated on an owner decision (P4-028, P4-029). |
| Workspace: project types, templates, views | Planned | `sorite.project.templates` Unsupported until 035. |
| Commands, menus, keybindings, context menus | Open for metadata, Closed for behaviour | Format 3 gives title, category, icon, key, `when`, `menus`. The action is one of two built-ins. |
| Settings: schemas | Open, minimal | Three value kinds, no enums, arrays, objects, scopes or per-language values. |
| Settings: UI | Closed | No generated settings surface from contributed schemas was found in the page. |
| Integrations: Git hosting, CI/CD, services | None | Version control providers are a Seam (`IdeOptions::vcs_providers`). |

Summary: 5 of the 12 surfaces are open in a limited declarative form, 5 have a compiled-in seam, 2 are closed or absent. No surface can run third-party logic.

### B-4. Commands have one metadata path but no handler registration (P1)

`CommandRegistry` (`ide-core/src/commands.rs`) is the single source of command metadata and availability, which is a real strength: palette, keys, toolbar and context menus all read it, and the core re-checks context and trust (`execute_command_in`, `session.rs:3016`).

Behaviour is not registered. `CommandHandler` is `BuiltIn` or `Action(CommandAction)`. Built-ins are dispatched by a `match` on the id in `Ide::execute_command` (`session.rs:3044-3147`); anything the core does not know returns `CommandOutcome::NotHandledByCore` and each frontend runs its own second `match` (`apps/desktop/src/app.rs:509-760`, and the page for the WebView). About 85 built-in ids are constants in `commands::ids`.

So a first-party feature adds a command by editing three places, and an extension cannot add behaviour at all. A handler registry in the core, where first-party subsystems register closures and a future runtime registers proxies, would make first-party and third-party commands the same kind of thing.

### B-5. The largest low-risk ecosystem gain is declared protocol adapters, and it is blocked by one rule (P1)

Most of what third parties want from "language support" is already standardised: Language Server Protocol, Debug Adapter Protocol, and a Tree-sitter grammar. Sorite has generic, bounded, supervised clients for the first two (`ide-languages/src/lsp/`, `ide-debug`) and a trust model that already refuses to start them in a restricted folder.

What stops a third party shipping "Go support" as a manifest is the rule that a manifest may not name an executable. The rule is correct for *bundled programs inside an extension*, but it also blocks the much safer case of *declaring how to launch a tool the user already installed* (`gopls`, `clangd`, `debugpy`), found on `PATH` or through the toolchain service, started only in a trusted workspace after consent.

This would be a new manifest format and a security decision, so it needs an ADR and the owner's approval. It is called out here because it delivers language, debug and (later) test extensibility with no new runtime, reuses the process supervision of [ADR 0012](../../docs/adr/0012-process-supervision.md), and gives the future executable runtime its first real contract shapes. Grammars remain the gap: Tree-sitter grammars are C code, so a third-party grammar needs either a sandboxed form (Tree-sitter grammars compile to WebAssembly) or a first-party bundling process. That is an evaluation item, not a recommendation.

### B-6. The manifest is missing the fields an executable or adapter model will need (P1)

Present and good: `manifest_version`, `engine`, `requires`, strict unknown-field rejection (so a future `main` cannot load with weaker semantics).

Missing, and worth reserving before a public format is promised:

- **Permissions.** No declaration of what an extension needs (workspace read, network hosts, process launch, AI context). Today nothing needs any, but the field shapes the consent UI and must exist before the first code-running or process-launching format.
- **Activation events.** All active extensions contribute at startup (`apply_contributions`). That is cheap for data. For anything that costs memory, lazy activation by language, command, view or workspace content is the only way to hold the idle budget (see 06).
- **Per-contract versions with a compatibility rule.** `ContractSpec.version` is a single `u32` "major", and bindings newer than the build are refused. There is no minor version, no deprecation window and no way for a provider to state the range it supports.
- **Host API version separate from manifest format.** `engine` is compared with `EXTENSION_API_VERSION = 0.1.0`, which currently means "the manifest interpreter". A runtime will need its own protocol version.
- **Publisher identity and integrity.** `publisher` is an optional free-text string; there is no signature, hash or source record. Acceptable while only local folders are read; required before any distribution story.
- **Resource limits** per extension (memory, CPU, restart policy), for the same reason.

### B-7. Isolation, crash recovery and resource accounting have a proven pattern to reuse (strength with a gap)

`ide-process` gives owned process trees, bounded output, deadlines and reaping; the LSP manager adds idle shutdown, restart limits, leases and a hard cap on running services ([lazy-loading.md](../../docs/architecture/lazy-loading.md)); the status bar reports whole-tree memory. Any out-of-process extension model would inherit these.

The gap is that the pattern is specific to language servers (`LanguageServiceManager`). A debug adapter, a task and a terminal each have their own lifecycle code. There is no general "supervised service" abstraction with a budget, which is what an extension host process, a test runner daemon and a database driver process would all be.

### B-8. Two frontends and a possible third make UI contributions the hardest surface (P1 to decide the rule, P2 to build)

- [ADR 0029](../../docs/adr/0029-frontend-roles-after-phase-2-5h.md) makes the WebView the default and keeps egui as a fallback that does not receive new UI.
- The frontend feasibility work (branch `claude/project-thread-hkfn62`, [frontend-feasibility.md](../../docs/roadmap/frontend-feasibility.md)) investigates a native workbench with on-demand WebViews. It is not an approved migration.

A UI extension API that hands extensions a DOM would bind the ecosystem to the WebView and contradict that investigation. A UI API that is **declarative and data-driven** (a view is a tree, table, form or text surface described by data the workbench renders, with an opt-in isolated WebView for custom content) survives any outcome. First-party views can adopt the same registration immediately: a core-side view registry replacing the `VIEWS` constant costs little and removes the largest "closed" row in B-3.

## Execution model options

The owner asked that no option be committed to prematurely. The table evaluates each against Sorite's stated requirements; none was measured.

| Option | Isolation | Fits existing code | Cost drivers | Main risks |
|---|---|---|---|---|
| **Declarative only** (today) | Total: no code | Is the code | None | Cannot express logic; pressure to add special-case built-in actions |
| **Declared protocol adapters** (B-5: LSP, DAP, test protocols, launched from user-installed tools) | Process; privileges of the user | Reuses `ide-process`, LSP manager, DAP client, trust | One process per active adapter, already paid for language servers | Consent fatigue; not a sandbox |
| **Out-of-process extension host over a versioned protocol** (ADR 0005 direction) | Process fault isolation; OS sandbox possible later | Same supervision; needs a protocol and SDK | A process per extension or per host, its runtime's baseline memory, IPC latency on every call | Chatty contracts become slow; language choice for the SDK |
| **WebAssembly components in process** | Strong, capability-based | New runtime dependency; contracts must be expressed as an interface definition | Runtime size and per-instance memory (ADR 0005 estimates "tens of MB" for the runtime; not verified here), compile or cache time at load | Threading and async limits; larger trusted code base inside the IDE process; `unsafe` policy applies to the dependency |
| **JavaScript in the workbench WebView** | Weak unless in separate frames or workers | Free while the WebView is the frontend | None extra at idle | Couples the ecosystem to the WebView (B-8); the page is treated as untrusted for permission decisions (ADR 0033) |
| **JavaScript or other scripting runtime in the host or a sidecar** | Process if sidecar | New dependency | Runtime baseline per host | A second large runtime beside WebKit |
| **Native dynamic libraries** | None | Rejected by ADR 0005 and ADR 0042 | | ABI instability, full privileges. The audit agrees with the rejection. |

Requirements any choice has to meet, taken from the repository:

- Idle memory objective of 150 MiB for the whole process tree, with the WebView build measured at about 249 MiB in the test environment and WebKit's floor at about 233 MiB ([phase-2-5h.md](../../docs/roadmap/phase-2-5h.md)). There is no idle headroom for an always-on runtime. Whatever is chosen must start on demand and stop when idle.
- Typing must not wait for an extension. Keystroke handling is 0.2 ms at 100 KB ([performance.md](../../docs/performance.md)); per-keystroke synchronous extension calls are excluded by budget, whichever runtime is used.
- `unsafe_code = "forbid"` for Sorite's own code and "justify dependencies" in AGENTS.md.
- Workspace trust: nothing from the opened folder runs without consent.

Observations, not decisions:

- The options are not exclusive. Declarative plus protocol adapters covers languages, debugging and probably testing. A code runtime is needed for the rest (custom views with logic, AI tools, integrations).
- The out-of-process and WebAssembly options need the same thing from Sorite first: contracts that are serialisable, asynchronous, cancellable and coarse-grained. That preparatory work is runtime-neutral and is where the audit recommends spending effort now.
- A measured comparison (two or three minimal prototypes implementing the same two contracts, reported against the budgets above) is the only responsible way to choose. P4-036 already describes this; the recommendation in 07 is to split its paper evaluation from its prototype and bring the paper part forward.

## Shape rules for contracts (the runtime-neutral part)

A contract is extension-ready if:

1. Its inputs and outputs are owned, serialisable data. Not `&Document`, `&mut Ide`, `lsp_types` structures or closures.
2. Calls are asynchronous from the core's point of view, carry a cancellation token and a deadline, and may fail or time out without corrupting core state.
3. It is coarse-grained: one call per user-visible operation or per visible range, never per keystroke or per line.
4. Results are tied to a revision or generation so late answers can be dropped. The core already does this everywhere (revisions, permission epochs, `JobId`).
5. Anything that changes state is returned as a proposal for the transaction engine, not performed by the provider.
6. It declares the permission class it needs (see 04 and 05).

Measured against these rules today:

| Contract | Ready? | Gap |
|---|---|---|
| `LanguageProvider` | Mostly | Synchronous, but already called on workers with a `CancelToken` over a bounded `WorkspaceSnapshot`, returning plain data. `ServerConfig` and prediction types need to move with it (ADR 0042 covers this). |
| `VcsProvider` | Mostly | Receives an `ide_process::Supervisor` in its context (`provider.rs:40`), which is an in-process handle. |
| `DecorationProvider` | No | Takes `&Document`; called for visible lines on the UI path. |
| `AiProvider` | Mostly | Callback streaming; plain data. |
| `ToolHost`, `AiHost` | Host side only | Closed enums; see 03. |
| Commands, views, themes, settings | Not contracts yet | B-2, B-4. |

## Summary of findings

| Id | Finding | Priority |
|---|---|---|
| B-1 | Bundled language extensions use the public manifest | Strength |
| B-2 | Contract table is descriptive; most contracts have no registration mechanism | P0 |
| B-3 | 5 surfaces open declaratively, 5 compiled-in seams, 2 closed; none runs third-party logic | Context |
| B-4 | Command behaviour is a `match`, split across core and each frontend | P1 |
| B-5 | Declared protocol adapters would open languages and debugging without a runtime | P1 (needs ADR and owner approval) |
| B-6 | Manifest lacks permissions, activation events, contract version ranges, identity, limits | P1 |
| B-7 | Supervision pattern exists but is specific to language servers | P2 |
| B-8 | UI contribution model must be frontend-neutral and data-driven | P1 rule, P2 build |
| B-9 | Runtime evaluation is scheduled after most contracts are built (P4-036) | P0 sequencing |
