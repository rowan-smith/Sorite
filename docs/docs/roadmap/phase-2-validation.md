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
| 002 | Persistent trust and revocation | Done |
| 003 | Owned process lifecycle | Done |
| 004 | Bounded LSP and AI transport | Done |

### 001: Safe persistence and external changes

- **Commit:** `phase2(001): secure document persistence` (parent `2bbaa5e`).
- **Paths:** `crates/ide-core/src/fsio.rs` (new), `documents.rs`, `session.rs`, `config.rs`, `commands.rs`; `crates/ide-core/tests/session.rs`; `apps/desktop/src/app.rs`; root and `ide-core` `Cargo.toml`; docs: lifecycle, security, text, limitations, dependencies, [ADR 0010](../adr/0010-safe-document-persistence.md).
- **Delivered:** single bounded no-follow reader for open, reload and compare; pinned save targets with link and parent-swap refusal; exclusive random temp files, permission and owner preservation (fail closed); Linux atomic exchange with verify-and-swap-back, portable recheck-and-rename elsewhere, no-clobber creation; content fingerprints with deleted, modified, replaced and inaccessible states; overwrite limited to an acknowledged version; failed reload leaves buffer and history intact; saved only for the written revision. Desktop: conflict dialog (overwrite that version, compare, reload, Save As), reload confirmation, compare view, **Save As…** command (Ctrl+Shift+S). Config and trust files now use the exclusive-temp atomic writer.
- **Tests:** 18 `fsio` unit tests (tiny injected limits, growth and replacement during read, `/dev/null`, FIFO, links, same-length same-mtime edit, planted temp-name link, target and parent swaps, permissions, injected publish failure and race, stale acknowledgement, no-clobber creation); 7 new session tests (stale acknowledgement, deleted vs inaccessible, failed reload keeps buffer and undo, CRLF+BOM round trip, Save As, compare, link-opened file pinned); desktop `compare_summary` test.
- **Commands (Linux x86_64, rustc/cargo 1.97.0, Node 22.23.5):** `cargo fmt --all -- --check` passed; `cargo clippy --workspace --all-targets --locked -- -D warnings` passed; `cargo test --workspace --locked` passed (ide-core 39 unit, session 18 passed and 1 pre-existing ignored, all other crates passing); `npm ci && npm run build` in `docs/` passed (one pre-existing CSS minifier warning).
- **Cross-platform:** `fsio.rs` compiled and passed `clippy -D warnings` (including tests) for `x86_64-pc-windows-gnu`, `x86_64-apple-darwin` and `x86_64-unknown-freebsd` in an isolated crate; the full workspace cannot be cross-checked here because Tree-sitter needs a target C compiler. Windows and macOS behaviour is **not run**.
- **Unverified:** tests run as root, so permission-denied reads and the fail-closed owner check were not exercised (inaccessible state was tested through a folder replaced by a file). Linux filesystems without `RENAME_EXCHANGE` (fallback path) not exercised. `cargo deny check` not run locally (not installed); CI runs it.
### 002: Persistent trust and revocation

