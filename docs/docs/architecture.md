---
title: Architecture overview
---

# Architecture overview

Sorite's default desktop app is a Rust process hosting a WebView frontend (React and CodeMirror 6 in Tauri 2 + Wry), plus one child process per *active* language server. Everything language-, file- and policy-related lives in a UI-independent core. The frontend shows core state and turns input into core calls through `sorite-session-host`; see [WebView desktop app](architecture/desktop-web.md). The native workbench (`apps/desktop`, an egui shell with Sorite's own editor view) uses the same core ([ADR 0044](adr/0044-native-workbench-and-editor.md)).

:::info[Two frontends, one core]

The native workbench in `apps/desktop` is being built to become the preferred local desktop frontend, subject to production verification ([native frontend migration](roadmap/native-frontend-migration.md), NF-027). The default changes only with the owner's approval. The WebView workbench stays maintained after that, as a possible foundation for future browser-based and cloud work. Browser deployment is separate future work: the Tauri app is a local desktop process and is not cloud-ready. Both frontends use the same core and service contracts, and neither holds business logic or language intelligence of its own.

:::

```mermaid
flowchart TB
  subgraph Process["Sorite process"]
    UI["apps/desktop-web (default, via sorite-session-host)<br/>or apps/desktop (native workbench)"]
    Core["ide-core<br/>session, workspace, documents, trust,<br/>settings, commands, VCS, tasks, toolchains"]
    Text["ide-text<br/>rope, edits, undo"]
    Lang["ide-languages + ide-schemas<br/>registry, Tree-sitter, structured formats,<br/>LSP client + lifecycle"]
    Svc["ide-vcs, ide-debug, ide-terminal,<br/>ide-toolchains"]
    Proc["ide-process<br/>supervised processes"]
    Ext["ide-extensions<br/>manifests, registry"]
    AI["ide-ai<br/>providers, routing,<br/>grants, scheduler"]
  end
  LS["language server<br/>(e.g. rust-analyzer)"]
  Model["AI provider<br/>(user-configured)"]
  UI --> Core
  UI --> AI
  Core --> AI
  Core --> Text
  Core --> Lang
  Core --> Svc
  Core --> Ext
  Lang --> Text
  Lang --> Svc
  Lang --> Proc
  Svc --> Proc
  Lang -- "JSON-RPC over stdio" --> LS
  AI -- "HTTPS, on user request" --> Model
```

Arrows are compile-time dependencies (and, for the two external boxes, runtime communication). There are no cycles. The core does not depend on any UI toolkit. It hosts AI through a trait that `ide-ai` defines, and `ide-ai` never depends on the core. The exact crate graph is in [components and dependencies](architecture/components.md).

## Principles in practice

| Principle | How the MVP applies it |
|---|---|
| Lazy resource use | Folders load one directory at a time; grammars compile on first use; language servers start when a document needs them and stop after an idle grace period. |
| Bounded work | Syntax analysis runs on a worker, is limited to files up to 1 MiB and to a bounded window of highlights; file work runs on a small bounded pool; decorations are computed for visible lines only and capped per provider. |
| No hidden cost | The status bar and the benchmark tool (`axiom-perf`, a historical name) report memory for the whole process tree, language servers included. |
| No data loss | Saves refuse to overwrite files changed on disk; closing or quitting with unsaved changes asks first. |
| Least privilege | Untrusted folders never start language servers; extensions are declarative; AI requests are previewed and user-initiated. |

## Where to read more

- [Components and crate dependencies](./architecture/components.md)
- [Application, workspace and document lifecycle](./architecture/lifecycle.md)
- [Text representation and coordinates](./architecture/text.md)
- [Language capabilities and syntax](./architecture/languages.md), [LSP integration](./architecture/lsp.md), [lazy loading](./architecture/lazy-loading.md)
- [Profiles](./architecture/profiles.md), [extensions](./architecture/extensions.md), [themes and decorations](./architecture/theming.md)
- [AI boundary](./architecture/ai.md) and [security and trust](./architecture/security.md)
- [Decision records](./adr/index.md)
