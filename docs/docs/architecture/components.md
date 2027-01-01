---
title: Components and dependencies
---

# Components and dependencies

The root workspace holds the library crates below, three applications and one benchmark tool. The first-party extension crates live under `extensions/<category>/<name>` ([ADR 0078](../adr/0078-extension-source-layout.md)); the rest under `crates/`. Each crate owns one kind of state; nothing is shared through globals. This page was checked against `cargo metadata` at the Phase 3A baseline ([PF-001](../roadmap/phase-3a-validation.md)) and after the extension moves of ADR 0078.

| Crate (package) | Owns | Must not |
|---|---|---|
| `ide-contracts` | The shared contract vocabulary: identifiers, versions, provider headers, targets and resources, access classes, invalidations, proposals, `ContractError`, and the process-local `CancelToken`, `Deadline` and caller context ([ADR 0050](../adr/0050-platform-contracts-crate.md)). | Depend on any workspace crate, hold behaviour, I/O, threads or registries. |
| `ide-text` | Document text (rope), revisions, undo/redo history, dirty state, coordinate conversion, caret movement. What Unicode says about characters (`unicode`, a table made by `tools/unicode/tables.py`). | Know about files, languages, widgets. |
| `ide-process` | Supervised external processes: typed launch, minimal environment, owned process trees, bounded output, deadlines, reaping. | Decide whether something may run (callers check trust), know about protocols or the UI. |
| `ide-toolchains` | Toolchain discovery (probes, versions, requirement resolution) and managed tool installations ([toolchains](./toolchains.md)). | Decide trust or consent (the core does), depend on the UI. |
| `ide-language-api` | The language provider contract: language ids, capabilities, the `LanguageProvider` trait with its descriptors and errors, bounded workspace snapshots, task plans and output parsers, prediction inputs and results, and project facts for the logical project model ([ADR 0103](../adr/0103-logical-project-model.md)), the language-server launch description ([ADR 0042](../adr/0042-ecosystem-language-crates.md)). Optional features: `tree-sitter` (syntax helpers for prediction interpreters, never a grammar) and `testing`. | Depend on any workspace crate except `ide-contracts`; implement a language, hold a registry, run processes or speak a protocol. |
| `ide-lang-rust`, `ide-lang-dotnet`, `ide-lang-python`, `ide-lang-java`, `ide-lang-javascript`, `ide-lang-cpp` (`extensions/languages/*`) | One crate per language ecosystem: its providers (projects, toolchain, tasks, debug plan, prediction), its toolchain probe file, its requirement readers and its named language-server configuration with the runtimes and variables the server needs ([ADR 0042](../adr/0042-ecosystem-language-crates.md)). `ide-languages` compiles each in through a Cargo feature (`rust`, `dotnet`, `python`, `java`, `javascript`, `cpp`, all on by default). | Depend on `ide-languages`, `ide-core`, another ecosystem crate or an application; search `PATH` (tools arrive resolved by the toolchain service). |
| `ide-languages` | Language registry, Tree-sitter grammars and syntax trees, structured formats, the capability contract, LSP servers (run through `ide-process`) and their lifecycle. | Decide trust, own document text, depend on the UI. |
| `ide-schemas` | Bundled JSON schemas, schema associations and the schema download cache ([supporting files](./supporting-files.md)). | Fetch without the core's consent, depend on the UI. |
| `ide-debug` | Debug Adapter Protocol client: bounded framing and validation, one session's state machine, suspend generations, observed values ([debugging](./debugging.md)). | Know about languages, decide trust, depend on the UI. |
| `ide-terminal` | Terminal emulation (vt100) over a supervised shell. | Decide trust, depend on the UI. |
| `ide-artifacts` | Compiled artifact inspection contract (`sorite.artifact.provider` 1.1), bounded archive reader, the built-in archive inspector, search and compare ([artifact inspection](./artifact-inspection.md)). | Read files, run anything it inspects, depend on the core or the UI. |
| `ide-editor-decorations` (`extensions/editor/rainbow`) | First-party computed editor decoration providers (`sorite.decorations` 2, [ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md)): pure line scanners the core drives from checkpoints (nesting colours, samples of colours, what numbers mean, characters that are not what they seem), and line providers that show facts the core has (`sorite.decorations` 3: Error Lens). Compiled into the core by its `editor-decorations` feature (on by default). | Depend on anything but `ide-contracts` and `ide-text` (what Unicode says about characters), keep state between calls, draw, or name literal colours. |
| `ide-vcs` | Version control: the provider contract and capability negotiation, the repository registry and path ownership across providers, the common status, diff, history and merge models, and the ignore rules interface ([version control](./version-control.md)). | Know any one provider, decide trust, cache or schedule (the core does), depend on the UI. |
| `ide-vcs-git` (`extensions/version-control/git`) | The Git provider: discovery, status, staging, history, conflicts, operations, submodules, worktrees and ignore rules. | Depend on the core or another extension crate, decide trust, run repository code on a read. |
| `ide-services` | The service providers this build contains, by feature: manifests, toolchain probes and code. | Hold logic of its own. |
| `ide-svc-docker` (`extensions/services/docker`) | The Docker provider: where a connection leads, which declared Docker commands to run, reading their answers. | Start a process, depend on the core, keep state the host needs. |
| `ide-extensions` | Manifest parsing and validation, discovery, compatibility, enablement, the contract table. | Execute extension code (manifests are declarative). |
| `ide-ai` | AI request/context model, providers, cancellation, and the host trait the core implements. | Read files or documents (it receives explicit context), depend on the core. |
| `ide-core` | The session: workspace roots and file tree, trust, the logical project model ([projects](./projects.md)), open documents and their files, settings, profiles, themes, decorations, commands, history, tasks, version control, toolchains, and the bridge to language, debug and AI services. | Depend on a UI toolkit or on the WebView. |
| `sorite-session-host` (`apps/desktop-web/session-host`) | The owner thread, wire types and change reporting shared by every WebView host. Own Cargo workspace. | Depend on Tauri or a WebView. |
| `sorite-desktop-web` (`apps/desktop-web/src-tauri`, binary `sorite-web`) | The default desktop app: Tauri 2 + Wry host, typed bridge commands, native dialogs and confirmations. Own Cargo workspace. | Implement editing, file or language logic itself. |
| `sorite-desktop` (`apps/desktop`, binary `sorite`) | The native workbench, Sorite's default desktop IDE: window, layout, input, painting, tabs, dialogs. | Implement editing, file or language logic itself. |
| `sorite-perf` (`tools/perf`) | Benchmarks of the core. | Ship to users. |

