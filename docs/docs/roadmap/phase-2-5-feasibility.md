---
title: Phase 2.5 feasibility
---

# Phase 2.5 feasibility: WebView frontend

:::info[Status]

Feasibility tasks 001–004 of the Phase 2.5 queue, extended by 004A–004J (Tauri 3, Servo, runtime independence) at the owner's request after 004. All are done. The egui app is unchanged and remains the product frontend. The owner accepted [ADR 0028](../adr/0028-rendering-runtime-independence.md) (Tauri 2 + Wry; Servo deferred) on 2026-12-07. That selects the runtime only. Task 004K, the final hardening, is done, and migration (tasks 005–014) now waits for an architectural review under [ADR 0027](../adr/0027-webview-frontend-candidate.md). The extended recommendation is in [004J](#004j--extended-assessment-and-recommendation); the hardening results and the questions for the review are in [004K](#004k--final-feasibility-hardening).

:::

| Task | Scope | Status |
|---|---|---|
| 001 | Architecture review, dependency review, ADR, benchmark plan | Done |
| 002 | Minimal Tauri 2 + React host on the real core | Done |
| 003 | CodeMirror replica with revision-aware sync | Done |
| 004 | Bridge correctness, measurements, recommendation | Done |
| 004A | Bridge correctness fixes from the review | Done |
| 004B | Tauri 3 investigation, Tauri 3 + Wry candidate | Done |
| 004C | Servo integration investigation | Done |
| 004D | Minimal Servo candidate | Done (blocked: see section) |
| 004E | Browser compatibility matrix | Done |
| 004F | Transport independence | Done |
| 004G | Comparative performance | Done |
| 004H | Security and isolation | Done |
| 004I | Licensing and maintenance | Done |
| 004J | Extended assessment, runtime ADR | Done; ADR 0028 accepted 2026-12-07 |
| 004K | Final feasibility hardening (memory, sandbox, idle CPU, startup, renderer, IME and accessibility, native benchmark instructions) | Done; awaiting architectural review |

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

### Recommendation

**Revise, then proceed: the bridge is viable, but on this evidence the WebView costs more than the problem it solves until desktop hardware confirms the costs.**

- **Correctness: viable.** The replica model works against the real core through real IPC. Every correctness case below passed, with no lost edits, a single undo history in Rust, and safe saving intact. The core change was small: UTF-16 offsets and a bounded change feed. `Document::apply`, history, trust and persistence are reused unchanged.
- **Performance on this VM: clearly worse than egui.**
  - Startup is 7–8× slower, about 0.8–1.0 s against 0.11 s.
  - Memory is 2.4–3.4× higher: 252–359 MiB against 106 MiB PSS idle.
  - With WebKitGTK's default renderer, the web process uses CPU while idle and a keystroke takes two frames to paint.
  - Most of that cost is the GPU-less DMA-BUF path of this VM. Disabling it gives one-frame typing and near-zero idle CPU. Real desktop GPUs, WKWebView and WebView2 have not been measured.
- **Security: acceptable.** Only the app's own commands are exposed; there is no Tauri plugin and no filesystem, shell or network access from JavaScript. Every input is validated and bounded. The trust boundary is new and must stay narrow.
- **Licensing: acceptable.** All runtime dependencies are permissive. Four MPL-2.0 Rust crates come in via Tauri's HTML tooling and one MPL-2.0 npm build tool (`lightningcss`, build-time only, not shipped). MPL-2.0 is file-level copyleft and compatible with AGPL-3.0-or-later and commercial relicensing.
- **Complexity: significant but bounded.** The candidate adds a second toolchain (npm), a second Cargo workspace, a client sync queue with rebasing, and three WebView engines to test. Tasks 005–014 re-implement the whole egui workbench.

**Proposed next step (needs approval):** before 006–014, add one evidence task that measures the candidate and egui on real desktop hardware (Linux with a GPU, macOS, Windows) and checks IME and a screen reader in the WebView. Migrate only if startup and memory are acceptable there and IME/accessibility actually work. Those are the reasons to switch. Otherwise retain egui and keep this candidate as a record. Task 005 (production bridge) can proceed in parallel because it only hardens code that exists.

Alternatives: proceed with 005–014 as queued (accepts the measured cost now), or retain egui and close Phase 2.5 (keeps the fast frontend and leaves IME, bidi and accessibility to hand-written code).

### Correctness evidence

The **WebView self-test** (`sorite-web --selftest` driven by `scripts/selftest.py`, real app under Xvfb, real IPC, real `Ide`) runs 13 in-app checks and 2 on-disk checks:

| Check | Result |
|---|---|
| Workspace starts restricted; paths stay inside it | pass |
| Malformed and stale requests (bad ids, revisions, generations, ranges) refused | pass |
| Unicode: astral, combining, RTL; a change splitting a surrogate pair refused | pass |
| Lone CR stays one character; CRLF file shows LF | pass |
| Rapid typing (2000 keystrokes without waiting) converges | pass |
| Delayed acknowledgements (random 0–40 ms) converge | pass |
| Backend edit while local edits are unconfirmed: both kept | pass |
| Undo and redo run in the core after pending edits | pass |
| Save waits for pending edits; CRLF and BOM kept on disk | pass |
| Unconfirmed edits bounded: typing pauses, nothing lost | pass |
| Syntax spans tagged with the core revision | pass |
| Frontend reload: same session, journaled edit replayed | pass |
| Saved bytes on disk; file outside the workspace untouched | pass |

Release build, 15/15 in each of four runs (three in task 003, one here); debug build in CI. The model-based tests (`ide-core` `replica`, 40 seeds; Vitest, 20 seeds with delayed replies) cover the same protocol without a WebView.

**Not verified:** IME composition with a real input method (the container cannot send it), screen readers, macOS and Windows WebViews, AI proposals applied while the replica has unconfirmed edits (same `behind` path as backend undo, but not exercised; the candidate has no AI UI).

### Measurements

Same environment as 002 (VM, 4 vCPU, Xvfb, Mesa llvmpipe, release builds). Both apps were run by `scripts/compare.py --runs 10`, with a fresh configuration directory per launch. Memory is PSS summed over the whole process tree (the candidate has 3 processes, egui has 1).

| Workload | egui | Candidate | Candidate, `WEBKIT_DISABLE_DMABUF_RENDERER=1` |
|---|---|---|---|
| Startup to first frame / ready, empty folder (median, n = 10) | 110 ms | 812 ms | — |
| Startup with a small Rust file open (n = 10) | 125 ms | 926 ms | 793 ms¹ |
| Startup with a 1 MB / 10 MB text file (n = 3) | 116 / 110 ms | 928 / 1055 ms | — |
| Startup with one 1 MB line (n = 3) | 111 ms | 878 ms | — |
| PSS at ready, small file | 106 MiB | 370 MiB | 233 MiB¹ |
| PSS at ready, 10 MB file | 114 MiB | 470 MiB | — |
| Idle memory after 5 s, small file | 106 MiB | 359 MiB (host 100, web 238, network 22) | 252 MiB¹ |
| Idle CPU over 10 s, file open | 0.00 s | 2.17 s | 0.13 s¹ |

¹ 100 KB Rust file, n = 5 for startup, n = 1 for memory and idle CPU.

**Typing** (`--perf-typing 300`, one keystroke per frame at the start of the file, three runs each, medians of the run medians):

| | egui frame CPU (median / p95) | Candidate JS transaction (median / p95) | Candidate keystroke to next frame (median / p95) |
|---|---|---|---|
| 100 KB Rust | 1.4 / 2.1 ms | 1 / 3 ms | 35 / 44 ms (idle frame interval 16 ms) |
| 900 KB Rust² | 1.2 / 1.4 ms | 1 / 4 ms | 34 / 42 ms |
| 100 KB Rust, DMA-BUF renderer off | — | 1 / 3 ms | 13 / 17 ms |

² Run by hand three times after the harness fix below (`axiom --perf-typing 300`, fresh configuration each time). egui reported no syntax reparse time for this file in any run; its typing metric reads the worker's latest parse. The cause was not investigated.

The columns are not the same quantity. egui reports CPU for the frame it renders. The candidate reports CodeMirror's transaction (state and DOM update, timer resolution 1 ms in WebKit), then the time until the next animation frame, which includes WebKit's layout, paint and compositing. Across 100 calls the bridge's IPC round trip had a median under 1 ms and a p95 of 1–3 ms. Every run converged with the core, and the queue drained within 2 ms of the last keystroke.

**What the numbers say.** The app's own work per keystroke is about 1 ms in both. On this VM, with WebKitGTK's default renderer, an edit makes the WebView miss a frame and the idle editor costs about 20% of a core. In a diagnostic build, turning CodeMirror's caret blink off halved the web process's idle CPU, and turning the DMA-BUF renderer off removed nearly all of it. Startup cost is the WebView process and page load (first JavaScript runs at about 760 ms); Sorite's own setup takes about 110 ms in both apps.

:::warning[Software rendering]

Everything here ran without a GPU. The renderer findings in particular may not hold on desktop hardware, and WKWebView (macOS) and WebView2 (Windows) were not measured. Neither app's numbers are a gate.

:::

**Harness fix.** egui's `--perf-typing` reported "open a file" when a large file had not finished opening in the background by the first frame (the 900 KB case failed in every run). It now waits up to 30 s for the file. This changes only the measurement mode.

### Dependency and licence check

| Command | Result |
|---|---|
| `cargo deny --config deny.toml check` (in `src-tauri`, full graph) | advisories, bans, licences, sources ok |
| `npm audit --omit=dev` | 0 vulnerabilities |
| `package-lock.json` licences | runtime: 16 MIT, 1 Apache-2.0 OR MIT; build-only: MIT, Apache-2.0, ISC, BSD-3-Clause, MPL-2.0 (`lightningcss` and its platform packages, used by Vite, not shipped) |

### Commands and results

