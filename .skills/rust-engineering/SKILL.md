---
name: rust-engineering
description: Implement, refactor or review Rust code.
---
# rust engineering

- Inspect surrounding code, workspace layout, toolchain and conventions; do not assume an existing crate or runtime. Keep changes focused and idiomatic.
- Prefer safe Rust, clear ownership, borrowed data where practical, explicit error types and simple APIs. Avoid unnecessary clones, allocations, locks and dynamic dispatch; measure before optimizing.
- Use async for appropriate I/O and bounded concurrency for background work. Keep expensive work off the UI thread; make long operations cancellable. Do not hold blocking locks across await.
- Justify dependencies, unsafe code and public API changes. For unsafe code document invariants and add targeted tests; review dependency licensing and security.
- Handle recoverable errors without panics; do not swallow failures. Add regression tests and maintain compatibility where required.
- Run applicable cargo fmt --check, cargo clippy and cargo test commands using the actual workspace configuration; report exact commands, failures and omissions. Update relevant docs under /docs/docs/.
- Shared vocabulary (ids, versions, cancellation, deadlines, caller, access class, invalidation, proposal, contract error, execution target) lives in `ide-contracts` once that crate exists (PF-002); do not define a new cancellation, proposal or id type elsewhere. Until then, reuse the nearest existing type and note it for migration.
- A new feature in `ide-core` is a subsystem that owns its fields and takes a narrow context; do not add fields or `match` arms to `Ide`, do not import one subsystem from another, and spawn background work on the bounded pool, never a per-feature thread.
- Contract types are owned, serialisable data with documented bounds. Enums that grow by contract version are `#[non_exhaustive]`. Workspace locations are a root id and a relative path, never an absolute path.
