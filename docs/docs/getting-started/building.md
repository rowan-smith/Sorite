---
title: Building
---

# Building

Sorite's default frontend is the WebView workbench ([ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md)). It has its own Cargo workspace and npm package in `apps/desktop-web`:

```sh
cd apps/desktop-web
npm ci && npm run build                    # the frontend bundle, embedded at compile time
cd src-tauri
cargo build --release                      # the IDE: target/release/sorite-web(.exe)
```

Build the frontend before the Rust app: Tauri embeds `dist/` when it compiles.

The native workbench (`apps/desktop`) is the other maintained frontend; it is intended to become the local desktop default after production verification. From the repository root:

```sh
cargo build --release -p axiom-desktop     # native workbench: target/release/axiom
cargo build --release --workspace --bins   # native workbench, benchmark tool and fake language server
```

Use release builds for anything you measure. Debug builds optimise dependencies (`opt-level = 2`) but not workspace crates.

## Workspace layout

| Path | Contents |
|---|---|
| `apps/desktop-web` | The default IDE, `sorite-web`: React + CodeMirror 6 in Tauri 2 + Wry, over `sorite-session-host` (separate workspace). |
| `apps/desktop` | The `axiom` binary, the native workbench (egui shell, Sorite's editor view). Previews and extension panels open in `apps/preview-host`. |
| `crates/ide-core` | Session, workspace, documents, trust, profiles, themes, decorations, commands. |
| `crates/ide-text` | Rope documents, coordinates, undo/redo. |
| `crates/ide-languages` | Language registry, Tree-sitter, LSP client and lifecycle, fake server. |
| `crates/ide-extensions` | Extension manifests and registry. |
| `crates/ide-ai` | AI request model and providers. |
| `tools/perf` | `axiom-perf` benchmark tool. |
| `extensions/<category>/<name>` | First-party extensions bundled into the app: each manifest with its crate, resources and tests (`languages/rust`, `version-control/git`, `editor/rainbow`, `themes/solarized`, ...). |

See [components](../architecture/components.md) for ownership and dependency rules.

## Documentation site

```sh
cd docs
npm ci
npm run build    # or: npm start
```
