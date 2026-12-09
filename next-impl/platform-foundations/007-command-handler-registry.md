# PF-007: Command handler registry

**Task identifier:** PF-007. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage B (directly after the 013E checkpoint). **Size:** M (estimate). **Audit recommendations:** R-01, R-07. **Decisions:** ADR 0051, ADR 0053 (accepted with clarifications).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Make commands open. The core already has command metadata and one execution path (`execute_command_in`, Phase 3 005), but handlers are a `match` in the session and a second set of local commands lives in the WebView page. A command contributed by anything other than core code has nowhere to register. First-party commands move to the same registry an extension will use, with no isolation overhead for native handlers.

## Prerequisites

- PF-005 and PF-006 complete.

## Scope and affected components

- `crates/ide-core/src/commands.rs`, `session.rs` (`execute_command_in`, `execute_command`, existing), `keybindings.rs`, `crates/ide-extensions/src/manifest.rs` (command contributions, format 3, existing).
- `apps/desktop-web/src/workbench/commandModel.ts` and the local commands in `App.tsx`; `apps/desktop-web/session-host/src/commands.rs`.
- `apps/desktop` command palette.
- Docs: shared-contracts.md, contracts.md.

## Architectural changes

- A command registry in the core's platform layer: id, metadata (existing `CommandMeta`), access class and sensitivity, enablement expression, origin, and a handler.
- Four handler kinds: `Native` (a function pointer or boxed closure owned by a subsystem, called directly), `Declarative` (a sequence of other commands or a settings change, as manifests allow today), `Frontend` (the core records that a frontend must perform it and emits it as a request; used for pure presentation such as toggling a panel), `Endpoint` (reserved for an executable tier; defined, not implemented).
- Dispatch is one function: look up, check access (PF-005), check enablement, invoke. Unknown ids are a typed error.
- Registration happens at session creation from static tables for first-party code, and at extension activation for manifests. A registration can be removed; removal marks `Invalidation::Registry(Commands)`.

## Implementation requirements

- Implement the registry and convert the existing `match` to registrations, subsystem by subsystem, keeping ids and behaviour.
- Frontend-local commands are registered with the `Frontend` kind so the palette, keybindings and menus are produced from one list; the frontend keeps the implementation.
- Enablement uses the existing `when` expression evaluator against core state; frontend-only state needed by an expression is supplied through a small declared context, not arbitrary keys.
- Duplicate ids are rejected at registration with the origin of both; an extension can never replace a built-in command.
- Per-origin counters: registrations, invocations, denials, failures (bounded).
- The fast tier gains a synthetic second registrant test: a test-only origin registers a command through the public path and is dispatched, denied and removed correctly.

## Migration and compatibility

- Command ids, palette contents, keybindings and menus are unchanged; a snapshot test of the full command list before and after is the oracle.
- The bridge command for running a command is unchanged.
- NF-007 reads this registry for the native palette and menus; Phase 5 P5-014 consumes it.
- Format 3 manifests keep working.

## Security and performance requirements

- Dispatch of a native command is within noise of the previous direct call (budget B-6). Lookup is by interned id.
- No handler runs on the typing or rendering path: typing is not a command dispatch and stays a direct call (invariant I-1).
- Access is checked on every dispatch with the caller's `CallContext`; a command run by another command or by a declarative sequence keeps the originator's restrictions (confused-deputy tests from PF-005 extended to every handler kind). A `Frontend` command cannot carry a privileged class.
- An extension's command cannot shadow, wrap or observe a built-in command.

## Required tests and benchmarks

- Snapshot of the command list; dispatch tests per handler kind; duplicate and shadowing rejection; removal and invalidation.
- Existing command tests in the core, session host and Vitest pass unchanged.
- Micro-benchmark for B-6 with variance.

## Acceptance criteria

- No `match` on command id remains in the session for converted commands; any remainder is listed.
- One list drives palette, keybindings and menus in both frontends.
- Synthetic registrant test passes; B-6 recorded.

## Explicit non-goals

- No command interception or before and after hooks.
- No executable extension commands.
- No menu or keymap redesign (P5-014).

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, rust-engineering, extensions-and-theming, platform-contracts.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-007 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(007): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
