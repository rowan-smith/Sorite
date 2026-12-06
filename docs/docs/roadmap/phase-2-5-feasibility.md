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
| 002 | Minimal Tauri 2 + React host on the real core | Pending |
| 003 | CodeMirror replica with revision-aware sync | Pending |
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

Pending.

## 003 — CodeMirror replica

Pending.

## 004 — Bridge correctness and recommendation

Pending.
