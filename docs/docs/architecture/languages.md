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
| `server` | Language server command, if any |
| `source` | Built-in or the contributing extension |

Detection looks only at the path, never at contents, and falls back to plain text. Registrations that would steal an existing extension or id are rejected, so an extension cannot silently take over `.rs`.

Built in: Rust (`rs`), TypeScript (`ts`, `mts`, `cts`), TypeScript JSX (`tsx`), JavaScript (`js`, `mjs`, `cjs`, `jsx`) and plain text.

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
- **With a language server**: set `server` in the definition and, if needed, allow it in a [profile](./profiles.md).
