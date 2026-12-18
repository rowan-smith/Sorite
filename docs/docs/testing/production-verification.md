---
title: Production verification (final Phase 5 qualification)
---

# Production verification (final Phase 5 qualification)

This is the plan for verifying the native workbench, the default desktop frontend, on physical machines at the end of Phase 5. It brings together the measurements, manual protocols and real-window checks that the [pending verification table](../roadmap/native-frontend-validation.md#pending-verification) still holds open.

:::info[Deferred to the end of Phase 5]
The owner made the native workbench the default desktop frontend on 2026-12-17 without these results, and moved every item here to the final Phase 5 production qualification checkpoint ([FINAL-000](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-5-final/000-deferred-owner-hardware-verification.md); [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)). The consolidated checklist is [remaining verification](./remaining-verification.md). They are deferred, not waived: nothing here gates a phase or package before then, and a run in CI or a virtual machine still never counts in its place.
:::

## What is needed, and what is missing

Nothing below has been run yet. The project has no physical machine, no GPU, and no tester with a screen reader or an input method. Each row stays pending until a person runs it, and a run in CI or in a virtual machine is never counted in its place. The [owner-run kit](./owner-run-kit.md) gives the exact commands, the expected behaviour of each check, and the result file to send back.

| Item | Pending rows | Needs | Available now |
|---|---|---|---|
| Measurements on hardware, both frontends | PV-2, PV-4 | A physical Linux (X11 and Wayland), Windows x64 and macOS (arm64 and x64) machine, each with a GPU; one display at 1080p and 100 %, one at a fractional scale (1440p or 4K), one at a high refresh rate | Missing: machines |
| Screen readers | PV-3, PV-5 | A tester with NVDA and Narrator (Windows), VoiceOver (macOS) and Orca (Linux) | Missing: tester and machines |
| Input methods | PV-3, PV-6 | A tester with Japanese, Pinyin and Korean input, emoji pickers, dead keys and AltGr on each system, IBus and Fcitx on Linux | Missing: tester and machines |
| Real windows on Windows and macOS | PV-1, PV-8 to PV-14 | The machines above at 100, 150 and 200 % | Missing: machines |
| Start-up and key-to-pixels from outside the process off X11 | PV-7 | The application's own start-up and input timing on Windows, macOS and Wayland, labelled internal and never compared with external key-to-pixels; an external tool stays a Phase 4H follow-up | Decided (owner, 2026-12-16): internal timing accepted for initial verification; the kit labels every timed figure |
| Preview and panel hosts on Windows and macOS | PV-12, PV-13 | The hosts (ADR 0084) and then a Mac for the sandbox check | Missing: implementation and a Mac |
| Long fuzz campaigns on Windows and macOS | PV-15 | CI time only | Can run in CI |

## Steps, in order

```mermaid
flowchart LR
  A[Artifacts for both frontends] --> B[Measurements on each machine]
  B --> C[Screen-reader protocol]
  C --> D[Popups and accessibility reassessed]
  D --> E[Input-method protocol]
  E --> F[Real-window checks per package]
  F --> G[Ledger: results and remaining rows]
  G --> H{Owner decision}
```

1. **Artifacts.** Use the native and WebView development builds of one commit from CI, or release builds of that commit. Record the commit in every result.
2. **Measurements.** On each machine, run the kit for both frontends in one session ([native benchmarks](../development/native-benchmarks.md)):

   ```sh
   python3 tools/native-frontend/kit.py run --native <sorite> --web <sorite-web> \
     --tools <xready, xlatency> --machine physical --runs 3 \
     --workloads open50,tabs,scroll,large,longline,split,multiselect,idle,terminal,panels,search,notifications \
     --out <machine>.json
   python3 tools/native-frontend/kit.py check <machine>.json
   ```

   Repeat with each renderer override (glow and wgpu, NF-004). Record every condition the [budgets](../roadmap/native-frontend-migration.md#performance-budgets-and-regression-criteria) list. Evaluate the results against the budgets and regression criteria, scope by scope. Figures are advisory and the owner decides.
3. **Screen readers.** Follow the [screen-reader protocol](./screen-reader-protocol.md) with each reader. Also do the extra steps below for the open limits.
4. **Popups and accessibility, reassessed.** Checkpoint C deferred these until real screen-reader results exist. They are not accepted as permanent limits. With the results of step 3, decide whether each one must be fixed before the switch:
   - popups and pickers that stay inside the window;
   - accessibility rectangles of off-screen text;
   - reading whole long lines in large documents.
5. **Input methods.** Follow the [input-method protocol](./input-method-protocol.md) on each system.
6. **Real windows.** Run the per-package scripts in the ledger (shell, Explorer, version control, AI, preview, panels, settings, dialogs, the Tests, Dependencies, Profiler and Resources windows) on Windows and macOS at 100, 150 and 200 %.
7. **Record.** Add one ledger section per machine and per tester: the conditions, what passed, what failed with its reproduction, and the rows cleared. A row is cleared only by a run on the named platform.

## What a failure means

A failure is recorded and the default does not switch. The stop conditions of the [migration specification](../roadmap/native-frontend-migration.md#stop-conditions) apply. Staying on the WebView workbench as the default is always an acceptable outcome.
