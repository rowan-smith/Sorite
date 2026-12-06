---
title: Phase 2 validation
---

# Phase 2 validation

:::note[Implemented on Linux]

Phase 2 extends the MVP into a Rust, C# and Python IDE with shared language services, tasks, debugging, deterministic predictive analysis and AI-native capabilities. Baseline: `b9d76b8962d9db1a837315c666db285bd93b5e60`. Every task below has an entry; the [final acceptance](#final-acceptance) maps the requirement areas to their evidence, with real tools verified on Linux only.

:::

## Evidence log

Commit SHAs below were renumbered when the branch history was rewritten on 2026-12-06 (contents unchanged); the linked CI runs show the earlier SHAs.

Append one concise entry per task: ID, changed paths, commit subject or SHA, requirement coverage, commands and actual results, environment and tools, unverified cases and blockers. Do not record secrets or raw logs.

| Task | Scope | Status |
|---|---|---|
| 001 | Safe persistence and external changes | Done |
| 002 | Persistent trust and revocation | Done |
| 003 | Owned process lifecycle | Done |
| 004 | Bounded LSP and AI transport | Done |
| 005 | Revision-safe asynchronous core | Done |
| 004 (corrections) | Transport accounting, wakeups and completion | Done |
| 006 | Tiered CI | Done (first Actions run: see entry) |
| 007 | Versioned language architecture | Done |
| 008 | AI host boundary and permissions | Done |
| — | Cross-platform fixes found by the first extended CI runs | Done (second re-run pending) |
| 009 | Editor workflows and shared transaction engine | Done |
| 010 | Semantic editor features | Done |
| 011 | Shared task execution and terminal | Done |
| 012 | Rust vertical slice | Done |
| 013 | .NET and C# vertical slice | Done |
| 014 | Python vertical slice | Done |
| 015 | Shared debugger and three real adapters | Done |
| 016 | Deterministic predictive debugging | Done |
| 017 | Model adapters and shared context engine | Done |
| 018 | Chat, ghost text and reviewable editing | Done |
| 019 | Typed tools, bounded agent and debugger assistance | Done |
| 020 | Polyglot verification and delivery | Done (see [final acceptance](#final-acceptance)) |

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

### 005: Revision-safe asynchronous core

- **Commit:** `phase2(005): revision-safe asynchronous core`.
- **Paths:** `crates/ide-text/src/{document,position,lib}.rs`; `crates/ide-languages/src/{syntax,syntax_service,lib}.rs`, `src/lsp/{client,manager}.rs`, `src/bin/fake_lsp.rs`, `tests/lsp_lifecycle.rs`; `crates/ide-core/src/{background,tickets,session,documents,workspace,lib}.rs`, `Cargo.toml`, `tests/{session,async_core}.rs`; `apps/desktop/src/{app,explorer}.rs`; `tools/perf/src/main.rs`; docs: lifecycle, text, LSP, languages, lazy loading, architecture overview, performance, testing, [ADR 0014](../adr/0014-revision-safe-async-core.md).
- **Delivered:** request tickets (id, epoch, document, revision, service generation, kind, caret) checked on consumption and cancelled on edit, caret move, close, workspace/trust change and restart; strict UTF-16 conversion (invalid positions dropped), UTF-16-only negotiation (other encodings refused), unversioned diagnostics cleared on edit, LSP version exhaustion handled by reopen at 0. Bounded file pool for open, reload, save, external-change probes and directory listings, with cancellation on close and workspace switch; async open/reload/save/expand with loading and error state; saves serialise a snapshot on the worker, edits during a save stay dirty and the fingerprint is the written content. Syntax worker owns parsers and trees (grammar compiled there), applies only contiguous edits, abandons superseded parses, bounds edits, window and spans, keeps one result per document; the UI maps older highlights through recent edits or hides them. Language-server processes start on the connection thread. Desktop uses the async paths, no longer parses or reads directories while drawing, and no longer clones the buffer every frame in the Compare dialog.
- **Tests:** `ide-text` 3 new (strict conversion, edits during async save, reload from decoded document). `ide-languages` 4 syntax-worker tests (incremental equals fresh, skipped revision forces full parse, window/span bounds, closed/large documents) and 1 lifecycle test (unoffered position encoding refused); missing-server test updated to the asynchronous contract. `ide-core`: 1 ticket unit test and 8 integration tests in `async_core.rs` (delayed definition dropped after edit, caret move, restart and close/reopen; save while typing; stale reload and open after workspace switch; no waiting on a worker held for 1.5 s; bounded jobs; UTF-16 and out-of-range diagnostics plus unversioned clearing; version exhaustion reopen recorded by the fake server; 20 rounds of rapid workspace switching); session tests updated to wait for the worker, and the deferred-reparse test replaced by one checking that incremental results equal a fresh parse.
- **Flood fairness:** covered by the task 004 lifecycle test; not repeated here.
- **Commands (Linux x86_64, rustc 1.97.0):** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` passed; `ide-core` integration suites 8× and `ide-languages` 5× without failure; docs build passed.
- **Unverified / limits:** opening a workspace still reads its root directory synchronously, and Compare reads the disk version synchronously. Close/quit saves stay synchronous by design. Reload still copies the new text once for the language-server change. Typing and open latency were not re-measured (advisory). Desktop behaviour checked by build only, no GUI run.

### 004 corrections

- **Commit:** `phase2(004): corrective transport accounting and completion` (after 005).
- **Paths:** new `crates/ide-languages/src/lsp/inbox.rs`; `src/lsp/{client,manager,mod}.rs`, `src/syntax_service.rs`, `src/bin/fake_lsp.rs`, `tests/lsp_lifecycle.rs`; `crates/ide-process/src/framing.rs` (header and body reads split so the body is read only after a reservation); docs: LSP architecture, [ADR 0013](../adr/0013-bounded-transports.md). ADR 0013 and its bounded architecture are kept.
- **Delivered:** a per-connection inbox with byte reservations against a per-connection budget (128 MiB) and a shared application budget (256 MiB). Each reservation is `body × 3 + 512` bytes, taken before the body is read, held while the event is queued and released when it is handled, cancelled, retired or dropped. Request deadlines are now part of `next_deadline`. Events are published, then the waker runs, and blocked readers wake on cancellation. Exit, start failure and protocol errors use an out-of-band terminal slot. Every accepted definition request completes exactly once, through a single `retire` path at every kill site (restart, stop, stop deadline, sync loss, init failure or timeout, encoding refusal) and a manager outbox for completions produced outside `poll`. Each generation has its own inbox, so late answers from replaced servers cannot be read. Definition and diagnostics are decoded on the reader thread, and the poll budget is documented as cooperative, not a frame-time guarantee.
- **Tests:** 5 inbox unit tests with tiny injected limits: shared budget exhausted across two connections and released on drop; over-budget message refused rather than waited for; cancel releases queued events and wakes a blocked reader; terminal visible while the queue is full; wakeup follows publication (the waker asserts that the event is already queued). 5 new lifecycle tests: inbound bytes bounded across two flooding services (application budget 8 KiB, connection 6 KiB) and back to zero after stop; a `kill -9`ed server seen while its queue is full, with its memory released; timeout delivered at the scheduled wakeup after a single sleep, without polling; exactly-once completion across cancel (twice), overload refusal, timeout, restart, disconnection, stop and shutdown; a late answer from a replaced server is never delivered. The resynchronisation test now edits the canonical document, makes the server stop reading once, and checks from the replacement server's recorded input that its `didOpen` carries the latest text and version.
- **Found while testing:** a syntax-worker race could store a result for a document closed during parsing (an intermittent test failure). Results are now kept only for a live, unchanged mailbox, and 30 consecutive runs passed. Two test helpers dropped events that arrived in the same poll as `Ready`, which made the flood and exactly-once tests intermittent. They now keep every event.
- **Commands (Linux x86_64, rustc 1.97.0):** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed (`ide-languages` 25 unit, lifecycle 20); the lifecycle suite passed 10× in a row after the helper fixes; docs build passed.
- **Unverified / limits:** the byte cost is an estimate of decoded size, not measured allocation. The terminal-under-saturation test uses Unix `kill -9`; other platforms rely on the same supervisor exit hook but were not run. Network-level AI cancellation remains with tasks 008/017. Incremental UI application of large results is part of the async core (005), and no GUI run was done.

### 006: Tiered CI

- **Commit:** `phase2(006): tiered CI selection`.
- **Paths:** `.github/workflows/ci.yml` (rewritten); new `tools/ci/{selection.py,test_selection.py,test-tiers.toml}`; docs: [CI strategy](../testing/ci-strategy.md#ci-tiers-in-this-repository), getting-started testing page.
- **Delivered:** one workflow with a Plan job, tier jobs and an always-running **CI result** job to make required. Branch pushes run fast checks on affected packages. Draft PRs from this repository add nothing; fork drafts run the fast tier. Ready PRs and merge queues run the deep tier on the merge result, with desktop smoke, a macOS/Windows build and the dependency audit. `main` runs affected fast tests and the desktop smoke. The weekly or manual extended tier adds repeated timing-sensitive suites, full macOS/Windows suites and opt-in real rust-analyzer tests. Packages are selected through transitive path dependencies (including dev, build and target-specific). Shared configuration, workflows, CI tooling and unknown paths select everything, as does an unknown diff range. Integration test files are classified by target in `test-tiers.toml`, and planning fails on an unclassified file. Other properties: cancellation of superseded non-main runs, per-job timeouts, `--locked`, read-only permissions, no secrets, no path filter on `ci.yml`, no performance job.
- **Tests:** 26 rule tests covering branch push, same-repo and fork drafts, ready PR, merge queue, main, schedule, manual (including a refused `none`), unknown event, shared-dependency and member-manifest changes, workflow and selector changes, unknown and force-pushed ranges, docs-only, inert files, mixed code and docs, transitive and dev-dependency dependants, unclassified targets and the exact commands for each tier. The CI result logic was run locally against all-skipped, passing, failed, cancelled and failed-plan inputs.
- **Commands (Linux x86_64, Python 3.13, rustc 1.97.0):** `python3 -m unittest discover -s tools/ci` passed (26). `selection.py test --tier fast` on every package passed in about 8 s, against about 20 s for the whole workspace suite. The workflow parsed as YAML, and a script checked that every job dependency and plan output it references exists and that every job has a timeout. Docs build passed.
- **Unverified / limits:** actionlint was not run, because running a downloaded binary was not permitted in this environment. Branch protection was not changed; a maintainer should require **CI result**. The scheduled tier only starts once the workflow is on `main`. macOS/Windows suites run only in the extended tier until they pass there.
- **First Actions runs:** branch push run 47531045698 passed the fast tier. Manual extended runs 47531632956 and 47532750827 passed on Linux, docs, licences and real toolchains, and failed on macOS and Windows. They exposed real portability bugs, fixed in the commits and the entry below: the macOS `/var` link in test fixtures, a Windows socket reset in an HTTP fixture, Windows directory and same-tick detection, and trust-file loading under a blocked folder.

### 007: Versioned language architecture

- **Commit:** `phase2(007): versioned language provider architecture`.
- **Paths:** new `crates/ide-languages/src/provider/{mod,snapshot,bundled,tests}.rs`; `ide-languages` `language.rs`, `lib.rs`, `Cargo.toml` (adds the existing workspace `toml` dependency); `crates/ide-extensions/src/{manifest,lib}.rs`; `crates/ide-core/src/{session,background,profile,lib}.rs`, `builtin/profiles/rust.toml`, new `tests/languages.rs`; new bundled manifests `extensions/{rust,csharp,python}-language/`; `apps/desktop/src/app.rs`; `tools/ci/{test-tiers.toml,test_selection.py}`; docs: extensions, languages, profiles, [ADR 0015](../adr/0015-language-provider-contracts.md).
- **Delivered:**
  - **Contracts and registry:** qualified provider ids and a provider contract version. UI-free contracts for project discovery (bounded, cancellable snapshot → `ProjectDescriptor`), toolchain status with setup guidance, semantic configuration, tasks (descriptor → typed `Invocation`) and debug (`DebugConfig` → `LaunchPlan`). Prediction and AI context ids are reserved. Every role a provider lacks returns `Unsupported`. Resolution accepts only registered providers that offer the role.
  - **Manifest format 2:** adds `requires`, `providers`, `provider_contract` and typed bounded settings. Format 1 loads unchanged; format 2 fields in format 1 are refused. Extensions with missing dependencies wait and activate when the dependency does.
  - **Bundled languages:** Rust, C# and Python are separate bundled extensions. Rust moved out of the built-ins and its language server now comes from `axiom.rust/rust-analyzer`; JS/TS stay built in.
  - **Enable and disable:** enabling or disabling re-detects open documents, stops services no language uses, unregisters settings and re-runs discovery, with no restart.
  - **Discovery:** lazy (`request_projects`), on the background pool, names and ≤256 KiB manifests only, with per-provider error and panic isolation.
  - **Desktop:** the hard-coded root marker list is replaced by provider markers.
  - **Profiles:** the Rust profile no longer limits language servers.
- **Tests:**
  - **Providers (11 unit):** id validation; resolution of unknown, wrong-role and non-id references; duplicate registration; explicit absence; mixed Rust/C#/Python discovery that skips `target`, `bin` and `node_modules` and never runs `setup.py`; snapshot truncation, depth limit and links not followed; cancellation; error and panic isolation; root lookup with suffix markers and its depth bound; `PATH` lookup that ignores relative entries, with missing-toolchain guidance.
  - **Manifests (3 new) and dependencies (1 new):** format 1 loads into the format 2 model; format 2 fields are refused in format 1; bad provider ids, roles, contract version, self, duplicate or invalid dependencies and out-of-range settings are rejected; dependency activation follows toggles.
  - **Core `languages.rs` (6, fast tier):** bundled languages toggle independently, including highlighting removed and restored without a restart; disabling a fake-provider language stops its fake server and re-enabling restarts it on demand; invalid references, a newer contract and a `.rs` conflict are reported while a valid language still loads; lazy mixed discovery with a panicking fake provider isolated, no service started and re-discovery after a disable; root lookup follows active providers; a dependant waits and its settings disappear and return.
- **Commands (Linux x86_64, rustc 1.97.0, Python 3.13):** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed (`ide-languages` 35 unit, `ide-extensions` 12, `ide-core` `languages` 6; all other suites unchanged and passing). `languages.rs` passed 5× in a row. `python3 -m unittest discover -s tools/ci` passed (26), and `selection.py check-tiers` confirms the new target is classified. Docs build passed.
- **Unverified / limits:** toolchain versions, task lists, debug plans, prediction and AI context have contracts only; bundled providers return `Unsupported` until tasks 011 to 019. Targets are package-level, read statically. Grammar token-class overrides are not in format 2. Root lookup for a file given on the command line still checks up to 8 folders on the UI thread when it opens. Desktop behaviour was checked by build only. macOS/Windows not run for this task.

### 008: AI host boundary

- **Commit:** `phase2(008): AI host boundary, grants and scheduler`.
- **Paths:** new `crates/ide-ai/src/{endpoint,host,permission,registry,service}.rs` and `tests/{service,transport}.rs`; `ide-ai` `lib.rs`, `openai.rs`; `crates/ide-core/src/{ai_host,config,session,lib}.rs`, `Cargo.toml` (adds `ide-ai`), new `tests/ai.rs`; `apps/desktop/src/app.rs`; `tools/ci/test-tiers.toml`; docs: [ADR 0008](../adr/0008-ai-boundary.md#amendment-phase-2-task-008) amendment, ADR 0001, architecture overview, [AI](../architecture/ai.md), security, running, limitations.
- **Delivered:**
  - **Boundary:** `ide-ai` defines `AiHost` (scope, sharing check, context as data); `ide-core` implements it from its documents, trust and permission epoch. No reverse or UI dependency.
  - **Registry:** validated provider and model ids, per-purpose routes (chat, inline, edit, agent), model limits, lazy clients, a generation that makes old previews stale, and no fallback. Global `[ai]` settings with several providers and routes; the single-provider form still works.
  - **Switch:** View → AI Enabled, saved globally. Off cancels jobs and refuses new requests before any network use. Nothing connects at startup.
  - **Grants:** bound to folder and epoch, route, endpoint, operation, path scope and expiry. Send is a single-use grant. Debugger state, tool execution and file writes cannot be granted. Scoped grants for a future automatic-completion opt-in exist.
  - **Revalidation:** send re-checks switch, generation, sharing and scope; polling cancels on any sharing, trust or folder change.
  - **Endpoints and secrets:** HTTPS for remote hosts, HTTP only for loopback; credentials, queries and fragments in URLs are refused; redirects are not followed. Keys are redacted in `Debug`, scrubbed from errors and absent from the bounded audit log.
  - **Scheduler:** interactive and background limits, bounded queue, total deadline, bounded events and output, one retry with backoff only before any output.
  - **Transport stop:** one HTTP agent per request; cancel shuts it down, ending blocked reads at once.
  - **Desktop:** Explain Selection now goes through `AiService` with the same exact preview.
- **Tests:**
  - **`ide-ai` service (8, fast):** lazy client creation; model switch invalidates previews, no fallback; switch cancels and refuses; revoked sharing and new epoch cancel and block delivery; grant scope, expiry and non-grantable operations; model output cannot create grants and audit holds no content; scheduler queue bound and total deadline; retries only before output.
  - **`ide-ai` transport (5, fast), local HTTP servers:** cancel closes a stalled stream at once; cancel stops a server that never answers; a silent server hits the bounded response timeout; redirects are refused so the key never moves; secrets are scrubbed. Disabling the cancel hook made both cancellation tests fail, so they detect the regression.
  - **Endpoint (3 unit), settings (2 new unit):** HTTPS/loopback rules, refused credentials without echo, redaction; multi-provider routes with no implicit fallback; unsafe endpoints and bad routes refused at load.
  - **`ide-core` `ai.rs` (6, fast), real `Ide` host:** host answers from core state and closes when sharing is denied; no workspace shares nothing; revoking sharing cancels a running request and the provider sees the cancel; switching folder cancels running work and makes a prepared request stale; the switch cancels and blocks; editing continues while a request runs.
- **Commands (Linux x86_64, rustc 1.97.0):** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed. The `ide-ai` service and transport suites and `ide-core` `ai.rs` each passed 5× in a row. `selection.py check-tiers` passed. Docs build passed.
- **Unverified / limits:** not run against hosted providers; keychain storage is task 017 and the automatic-completion opt-in UI and persistence are task 018. Desktop wiring was checked by build only. macOS/Windows not run for this task. The responsiveness test checks that edits apply while a request runs; it has no timing threshold.

### Cross-platform fixes from extended CI

- **Commit:** `phase2: fix Windows and macOS failures found by extended CI`.
- **Paths:** `crates/ide-core/src/{fsio,trust}.rs`, `tests/async_core.rs`; `.github/workflows/ci.yml`.
- **Fixed:**
  - **Windows, directories:** opening a folder as a file fails with "access denied" there. It is now reported as a folder, as on Unix.
  - **Windows, quick same-size edits:** an edit could share the previous write's timestamp. The poller now re-checks content for 2 s after a modification instead of trusting the metadata ("racily clean"). Settled files are still polled by metadata only.
  - **Windows, trust file:** a trust file under a path whose parent is a file loaded as empty instead of failing closed. It now fails closed.
  - **macOS:** the `async_core` fixture now uses canonical paths (`/var` → `/private/var`).
  - **CI:** macOS and Windows tests run with `--no-fail-fast`, so one failure no longer hides the rest.
- **Tests:** new `same_size_edit_with_restored_timestamp_right_after_reading_is_detected` and `settled_files_are_polled_by_metadata_only`. With ctime disabled to imitate Windows, the first test fails without the racy check and passes with it. One probe test now expects `Deleted` on Windows, where a path under a replaced folder is "not found" rather than unreachable; Unix still expects `Inaccessible`.
- **Commands (Linux):** fmt, clippy and `cargo test --workspace --offline` passed; `python3 -m unittest discover -s tools/ci` passed (26).
- **Re-run 47534570340 (extended):** Linux, docs, licences and real toolchains passed. With `--no-fail-fast` each other platform showed one remaining failure. All earlier ones were gone.
  - **Windows:** `deleted_and_inaccessible_files_are_distinguished` hit the same "not found" semantics. The test now expects `DeletedOnDisk` there.
  - **macOS:** `the_scheduler_queues_bounds_and_enforces_the_total_deadline` exposed a real race. A user's cancel could be reported as "took too long" when the deadline passed before the job reported back. `AiService::cancel` now clears the job's deadline. The new test `a_cancel_is_reported_as_cancelled_even_after_the_deadline` fails without the fix and passes with it.
- **Second extended run 47536264087 (at `d610e32`):** Linux, macOS, docs, licences and real toolchains passed. Windows had one failure: `inbound_memory_is_bounded_across_services_and_fully_released` timed out waiting for 3,000 flooded messages.
  - **Cause (test, not product):** reproduced locally by pinning the test to one CPU (`taskset -c 0`), where it failed 28 of 30 times. At the timeout 2,994 messages had arrived, the shared budget was back to 0 and nothing was queued. The 6 missing ones had been delivered while the helper waited for the second server to start, and the helper discarded them uncounted.
  - **Fix:** `poll_until_ready` now returns the flood messages it saw and the test counts them. The memory bound and full-release assertions are unchanged. After the fix: 0 of 30 single-CPU runs and 0 of 20 full-suite runs failed.

### 009: Editor workflows and shared transaction engine

- **Commit:** `phase2(009): editor workflows and shared transaction engine`.
- **Paths:**
  - `ide-text`: new `grapheme.rs`; `editing.rs`, `movement.rs`, `lib.rs`; adds `unicode-segmentation`.
  - `ide-core`: new `transaction.rs`, `fileops.rs`, `recovery.rs`, `search.rs`, `keybindings.rs`; `session.rs`, `background.rs`, `config.rs`, `commands.rs`, `documents.rs`, `fsio.rs`, `workspace.rs`. New `tests/{transactions,files,search}.rs`, all in the fast tier.
  - Desktop: new `workflows.rs` and `ui_tests.rs`; `app.rs`, `explorer.rs`, `editor.rs`, `main.rs`. Adds `rfd`, plus `egui_kittest` as a dev dependency.
  - Docs: new [ADR 0016](../adr/0016-shared-edit-transactions.md); [lifecycle](../architecture/lifecycle.md#creating-renaming-and-deleting-files) (files, recovery, search), [text](../architecture/text.md), running, limitations, dependencies.
- **Delivered:**
  - **Transaction engine:** `EditProposal` with document, disk-file and new-file targets, char/UTF-16/line ranges and expected text. Preflight covers the whole proposal before any change: scope, symbolic links, special files, ranges, overlaps, revisions, disk versions and existing new files. Apply goes to buffers only, in descending order, one undo group per document, and never auto-saves. Partial acceptance re-validates. Rebase happens only when expected text still matches. A bounded journal undoes a whole change set and refuses if any document changed since. `save_transaction` reports per file. `proposal_from_lsp` converts `WorkspaceEdit`, checking versions and refusing resource operations.
  - **Review UI:** per-file and per-edit checkboxes with removed and added lines, then **Apply selected**. Used by Replace in Files now and meant for LSP and AI.
  - **Files:**
    - Untitled **New File**. **New File…**, **New Folder…**, **Rename…** and **Delete…** from the explorer, run on the file pool.
    - Rename and create are no-clobber; rename uses `renameat2(NOREPLACE)` on Linux. Delete never follows links. Plain names inside the folder only.
    - Rename moves open documents with their unsaved text, undo history and language registration.
    - Delete confirms, with a second warning for unsaved changes.
    - **Browse…** native pickers (`rfd`, MIT, xdg-portal only on Linux).
  - **Recovery:** debounced private snapshots in the user config directory carrying workspace, path and base-version metadata. Bounded at 64 entries, 16 MiB each and 14 days. Removed on save, discard or undo to the saved text; kept after a crash. Recovery never writes to disk: the copy opens as unsaved changes when the base still matches, otherwise as an untitled buffer with a warning.
  - **Search:**
    - Find and replace in the document (literal or regex, case, whole word). Replace All is one undo step.
    - Bounded, cancellable Find in Files on the file pool: it reuses the explorer's exclusions, never follows links, and skips binary and non-UTF-8 files. Superseded results are dropped.
    - Replace in Files goes through the review dialog with expected-text checks.
    - Fuzzy quick open and go to `line[:column]`.
  - **Editing:** grapheme-aware Left/Right, Backspace and Delete (ZWJ, flags, combining marks, clusters across rope chunks); vertical moves snap to clusters. Auto-close and auto-indent are opt-out under `[editor]`, and each is one undo step.
  - **Keyboard:** 19 default shortcuts are remappable under `[keybindings]`, with warnings for unknown commands and bad or duplicate chords. Menus and the palette show the active chord. Quick open, palette and dialogs work by keyboard, and the find and search fields have accessible names.
- **Tests:**
  - **`ide-text` unit:**
    - grapheme (5): combining, emoji, flags, ZWJ, byte/UTF-16 conversions and chunk-spanning clusters.
    - movement (1 new): cluster stepping.
    - editing (new): pairing, wrapping, step-over, pair delete, indent and opt-out.
  - **`ide-core` `transactions.rs` (9):** one undo per document and never saved; any conflict rejects all; links never edited through; unambiguous-only rebase; unsaved text never overridden by disk-based edits; partial acceptance; journal refusal after a later edit; per-file save report without clobbering new files; LSP conversion.
  - **`files.rs` (8):** create/rename/delete scope and no-clobber; rename keeps unsaved changes; delete closes documents; links are deleted as links. Crash recovery is simulated by dropping the `Ide` without cleanup. Recovery after a disk change opens a new buffer. Snapshots go on save, undo and discard. The store is bounded.
  - **`search.rs` (6):** document find/replace; exclusions, binaries and limits; links not followed; cancel and supersede; replace in files as a checked proposal; quick open and go to line. Also keymap and config unit tests.
  - **Desktop UI (3), with `egui_kittest` driving the real `AxiomApp` headlessly:**
    - Explorer open, typing with auto-close and pair delete, Ctrl+F/Ctrl+H Replace All, Escape, Ctrl+G, Ctrl+P quick open, palette by keyboard, and context-menu New File.
    - Replace in Files review rejecting one file: the rejected file is untouched and nothing is saved.
    - The recovery prompt after a simulated crash.
  - **What the UI tests caught:**
    - The explorer arrows and the "+🗀" button used glyphs that no bundled font has. They drew as boxes on systems without such a font. They now use characters from the bundled UI font.
    - The find and search fields had no accessible name, so screen readers could not identify them. They are now named.
- **Commands (Linux x86_64, rustc 1.97.0):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed: 287 tests, 1 ignored.
  - `python3 -m unittest discover -s tools/ci` (26) and `selection.py check-tiers` passed. Docs build passed.
  - Every crate in `cargo metadata` matches the `deny.toml` licence list (only the existing `option-ext` exception). `cargo deny` itself runs in CI.
  - `files`, `search`, `transactions` and the desktop tests each ran 20 times (10 normal, 10 pinned to one CPU) with no failure.
- **Unverified / limits:**
  - Find in Files searches disk, not unsaved buffers.
  - Rename is check-then-rename outside Linux. Multi-file changes are atomic in memory, not on disk.
  - Find shows the current match as the selection only.
  - No language-aware indentation.
  - The native picker was checked by build only, not opened.
  - LSP rename and code-action UI are task 010; AI edits are tasks 018 and 019.
  - macOS/Windows: extended run [47538443539](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47538443539) on this commit failed two desktop UI tests, both test bugs, fixed in the 010 commit (see below).

### 010: Semantic editor features

- **Commit:** `phase2(010): semantic editor features over negotiated LSP requests`.
- **Paths:**
  - `ide-languages`: new `lsp/semantic.rs`; `lsp/client.rs`, `lsp/manager.rs`, `capability.rs`; fake server split into `bin/fake_lsp.rs` and `bin/fake_lsp/semantic.rs`. New `tests/lsp_semantic.rs` (fast tier).
  - `ide-core`: new `semantics.rs`; `session.rs`, `tickets.rs`, `documents.rs`, `transaction.rs`, `config.rs`, `commands.rs`, `keybindings.rs`. New `tests/semantics.rs` (fast tier).
  - Desktop: `editor.rs` (popups, key routing), `app.rs` (rename, quick fix and definition pickers, references and problems panels), `main.rs`, `ui_tests.rs`.
  - Docs: new [ADR 0017](../adr/0017-semantic-editor-features.md); [LSP semantic features and capability matrix](../architecture/lsp.md#semantic-features), running (shortcuts, settings), limitations.
- **Delivered:**
  - **Requests:** typed completion (list or array, trigger characters, resolve), hover, signature help, definition (location links), references, formatting, prepare rename and rename, code actions and resolve. Each is sent only if advertised; answers are decoded on the reader thread with size caps and named errors for malformed answers. A newer request of a kind cancels the older one.
  - **Client capabilities** match what is handled: UTF-16 only, versioned `documentChanges`, no resource operations, no `workspace/applyEdit` (answered `MethodNotFound`), plain-text completion with insert/replace edits and resolve of documentation, detail and additional edits.
  - **Completion:** popup at the real glyph position of the word start, above or below the caret; debounced automatic trigger on word characters (150 ms, configurable, can be turned off), immediate on trigger characters, Ctrl+Space by hand. Filters while typing; kind, detail and documentation; Up/Down/PageUp/PageDown/Enter/Tab/Escape; a caret move closes it. Accept resolves first when supported, re-checks every range against the current text, refuses stale or overlapping edits with a notice, expands a documented snippet subset and applies as one undo step.
  - **Other features:** hover on pointer rest and at the caret; signature help with the active parameter; one definition opens, several open a picker; references panel; formatting as one undo step (refused if the text changed); rename and quick fixes through the review dialog, nothing saved. Command-only and disabled code actions are listed as unavailable with the reason.
  - **Problems:** grouped by file (errors first), click goes to the position; diagnostics for closed files come from a bounded per-server store.
- **Tests:**
  - **`lsp_semantic.rs` (5):** unadvertised requests refused without sending; completion with UTF-16 ranges (emoji and accented text) and resolve-added edits; decoding of hover, signature help, references, formatting, rename and code actions; a superseded delayed query completes once as cancelled and its late answer is dropped; malformed and out-of-range answers become errors. Plus unit tests for decoding limits, trigger characters and snippet expansion.
  - **`semantics.rs` (7):** completion while typing during a delayed answer, accepted as one undo; resolve-only import, snippet caret, malformed and overlapping edits refused; a caret move drops a late list; automatic and trigger-character completion; hover and signature help; references, formatting, rename and code actions through review (commands refused); problems for closed files; an unsupported server is never asked.
  - **Desktop UI (1 new):** the real `AxiomApp` with the fake server: Ctrl+Space, filtering by typing, arrow keys not moving the caret, Enter after resolve, undo, Escape, automatic suggestions, signature help, the problems panel click and a quick fix applied through review.
  - **What the UI test caught:** Escape released keyboard focus from the editor before the editor saw it, so it could not close the suggestion list. The editor now keeps Escape while a popup is open.
- **Extended CI fixes for 009 (test bugs):**
  - Windows: the review dialog and problems panel show `src\util.rs`; the tests looked for `src/util.rs`. Tests now build the label with the platform separator.
  - Linux: the crash-recovery test treated "two files in the recovery folder" as a finished snapshot, which also matched the text file plus the metadata's temporary file. It now waits for the metadata file, which is written last.
  - After the fixes the desktop tests ran 20 times (10 pinned to one CPU) with no failure.
- **Commands (Linux x86_64, rustc 1.97.0):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed: 303 tests, 1 ignored.
  - `python3 -m unittest discover -s tools/ci` and `selection.py check-tiers` passed. Docs build passed.
  - `semantics` and `lsp_semantic` each ran 20 times (10 pinned to one CPU) with no failure.
- **Unverified / limits:**
  - Only the fake server; real rust-analyzer, C# and Python behaviour is tasks 012 to 014 and 020.
  - Insert-mode completion only; no snippet tabstop navigation; no range formatting, code lenses, inlay hints or semantic tokens.
  - Server commands are never run, so actions needing them are unavailable.
  - macOS/Windows: extended run [47540991380](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47540991380) on `76d294c` passed on Linux, macOS and Windows.

### 011: Shared task execution and terminal

- **Commit:** `phase2(011): supervised tasks and an interactive terminal`.
- **Paths:**
  - `ide-process`: `ErrorMode::Piped` and `take_stderr`; fake process modes `args`, `getenv`, `script` and `flood`.
  - `ide-languages`: new `provider/task.rs` (`TaskAction`, `OutputParser`, `ParsedItem`, `TaskPlan`). `TaskDescriptor` gains `action` and `target`; `resolve_task` returns a `TaskPlan`; `discover_tasks`. Provider contract version 2.
  - `ide-core`: new `tasks.rs` and `terminals.rs`; `session.rs` (trust, revoke, folder switch, shutdown, poll), `background.rs` (task discovery with projects), `ai_host.rs` (`ContextRequest::TaskResult`), commands and keybindings. New `tests/tasks.rs` (fast tier).
  - New crate `ide-terminal` (`portable-pty`, `vt100`, both MIT) with `tests/pty.rs` (fast tier).
  - Desktop: new `tasks_ui.rs` (Tasks panel, task editor, terminal panel); `app.rs` (Run menu, dialogs, shortcut routing), `editor.rs` (Focus Editor).
  - Docs: new [tasks and terminal](../architecture/tasks.md) and [ADR 0018](../adr/0018-tasks-and-terminal.md); security, process supervision, languages, dependencies, running, limitations.
- **Delivered:**
  - **Task manager (UI-free):**
    - Stable task ids for provider tasks (provider, project, task) and for custom commands.
    - The five actions; extra arguments, folder and environment overrides with secret masking.
    - States: queued, starting, running, cancelling, exited (code and status), cancelled, failed (reason).
    - Limits: 2 running, 8 queued, 1 MiB per stream with a drop marker, 8 KiB parser lines, 2,000 results, 20 finished runs.
  - **Host checks:**
    - Trust when queued and again at start.
    - The folder and any relative program must be inside the workspace; bare names come only from absolute `PATH` entries.
    - Environment names and values are validated; argv only.
    - Revoking trust or switching folder fails queued runs and kills running trees. Cancel is graceful, then kills.
  - **Parsing:**
    - The provider's parser on each line; unreadable lines are kept as such, and a parser panic is contained.
    - Paths are checked against the workspace before they can be opened. Nothing is derived from the exit code.
  - **AI:** `task_result_snapshot` / `ContextRequest::TaskResult` give a read-only, redacted summary with provenance, under the sharing permission. There are no arguments or environment values in it.
  - **Terminal:**
    - A real PTY (Unix PTY, Windows ConPTY) with the `vt100` emulator, the user's shell in the workspace folder.
    - Bounds: 5,000 lines of scrollback, 64 KiB per input, 64 queued inputs.
    - Resizing, xterm keys, bracketed paste and scrolling.
    - Needs trust, at most 4, none at start-up. Killed on close, revoke, folder switch and exit. An unsupported PTY is reported as such.
  - **Desktop:**
    - **Run** menu, a Tasks panel (task picker, Start/Edit/Cancel, run history, output and error tabs, problems and tests that open the file) and a task editor.
    - Commands: Run Task picker (palette), Ctrl+Shift+B build, Ctrl+Shift+U panel, Ctrl+Shift+` terminal, Ctrl+1 back to the editor.
    - While the terminal has focus, plain Ctrl+letter goes to the shell.
- **Tests:**
  - **`tasks.rs` (10):**
    - argv with spaces, `$HOME`, `;|&&`, backticks, `*`, quotes, `%PATH%` and an empty argument, all received exactly, in the configured folder;
    - environment overrides, with secrets kept out of `Debug` and snapshots, and invalid names refused;
    - restricted folders refuse, and revoking trust kills a running tree (grandchild checked on Linux);
    - trust re-checked for a queued run;
    - cancel kills the tree, and the queue limits hold;
    - a 4 MB flood on both streams kept within 4 KiB with the marker;
    - exit code 3 reported with no invented results;
    - a missing program, a program outside the workspace and a folder outside the workspace;
    - provider discovery, parsing, an unreadable line, a parser panic, problem navigation, an outside path, tests and the AI snapshot;
    - terminals needing trust, bounded, and closed on revoke.
  - **`pty.rs` (5) plus 2 unit tests:** a real `/bin/sh` (`cmd.exe` on Windows) running commands with an exit code; `stty size` after a resize; scrollback capped at 50 and oversized input refused; kill hanging up a foreground job; bracketed paste. Unit: xterm key encoding and size clamping.
  - **Desktop UI (2 new):**
    - Add a command in the editor by typing (arguments one per line). Run it from the palette with the keyboard. See separate output and error tabs and the failed exit status, then cancel a running task.
    - Unix: no terminal while restricted. Open the shell, type a command and see its output in the workspace folder. Ctrl+P goes to the shell, Shift shortcuts still reach the app, and revoking closes it.
- **Commands (Linux x86_64, rustc 1.97.0):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed: 322 tests, 1 ignored.
  - `python3 -m unittest discover -s tools/ci` and `selection.py check-tiers` passed. Docs build passed.
  - Every new crate's licence is on the `deny.toml` list. `cargo deny` itself runs in CI.
  - `tasks`, `pty` and the desktop tests each ran 20 times (10 pinned to one CPU) with no failure. One test assumed a cancelled run was still "cancelling" when checked; on one CPU it had already ended, so it now accepts either state.
- **Unverified / limits:**
  - No provider supplies tasks or parsers yet. Real `cargo`, `dotnet` and Python commands come in tasks 012 to 014 and 020.
  - Task settings are not saved. The terminal draws text without colours or mouse selection.
  - Background jobs started in a terminal can outlive it.
  - Extended run [47543085222](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47543085222) on this commit failed on Windows and macOS:
    - Windows: `pty::runs_commands_and_reports_the_exit_code` timed out with no output. ConPTY asks for the cursor position at start-up and waits for the answer; the emulator never answered.
    - macOS: the terminal UI test looked for the folder on a separate output line that could scroll out of the panel's visible rows.
    - Both are fixed in task 012's commit (see below).

### 012 Rust vertical slice

- **Delivered:**
  - **Static Cargo discovery** (`provider/rust.rs`): Cargo workspaces from `members`/`exclude`, standalone packages, and library, binary, test and example targets from manifests and Cargo's conventional files (`autobins`, `autotests`, `autoexamples` honoured). One project per Cargo workspace; targets carry their package. `cargo metadata` is not run.
  - **Toolchain:** `cargo` on `PATH` and the `rust-toolchain.toml`/`rust-toolchain` channel, read not run. Missing tools get rustup guidance; Axiom installs nothing.
  - **Cargo tasks:** typed argv for build, check, test and fetch, per-package build and test, run per binary, and test per integration test, all with `--message-format=json`. `RUSTUP_AUTO_INSTALL=0` stops rustup from downloading a selected toolchain.
  - **Parser:** compiler messages become problems (summaries skipped), `compiler-artifact` gives executables, and libtest lines plus the failure report give outcomes with message and location.
  - **Artifacts and debug:** runs keep up to 100 reported executables. `Ide::debug_launch_plan` builds an `lldb-dap` plan from one; the provider refuses missing files and a missing adapter.
  - **LSP roots:** each document's server is rooted at the deepest discovered project of its language, else the workspace root. Documents wait for discovery, so one server runs per Cargo workspace.
  - **AI context:** `ContextRequest::Projects` returns the project graph (projects, targets including tests, tasks), names only.
  - **Task 011 fixes:** the terminal answers cursor-position and status queries (needed by Windows ConPTY). The terminal UI test checks one output line with the marker and the physical folder.
  - Extension manifest: provider contract 2 with `tasks` and `debug` providers. ADR [0019](../adr/0019-rust-vertical-slice.md); Rust section and capability matrix in [languages](../architecture/languages.md).
- **Tests:**
  - `ide-languages` unit: membership and target conventions (including `src/bin`, which the snapshot skips, so target folders are listed from disk), member patterns, toolchain selection, Cargo JSON and libtest parsing, debug plans needing a real artifact. Discovery expectations now show one Rust project per Cargo workspace.
  - `session.rs`: two Cargo workspaces and a loose file give three servers with the right roots. The shared-server test now waits for discovery before counting servers.
  - `rust_real.rs` (5, opt-in, real `cargo` and rust-analyzer; CI real-toolchains job):
    - static discovery of the fixture's targets without running Cargo;
    - build, check, `run` of each binary separately, workspace tests and one integration test target, with structured outcomes and the artifact path used for the debug plan;
    - a type error as a problem at the right line and file, and a failing test with message and line;
    - untrusted refusal and a missing `cargo` on the task's `PATH`;
    - rust-analyzer: diagnostics, hover docs from the other crate, completion after `calc::`, definition into the library, and two servers for two Cargo workspaces.
  - `pty.rs`: a shell reads its own cursor-position reply. Unit: queries split across reads.
- **Commands (Linux x86_64; cargo, rustc and rust-analyzer 1.97.0):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed: 330 tests, 6 ignored (opt-in real-tool tests).
  - `cargo test -p ide-core --test rust_real -- --ignored`: 5 passed, run 4 times; 3 more times pinned to one CPU.
  - `session`, `tasks`, `languages`, `semantics`, `pty` and the desktop tests ran 20 times each (10 pinned to one CPU) with no failure.
  - `python3 -m unittest discover -s tools/ci`, `selection.py check-tiers` and the docs build passed.
- **Found while validating:** run outside Cargo, the test binary's rust-analyzer resolved through rustup's default toolchain, which lacks the component, and the test waited out its timeout. It now fails at once with the server's message, and the setup note says to add rust-analyzer to the project's toolchain.
- **Unverified / limits:**
  - `lldb-dap` is not installed here; the plan test checks the refusal message. Real debugging is task 015.
  - Targets known only to `cargo metadata` are missed, and `members` globs other than `*` are not matched.
  - Real-tool tests run on Linux only.
  - Extended run [47545468102](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47545468102) on this commit: Linux, macOS, real toolchains (including `rust_real` in CI), licences and docs passed. The Windows ConPTY test and the macOS terminal UI test now pass, which confirms both task 011 fixes. Windows failed one new test, `each_cargo_workspace_gets_one_server_rooted_at_it`: it compared against `std::fs::canonicalize`, which adds `\\?\` on Windows. The test now uses the workspace's own canonical form; fixed in task 013's commit.

### 013 .NET and C# vertical slice

- **Delivered:**
  - **Syntax:** `tree-sitter-c-sharp` 0.24.0 (MIT) with its highlight query. The query puts a catch-all identifier pattern first for editors where later patterns win; here the first match wins, so it moves to the end. The grammar cache is sized from the grammar list. `.sln`, `.slnx`, `.csproj`, `.props` and `.targets` open as plain text.
  - **Discovery** (`provider/dotnet.rs`): `.sln` (text) and `.slnx`/`.csproj` (`roxmltree`, DTDs refused, node limit). One project per solution folder. Targets have kind (executable, library, test), frameworks and references. Conditional or computed properties, `Directory.Build.props`, missing or non-C# solution entries, and references outside the folder are reported as unresolved. The Web and Worker SDKs imply an executable.
  - **SDK selection:** the SDKs listed from the `sdk` folder beside the `dotnet` host, the nearest `global.json`, all nine `rollForward` policies, the prerelease flag, and a check that the highest `netX.Y` is satisfiable. Missing tools get guidance; nothing is installed or run.
  - **Tasks:** build, test and restore for the solution, build per project, run per executable, test per test project, and one task per framework for multi-targeted projects. Ids that name anything discovery did not find are refused. Telemetry, banner and terminal logger are off. The parser reads MSBuild diagnostics (deduplicated), `Name -> path` assemblies and TRX results from a per-run temporary folder, which it removes.
  - **Core:** `Ide::toolchain_status(project)`. Provider tasks are refused with guidance when their toolchain is missing, using the task's own `PATH`. The Tasks panel shows the selected task's toolchain line, read at most every 5 s. The AI project graph adds frameworks, references, unresolved facts and toolchain status. `ProjectTarget` gains `frameworks`, `references` and `unresolved`.
  - **Semantic:** csharp-ls (`axiom.csharp/csharp-ls`). **LSP fix:** the client sent messages without `"jsonrpc": "2.0"` (`lsp_server::Message` adds it only in its own writer). csharp-ls refused initialisation; rust-analyzer and the fake server accepted it. Every message now carries it, and the fake server exits on a message without it.
  - **Debug:** `axiom.csharp/netcoredbg` plans from a built assembly, needing `netcoredbg` on `PATH`.
  - Manifest: provider contract 2 with semantic, tasks and debug providers; ADR [0020](../adr/0020-dotnet-vertical-slice.md); C# section and capability matrix in [languages](../architecture/languages.md).
- **Tests:**
  - `ide-languages` unit (11 new): solution grouping, kinds, frameworks, references and unresolved facts; `.slnx`; an external-entity `.csproj` and a DTD TRX refused; all `rollForward` policies and previews; toolchain found, `global.json` pinning, framework too new, unknown version, bad JSON, no host; task ids and argv, refused ids, per-framework tasks; MSBuild lines and artifacts; TRX outcomes, messages, locations and folder removal; debug plan refusal; path normalisation. C# highlighting. The old toolchain test now lays out an SDK folder and expects the version.
  - Fake LSP server: rejects messages without `jsonrpc`. Without the client fix, all 5 `lsp_semantic` tests fail; with it they pass.
  - `rust_real.rs`: a missing `cargo` is now refused before queueing, with rustup guidance.
  - `dotnet_real.rs` (4, opt-in, real SDK, nuget.org and csharp-ls; CI real-toolchains job):
    - `.slnx` and `.sln` discovered statically with kinds, frameworks and references, and the SDK version, without running anything;
    - build with the app's assembly path, `run` printing `total=12.0`, tests passed and skipped from TRX, the debug plan's program, a failing test with message and file, and a compiler error reported once at the right line;
    - untrusted refusal, a `global.json` no SDK satisfies and no `dotnet` on the task's `PATH`;
    - csharp-ls on one server rooted at the solution: diagnostics, hover docs from the other project, completion after `Pricing.`, and definition into the library.
  - Desktop UI: a Cargo project's tasks and its `Toolchain: cargo` line in the Tasks panel.
- **Commands (Linux x86_64; rustc 1.97.0, .NET SDK 10.0.115, csharp-ls 0.28.0):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed: 343 tests, 10 ignored (opt-in real-tool tests).
  - `cargo test -p ide-core --test dotnet_real -- --ignored`: 4 passed, run 4 times. `rust_real` (5) and the session real test passed again after the client change.
  - `session`, `tasks`, `languages`, `semantics`, `lsp_semantic`, `lsp_lifecycle`, `pty`, the `ide-languages` unit tests and the desktop tests ran 20 times each (10 pinned to one CPU) with no failure.
  - `python3 -m unittest discover -s tools/ci`, `selection.py check-tiers` and the docs build passed.
- **Found while validating:** csharp-ls 0.29.0 cannot be installed with SDK 10.0.115 ("DotnetToolSettings.xml was not found"); 0.28.0 is pinned. TRX lists results in the runner's order, so the test compares by name.
- **Unverified / limits:**
  - `netcoredbg` is not installed here; the plan test checks the refusal. Real debugging is task 015.
  - Real-tool tests run on Linux only. The Roslyn language server was evaluated from its documentation and package feed, not run.
  - MSBuild is not evaluated, `global.json` `paths` is not read, and Microsoft.Testing.Platform projects get no structured test results.
  - Extended run [47547704905](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47547704905) on this commit: Linux, macOS, licences and docs passed; `rust_real`, `session` and 3 of 4 `dotnet_real` tests passed in CI, including csharp-ls. Two failures:
    - Windows: two `ide-languages` unit tests used `/w/...` paths, which are not absolute on Windows, so assemblies and stack-trace locations were (correctly) refused. The tests now use `C:/w/...` there; fixed in task 014's commit.
    - Real toolchains: `dotnet build` (SDK 10.0.404 on the runner; 10.0.115 here) exited with code 1 right after restore and printed nothing else. It is not reproduced here, and installing that SDK locally was not permitted. The test now adds the SDK version and the same build run directly with normal verbosity to its failure message, so the next extended run shows the cause. Resolved without a change: it did not recur in task 014's extended run [47550189254](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47550189254), where all 4 `dotnet_real` tests passed on SDK 10.0.404. The diagnostic stays in case it is intermittent.

### 014 Python vertical slice

- **Delivered:**
  - **Syntax:** `tree-sitter-python` 0.25.0 (MIT) for `.py`, `.pyi` and `.pyw`. Its query also starts with a catch-all identifier pattern, moved to the end as for C#.
  - **Discovery** (`provider/python.rs`): the distribution from `[project]` (name, `requires-python` as a framework), import packages in flat and `src` layouts, runnable packages (`__main__.py`) and the `tests`/`test` folder. Dynamic metadata, `setup.py` and `setup.cfg` are unresolved; nothing runs.
  - **Interpreter choice (generic):** providers can list `ToolchainCandidate`s, validate a choice and give language-server settings. `Ide::toolchain_candidates`, `select_toolchain` and `selected_toolchain`; choices are saved in `toolchains.toml` in the configuration folder and restored after discovery. Choosing restarts only the language service rooted at that project, and only if its settings changed. Python offers `.venv`/`venv`/`env` (project and two parents, read from `pyvenv.cfg`) and `python3`/`python` on `PATH`; validation checks the file, its name and the environment's base interpreter without running anything. The Tasks panel has a **Use:** picker; broken environments are shown disabled with the reason.
  - **Pyright:** `axiom.python/pyright` runs `pyright-langserver --stdio`. The LSP client now answers `workspace/configuration` from `ServerConfig::settings` by section (`python.pythonPath`, `python.analysis`).
  - **Tasks:** `python -m <package>`, `pytest` with a JUnit report in the temporary folder (read without DTDs, then removed), and `unittest discover -v`, all with the chosen interpreter, `PYTHONDONTWRITEBYTECODE`, no pytest cache, and `src` on `PYTHONPATH` for the `src` layout. Tracebacks become problems at the innermost frame; a missing pytest gets guidance.
  - **Debug:** `axiom.python/debugpy` plans `python -m debugpy.adapter` for a `.py` file with the chosen interpreter, refused when debugpy is not in the environment. `Ide::debug_launch_plan_for_program` (trust; the file must be in the workspace).
  - **AI context:** the project graph adds the chosen toolchain relative to the workspace; paths outside it are not shared.
  - Manifest: provider contract 2 with toolchain, semantic, tasks and debug providers; ADR [0021](../adr/0021-python-vertical-slice.md); Python section in [languages](../architecture/languages.md).
- **Tests:**
  - `ide-languages` unit (10 new): discovery of flat/`src` layouts, setup.py-only projects and tests; environments read from `pyvenv.cfg` and broken ones reported; candidates and validation without running anything; Pyright settings with and without a choice; task argv and refused ids; tracebacks, unittest and JUnit results; a missing pytest; debug plan refusals. Python highlighting. Client unit tests for the `jsonrpc` field and configuration answers.
  - `toolchains.rs` (2, fast): in a folder with a Cargo package and a Python project on fake servers, a refused non-interpreter, choosing `.venv` (the Python server restarts and receives `pythonPath`; the Rust server is not restarted), no restart for the same choice, the saved file restored by a new session, forgetting the choice, the AI graph's relative path, and a broken environment refused. The fake server gains `--after-init ask-configuration:<section>`.
  - `python_real.rs` (3, opt-in; CI real-toolchains job). Each test makes its environment with `python3 -m venv` plus a marker module only that environment has:
    - static targets; without a choice the program fails on the marker import, reported as a problem at line 1 of `__main__.py`; with `.venv` chosen it prints `total=12.0 env=.venv`; pytest and unittest report passed and skipped tests, then a failing test with message, file and line;
    - untrusted refusal; pytest missing from the environment gives guidance and no invented results; nothing installed; the debug plan names debugpy as missing;
    - Pyright: the marker import unresolved with the `PATH` interpreter, resolved after choosing the environment (only that server restarted), plus a type error, hover docs, completion after `pricing.` and definition into `pricing.py`.
  - Desktop UI: choosing and clearing the interpreter in the Tasks panel.
- **Commands (Linux x86_64; rustc 1.97.0, Python 3.13.18, pytest 9.1.1, Pyright 1.1.414 on Node.js 22, .NET SDK 10.0.115, csharp-ls 0.28.0):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed: 358 tests, 13 ignored (opt-in real-tool tests).
  - `python_real` (3) passed 5 times; `rust_real` (5), `dotnet_real` (4) and the session real test passed.
  - `toolchains`, `languages`, `semantics`, `session`, `tasks`, `lsp_semantic`, `lsp_lifecycle`, the `ide-languages` unit tests and the desktop tests ran 20 times each (10 pinned to one CPU) with no failure.
  - `python3 -m unittest discover -s tools/ci`, `selection.py check-tiers` and the docs build passed.
- **Found while validating:** `unittest discover -t .` refuses a tests folder without `__init__.py` ("Start directory is not importable"), which pytest allows; the folder is now its own top level unless it is a package. A discovery bug joined the package prefix with a double slash for nested projects.
- **Unverified / limits:**
  - debugpy is not installed here; the plan test checks the refusal. Real debugging is task 015.
  - Real-tool tests run on Linux only. Conda, pyenv and Poetry environments outside the project are not listed (they can still be found on `PATH`).
  - Extended run [47550189254](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47550189254) on this commit: Linux, macOS, licences, docs and the real-toolchains job (`python_real`, `rust_real`, `dotnet_real`, session) passed. Windows failed two tests that were not portable, both fixed in a follow-up commit:
    - `toolchains.rs` compared `pythonPath` as a string against a path built with `py/.venv`, which Windows prints with mixed separators; it now compares paths built component by component.
    - A Python unit test wrote the fake interpreter as `python` without `.exe`, so on Windows it was (correctly) reported missing.

### 015 Shared debugger and three real adapters

- **Delivered:**
  - **`ide-debug` crate** (UI-free, no new third-party dependency): validated DAP messages over the shared bounded framing; adapter supervised by `ide-process`; bounded queues (a full outgoing queue fails the session instead of blocking); reverse requests (`runInTerminal`, `startDebugging`) refused with an error answer and shown in the console.
  - **Session state machine:** starting → launching → configuring → running/paused → stopping → ended/failed, with the specification's sequencing (breakpoints, default exception filters and `configurationDone` after `initialized`), events before responses, late/unknown/duplicate answers ignored, per-request timeouts (start-up ones fail the session), and `terminate` → `disconnect` → tree kill after a grace period.
  - **Inspection:** threads, paged stack traces, frame selection, scopes, lazily expanded variables (lazy values marked), explicit watch evaluation only, exception details, console. Every stop and resume changes the suspend generation; stale answers are dropped and the view is cleared on resume. `StopSnapshot` gives fetched values with provenance and a safe-inspection flag; watch results are never in it.
  - **Core:** breakpoints per file (sent to a live session at once), one session, execution trust required, attach refused, trust revocation and folder switch kill the session, navigation to the paused line, `debug_snapshot`, and source-match evidence (background hash of project sources at launch, build time of compiled programs, unsaved edits).
  - **Providers:** `LaunchPlan` gains `adapter_id` and the adapter's own launch arguments for lldb-dap, netcoredbg (`coreclr`) and debugpy. Versioned `lldb-dap-<N>` names are found on `PATH`. debugpy's presence is unknown (not refused) for environments that share the base interpreter's packages.
  - **Desktop:** debug panel (target selector, toolbar, call stack, variables, watch with a side-effect warning, console, source-mismatch warning), gutter breakpoints (filled, or hollow when unverified), paused-line highlight and marker, commands and shortcuts (F5, Shift+F5, F6, F9, F10, F11, Shift+F11, Ctrl+Shift+D).
  - ADR [0022](../adr/0022-debug-adapter-client.md); [debugging](../architecture/debugging.md) page; components, languages and limitations updated.
- **Tests:**
  - `ide-debug` (8): message validation; full sequence with verified/unverified breakpoints, paged frames, lazy variables, snapshot safety flags, explicit watches, stale answers after a step, end with exit code and no live process; breakpoint replacement while paused and exception details; refused reverse requests (no command run); malformed, oversized and failed-launch adapters and a crash; duplicate answers, launch and evaluation timeouts and late answers; tiny limits; an adapter ignoring `disconnect` killed with its child. A fake adapter (`ide-fake-dap`) drives them.
  - `ide-core` `debugger.rs` (3): trust and attach refusal; breakpoints, navigation, source evidence (verified, unsaved edits, changed file), breakpoint added while paused, stepping, end; trust revocation kills the session; a new session replaces the old.
  - `debug_real.rs` (3, opt-in; CI real-toolchains job): Python (debugpy) and Rust (lldb-dap) stop at a breakpoint, read `result = 6`, evaluate a watch (Python), report verified sources, step, run to the end and leave no adapter or debuggee process. The .NET test does the same with netcoredbg.
  - Desktop UI: F9 breakpoints, a fake session through the panel (stop, call stack, opening Locals, adding and evaluating a watch, F10, Continue, end).
- **Commands (Linux x86_64; rustc 1.97.0, lldb-dap 18.1.3 (Ubuntu `lldb-18`), Python 3.13.18 with debugpy 1.8.22, .NET SDK 10.0.115):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed: 370 tests, 16 ignored (opt-in real-tool tests).
  - `cargo test -p ide-core --test debug_real -- --ignored debugpy lldb`: 2 passed, run 4 times. `rust_real` passed again.
  - `sessions`, `debugger`, `toolchains`, `tasks`, `session`, the `ide-debug` unit tests and the desktop tests ran 20 times each (10 pinned to one CPU) with no failure.
  - `python3 -m unittest discover -s tools/ci`, `selection.py check-tiers` and the docs build passed.
- **Unverified / limits:**
  - netcoredbg could not be installed here (downloading the adapter binary was not permitted). CI installs netcoredbg 3.1.3-1062 from its GitHub release: in extended run [47552479553](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47552479553) (commit `78636c3`, which also carries the 014 Windows fixes) all three `debug_real` tests passed, netcoredbg included, along with Linux, macOS, Windows, licences and docs.
  - Gutter clicks are not covered by a UI test (F9 is). Real adapters are verified on Linux only.
  - One session at a time; no attach, conditional breakpoints, logpoints or exception filter choice.

### 016 Deterministic predictive debugging

- **Delivered:**
  - **Contract** (provider contract 3): `LanguageProvider::predict` and `prediction_value`; shared DTOs, budgets and helpers in `ide_languages::predict` (`PredictInput` with session, suspend generation, thread, frame, document and revision, path, line, typed locals, opaque locals with reasons, build facts and limits; `PredictResult` with annotated ranges, statement path and next line, conditions, assignments, unreachable branches, return or failure, unknown reason, evidence and assumptions). `LaunchPlan::locals_without_side_effects` (true for lldb-dap only).
  - **Interpreters** in each language's provider (`rust_predict.rs`, `csharp_predict.rs`, `python_predict.rs`) over the existing Tree-sitter grammars, from the paused statement within the current function, with checked `i128` arithmetic: Rust widths and signedness from lldb type names (8-bit integers refused, shown as characters), overflow per known `overflow-checks` else unknown, truncating division, `MIN / -1` and zero divisors panic, `Option` not modelled; C# binary numeric promotion, literal typing, `checked`/`unchecked` statements and expressions, `DivideByZeroException`, `MIN / -1` throwing only when checked (implementation-defined otherwise), `null` string receivers for `System.String` instance members, top-level statements; Python exact `int`/`bool`/`None`, bounded arbitrary precision, floor division and modulo sign, `/` only for `ZeroDivisionError`, `TypeError`/`AttributeError` on `None`, `and`/`or` values, chained comparisons, identity only where certain. Calls, loops (and loop ends), fields, casts, shifts, floats and other types stop with a reason; an unknown condition stops.
  - **Core** (`prediction.rs`): one worker thread at a time with a single coalescing slot, a cache of 8 results keyed by the whole context, results applied only while their context is current, cancel and hide at once on resume, step, frame change, stop, kill, new session, edit and disable. The worker reads the file and checks it against the launch hash and build time before predicting; unsaved edits, changed files and files outside the program are reported. Locals are listed by the core only with the provider's guarantee; otherwise the user opens Locals. `[prediction]` settings (global and per language), persisted. The source hashing thread now wakes the UI when done.
  - **Desktop:** notes at line ends (`predicted: …`, `predicted return: …`, `predicted failure: …`, `prediction stops: …`), muted and struck-through unreachable lines, `›` next-statement and `×` failure gutter marks, hover with evidence and assumptions, Debug panel switch (global and per language) and status line.
  - Manifests declare `axiom.rust/predict`, `axiom.csharp/predict` and `axiom.python/predict`. ADR [0023](../adr/0023-predictive-debugging.md); [predictive debugging](../architecture/prediction.md) page with the exact supported subsets; languages, debugging, running and limitations updated.
- **Tests:**
  - `ide-languages` (23): shared ranges, wrapping, exact decimals and budgets; Rust (8), C# (7) and Python (5) truth tables: negative division and remainder, overflow by build mode and context, zero divisors, `MIN / -1`, short circuit around an unknown call, early return and if-as-value, `null`/`None` failures, promotion, unsupported constructs with reasons, shadowed locals, a line inside a statement, loop bodies, tiny node/depth/size/item limits and cancellation, and per-adapter value validation.
  - `ide-core` `prediction.rs` (5, fast tier) with the fake adapter recording every message: the prediction for a stop (values, condition, unreachable branch, unknown call), only inspection requests reach the adapter, nothing moves, step hides at once and the next stop is predicted once and cached; locals not listed without the guarantee until the user opens them; unsaved edits, global and per-language switches (persisted), a file changed on disk; tiny limits; a slow provider cancelled by a step whose result never appears.
  - `debug_real.rs` (3 new, opt-in; CI real-toolchains job): Rust with lldb-dap, Python with debugpy and C# with netcoredbg. At a call the prediction is unknown with its reason; in `classify(9, 2)` it predicts `c = 16`, condition true, path and return 5, with nothing moved (same stop, position and values), then real stepping visits the predicted lines and never the other branch; in `divide(5, 0)` it predicts the failure, then the program's output shows `r=5` and that failure and no `s=`; resume hides it.
  - Desktop: a fake session through the panel showing the summary, turning prediction off and on, and F10 hiding it before the next stop's prediction; the note and status formatting unit test.
- **Commands (Linux x86_64; rustc 1.97.0, lldb-dap 18.1.3, Python 3.13.18 with debugpy 1.8.22):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline` passed: 400 tests, 19 ignored (opt-in real-tool tests).
  - `cargo test -p ide-core --test debug_real -- --ignored lldb_dap debugpy`: 4 passed, run 4 times (the 2 new prediction tests and the 015 tests).
  - `prediction`, `debugger` and the desktop prediction test ran 20 times each (10 pinned to one CPU) with no failure.
  - `python3 -m unittest discover -s tools/ci`, `selection.py check-tiers` and the docs build passed.
- **Unverified / limits:**
  - **netcoredbg prediction is pending CI** (task 020 if CI cannot run it): the adapter cannot be installed here. Extended run [47554956902](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47554956902) on this commit did not reach `debug_real`: the job stopped at an earlier step (see "016 extended CI" under 017). Linux, macOS, licences and docs passed. netcoredbg's type names for C# primitives (`int`, `bool`, `string`) are taken from its documentation and the 015 run's `result = 6`, not observed here.
  - Build settings are not read: Rust overflow and C# overflow outside explicit contexts are always unknown. `usize` is the host's width.
  - Most real functions stop at their first call; loops are never followed. Desktop editor drawing is covered by the UI test running it, not by pixel checks.

### 017 Model adapters and shared context engine

- **Delivered:**
  - **Adapters** (`ide-ai`), verified against the providers' current documentation: official OpenAI (Chat Completions, Bearer, `max_completion_tokens`, `stream_options.include_usage`), Anthropic Messages streaming (`x-api-key`, configurable `anthropic-version`, default `2026-10-21`, required `max_tokens`, no sampling parameters), configurable OpenAI-compatible servers, and loopback-only local servers (Ollama, LM Studio; never started by Axiom). The existing `OpenAiCompatibleProvider` and `MockProvider` are kept. Gemini evaluated and documented, not implemented.
  - **Typed streams:** text, complete tool call, usage, stop reason. Tool calls assembled from fragments (OpenAI `index`, Anthropic `input_json_delta`) with bounds (16 calls, 256 KiB each) and strict checks (id, offered name, JSON object). Anthropic `ping` and unknown events skipped, `error` events fail the request, thinking not shown. Usage actual or unknown, estimates labelled, cost only from actual usage and configured prices.
  - **Errors:** credentials, rate limit, model unavailable, timeout, outage/overload, protocol; only transient ones retried, once, before any output. Cancel shuts the connection.
  - **Registry and config:** provider `kind`, `api_version`, per-model `model_options` (output limit, context window, tools, structured output, usage, prices); no model names built in; local kind needs loopback, OpenAI and Anthropic need a key, Anthropic models need an output limit; the agent route needs tools; no fallback. `AiService::discover_models` lists models on request only (Anthropic paging), changing nothing.
  - **Context engine** (`ide_ai::context`): typed host calls (`File`, `Selection`, `Document`, `SymbolAt`, `Diagnostics`, `SearchResults`, `Projects`, `TaskResult`, `DebugSnapshot`, `GitChanges`), fixed tier ranking, lazy retrieval within item/byte/token/time budgets (window-aware, output reserve), dedup by identity and content, provenance, omission explanations, conservative labelled token estimates; no index of its own.
  - **Safety:** core refuses ignored and secret files and paths outside the canonical root (links checked by both names) before reading; the engine checks again and redacts keys, tokens, bearer values and secret-named literals; `<context>` framing with an untrusted-data instruction; debugger state needs its own `ShareDebuggerState` grant (now grantable; tools and writes still are not); every item re-read at **Send**, any change makes the request stale. Exact-body preview: destination, omissions, estimate and the body that is sent.
  - **History:** bounded, redacted `Conversation`; stored only with `[ai] keep_history`, in a private `ai-history.json`, deleted on clear.
  - **Core host:** the new calls over open documents, the syntax tree (`enclosing_definition` for Rust, C#, Python, TypeScript and JavaScript), problems, Find in Files results and the paused debugger's safe values. Desktop preview and panel use the new preview and show usage.
  - ADR [0024](../adr/0024-ai-adapters-and-context-engine.md); [AI](../architecture/ai.md) page (providers, streams, catalog, Gemini, context engine, safety, history); running and limitations updated.
- **Tests:**
  - `ide-ai` `adapters.rs` (9, local HTTP fixtures, no paid API): Anthropic headers (one credential header, version), body equal to the preview, text, thinking skipped, unknown event, fragmented tool call, usage, stop reason; Anthropic 401/429/404/529/400 classification; mid-stream `error`, truncation, invalid tool JSON with no partial call, events before `message_start`; OpenAI official headers and body, interleaved fragments of two tool calls, usage chunk; local loopback rule, no key, unknown usage; undeclared tool, missing index, mid-stream error; retry once before output and never after; cancel closes a stalled stream, response timeout, redirect refused; model catalogs with paging and headers.
  - `ide-ai` `context.rs` (7): tier ranking and lazy retrieval, byte budget and line cuts, window budget, dedup, ignored/secret/outside files and redaction, untrusted framing and history in the exact Anthropic body, stale revision refused with nothing sent, debugger consent required then sent.
  - `ide-ai` unit tests: tool assembly bounds, cost rules, wire shapes per kind, redaction cases, ignore rules, history bounds.
  - `ide-core` `ai.rs` (3 new): attached files inside the folder, refusing `.env`, build output, outside paths, `..`, oversized files, a link leading outside and a link to `.env`; enclosing definition, window, Find in Files results, and unavailable sources; an edit after the preview stops the send. Config: kinds, capabilities, prices, validation errors, private history file (mode 0600) and clear.
  - Existing transport tests now expect the classified `Timeout` and `Auth` errors (same facts, more specific types).
- **Commands (Linux x86_64; rustc 1.97.0):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline --no-fail-fast` passed: 433 tests, 19 ignored. One earlier full run had `lsp_lifecycle::a_full_outbound_queue_restarts_and_resynchronises_instead_of_dropping_edits` time out once under load; it passed alone 3 times, 10 times pinned to one CPU, and in the next full run.
  - `adapters`, `context`, `service`, `transport` and `ide-core` `ai` ran 20 times each (10 pinned to one CPU) with no failure.
  - `dotnet_real` (4) passed locally with SDK 10.0.115; `ide-debug` `sessions` passed.
  - `python3 -m unittest discover -s tools/ci`, `selection.py check-tiers` and the docs build passed.
- **016 extended CI** ([47554956902](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47554956902)), fixed or instrumented here:
  - Windows: `sessions::a_session_runs_to_breakpoints_steps_and_ends_cleanly` checked the supervisor's registry right after the adapter process was gone; the supervisor reaps on its own thread. The test now waits for both, as the other test in that file already did.
  - Real toolchains: `dotnet_real` failed its first build through Axiom (exit code 1 after restore, no error lines), while the same build run directly afterwards succeeded. The runner's `dotnet --version` was **11.0.100** (preinstalled), not the 10.0.x the workflow installs. Not reproducible here (no SDK 11 available). The diagnostic now lists the SDKs and builds a fresh copy cold outside Axiom first, to tell an SDK-level first-build failure from one caused by Axiom's process setup; the real-toolchain steps now all run even when one fails, so `python_real` and `debug_real` (netcoredbg prediction) report independently. **Open**, tracked for task 020.
- **Unverified / limits:**
  - Hosted OpenAI and Anthropic were not called (no paid APIs); fixtures follow the documented formats. Gemini not implemented.
  - The chat panel, model picker, attachment picker and history UI are task 018; tool execution is task 019. Language-server definitions and references are not context sources; Git changes are unavailable; redaction is heuristic.

### 018 Chat, ghost text and reviewable editing

- **Delivered:**
  - **Chat panel** (desktop, dockable right): Ask or Propose edits; attachments (selection, symbol, diagnostics, search results, workspace file by path), each checked when added and again at prepare and send; exact preview with destination, omissions, redactions, estimate and earlier messages; streamed answer with Cancel; Retry prepares again and previews again; usage and cost as reported or unknown; highlighted code blocks with Copy; links only for existing, non-ignored workspace files; bounded history with optional storage and Clear; setup and AI-off states that leave the editor untouched. The old explain panel was replaced; everything uses the shared `AiService` and core host.
  - **Contextual commands:** Explain Selection, Symbol, Diagnostics; Suggest Fix and Generate Tests (edit proposals); Review Changes (explains the missing version-control capability); Explain Build/Test Failure (last finished run); Explain Debugger State (needs the debugger grant, task 019).
  - **Edit proposals:** strict JSON format and parser (`ide_ai::edit`); context now carries each file's `revision`; `Ide::proposal_from_plan` accepts only shared files at the shared revision, inside the canonical folder (links checked), not ignored, with exact old text, plus new files in existing folders; then the common review (per edit or all) and one undoable multi-file transaction. Nothing is saved.
  - **Inline suggestions:** per-folder opt-in (scoped `AutomaticCompletion` grant naming the route and endpoint), manual trigger (`Alt+\`), optional automatic requests after a typing pause with a separate setting for remote providers, no polling. Keyed to document, revision, caret, selection, configuration and permission epoch; cancelled and dropped on any change. Drawn italic and weak with a marker; the completion list owns keys first; configurable accept and dismiss keys; accepted as one undoable change checked against its revision. Bounded output, lines and bytes.
  - **Fixes found by the new tests:** a dialog that replaced another reused its modal area and ignored pointer clicks until reopened (each dialog kind now has its own area); a request to focus the editor while a dialog was closing was dropped (the request is now kept until it holds).
  - ADR [0025](../adr/0025-ai-editor-workflows.md); [AI](../architecture/ai.md#using-ai-in-the-editor) page, running and limitations updated.
- **Tests:**
  - `ide-ai`: parser (fences, free text, unknown fields, unsafe paths including control characters, duplicates, ranges, size), inline cleanup and bounds; `service.rs` (2 new): inline requests are background, bounded, refused without the opt-in, allowed under it, refused again after revoking, and the opt-in never covers chat; edit and command requests carry the strict format and revisions.
  - `ide-core` `ai.rs` (3 new): plan conversion and apply/undo (open document by revision, unopened file by content, new file), refusals (wrong revision, not shared, `.env`, `target/`, existing file, missing folder, old-text mismatch, stale edit, changed on disk), links leading outside (Unix); Review Changes explains the missing capability; the caret window marks the caret. `ide-languages`: snippet highlighting.
  - Desktop UI (4 new, real app in the egui harness, local OpenAI-compatible fake provider over HTTP): setup and AI-off states with the editor still working and nothing contacted; exact preview before any request, streaming, cancel, provider failure, retry, code block copy, only real files linked and opened at the line, history and Clear; edit review partial and full with multi-file undo, unsafe path, unshared file, free text and stale answers refused with nothing changed; ghost opt-in, caret marker in the request, completion list keeps Tab, accept as one undoable unsaved change, cancel on caret move with no late display, Escape, one automatic request per typing pause, stop.
- **Commands (Linux x86_64; rustc 1.97.0):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline --no-fail-fast` passed: 450 tests, 19 ignored.
  - The four desktop AI tests ran 20 times (10 pinned to one CPU), and `ide-core` `ai` and `ide-ai` `service` 20 times each, with no failure.
  - `python3 -m unittest discover -s tools/ci`, `selection.py check-tiers` and the docs build passed.
- **017 extended CI** ([47557539849](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47557539849)): real toolchains all passed, including `dotnet_real` (4/4; this runner provided SDK 10.0.404, so the 11.0.100 first-build failure did not recur) and `debug_real` with `netcoredbg_predictions_match_the_run`. Linux, docs and licences passed. macOS and Windows failed one assertion in `ai::attached_files_stay_inside_the_workspace_and_secret_files_are_refused`: it compared the shared path with the fixture path instead of the canonical workspace root (`/private/var` on macOS, normalised drive form on Windows). The test now compares with the core's root.
- **Unverified / limits:**
  - No hosted API was called; the fake provider follows the OpenAI-compatible streaming format. Anthropic and OpenAI wire formats are covered by the 017 fixtures.
  - Ghost text drawing is checked through state and keys, not pixels. The inline opt-in is per session. No model picker beyond configured routes; chat links cover files, not symbols; edit proposals cannot create folders, rename or delete files.
  - The .NET SDK 11 first-build failure seen in run 47554956902 remains unexplained (tracked for 020).

### 019 Typed tools, bounded agent and debugger assistance

- **Delivered:**
  - **Tool registry** (`ide_ai::tools`): 11 versioned tools (`axiom.read_range@1` … `axiom.run_task@1`) with schemas, output description, access kind and limits (input and output bytes, items, time). Description, strict validation (unknown fields, oversized arguments, unsafe paths refused), authorization and execution are separate. No shell, command, argument, environment, version-control, publishing, install, settings or debugger-control tool exists (a test checks).
  - **Wire support** for multi-turn tool use: `ModelRequest.exchanges` (assistant tool calls, tool results, user turns) for OpenAI-compatible (`tool_calls`, `role: tool`) and Anthropic (`tool_use`, `tool_result`, same-role merging).
  - **Agent** (`ide_ai::agent`): poll-driven state machine (Planning, PlanReady, Working, RunningTool, NeedsApproval, ReviewingProposal, Finished, Stopped, Failed). The plan request carries no workspace content and offers no tools; approving it creates an `AgentRun` grant bound to folder, epoch, provider and model, revoked when the run ends. Limits: steps, tool calls, tokens (actual or estimated), request size, tool output, files, wall clock, cost when calculable; unknown cost needs consent. Stop, revocation, sharing or trust changes, folder switch and AI off cancel the request and host work; late results are dropped. Tool output is framed as untrusted data. Per-call audit without contents.
  - **Core tool host** (`ide_core::ai_tools`): reads through the AI file context (canonical, no link escape, ignored and secret files refused), bounded listing and literal search, definitions and references through the language client under a tool purpose that never moves the caret and turns stale or replaced requests into errors, diagnostics, project info with runnable task ids, latest task results, the debugger snapshot, proposals through `proposal_from_plan` (only files the run read, at the revision read) waiting for the normal review, and configured build, check and test tasks run only with the approved `ExecutionPlan` (command, folder, environment variable names; fingerprint of the whole configuration and the permission epoch, re-checked at start).
  - **Debugger assistance:** a separate `ShareDebuggerState` permission dialog naming every destination, and AI: Stop Sharing Debugger State. The snapshot is labelled Observed (with suspend generation) and Predicted (Axiom's deterministic prediction); its revision covers suspend, thread and frame, so previews go stale on resume, new stop, frame change or stop, and chat answers are marked out of date. New commands: Explain Prediction and Suggest Fix from Debugger (edit proposal with a regression test); answers must label hypotheses.
  - **Desktop:** agent panel (objective, cost consent, plan approval, activity, files, usage and limits, task approval with details, proposal review through the common dialog, Stop, Revoke, New run); AI menu and palette entries.
  - **Fix from 018 extended CI:** cancelling a chat answer on Windows did not report Cancelled within 15 s. `AiJob::cancel` now sets the outcome to Cancelled at once (set-once slot), whatever the transport reports later; the connection is still shut down. The Windows root cause (why the shutdown did not interrupt that read) is not established.
  - ADR [0026](../adr/0026-ai-tools-and-agent.md); [AI](../architecture/ai.md#agent) page (debugger assistance, agent, tools, permissions), running and limitations updated.
- **Tests:**
  - `ide-ai`: `agent.rs` (8, scripted model and fake host): full flow with approval and actual result; injected instructions, unknown tool, traversal, extra fields and unknown task gain nothing; tool capability and unknown-cost consent; revocation mid-task and epoch change; iteration, tool-call, file, token (estimated) and time limits; actual usage and cost cap; stop while streaming; debugger grant and staleness. Registry unit tests (4), a wire exchange test and the deaf-transport cancel test.
  - `ide-core`: `ai_tools.rs` (5): reads, listing and search inside the folder (secrets, build output, `..`, links refused; sharing off refuses all); proposals only for read files and only after review; tasks refused without approval, with a changed plan, for Run actions, unknown ids and after trust revocation, and run with the approved plan (real child process, exit 101 and its stderr reported); snapshot needs a pause; a whole agent run with project info, review, approval and the real test result. `semantics.rs`: tool locations do not move the caret or open a list, and an edit makes a pending one an error. `debugger.rs`: the snapshot is labelled observed, unchanged by reading, unavailable while running and new on the next stop.
  - Desktop UI (2): the agent plans without workspace content, reads, proposes, is reviewed and applied in the dialog, finishes, and a second run stops while streaming; the debugger permission is asked, cancelled, allowed and withdrawn with nothing sent.
- **Commands (Linux x86_64; rustc 1.97.0):**
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline --no-fail-fast` passed: 473 tests, 19 ignored.
  - The new agent, tool, semantics and debugger tests and the desktop AI, agent and debugger tests ran 20 times each (10 pinned to one CPU) with no failure.
  - `python3 -m unittest discover -s tools/ci`, `selection.py check-tiers` (new targets classified fast) and the docs build passed.
- **018 extended CI** ([47580970286](https://github.com/rowan-smith/legendary-rotary-phone/actions/runs/47580970286)): Linux, macOS, real toolchains, docs and licences passed. Windows failed one test, `chat_previews_exactly_streams_cancels_retries_and_links_only_real_files` ("timed out waiting for the cancel"); see the fix above.
- **Unverified / limits:**
  - No hosted model was called; the agent is tested with scripted models and a local OpenAI-compatible server. Real three-language agent runs belong to 020.
  - Language providers contribute no tools yet; definitions and references need the file open; tools run one at a time; limits are fixed defaults.
  - Frame-change staleness is covered by the revision formula; the fake adapter has one frame, so only resume and stop are exercised end to end.

### 020 Polyglot verification and delivery

- **Delivered:**
  - **Fixture** `fixtures/polyglot/` (no binaries, environments or secrets): a Cargo workspace (`calc` library with integration test, `app` binary), a .NET solution in `.slnx` form (`Shop.Core`, `Shop.App`, xUnit `Shop.Tests`, `global.json` pinning SDK 10 with `latestFeature` roll-forward), a src-layout Python package with pytest tests (the venv is created by the test), and plain Markdown (with CJK and emoji), JSON and README files.
  - **Acceptance through the desktop app** (`apps/desktop/src/acceptance_tests.rs`, opt-in, real tools): one test per language and one mixed-workspace test, all driven through the egui app's own intents, keys, panels and dialogs.
  - **Fixes found by acceptance:** build and test commands route to the innermost project containing the active file (`run_task_action_for`); AI Explain Symbol on top-level code sends the surrounding lines instead of failing, and a request with nothing to share says "Nothing to send" (`AiError::NoContext`) instead of a misleading provider error; Python debugging of src-layout packages sets `PYTHONPATH` to the `src` folder; agent tool path errors name the unsafe path.
  - **Advisory performance:** `axiom-perf --polyglot DIR` (activation, keystrokes during activation, settled process-tree memory, idle shutdown and reactivation, mixed memory, AI context, loopback streaming overhead, cancel, typing during streaming, debugger step and prediction), and desktop startup and idle memory measured against baseline `b9d76b89`. Results and method in [performance](../performance.md#polyglot-phase-2).
  - **Docs:** user guides ([setup and capabilities](../guides/setup-and-capabilities.md), [tasks](../guides/tasks.md), [debugging](../guides/debugging.md), [AI](../guides/ai.md)), testing page section, architecture notes for routing, Python src-layout and AI context, limitations, backlog (P1-7 to P1-9, P2-5), milestones and README status.
  - **CI:** the real-toolchains job runs the acceptance tests (`cargo test --locked -p axiom-desktop acceptance -- --ignored --test-threads=1`) with each real-tool step reporting on its own (`if: !cancelled()`).
- **Tests** (opt-in; CI real-toolchains job):
  - `rust_through_the_desktop_app`, `csharp_through_the_desktop_app`, `python_through_the_desktop_app`, each: tool versions checked; hover and go to definition; a saved type error in Problems and a build failure navigated from the Tasks panel (Rust, C#); completion accepted and undone in one step; AI Explain Symbol through the preview (local fixture server); an AI edit reviewed, applied and undone as one transaction; a failing test navigated, fixed and passing; build, F9 breakpoints, F5 with the real adapter and verified source match; predictions at the call (unknown, "calls") and inside `classify(9, 2)` (`c = 16`, condition true, path, return 5) checked against Locals (`a = 9`) with the suspend generation unchanged; Explain Prediction behind the debugger-sharing dialog, the request labelled observed and predicted; F10 steps matching the prediction; the `divide` failure predicted and then observed; Shift+F5 leaving no process; AI turned off and hover, completion and build still working with no request sent.
  - `the_mixed_workspace_through_the_desktop_app`: trust dialog; discovery of Rust, C# and Python with no server, adapter or model started; servers started lazily one per language with correct roots; Unicode typing and save; Find in Files across the three languages; test routing by active file; pyright killed with `kill -9` restarts while rust-analyzer keeps its pid; the Python provider disabled and re-enabled; csharp-ls stopped after its idle grace and reactivated; the agent plans, reads Rust and Python files, is refused `../outside.txt` and `.env`, proposes one edit across both files that is reviewed and applied, runs the test task only after approval and reports "passed", with 6 audit entries and one-step undo; a 503 AI outage leaves editing working; a Python debug session and the servers end when the folder is restricted, their processes gone.
  - Unit tests for the fixes: task routing (`tasks.rs`), top-level AI context (`ai.rs`), src-layout `PYTHONPATH` (`python/tests.rs`).
  - `dotnet_real`: on a failed build the message now includes a build started Axiom's way (own process group, no stdin, same arguments, with and without the secret-name filter) and the withheld variable names, to isolate the SDK 11 failure below.
- **Commands (Linux x86_64; rustc 1.97.0, rust-analyzer 1.97.0, lldb-dap 18.1.3, .NET SDK 10.0.115, csharp-ls 0.28.0, Python 3.13 with Pyright 1.1.414 and debugpy 1.8.22):**
  - `cargo test -p axiom-desktop --offline acceptance -- --ignored --test-threads=1`: Rust, Python and mixed pass; C# passes up to debugging, which needs netcoredbg (not installable here; see CI).
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings` and `cargo test --workspace --offline --no-fail-fast` passed: 473 tests, 23 ignored (opt-in real-tool tests).
  - `cargo test -p ide-core --offline --test dotnet_real -- --ignored`: 4 passed (SDK 10.0.115). `python3 tools/ci/selection.py check-tiers` and `python3 -m unittest discover -s tools/ci` passed.
  - Docs: `npm ci` and `npm run build` passed (no broken links); the debugging guide's Mermaid chart rendered in light and dark colour schemes in Chromium with no error.
  - Performance: `axiom-perf --polyglot fixtures/polyglot --iterations 20` (twice), and `axiom --perf-startup` / `--perf-idle-memory 10` under Xvfb for this branch and baseline `b9d76b89`.
- **CI:**
  - 019 extended run [47583532576](https://github.com/rowan-smith/sorite/actions/runs/47583532576) (`aa2bdf6`): all jobs passed.
  - Extended run [47588125069](https://github.com/rowan-smith/sorite/actions/runs/47588125069) (`c8a70d8`): Linux, macOS, Windows, docs and licences passed. Real toolchains: the three per-language acceptance tests passed, **including C# with netcoredbg 3.1.3**; the older `dotnet_real` build test failed on the runner's default .NET SDK 11.0.100 (below).
  - Push runs [47588582930](https://github.com/rowan-smith/sorite/actions/runs/47588582930) (`4e29823`) passed.
  - Extended run [47607626609](https://github.com/rowan-smith/sorite/actions/runs/47607626609) (`76c6b3b`, the evidence commit): **all jobs passed** (Linux, macOS, Windows, docs, licences, real toolchains). Real toolchains: all four acceptance tests passed (`rust_`, `csharp_` with netcoredbg 3.1.3, `python_` and `the_mixed_workspace_through_the_desktop_app`), as did `dotnet_real` (4), `debug_real` (6, including netcoredbg) and the other real-tool suites. The runner used .NET SDK 10.0.404, so the SDK 11 case below was not exercised.
- **Unverified / limits:**
  - **.NET SDK 11.0.100:** Axiom's first `dotnet build Shop.slnx -nologo` of the `dotnet_real` fixture printed only the restore lines and exited 1; the same build run directly, before and after, succeeded. Not reproduced here (no SDK 11 package; downloading one was not permitted). With SDK 10 (run 47557539849 and the polyglot fixture's `global.json`) every build passes. The new diagnostics should isolate environment versus process setup on the next SDK 11 run.
  - Real tools are verified on Linux x86_64 only; the macOS and Windows jobs run the fast and extended suites with fake tools (backlog P1-7).
  - C# debugging is verified in CI only (netcoredbg cannot be installed here). No hosted AI provider was called: AI acceptance uses a local OpenAI-compatible server.
  - Performance is one VM with software rendering; activation rows are single samples per run, and the cold startup comparison with the baseline is one sample each. The C# debugger is not measured (no netcoredbg here).

## Final acceptance

Track real Rust, C# and Python desktop and debugger workflows, mixed workspace, AI-disabled operation, permission and resource safety. Mock providers and controlled HTTP fixtures are valid for deterministic AI testing; real language/debug providers are required for language acceptance. Record verification and remaining limitations here. Performance assessment is advisory, not a CI or release gate.

The numbered Phase 2 specification (§2–24) is not in this repository. The map below therefore follows the requirement areas of the implementation queue and its shared invariants, each traced to the entry above that holds its tests and commands. **Verified** means exercised by automated tests with the real integration the area needs (real tools for languages and debugging, local HTTP fixtures for AI); **partial** names what is missing.

| Area | Evidence | Status |
|---|---|---|
| Safe persistence, recovery and external changes | [001](#001-safe-persistence-and-external-changes), editor UI tests (009) | Verified |
| Persistent trust, revocation, execution gating | [002](#002-persistent-trust-and-revocation); mixed acceptance (trust dialog, restrict kills servers and debugger) | Verified |
| Owned processes and cleanup | [003](#003-owned-process-lifecycle); every acceptance test checks that processes are gone | Verified on Linux; Windows job objects and macOS groups by the fake-process suites in CI |
| Bounded LSP, DAP and AI transport | [004](#004-bounded-lsp-and-ai-transport), [corrections](#004-corrections), 015 | Verified |
| Revision-safe asynchronous core, no UI blocking | [005](#005-revision-safe-asynchronous-core); perf keystrokes during activation and streaming | Verified |
| Tiered CI and OS matrix | [006](#006-tiered-ci); Linux, macOS and Windows jobs on every extended run | Verified for fast and extended tiers; real tools on Linux only (**partial**) |
| Versioned language architecture and extensions | [007](#007-versioned-language-architecture); provider disabled and re-enabled in the mixed test | Verified |
| AI boundary, permissions, secrets | [008](#008-ai-host-boundary); agent refuses `..` and `.env`, audit, AI off sends nothing | Verified |
| Editor workflows and transactions (file, save as, recovery, conflicts, find and replace, search, Unicode, keyboard, accessible names) | [009](#009-editor-workflows-and-shared-transaction-engine); mixed test (Unicode, Find in Files) | Verified; CJK and emoji drawn as boxes, editor text not exposed to screen readers (**partial**, see limitations) |
| Semantic features (completion, hover, diagnostics, definition) | [010](#010-semantic-editor-features); per-language acceptance with rust-analyzer, csharp-ls, Pyright | Verified |
| Tasks, output navigation and terminal | [011](#011-shared-task-execution-and-terminal); acceptance build and test failures navigated | Verified |
| Rust slice | [012](#012-rust-vertical-slice); `rust_through_the_desktop_app` | Verified |
| C# slice | [013](#013-net-and-c-vertical-slice); `csharp_through_the_desktop_app` (debugging in CI with netcoredbg) | Verified with SDK 10; first build under SDK 11.0.100 failed once in `dotnet_real`, cause open (**partial**) |
| Python slice | [014](#014-python-vertical-slice); `python_through_the_desktop_app` | Verified |
| Shared debugger with lldb-dap, netcoredbg, debugpy | [015](#015-shared-debugger-and-three-real-adapters); acceptance F5, F9, F10, Shift+F5, Locals, source match | Verified on Linux |
| Deterministic prediction (assignment, branch, return, failure, unknown, no debuggee change, stale hidden) | [016](#016-deterministic-predictive-debugging); acceptance predictions compared with stepping | Verified |
| Model adapters and context engine | [017](#017-model-adapters-and-shared-context-engine) | Verified against wire fixtures; no hosted provider called by design |
| Chat, inline suggestions, reviewable edits, AI off | [018](#018-chat-ghost-text-and-reviewable-editing); acceptance Explain Symbol, AI edit and undo, AI off | Verified |
| Typed tools, bounded agent, debugger sharing | [019](#019-typed-tools-bounded-agent-and-debugger-assistance); mixed agent run, Explain Prediction with permission dialog | Verified |
| Mixed workspace (recognition, lazy activation, idle shutdown, crash isolation, routing, outage) | `the_mixed_workspace_through_the_desktop_app` | Verified |
| Advisory performance | [performance](../performance.md#polyglot-phase-2) | Recorded; advisory only, no gate |
| Documentation | Docs build; guides, capability matrix, architecture, limitations, backlog | Verified |

Out of scope, as the queue states: JetBrains parity or symbolic execution, remote or distributed debugging, every framework, a general code-running extension runtime or marketplace, remote development, unbounded or multi-agent runs, model training, vector or cloud indexes, automatic upload, installers and updates.

**Outcome:** every functional area passes with real tools on Linux. Two items stay open and are tracked as limitations rather than blockers: real tools on macOS and Windows (backlog P1-7), and the unexplained SDK 11 first-build failure.
