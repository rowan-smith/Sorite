---
title: Language capabilities
---

# Language capabilities

Every language goes through the same contract, whether built in or contributed by an extension. Nothing in the editor is specific to Rust or TypeScript.

## Identification

The `LanguageRegistry` maps exact file names and extensions to a `LanguageDefinition`:

| Field | Meaning |
|---|---|
| `id`, `name` | e.g. `rust`, "Rust" |
| `extensions`, `file_names` | e.g. `rs`; `Cargo.lock` |
| `grammar` | Built-in Tree-sitter grammar, if any |
| `server` | Language server command, if any (from the semantic provider) |
| `providers` | Provider ids by role, from the contributing manifest |
| `source` | Built-in or the contributing extension |

Detection looks only at the path, never at contents, and falls back to plain text. Registrations that would steal an existing extension or id are rejected, so an extension cannot silently take over `.rs`.

Built in: TypeScript (`ts`, `mts`, `cts`), TypeScript JSX (`tsx`), JavaScript (`js`, `mjs`, `cjs`, `jsx`) and plain text. Rust (`rs`), C# (`cs`, `csx`) and Python (`py`, `pyi`, `pyw`) are bundled extensions, so each can be turned off on its own.

## Providers

Language-specific behaviour lives in **providers**: trusted code compiled into the IDE, named by qualified id and chosen by a language's manifest ([ADR 0015](../adr/0015-language-provider-contracts.md)). Each provider answers one role through a small UI-free interface in `ide_languages::provider`.

| Role | Interface | Bundled providers |
|---|---|---|
| Project | Bounded workspace snapshot → `ProjectDescriptor` (id, root, language, targets) | `axiom.rust/project` (`Cargo.toml`), `axiom.csharp/project` (`.sln`, `.slnx`, `.csproj`), `axiom.python/project` (`pyproject.toml`, `setup.py`, `setup.cfg`) |
| Toolchain | → `ToolchainStatus`: found (path, version) or missing (setup guidance) | `cargo`, `dotnet`, `python3`/`python` on `PATH`, without running them, so version is unknown |
| Semantic | → `SemanticConfig` (server, capabilities) | `axiom.rust/rust-analyzer` |
| Tasks | Project → `TaskDescriptor` (action: build, check, restore, run, test) → `TaskPlan`: typed `Invocation` (program, args, cwd, env) and an `OutputParser` ([tasks](./tasks.md)) | none yet (tasks 012 to 014) |
| Debug | `DebugConfig` → `LaunchPlan` (adapter invocation, launch or attach) | none yet (task 015) |
| Prediction, AI context | ids reserved | none yet (tasks 016, 008/019) |

Rules every provider follows:

- **No project code runs.** Discovery reads file names and small manifest files (`Cargo.toml`, `pyproject.toml`, at most 256 KiB). `setup.py` is recognised by name and never executed.
- **Bounded and cancellable.** The workspace snapshot defaults to 4 levels and 20,000 entries, skips build and dependency folders, lists links without following them, and reports when it was truncated. Every call takes a `CancelToken`.
- **Isolated.** An error or panic in one provider is reported for that provider; others still report.
- **Explicit absence.** A role a provider does not offer returns `Unsupported`, which callers show as "not available", not as a failure.
- **Lazy.** `Ide::request_projects` starts discovery on a background worker; opening a workspace does not. Discovery never starts a language service. Changing which languages are enabled re-runs it.

`PATH` lookups ignore relative entries, so a program inside the workspace is never picked up by accident.

When a file is opened from the command line, the folder to open is the nearest ancestor (at most 8 levels) with a marker from an active project provider or a generic marker (`.git`, `package.json`, `tsconfig.json`, `go.mod`).

## The capability contract

```rust
enum Capability { SyntaxHighlighting, Diagnostics, Completion, Hover, Definition,
                  References, Rename, Formatting, CodeActions }
enum ProviderKind { Syntax, Semantic }
```

`DocumentCapabilities` lists what a document can do right now, split by provider kind. Syntax providers are in process and fast; semantic providers are language servers, gated by trust and profile. When both offer a capability, the semantic provider wins. The status bar shows both separately.

| Capability | MVP status |
|---|---|
| Syntax highlighting | Implemented (Tree-sitter) |
| Diagnostics | Implemented (LSP) |
| Go to definition | Implemented (LSP) |
| Completion, hover, references, rename, formatting, code actions | Reported when a server advertises them; **no UI yet** |

## Syntax analysis

- Grammars are compiled into the binary. A grammar's highlight query is compiled the first time a file of that language opens, then cached.
- One background syntax worker owns every parser and tree. The UI posts a rope snapshot (a cheap, structure-sharing clone) and the coordinates of each edit; the worker applies edits only when they continue its tree's revision exactly, otherwise it parses from scratch. Results are tagged with the revision they describe.
- Highlights are queried only for the window around the lines being drawn and reduced to non-overlapping spans of theme-independent classes (`keyword`, `function`, `type`, `string`, …). Themes map classes to colours.
- Limits protect responsiveness and memory; see [lazy loading and resources](./lazy-loading.md#syntax-analysis-limits).

## Adding a language

- **Declaratively** (no code): an extension can map file extensions to a new language id and reuse a built-in grammar. See [extensions](./extensions.md).
- **With a new grammar**: add the grammar crate to `ide-languages`, a `GrammarId` variant and a registry entry. Grammars are C code; review licence and maintenance first.
- **With providers**: implement the roles in `ide_languages::provider`, register them in `bundled_providers`, and name them from a bundled manifest. A language server is a semantic provider. [Profiles](./profiles.md) can still limit which servers start.
