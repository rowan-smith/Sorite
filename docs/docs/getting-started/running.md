---
title: Running the MVP
---

# Running the MVP

```sh
target/release/axiom path/to/folder        # open a folder
target/release/axiom path/to/file.rs       # open a file and its project folder
target/release/axiom --profile rust .      # use the Rust profile
```

Opening a file opens the nearest ancestor containing `.git`, `Cargo.toml`, `package.json`, `tsconfig.json`, `pyproject.toml` or `go.mod` (searching up to eight levels), else the file's directory.

## A first session

1. Open a folder. It starts in **restricted mode**: everything is editable, but no language server runs.
2. Click files in the explorer to open them in tabs. A `●` marks unsaved changes.
3. Edit, then save with **Ctrl+S**. Undo and redo with **Ctrl+Z** and **Ctrl+Shift+Z** (or **Ctrl+Y**).
4. To get Rust diagnostics, click **Trust this folder** (or **Workspace → Trust This Folder**). rust-analyzer starts when a Rust file is open; errors appear as squiggles and in **Problems** (**Ctrl+Shift+M**).
5. Put the caret on a symbol and press **F12** (or **Ctrl+click**) to go to its definition.
6. Switch themes in **View → Theme** or with **Toggle Light/Dark Theme** in the command palette (**Ctrl+Shift+P**).

The status bar shows the language, the syntax provider (Tree-sitter) and the semantic provider (language server) separately, plus the memory of the IDE and all its child processes.

## Keyboard shortcuts

| Action | Shortcut |
|---|---|
| Open folder | Ctrl+O |
| Save / Save all | Ctrl+S / Ctrl+Alt+S |
| Close editor | Ctrl+W |
| Next / previous tab | Ctrl+Tab / Ctrl+Shift+Tab |
| Command palette | Ctrl+Shift+P |
| Go to definition | F12, Ctrl+click |
| Word movement / deletion | Ctrl+←/→, Ctrl+Backspace |

On macOS, Cmd replaces Ctrl.

## Configuration

Settings live in the user config directory (`~/.config/axiom` on Linux; override with `AXIOM_CONFIG_DIR`):

| File | Purpose |
|---|---|
| `settings.toml` | Profile, theme, font size, disabled extensions, AI provider. |
| `trust.toml` | Folders you trusted. |
| `profiles/*.toml` | Your own [profiles](../architecture/profiles.md). |
| `extensions/<name>/extension.toml` | Your [extensions](../architecture/extensions.md). |

```toml
# settings.toml
profile = "generic"
theme = "axiom.solarized/dark"
font_size = 14.0
disabled_extensions = []

# Optional: enables AI → Explain Selection. The key itself is read from the
# named environment variable and never stored here.
[ai]
base_url = "http://localhost:11434/v1"
model = "qwen2.5-coder"
# api_key_env = "OPENAI_API_KEY"
```

Nothing in the opened folder can change these settings. For several providers and per-purpose routes, see [AI](../architecture/ai.md#providers-and-routing).
