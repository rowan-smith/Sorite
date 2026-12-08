---
title: Phase 2.5H performance hardening
---

# Phase 2.5H: WebView performance hardening

:::info[Status]

On 2026-12-08 the owner accepted the functional migration (tasks 005–013) but not its measured performance, and authorised this hardening stage instead of Task 014. The egui app stays the default. Work stops after H10 for an architectural review.

:::

The targets are advisory engineering objectives, never CI gates: idle PSS under 150 MiB (about 200 MiB at first), warm startup under 300 ms, typing-to-frame p95 under 25 ms (preferably 16.7 ms), near-zero idle CPU, tab switching p95 under 25 ms, no fixed delay before diagnostics, and bounded memory for inactive editors and after repeated cycles. Task 013's results stay unchanged in the [migration log](phase-2-5-migration.md#013--performance-and-parity) for comparison.

| Task | Scope | Status |
|---|---|---|
| H01 | Reproducible baseline and harness extensions | Done |
| H02 | Diagnostics and event scheduling | Not started |
| H03 | Editor lifecycle and memory | Not started |
| H04 | Long lines and large files | Not started |
| H05 | React and DOM rendering | Not started |
| H06 | IPC and shared-core costs | Not started |
| H07 | WebView runtime, startup and bundle | Not started |
| H08 | Idle CPU, background work and reclamation | Not started |
| H09 | Experimental development builds | Not started |
| H10 | Report and recommendation | Not started |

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
