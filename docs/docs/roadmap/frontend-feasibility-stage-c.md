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

## C8: long lines, correct in bounded memory

**Problem from Stage B.** A line over 4,096 bytes is laid out in pieces of 2,048 bytes so that only the visible part is read and shaped. The borders were at fixed byte offsets, so a border could fall inside a grapheme cluster, a ligature, a word of joining letters or a right-to-left run.

**Approach.** A border is still near a multiple of 2,048, so the piece that holds a byte is found without scanning the line, but its exact place is chosen from a window of text: 256 bytes before the nominal place and 64 after.

1. Candidates are the grapheme cluster boundaries in the window.
2. They are ranked by what the characters say: not inside a run of the opposite direction (from the bidirectional classes of the neighbours and the nearest strong character), after white space if possible, otherwise not between two characters that can shape together.
3. **Shaping is the judge.** For the best candidates in turn (at most 12), the window is laid out whole and as two parts; the candidate is taken if the two parts give the same glyphs in the same places as the whole. A font decides what a ligature or a joining form is, so this is the only check that does not guess.
4. Each piece gets the direction of the whole line (the first strong character in the line's first 1,024 bytes) through an invisible direction mark, so a piece that happens to start with the other script is not laid out backwards.
5. In a right-to-left line the pieces are placed from the right end.

Borders and line directions are cached per revision. Nothing is kept per line of the document.

### Measured (tests in `editor-view/tests/long_lines.rs`)

Each test compares a stretch of a long line around a border with the same text as a short line that is never cut: every caret position must be at the same distance from the start of the stretch, within one pixel.

| Case | Before | Now |
|---|---|---|
| A 25 byte emoji family sequence repeated; the caret steps one cluster at a time across borders | Fail | Pass |
| A Hebrew phrase across a border in a left-to-right line | Fail | Pass |
| A right-to-left line: placed from the right, positions decrease monotonically across borders | Fail | Pass |
| Arabic words (joining forms) across a border | Fail | Pass |
| `->` repeated with no white space, and operators between words | Pass | Pass |
| Reads for a frame in the middle of a 1.8 MB line | | Under 20,000 bytes; first frame under 10,000; cache within its bound |

The ligature case passed before the change as well: caret positions do not move when a ligature is cut, because ligature glyphs in a monospace font keep their advances. That test shows no regression; it does not show the improvement. The shaping check in step 3 is what covers ligatures, and it compares glyphs, not carets.

### Remaining gaps

- **A joined run longer than the window** (for example 128 or more Arabic letters with no space) has no clean place to cut and is cut at a cluster boundary, so two letters get the wrong joining form. No natural word is that long. The general cure is to shape every piece with a margin of context on both sides and keep only its own glyphs; that was not built.
- **Explicit direction controls** (embeddings, overrides and isolates) that open in one piece and close in another are not carried across the border.
- **The line direction** is taken from the first 1,024 bytes. A line whose first strong character comes later is treated as left-to-right.
- With soft wrap on, each piece starts a new row, so a long line has a short row at each border (as in Stage B).
- The view crate gained one dependency, `unicode-bidi`, for character classes.
