---
title: Phase 2 validation
---

# Phase 2 validation

:::note[Planned, not implemented]

Phase 2 extends the existing MVP into a Rust, C# and Python IDE with shared language services, tasks, debugging, deterministic predictive analysis and AI-native capabilities. Baseline: `b9d76b8962d9db1a837315c666db285bd93b5e60`. The temporary implementation queue is operational, not evidence of completed functionality.

:::

## Evidence log

Append one concise entry per task: ID, changed paths, commit subject or SHA, requirement coverage, commands and actual results, environment and tools, unverified cases and blockers. Do not record secrets or raw logs.

| Task | Scope | Status |
|---|---|---|
| 001 | Safe persistence and external changes | Done |

### 001: Safe persistence and external changes

- **Commit:** `phase2(001): secure document persistence` (parent `2bbaa5e`).
- **Paths:** `crates/ide-core/src/fsio.rs` (new), `documents.rs`, `session.rs`, `config.rs`, `commands.rs`; `crates/ide-core/tests/session.rs`; `apps/desktop/src/app.rs`; root and `ide-core` `Cargo.toml`; docs: lifecycle, security, text, limitations, dependencies, [ADR 0010](../adr/0010-safe-document-persistence.md).
- **Delivered:** single bounded no-follow reader for open, reload and compare; pinned save targets with link and parent-swap refusal; exclusive random temp files, permission and owner preservation (fail closed); Linux atomic exchange with verify-and-swap-back, portable recheck-and-rename elsewhere, no-clobber creation; content fingerprints with deleted, modified, replaced and inaccessible states; overwrite limited to an acknowledged version; failed reload leaves buffer and history intact; saved only for the written revision. Desktop: conflict dialog (overwrite that version, compare, reload, Save As), reload confirmation, compare view, **Save As…** command (Ctrl+Shift+S). Config and trust files now use the exclusive-temp atomic writer.
- **Tests:** 18 `fsio` unit tests (tiny injected limits, growth and replacement during read, `/dev/null`, FIFO, links, same-length same-mtime edit, planted temp-name link, target and parent swaps, permissions, injected publish failure and race, stale acknowledgement, no-clobber creation); 7 new session tests (stale acknowledgement, deleted vs inaccessible, failed reload keeps buffer and undo, CRLF+BOM round trip, Save As, compare, link-opened file pinned); desktop `compare_summary` test.
- **Commands (Linux x86_64, rustc/cargo 1.97.0, Node 22.23.5):** `cargo fmt --all -- --check` passed; `cargo clippy --workspace --all-targets --locked -- -D warnings` passed; `cargo test --workspace --locked` passed (ide-core 39 unit, session 18 passed and 1 pre-existing ignored, all other crates passing); `npm ci && npm run build` in `docs/` passed (one pre-existing CSS minifier warning).
- **Cross-platform:** `fsio.rs` compiled and passed `clippy -D warnings` (including tests) for `x86_64-pc-windows-gnu`, `x86_64-apple-darwin` and `x86_64-unknown-freebsd` in an isolated crate; the full workspace cannot be cross-checked here because Tree-sitter needs a target C compiler. Windows and macOS behaviour is **not run**.
- **Unverified:** tests run as root, so permission-denied reads and the fail-closed owner check were not exercised (inaccessible state was tested through a folder replaced by a file). Linux filesystems without `RENAME_EXCHANGE` (fallback path) not exercised. `cargo deny check` not run locally (not installed); CI runs it.

## Final acceptance

Track real Rust, C# and Python desktop and debugger workflows, mixed workspace, AI-disabled operation, permission and resource safety. Mock providers and controlled HTTP fixtures are valid for deterministic AI testing; real language/debug providers are required for language acceptance. Record verification and remaining limitations here. Performance assessment is advisory, not a CI or release gate.
