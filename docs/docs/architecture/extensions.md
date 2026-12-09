---
title: Extensions
---

# Extensions

Extensions contribute through a versioned manifest, `extension.toml`. Formats 1 to 3 are **declarative**: they add data the IDE interprets (themes, language mappings, decoration rules, commands with built-in actions, settings) and name trusted providers compiled into the IDE. No extension code runs. Bundled extensions in `extensions/` use exactly the same format and validation as user extensions.

## Lifecycle

```mermaid
flowchart LR
  D[Discovered] --> V{Valid manifest?}
  V -- no --> I[Invalid: reason shown]
  V -- yes --> C{engine matches API 0.1.0?}
  C -- no --> X[Incompatible: reason shown]
  C -- yes --> E{Disabled by user or profile?}
  E -- yes --> Off[Disabled]
  E -- no --> R{Required extensions active?}
  R -- no --> W[Waiting: reason shown]
  R -- yes --> A[Active: contributions registered]
  Off <--> A
  W <--> A
```

- **Discovery**: bundled manifests, then `<config>/extensions/*/extension.toml`. Extensions are **never** loaded from the opened folder.
- **Identity**: `publisher.name`, lowercase letters, digits and `-`/`_`. The first extension with an id wins; duplicates are reported.
- **Compatibility**: `engine` is a semver requirement against the host extension API (currently `0.1.0`), e.g. `"^0.1"`.
- **Enablement**: **View → Extensions…** toggles extensions; the choice is saved in `settings.toml` and takes effect immediately. Disabling a language moves its open files to plain text (or another language), stops its language service and unregisters its settings; enabling it again needs no restart.
- **Dependencies** (format 2): an enabled extension whose `requires` are not all active waits and shows why. It activates as soon as they are.
- **Contributions** are exposed with qualified ids such as `axiom.todo-highlights/insert-todo`.

## Manifest reference

```toml
manifest_version = 3                # required: 1, 2 or 3
id = "example.todo"                 # required
name = "TODO tools"                 # required
version = "1.0.0"                   # required, semver
engine = "^0.1"                     # required, semver requirement
description = "…"                   # optional
publisher = "example"               # optional
requires = ["axiom.rust"]           # format 2: extensions that must be active

[[contributes.decorations]]         # pattern decorations on visible lines
id = "markers"
pattern = "\\b(TODO|FIXME)\\b"     # Rust regex syntax: linear time, no backtracking
style = "warning"                   # info | warning | error | highlight
languages = ["*"]                   # language ids or "*"

[[contributes.commands]]            # appear in the command palette
id = "insert-todo"
title = "Insert TODO Comment"
action = { insert_text = "// TODO: " }        # or { set_editor_theme = "light" }
description = "Insert a TODO marker"  # format 3, up to 300 characters
category = "Edit"                   # format 3, palette and menu group
icon = "edit"                       # format 3, from the built-in icon set
key = "Ctrl+Alt+T"                  # format 3, default; built-ins and the user's keymap win
when = ["editor"]                   # format 3: workspace, trusted, editor, selection, explorerFile, explorerFolder
menus = ["palette", "editorContext"] # format 3: palette, mainMenu, toolbar, editorContext, explorerContext, tabContext

[[contributes.capabilities]]        # format 3: bind a compiled-in provider to a contract
contract = "sorite.language.tasks"
version = 3
provider = "axiom.rust/cargo"
languages = ["rust"]

[[contributes.themes]]              # editor colours over the built-in light/dark base
id = "paper"
label = "Paper"
kind = "light"
editor = { background = "#fffff8", selection = "#3366ff40" }
syntax = { keyword = "#7a3e9d", comment = "#8a8a8a" }

[[contributes.languages]]           # map files to a language, optionally a built-in grammar
id = "mylang"
name = "MyLang"
extensions = ["myl"]
file_names = []
grammar = "javascript"              # rust | typescript | tsx | javascript
provider_contract = 1               # format 2: provider contract version
providers = { project = "axiom.rust/project" }  # format 2, see below

[[contributes.settings]]            # format 2: typed settings with bounded defaults
id = "depth"
title = "Search depth"
value = { integer = { default = 2, min = 1, max = 5 } }  # or bool / string
```

### Providers (format 2)

A language may name one provider per role: `project`, `toolchain`, `semantic`, `tasks`, `debug`, `prediction`, `ai_context`. Values are qualified ids of **providers compiled into the IDE**. A manifest cannot name a program, script or library. An unknown id, a provider that does not offer that role, or a newer `provider_contract` skips that language with a warning; the rest of the extension and other extensions still load. See [language capabilities](./languages.md#providers) for the bundled providers.

### Capabilities and command metadata (format 3)

Format 3 binds providers to [capability contracts](./contracts.md) by id and version instead of the format 2 `providers` table, and describes commands for every surface (palette, toolbar, context menus, keys). A binding to a contract this build does not implement is shown as unsupported with the reason; a newer version is incompatible. Commands that insert text automatically need an editor.

Format 1 and 2 manifests load unchanged (format 2 provider tables are read as bindings); using a newer field in an older format is an error.

Unknown fields are rejected, so a manifest written for a future runtime (for example with a `main` entry point) cannot load with weaker semantics. Limits: 256 KiB per manifest, 64 contributions per kind, 16 `requires`, 512-byte patterns (which may not match empty text), 4 KiB string settings. Theme keys are listed in [themes and decorations](./theming.md).

## Bundled examples

| Extension | Contributes |
|---|---|
| `axiom.todo-highlights` | A decoration for TODO/FIXME/HACK and an "Insert TODO Comment" command. |
| `axiom.solarized` | Solarized light and dark editor themes. |
| `axiom.rust` | Rust files, highlighting, Cargo project discovery, `cargo` detection, rust-analyzer. |
| `axiom.csharp` | C# files, solution and project discovery, `dotnet` detection. |
| `axiom.python` | Python files, project discovery, interpreter choice, Pyright, tasks and debugpy plans. |

## Code-executing extensions (proposed)

Manifests cannot run code. The proposed direction ([ADR 0005](../adr/0005-extension-execution-model.md)) is out-of-process extensions with a versioned protocol, per-extension permissions, user approval and supervision. A separate process gives fault isolation, **not** a security sandbox: until OS-level sandboxing exists, code-executing extensions would run with the user's privileges and must be presented that way. Native dynamic libraries loaded into the IDE process are rejected because of ABI instability and the lack of isolation.
