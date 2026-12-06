---
title: Phase 2.5 feasibility
---

# Phase 2.5 feasibility: WebView frontend

:::info[Status]

Feasibility tasks 001–004 of the Phase 2.5 queue. The egui app is unchanged and remains the product frontend. Migration (tasks 005–014) waits for the owner's decision on [ADR 0027](../adr/0027-webview-frontend-candidate.md).

:::

| Task | Scope | Status |
|---|---|---|
| 001 | Architecture review, dependency review, ADR, benchmark plan | Done |
| 002 | Minimal Tauri 2 + React host on the real core | Done |
| 003 | CodeMirror replica with revision-aware sync | Done |
| 004 | Bridge correctness, measurements, recommendation | Pending |

## 001 — Architecture and baseline review

### What the repository already gives a second frontend

The core is UI-independent: `ide-core` depends on no UI crate, and every editing, file, language, trust and AI rule lives below `apps/desktop`. These interfaces can be reused as they are:

| Need | Existing interface |
|---|---|
| Session and lifecycle | `Ide::new(IdeOptions)`, `open_workspace`, `shutdown`; `IdeOptions::waker` + `Ide::poll` + `next_wakeup` (no polling loop needed) |
| Documents | `open_file`/`open_file_async`, `close_document`, `save`/`save_async`, `reload`, external-change checks, `DocumentId`, `Revision` |
| Edit validation and history | `Document::apply(edits, selection_before, selection_after, EditGroupHint)`: validated before mutating, one undo entry, typing and deletion grouping |
| Undo and redo | `Ide::undo`/`redo` (core history, selection restore) |
| Multi-place edits | `EditProposal` preflight and `apply_reviewed` ([ADR 0016](../adr/0016-shared-edit-transactions.md)) |
| Unicode | `Utf16Position`, `checked_utf16_to_char`, grapheme helpers; CRLF/BOM handled at load and save |
| Syntax | `Ide::syntax_spans(id, lines)`: never parses on the caller, revision-mapped spans |
| Trust and AI | `authorize`, permission epochs, sealed AI requests, `apply_reviewed` |
| Measurement | `metrics::process_tree_memory` (RSS and PSS for a process and all descendants) |

### What is missing

| Gap | Why it matters | Planned change |
|---|---|---|
| No "apply these changes at base revision R" API. `Ide::edit` takes an `EditCommand` at the stored selection. | A replica sends finished changes, not commands. | `ide-core` replica sync: validate a batch against a scratch rope, apply each update through `Document::apply` with its undo hint, update the selection of record. Same `after_changes` path, so syntax, diagnostics shifting and LSP sync are unchanged. |
| Undo, redo, reload and proposals change text without telling a second client what changed. | Backend edits must reach the replica incrementally. | A bounded per-document change feed recorded in `after_changes`; old revisions fall off and force a snapshot. |
| `AppliedChange` has line/column UTF-16 positions, not absolute offsets. | CodeMirror needs absolute UTF-16 offsets. | Add absolute UTF-16 offsets in `ide-text` (ropey indexes UTF-16 natively). |
| One `Selection` per document. | Multi-cursor cannot be advertised. | Feasibility sends the main selection only; multi-range selections and transactions are task 005. |
| Typing conveniences (auto-close, auto-indent) live in `Document::execute_with`. | A replica that sends finished changes bypasses them. | Feasibility uses CodeMirror's plain input and newline-with-indent; choosing one owner is task 007. |
| AI chat and agent wiring sits partly in `apps/desktop` (`ai_ui.rs`, `agent_ui.rs` call `ide_ai` directly). | A second frontend would duplicate it. | Move behind core or host commands before migrating AI (task 011). |
| `Ide` is `&mut`-only. | Tauri runs commands on a thread pool. | One owner thread with a bounded command channel. |

### Migration risks

| Risk | Mitigation |
|---|---|
| Replica divergence after rejected or reordered messages | One request in flight per document; base-revision check; length check on every answer; property tests for convergence |
| Lost input when sync fails or the WebView reloads | Unconfirmed edits kept aside and surfaced, never discarded silently |
| WebView becomes a privilege path (XSS, malicious repository content) | No plugins, narrow app commands, strict CSP, all inputs validated in Rust, trust and approvals confirmed outside the WebView |
| Memory and startup cost of a browser engine | Measured for the whole process tree, including WebView processes, on the same workloads as egui |
| Platform WebView differences (WebKitGTK, WKWebView, WebView2) | Only Linux can be tested in this environment; others are explicitly unverified |
| Second toolchain and supply chain (npm) | Minimal dependency set, lockfile committed, licences reviewed below |
| Tauri 3 is in alpha | Pin Tauri 2.13; treat 3.x as a separate decision |

### Dependency review

