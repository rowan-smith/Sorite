# 0043: Supporting files are understood in the core, without servers

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0017](./0017-semantic-editor-features.md), [0033](./0033-capability-and-command-contracts.md) and [0041](./0041-advanced-semantic-intelligence.md); Phase 3 task 013

## Context

Configuration, documentation, lockfiles, Git files and EditorConfig appear in every project. Editors usually serve them with separate language servers (a JSON server, a YAML server, a Markdown server), each a Node.js process with its own memory. Those servers also download schemas on their own. ADR 0041 makes servers the source of meaning for programming languages, but these formats have no compiler, are small, and should work with no toolchain installed and in untrusted workspaces.

## Decision

- **The shared core parses and checks these formats itself.** `ide-languages` `structured/` gives JSON, JSONC, YAML, TOML, Markdown and the line formats one bounded `Analysis`. It runs on a worker thread and is tied to the document revision. The core serves diagnostics, outline, folding, completion, hover, navigation, JSON formatting and quick fixes from it. If the user configures a language server for one of these languages, the server takes over and the core stops serving that document.
- **Schemas live in one registry (`ide-schemas`)** with a fixed association order: document reference, then the user, the project (`.sorite/schemas.toml`), bundled patterns and content. Each association shows its provenance. Bundled schemas are unmodified upstream files, recorded with source, licence and hash. Nothing is downloaded without a native confirmation, and document text is never uploaded.
- **The repository grants nothing.** Project associations rank below the user's own. A schema they name is either local (inside a workspace folder) or remote (still needing the user's permission to download).
- **EditorConfig is applied by the core.** It covers typing indentation, formatting options and save-time trimming, final newline and line endings. Properties Sorite cannot honour are reported, never applied silently.
- **No regeneration, no execution.** Lockfiles are read-only summaries with a generated-file warning; Sorite never runs the tool that regenerates them. The Markdown preview is inert HTML rendered by the core: no scripts, no remote images, and links resolved by the core inside the workspace.

## Consequences

- These files work at once, offline, without trust, and without extra processes.
- Sorite maintains its own parsers and validator. They are bounded and fuzzed, but they cover JSON Schema only as far as editing needs.
- YAML and TOML are not reformatted until a lossless formatter is available. JSON and JSONC are.
- Users who prefer a specific server (such as yaml-language-server) can configure it and keep its behaviour.

## Alternatives considered

- **Bundling the VS Code JSON, YAML and Markdown servers.** Mature, but each is a Node.js process (tens of MiB) with its own schema fetching, which would need policing. It also brings a Node runtime dependency to every user.
- **Schemas from the SchemaStore catalogue at runtime.** Always current, but it means network access by default and trusting an index. Bundled copies plus explicit downloads keep the user in control.
- **EditorConfig in the page (CodeMirror).** It would apply to typing only, not to saving, formatting requests or the fallback frontend.

## Validation

See the 013 section of the [Phase 3 validation ledger](../roadmap/phase-3-validation.md) and [Supporting files](../architecture/supporting-files.md).
