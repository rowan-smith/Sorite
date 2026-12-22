# 0106: Refactoring operations by provider capability

- Status: Accepted (2026-12-22, owner, at the P4-015 checkpoint; proposed P4-014, 2026-12-21)
- Date: 2026-12-21
- Builds on: [0105](./0105-workspace-refactoring-transactions.md) (refactoring transactions), [0058](./0058-unified-proposals.md) (one proposal lifecycle), [0042](./0042-ecosystem-language-crates.md) (language crates)

## Context

P4-014 delivers the refactoring catalogue (rename, move, extract, inline, introduce parameter, change signature, safe delete, organise imports, conversions). LSP expresses only rename and file-rename hooks directly. Everything else comes as code actions whose kinds and titles differ by server (csharp-ls sends no kinds at all), or as server commands that edit the workspace through `workspace/applyEdit` (typescript-language-server, clangd). Some operations, such as safe delete and change signature, no tested server offers. Sorite writes no language analysers of its own (Phase 4 exclusion).

## Decision

1. **One catalogue, one table per provider.** `ide_language_api::refactoring` names the operations (`RefactorOp`). Each language provider declares a table entry per operation: a mechanism (LSP rename, `workspace/willRenameFiles`, code actions matched by kind prefixes and title prefixes, or none), a support level (verified, partial, unsupported) and a note. The compatibility matrix states the same per operation, with evidence.
2. **Availability = table, live server and context.** An operation is offered only when the table names a mechanism, the server is running and advertises it (rename provider, file-operation filters, code action kinds), and the selected project context is honoured (ADR 0105). Every disabled state carries a reason. An unsupported operation is never sent to a server.
3. **Code actions are filtered, never guessed.** An operation asks the server only for its kinds (`only`), keeps the actions whose kind or title matches the table, and proposes the single match at once; several matches are listed. An action that would run a non-allowlisted server command is refused with that reason.
4. **Server commands: allowlist per server name and version, edits for review.** A provider lists the commands it allows with the server name and minimum version (from `serverInfo`, or from the installed package when a server reports none). The client advertises `applyEdit` but always answers `applied: false`. While an allowlisted command it ran is in flight (60 s, plus 2 s after the answer), an edit the server sends back becomes a semantic proposal reviewed through ADR 0105. Every other `applyEdit` is dropped and counted.
5. **File and folder moves** ask every running server whose file-operation filters match for `willRenameFiles`, merge the edits, append the move as a resource operation, and propose the whole change for review. A server that does not take part gets no request; the move is still offered as a plain move elsewhere.
6. **Analysis hosts: not adopted now.** The package asks for a Roslyn- or JDT-based host for operations LSP cannot express. csharp-ls and JDT LS are already Roslyn and JDT based, and expose most of those operations as code actions. A separate host (for example a Roslyn workspace process for change signature and safe delete in .NET, the most likely first slice) adds a .NET runtime dependency, a new supervised process and protocol, and licence review (Roslyn is MIT). It is deferred to an owner decision with measurements; until then those operations are listed as unsupported. *Owner decision (2026-12-22):* plan a .NET analysis host, consolidated with the P4-020 Roslyn investigation (D-5) into one .NET intelligence architecture proposal ([ADR 0108](./0108-dotnet-intelligence-architecture.md), proposed); no new executable, process boundary or host is built without separate approval, and unsupported operations stay unavailable meanwhile.

## Consequences

- Refactoring support grows by editing a provider table, not the core. Server upgrades that rename actions show up as the real-server tests failing, not as wrong edits.
- Nothing a server command does reaches disk or buffers without review; a server that edits files itself (not through `applyEdit`) is outside this guarantee and is not allowlisted.
- Dialog-driven code actions (csharp-ls extract interface, for example) run with the server's defaults; Sorite shows no server dialogs.
- `didRenameFiles` is not yet sent after a move is committed; servers notice the change from file watching.

## Alternatives considered

- **Offer every code action under a generic Refactor menu only.** Kept (the existing Refactor list), but it cannot drive named commands, keyboard shortcuts or disabled-state explanations.
- **Apply `applyEdit` directly when an allowlisted command is running.** Rejected: every refactoring goes through one review and commit path (ADR 0058, 0105).
- **Text-based fallbacks for unsupported operations.** Rejected: no Sorite-written analysers; textual changes stay limited to Replace in Files and are labelled.
