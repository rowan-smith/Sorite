# 0050: One leaf crate for shared platform contract types

- Status: Accepted by the owner on 2026-12-10, subject to the clarifications recorded at the end of this record
- Date: 2026-12-09
- Builds on [0001](./0001-rust-workspace-boundaries.md), [0033](./0033-capability-and-command-contracts.md) and [0042](./0042-ecosystem-language-crates.md); audit findings A-5, D-3, D-8; specification: [crate architecture](../architecture/platform/crates.md)

## Context

The leaf crates are independent of each other, and each solved the same small problems alone. Cancellation exists four times (`ide_languages::provider::CancelToken`, `ide_ai::CancelToken`, `ide_vcs::Cancel`, bare flags in `ide-core`). Qualified ids are validated in three places. Contract versions are kept in step between two crates by a test. The core's edit proposals are expressed in LSP types.

ADR 0042 is about to move several of these types into `ide-language-api`. Version control, AI, debugging and extensions need the same types, and an isolated extension or a remote host needs them on the wire.

## Decision

Create **`ide-contracts`**: a leaf crate with no Sorite dependencies, holding types and validation only.

- Contents: qualified, extension and contract ids; contract version and range; the provider header and origin; `CancelToken` and `Deadline`; `Caller`, `AccessClass`, `Sensitivity`, `Scope`; the `Invalidation` enum; the plain-data `Proposal`; `ContractError`; `ExecutionTarget`; `Budget`.
- External dependencies: `serde` and `thiserror` only.
- No registries with behaviour, no I/O, no threads.
- `ide-language-api` (ADR 0042) depends on it and does not redefine these types.
- Leaves adopt it as they are touched; the four cancellation types become one.
- A test over `cargo metadata` enforces that it depends on no Sorite crate.

## Alternatives considered

- **Grow `ide-extensions::contracts`.** Every leaf would depend on manifest parsing and its dependencies to get a cancellation token, and extension loading would own types it only consumes.
- **Broaden `ide-language-api`.** Non-language crates would depend on a language crate.
- **Name it `ide-api`.** "API" suggests the surface extension authors program against, which will be a generated description for the chosen runtime. This crate is the vocabulary that description is generated from.
- **Leave the duplicates.** Works in process; fails as soon as a contract crosses a process, sandbox or network boundary.

## Consequences

- One more crate at the bottom of the graph; every crate above it rebuilds when it changes, so it must stay small and stable.
- Providers written against one contract can be cancelled and identified the same way as any other.
- The types have one serialised form, which is what the contract descriptions for extension authors are generated from.

## Validation

Package PF-002: the crate, the metadata test, adoption by at least `ide-vcs`, `ide-ai` and the language provider contract with unchanged test results, and build-time figures before and after.

## Owner clarifications (2026-12-10)

The owner accepted this record with the following requirements. They are part of the decision.

- `ide-contracts` stays a **minimal leaf crate**: types and pure functions, no workspace dependencies, no behaviour. A type is added only when two crates need it.
- **Process-local runtime objects are distinct from serialisable contract types.** A `CancelToken` and a monotonic `Deadline` are runtime objects: they hold shared state or a clock reading, are valid only inside one process, and are never serialised. Their wire forms are a cancel request that names a ticket and a `TimeBudget` (a duration). A host converts between the two at each process boundary. The crate keeps the two kinds in separate modules (`runtime` and `wire`), and nothing in `wire` may contain a `runtime` type.
- **Internal is not public.** Types in this crate are internal to Sorite. They do not become a stable extension contract by being here. A type is part of a public extension contract only when it is listed in the contract table (`ide-extensions`), versioned, and covered by `CONTRACT_DIGEST`, and only when an SDK has been approved. No stability promise is made to third parties by this record.

## Implementation (PF-002)

`crates/ide-contracts` was added in PF-002 with `serde` as its only dependency (`thiserror` was not needed). `ide-vcs` uses the shared provider header and cancellation token; the AI and language-provider tokens wrap the shared token and share its flag; the contract table and manifest extension ids use the shared validators. The as-built shapes and their differences from the sketches are listed in [interfaces](../architecture/platform/interfaces.md#what-exists-as-built). A test over `cargo metadata` keeps the crate a leaf and keeps library crates off `ide-core`.

## Stage B checkpoint (2026-12-11)

The owner accepted the architecture as delivered in Phase 3A Stage B (see the [Phase 3A validation ledger](../roadmap/phase-3a-validation.md)).
