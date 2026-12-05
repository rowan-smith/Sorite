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
