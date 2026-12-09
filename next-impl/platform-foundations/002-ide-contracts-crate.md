# PF-002: The `ide-contracts` crate

**Task identifier:** PF-002. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage A (before Phase 3 013D). **Size:** M (estimate). **Audit recommendations:** R-05. **Decisions:** ADR 0050 (accepted with clarifications).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Create one small leaf crate that owns the vocabulary every contract shares, so that cancellation, identifiers, caller identity, proposals and errors are defined once. Today there are three cancellation types, four proposal types and per-crate error enums (audit D-4, D-5). Phase 3 013D is about to place shared types in `ide-language-api`; they must have a neutral home first or they move twice.

## Prerequisites

- PF-001 complete.
- Must land before Phase 3 013D starts extraction.

## Scope and affected components

- New crate `crates/ide-contracts` (existing crates to inspect first: `ide-text` for `RelPath`-like types and revisions, `ide-vcs/src/provider.rs` and `registry.rs` for the best current provider shape, `ide-toolchains/src/host.rs` for `Host`, `ide-core/src/tickets.rs`, `ide-core/src/background.rs`, `ide-languages/src/lsp` cancellation, `ide-ai/src/edit.rs` and `ide-core/src/transaction.rs` for proposal shapes).
- `Cargo.toml` workspace members; `tools/ci/test-tiers.toml`; `tools/ci/test_selection.py` dependants; the dependency-direction test.
- Documentation: /docs/docs/architecture/platform/interfaces.md (mark types Existing), components.md.

## Architectural changes

- `ide-contracts` depends on the standard library and `serde` only. It sits beside `ide-text` at the bottom of the graph and depends on nothing in the workspace. Every other crate may depend on it; it may depend on none of them.
- It contains types and pure functions only: no threads, no I/O, no registries, no global state. It stays minimal: a type is added only when two crates need it.
- Two modules keep two kinds of type apart (ADR 0050 clarification). `wire`: serialisable contract data. `runtime`: process-local objects that are never serialised (`CancelToken`, a monotonic `Deadline`, `CallContext`). Nothing in `wire` may contain a `runtime` type. The wire forms of cancellation and time are `CancelRequest` (names a ticket) and `TimeBudget` (a duration); a host converts at each process boundary.
- Being in this crate does not make a type a public extension contract. Public contracts are only those listed in the contract table and covered by the digest, and only once an SDK is approved.
- Contents (shapes in interfaces.md): `ExtensionId`, `QualifiedId`, `ContractId`, `ContractVersion`, `VersionRange`, `Origin`, `ProviderHeader`; `CancelToken`, `Deadline`, `Budget`; `Caller`, `AccessClass`, `Sensitivity`, `Scope`; `RootId`, `ResourceId`, `DocumentId`, `ExecutionTarget`, `TargetId`; `Invalidation`, `RegistryKind`; the plain-data `Proposal` with text edits and resource operations; `ContractError`.
- `CONTRACT_DIGEST` and the contract table stay in `ide-extensions`; they now use `ContractId` and `ContractVersion` from this crate.

## Implementation requirements

- Define the types with documentation comments stating invariants (for example: `QualifiedId` grammar, `VersionRange` semantics, `Invalidation` carries identity and never content).
- Validation constructors return `ContractError` or a small local error; no panics on untrusted strings. Identifier length and character set are bounded.
- `CancelToken` is clonable, cheap to check, and supports a child token; it wraps no runtime. Provide conversions from the three existing cancellation types as `From` implementations in the crates that own them, not here.
- `wire` types derive `Debug`, `Clone` and serde; `runtime` types do not implement `Serialize` or `Deserialize`, and `Caller`, `CallContext` and `Authorisation` have no constructor reachable from deserialised data. `#[non_exhaustive]` on enums that will grow by contract version.
- `ResourceId` is a target and a `Place` (workspace root with relative path, loose file token, or application file), as in interfaces.md.
- A semantic-version policy for the crate is written in its module documentation: additions are minor, removals and meaning changes are major, and `CONTRACT_DIGEST` covers the serialised shapes.
- Do not move users yet except where trivial: this package introduces the crate and converts at most one consumer end to end (recommended: `ide-vcs` provider header and cancellation) to prove the shapes.

## Migration and compatibility

- No behaviour change. Existing types remain and convert to the new ones; later packages remove duplicates as they touch each subsystem.
- Wire formats of the session-host protocol do not change in this package.
- Phase 3 013D is amended (with the owner's approval) to build `ide-language-api` on this crate.

## Security and performance requirements

- No `unsafe`. No new third-party dependency beyond `serde`, already in the workspace.
- Identifier parsing is linear and bounded; fuzz or property tests cover it.
- Budget B-9: record clean and incremental build times before and after; the crate must not appear on the typing path (it has no code that runs there).

## Required tests and benchmarks

- Unit and property tests: identifier grammar round trips, version range matching, cancellation propagation to children, serde round trips of every wire type, `Proposal` validation of overlapping edits.
- Dependency test: `ide-contracts` has no workspace dependencies; no crate below `ide-core` depends on `ide-core` (existing test extended).
- Compile-time tests (for example `static_assertions` style or trybuild, without a new dependency if avoidable) that `runtime` types are not serialisable and that no `wire` type contains one.
- Build timing recorded in the ledger.

## Acceptance criteria

- The crate exists with the types in interfaces.md, documented, with tests in the fast tier.
- One consumer uses the shared header and cancellation with behaviour unchanged and its tests passing.
- interfaces.md marks each type Existing or still Proposed accurately.
- Workspace tests, clippy with warnings denied, and both WebView workspaces build.

## Explicit non-goals

- No registries, no traits with behaviour beyond conversions, no service locator.
- No async runtime.
- No wholesale migration of existing types.
- No public extension SDK: this crate is internal until an SDK is approved (licensing decision pending).

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, rust-engineering, property-based-testing.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-002 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(002): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