- **Commit:** `phase2(002): persistent trust decisions and revocation`.
- **Paths:** `crates/ide-core/src/trust.rs` (rewritten), `session.rs`, `commands.rs`, `lib.rs`; `crates/ide-core/tests/session.rs`; `apps/desktop/src/app.rs`; docs: security, lifecycle, AI, [ADR 0011](../adr/0011-trust-decisions-and-permission-epochs.md), ADR 0007 note.
- **Delivered:** versioned (v2) per-folder grant/deny store with v1 migration; nearest explicit decision per permission; separate workspace-execution and external-sharing permissions; fail-closed unavailable store that refuses grants and never overwrites the broken file; persist-before-grant, apply-before-persist revoke with a visible error; permission epoch bumped on every change and workspace switch; `Ide::authorize`/`is_authorized`; language-service attach goes through authorisation; late diagnostics from a detached service and stale definition replies are dropped. Desktop: trust confirmation warning, status bar shows explicit/inherited/default/unavailable, Workspace menu and palette commands for sharing, AI preview and running jobs re-check sharing and cancel on revoke.
- **Tests:** 7 trust unit tests (inheritance, child deny/sibling/regrant across reload, independent permissions, v1 migration, corrupt/newer/relative/unknown-field files, unavailable store, write failure); 6 new session tests with the fake language server (parent grant/child deny/restart/sibling/regrant with no process started in the restricted child, link alias, migration and corrupt fail-closed, failed grant vs failed revoke stopping the running server, late results dropped and authorisations invalidated on revoke/regrant/switch, sharing permission); desktop `trust_label` test.
- **Commands (Linux x86_64, rustc 1.97.0):** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` passed (ide-core 44 unit, session 24 passed + 1 pre-existing ignored); docs `npm run build` passed.
- **Unverified / limits:** late-result dropping relies on detaching the document from the service and the epoch; protocol-level per-process generations are task 003/004. The AI cancel path is checked per frame in the desktop and was exercised by type-checking and review, not by an automated UI test. Windows/macOS not run.
### 003: Owned process lifecycle

- **Commit:** `phase2(003): supervised process trees for language servers`.
- **Paths:** new crate `crates/ide-process` (supervisor, platform tree ownership, bounded output, `ide-fake-proc` fixture, tests); `crates/ide-languages/src/lsp/{client,manager}.rs`, `src/bin/fake_lsp.rs`, `tests/lsp_lifecycle.rs`; `crates/ide-core/src/session.rs`, `tests/session.rs`; root `Cargo.toml`/`Cargo.lock`; docs: new process-supervision page, components, lifecycle, lazy-loading, LSP, security, dependencies, [ADR 0012](../adr/0012-process-supervision.md).
- **Delivered:** typed `ProcessSpec` with owner (workspace, provider, generation), no shell, minimal allowlisted environment with secret-named variables dropped, bounded/redacted stderr tail, bounded stdout capture, deadlines, graceful terminate then kill, non-blocking kill/drop, monitor-owned wait/reap, registry with bounded `shutdown`. Unix process groups with `waitid(WNOWAIT)` so the group is never signalled after the root is reaped; Windows job objects (kill-on-close) via `win32job`; unsupported platforms fail closed. LSP clients run under the supervisor; exit status is collected off the UI thread (removed a 100 ms UI-thread sleep loop); hard service limit with idle-only eviction and outstanding requests as leases; non-blocking `stop_all` on workspace switch; bounded `shutdown_all` that kills and reaps trees.
- **Bug found by repeated runs:** the registry entry was removed after the exit report was published, so a caller could see the report while the process was still listed as live (2 of 15 runs). Fixed by leaving the registry first; 30 consecutive runs of the supervisor suite then passed.
- **Tests:** `ide-process`: 4 unit (environment filter, redaction, bounded line tail without newlines, bounded capture) and 11 integration (child and grandchild killed with an unrelated process untouched, drop kills without blocking, SIGTERM then SIGKILL for a TERM-ignoring child, deadline, exit code and waker, 3 MB noisy output, child that never reads stdin, environment, missing program, shutdown of 3 trees and refusal afterwards, portable kill). `ide-languages`: 2 new lifecycle tests (shutdown and stop leave no descendants, including a server that ignores `shutdown`, and no restart after stop; hard limit refuses when every service is in use and evicts only idle ones). `ide-core`: workspace switch returns within 200 ms and the old server is reaped.
- **Commands (Linux x86_64, rustc 1.97.0):** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` passed; supervisor suite 30× and lifecycle suite 10× without failure after the fix; `cargo clippy -p ide-process --all-targets --target {x86_64-pc-windows-gnu, x86_64-apple-darwin, x86_64-unknown-freebsd} -- -D warnings` passed; docs build passed.
- **Unverified / limits:** Windows job objects and macOS/FreeBSD process groups are type-checked only, not run. Descendants that start a new session or break away from the job are not tracked. `cargo deny check` not run locally (new `win32job`/`windows` crates are MIT OR Apache-2.0).

### 004: Bounded LSP and AI transport

- **Commit:** `phase2(004): bounded LSP and AI transport`.
- **Paths:** new `crates/ide-process/src/framing.rs`; `crates/ide-languages/src/lsp/{client,manager,mod}.rs`, `src/bin/fake_lsp.rs`, `tests/lsp_lifecycle.rs`; `crates/ide-ai/src/{lib,openai}.rs`; `apps/desktop/src/app.rs`; docs: LSP and AI architecture pages, [ADR 0013](../adr/0013-bounded-transports.md).
- **Delivered:** shared Content-Length framing that bounds header bytes/count and body size before allocating and rejects missing, duplicate, negative, overflowing or truncated lengths and invalid JSON (connection closed with a structured error). LSP: bounded outbound queue (messages and bytes), bounded pending requests (`Overloaded`), per-server bounded event queue with back-pressure, expired requests completed once with `$/cancelRequest`, unknown response IDs ignored, server requests answered without executing anything, fair round-robin `poll` with a count and 4 ms budget plus repaint when backlog remains. A refused outbound message marks sync lost; the manager restarts the server under a new generation and reopens documents from current text. AI: bounded event queue with a cancel-aware producer, response byte limit, global concurrency limit, terminal outcome stored outside the queue; SSE line (64 KiB) and stream (8 MiB) limits; error body already capped at 16 KiB.
- **Tests:** `ide-process` framing: 3 (CRLF and extra headers in order, every malformed case, deterministic 5,000-input fuzz loop that must not panic or over-allocate). `ide-languages` lifecycle: 5 new (malformed/oversized/truncated/bad-header frames each end the connection and restart; unknown IDs and server requests; flood from one server does not starve another and keeps order; timeout cancels once and pending is bounded; full outbound queue restarts and resynchronises). `ide-ai`: 3 job tests (slow consumer gets everything in order with queue ≤ 4; cancelling a blocked producer; output and concurrency limits) and 3 local-HTTP SSE tests (endless line, endless stream, malformed event and mid-stream cancel).
- **Found while testing:** AI tests share the global running-job counter, so they now run serially within the crate; the cancel test allows one chunk already being handed over when cancel lands.
- **Commands (Linux x86_64, rustc 1.97.0):** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` passed; LSP lifecycle suite 10× and `ide-ai` suite 10× without failure; docs build passed.
- **Unverified / limits:** real network abort of a blocked HTTP read is left to tasks 008/017 (cancel takes effect at the next chunk or read timeout). Desktop UI flood behaviour is covered through the manager, not an end-to-end GUI test.

## Final acceptance

Track real Rust, C# and Python desktop and debugger workflows, mixed workspace, AI-disabled operation, permission and resource safety. Mock providers and controlled HTTP fixtures are valid for deterministic AI testing; real language/debug providers are required for language acceptance. Record verification and remaining limitations here. Performance assessment is advisory, not a CI or release gate.
