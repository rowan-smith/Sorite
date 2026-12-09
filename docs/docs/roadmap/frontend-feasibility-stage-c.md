---
title: Frontend feasibility, Stage C ledger
---

# Frontend feasibility, Stage C ledger

Evidence for Stage C of the [frontend feasibility specification](./frontend-feasibility.md), including the requirements the owner added at Gate 1. The Stage F and B evidence is in the [first ledger](./frontend-feasibility-ledger.md).

This is an investigation. The WebView workbench is the default frontend, [ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md) is unchanged, no product crate was changed, and nothing here is a migration.

Every figure was measured on the development virtual machine (4 virtual CPUs, 15 GiB, Linux, Xvfb, software OpenGL through llvmpipe). **None is a hardware result**, and editor-only or slice-only figures are not estimates of a production workbench. Each section keeps three things apart: what was **measured**, what is an **estimate**, and what is a **hypothesis** that was not tested.

Raw data: [`data/frontend-feasibility-c/`](./data/frontend-feasibility-c/).

## C4: on-demand WebView

**Question.** In a hybrid, a Markdown preview would be a WebView that exists only while it is open. Does closing it give the memory back?

**Method.** `experiments/native-frontend/webview-lab`: a plain winit window with no GTK of its own stands in for a native workbench. The preview is a 120-section HTML page with a strict content policy, loaded by the product's patched Wry with the web process sandbox on. It is opened, held 300 ms, closed, and reopened, with a measurement after 1, 20 and 100 cycles and 30 s of rest. Two arrangements:

- **In-process:** the WebView is a child of the native window. WebKitGTK is loaded into the workbench process on first use.
- **Isolated host:** the WebView lives in a separate preview host process, which is ended when the preview closes. The workbench process never loads WebKit.

Memory is the proportional set size of the lab process and all descendants, in MiB.

### Measured

| | In-process | Isolated host |
|---|---|---|
| Before any preview | 30.2 | 30.1 |
| First preview open | 194.0 | 201.2 |
| 30 s after closing, 1 cycle | 123.5 | 30.2 |
| 30 s after closing, 20 cycles | 123.6 | 30.2 |
| 30 s after closing, 100 cycles | 124.6 | 30.2 |
| Kept after the first close | **+93.3** | **+0.1** |
| Growth from cycle 1 to cycle 100 | +1.0 | 0.0 |
| Web and network processes 30 s after closing | none | none |
| WebKit processes immediately after closing | still running (they exit during the rest) | 1 or 2 outliving the host briefly, gone within the rest |
| Time to reopen, median / p95 (page reports its second frame) | 165 ms / 208 ms | 335 ms / 402 ms |
| First open | 157 ms | 319 ms |
| Workbench thread blocked while opening, median / p95 | 6.9 ms / 8.7 ms (first open 130 ms) | 0.5 ms / 0.6 ms |

What the in-process arrangement keeps after closing, in the workbench process itself:

| Kind | Before | After 1 cycle | After 100 cycles |
|---|---|---|---|
| Anonymous (private data) | 6.6 | 33.7 | 34.7 |
| File-backed (mapped libraries) | 23.6 | 87.1 | 87.1 |
| Shared memory | 0 | 2.8 | 2.8 |

### Outcome against the acceptance

| Criterion | In-process | Isolated host |
|---|---|---|
| Within 15 MiB of the earlier level 30 s after closing | **Fail**: 93 MiB kept. 27 MiB of it is private data; 64 MiB is library pages that stay resident and that the kernel could drop under memory pressure, which was not tested. | **Pass**: 0.1 MiB |
| Growth over 100 cycles is bounded | Pass on this evidence: 1.0 MiB over 99 further cycles, about 10 KiB a cycle, all anonymous. Whether it levels off was not established. | Pass: none |
| Opening never blocks the editor | The first open blocks the workbench thread for 130 ms (loading and initialising WebKitGTK); later opens for about 7 ms | Pass: under 1 ms |

So the hybrid's memory advantage survives opening a preview **only with an isolated preview host**. With it, the cost is about 170 ms more per open on this machine and about 171 MiB while a preview is open, which is roughly what the whole WebView workbench costs over a native one.

### Not measured, and risks

- **Embedding.** The isolated host showed the preview in its own top-level window. Placing another process's window inside a workbench pane is platform work that was not done: X11 can reparent a window, Wayland needs a subsurface protocol or a compositor-specific route, Windows allows a child window owned by another process, and macOS has no supported way to embed another process's view (a remote layer or drawing into a shared surface would be needed). This is the largest open question for the hybrid and it is a **hypothesis** that it can be solved acceptably on all three platforms.
- **In-process on other platforms.** WebView2 on Windows already runs its browser in separate processes and WKWebView on macOS keeps the engine out of process; the retained 93 MiB is a WebKitGTK observation and may not hold elsewhere. Not measured.
- **GTK and winit in one process.** The in-process arrangement pumps the GTK main loop from the winit loop. The lab polls every 2 ms while a preview exists; a product would have to integrate the two loops properly to keep idle CPU at zero. The isolated host avoids this.
- **Channel.** The lab's only message is "ready". A typed, bounded channel between workbench and preview host (content in, scroll position and link clicks out) is designed in the security assessment and was not built.
- Reopen times are from a virtual machine without a GPU.
