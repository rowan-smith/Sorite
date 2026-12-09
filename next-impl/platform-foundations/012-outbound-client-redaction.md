# PF-012: One outbound client and one redaction module

**Task identifier:** PF-012. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage C (before Phase 3 018). **Size:** M (estimate). **Audit recommendations:** R-18. **Decisions:** ADR 0053 (accepted with clarifications).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Put every network request and every secret-masking decision in one place each. The workspace has separate HTTP clients (`ide-ai/src/http.rs`, `ide-schemas/src/fetch.rs`, and the toolchain downloads of Phase 3 013C) and at least two redaction implementations (`ide-ai/src/context.rs` `redact`, `ide-process/src/output.rs` `redact`, plus version-control error redaction). Exfiltration controls and proxy, certificate and size policy cannot be reasoned about while they are duplicated (audit S-6, S-7).

## Prerequisites

- PF-005 complete; Phase 3 013C complete (it adds the third client).

## Scope and affected components

- `crates/ide-ai/src/http.rs`, `endpoint.rs`; `crates/ide-schemas/src/fetch.rs`; the download code added by 013C in `ide-toolchains`; `crates/ide-process/src/output.rs`; `crates/ide-ai/src/context.rs`; `crates/ide-vcs` error redaction.
- Both `deny.toml` files and /docs/docs/development/dependencies.md.
- Docs: security-model.md, /docs/docs/security/.

## Architectural changes

- One outbound module (in `ide-process` or a sibling module, not a new crate unless the dependency graph requires it; decide by inspection and record why): a request names its purpose, caller, destination policy, size and time limits, and whether a response may be cached. It applies proxy and certificate policy once.
- Every request passes the access check with the privileged or command class appropriate to its purpose; the destination must match what the user consented to for that purpose (AI provider endpoint, schema source, toolchain source).
- One redaction module with a single rule set and tests; callers choose a profile (log, model context, user interface) but not their own patterns.
- A per-session outbound log: purpose, caller, host, bytes, outcome. No bodies.

## Implementation requirements

- Move the three clients onto the one module without changing endpoints, headers or behaviour; delete the duplicates.
- Enforce: HTTPS only unless the user configured a local endpoint explicitly; redirect limits and no cross-host redirect carrying credentials; response size and time limits; no ambient credentials; URL userinfo never logged.
- Merge the redaction rules; the merged set must be a superset of each existing set, proven by running each old test suite against it.
- Redaction is applied at boundaries: process output shown or logged, text entering model context, error messages crossing to a frontend.
- State plainly in documentation what redaction cannot do (it is pattern-based and is not a guarantee).

## Migration and compatibility

- No user-visible change. Settings keys for endpoints and proxies unchanged.
- Lockfiles for all three workspaces committed if dependencies change.

## Security and performance requirements

- No request can be made by code that bypasses the module: a test greps for client construction outside it, and `deny.toml` bans a second HTTP client crate.
- An agent or extension caller cannot name an arbitrary destination; destinations come from consented configuration.
- Redaction is linear in input and bounded; it does not run on the typing path.
- No new dependency without the licence, maintenance and size review.

## Required tests and benchmarks

- Each prior client's tests pass against the single module; hostile server tests (oversized body, slow body, redirect to another host, invalid certificate).
- Union redaction suite; property test that redaction is idempotent.
- Bypass detection tests.

## Acceptance criteria

- One client and one redaction module remain; duplicates deleted.
- Outbound log visible in diagnostics.
- Security tests pass on three operating systems.

## Explicit non-goals

- No telemetry, no update checks, no extension registry.
- No data-loss-prevention claims beyond pattern redaction.
- No change to AI provider protocols.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: security, rust-engineering, architecture.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-012 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(012): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