Checked on npm and crates.io on 2026-12-06. Only the **Use** rows are installed for feasibility.

| Package | Version | Licence | Decision | Notes |
|---|---|---|---|---|
| `tauri`, `tauri-build` | 2.13 / 2.x | MIT OR Apache-2.0 | Use | Pulls `wry`, `tao`, WebKitGTK bindings on Linux (system libraries, LGPL, dynamically linked). Tauri 3 alpha exists. |
| `@tauri-apps/api` | 2.13.0 | Apache-2.0 OR MIT | Use | `invoke` and events only; no plugins. |
| `react`, `react-dom` | 19.3.1 | MIT | Use | Presentation only. |
| `@codemirror/state`, `view` | 6.7.6, 6.44.2 | MIT | Use | Small; depend on `style-mod`, `crelt`, `w3c-keyname`, `@marijn/find-cluster-break` (all MIT). |
| `@codemirror/commands` | 6.11.2 | MIT | Use (keymaps, not history) | Pulls `@codemirror/language` and `@lezer/*` (MIT); no parser is configured. |
| `@codemirror/collab` | 6.1.1 | MIT | Use | Rebasing of unconfirmed local changes; no server code. |
| `vite`, `@vitejs/plugin-react`, `typescript`, `vitest` | 8.4, 6.3, 7.0, 5.1 | MIT / Apache-2.0 | Use (dev only) | Build and tests; not shipped. |
| `@tauri-apps/cli` | 2.13 | Apache-2.0 OR MIT | Not needed yet | `cargo build` embeds the built frontend; bundling is task 014. |
| `@codemirror/language`, `search`, `autocomplete`, `lint`, `merge` | 6.x | MIT | Defer to 007 | Must present core results, not duplicate core features. |
| `@xterm/xterm` | 6.0.0 | MIT | Defer to 010 | Terminal emulation owner to be decided. |
| `dockview` | 8.11 | MIT | Defer to 006 | Only if a simple split layout is not enough. |
| `@radix-ui/*` | 1.x | MIT | Defer to 006 | Many small packages; adopt per component. |
| `lucide-react` | 1.88 | ISC | Defer to 006 | Icons; ISC is permissive. |
| `zustand` | 5.1 | MIT | Not planned | Scoped React state is sufficient so far. |

All are permissive and compatible with AGPL-3.0-or-later and the owner's commercial relicensing. The full installed graph is checked in task 004.

### Benchmark plan

Both frontends run in the same environment, same build profile, same files. Numbers are advisory and never gate CI.

| Workload | egui (existing hooks) | Candidate | Metric |
|---|---|---|---|
| Startup, empty restricted folder | `--perf-startup` | `--perf-startup` | Process start to first frame / editor ready (CodeMirror mounted and painted) |
| Idle memory, one file open | `--perf-idle-memory 5` | `--perf-idle-memory 5` | RSS and PSS of the whole process tree, listed per process (WebKit web and network processes included) |
| Typing 300 characters in 100 KB and 900 KB Rust files | `--perf-typing 300` | `--perf-typing 300` | Per keystroke: egui frame CPU; candidate JavaScript transaction-to-paint time and Rust apply time. Not the same quantity: reported side by side, not as a ratio |
| Open 1 MB and 10 MB files | core `axiom-perf` | open command round trip | Time to editable replica, memory after open |
| Idle CPU | repaint counter | `/proc` CPU time over 10 s idle | CPU seconds |

**Evidence (001).** Files: this page, [ADR 0027](../adr/0027-webview-frontend-candidate.md), [WebView frontend bridge](../architecture/desktop-web.md), the `next-impl/` queue. Registry data from `npm view` and the crates.io API on 2026-12-06. `cd docs && npm ci && npm run build`: success. No code changed.

The rest of the specification's matrix (50 documents, splits, decorations, tab switching, AI streaming, terminal flood, language services, multiple windows) needs features the candidate does not have yet and belongs to task 013.

## 002 — Minimal Tauri 2 + React host

