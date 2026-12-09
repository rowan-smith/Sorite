# PF-005: Caller identity and access classification

**Task identifier:** PF-005. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage B (directly after the 013E checkpoint). **Size:** M (estimate). **Audit recommendations:** R-06. **Decisions:** ADR 0053 (accepted with clarifications).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Give every entry into the core a caller and a declared access class, and check them in one place. Today permission checks are scattered and assume the caller is the user's frontend; AI tools carry their own permission model in `ide-ai/src/permission.rs`. Extensions and external agents cannot be admitted safely until the core can tell callers apart (audit D-3, S-2, C-5).

## Prerequisites

- PF-002 complete (`Caller`, `AccessClass`, `Sensitivity`, `Scope`).

## Scope and affected components

- `crates/ide-core/src/trust.rs`, `commands.rs`, `session.rs` (`execute_command_in`, existing), `ai_host.rs`, `ai_tools.rs`, `transaction.rs`, `vcs_ops.rs` (native confirmation flag, existing), `crates/ide-ai/src/permission.rs`.
- `apps/desktop-web/session-host/src/owner.rs` and `apps/desktop-web/src-tauri` (where the user caller is established).
- Docs: shared-contracts.md, security-model.md, /docs/docs/security/.

## Architectural changes

- One function in the core, `access::check(caller, class, sensitivity, scope) -> Result<Authorisation, ContractError>`, is the only place that combines workspace trust, per-root permissions, extension grants, AI grants and the session epoch.
- Five classes: event, query, command, proposal, privileged. Privileged actions always need user confirmation obtained by a frontend outside any web content; the core accepts the confirmation only from the `User` caller path.
- An `Authorisation` is a short-lived value bound to caller, scope and epoch. It is passed to the operation and re-checked at commit for proposals.
- The AI permission model becomes a client of this check, keeping its existing rules (they move, they do not loosen).

## Implementation requirements

- Introduce the module and route these existing entry points through it without changing outcomes: command execution, AI tool calls, AI context collection, proposal application, version-control operations, task and debug launches, network requests (schema download, AI provider).
- Establish the caller at the boundary: frontends construct `Caller::User`; first-party subsystems use `Caller::FirstParty(name)`; the AI host uses `Caller::Agent` with run, provider and model. `Caller::Extension` is defined and denied everything except what PF-013 later grants.
- The trusted host establishes caller, origin and access class at the entry boundary; request data never does (ADR 0053 clarification). Constructors are not reachable from deserialised input, and no bridge command, manifest entry, tool call or protocol message has a caller, origin or class field that is honoured.
- Introduce `CallContext` (origin caller plus delegate chain). Effective authority is the intersection over the chain. Every nested call, delegated command and first-party handler passes the context on unchanged; an API that would start a fresh `FirstParty` context while serving another caller does not exist.
- Explicit elevation: where a first-party subsystem must exceed the originator for a fixed purpose, it uses a named elevation from a table (purpose, what is read or done, what may be returned). A test fails on an elevation not in the table. Each use is audited.
- A user confirmation is bound to the exact operation, caller chain and scope shown, and is consumed once.
- Denials are typed (`ContractError::Denied` with what would allow it) and recorded in a bounded audit log per session with caller, class, target and outcome, without content.
- Write the table of every public entry point with its class and sensitivity as a test fixture; a test fails when a new public command or tool has no classification.

## Migration and compatibility

- Outcomes for the user and for existing AI flows are identical; the existing trust and AI permission tests are the oracle.
- The bridge protocol does not change.
- The egui frontend passes `Caller::User` through the same path.

## Security and performance requirements

- The check is constant time in the number of registered items and extensions (budget B-7) and does no I/O.
- No path bypasses the check: writes reach documents only through proposals or user edits; the AI cannot construct a `User` caller; approvals cannot be granted by a tool call.
- Workspace trust and per-root permissions are enforced in the core, never in a frontend.
- The audit log is bounded and redacted.

## Required tests and benchmarks

- Unit tests of the decision matrix: caller by class by sensitivity by trust state by permission.
- Regression: all existing trust, permission and AI approval tests pass unchanged.
- Negative tests: an agent caller attempting a privileged class is denied; a stale epoch is denied; an extension caller with no grants is denied everything.
- Confused-deputy tests: an agent or extension invoking a first-party command to read or write what it was denied; a declarative command sequence ending in a privileged step; a tool whose handler issues a query on the caller's behalf; a first-party handler serving an extension request.
- Privilege-escalation tests: forged caller, origin or class fields in every untrusted input format; a replayed or reused authorisation or confirmation; a nested call that attempts to drop or replace the context; an authorisation used after the epoch advanced.
- Classification completeness test over the command and tool tables.
- Micro-benchmark for B-7 at 10, 1,000 and 10,000 entries.

## Acceptance criteria

- Every listed entry point goes through the single check; a grep-based test finds no direct use of the old scattered checks outside the module.
- Classification table complete and enforced by test.
- No behaviour change for the user; B-7 recorded.

## Explicit non-goals

- No new permissions offered to users yet (PF-013).
- No extension execution.
- No change to native confirmation dialogs.
- No policy engine or configuration language for permissions.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, security, rust-engineering, platform-contracts.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-005 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(005): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
