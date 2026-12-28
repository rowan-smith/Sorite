---
title: Building
---

# Building

Sorite's default frontend is the native workbench, `apps/desktop` ([ADR 0029 amendment](../adr/0029-frontend-roles-after-phase-2-5h.md#amendment-2026-12-17-native-default)). From the repository root:

```sh
cargo build --release -p sorite-desktop     # native workbench: target/release/sorite
cargo build --release --workspace --bins   # native workbench, benchmark tool and fake language server
```

The executable is `sorite` (`sorite.exe` on Windows); dev-build archives name it `sorite-native`.

On Linux the build includes the allocator jemalloc ([ADR 0119](../adr/0119-jemalloc-on-linux.md)), which needs a C compiler and `make`. To build with the system's allocator instead, for a comparison or on a system where jemalloc does not work:

```sh
cargo build --release -p sorite-desktop --no-default-features --features wgpu
```

The WebView workbench (`apps/desktop-web`) is the browser and cloud version. Today it builds as a desktop app; it has its own Cargo workspace and npm package:

```sh
cd apps/desktop-web
npm ci && npm run build                    # the frontend bundle, embedded at compile time
cd src-tauri
cargo build --release                      # target/release/sorite-web(.exe)
```

Build the frontend before the Rust app: Tauri embeds `dist/` when it compiles.

Use release builds for anything you measure. Debug builds optimise dependencies (`opt-level = 2`) but not workspace crates.

## Workspace layout

| Path | Contents |
|---|---|
| `apps/desktop` | The default IDE: the `sorite` binary, the native workbench (egui shell, Sorite's editor view). Previews and extension panels open in `apps/preview-host`. |
| `apps/desktop-web` | The browser and cloud version, `sorite-web`: React + CodeMirror 6, today in Tauri 2 + Wry, over `sorite-session-host` (separate workspace). |
| `apps/extension-host` | The program that runs one extension with code of its own, in an interpreter. Experimental: no product build contains it. Its own workspace and lockfile. |
| `crates/ide-core` | Session, workspace, documents, trust, profiles, themes, decorations, commands. |
| `crates/ide-text` | Rope documents, coordinates, undo/redo. |
| `crates/ide-languages` | Language registry, Tree-sitter, LSP client and lifecycle, fake server. |
| `crates/ide-extensions` | Extension manifests and registry. |
| `crates/ide-ai` | AI request model and providers. |
| `tools/perf` | `sorite-perf` benchmark tool. |
| `extensions/<category>/<name>` | First-party extensions bundled into the app: each manifest with its crate, resources and tests (`languages/rust`, `version-control/git`, `editor/rainbow`, `themes/solarized`, ...). |

See [components](../architecture/components.md) for ownership and dependency rules.

## Documentation site

```sh
cd docs
npm ci
npm run build    # or: npm start
```