**Delivered.** `apps/desktop-web`: a Vite + React 19 + strict TypeScript frontend and `src-tauri`, a Tauri 2.13 host in its own Cargo workspace (root `Cargo.toml` excludes it). The host starts one session-owner thread holding a real `Ide` ([bridge page](../architecture/desktop-web.md#session-owner)), opens the folder given on the command line through the normal trust rules, and exposes `hello`, `subscribe` (an ordered Tauri IPC channel for events), `list_files`, `perf_mark` and `quit`. Closing the window asks the frontend to flush first; exit runs `Ide::shutdown` on the owner thread.

**Decisions.**

- Separate Cargo workspace, so WebKitGTK is not a build requirement of the existing jobs. Its own `deny.toml` repeats the root policy plus four MPL-2.0 exceptions (below).
- Events use a Tauri `Channel` passed to `subscribe`, not the global event system: ordered delivery and no core event permission needed.
- Jobs are closures sent over a `sync_channel` (256 slots). Commands are `async` and await a `tokio::sync::oneshot` reply, so no Tauri worker blocks on the session.
- The one capability grants exactly the app's commands (`allow-*`, generated by `tauri-build` from the list in `build.rs`) and no plugin or `core:` permission. CSP: `default-src 'self'; script-src 'self'`, no `unsafe-eval`, no remote origins; styles allow `'unsafe-inline'` because CodeMirror injects style elements. No dev server URL is configured.
- CI: `tools/ci/selection.py` sets a new `web` flag for changes under `apps/desktop-web/` or to anything `ide-core` depends on; the **WebView candidate (Linux)** job runs type check, Vitest, production build, `cargo fmt`, Clippy and tests. It is part of **CI result** only when selected.

**Tests.** `src-tauri/tests/owner.rs` (real `Ide`): new folders start restricted, root listing, stale generation refused before reaching the session, jobs run in order, a full queue answers `busy`, workspace-relative paths only (`..`, absolute, `./`, empty and a link pointing outside are refused). `tests/capabilities.rs`: one capability file, only `allow-*` app permissions matching the command list, CSP without `unsafe-eval` or remote origins, no `devUrl`, no plugins. `tools/ci/test_selection.py`: two new cases for the `web` flag.

**Commands and results** (Linux container, 4 vCPU Intel Xeon @ 2.10 GHz, Ubuntu 24.04, kernel 6.18, Rust 1.97.0, Node 22.23, WebKitGTK 2.52.6, Xvfb with Mesa llvmpipe, release builds):

| Command | Result |
|---|---|
| `npm ci && npm run build` (in `apps/desktop-web`) | tsc strict clean; 222 KB JS (70 KB gzip) without the editor |
| `cargo fmt --check`, `cargo clippy --release --all-targets -- -D warnings` (in `src-tauri`) | clean |
| `cargo test --release` (in `src-tauri`) | 7 passed |
| `python3 -m unittest discover -s tools/ci` | 28 passed |
| `cargo deny check` (in `src-tauri`) | advisories, bans, licences, sources ok (also with `unmaintained = "all"`) |
| `npm audit` (via `npm install`) | 0 vulnerabilities |

**First measurements** (same session, empty restricted folder, n = 10 each, warm). The candidate has no editor yet, so *ready* means the workbench is painted (two animation frames after React mounted). Not yet a like-for-like comparison; task 004 repeats it with CodeMirror mounted.

| | egui `axiom --perf-startup` | Candidate `sorite-web --perf-startup` |
|---|---|---|
| Ready (median, min–max) | 136.6 ms (116.5–154.3) | 829.7 ms (800.2–879.8) |
| Processes | 1 | 3 (host, WebKitWebProcess, WebKitNetworkProcess) |
| PSS / RSS at ready | 100 MiB / 123 MiB | 322 MiB / 475 MiB |

Breakdown of one candidate run: owner thread and `Ide` ready at 1.5 ms, Tauri setup at 111 ms, first JavaScript at 736 ms, painted at 805 ms. Almost all of the gap is WebView process start and page load, not Sorite code.

Idle after 5 s: host 95 MiB, WebKitWebProcess 208 MiB, WebKitNetworkProcess 22 MiB PSS (325 MiB total) versus egui 103 MiB. With `WEBKIT_DISABLE_DMABUF_RENDERER=1` the candidate drops to 194 MiB PSS and about 720–750 ms to ready (n = 3), which suggests much of the web process memory is the GPU-less rendering path of this VM. Desktop hardware needs its own measurement.

:::warning[Software rendering]

These numbers come from a VM without a GPU, like the existing [performance baseline](../performance.md). They show the order of magnitude of the WebView's cost, not what users will see on desktop hardware.

:::

**Limitations.** Linux only; macOS (WKWebView) and Windows (WebView2) not built. The folder comes from the command line; no picker, no trust change commands (by design until task 005). `quit` from a window close currently forces (no documents can be edited yet).

## 003 — CodeMirror replica

**Delivered.** A CodeMirror 6 editor in the candidate, backed by the real Rust document ([protocol](../architecture/desktop-web.md#document-sync)):

- `ide-text`: `AppliedChange` carries absolute UTF-16 offsets; `len_utf16`, `char_to_utf16_offset`, strict `checked_utf16_offset_to_char` (refuses offsets past the end or inside a surrogate pair).
- `ide-core::replica`: `Ide::sync_replica` (validate a whole batch on a scratch rope, then apply each update through `Document::apply` and the normal `after_changes` path), a bounded per-document change feed recorded in `after_changes`, `replica_changes_since`, `replica_snapshot`, `replica_state`.
- Host: `open_document`, `sync_document`, `undo`, `redo`, `save_document` (asynchronous safe save, `saved` event with the resulting state), `document_snapshot`, `document_state`, `close_document`, `syntax_spans` (viewport lines, UTF-16 offsets, tagged with the revision).
- Frontend: `DocumentSync` (one request in flight, rebasing through `@codemirror/collab`, core undo/redo/save queued behind edits, divergence check, bounded backlog, reload journal), the editor component (mounted imperatively, no CodeMirror history, `lineSeparator: "\n"`), Tree-sitter highlights from the core drawn as marks, a file list, tab, status bar (trust, caret, language, dirty, core revision, sync state), unsaved-changes prompt on close.
- `--perf-typing N FILE` and `--selftest` modes (task 004 uses them).

**Decisions.**

- Use `@codemirror/collab` only for its client-side rebasing; the core stays the only authority and does no rebasing (it answers `behind`). No CRDT or operational transform on the Rust side.
- The client sends each CodeMirror transaction as its own update with an undo hint, so the core's existing typing groups (words, caret-move boundaries) decide undo steps. Feasibility shows they match the egui editor's behaviour (*gated undo* case below).
- CodeMirror's own auto-close and auto-indent are not enabled, and the core's `execute_with` conveniences are not used by the replica path. Choosing one owner is left to task 007.
- Only the main selection is sent; multi-cursor stays disabled until the core supports it (task 005).
- Highlights: spans for the confirmed revision, mapped through unconfirmed edits, then mapped by CodeMirror. One `syntax_spans` request per confirmation, coalesced to 30 ms.

**Tests.**

| Suite | Where | Covers |
|---|---|---|
| `ide-text` unit | `document.rs` | UTF-16 offsets with astral characters, strict conversion, offsets reported by apply, undo and reload |
| `ide-core` `replica` (fast tier, 12 tests) | `crates/ide-core/tests/replica.rs` | Typing at base and one-step undo, seal boundaries, multi-change updates, `behind` with backend undo, future base, atomic refusal (surrogate split, past end, reversed, overlap, order, bad selection), size limits, feed overflow to `resync`, reload as one change, CRLF/BOM/lone CR through a save, selection-only updates, model-based convergence (40 seeds × 150 steps with backend undo/redo) |
| Host (3 + 7 tests) | `src-tauri/tests/documents.rs`, `owner.rs`, `capabilities.rs` | Wire format through the owner thread, catch-up for undo, malformed ids and revisions, spans range limit, save reported through the event channel with bytes checked on disk |
| Vitest (9 tests) | `apps/desktop-web/tests/` | Client queue against an in-memory model of the core: incremental typing, rebase over a backend edit, randomised convergence with delayed replies (20 seeds), request splitting, undo queued behind edits, divergence resync, journal replay after reload |
| WebView self-test (15 checks) | `src/perf/selftest.ts`, `scripts/selftest.py` | The real app under Xvfb, through real IPC, against the real core (task 004 lists the cases) |

**Commands and results** (same environment as 002):

| Command | Result |
|---|---|
| `cargo test -p ide-text --locked` | 43 passed |
| `cargo test -p ide-core --locked --test replica` | 12 passed |
| `python3 tools/ci/selection.py test --tier fast --packages "ide-text ide-core axiom-desktop axiom-perf"` | all passed (egui app included) |
| `cargo clippy --locked -p ide-text -p ide-core -p axiom-desktop -p axiom-perf --all-targets -- -D warnings` | clean |
| `npm run check && npm test && npm run build` | clean; 9 passed; 528 KB JS (168 KB gzip) including the self-test code |
| `cargo clippy --release --all-targets -- -D warnings && cargo test --release` (in `src-tauri`) | clean; 10 passed |
| `python3 scripts/selftest.py` under Xvfb, three consecutive runs | 15/15 checks passed each time |

A manual check with real X11 key events (`xdotool`) typed into the editor, undid with **Ctrl+Z** in word steps and saved with **Ctrl+S**; the file on disk matched each time. `xdotool type` could not send non-ASCII text in this container (locale), so real non-ASCII key input is covered only by the transaction-level self-test.

**Limitations.** The core's typing conveniences and the language-server "typed" hooks (`semantics_typed`) are not triggered by replica edits, so completion triggers and signature help would need wiring (task 007). Pasted CRLF is converted to LF by a clipboard filter, as the egui editor does; programmatic inserts are not normalised. Tauri deserialises a request before the host's size checks run, so the bound on a single IPC message is Tauri's, not ours. Syntax spans are requested for the visible lines only; no semantic tokens yet.

## 004 — Bridge correctness and recommendation

Pending.
