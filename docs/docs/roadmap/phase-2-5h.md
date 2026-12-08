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
| H01 | Reproducible baseline and harness extensions | In progress |
| H02 | Diagnostics and event scheduling | Not started |
| H03 | Editor lifecycle and memory | Not started |
| H04 | Long lines and large files | Not started |
| H05 | React and DOM rendering | Not started |
| H06 | IPC and shared-core costs | Not started |
| H07 | WebView runtime, startup and bundle | Not started |
| H08 | Idle CPU, background work and reclamation | Not started |
| H09 | Experimental development builds | Not started |
| H10 | Report and recommendation | Not started |
