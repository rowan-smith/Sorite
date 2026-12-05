---
title: Building
---

# Building

From the repository root:

```sh
cargo build --release -p axiom-desktop     # the IDE: target/release/axiom
cargo build --release --workspace --bins   # IDE, benchmark tool and fake language server
```

Use release builds for anything you measure. Debug builds optimise dependencies (`opt-level = 2`) but not workspace crates.

## Workspace layout

| Path | Contents |
|---|---|
| `apps/desktop` | The `axiom` binary (egui/eframe UI). |
| `crates/ide-core` | Session, workspace, documents, trust, profiles, themes, decorations, commands. |
| `crates/ide-text` | Rope documents, coordinates, undo/redo. |
| `crates/ide-languages` | Language registry, Tree-sitter, LSP client and lifecycle, fake server. |
| `crates/ide-extensions` | Extension manifests and registry. |
| `crates/ide-ai` | AI request model and providers. |
| `tools/perf` | `axiom-perf` benchmark tool. |
| `extensions/` | Example extensions bundled into the app. |

See [components](../architecture/components.md) for ownership and dependency rules.

## Documentation site

```sh
cd docs
npm ci
npm run build    # or: npm start
```