| Command | Result |
|---|---|
| `DISPLAY=:99 python3 apps/desktop-web/scripts/compare.py --runs 10` | completed (run twice; egui's 900 KB typing failed in both because of the harness race below, so that row was run by hand after the fix) |
| `python3 scripts/selftest.py` (release, in `apps/desktop-web`) | 15/15 |
| `npm test` | 9 passed |
| `cargo clippy --locked -p axiom-desktop --all-targets -- -D warnings`, `cargo fmt --all -- --check` | clean |

**Limitations.** One VM and one run of the comparison. Idle CPU and memory with the DMA-BUF renderer off were single runs. Only Linux was measured. IME and accessibility, which are the main reasons to consider a WebView, are not yet verified.

## 004A — Bridge correctness fixes

Baseline for the extended tasks: `763ecfa` (004), Tauri 2.13.0, wry 0.58, WebKitGTK 2.52.6, `@codemirror/*` 6.x as locked in `package-lock.json`.

Each risk from the review, what was found, and what changed:

| Risk | Reproduced? | Change | Regression test |
|---|---|---|---|
| Lost acknowledgement applies an edit twice | Yes (by reasoning and test): the retry used the same base, so the core answered `behind` with the client's own edits, which were then rebased as remote changes | Transaction ids; the in-flight request is repeated unchanged; core answers `duplicate` | `ide-core` `repeated_transaction_after_a_lost_reply_is_not_applied_twice`; Vitest *lost acknowledgement* (2); self-test *lost acknowledgements* |
| Lost undo reply undoes twice | Yes, same mechanism | Undo/redo carry ids; core records them (`replica_history`) | `repeated_undo_transaction_undoes_once`; Vitest; self-test |
| Reload during an in-flight request | Yes: the journal held the in-flight edits, which could already be applied | Journal v2 keeps the in-flight id; `probe_transaction` tells whether it was applied and abandons it if not | `probing_an_unknown_transaction_abandons_it`; Vitest *reload while … applied* and *… not applied* |
| Conflict overwritten by sync status | Yes: `conflict` was a status kind and the next `synced` replaced it | Separate sticky conflict, stored with the journal, cleared only by the user | Vitest *a conflict stays until resolved* |
| Oversized, stale or unreadable journals | Yes: an oversized journal was skipped and the older one stayed; unreadable ones were deleted | Oversize removes the old journal and is reported; unreadable or other-session journals become conflicts; storage errors are caught | Vitest *unreadable, stale and oversized journals* |
| Queue bounded by count only | Yes | 8 Mi inserted code units also pause typing; single edits over 4 Mi refused | Vitest *bounded by size* |
| Divergence detected by length only | Yes: same-length corruption went unnoticed | Idle content digest compared with the core | `digest_covers_content_not_only_length`; Vitest *digest*; self-test *content digest* |
| Failed undo/redo/save dropped from the queue | Yes: the operation was removed before the request | Removed only after a reply | Vitest *failed undo and save requests stay queued* |
| Synchronous open blocks the owner | Yes: `open_document` used `Ide::open_file` | Background open (`open_file_async`, new `Ide::is_opening`), answered later from the owner's poll | `background_open_reports_progress`; host `digest_and_background_open_over_the_bridge` |
| Aggregate change-feed memory | Yes: 4 MiB × every open document | 16 MiB global budget, largest feeds trimmed first | `change_feeds_share_a_global_memory_budget` |

**Commands and results** (same container as 004):

| Command | Result |
|---|---|
| `cargo test -p ide-core --test replica` | 20 passed (12 before) |
| `python3 tools/ci/selection.py test --tier fast --packages "ide-core axiom-desktop"` | all passed |
| `cargo clippy -p ide-core -p ide-text -p axiom-desktop --all-targets -- -D warnings`, `cargo fmt --all -- --check` | clean |
| `cargo test --release`, `cargo clippy --release --all-targets -- -D warnings` (in `src-tauri`) | 12 passed; clean |
| `npm run check && npx vitest run` | clean; 19 passed (9 before) |
| `python3 scripts/selftest.py` (release, Xvfb) | 17/17 |

**Limitations.** The lost-reply tests drop replies in the transport wrapper after the core processed the request; a real IPC failure mode with partial delivery was not produced. Request order from one page is assumed to be preserved up to the owner queue (Tauri commands from one page are dispatched in order, but this was not proven for a page being torn down). The digest check is linear and skipped above 32 Mi code units. The conflict UI is a banner with copy and discard; merging is task 005.

## 004B — Tauri 3 investigation and Tauri 3 + Wry candidate

**Result: the candidate runs unchanged on Tauri 3.0.0-alpha.6 with Wry.** The same React/CodeMirror bundle, the same shell source (`src-tauri/src/app.rs`) and the same session host pass the full WebView self-test (17/17). Only the runtime selection in `main` differs.

**What Tauri 3 is today** (crates.io and the official [migration guide](https://v3.tauri.app/start/migrate/from-tauri-2/), checked 2026-12-07):

| Item | Finding |
|---|---|
| Version, status | `tauri` 3.0.0-alpha.6 (2026-11-06); `tauri-build`/`tauri-macros`/`tauri-utils` alpha.4, `tauri-runtime` alpha.5, `tauri-runtime-wry` alpha.6. Alpha: the guide says to keep production apps on 2.x. Latest stable is 2.13.0 (2026-11-28). |
| Runtimes | Selected with `Builder::runtime(...)`; official runtimes are `tauri-runtime-wry` (system WebView) and `tauri-runtime-cef` (bundled Chromium). No official Servo runtime. Third-party runtimes implement `tauri_runtime::Runtime` (`RuntimeInitAttrs`, `custom_scheme_url` on the handle, GTK types as raw pointers). |
| Commands, events, `ipc::Channel`, `State`, `Manager`, `RunEvent`, `WindowEvent` | Our usage compiled without changes once the shell was generic over `R: Runtime` |
| JavaScript API | The existing `@tauri-apps/api` 2.x `invoke` and `Channel` worked against alpha.6 in every self-test case (the guide recommends `@next`; not needed for what we use) |
| Capabilities | Capability files unchanged. Per-command permission files are no longer written into the crate (`OUT_DIR` instead); our `build.rs` is shared via `include!` |
| Build | Rust 1.95+, edition 2024 (both already met). Separate workspace, release build from cold cache 265 s |
| Wry stack | alpha.6 pins **older** wry 0.57.4 / tao 0.37.3 / webkit2gtk 2.0.2 than Tauri 2.13 (wry 0.58.2 / tao 0.38 / webkit2gtk 3.1). An upgrade to Tauri 3 today is not an upgrade of the WebView layer |
| Platforms | Linux built and tested here; macOS, Windows and mobile not built |

**What changed in the repository** (reversible; the Tauri 2 candidate stays the default):

- `apps/desktop-web/session-host` (new crate `sorite-session-host`): the owner thread, document bridge and wire types moved out of `src-tauri`, unchanged. It has no Tauri dependency; every host and a future local or remote transport reuse it. Its own workspace and lockfile; CI runs `fmt` and Clippy on it.
- `src-tauri/src/app.rs`: `run` takes the `tauri::Builder<R>` and the three commands that receive an `AppHandle` are generic over the runtime. `src-tauri` re-exports the session host, so its tests are unchanged.
- `apps/desktop-web/hosts/tauri3-wry`: a 30-line `main.rs` that includes the same `app.rs` and selects `tauri_runtime_wry::Wry`; configuration copied from `src-tauri` with its own identifier. Not in CI.

Build and run:

```sh
cd apps/desktop-web && npm ci && npm run build
cd hosts/tauri3-wry && cargo build --release --locked
SORITE_WEB=hosts/tauri3-wry/target/release/sorite-web-tauri3 xvfb-run python3 ../../scripts/selftest.py
```

**Footprint** (release, Linux x86-64): stripped binary 24.1 MiB (Tauri 3) vs 23.6 MiB (Tauri 2); 419 vs 372 unique normal dependencies (`cargo tree -e normal`); 501 vs 475 lockfile packages.

**Not verified:** Tauri 3 on macOS or Windows, CEF, bundling (`bundle.active` is off in both), and performance (task 004G).


## 004C — Servo integration investigation

**Result: one integration is usable for an evaluation, and none is official.** `tauri-runtime-servo` 0.1.0 (a community crate) builds and runs a Tauri 2 window with working IPC here, but only with Tauri pinned to 2.11.5 and Servo 0.5. Verso, the NLnet-funded route, is archived. Tauri 3 has no Servo runtime. Sources were checked on 2026-12-07 (crates.io, GitHub, the crate source in the Cargo registry).

| Integration | Status | Tauri | Servo | Model | Platforms | Verdict |
|---|---|---|---|---|---|---|
| [copse-dev/tauri-runtime-servo](https://github.com/copse-dev/tauri-runtime-servo) | Community, experimental: its README says none of the API is stable. Crate 0.1.0 published 2026-08-24; Dependabot bumps to Servo 0.6 and 0.7 were closed unmerged (#16, #19, last activity #22 on 2026-11-17). Grew out of wry PR #1797; wry maintainers prefer separate runtime crates. | `tauri-runtime` ^2.11.3, which in practice needs `tauri` ≤ 2.11.5 (see below). Not Tauri 3. | `servo` ^0.5 (Servo commit 77fccacc, 2026-08-04). Current Servo is 0.8.0 (2026-11-07). | **In process**: libservo statically linked into the app; Tao for windows | Windows, macOS, Linux X11. No Wayland, no mobile | **Evaluate (004D)** |
| [versotile-org/tauri-runtime-verso](https://github.com/versotile-org/tauri-runtime-verso) + [Verso](https://github.com/versotile-org/verso) | Verso archived 2025-10-08, README says no longer maintained. The runtime is not on crates.io. This is the project NLnet funded as [Servo Webview for Tauri](https://nlnet.nl/project/Tauri-Servo/) (grant 2022-08 to 2024-03). | Tauri 2 | Servo pinned by the Verso build | **Separate process** (`versoview` prebuilt binary, IPC over a channel) | Prebuilt binaries for desktop | **Not viable**: unmaintained engine wrapper |
| [servo/servo](https://github.com/servo/servo) embedding (crate `servo`) | Official Servo embedding API, roughly monthly releases (0.5 Aug, 0.6 Sep, 0.7 Oct, 0.8 Nov 2026). API still changes between releases. | None: a Tauri runtime must be written on top | 0.8.0 | In process | Desktop; Linux X11/Wayland via the embedder | Only via a runtime crate; writing our own runtime is a general-purpose browser integration Sorite should not own |
| [tauri-apps/tauri](https://github.com/tauri-apps/tauri) runtime interface | Official. `tauri_runtime::Runtime` is a public trait; Tauri 3 ships `tauri-runtime-wry` and `tauri-runtime-cef` only | 2.x and 3.0 alpha | — | — | — | Tauri 3 + Servo would need someone to port a Servo runtime to the alpha trait; out of scope (stop condition: no substantial fork) |

Other forks of the runtime exist (EinTim23, Airodonack, legatus-ai, leynos, Turvo). None is published or more active than copse-dev; not evaluated.

**How `tauri-runtime-servo` works** (from its 0.1.0 source):

- Rendering goes through Servo's `WindowRenderingContext` / `OffscreenRenderingContext`, i.e. OpenGL/EGL (WebRender). `softbuffer` is only used for transparent windows on Windows. Here it ran on Mesa llvmpipe (software GL) under Xvfb; GPU behaviour is untested.
- IPC does not use Tauri's custom-protocol `invoke`: Servo cannot read custom-protocol request bodies, so the app must call `Builder::invoke_system(INVOKE_SYSTEM_SCRIPT)`, which routes `invoke` through `window.ipc.postMessage`. Commands, capabilities and `ipc::Channel` stay on the Tauri side; only the transport inside the window changes.
- An optional `patched-servo` feature applies 24 Servo patches, 5 Stylo patches and 1 CSP patch (native SVG, `contenteditable` fixes, `:has()`), and needs a `[patch]` section in the app's workspace. The unpatched build is evaluated first; carrying that series would make Sorite maintain a browser fork, which the brief rules out.
- Licence: the runtime is Apache-2.0 OR MIT. Servo is MPL-2.0 (file-level copyleft); SpiderMonkey comes in through `mozjs_sys` 140.14 as a downloaded prebuilt static library (MPL-2.0). Covered in 004I.
- Isolation: the engine, its JavaScript VM and the Sorite core share one process and one address space. A WebView crash or memory-safety bug in SpiderMonkey/WebRender is a crash of the editor. Wry instead talks to a separate WebKitGTK/WebView2/WKWebView process set. Covered in 004H.

**Probe** (scratch crate, not committed; becomes the 004D host):

- Version pinning was needed to compile at all. `tauri` 2.13 pulls gtk 0.19 while the runtime uses gtk 0.18 (`gtk-sys` links twice); `tauri-runtime` 2.12 changed the trait (`no_redirection_bitmap`, `set_fullscreen_on_monitor`, `primary_monitor` returns `Result`); `tauri` 2.11.6 with `tauri-macros` 2.8 fails (`UnexpectedMenuKind`). Working set, all released on or before the runtime's publish date: `tauri` =2.11.5, `tauri-runtime` =2.11.3, `tauri-macros`/`tauri-codegen`/`tauri-build` =2.6.3, `tauri-utils` =2.9.3, plus `cargo update -p pkcs1 --precise 0.8.0-rc.4` (an `rsa` pre-release mismatch).
- System packages beyond the Wry set: clang, lld, cmake, gperf, and dev packages for dbus, freetype, GLES/EGL, glib, harfbuzz, lzma, udev, unwind, Vulkan, X11/xcb/xmu, xkbcommon-x11, fontconfig. Linking used `-fuse-ld=lld`.
- Build: about 25 minutes of compile across attempts on 4 vCPU; the last full release build of the probe took 534 s. Target directory 5.2 GB. Binary 179 MB, 135 MB stripped (Wry candidate: 23.6 MiB stripped). 987 lockfile packages, 968 unique dependencies, without `ide-core`.
- Run under Xvfb: the window and page came up (Tauri `setup` at 125 ms), user agent `Servo/0.5.0 Firefox/140.0`, `__TAURI_INTERNALS__` present, a `ping` command returned 42 over the postMessage bridge. CSS grid, `contentEditable`, `beforeinput` and `requestAnimationFrame` were present; `:has()` was not. On exit the process printed `MutexImpl::~MutexImpl: pthread_mutex_destroy failed` (SpiderMonkey teardown) and Mesa printed DRI3 warnings. Exit status is checked in 004D.

**Decision for 004D:** build the minimal candidate on Tauri 2.11.5 + `tauri-runtime-servo` 0.1.0 (unpatched), reusing the shared shell and session host. Tauri 3 + Servo is blocked: there is no runtime for the Tauri 3 trait, and writing one is the kind of engine integration the brief excludes.

**Not verified:** macOS and Windows builds, Wayland, GPU rendering, the `patched-servo` feature, Servo 0.6–0.8 with this runtime.

## 004D — Minimal Servo candidate

**Result: the candidate builds and the bridge works, but the editor is not usable on stock Servo.** The Tauri 2 shell, session host and React/CodeMirror bundle compile unchanged against `tauri-runtime-servo` 0.1.0. With the product CSP the page stays blank. With CSP switched off (a diagnostic build only), 13 of the 15 bridge checks pass, but real mouse and keyboard input never reaches the page and the process crashes on exit. Each failure below is an engine or runtime limitation, not a frontend or core one. Under the brief's stop conditions (no extensive Servo patches, no weakened security, no open-ended Servo repair), the Servo slice stops here.

**What was built** (`apps/desktop-web/hosts/tauri2-servo`, own workspace and lockfile, not in CI):

- `main.rs` includes the same `src-tauri/src/app.rs` and selects `tauri_runtime_servo::Servo` with `invoke_system(INVOKE_SYSTEM_SCRIPT)`. Configuration and capabilities are copied from the Wry hosts with the same CSP.
- The only difference from the other hosts is that `env_logger` is not initialised. libservo installs its own global logger and panics (`Failed to set logger.: SetLoggerError`) if the app has already set one.
- Pins as found in 004C: `tauri` =2.11.5, `tauri-runtime-servo` =0.1.0 (Servo 0.5.0), `pkcs1` 0.8.0-rc.4. 1,029 lockfile packages, 1,010 unique normal dependencies including `ide-core`.
- Release build from a warm Servo cache: 21 min (1,253 s) on 4 vCPU. Each relink after a frontend change: 6 min, because the frontend is embedded at compile time. Binary 570 MiB with line tables, 138 MiB stripped.

```sh
cd apps/desktop-web && npm ci && npm run build
cd hosts/tauri2-servo
RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo build --release --locked          # product CSP
TAURI_CONFIG='{"app":{"security":{"csp":null}}}' \
  RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo build --release --locked        # diagnostic only
SORITE_WEB=target/release/sorite-web-servo xvfb-run python3 ../../scripts/selftest.py
```

**Vertical slice** (Linux x86-64 VM, Xvfb, Mesa llvmpipe, 2026-12-07):

| Step | Result | Evidence |
|---|---|---|
| Build against the shared shell and session host | Passed | No source changes beyond the logger |
| Launch, window, first paint | Passed | File list and empty editor rendered (CSP off). `ready` mark at 295 ms after process start in one run; measured properly in 004G |
| Load the app under the product CSP | **Failed** | `Fetching module script failed Blocked by Content-Security-Policy`; the page stays blank. Cause: the app is served from `tauri://localhost`, which the URL standard gives an opaque origin, so CSP `'self'` can never match. The runtime's own patch notes describe the same thing (patches 0008 + csp-0001). |
| Restricted workspace, path checks | Passed (CSP off) | Self-test: "workspace is restricted…", "malformed and stale requests are refused", file outside the workspace untouched |
| List files, open | Passed (CSP off) | Through the self-test's bridge calls |
| Tree-sitter highlighting | Passed (CSP off) | "syntax spans are tagged with the core revision" |
| Edit and incremental sync | Passed (CSP off) | Rapid typing (2,000 transactions), delayed and lost acknowledgements, unicode, bounded queue. Edits are dispatched as CodeMirror transactions, not as real keystrokes |
| Undo and redo through Rust | Passed (CSP off) | "undo and redo run in the core after pending edits" |
| Safe save | Passed (CSP off) | CRLF + BOM bytes on disk exact |
| Backend edits | Passed (CSP off) | "backend edit while local edits are unconfirmed: both kept" |
| Journal and reload recovery | **Failed** | `SecurityError: Cannot access sessionStorage from opaque origin`. The sync layer already treats storage errors as "no journal" (no crash, no loss of confirmed edits), but unconfirmed edits do not survive a reload. Same root cause as the CSP failure. |
| Real pointer and keyboard input | **Failed** | Clicks and keys sent with xdotool produced no DOM events at all (`mousemove`, `mousedown`, `keydown` listeners logged nothing; no Servo or runtime log lines at `RUST_LOG=trace`). Tried with and without a window manager (openbox), with pointer motion before each click. Control: the Wry build received the same xdotool sequence and saved the typed text. Root cause not isolated. Separately, the runtime's notes say stock Servo does not route keyboard input into `contenteditable` (its patch 0002), which CodeMirror depends on; that is not verified here because no input arrived. |
| Close and clean exit | **Failed** | Exit status 139 (SIGSEGV) in 3 of 3 runs. gdb: `mozilla::detail::MutexImpl::~MutexImpl` in `__run_exit_handlers`, after the runtime calls `std::process::exit` while Servo threads still hold SpiderMonkey mutexes. Files saved before exit were intact. |

Self-test with CSP off: 13 of 15 cases pass. The two reload cases fail for the storage reason above. The harness change in this task makes it report that instead of hanging when `sessionStorage` throws.

**What would be needed, and why it is not done here:**

- **Origin, CSP and storage:** the runtime's optional `patched-servo` set (Servo 0001 + 0008, `content-security-policy` csp-0001) gives `tauri://localhost` a tuple origin. Using it means building against forks of Servo, Stylo and the CSP crate pinned by git revision, which bring the full series of 24 + 5 + 1 patches. That is a browser fork Sorite would have to track, which the brief excludes. Running without CSP is not acceptable for the product (004H).
- **Input:** an unexplained input-delivery failure in the runtime or engine. Repairing it is open-ended Servo or runtime work, which the brief also excludes.
- **Exit crash:** needs a teardown fix in the runtime (shutting Servo down before `exit`) or in mozjs.

**Tauri 3 + Servo:** not built. No Servo runtime implements the Tauri 3 alpha runtime trait (004C).

**Not verified:** GPU rendering, Wayland, macOS and Windows, the patched build, IME and accessibility (no input reached the page).

## 004E — Browser compatibility matrix

**Result: WebKitGTK (Tauri 2 and Tauri 3) and Chromium pass everything that could be run here. Stock Servo fails 9 of 36 in-page checks and all real-input checks.** Tauri 2 and Tauri 3 use the same system WebKitGTK (2.52.6), so their results are identical. That is expected: the Tauri version does not change the engine.

**How each item was checked** (Linux x86-64 VM, Xvfb, Mesa llvmpipe, 2026-12-07):

- **In-page checks** (`src/perf/compat.ts`, 36 checks): run inside the real WebView with `--compat`, driven by `scripts/compat.py BINARY`. Each check does the operation and inspects the result: layout boxes, computed styles, CodeMirror state, DOM. No check passes because a feature name merely exists.
- **Real input in the Tauri hosts** (`scripts/input_check.py BINARY`): xdotool sends XTEST pointer and keyboard events (the same path as physical devices) to the real app with the real core. It opens a file, types, uses Enter, Backspace and arrows, undoes through the core, copies and pastes through the X clipboard, saves, and checks the bytes on disk.
- **Chromium** (`node scripts/compat-browser.mjs [--scale 2]`): a loopback test host serves `dist/` with no core. It runs the same in-page checks, then sends Playwright keyboard, pointer, clipboard and CDP IME input to a CodeMirror editor and reads the document back.
- **Servo** uses the CSP-off diagnostic build from 004D. With the product CSP the page is blank, so every item fails.

| Area | Item | Tauri 2 + WebKitGTK | Tauri 3 + WebKitGTK | Tauri 2 + Servo (CSP off) | Chromium 158 |
|---|---|---|---|---|---|
| React, bundle | Mount, effect order, unmount cleanup; ES2022 bundle | Passed | Passed | Passed | Passed |
| Layout | Flex, grid, custom properties and theme switch, overflow scroll, panel resize reflow | Passed | Passed | Passed | Passed |
| Layout | Inline SVG geometry | Passed | Passed | **Failed** (0×0 box) | Passed |
| Layout | CSS `:has()` | Passed | Passed | **Failed** (not applied) | Passed |
| Layout | Modal `<dialog>` opens and takes focus | Passed | Passed | Passed | Passed |
| Focus | Programmatic focus and restore | Passed | Passed | Passed | Passed |
| CodeMirror | `contenteditable` DOM, multiple ranges drawn, DOM selection sync, caret coordinates | Passed | Passed | Passed | Passed |
| CodeMirror | `posAtCoords` round trip (hit testing) | Passed | Passed | **Failed** (position 9 for 5) | Passed |
| CodeMirror | `beforeinput` (synthetic), composition events | Passed | Passed | Passed | Passed |
| CodeMirror | Grapheme clusters (ZWJ emoji, combining mark), bidi spans, CJK/emoji fallback widths, ligature control | Passed | Passed | Passed | Passed |
| CodeMirror | Mark decorations, wavy underline, gutter alignment, tooltip at anchor, DOM update on transaction | Passed | Passed | Passed | Passed |
| CodeMirror | Ghost-text widget after line end | Passed | Passed | **Failed** (drawn at 131 px, line ends at 173 px) | Passed |
| CodeMirror | 200k-line document: viewport-only DOM, scroll to end | Passed | Passed | **Failed** (viewport stayed at the top) | Passed |
| CodeMirror | 1 MB single line, caret at end | Passed | Passed | Passed | Passed |
| Platform | Async clipboard API | Passed | Passed | **Failed** (missing) | Passed |
| Platform | `sessionStorage` (edit journal), secure context, tuple origin | Passed | Passed | **Failed** (opaque origin, 004D) | Passed |
| Platform | ResizeObserver, IntersectionObserver | Passed | Passed | Passed | Passed |
| Accessibility | Editor is a multi-line textbox and takes focus | Passed | Passed | Passed | Passed |
| Real input | Click to open and place caret, type, Ctrl+S, bytes on disk | Passed | Passed | **Failed** (no input reaches the page) | Passed (no core: document read back) |
| Real input | Enter, Backspace, arrows | Passed | Passed | **Failed** | Passed |
| Real input | Ctrl+Z through the core | Passed | Passed | **Failed** | Not applicable (no core) |
| Real input | Copy and paste through the system clipboard | Passed | Passed | **Failed** | Passed |
| Real input | Keyboard only: Tab into the editor | Not run | Not run | Not run | Passed |
| IME | Composition through the platform input method | Not run (no IBus/Fcitx in the VM) | Not run | Blocked (no input) | Passed via CDP `imeSetComposition` (not an OS input method) |
| Accessibility | Screen reader (Orca, VoiceOver, Narrator) | Not run | Not run | Not run | Not run |
| HiDPI | Scale 2 | Passed (`GDK_SCALE=2`, all 36 checks, `devicePixelRatio` 2) | Not run | Not run | Passed (`deviceScaleFactor` 2, 42/42) |
| Runtime integration | Typed IPC, structured errors, ordered change feed, bounded queue (backpressure), lifecycle, reload | Passed (self-test 17/17) | Passed (self-test 17/17, 004B) | 13/15: reload fails (storage) | Not applicable |
| Runtime integration | Close and clean exit | Passed (exit 0) | Passed (exit 0) | **Failed** (SIGSEGV, 004D) | Not applicable |
| Runtime integration | Streaming, cancellation | Not run: the candidate has no streaming or cancellable commands yet (004F) | Not run | Not run | Not applicable |

Firefox: **not run**. No Firefox build is installed here, and the environment does not allow installing Playwright browsers. Totals: Tauri 2 36/36 in-page and 4/4 real input; Tauri 3 36/36 and 4/4; Servo 27/36 and 0/4; Chromium 42/42 at scale 1 and at scale 2.

**What this does not show:** behaviour on GPU drivers, Wayland, macOS (WKWebView) or Windows (WebView2), with a real input method, or with assistive technology. Those remain the open items from the 004 recommendation.

## 004F — Transport independence

**Result: the frontend now reaches the core only through a small typed `Transport` interface. One Tauri adapter serves Tauri 2, Tauri 3 and the Servo runtime.** Design: [WebView frontend bridge, Transports](../architecture/desktop-web.md#transports).

| Requirement | Status | How it was checked |
|---|---|---|
| Components never import Tauri | Done | Vitest `transport.test.ts`: fails if any module other than `src/bridge/tauri.ts` imports `@tauri-apps`, or if a component imports the adapter. Verified to fail when a violation is added. `main.tsx` picks the adapter and passes it to `App` |
| Typed client, structured errors | Done | `Commands` maps each of the 16 commands to its argument and reply types (no string-keyed gateway on either side). Adapter failures become `{kind: "transport"}`; host errors pass through unchanged (Vitest) |
| Events | Done | `subscribe(generation, onEvent)`; ordering tested with the in-memory adapter, and over real IPC by the self-test's backend-edit case |
| Transactions, session identity | Done (004A) | Base revision + transaction id; generation added by the client (Vitest checks the exact arguments sent) |
| Capability discovery | Done | `hello` returns `protocol: 1` and `capabilities` from `sorite-session-host` (`PROTOCOL_VERSION`, `CAPABILITIES`), the same for every transport. The client refuses an unknown version (Vitest) |
| Cancellation | Partial | Client-side `AbortSignal` on read calls (`listFiles`, `open`, `spans`) rejects with `cancelled` (Vitest). Nothing on the host can be cancelled yet, because no command is long-running |
| Streaming | Not built | No streaming command exists yet. The intended shape is events with a request id over the same subscription, bounded |
| Adapters | Tauri IPC, in-memory | The Servo runtime needed no adapter of its own: it changes how `invoke` travels inside the WebView (postMessage), not the API. After the refactor the self-test gives the same results as before on all three hosts: Tauri 2 17/17, Tauri 3 17/17, Servo (CSP off) 13/15 |
| Future socket host | Documented, not built | Reuses `sorite-session-host` and `ide-core` unchanged; needs peer authentication, per-command authorisation and size limits before it exists |

No HTTP daemon, WebSocket server, generic command gateway or remote authentication was added.

## 004G — Comparative performance

**Result: no runtime meets the advisory targets on this VM. WebKitGTK with its DMA-BUF renderer off comes closest among the web candidates: about 213 MiB idle, 0.03 s of CPU per idle second, and 15 ms from keystroke to the next frame. Tauri 3 measures the same as Tauri 2 within noise, as expected with the same WebKitGTK. Servo starts about twice as fast but stalls on any document over about 8 KB, so most of its workloads cannot be measured.** egui remains far ahead on startup, memory and idle CPU.

**Method.** `scripts/compare.py --runs 5 --cold 3 --sustained 60` with one `--app` per candidate. All runs used release builds of the same commit and the same generated workspace. Every launch got a fresh configuration directory, and runs were sequential with nothing else running. Results are medians. Advisory only; nothing here is a CI gate.

- **Machine:** VM with 4 vCPU (Intel Xeon @ 2.10 GHz) and 16 GB RAM. Ubuntu 24.04.5, kernel 6.18. Xvfb with no window manager. Mesa 25.2.8 llvmpipe (software GL; no GPU). WebKitGTK 2.52.6. egui build from this branch. Servo 0.5.0 through `tauri-runtime-servo` 0.1.0 (CSP-off diagnostic build, the only one that renders; see 004D).
- **Startup:** time from process start to the frontend's `ready` mark, which is two animation frames after the editor mounted. For egui it is `first_frame_presented`. "Cold" drops the page cache first (`/proc/sys/vm/drop_caches`).
- **Memory** is PSS from `smaps_rollup`, summed over the app's process tree. Xvfb and the compositor are outside the tree and not counted. RSS double-counts shared pages and is not compared.
- **Keystroke to next frame** is the time from a CodeMirror dispatch to the next `requestAnimationFrame` callback. **It is not verified input-to-display latency**: no photon or compositor timestamp was measured. egui's number is frame CPU, a different quantity.

| Metric | egui | Tauri 2 + Wry | Tauri 2 + Wry, DMA-BUF off | Tauri 3 + Wry | Tauri 3 + Wry, DMA-BUF off | Tauri 2 + Servo |
|---|---|---|---|---|---|---|
| Startup, empty folder (n = 5) | 119 ms | 816 ms | 778 ms | 849 ms | 782 ms | 320 ms |
| Startup, small file (n = 5) | 132 ms | 918 ms | 819 ms | 1015 ms | 863 ms | 422 ms |
| Cold startup, small file (n = 3) | 231 ms (177–946) | 1068 ms | 1029 ms | 1141 ms | 1036 ms | 587 ms (771 ms in an earlier run) |
| Startup, 1 MB / 10 MB / one 1 MB line (n = 3) | 112 / 120 / 114 ms | 941 / 1047 / 895 ms | 861 / 1082 / 869 ms | 950 / 1089 / 929 ms | 849 / 1014 / 835 ms | **Never ready** (1 MB: timed out at 120 s ×2; 10 MB and long line not run) |
| PSS at ready, small file | 103 MiB | 366 MiB | 209 MiB | 369 MiB | 210 MiB | 303 MiB |
| Idle PSS after 5 s (host / web / network process) | 103 MiB | 358 MiB (99 / 237 / 22) | 213 MiB (81 / 110 / 21) | 359 MiB (99 / 238 / 22) | 214 MiB (82 / 110 / 22) | 309 MiB (one process) |
| Idle CPU, 10 s | 0.00 s | 2.50 s | 0.28 s | 2.31 s | 0.26 s | 0.79 s |
| Sustained idle CPU, 60 s; PSS drift | 0.00 s; none | 7.79 s; −5 MiB | 1.01 s; −6 MiB | 7.62 s; −6 MiB | 0.96 s; −5 MiB | 4.49 s; +1 MiB |
| Processes / threads at idle | 1 / 16 | 3 / 70 | 3 / 48 | 3 / 71 | 3 / 49 | 1 / 60 |
| Typing 100 KB Rust: keystroke to next frame, median / p95 (n = 3 × 300) | frame CPU 1.5 / 2.2 ms | 42 / 53 ms | 15 / 20 ms | 41 / 52 ms | 15 / 20 ms | Not measurable (stalls); a 1.4 KB file: 13 / 27 ms at a 30 ms idle frame interval |
| Typing 900 KB Rust, same | frame CPU 1.4 / 1.8 ms | 43 / 53 ms | 15 / 19 ms | 40 / 49 ms | 16 / 22 ms | Not measurable |
| JS transaction per keystroke, median / p95 | — | 1 / 5 ms | 1 / 4 ms | 1 / 5 ms | 1–2 / 5 ms | 0.8 / 1.9 ms (1.4 KB file) |
| IPC round trip (empty sync), median / p95 | — | ≤ 1 / 1–2 ms | ≤ 1 / 1 ms | ≤ 1 / 1 ms | 1 / 1 ms | 0.2 / 0.7 ms |
| Open latency: 100 KB / 900 KB / 1 MB / 10 MB / long line (n = 3) | Not measured | 7 / 24 / 16 / 164 / 15 ms | 3 / 16 / 14 / 137 / 17 ms | 3 / 16 / 14 / 177 / 23 ms | 3 / 19 / 18 / 167 / 17 ms | **No reply for any document over ~8 KB** |
| Edit + undo through the core, median / p95 | Not measured | 2 / 3 ms | 2 / 3 ms | 2 / 3 ms | 2 / 3 ms | 0.7 / 1.5 ms (small file) |
| Open + close a 10 MB file (n = 3 × 20) | Not measured | 109 ms | 112 ms | 111 ms | 105 ms | Not measurable |
| PSS right after those 20 cycles | Not measured | 548 MiB | 430 MiB | 571 MiB | 425 MiB | — |
| JS heap | — | Not exposed by WebKitGTK | Not exposed | Not exposed | Not exposed | Not exposed |

WebKit's timers have 1 ms resolution, so sub-millisecond Wry values read 0 or 1. The idle frame interval was 16 ms in every WebKit run and 30 ms in Servo, so Servo's "next frame" numbers are not comparable.

**Servo IPC stall.** Opening a document of up to 7,800 bytes returns in under 21 ms. At 8,100 bytes or more the reply never arrives (bisected with single-line files of 5,000, 6,000, 7,000, 7,800, 8,100 and 9,000 bytes; 30–60 s timeouts). That points to a limit of about 8 KiB on IPC responses in the runtime's postMessage path. The cause was not investigated further. It is what makes the large-file, typing and bridge workloads unmeasurable, and it alone would block a real editor.

**Memory after close.** After 20 open/close cycles of a 10 MB file, the Wry candidates hold about 190–215 MiB more than at idle, in both renderer modes. The extra memory sits in the host and web processes together; this run did not split it by process. Whether that memory is retained by the core, by the allocator or by WebKit is not known yet. It is worth a follow-up before any migration.

**Footprint** (Linux x86-64 release builds):

| | egui | Tauri 2 + Wry | Tauri 3 + Wry | Tauri 2 + Servo |
|---|---|---|---|---|
| Stripped binary | 34.6 MiB | 23.6 MiB | 24.1 MiB | 137.8 MiB |
| Engine outside the binary | — | System WebKitGTK 4.1 (122 MiB installed: WebKit 91 MiB + JavaScriptCore 31 MiB) | Same | None (statically linked) |
| Unique normal dependencies (`cargo tree -e normal`) / lockfile packages | 378 / 493 | 372 / 475 | 419 / 501 | 1,010 / 1,029 |
| Release build | Not re-measured | 85 s incremental (host + shell) | 265 s from cold cache (004B) | 1,253 s with Servo partly cached; 350 s to relink after any frontend change |

**Against the advisory targets** (idle under 150 MiB, about 200 MiB at first; warm startup under 300 ms; cold under 1 s; input p95 under 25 ms; near-zero idle CPU):

- **Idle memory:** only egui meets it. WebKitGTK with DMA-BUF off (213 MiB) is near the 200 MiB initial allowance; the default renderer (358 MiB) and Servo (309 MiB) are not.
- **Warm startup:** only egui. All WebView candidates exceed 300 ms; Servo is closest at 320–422 ms.
- **Cold startup:** egui and Servo are under 1 s. The Wry candidates are at 1.03–1.14 s.
- **Input:** WebKit with DMA-BUF off has a p95 of 19–22 ms to the next frame, a rAF measure only. The default renderer (49–53 ms) is not.
- **Idle CPU:** egui is near zero. Measured as a share of one core over 10 s and over 60 s: WebKit with DMA-BUF off uses 2–3%, the default renderer 13–25%, and Servo 7–8%.

**Not measured:** Tauri 3 + Servo (no runtime exists), a Chromium or Firefox reference (the browser test host has no core), GPU hardware, Wayland, macOS and Windows, input-to-photon latency, and egui's bridge-equivalent workloads (it has no bridge).

## 004H — Security and isolation

**Result: the Wry candidates keep every security control we tested, on both Tauri versions. Servo cannot: with the product CSP the app does not load, and without it nothing is blocked. Its engine also runs inside the privileged process.** One gap applies to every Linux candidate: WebKitGTK's own sandbox is off.

**Enforcement tests** (all run in the real app on 2026-12-07; checks live in `src/perf/compat.ts` *security* and `src/perf/selftest.ts`):

| Control | Tauri 2 + Wry | Tauri 3 + Wry | Tauri 2 + Servo | How it was checked |
|---|---|---|---|---|
| CSP blocks inline script and `eval` | Passed | Passed | **Failed**: product CSP blocks the app itself; with CSP off both ran | In-page: inject `<script>` and call `eval` |
| CSP blocks `fetch`, remote `<script>` and `<iframe>` to another origin | Passed, with a `securitypolicyviolation` event for each | Passed, same | **Failed**: `fetch` to example.com succeeded with CSP off | The checks require the CSP violation event, so a missing network cannot make them pass |
| Commands outside the capability are refused | Passed | Passed | Passed (through the postMessage bridge) | Self-test calls `plugin:fs\|read_text_file`, `plugin:shell\|execute`, `plugin:app\|version`, `plugin:window\|close`, `plugin:event\|emit` and an unknown command; all are refused |
| Removing a permission removes the command | Passed | Not run (same ACL code and capability file) | Not run | Tauri 2 build whose capability lacks `allow-document-digest`: that one self-test case fails with `Command document_digest not allowed by ACL`; all others pass |
| Backend validation of every privileged operation | Passed | Passed | Passed (CSP off) | Self-test: stale session, malformed revisions, oversized edits, path escapes, file outside the workspace untouched |

**Isolation:**

| | Tauri 2/3 + Wry (WebKitGTK) | Tauri 2 + Servo (`tauri-runtime-servo`) |
|---|---|---|
| Engine vs privileged core | Separate processes: `WebKitWebProcess` renders and runs JavaScript, `WebKitNetworkProcess` does networking. The core and session owner are in the host process | **Same process**: Servo's script, layout, WebRender, SpiderMonkey and network stack run in the host process, next to `ide-core` and the session owner |
| OS sandbox | **None on Linux.** Wry uses the WebKitGTK 4.1 API, where `webkit_web_context_set_sandbox_enabled` defaults to off, and neither Wry nor Tauri turns it on. Checked on a running app: the web and network processes share the host's mount and network namespaces and have no seccomp filter, although `bwrap` is installed. macOS and Windows WebViews sandbox their content processes by default (not checked here) | None. A memory-safety bug in SpiderMonkey or WebRender runs with the editor's full privileges |
| What page script can reach | Only the 17 granted commands, each validated in Rust. No `fs`, `shell`, `http` or other plugin | Same commands through postMessage. The in-process network stack reached example.com when CSP was off |
| Origin | `tauri://localhost`, a tuple origin; storage and the secure context work | Opaque origin (`null`): no working CSP `'self'`, no storage, not a secure context |
| Navigation and remote content | CSP `frame-src 'none'`, `connect-src` limited to IPC. No `remote` capability, so a remote page cannot call any command (by configuration; navigation away from the app was not tested) | Same configuration, but CSP cannot be used |
| Dependency advisories (`cargo deny check advisories`) | None (Tauri 2 and Tauri 3 workspaces); `npm audit`: 0 | **3 open**: RUSTSEC-2023-0071 (`rsa` Marvin timing attack, via `servo-script`), RUSTSEC-2026-0459 (bundled SQLite CVE-2026-119375, via `servo-storage`), RUSTSEC-2026-0594 (`cookie` nonce reuse, via `webdriver`). All are pinned by Servo 0.5 and cannot be updated in our lockfile |
| Engine security updates | From the OS: WebKitGTK security releases ship through distribution updates, independent of Sorite releases. On macOS and Windows the system WebView updates with the OS | Ours to ship. A Servo fix needs a new Servo release, then a new `tauri-runtime-servo` release (the runtime is still on Servo 0.5 while Servo is at 0.8), then a Sorite release |

**Follow-ups, not done here:** enable WebKitGTK's sandbox from the Tauri shell (it must be set before the first web process starts) and re-run these checks. Test navigation to a remote URL and confirm the IPC refuses it. Render AI-generated HTML or Markdown only as sanitised text or in a separate origin with no IPC; nothing renders untrusted HTML yet. Open external links through a confirmed host command, never by in-page navigation (task 005).

Nothing was weakened for an experimental runtime: the Servo host's committed configuration keeps the product CSP, and the CSP-off build exists only as a documented diagnostic.

## 004I — Licensing and maintenance

**Result: Tauri 2 and Tauri 3 with Wry pass the project's licence policy unchanged. The Servo host is licence-compatible with AGPL-3.0-or-later and commercial relicensing only with extra obligations: 76 MPL-2.0 crates and a downloaded SpiderMonkey binary. Using it would make Sorite responsible for tracking a browser engine. Using the runtime's patch series would make Sorite responsible for maintaining one.**

| | Tauri 2 + Wry | Tauri 3 + Wry | Tauri 2 + Servo |
|---|---|---|---|
| `cargo deny check licenses` (project policy, `src-tauri/deny.toml`) | Passed | Passed | **Failed: 76 crates rejected**, all MPL-2.0 (75) or MPL-2.0 AND BSD-3-Clause (1): 54 `servo-*` crates, Stylo (6), WebRender (4), `mozjs`/`mozjs_sys` (SpiderMonkey), `app_units`, `dwrote`, `plane-split`, `swapper`, `to_shmem`, `tracy-rs`, `uluru`, `webdriver`, `zeitstempel`. Everything else is permissive |
| Runtime crate | `tauri-runtime-wry` (Apache-2.0 OR MIT, official) | Same, alpha | `tauri-runtime-servo` (Apache-2.0 OR MIT, community) |
| Engine licence and how it ships | WebKitGTK: LGPL-2.1+ (some files BSD), system library, dynamically linked, not bundled. Bundling it (AppImage, Flatpak runtime) would bring LGPL relinking and source obligations | Same | Servo, Stylo, WebRender, SpiderMonkey: MPL-2.0, statically linked into our binary. SpiderMonkey arrives as a **prebuilt static library downloaded by `mozjs_sys`'s build script** from servo/mozjs releases. GitHub artifact attestation is available but off by default; building from source is the alternative |
| AGPL-3.0-or-later | Compatible (dynamic LGPL system library) | Same | Compatible: MPL-2.0 allows combination into a GPL-family work. None of the MPL source files carries the "Incompatible With Secondary Licenses" notice; the 13 hits were all copies of the licence text |
| Commercial relicensing (draft CLA) | No new constraint | Same | Possible, because MPL-2.0 is file-level. Every binary must say where the MPL source is available, and any **modified** MPL file must be published under MPL-2.0. Using `patched-servo` (about 30 patches) would modify MPL files |
| Required notices | Existing third-party notices plus the WebKitGTK attribution for bundled builds | Same | Add MPL-2.0 notices and a source offer for about 76 crates, and SpiderMonkey's own third-party notices (NSPR, ICU and others inside `mozjs_sys`) |

**Maintenance:**

| | Tauri 2 + Wry | Tauri 3 + Wry | Tauri 2 + Servo |
|---|---|---|---|
| Upstream status | Stable; 2.13.0 on 2026-11-28, regular releases | Alpha (3.0.0-alpha.6, 2026-11-06); the migration guide says to keep production on 2.x | Community, experimental, "none of the API stable". One maintainer organisation (copse-dev) |
| Engine updates | WebKitGTK security fixes come from the OS vendor, independent of Sorite. macOS and Windows WebViews update with the OS | Same | Sorite must ship every engine fix. The runtime is pinned to Servo 0.5 (Aug 2026) while Servo is at 0.8 (Nov 2026). Its 0.6 and 0.7 bump PRs were closed unmerged, and it requires Tauri ≤ 2.11.5 |
| Work for Sorite to stay current | Normal dependency updates | Track alpha breaking changes until 3.0 is stable | Wait for, or do, runtime ports to each Servo release; port Tauri updates; build SpiderMonkey or trust prebuilt archives; for the editor to work at all, carry or upstream the CSP, origin, input and IPC fixes (004D, 004G) |
| Build cost | About 1.5 min incremental | 4.4 min cold | About 21 min with Servo partly cached; 6 min relink per frontend change; 5 GB target directory; clang, lld, cmake and about 20 dev packages |

**Judgement:** with Wry, the engine is the operating system's responsibility. With `tauri-runtime-servo`, keeping the engine current and secure becomes Sorite's job: an engine 3 releases behind, three open advisories, and a runtime that a single small team maintains. The fixes the editor needs (opaque origin, CSP, input, IPC size) are in, or would extend, a patch series against Servo, Stylo and the CSP crate. Carrying that series is maintaining a browser fork, which the brief rules out. Servo itself is healthy (monthly releases); the problem is the integration layer and what it would cost us.

The npm side is unchanged since 004: the shipped frontend dependencies are MIT (16) or Apache-2.0 OR MIT (1); `lightningcss` (MPL-2.0) is build-only and not shipped. `npm audit --omit=dev` reports 0 vulnerabilities.

## 004J — Extended assessment and recommendation

**Recommendation: Option A, retain Tauri 2 + Wry. Upgrade to Tauri 3 + Wry when 3.0 is stable (B), and defer Servo (E) with explicit re-entry criteria.** Proposed as [ADR 0028](../adr/0028-rendering-runtime-independence.md). This does not approve the frontend migration. The 004 conditions still apply: measure on desktop hardware and verify IME and screen readers before 006–014. **Work stops here for the owner's runtime selection.**

### Measured results by dimension

Everything below was measured in 004A–004I on one Linux VM without a GPU. "—" means not applicable.

| Dimension | egui | Tauri 2 + Wry | Tauri 3 + Wry | Tauri 2 + Servo |
|---|---|---|---|---|
| Architecture reuse | — | Shared session host and shell | Same source, runtime switched in `main` | Same source; `invoke` via postMessage; no `env_logger` |
| Editor correctness (bridge self-test) | Own test suite | 17/17 | 17/17 | 13/15 with CSP off (reload fails); blank with CSP |
| Engine compatibility (in-page checks) | — | 36/36 | 36/36 | 27/36 with CSP off |
| Real keyboard and pointer input | Existing tests | 4/4 | 4/4 | 0/4 |
| Large documents | Yes | 10 MB opens in ~160 ms | Same | No reply for any document over ~8 KiB |
| Startup, small file (warm / cold) | 132 / 231 ms | 918 / 1068 ms | 1015 / 1141 ms | 422 / 587 ms |
| Idle memory (PSS) | 103 MiB | 358 MiB; 213 MiB with DMA-BUF off | 359 / 214 MiB | 309 MiB |
| Idle CPU (10 s) | 0.00 s | 2.50 s; 0.28 s with DMA-BUF off | 2.31 / 0.26 s | 0.79 s |
| Keystroke to next frame, p95 (rAF, not photon latency) | Frame CPU 2.2 ms | 53 ms; 20 ms with DMA-BUF off | 52 / 20 ms | Not measurable |
| CSP and capability enforcement | — | Passed | Passed | ACL passed; CSP unusable |
| Process isolation | Single process | Separate web and network processes; WebKit sandbox off on Linux | Same | Engine in the privileged process |
| Advisories | None | None | None | 3, pinned by Servo |
| Licence policy | Passes | Passes | Passes | 76 MPL-2.0 crates outside policy |
| Footprint (stripped binary + engine) | 34.6 MiB | 23.6 MiB + system WebKitGTK | 24.1 MiB + system WebKitGTK | 137.8 MiB, engine included |
| Build | Existing CI | ~1.5 min incremental | 4.4 min cold | ~21 min; 6 min relink |
| Upstream maturity | — | Stable | Alpha | Community, experimental, behind Servo by 3 releases |
| Maintenance for Sorite | — | Dependency updates | Alpha churn until 3.0 | Engine updates and fixes become ours |

**Not measured:** GPU hardware, Wayland, macOS (WKWebView), Windows (WebView2), real input methods, screen readers, input-to-photon latency, Firefox, Tauri 3 + Servo (no runtime exists).

### Options

| Option | Assessment |
|---|---|
| **A. Retain Tauri 2 + Wry** | **Recommended.** It passes every correctness, compatibility, input and security check run here, and it is stable. Its weaknesses are performance and platform coverage, which are all open measurements rather than known blockers: the default renderer is costly without a GPU (DMA-BUF off fixes most of it on this VM), WebKitGTK's sandbox is off on Linux, about 200 MiB is retained after large-file cycles, and macOS, Windows, IME and screen readers are unverified. |
| **B. Tauri 3 + Wry when stable** | Works today with no source changes, and measures the same as Tauri 2. Wait for 3.0, and check that its Wry/WebKit stack is not older than Tauri 2's (alpha.6 pins wry 0.57 against 2.13's 0.58). |
| C. Servo for alpha builds | Rejected. Alpha users could not type, open files over 8 KiB, or run under CSP. |
| D. Servo optional with Wry fallback | Rejected for now. Same blockers as C, plus a second engine in CI, a 21-minute build, and an in-process engine with 3 pinned advisories. |
| **E. Defer Servo** | **Recommended for Servo.** Re-enter when all of these hold: an integration on the current Tauri and Servo; the app loads under CSP from a custom scheme on stock or upstreamed code; real input and IME reach CodeMirror; IPC is not size-limited; the process exits cleanly; no pinned advisories. Upstreaming the runtime's origin and CSP patches would be the most useful outside development to watch. |
| F. Reconsider the web frontend | Still a valid outcome under ADR 0027. On this VM egui starts 6–7× faster and uses about half the memory of the best web configuration, with no idle CPU. The web frontend's case rests on IME, accessibility and editor features that egui would have to build by hand, and on real-hardware numbers that are not yet measured. |

### Expectations, not measurements

- WebKitGTK on a real GPU, WKWebView and WebView2 may behave very differently from llvmpipe. The DMA-BUF result suggests that renderer choice matters more than the Tauri version.
- Servo's single-process design and fast startup could become attractive if the integration matures. Nothing measured here shows that it would yet.

### What stays in the repository

- Shared and kept: the `sorite-session-host` crate, the generic shell, the transport layer, the test harnesses (`compat.py`, `input_check.py`, `compat-browser.mjs`, `compare.py`) and the Tauri 3 host.
- Kept as a record, never in CI and not maintained (owner's decision with ADR 0028): the Servo host. It is not a supported runtime; it may be deleted once it stops building.
- Nothing in the egui app (`apps/desktop`) changed during 004A–004J. `ide-core` gained the 004A replica fixes (transaction ids, digest, feed budget, background open), which are covered by its tests.

## 004K — Final feasibility hardening

Requested by the owner on 2026-12-07 when accepting ADR 0028, before any of tasks 005–014. Same VM and builds as 004G (4 vCPU, llvmpipe, Xvfb, WebKitGTK 2.52.6), Tauri 2 + Wry release build unless stated. Performance targets remain advisory.

:::info Summary for the architectural review

- **Memory:** no leak. Memory plateaus after about 20 large-file cycles. The ~200 MiB is glibc arena retention in the host plus JS garbage in the web process, which WebKit frees within 30 s. Bounding malloc arenas would bring the host back to about 110 MiB.
- **Sandbox:** WebKitGTK's sandbox works with the app and all tests pass, but it needs a one-line Wry change. Tauri 2 offers no hook early enough. Deciding between an upstream change and carrying a patch is a review item.
- **Idle CPU:** on software GL, the cost is WebKit repainting a scrollable pane, plus the caret. The app's own timers cost nothing.
- **Startup:** a bare Wry window takes 784 of the candidate's 984 ms. CodeMirror's mount is the largest part the app controls (100–130 ms). A WebKit launch stall of about 400 ms vanishes with the sandbox; its cause is unknown.
- **Renderer:** the new `--renderer auto` keeps the GPU path where a render node exists and fixes most of the software-GL cost without a global switch.
- **Input:** keyboard navigation and GTK input-method composition pass. A CJK IME, the accessibility tree and screen readers are **untested** and remain the largest open risk.
- **Native platforms:** instructions and a cross-platform driver exist. **No Windows, macOS or GPU Linux numbers exist.**
- **Kept:** the transport-independent frontend, `sorite-session-host` (unchanged in 004K), the Tauri 3 host (still builds; reference only) and the egui app (unchanged). Servo is not maintained.

:::

**Changes in 004K, all in the WebView candidate.** Measurement modes: `--perf-cycles`, the `--diag` switches and `examples/bare_wry.rs`. Product behaviour: `--renderer` (default `auto`) and the `run_with` setup hook. Scripts: `memory_cycles.py`, `sandbox_check.py`, `idle_cpu.py`, `startup_breakdown.py`, `keyboard_ime_check.py` and `native_bench.py`. A diagnostic Wry patch for the sandbox. Nothing in `apps/desktop`, `crates/` or `sorite-session-host` changed. `webkit2gtk`, `wry` and `tao` became direct dependencies of the candidate (Linux only, or dev-only for the example). All three were already in its dependency tree at the same versions; the lockfile gained no new packages.

**Open questions for the review:**

1. Sandbox: carry a Wry patch or fork until upstream accepts an option, or ship without the sandbox until then?
2. Allocator: bound glibc arenas (`mallopt`, which needs a small audited `unsafe` crate) or adopt mimalloc? Either needs measurement on the full workbench first.
3. Is the WebView frontend still preferred, given that WebKit alone costs about 290 MiB and 0.8 s at startup on this VM? Answering that needs the native-platform runs and the CJK IME and screen-reader checks, none of which this environment can do.

### Memory after repeated open and close

**Result: memory plateaus after about 20 cycles and does not grow through 500. The ~200 MiB is two different things. In the host process it is memory glibc keeps after the core frees it (per-thread arenas), not live data. In the WebKit web process it is JavaScript garbage that WebKit returns after about 30 s idle.**

**Method.** `--perf-cycles N` (new) opens and closes the largest file in the folder N times through the real bridge, without mounting the editor, and announces checkpoints: start, after one open/close of each file ("before"), after 20, 100 and 500 cycles (2 s pause each), and after 30 s idle. `scripts/memory_cycles.py BINARY --cycles 500` generates a 10 MB file and, at each checkpoint, reads `smaps_rollup` and `smaps` for every process in the app's tree: PSS split into anonymous and file-backed pages, and the resident size of the brk heap. `--trim` also samples again after `gdb` calls `malloc_trim(0)` inside the host; that is a diagnostic only, the app never calls it. Variants set `GLIBC_TUNABLES`, which the WebKit child processes inherit.

PSS in MiB, host / web process / network process (one run each, n = 500 cycles):

| Configuration | Start | Before | 20 cycles | 100 cycles | 500 cycles | 30 s idle | Open+close median / p95 |
|---|---|---|---|---|---|---|---|
| glibc default | 93 / 214 / 21 | 134 / 273 / 21 | 204 / 314 / 21 | 204 / 306 / 21 | 207 / 299 / 21 | 194 / 211 / 21 | 104 / 123 ms |
| `arena_max=1` | 93 / 214 / 21 | 118 / 272 / 21 | 109 / 318 / 21 | 109 / 269 / 21 | 112 / 296 / 21 | 100 / 210 / 21 | 124 / 154 ms |
| `arena_max=2` | 91 / 196 / 21 | 123 / 270 / 21 | 164 / 332 / 21 | 167 / 272 / 21 | 167 / 316 / 21 | 155 / 210 / 21 | 125 / 149 ms |
| `arena_max=4` | 93 / 212 / 21 | 127 / 273 / 21 | 174 / 328 / 21 | 174 / 301 / 21 | 174 / 324 / 21 | 165 / 239 / 21 | 122 / 144 ms |
| fixed `mmap_threshold=64 KiB`, `trim_threshold=128 KiB` | 90 / 208 / 21 | 113 / 267 / 21 | 114 / 307 / 21 | 111 / 268 / 21 | 111 / 309 / 21 | 105 / 235 / 21 | 148 / 179 ms |
| default, then `malloc_trim(0)` at the checkpoint | 94 / 215 / 21 | 143 / 224 / 21 | 186 / 231 / 21 | 173 / 241 / 21 | 149 / 212 / 21 | 149 / 211 / 21 | 123 / 145 ms |

A repeat of the default run gave the same shape (host 196–205 MiB from 20 cycles on, web 265–328 MiB, total 492–545 MiB). The web process varies between checkpoints by ±40 MiB because the sample can land before or after a garbage collection.

**Attribution.**

- **Plateau:** after 20 cycles nothing grows. Host PSS is flat to within 3 MiB from 20 to 500 cycles in every configuration. There is no evidence of a leak in the core, the session host or the bridge.
- **Host, allocator retention:** with the default allocator the host keeps about 70 MiB more than after the first open. The brk heap holds only 39 MiB of that; the rest is anonymous memory outside it, which is where glibc's per-thread arenas live. Allowing one arena brings the host back to 100–112 MiB, two arenas to about 167 MiB, and four to about 174 MiB. A fixed mmap threshold has the same effect as one arena, because the 10 MB text and its line index are then served by `mmap` and returned on free. `malloc_trim(0)` returns 52 MiB of free memory at the 500-cycle checkpoint. What the trim cannot return is free space mixed with live chunks on the same pages. Live data after close is therefore at most about 15–20 MiB above the "before" level, and part of that is also allocator overhead.
- **Web process, garbage collection:** the web process grows by 40–90 MiB while documents open and close, then returns to about 210 MiB (its idle level before any document) within 30 s in every run. That is JavaScriptCore's heap waiting for collection, not retention. WebKitGTK exposes no JS heap statistics, so this is inferred from PSS over time, not measured directly.
- **Network process:** 21 MiB, unchanged in every run.

**Cost.** Fewer arenas mean more lock contention in the host: the 10 MB open+close median rose from 104 ms to 122–125 ms with one to four arenas, and to 148 ms with the fixed mmap threshold. Typing was not re-measured under these settings.

**Proposed changes (not made):**

1. Bound the host's arenas on Linux glibc, for example with `mallopt(M_ARENA_MAX, 2)` at startup or a replacement global allocator such as mimalloc. Both need measurement on the full workbench, on the typing workload and on real hardware first. `mallopt` needs `unsafe` FFI, which the shell forbids (`unsafe_code = "forbid"`), so it would belong in a small audited crate. (Since 2026-12-11 this is register entry E-05 under [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md), unapproved; see P4H-006.) A replacement allocator adds a dependency to review.
2. Optionally call `malloc_trim(0)` after a large document closes (same `unsafe` caveat). The trim takes milliseconds but returned about 50 MiB here.
3. Do nothing about the web process: it returns the memory on its own.

**Not measured:** cycles with the CodeMirror editor mounted (CodeMirror's state for a 10 MB document would add to the web process's peak, and its release after close is untested); other allocators; macOS and Windows, whose allocators behave differently.

### WebKitGTK sandbox

**Result: the sandbox works with this app and every security, compatibility and input test still passes, but Tauri 2 and Wry give the app no way to turn it on. It needs a one-line change in Wry. With it, each WebKit web process runs in its own user, PID, network, mount and UTS namespaces under a seccomp filter, and can no longer see the workspace, the app's configuration or the user's home. The network process stays unsandboxed. Memory, idle CPU and typing are unchanged; startup was about 500 ms faster on this VM, for a reason not found.**

**Why the app cannot do it.** `webkit_web_context_set_sandbox_enabled` must be called before the context's first web process starts; afterwards WebKit aborts the process ("Sandboxing cannot be changed after subprocesses were spawned"). WebKitGTK has no environment variable that turns it on (only `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS` to turn it off). Wry creates the `WebKitWebContext` and the `WebKitWebView` in one call, and WebKit starts the web process while constructing the view, before any URL loads. Tauri 2.13 exposes the view only after that (`with_webview`). Tried: creating the main window from the shell with no URL and enabling the sandbox in `with_webview` before the first load. WebKit aborted, because the web process already existed. Creating the window from a plugin's setup also deadlocks on Tauri's plugin store. Neither attempt was kept.

**What was tested.** `apps/desktop-web/patches/wry-0.58.2-webkitgtk-sandbox.patch` adds `context.set_sandbox_enabled(true)` to Wry's context constructor, which runs before any view exists. It is a diagnostic build, not part of the product build:

```sh
cp -r ~/.cargo/registry/src/*/wry-0.58.2 /tmp/ && patch -d /tmp -p1 < apps/desktop-web/patches/wry-0.58.2-webkitgtk-sandbox.patch
cd apps/desktop-web/src-tauri
CARGO_TARGET_DIR=/tmp/sb-target cargo build --release --config 'patch.crates-io.wry.path="/tmp/wry-0.58.2"'
git checkout Cargo.lock   # the patch rewrites the wry entry
```

`scripts/sandbox_check.py BINARY` launches the app and reads, for every process in its tree, which namespaces differ from the host's, the seccomp mode and `no_new_privs`, which paths are visible through `/proc/PID/root`, and the network interfaces. It was run as an unprivileged user (uid 65534 through `setpriv`; with `XDG_DATA_DIRS` reduced to `/usr/local/share:/usr/share`, since bubblewrap refuses to start if a listed directory is unreadable) and as root.

| Process (unprivileged run) | Own namespaces | Seccomp | Sees workspace / app config / `~/.ssh` | Network interfaces |
|---|---|---|---|---|
| Host (`sorite-web`), either build | — | none | yes / yes / yes | all |
| Web process, stock Wry | none | none | yes / yes / yes | all |
| Web process, sandboxed | user, pid, net, mnt, uts | filter mode, `no_new_privs` | no / no / no | `lo` only |
| Network process, either build | none | none | yes / yes / yes | all |

Inside the sandbox the web process has a private `/tmp`, read-only `/usr`, `/etc`, fonts and font cache, the X11 socket, and read-write `~/.cache` and WebKit's own data directory for the app. Run as root, bubblewrap creates no user namespace and the web process keeps root's capabilities, so that case is not isolation; the app is not meant to run as root.

**Tests rerun on the sandboxed build** (root, Xvfb): `selftest.py` passes (17 checks, including the capability refusals for core and plugin commands); `compat.py` passes 41 of 41, including the five CSP checks; `input_check.py` passes 4 of 4 (click, type, Enter, Backspace, arrows, Ctrl+Z, clipboard). Nothing in the frontend, CSP or capabilities changed.

**Cost** (`compare.py --runs 5`, same commit, stock vs sandboxed Wry, both with the default renderer and with DMA-BUF off):

| | Stock | Sandboxed | Stock, DMA-BUF off | Sandboxed, DMA-BUF off |
|---|---|---|---|---|
| Startup, small file | 1040 ms | 558 ms | 863 ms | 365 ms |
| Startup, 10 MB file | 1193 ms | 782 ms | 1030 ms | 532 ms |
| Idle PSS, small file | 360 MiB (3 processes) | 362 MiB (5 processes) | 219 MiB | 219 MiB |
| Idle CPU, 10 s | 2.84 s | 1.96 s | 0.28 s | 0.22 s |
| IPC round trip median / p95 | 1 / 3 ms | 1 / 2 ms | 1 / 2 ms | 1 / 1 ms |

The two bubblewrap helpers add two processes and almost no memory. The faster start reproduces (4 of 4 runs per build, with and without a D-Bus session bus) and disappears when the sandboxed build runs with `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`, so it comes from WebKit's sandboxed launch path, not from the patch otherwise. `strace` shows the stock UI process waiting in a 500 ms timed wait while the web process starts, which does not happen with the sandbox; the WebKit libraries here have no symbols, so the cause was not identified. Do not count on this gain elsewhere.

**Limitations.**

- The network process is not sandboxed by WebKitGTK 4.1. It handles only the custom `tauri://` scheme here (CSP blocks every remote fetch), but it can read everything the user can.
- The X11 socket is shared, as with any X11 app: a compromised web process can still read and inject input in the X session. Wayland was not tested.
- Bubblewrap needs unprivileged user namespaces. Distributions that disable them, or restrict them without a profile for `bwrap` (Ubuntu 24.04 ships one), make WebKit fail to start the web process, and the app shows nothing. A packaged app must check this or document it.
- Flatpak packaging uses a different path (WebKit asks the Flatpak portal for a sub-sandbox); not tested.
- macOS and Windows sandbox their WebView content processes by default; not checked here.

**Proposed changes:**

1. Upstream: add a way to enable the sandbox in Wry (for example a `WebContext` option or a builder flag on Linux) and expose it in Tauri's window or app configuration. Until that lands, carry the one-line patch through `[patch.crates-io]` on a reviewed fork, or vendor Wry. Either is a maintenance cost to weigh in the architectural review.
2. When the product build turns it on, make startup fail loudly with a clear message when bubblewrap or user namespaces are missing, rather than showing an empty window. Keep WebKit's own `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS` as the only escape hatch.
3. Run `sandbox_check.py` in the Linux desktop CI job once the sandbox is on, so a dependency update cannot turn it off silently.

### Idle CPU

**Result: almost all idle CPU is software GL painting in the WebKit web process, and with the default renderer it is caused by one thing above all: a scrollable editor pane. A scrolling CodeMirror view with every optional feature off still costs 1.6 s of CPU per 10 s; the same view with its overflow hidden costs nothing. The caret adds about 1.1 s more (0.6 s for the blink, 0.5 s for focus alone). Our own timers, syntax requests and React cost nothing measurable at idle. With DMA-BUF off the whole app idles at 0.25 s per 10 s, of which 0.08 s is the caret blink.**

**Method.** `scripts/idle_cpu.py BINARY` launches the app on a 160-line Rust file, waits 5 s, then reads user and system CPU ticks for every thread of every process in the tree over 10 s (`/proc/PID/task/TID/stat`). Thread names are grouped, with digits removed, so the eight `llvmpipe-N` threads add up. Variants use the new `--diag` switches, which exist only for measurement: `no-blink` (`cursorBlinkRate: 0`), `no-focus` (the editor never takes focus), `no-active-line`, `no-gutter`, `no-spans` (no syntax-span requests), `no-scrollbar`, `no-overflow` (`overflow: hidden` on the scroller), `no-editor` (workbench without CodeMirror) and `blank` (an empty page after connecting). Medians of 3 runs (2 for the follow-up variants).

| Variant | CPU s / 10 s | Web process | Host | Main consumers |
|---|---|---|---|---|
| Default renderer, editor focused (as shipped) | 2.79 | 2.63 | 0.16 | `llvmpipe` 2.32, threaded compositor 0.15, web main 0.14, host main 0.11 |
| … `no-blink` | 2.15 | 2.03 | 0.11 | `llvmpipe` 1.82 |
| … `no-blink`, no active line, no gutter, no spans (focused) | 2.29 | | | `llvmpipe` 1.94 |
| … `no-focus` | 1.67 | 1.61 | 0.06 | `llvmpipe` 1.45 |
| … everything off (no focus, blink, active line, gutter, spans) | 1.63 | | | `llvmpipe` 1.40 |
| … everything off and `no-scrollbar` | 1.56 | | | `llvmpipe` 1.34 |
| … everything off and `no-overflow` | **0.00** | | | — |
| … 12-line file that does not scroll, as shipped | 0.70 | | | `llvmpipe` 0.45 |
| … 12-line file, everything off | **0.01** | | | — |
| `no-editor` (workbench, file list, status bar) | 0.00 | | | — |
| `blank` | 0.00 | | | — |
| DMA-BUF off, as shipped | 0.25 | 0.16 | 0.08 | web main 0.13, host main 0.04 |
| DMA-BUF off, `no-blink` | 0.17 | 0.11 | 0.06 | web main 0.09 |
| DMA-BUF off, `blank` | 0.00 | | | — |

**Attribution.**

- **Rendering activity** is the cost. With the default renderer (DMA-BUF, threaded compositor), a scrollable overflow area keeps the web process redrawing through `llvmpipe` even when nothing changes on screen. Removing the scrollbar does not help; removing the scrolling does. This looks like WebKitGTK's compositor or scrolling code running every frame while a scrolling layer exists. It was not confirmed in WebKit's code, and it may cost far less on a real GPU, where the same work is cheap. Any IDE has scrollable panes, so in this configuration the cost cannot be designed away in the frontend.
- **Caret blinking:** CodeMirror blinks its own caret with a CSS animation (`steps(1) cm-blink 1.2s`). That is about 0.6 s per 10 s with the default renderer and 0.08 s with DMA-BUF off. Focus without a blinking caret costs about 0.5 s more with the default renderer, which suggests WebKit still runs its native caret for the hidden contenteditable caret.
- **Animation scheduling:** the app requests no animation frames at idle. The only `requestAnimationFrame` calls are the startup `ready` mark and the perf modes.
- **Timers:** the app has three `setTimeout`s (span requests, sync retry, verification), all started only by edits or viewport changes. None fires at idle, and `no-spans` changes nothing.
- **Syntax updates:** spans are requested on open, on viewport change and after edits, never on a timer, so they cost nothing at idle.
- **Host process:** 0.04–0.16 s per 10 s, mostly its GTK main thread and the IPC receive queue serving the web process's frames; zero when the page is idle.

**Proposed changes:**

1. Treat renderer choice as the main lever (see [renderer configuration](#renderer-configuration)), because the scroll-layer cost is the engine's, not the app's.
2. Let users turn off caret blinking (a normal editor setting), and stop blinking after some seconds of inactivity, as VS Code and others do; worth about 0.6 s per 10 s here with the default renderer.
3. Keep the current rule that timers only run in response to input, and add an idle-CPU check to the perf suite (`idle_cpu.py` with `blank` and the shipped configuration) so that a regression shows up.

**Not measured:** a real GPU (where the `llvmpipe` threads disappear and the per-frame cost is different), Wayland, and macOS and Windows, whose WebViews have their own compositors.

### Startup by stage

**Result: WebKit itself is most of the startup time and memory. A bare Wry window with a static page, with no Tauri, React, CodeMirror or core, takes 784 ms to its first frames and 292 MiB on this VM, against 984 ms and 372 MiB for the complete candidate. Of the 200 ms the app adds, mounting CodeMirror on the document takes about 100–130 ms. Tauri, the core, the 565 KB bundle and React add 50–80 ms together. About 400 ms of the bare window's time is the same WebKit stall that disappears with the sandbox (see [above](#webkitgtk-sandbox)).**

**Method.** `scripts/startup_breakdown.py APP BARE --runs 5` launches five stages with a fresh configuration directory each time and reads the marks they print. `ready` is two animation frames after the stage's last DOM change in every stage.

- **bare-wry**: `examples/bare_wry.rs` (new). tao and Wry, the versions Tauri uses, open a 1200×800 window with a static HTML page. The page reports through Wry's IPC handler. No Tauri, no JS bundle, no core.
- **tauri-blank**: the candidate with `--diag blank`. Tauri, the core's owner thread, the full JS bundle and the bridge handshake run, then the page renders nothing.
- **workbench**: `--diag no-editor`. The React workbench (file list, status bar) renders, without an editor.
- **codemirror**: `--diag no-spans` with a file. The document opens through the core and CodeMirror mounts on it, without syntax highlighting.
- **full**: the candidate as shipped, with the same 160-line Rust file open.

Medians of 5 runs; ready time in ms, then PSS in MiB at ready:

| Stage | Default renderer | DMA-BUF off | Sandboxed (patched Wry, default renderer) |
|---|---|---|---|
| bare-wry | 784 ms · 292 MiB | 666 · 168 | 378 · 293 |
| tauri-blank | 834 · 316 | 778 · 199 | 395 · 317 |
| workbench | 865 · 333 | 744 · 201 | 405 · 334 |
| codemirror | 966 · 363 | 808 · 215 | 536 · 365 |
| full | 984 · 372 | 844 · 215 | 545 · 372 |

Run-to-run spread is about ±40 ms, so differences under 50 ms between neighbouring stages are noise. With DMA-BUF off, the workbench stage measured faster than tauri-blank for that reason.

**Inside the stages** (default renderer, medians):

- Window: tao creates the window in 63 ms; Wry creates the view in 115 ms after process start.
- Bare Wry's page script runs at 716 ms, so about 600 ms passes between creating the view and the first script. That gap shrinks to about 150 ms with the sandbox on. The earlier `strace` shows a 500 ms timed wait in the UI process in that interval.
- In the candidate, the host's Tauri setup finishes at 115–127 ms and the bundle's first statement runs at 784–799 ms: the same WebKit wait, plus about 70 ms for loading 565 KB through the custom scheme and parsing it.
- The bridge handshake, React's first render and the workbench take about 30–80 ms together.
- Opening the document through the core and mounting CodeMirror takes 100–130 ms. Syntax spans add about 10–20 ms, within the noise.

**Proposed changes:**

1. Find the WebKit startup wait upstream (with debug symbols, or by reporting the trace to WebKitGTK). It is the largest single item and it is not in the app. On this VM, the sandboxed launch path avoids it.
2. Split the bundle so the self-test, compatibility and perf code (`src/perf`: 49 KB of the app's 110 KB of TypeScript before minification; most of the 565 KB bundle is React and CodeMirror) loads only in those modes. The expected saving is tens of milliseconds; it should be measured, not assumed.
3. Show the workbench before the document opens, then mount the editor, so the window is useful about 100 ms earlier. This is a design choice for task 005, not a measured gain.
4. No change can bring this stack near the egui app's 120–130 ms: the bare engine alone takes 3–6 times as long on this VM. Real-hardware numbers are needed before drawing conclusions (instructions below).

**Not measured:** cold starts by stage, real GPUs, macOS and Windows.

### Architecture kept

The transport-independent frontend and `sorite-session-host` are unchanged in behaviour. Only `src/bridge/tauri.ts` imports Tauri, and `tests/transport.test.ts` still enforces that. The new `--diag` and `--renderer` options live in the shell's arguments and the hello reply, not in the session host's protocol. The Tauri 3 host still compiles against the shared shell (`cargo check --release` in `hosts/tauri3-wry`). It accepts `--renderer` without applying it, and it remains a migration reference only. The Servo host received only the include needed for the shared argument type; it was not built or run, and it is not maintained. The egui app is unchanged.

### Native-platform benchmark instructions

**Result: instructions only; no Windows, macOS or GPU Linux numbers exist.** [Native-platform benchmarks](../development/native-benchmarks.md) lists the workloads, build steps, per-OS memory and CPU commands, and what to report. `scripts/native_bench.py` (standard library only) runs every measurement the app reports by itself on any OS: startup by stage, typing and the bridge workloads. It was run here only to check that it works. Memory and idle CPU need OS tools on Windows and macOS, because the app's process-tree memory reader exists only for Linux, and because macOS WebKit processes are not children of the app. The commands for those were written from platform documentation and have not been run.

### IME, accessibility, screen readers and keyboard

**Result: real keyboard navigation and input-method composition through GTK work end to end, in the stock and the sandboxed build: word motion and selection, dead keys, and pre-edit text that is shown inline and then committed. A real CJK input method, the accessibility tree and screen readers could not be tested in this environment. They remain open, and they are the most important gaps left for the migration decision.**

**Method.** `scripts/keyboard_ime_check.py BINARY` drives the running app through XTEST (xdotool), as `input_check.py` does: it saves with Ctrl+S and checks the bytes on disk after each step. The input method is GTK's built-in one (`gtk-im-context-simple`), which WebKitGTK uses when no IBus or Fcitx is configured.

| Check | Stock | Sandboxed |
|---|---|---|
| Ctrl+Right / Ctrl+Left word motion, Ctrl+Shift+Right selection, typing over the selection | Pass | Pass |
| Home, Shift+End, Delete | Pass | Pass |
| Dead key: xkb layout `us` variant `intl`, `dead_acute` then `e` gives `é` | Pass | Pass |
| GTK Unicode entry: Ctrl+Shift+U, `3b1`, space. Pre-edit `u3b1` is shown underlined at the caret inside CodeMirror (screenshot checked), and the file is unchanged until the commit; space then commits `α` | Pass | Pass |
| Tab leaves the editor and inserts nothing (no keyboard trap, as WCAG 2.1.2 requires) | Pass | Pass |

The earlier `input_check.py` (click, type, Enter, Backspace, arrows, Ctrl+Z, clipboard) also passes on both builds, and `compat.py` checks that composition events can be constructed and that the editor exposes a focusable multi-line textbox.

**Not tested here, and why:**

- **A CJK IME** (IBus or Fcitx with Pinyin, Anthy or Hangul): candidate windows, multi-segment pre-edit, reconversion. None is installed, and installing packages was not permitted in this session. Dead keys and Unicode entry use the same GTK pre-edit and commit path into WebKit, but a real IME also positions its candidate window from the caret rectangle and may change pre-edit segments while composing. Both need a real test.
- **Accessibility tree and screen readers:** the container has no AT-SPI bus (`at-spi2-core` is not installed), so WebKit logs "Can't connect to a11y bus" and exposes nothing, and Orca cannot run. Not tested: what Orca reads for the editor, file list, tabs and banners; caret and selection announcements; NVDA or Narrator with WebView2; VoiceOver with WKWebView.
- **Sandbox and accessibility:** with the sandbox on, WebKit reaches the accessibility bus through `xdg-dbus-proxy`. That needs checking on a real desktop before the sandbox ships.

**What the markup gives screen readers today** (code review, not a screen-reader test): the file list is a labelled `nav` of buttons with `aria-current`; notices use `role="status"` and `role="alert"`; the unsaved-changes prompt is a labelled `alertdialog`; CodeMirror's content is a `contenteditable` textbox with `aria-multiline`. The tab strip has `role="tab"` without a `tabpanel` or keyboard handling, and the status bar is not a live region. Both are task 005 work.

**Proposed changes:**

1. Before the migration decision, run a manual pass on a real desktop: IBus with a Chinese or Japanese engine and Fcitx 5 on GNOME (Wayland and X11), Orca reading the editor, Windows with Microsoft Pinyin and NVDA, and macOS with the Japanese IME and VoiceOver. Record the results as these checks are recorded.
2. Add `keyboard_ime_check.py` to the Linux desktop CI job beside `input_check.py`; both are functional tests, not performance gates.
3. In task 005, give the workbench a complete ARIA pattern for tabs, a live region for status, and an accessibility test that reads the AT-SPI tree in CI (it needs `at-spi2-core` on the runner).

### Renderer configuration

**Result: the Tauri 2 host now chooses the renderer per machine instead of relying on a global environment variable. With `--renderer auto`, the default, it turns off accelerated compositing for its own WebView only when the machine has no usable GPU render node. That keeps WebKit's GPU renderer, DMA-BUF included, wherever it can work. On this VM, `auto` gets almost all of the benefit of `WEBKIT_DISABLE_DMABUF_RENDERER=1`: idle CPU 0.28 s per 10 s instead of 2.59 s, typing p95 20–21 ms instead of 52–53 ms. Memory falls from 359 to 272 MiB, against 219 MiB with the variable. Whether `auto` picks right on real hardware is untested.**

**What changed.**

- `src-tauri/src/renderer.rs` holds the runtime-independent decision: `--renderer auto|gpu|software`, and `has_render_node`, which looks for a `renderD*` node in `/dev/dri` that the user can open. Both are unit-tested.
- The Tauri 2 host (`main.rs`) applies it during setup through the new `run_with` hook. It sets the WebView's `hardware-acceleration-policy` to `Never` with `WebKitSettings`. That is a setting on the one view, not an environment variable, so it reaches no other process and needs no `unsafe`.
- Environment variables that WebKit reads (`WEBKIT_DISABLE_DMABUF_RENDERER`, `WEBKIT_DISABLE_COMPOSITING_MODE`) still apply on top, so a user can always override the choice.
- The Tauri 3 and Servo hosts accept the option and ignore it.

**Measured** (`compare.py --runs 5 --typing 300 --sustained 60`; on this VM `auto` resolves to software):

| | `auto` | `--renderer gpu` (WebKit default) | `gpu` + `WEBKIT_DISABLE_DMABUF_RENDERER=1` |
|---|---|---|---|
| Startup, small file | 923 ms | 983 ms | 837 ms |
| Startup, 10 MB file | 1075 ms | 1172 ms | 1009 ms |
| Idle PSS after 5 s | 272 MiB | 359 MiB | 219 MiB |
| Idle CPU, 10 s / sustained 60 s | 0.28 s / 0.99 s | 2.59 s / 8.30 s | 0.26 s / 0.95 s |
| Typing 100 KB, keystroke to next frame, median / p95 | 16 / 21 ms | 41 / 53 ms | 16 / 19 ms |
| Typing 900 KB, same | 16 / 20 ms | 41 / 52 ms | 16 / 21 ms |

With `auto`, `selftest.py`, `compat.py` (41 of 41), `input_check.py` and `keyboard_ime_check.py` all pass.

**Why `auto` keeps about 50 MiB more than the variable:** the policy is applied after Tauri has created the view, so the web process has already set up the DMA-BUF path before compositing is switched off. Applying the setting before the view's first load would need the same kind of Wry hook as the sandbox. A Tauri or Wry option for the policy at creation would remove the gap, and startup would then likely match the variable's 837 ms. That is an expectation, not a measurement.

**Limitations.**

- A render node is necessary for GPU rendering, not sufficient. A VM with a 2D-only virtual GPU, or a broken driver that falls back to llvmpipe, still gets the costly path. A stronger check would read the GL renderer string (for example from WebGL's `UNMASKED_RENDERER_WEBGL` once the page loads) and switch then. That is not implemented.
- On real GPUs nothing here shows whether DMA-BUF beats the alternatives. The native benchmark instructions ask for all three configurations on GPU Linux, under Wayland and X11.
- macOS and Windows have no equivalent setting in this app; their WebViews choose their own renderer.

**Proposed changes:**

1. Keep `--renderer auto` as the default, and add a user setting for it in task 005 next to the other display settings.
2. Upstream: an option in Wry and Tauri to set WebKitGTK's hardware-acceleration policy, and the sandbox, at creation.
3. Add the renderer-string check once GPU Linux measurements show which machines misreport.