Every project-owned name uses Sorite since the hard rename of 2026-12-17 ([Names and identifiers](../development/naming.md)).

```mermaid
flowchart LR
  web[sorite-desktop-web] --> host[sorite-session-host]
  web --> core
  host --> core[ide-core]
  host --> vcs
  host --> ai
  desktop[sorite-desktop] --> core
  desktop --> ai[ide-ai]
  perf[sorite-perf] --> core
  core --> text[ide-text]
  core --> languages[ide-languages]
  core --> schemas[ide-schemas]
  core --> extensions[ide-extensions]
  core --> ai
  core --> debug[ide-debug]
  core --> terminal[ide-terminal]
  core --> artifacts[ide-artifacts]
  core --> decorations[ide-editor-decorations]
  core --> vcs[ide-vcs]
  core --> git[ide-vcs-git]
  core --> services[ide-services] --> docker[ide-svc-docker]
  git --> vcs
  core --> toolchains[ide-toolchains]
  schemas --> languages
  languages --> text
  languages --> toolchains
  languages --> process[ide-process]
  toolchains --> process
  debug --> process
  terminal --> process
  vcs --> process
  vcs --> contracts[ide-contracts]
  ai --> contracts
  languages --> langapi[ide-language-api]
  langapi --> contracts
  languages --> ecosystems[ide-lang-rust / dotnet / python]
  ecosystems --> langapi
  ecosystems --> toolchains
  extensions --> contracts
```

## Rules

- Dependencies point downwards only. A new crate needs an ADR and a real feature that justifies it; traits alone do not.
- UI state (tab order, explorer expansion, scroll position, dialogs) stays in the app. Document state (text, selection, diagnostics) stays in the core so a future second view or a headless client sees the same truth.
- Threads are explicit: each supervised process has a monitor (wait and reap), a watchdog (deadlines) and a stderr drain; a language server adds reader and writer threads; each AI request has one thread. They communicate with the UI thread through channels and a *waker* callback that requests a repaint. There is no async runtime.
- Errors are values. Library code returns `Result`; the session converts failures into user-visible `Notice`s. Panics are reserved for violated internal invariants.
- `unsafe` is forbidden in every crate (`unsafe_code = "forbid"`) except the registered exceptions of [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md), each limited to named modules and operations in the [register](../development/unsafe-exceptions.md). Otherwise unsafe code lives only inside reviewed dependencies.

## Key third-party components

| Purpose | Crate | Licence |
|---|---|---|
| UI | `eframe`/`egui` 0.38 (glow renderer) | MIT OR Apache-2.0 |
| Text storage | `ropey` 1.6 | MIT |
| Syntax | `tree-sitter` 0.27 with `tree-sitter-rust` 0.24, `-typescript` 0.23, `-javascript` 0.25, `-c` 0.24, `-cpp` 0.23 | MIT |
| LSP | `lsp-types` 0.97, `lsp-server` 0.10 (framing only) | MIT / MIT OR Apache-2.0 |
| AI HTTP | `ureq` 3 (rustls) | MIT OR Apache-2.0 |
| Config | `serde`, `toml`, `semver`, `dirs` | permissive (see [dependencies](../development/dependencies.md)) |
