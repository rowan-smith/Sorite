# 0041: Advanced language features stay server-backed, revision-bound and reviewed

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0017](./0017-semantic-editor-features.md), [0029](./0029-frontend-roles-after-phase-2-5h.md) and [0033](./0033-capability-and-command-contracts.md); Phase 3 task 012

## Context

Task 012 adds the language features of a full IDE: outline and breadcrumbs, occurrences, folding, inlay hints, semantic tokens, hierarchies, code lenses, sticky scroll, refactorings, imports, snippets and templates, formatting settings, and inspections. Each of them could be done in different places: in the page, in the core, or by imitating the language with text rules. They also bring risks: servers may ask to run commands, answers arrive late, and results can be large.

## Decision

- **The server is the source of meaning.** Every semantic feature is an LSP request, sent only when the server advertises it. Refactorings (extract, inline, change signature, move, safe delete), imports and bulk fixes are the server's code actions, asked for by kind (`refactor.extract`, `source.organizeImports`, `source.fixAll`…) and filtered again on arrival. Sorite never rewrites code by text rules in place of a server.
- **One result per document revision.** The core keeps the last result of each feature with the revision it belongs to; a getter returns it only while the document is still at that revision. Typing cancels requests in flight (existing ticket rules), and the page maps results through its unconfirmed edits. Semantic tokens use deltas against the kept set and fall back to the whole set when a delta does not fit.
- **Edits go through review or one undo step.** Code actions, refactorings and imports become proposals for review, including file creation, rename and deletion as resource transactions (ADR 0032). Completion, snippets, templates and formatting are applied directly as one undo step.
- **No generic command execution.** Commands sent by servers (on code actions, code lenses, completion items) are never run and never sent back with `workspace/executeCommand`. The only exceptions are client-side lens commands that show locations; they are the generic ones in `GENERIC_LENS_COMMANDS` plus those a language provider declares (`client_lens_commands`), and are handled by Sorite.
- **Bounded, lazy scheduling.** Only visible lines are asked for (inlay hints with a 60-line margin, tokens with a 200-line margin). Requests made after a pause wait for the user to stop moving (occurrences 250 ms, outline 400 ms). Lenses resolve one at a time, up to 200 per revision. Every answer is capped (symbols 5,000, tokens 200,000, occurrences 1,000, code actions 200).
- **Presentation is the user's.** Snippet tab stops, templates (`[[template]]`), sticky scroll, per-language indentation (`[language.<id>]`), and inspection levels, profiles and suppressions (`[inspections]`) are settings and page behaviour. Inspection settings decide how a server's diagnostic is shown (error, warning, info, hint or hidden) and never invent diagnostics.

## Consequences

- With a server that offers less, Sorite offers less. The fallbacks are honest: folding and sticky scroll use indentation, and a command reports that the server does not offer the feature.
- Suppressions live in settings, not as comments in source files. Inline suppression comments are language-specific, so they come from the server's quick fixes when it offers them.
- Completion uses the insert range of insert/replace edits (insert mode); replace mode is not offered yet.
- The `sorite.semantic.advanced`, `.inspections` and `.refactor` contracts are now implemented.

## Alternatives considered

- **Tree-sitter or text rules for refactorings and imports.** Faster to show but wrong in cases a server handles (macros, generated code, scoping), and it would duplicate language semantics in the shared core.
- **Running server commands behind a confirmation.** Commands are opaque, and a confirmation cannot tell the user what one will do. The allowlist covers the useful client-side cases.
- **Inspection settings as comments in files.** These are language-specific and change the user's code; settings apply to every language and can be undone.

## Validation

See the 012 section of the [Phase 3 validation ledger](../roadmap/phase-3-validation.md).
