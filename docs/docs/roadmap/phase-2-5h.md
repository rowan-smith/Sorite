---
title: Phase 2.5H performance hardening
---

# Phase 2.5H: WebView performance hardening

:::info[Status]

On 2026-12-08 the owner accepted the functional migration (tasks 005–013) but not its measured performance, and authorised this hardening stage instead of Task 014. The egui app stays the default. **H01–H10 are complete.** The [report](#h10--report-and-recommendation) is at the end of this page. On 2026-12-09 the owner decided the frontends' roles ([ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md)): the WebView is the primary development frontend and the default experimental build, egui stays as the fallback and production default, and the production default waits for native hardware benchmarks.

:::

The targets are advisory engineering objectives, never CI gates: idle PSS under 150 MiB (about 200 MiB at first), warm startup under 300 ms, typing-to-frame p95 under 25 ms (preferably 16.7 ms), near-zero idle CPU, tab switching p95 under 25 ms, no fixed delay before diagnostics, and bounded memory for inactive editors and after repeated cycles. Task 013's results stay unchanged in the [migration log](phase-2-5-migration.md#013--performance-and-parity) for comparison.

| Task | Scope | Status |
|---|---|---|
| H01 | Reproducible baseline and harness extensions | Done |
| H02 | Diagnostics and event scheduling | Done |
| H03 | Editor lifecycle and memory | Done |
| H04 | Long lines and large files | Done |
| H05 | React and DOM rendering | Done |
| H06 | IPC and shared-core costs | Done |
| H07 | WebView runtime, startup and bundle | Done |
| H08 | Idle CPU, background work and reclamation | Done |
| H09 | Experimental development builds | Done |
| H10 | Report and recommendation | Done; stopped for review |

## H01 — Baseline

The baseline is commit `c0774e3` with the H01 harness, built in release mode, on a cloud VM (4 vCPU Xeon 2.10 GHz, 16 GB, Linux 6.18) under Xvfb with Mesa llvmpipe software rendering and WebKitGTK 2.52.6. It is not native hardware. Step times are input-to-frame (the second `requestAnimationFrame` after the result is visible in the WebView app, the start of the frame after the one that drew it in egui), never input-to-photon.

### Harness additions

- New workloads in both apps: `open100` (100 documents), `tabsrandom` (seeded xorshift32, seed 2026, the same sequence in TypeScript and Rust), `cycles` (30 open/close cycles of a large file), `workspace` (10 switches between two recent folders, then opening a file). `multiselect` (10 carets) is WebView-only because egui has no multi-caret typing.
- The WebView app records `core_ack` (until the Rust core has confirmed every replica edit) alongside the frame time for typing workloads.
- `src/bridge/metering.ts` wraps the transport and counts calls and events per command and per event type; bytes are counted only during workloads. Each report carries an `ipc` object.
- p99 is reported where there are at least 100 samples. The driver samples PSS for the whole process tree at start, at marks, at the end, and every 250 ms for the peak.
- `scripts/workloads_table.py` turns result files into the table below.

Debugger stepping is measured in H08, where a real debug adapter (lldb-dap) is available locally; the fake adapter would only measure the harness.

### Commands

```sh
cargo build --release -p axiom-desktop
(cd apps/desktop-web && npm run build && cd src-tauri && cargo build --release)
cd apps/desktop-web
DISPLAY=:99 python3 scripts/workloads.py --app web=src-tauri/target/release/sorite-web \
  --app egui=../../target/release/axiom --fake-lsp ../../target/debug/ide-fake-lsp --runs 1 --out N.json
python3 scripts/workloads_table.py 1.json 2.json 3.json
DISPLAY=:99 python3 scripts/compare.py --app egui=../../target/release/axiom \
  --app web=src-tauri/target/release/sorite-web --cold 3 --sustained 60
```

Raw data for all three runs and the comparison: [phase-2-5h-h01-baseline.json](data/phase-2-5h-h01-baseline.json).

### Results (three runs pooled)

| Workload | App | Steps: median / p95 (/ p99) ms | CPU s | PSS start / end / peak MiB | Bridge calls; KiB |
|---|---|---|---|---|---|
| open50 | egui | open 24 / 31 | 3.21 | 101 / 122 / 122 |  |
| open50 | web | open 117 / 164 | 9.03 | 234 / 441 / 480 | 1371; 1043 |
| open100 | egui | open 25 / 31 / 37 | 6.43 | 101 / 138 / 138 |  |
| open100 | web | open 144 / 201 / 228 | 21.82 | 234 / 580 / 604 | 5611; 2335 |
| tabs | egui | switch 11 / 15 / 16 | 3.40 | 122 / 122 / 122 |  |
| tabs | web | switch 65 / 83 / 89 | 8.11 | 445 / 462 / 494 | 1722; 1080 |
| tabsrandom | egui | switch 12 / 15 / 17 | 3.37 | 122 / 122 / 122 |  |
| tabsrandom | web | switch 60 / 86 / 102 | 7.72 | 443 / 467 / 488 | 1564; 1067 |
| cycles | egui | close 10.0 / 12; open 23 / 28 | 3.87 | 106 / 112 / 112 |  |
| cycles | web | close 18 / 30; open 80 / 116 | 7.77 | 246 / 376 / 377 | 291; 18564 |
| workspace | egui | open_after_switch 17 / 22; switch 6.6 / 12 | 1.69 | 105 / 107 / 107 |  |
| workspace | web | open_after_switch 58 / 101; switch 39 / 62 | 1.70 | 246 / 288 / 288 | 207; 123 |
| scroll | egui | open 46 / 46; page 11 / 14 / 16 | 3.76 | 108 / 142 / 142 |  |
| scroll | web | open 173 / 173; page 52 / 84 / 101 | 7.65 | 296 / 390 / 395 | 171; 1837 |
| large | egui | open 67 / 67; to_end 17 / 17; type 13 / 18 | 2.00 | 101 / 127 / 127 |  |
| large | web | core_ack 32 / 34; open 355 / 355; to_end 32 / 32; type 32 / 34 | 2.15 | 234 / 354 / 372 | 118; 10367 |
| longline | egui | open 22 / 22; to_end 8.3 / 8.3; type 9.5 / 13 | 1.38 | 101 / 111 / 111 |  |
| longline | web | core_ack 121 / 207; open 284 / 284; to_end 111 / 111; type 121 / 207 | 7.25 | 235 / 288 / 289 | 136; 1050 |
| split | web | split 55 / 55; type_both 81 / 115 / 134 | 12.31 | 283 / 366 / 374 | 599; 2198 |
| multiselect | web | core_ack 27 / 40; type 27 / 40 | 2.69 | 282 / 339 / 338 | 191; 1069 |
| terminal | egui | flood 491 / 491 | 1.00 | 103 / 128 / 128 |  |
| terminal | web | flood 424 / 424 | 0.84 | 244 / 273 / 273 | 114; 14 |
| ai | egui | stream 388 / 388; request to answer shown 448 | 2.68 | 107 / 121 / 121 |  |
| ai | web | stream 17 / 17; request to answer shown 243 | 0.66 | 258 / 283 / 283 | 1231; 158 |
| language | egui | edit_to_diagnostics 19 / 22; open_to_diagnostics 64 / 64 |  |  /  / 109 |  |
| language | web | edit_to_diagnostics 145 / 149; open_to_diagnostics 104 / 104 |  |  /  / 274 | 216; 67 |
| windows | egui | two windows 154 MiB |  |  /  /  |  |
| windows | web | two windows 354 MiB |  |  /  /  |  |


Startup and idle (`compare.py`):

| Metric | WebView | egui |
|---|---|---|
| Warm startup, empty folder (median ready) | 466 ms | 148 ms |
| Warm startup, small file | 530 ms | 166 ms |
| Warm startup, 10 MB file | 704 ms | 160 ms |
| Cold startup, small file | 893 ms | 354 ms |
| Idle PSS after 5 s | 253 MiB (host 108, web process 122, network process 22) | 105 MiB |
| Idle CPU, 10 s window | 0.28 s | 0 s |
| 60 s sustained idle | stable PSS, no growth | stable |

### Findings that drive H02–H08

1. Every open document keeps a mounted CodeMirror view: memory grows about 3.7 MiB per document (234 to 604 MiB for 100 documents; egui 101 to 138 MiB) and a tab switch costs 60–65 ms median (egui 11–12 ms). H03.
2. A tab switch makes about 15 bridge calls (tabs: 1722 calls for 100 switches plus setup); `cycles` moves 18.5 MB across the bridge for 30 opens, because the full text is sent on every open. H06.
3. Memory after 30 open/close cycles of a large file grows from 246 to 376 MiB (egui 106 to 112 MiB). H03/H08.
4. Diagnostics reach the screen 145 ms after an edit in the WebView app against 19 ms in egui, of which 100 ms is the fixed coalescing timer in `App.tsx`. H02.
5. Typing on a 100 000-character line costs 121 ms median, 207 ms p95 per keystroke, and the core acknowledgement takes the same time, so the cost is in the page, not in Rust. H04.
6. Scrolling a decorated file costs 52 ms per page against 11 ms in egui; typing in a split costs 81 ms. H04/H05.
7. Startup is three times egui and idle PSS 2.4 times. H07.
8. The WebView app keeps its lead in AI streaming (243 ms against 448 ms from request to answer shown) and is level on the terminal flood. These must not regress.

## H02 — Diagnostics and event scheduling

### Bottleneck

Diagnostics reached the screen 145 ms after an edit (egui 19 ms). The host already sends at most one `diagnosticsChanged` per owner turn, but the page then waited a fixed 100 ms before telling the editors, and on every change **every mounted editor** asked for its diagnostics and the folder's problems list was fetched even with the Problems panel closed. In the `tabs` workload (50 open documents, no language server) that was 1107 `document_diagnostics` calls and 37 `problems` calls.

### Alternatives considered

- A shorter fixed timer: still a fixed delay, still a trailing timer.
- Debouncing: delays the first result and starves under a steady stream of changes.
- Sending diagnostics in the event: duplicates the pull model and puts unbounded payloads on every change; rejected, the protocol stays as is.
- **Leading edge with in-flight coalescing (chosen).** A change fetches at once when nothing is in flight; changes during a fetch collapse into exactly one follow-up started when it settles. No fixed delay, at most one fetch in flight and one queued under any burst, and the last change is always followed by a fetch that started after it. Answers for an older revision are still rejected and asked again once the replica catches up, as before.

### Change

- `src/bridge/refresh.ts`: the `refresher` helper, with unit tests for leading edge, burst coalescing, no starvation, failure recovery and disposal (`tests/refresh.test.ts`).
- `App.tsx`: the 100 ms timer is gone; the tick moves on the event. The problems list is fetched only while the Problems panel is showing; a change while it is hidden marks it stale and opening the panel fetches once.
- `Editor.tsx`: diagnostics go through a `refresher`; an editor whose tab is hidden only notes that it is behind and asks once when it is shown.
- `scripts/workloads.py` resolves `--fake-lsp` to an absolute path (a relative path silently produced no server).
- The `language` workload now splits each edit into `edit_to_event` (replica sync, core and language server, up to the event reaching the page) and `event_to_shown` (fetch, mapping and drawing), and checks the Problems panel: opening it after hidden changes, and an edit while it is open.

### Results (release, three runs, same VM)

| Step | H01 | H02 | egui |
|---|---|---|---|
| Edit to diagnostics shown, median / p95 | 145 / 149 ms | 39 / 54 ms | 19 / 22 ms |
| of which edit to event (host and server) | not measured | 8 / 12 ms | |
| of which event to shown (page) | not measured | 29 / 47 ms | |
| Open to first diagnostics | 104 ms | 80 ms | 64 ms |
| Problems panel opened after hidden changes | | 49 ms | |
| Edit to problem listed, panel open | | 23 ms | |
| `tabs` bridge calls (50 documents, 100 switches) | 1722 | 666 | |
| of which `document_diagnostics` / `problems` | 1107 / 37 | 151 / 0 | |

The remaining presentation time is mostly the two animation frames the measurement waits for (up to about 33 ms at 60 Hz) plus one bridge round trip. Tab switching, typing and scrolling did not change beyond run-to-run noise: a second run of `longline` gave 119 / 189 ms against 121 / 207 ms at H01, and `scroll` 54 / 91 ms against 52 / 84 ms. Raw data: [phase-2-5h-h02.json](data/phase-2-5h-h02.json).

### Timer and polling audit

| Where | What | Decision |
|---|---|---|
| `App.tsx` diagnostics | fixed 100 ms coalescing timer | **Removed**: leading edge, in-flight coalescing |
| `App.tsx` problems | fetched on every change, panel open or not | **Changed**: only while shown |
| `Editor.tsx` diagnostics | every mounted editor fetched on every change | **Changed**: visible editor only, hidden ones catch up when shown |
| `FindBar.tsx` | 80 ms trailing debounce, restarted by every revision, so steady typing postponed the search indefinitely | **Changed** to an 80 ms throttle: at once when idle, never starved |
| `App.tsx` build/test action | polled `task_list` every 100 ms for up to 10 s while discovery ran | **Changed**: waits for `tasksChanged` (listening before asking), same 10 s cap |
| `Editor.tsx`, `split.ts` syntax spans | first request starts a 30 ms timer, later ones join it (a throttle, not a debounce) | **Kept for now.** A leading-edge version was measured: scroll pages went from 52 to 75 ms median because highlighting moved inside the measured frame. H04/H05 will judge it with a time-to-highlighted measure rather than frame time alone |
| `App.tsx` layout save | 300 ms debounce while dragging splitters | Kept: persistence only, not presentation |
| `sync.ts` retry | exponential backoff to 2 s | Kept: only after a refused or failed request |
| `sync.ts` verify | one check 1 s after the replica goes idle | Kept: consistency check, idle only, one call |
| `registry.ts`, `FLUSH_TIMEOUT_MS`, `HOVER_WAIT_MS` | upper bounds on waits (flush on close/quit 5 s, hover answer 3 s) | Kept: bounds, not delays |
| `inline.ts` | after accepting an AI suggestion, re-checks every 25 ms (at most 1 s) for the text to land before moving the caret | Kept: bounded, rare; noted for H06 |
| `App.tsx` focus, renderer probe | focus after mount (0/50 ms); WebGL probe at idle (2 s fallback) | Kept: off the input path |
| Session host owner loop | blocks on its channel until a message or the next core/AI deadline (one hour without one) | Event-driven; which deadlines exist while idle is H08 |
| `sandbox.rs` preflight | 2 ms poll for the preflight child, startup only | Kept; looked at again in H07 |
| `app.rs` `--perf-idle-memory` | sleeps N seconds | Diagnostic mode only |

Benchmark-only timers under `src/perf/` are excluded.

## H03 — Editor lifecycle and memory

### What a tab switch and an open editor cost

Every open document kept a mounted CodeMirror view in a `display: none` slot: about 3.3 MiB more per document than egui (100 documents peaked at 604 MiB). A tab switch took 64 ms median. Breaking it down with new calibration steps in the `tabs` workload:

| Part | Time |
|---|---|
| React commit (the old slot hidden) | 9 ms |
| Measurement floor (two frames with nothing to do) | 18 ms |
| Repainting the editor area with no script or layout work | 32 ms (14 ms over the floor) |
| Total switch | 64 ms |

On this VM, painting is software rendering (llvmpipe), so a large share of a switch is paint that real GPU compositing should make much cheaper. That cannot be confirmed without native hardware (H10).

### Strategies compared

The strategy is a measurement switch (`--diag views-all` / `views-N`), so all four ran from one build (two runs each):

| Live views | open100 per open | open100 PSS end / peak | tabs switch | tabs switch p95 |
|---|---|---|---|---|
| All (013 behaviour) | 141 ms | 561 / 584 MiB | 64 ms | 87 ms |
| 1 | 114 ms | 405 / 428 MiB | 80 ms | 107 ms |
| **4 (default)** | 101 ms | 437 / 448 MiB | 79 ms | 102 ms |
| 8 | 105 ms | 450 / 450 MiB | 76 ms | 99 ms |

`tabs` and `tabsrandom` cycle through 50 documents, so with a bounded number of live views nearly every switch rebuilds a view: that is the worst case, about 15 ms more than a switch to a live view. A switch to one of the four most recent documents costs the same as before. Two other changes were tried:

- `content-visibility: hidden` instead of `display: none` for hidden live slots: no faster (68 ms), more memory. Dropped.
- **Memoised editor slots (kept).** A switch no longer re-renders every editor's React element (commit 9 to 7 ms). It is small here, but it grows with the number of tabs.

### Change

```mermaid
stateDiagram-v2
  [*] --> Live: open
  Live --> Parked: hidden, and beyond the 4 most recent
  Parked --> Live: shown, or anything asks for its view
  Live --> [*]: close
  Parked --> [*]: close
```

- `src/editor/lifecycle.ts`: a small LRU of live views (`ViewLru`, default 4, never a shown view, never the leader of a split), with unit tests.
- `Editor.tsx`: a parked editor destroys its view but keeps its `DocumentSync` and its full `EditorState`, with text, selections, folds, diagnostics, breakpoints, debugger marks and decorations, plus a scroll snapshot taken while it was last visible. A hidden view reads as scrolled to the top, which the first version got wrong. The replica drives either the view or the parked state, so backend changes, confirmations, undo and marks keep arriving while parked. The `EditorHandle` is stable; reading `handle.view` rebuilds a parked view, so callers such as reveal, find and navigation need no changes.
- One source of truth stays: the core owns text and undo, and the parked state is the same replica state the view had. Nothing is copied, re-fetched or journalled twice. Unconfirmed edits stay in the sync and its journal.
- New `lifecycle` workload (WebView only). It sets a selection, a fold, a scroll position, a breakpoint and an edit; parks the editor by opening eight more; and checks that everything is restored on return. It then parks it again, undoes in the core while it is parked, and checks the undo and a redo on return. It passes, and the view is rebuilt in 84–119 ms including the scroll.

### Results (default, two runs, compared with H01)

| Workload | H01 | H03 |
|---|---|---|
| open50: per open, PSS peak | 117 ms, 480 MiB | 88 ms, 375 MiB |
| open100: per open, PSS peak | 144 ms, 604 MiB | 92 ms, 410 MiB |
| Growth per open document (open100) | 3.7 MiB | 1.7 MiB (egui 0.37 MiB) |
| tabs, cycling 50 documents: switch median / p95 | 65 / 83 ms | 81 / 108 ms (live-view switch 64 ms) |
| cycles: PSS start / end | 246 / 376 MiB | 245 / 371 MiB (unchanged; H08) |

Split, multi-selection, language, AI, terminal and two-window workloads pass with unchanged results within run-to-run noise. AI was re-run three times (request to answer shown 182–252 ms against 243 ms). The selftest, the 41 compatibility checks and the keyboard, clipboard and IME window checks pass. Raw data: [phase-2-5h-h03.json](data/phase-2-5h-h03.json).

:::note[Trade-off]

Bounding live views trades about 15 ms on a switch to a document not among the four most recent for about 1.9 MiB less per open document. The limit is one constant (`DEFAULT_LIVE_VIEWS`) and can be revisited once native-hardware numbers exist. The remaining 1.7 MiB per document over egui's 0.37 MiB is the page's replica state and the WebKit heap, examined in H06 and H08.

:::

## H04 — Long lines and large files

### Bottleneck

Typing on a 1 MB single line cost 133 ms median (228 ms p95), and the core acknowledged at the same moment, so the time was in the page. A new synchronous measure (`type_dispatch`: CodeMirror's update, the extensions and the DOM update, before layout and paint) showed 62 ms per keystroke. Turning syntax spans off (`--diag no-spans`) removed about 50 ms more; gutters and the active-line highlight made no difference.

The cause was in Sorite's own extensions, not in CodeMirror. Rainbow brackets and indentation guides worked from `view.viewport`, which for one long line is the whole line. Rainbow brackets therefore scanned all 1 MB twice per keystroke: once for the edit, once when the spans arrived. The guides copied the whole line to read its indentation. CodeMirror already draws only a window around the caret on long lines (line gaps) and reports it in `view.visibleRanges`.

### Alternatives considered

- A "long-line mode" that turns decorations off past a threshold: works, but is a special mode with different behaviour. Not needed once the scans are bounded.
- Wrapping long lines: changes the presentation and does not remove the scan.
- **Scan only what is drawn (chosen).** Rainbow brackets use `visibleRanges`, merging ranges closer than the existing 20 000-character lookback (so folds behave as before) and keeping far-apart ranges, such as a long line's gaps, separate. Indentation guides read at most the indentation prefix of each drawn line, once per line. No upstream change, fork or special mode is needed, and no text is ever truncated: these are decorations only.

### New `files` workload (both apps)

The workload opens each file, goes to its end, types 10 characters (waiting for the core's acknowledgement each time), then closes it. The files are:

- 1 MB minified JavaScript on one line
- 1 MB minified JSON on one line
- a 2 MB `Cargo.lock`
- a 20 MB log
- 1 MB of mixed Unicode (CJK, emoji sequences, Arabic and Hebrew bidi text, combining marks) ending with an 80 000-character mixed-script line
- a 50 MB text file

### Results (release, same VM)

| Step | WebView H01 | WebView H04 | egui |
|---|---|---|---|
| 1 MB line: type, median / p95 | 133 / 228 ms (this tree before the fix; H01 121 / 207) | 32 / 33 ms | 11 / 16 ms |
| 1 MB line: synchronous update | 62 ms | 4 ms | |
| 1 MB line: open | 284 ms | 122–141 ms | 26 ms |

| File | WebView open / type median | egui open / type median |
|---|---|---|
| min.js (1 MB line) | 154 / 32 ms | 49 / 13 ms |
| data.min.json (1 MB line) | 151 / 32 ms | 20 / 11 ms |
| Cargo.lock (2 MB) | 134 / 32 ms | 24 / 12 ms |
| app.log (20 MB) | 597 / 32 ms | 167 / 15 ms |
| unicode.txt | 141 / 49 ms (to end 98 ms) | 1469 / 14 ms |
| f50m.txt (50 MB) | 1539 / 32 ms, PSS peak 772 MiB | 280 / 14 ms, PSS peak 192 MiB |

WebView typing is now at the two-frame measurement floor plus a bridge round trip in every case. The scroll, split and multi-selection workloads are unchanged within noise. Raw data: [phase-2-5h-h04.json](data/phase-2-5h-h04.json).

:::note[Left for later stages]

- Opening very large files is dominated by sending the whole text to the page as JSON: 50 MB took 1.5 s and moved 77 MB. That is H06 (IPC).
- Going to the end of the long mixed-script line (98 ms) and typing there (49 ms) is WebKit's bidi layout and paint; the synchronous update is 6 ms. No fix is planned at this stage.
- egui took 1.5 s to open the Unicode file and showed a 99 ms p95 when typing in the log. These are egui findings, recorded for comparison and not addressed here.

:::

## H05 — React and DOM rendering

### Measurements added

Workload reports now carry `renders` (render counts of the workbench, the editor slots and the panels) and `render_ms` (time from the workbench's render to its layout effects, which covers the whole tree's render and commit). Scrolling reports `page_dispatch`, the synchronous part of a page move.

### Where the time goes

| Action | Workbench renders | Render and commit time |
|---|---|---|
| Keystroke (multiselect, large, longline) | 1.0–1.3 | 1.1–1.4 ms |
| Scrolled page | 1.0 | 1.1–1.3 ms |
| Tab switch (50 documents) | 3.9 | 31–33 ms, mostly rebuilding a parked view (H03) |
| AI answer streamed (2000 chunks) | 9 in total | 33 ms in total |
| Terminal flood | 35 in total | 62 ms in total |

The memoised editor slots (H03) mean a workbench render touches only the slots whose props changed. On this VM, React costs about 1 ms per keystroke or page and is not worth restructuring. Narrower state subscriptions for the status bar and caret would save at most that 1 ms, so they were not done: no new state framework, and no change without a measurable benefit.

The real cost of scrolling was syntax colouring. A page move took 73 ms with spans against 44 ms with `--diag no-spans`, and the synchronous update was only 2 ms. Every viewport change asked the core for spans of exactly the visible lines and replaced the whole set. So each new page was drawn twice, plain and then coloured, and text scrolled back to was coloured again from scratch.

### Change

- `highlight.ts`: a `mergeSpans` effect replaces spans only in the requested range and keeps (maps) the rest. Unit tests cover keep, replace, mapping through edits and empty answers (`tests/highlight.test.ts`).
- `Editor.tsx`: the editor remembers which lines are coloured for which core revision. A viewport inside them asks nothing. Scrolling outside them asks for one viewport ahead on each side (at most 1000 lines, as before). An edit asks for the visible lines only, so a keystroke costs the same as before. Spans outside the visible lines after an edit are mapped and may be briefly stale until those lines are asked for again; they are never wrong for long, because a viewport change outside the covered lines always asks again.
- Rainbow brackets recompute on `mergeSpans` as on `setSpans`.

### Results (release, two runs)

| Workload | Before | After |
|---|---|---|
| scroll: page median / p95 | 73 / 95 ms (H01 52 / 84) | 54 / 96 ms |
| scroll: bridge calls, CPU | 210, 9.8 s | 84, 7.8 s |
| tabs: switch median / p95 | 81 / 107 ms | 70 / 98 ms |
| tabs: bridge KiB | 2341 | 1658 |

Typing, split, large file, long line, lifecycle, language, AI and terminal workloads are unchanged within noise, and the selftest and 41 compatibility checks pass. Raw data: [phase-2-5h-h05.json](data/phase-2-5h-h05.json).

## H06 — IPC and shared-core costs

### The bridge itself is fast

A new `ipc` workload (WebView only) measures round trips with the page otherwise idle:

| Round trip | Median / p95 |
|---|---|
| Trivial owner command (`debug_state`) | 1 / 3 ms |
| Syntax spans for 60 lines of a 900 KB Rust file | 2 / 3 ms |
| 10 concurrent trivial commands | 2 / 5 ms |
| Trivial command timed to the second frame | 17 / 33 ms (the frame floor) |

Reports now also carry the total round-trip time per command (`ms_by_command`). Inside the busy workloads a cheap command often takes 20–40 ms. That is not the bridge: the reply waits for the page's main thread, which is busy drawing. So the lever is fewer calls per action, not a faster transport. Document text is now counted by length rather than stringified, which had added time to the measured open of large files.

### Duplicate requests removed

The status bar asked the core for the language status on every tab switch, and every document's `languageChanged` made the shown document ask again. The status is now cached per document. A document's own `languageChanged` drops its entry and asks again only if it is shown, and a per-document epoch keeps an answer that arrived after a change from being cached. Entries go when the tab closes or the folder changes. The `language` workload checks that the status bar shows the running server, also after switching away and back.

| Workload | `language_status` calls before | after |
|---|---|---|
| tabs (50 documents, 100 switches) | 157 | 51 |
| cycles (31 opens) | 62 | 32 |
| open50 | 56 | 51 |

The remaining calls per action are needed. An open makes one each of open, spans, decorations, breakpoints and language status, plus diagnostics on mount and after the core's change. A keystroke makes one sync, one spans and one decorations call. A tab switch catches up on diagnostics if they changed while the tab was hidden. Raw data: [phase-2-5h-h06.json](data/phase-2-5h-h06.json).

### Not done: large documents as JSON

Opening a document sends its whole text inside the JSON reply. For a 10 MB file the open round trip is 216–239 ms, against 80 ms for egui's whole open. For 50 MB the open takes 1.5 s and moves 77 MB, against 0.28 s in egui. A raw-bytes transfer for documents above about 1 MiB would avoid JSON escaping, parsing and several copies, for example a `document_text` command answered with Tauri's binary IPC response.

It was not done because it adds a command and a non-JSON reply type to the protocol, which this stage is to leave unchanged. It also helps only files above about 1 MiB, where typing is already at the frame floor (H04). It is listed as a proposal for review in H10.

## H07 — WebView runtime, startup and bundle

### Where start-up time goes

A new mark, `bundle_start`, comes from the first module the bundle evaluates (`src/perf/early.ts`). It splits start-up into the parts before and after any script runs. The table shows medians of `scripts/startup_breakdown.py` (five runs before the change, seven after):

| Stage | Host set up | First script | Bundle evaluated | Ready | PSS |
|---|---|---|---|---|---|
| Tauri, empty page (full bundle loaded) | 168 ms | 338 ms | 361 ms | 435 ms | 233 MiB |
| Workbench, no editor | 160 ms | 322 ms | 340 ms | 425 ms | 240 MiB |
| Editor on a small file, no colours | 151 ms | 337 ms | 358 ms | 529 ms | 253 MiB |
| As shipped, small file | 159 ms | 331 ms | 351 ms | 522 ms | 253 MiB |

- **Before any script runs (about 330 ms on this VM):** process start, GTK and Tauri set-up (about 160 ms, including the 10 ms sandbox preflight), then WebKit starting its sandboxed web and network processes and loading the page. The frontend cannot shorten this. The sandbox stays on, and the renderer is still chosen before the WebView is created.
- **Evaluating the whole bundle: about 23 ms.** The 671 KiB main chunk is 85% React DOM and CodeMirror, which the first frame needs. All the lazily loadable panels together (AI, debugger, tasks, terminal, task editor, search, review, extensions) are 33 KiB, about 5% of the parse. Splitting them out would save a few milliseconds and add a fetch on first use, so they stay. Diagnostic, self-test and benchmark code is already loaded only on demand.
- **From the bundle to the first frame with a file:** about 170 ms. It covers the handshake, the open of the command-line file and mounting the editor.

### Change: read the command-line file while WebKit starts

The host knows the file given on the command line before the page exists, but only began reading and parsing it when the page asked, two round trips after its script started. The session host now starts that open while the WebView is starting. The page's `open_document` takes it over: one core document and one view, whether the page asks before or after the read finished. If the page never asks (the `--diag no-editor` and `blank` measurement modes), the document simply stays open. A new test in `src-tauri/tests/documents.rs` covers both orders and the view count.

Interleaved A/B, eight pairs of fresh-config start-ups of the same build without and with the change:

| Start-up | Without | With |
|---|---|---|
| Small file, median | 624 ms | 585 ms |
| 10 MB file, median | 782 ms | 771 ms (the open is dominated by the JSON transfer, H06) |

### Memory at idle

| Process | PSS |
|---|---|
| Host (`sorite-web`: core, Tauri, GTK, WebKit UI side) | 104 MiB |
| WebKit web process | 121 MiB |
| WebKit network process | 21 MiB |
| Sandbox (`bwrap`, two) | 0.6 MiB |
| **Total** | 248–253 MiB (egui 105 MiB) |

The breakdown stages show what the page itself adds. An empty page with the full bundle loaded already takes 233 MiB, the workbench adds about 7 MiB, and an editor with a file about 13 MiB more. WebKitGTK does not expose JavaScript heap or DOM sizes, so they are inferred from these differences.

:::warning[The memory and start-up targets are not reachable by frontend work on this VM]

The fixed cost of WebKitGTK is about 233 MiB and 330 ms before any Sorite script runs, under software rendering. That is above the 150 MiB target and the 300 ms warm-start target. Only native hardware with GPU compositing can show whether this cost is lower there; until then the numbers in this log stay VM numbers. H10 weighs this.

:::

Run-to-run drift on this VM is large: the same build ranged 522–589 ms between runs hours apart. So this change is reported as an interleaved A/B, not against the H01 numbers. Raw data: [phase-2-5h-h07.json](data/phase-2-5h-h07.json).

## H08 — Idle CPU, background work and reclamation

### Idle: nothing in the page runs, but the cursor kept WebKit drawing

A new `idle` workload opens a file, lets it settle for 5 s and then watches the page for 10 s. Over that window the page made **no bridge calls, received no events and rendered no React component**. The session host's loop is event-driven (it sleeps until the core's next deadline), and the H02 refresher removed the last timer. What is left is WebKit drawing.

`scripts/idle_cpu.py` (CPU of every process in the app's tree over 10 s, after 12 s idle, two runs each) splits it:

| Variant (same build) | CPU per 10 s |
|---|---|
| Cursor blinking forever (`--diag blink-idle-0`, the behaviour before H08) | 0.16–0.17 s |
| **As shipped: blinking stops after 10 s idle** | **0.07–0.11 s** |
| No blink at all (`no-blink`) | 0.08–0.12 s |
| Empty page with one focused `<textarea>` (`blank-input`, new) | 0.08–0.09 s |
| No blink and no focus | 0.00 s |
| Empty page | 0.00 s |

- **CodeMirror's blinking cursor cost about half of the idle CPU.** It is an infinite CSS animation, and every blink repaints and recomposites the page under WebKitGTK. GTK stops blinking text cursors after `gtk-cursor-blink-timeout` (10 s by default), and so do most native editors. `src/editor/blink.ts` does the same: after 10 s with no transaction and no focus change the cursor stays solid; any input or focus change starts the blink again. `--diag blink-idle-MS` changes the period (0 blinks forever). A new in-page compat check covers it (42 checks now).
- **The remaining ~0.09 s is WebKit's own caret in a focused editable element.** An empty page with nothing but a focused textarea costs the same, so it is not Sorite's code. Without focus the idle CPU is zero. CodeMirror hides the native caret with a transparent colour, but WebKit still blinks it. Setting GTK's blink setting for the whole process would also change native dialogs, and a quick probe did not show a clear gain, so this stays as it is and is listed for H10 as a WebKit cost.
- The H01 baseline was 0.26–0.27 s per 10 s after 5 s idle; the shipped build is 0.07–0.11 s after 12 s. The target is "near zero": with the editor focused this VM does not get there, without focus it does.

### Leak found and fixed: every closed document's text stayed in the web process

Repeating 004K's cycle benchmark with the editor mounted (`memory_cycles.py`, 10 MB file) showed **the web process growing by about 10 MiB, one copy of the text, per open/close, without limit**: 1.17 GiB after 100 cycles, still there after 30 s idle. Bridge-only cycles did not grow, and every editor view was destroyed and garbage collected, so the text was held by something outside CodeMirror.

**How it was found.** Two tools, both now available for later work:
- `FinalizationRegistry` probes on the editor's objects. The sync, its state and every closure from the editor were collected; only the `OpenedDocument` (the reply holding the text) never was.
- A **JavaScript heap snapshot from WebKitGTK**. With a debug build and `WEBKIT_INSPECTOR_HTTP_SERVER=127.0.0.1:9222`, the inspector protocol's `Heap.snapshot` works through `Target.sendMessageToTarget`. H07 said WebKitGTK does not expose heap sizes; this was wrong for debug builds. The retaining path read: per-document sync observer → its `refused` closure → the workbench render scope → `tab` / `tabs` → the document → its 10 MB text.

**Cause.** The workbench made one sync observer per document and kept it in a map that was never cleared, even when the tab closed. Its closures were made during a render, and in JavaScriptCore such a closure keeps that whole render scope alive: the `tabs` array and the active tab of that moment, so the full text of that document. This affected every closed document in normal use, not only the benchmark. It predates 2.5H (H01's `cycles` workload already ended about 130 MiB above its start).

**Fix (`App.tsx`).** The observer is built by a function outside the component that captures only the document id and two stable setters, and closing a tab drops it. The benchmark's close now runs the same clean-up as a real tab close.

| 10 MB file, PSS MiB | 20 cycles | 100 cycles | 500 cycles | 30 s idle after |
|---|---|---|---|---|
| Web process, before | 401 | 1,216 | — | 1,172 (after 100) |
| Web process, after | 269–376 | 295–385 | 348 | 158–165 |
| Whole app, after | 483–600 | 506–612 | 575 | 320–383 |

While cycling, the web process now plateaus (GC working set) and returns to its pre-cycle level when idle, as 004K measured before 006–013. The host stays at about 190–205 MiB, which 004K showed is glibc arena retention, not live data (`--trim` brings it to about 140 MiB).

**Guard.** `memory_cycles.py --max-web-growth-mib N` fails when the web process holds more than N MiB after idle than before the cycles. CI's window-check job now runs 20 cycles of 10 MB with a limit of 80 MiB: the H07 build fails it (195 MiB), the H08 build passes (4–32 MiB over five runs of 5 and 10 MB).

### Background work

- **Language servers, debug adapters, terminals, tasks and AI requests** start only on use and stop on close (unchanged; the `language` workload checks the server's idle shutdown, `cleanup_check.py` finds no process left after exit, and the 010/011 tests cover terminals, tasks, debugging and AI cancellation).
- **Bounded caches.** The page's long-lived maps are keyed by open document and cleared on close (`handles`, `languageCache`, observers), or bounded by kind (decoration caches keyed by class name, 10,000 event arrival times while metering).
- **Workload driver fixes.** A/B runs with two WebView builds labelled other than `web` were treated as egui for the AI approval and merged into one row by the table; reports now carry the `--app` label.

### Workload matrix, H07 build against H08 build

One interleaved run of every workload per build (the AI, terminal and language rows were run twice more after the driver fix). No workload got worse beyond this VM's run-to-run noise; for example, terminal flood was 323 vs 450 ms in one run and 436 vs 345 ms in the next. Typing, tab switching, scrolling and start-up do not touch the changed code, and their numbers match H07. Raw data: [phase-2-5h-h08.json](data/phase-2-5h-h08.json).

## H09 — Experimental development builds

A manual CI run of `ci.yml` with **dev_builds** ticked now builds release archives of the WebView workbench for Linux x64, Windows x64, macOS arm64 and macOS x64. Each archive holds the binary, an experimental README (how to run it, system dependencies, known limitations, the unsigned status), `BUILD-INFO.json` (commit, target, toolchains, CI run, `"signed": false`, smoke-test result), `LICENSE` and the generated third-party notices. Before packaging, each job runs the bridge self-test in the real WebView on its runner. How to get and use one: [WebView development builds](../development/web-dev-builds.md).

- No secrets or signing credentials, no tag or release, nothing published outside the run's artifacts (14 days). The jobs are not part of **CI result**.
- The macOS x64 build is cross-compiled on Apple Silicon. Its smoke test runs only where the runner can execute x86_64 code (Rosetta); the job records "not-run" otherwise.
- The first run showed that `notices.py` read `cargo metadata` in the Windows runner's code page; it now reads and writes UTF-8 everywhere.

**Runs.** [48104912266](https://github.com/rowan-smith/Sorite/actions/runs/48104912266) (4878eac): Linux x64 and macOS x64 built and passed the smoke test, the macOS x64 one under Rosetta; Windows failed at packaging (the encoding bug above); macOS arm64 got no runner. [48111902436](https://github.com/rowan-smith/Sorite/actions/runs/48111902436) (4afa07d): Linux x64, Windows x64 and macOS arm64 built, passed the smoke test and uploaded their archives; macOS x64 got no runner. So every target has been built and smoke-tested at least once. None has been run on physical hardware.

**Limitation.** The Linux binary is 123 MB because the release profile keeps line tables and the symbols are not stripped (macOS 36 MB, Windows 37 MB). The archive is 27 MB.

## H10 — Report and recommendation

### How this was measured

All numbers come from one cloud VM: 4 vCPU, Xvfb, Mesa llvmpipe software rendering, WebKitGTK 2.52.6. They are **not native hardware numbers**. The three builds ran side by side in the same session, because this VM drifts by 10–20% over hours:

- **egui**: the current product (`axiom`, release).
- **013 WebView**: commit `d0e0f13`, the 013 app with the H01 harness.
- **2.5H WebView**: the H08 app code (`4afa07d`).

Workload steps are input-to-frame. In the WebView they end at the second animation frame after the result is visible, so a step can never be shorter than about two frames (32 ms at 60 Hz). Where the change is inside the page, the synchronous `*_dispatch` time is also shown. Raw data: [phase-2-5h-h10.json](data/phase-2-5h-h10.json).

### Results

| Measure | egui | 013 WebView | 2.5H WebView |
|---|---|---|---|
| Warm start, small file (median, n = 10) | 195 ms | 659 ms | 627 ms |
| Warm start, 10 MB file (n = 3) | 168 ms | 850 ms | 779 ms |
| Cold start, small file (n = 3) | 321 ms | 1,001 ms | 803 ms |
| Idle PSS, whole process tree, 5 s after start | 103 MiB | 248 MiB | 249 MiB |
| Idle CPU over 10 s, editor focused, after 12 s | 0 s | 0.19–0.23 s | 0.08–0.13 s |
| Typing, 100 K Rust file, keystroke to next frame p50 / p95 / p99 | 2.4 ms frame CPU | 19 / 29 / 37 ms | 18 / 29 / 33 ms |
| Typing, 900 K Rust file, p50 / p95 / p99 | 2.4 ms frame CPU | 20 / 32 / 44 ms | 18 / 27 / 32 ms |
| Typing on a 100 000-character line, per key p50 / p95 | 11 / 14 ms | 155 / 202 ms | 32 / 34 ms (page work 4 ms) |
| Edit to diagnostics shown | 21 ms | 144 ms | 46 ms |
| Tab switch, cycling 50 documents, p50 / p95 / p99 | 12 / 16 / 16 ms | 63 / 83 / 99 ms | 82–96 / 110–129 / 118–133 ms |
| Tab switch, React commit only, p50 / p95 | — | — | 33–39 / 53–57 ms |
| Bridge calls for 100 tab switches | — | 1,677 | 564 |
| Open 100 documents: per open p50, PSS at end | 24 ms, 137 MiB | 145 ms, 592 MiB | 93 ms, 412 MiB |
| 100 open/close cycles of a 10 MB file: web process 30 s after | — | 1,390 MiB | 158 MiB |
| Scrolling a decorated file, per page p50 / p95 | 11 / 15 ms | 51 / 79 ms | 57 / 99 ms |
| AI request to answer shown | 410 ms | 199 ms | 182–277 ms |
| Terminal flood | 453 ms | 397 ms | 424 ms |
| Two windows, PSS | 152 MiB | 353 MiB | 356 MiB |

Scrolling did not improve in this session. In H05 the same change measured 73 to 54 ms in an interleaved A/B, so the effect sits within this VM's drift. AI and terminal stay ahead of or level with egui.

### Targets

| Target (advisory) | Result on the VM | Met? | Why not, and what would tell |
|---|---|---|---|
| Idle PSS under 150 MiB (about 200 at first) | 249 MiB | No | An empty WebKitGTK page with the bundle already takes about 233 MiB (H07). The workbench adds about 20 MiB. Only native hardware shows WebKit's real floor. |
| Warm start under 300 ms | 627 ms | No | About 330 ms pass before any Sorite script runs (process, GTK, sandboxed WebKit processes). The page's part is about 300 ms, mostly the first editor frame under software rendering. |
| Typing p95 under 25 ms | 27–29 ms (page work 4–7 ms) | Close, not met | The remaining time is one or two software-rendered frames. A GPU compositor should remove most of it, but that is unverified. |
| Near-zero idle CPU | 0.08–0.13 s per 10 s focused, 0 unfocused | Partly | No timers, bridge traffic or renders at idle. What is left is WebKit's own caret blink in a focused field (H08). |
| Tab switch p95 under 25 ms | 110–129 ms | No | The React commit is 33–39 ms; the rest is painting the editor area under llvmpipe (H03). Bounded live views make a switch to an old document about 15 ms slower, in exchange for 1.9 MiB less per document. |
| No fixed diagnostic delay | 46 ms, no timer | Yes | |
| Bounded inactive-editor memory | 4 live views; about 1.7 MiB per open document | Yes | egui: about 0.4 MiB per document. |
| Bounded reclamation | Web process returns to its pre-cycle level | Yes, after the H08 fix | CI now checks it. |

### Functional parity, security and accessibility

On the final build, on the VM: the bridge self-test passes, all 42 in-page compatibility checks pass, and the input, keyboard/IME, native dialog and process cleanup checks pass. The WebKit sandbox check (as root on the VM) finds the web process isolated. The `lifecycle` workload confirms that text, selection, folds, breakpoints and scroll position survive parking and restore. No sandbox, CSP, native dialog or permission was relaxed to reach any number. Push CI passed on the latest commit (4afa07d). Deep CI on the H08 commit passed its Linux WebView job: unprivileged runs, AT-SPI, the sandbox and the new memory check. Its macOS and Windows jobs got no runner (run 48103693528 shows "abandoned"). Deep CI on all three operating systems last passed on H03; H09's smoke tests ran the self-test on Windows and macOS since then.

### Proposed regression budgets

These are advisory, relative to this VM and the 2.5H build, for the human-reviewed pre-release assessment. They are not CI gates, per AGENTS.md. Resource-safety checks that do gate CI are listed separately.

| Budget | Value |
|---|---|
| In-page typing work (`type_dispatch`) p95 | ≤ 10 ms on any fixture |
| Typing on long lines | within one frame of normal typing |
| Bridge calls per tab switch | ≤ 6 |
| Bridge calls, events and renders at idle | 0 |
| Edit to diagnostics event | ≤ 25 ms p95 |
| Open 100 documents, PSS at end | ≤ 450 MiB |
| Warm start, small file | ≤ 700 ms on this VM; set real values from native hardware |
| **CI resource-safety (gating):** web process growth after 20 × 10 MB cycles | ≤ 80 MiB (`memory_cycles.py --max-web-growth-mib`) |

### Proposals that need a decision

1. **Raw transfer for large documents** (H06). Opening a 50 MB file takes 1.5 s, most of it JSON over IPC. A binary channel for document text would change the bridge protocol.
2. **WebKit's own caret at idle** (H08). This remains an engine cost; only a WebKit setting or an upstream change would remove it.
3. **Host allocator** (004K, deferred). The host keeps about 60 MiB of freed glibc arena memory after large files. Mimalloc was planned for when concurrent workloads exist.
4. **Live-view limit.** The limit of 4 should be revisited once native paint costs are known.
5. **Distribution.** Signing, notarisation, installers and stripped Linux binaries all need the owner's approval.

### Hardware validation still outstanding

- No number in this log comes from a physical machine. GPU compositing, WebView2, WKWebView and real WebKitGTK drivers are all unmeasured.
- IME candidate windows, screen readers (Narrator, VoiceOver, Orca), DPI changes and multi-monitor use need a person at each platform.
- The [H09 builds](../development/web-dev-builds.md) and the [native-benchmark guide](../development/native-benchmarks.md) exist for this.

### Recommendation

**Keep both frontends, and do not approve Task 014 yet. Validate on native hardware next, using the H09 builds.**

- **What 2.5H fixed.** It removed every cost that lives in Sorite's own code: the diagnostic timer, long-line typing, per-tab views, bridge chatter, the idle cursor and a real memory leak. The page now does almost nothing at idle, and its own work per keystroke is 4–7 ms.
- **What remains.** The gaps to the targets and to egui are WebKit's fixed costs (about 233 MiB and 330 ms before any script) and software-rendered painting. More frontend work cannot change these on this VM.
- **What native measurements decide.**
  - If a GPU and native WebViews bring memory near 150–200 MiB and typing and tab switches under 25 ms, the WebView frontend is viable and 014 can be considered.
  - If WebKit's memory floor stays around 230 MiB, the choice is a product decision: accept that cost for the WebView's strengths (AI streaming, layout, accessibility tooling, extension UI), or keep egui as the default.
- **Not recommended.** Another rendering rewrite or a CodeMirror fork. Neither is supported by evidence here.

