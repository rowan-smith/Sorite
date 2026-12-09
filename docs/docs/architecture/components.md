---
title: Components and dependencies
---

# Components and dependencies

Library crates and two binaries. Each owns one kind of state; nothing is shared through globals.

| Crate | Owns | Must not |
|---|---|---|
| `ide-text` | Document text (rope), revisions, undo/redo history, dirty state, coordinate conversion, caret movement. | Know about files, languages, widgets. |
| `ide-process` | Supervised external processes: typed launch, minimal environment, owned process trees, bounded output, deadlines, reaping. | Decide whether something may run (callers check trust), know about protocols or the UI. |
| `ide-languages` | Language registry, Tree-sitter grammars and syntax trees, the capability contract, LSP servers (run through `ide-process`) and their lifecycle. | Decide trust, own document text, depend on the UI. |
| `ide-debug` | Debug Adapter Protocol client: bounded framing and validation, one session's state machine, suspend generations, observed values ([debugging](./debugging.md)). | Know about languages, decide trust, depend on the UI. |
| `ide-vcs` | Version control: the provider contract and capability negotiation, the repository registry and path ownership across providers, the common status model, ignore rules, and the Git provider ([version control](./version-control.md)). | Decide trust, cache or schedule (the core does), depend on the UI, run repository code on a read. |
| `ide-extensions` | Manifest parsing and validation, discovery, compatibility, enablement. | Execute extension code (format 1 is declarative). |
| `ide-ai` | AI request/context model, providers, cancellation. | Read files or documents; it receives explicit context. |
| `ide-core` | The session: workspace and file tree, trust, open documents and their files, settings, profiles, themes, decorations, commands, and the bridge to language services. | Depend on egui or on `ide-ai`. |
| `apps/desktop` | Window, layout, input, painting, tabs, explorer expansion, dialogs, wiring of AI to the UI. | Implement editing, file or language logic itself. |
| `tools/perf` | Benchmarks of the core. | Ship to users. |

```mermaid
flowchart LR
  desktop[apps/desktop] --> core[ide-core]
  desktop --> ai[ide-ai]
  perf[tools/perf] --> core
  core --> text[ide-text]
  core --> languages[ide-languages]
  core --> extensions[ide-extensions]
  languages --> text
  languages --> process[ide-process]
  core --> debug[ide-debug]
  debug --> process
  core --> vcs[ide-vcs]
  vcs --> process
```

## Rules

- Dependencies point downwards only. A new crate needs an ADR and a real feature that justifies it; traits alone do not.
- UI state (tab order, explorer expansion, scroll position, dialogs) stays in the app. Document state (text, selection, diagnostics) stays in the core so a future second view or a headless client sees the same truth.
- Threads are explicit: each supervised process has a monitor (wait and reap), a watchdog (deadlines) and a stderr drain; a language server adds reader and writer threads; each AI request has one thread. They communicate with the UI thread through channels and a *waker* callback that requests a repaint. There is no async runtime.
- Errors are values. Library code returns `Result`; the session converts failures into user-visible `Notice`s. Panics are reserved for violated internal invariants.
- `unsafe` is forbidden workspace-wide (`unsafe_code = "forbid"`). Unsafe code lives only inside reviewed dependencies.

## Key third-party components

| Purpose | Crate | Licence |
|---|---|---|
| UI | `eframe`/`egui` 0.38 (glow renderer) | MIT OR Apache-2.0 |
| Text storage | `ropey` 1.6 | MIT |
| Syntax | `tree-sitter` 0.27 with `tree-sitter-rust` 0.24, `-typescript` 0.23, `-javascript` 0.25 | MIT |
| LSP | `lsp-types` 0.97, `lsp-server` 0.10 (framing only) | MIT / MIT OR Apache-2.0 |
| AI HTTP | `ureq` 3 (rustls) | MIT OR Apache-2.0 |
| Config | `serde`, `toml`, `semver`, `dirs` | permissive (see [dependencies](../development/dependencies.md)) |
