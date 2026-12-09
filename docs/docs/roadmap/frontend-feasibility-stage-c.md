---
title: Frontend feasibility, Stage C ledger
---

# Frontend feasibility, Stage C ledger

Evidence for Stage C of the [frontend feasibility specification](./frontend-feasibility.md), including the requirements the owner added at Gate 1. The Stage F and B evidence is in the [first ledger](./frontend-feasibility-ledger.md).

This is an investigation. The WebView workbench is the default frontend, [ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md) is unchanged, no product crate was changed, and nothing here is a migration.

Every figure was measured on the development virtual machine (4 virtual CPUs, 15 GiB, Linux, Xvfb, software OpenGL through llvmpipe). **None is a hardware result**, and editor-only or slice-only figures are not estimates of a production workbench. Each section keeps three things apart: what was **measured**, what is an **estimate**, and what is a **hypothesis** that was not tested.

Raw data: the files in `docs/docs/roadmap/data/frontend-feasibility-c/` in the repository, named by task (`c4-`, `c7-`, `c10-`, `c11-`, `c2-`).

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

## C7: retained rendering, damage tracking and the caret

**Problem from Stage B.** The egui host repaints the whole window for every caret blink, which cost 0.23 s of CPU in 10 s.

**What was tried.** A retained software surface in the view crate (`editor_view::raster::Retained`). The scene is cut into bands one text row high and each band is hashed; a frame redraws only bands whose hash changed. The caret is not part of the picture: it is composed over a kept copy, so a blink touches a few hundred pixels and builds no scene. A bare-window host (`host-direct`, winit and softbuffer, no toolkit) presents the damaged rectangles.

### Measured

Typing 300 keys into the 900 K file, 1,200 by 800 window, time inside the application from key to presented frame:

| Technique | Frame median | Frame p95 | Pixels redrawn, median |
|---|---|---|---|
| Bare window, band damage | 0.84 ms | 1.58 ms | 24,000 of 960,000 |
| Bare window, whole window redrawn | 3.76 ms | 4.87 ms | 960,000 |

CPU seconds of the process tree over the 9 s after a key press, while the caret blinks (two runs):

| Application | Run a | Run b |
|---|---|---|
| Bare window, caret composed separately | 0.00 | 0.00 |
| Bare window, whole window redrawn per blink | 0.07 | not repeated |
| Stage B editor in egui (whole window through OpenGL) | 0.21 | 0.24 |
| Slice in egui | 0.24 | 0.28 |
| Slice in Iced, software renderer | 0.24 | 0.23 |
| Slice in Iced, default renderer (wgpu on software OpenGL) | 1.11 | 1.01 |
| Slice in Slint, software renderer | 0.05 | 0.06 |
| Slice in Slint, default renderer (FemtoVG on software OpenGL) | 0.39 | 0.40 |
| WebView workbench | 0.70 | 0.77 |
| egui workbench (its caret does not blink) | 0.00 | 0.00 |

Focused at rest and unfocused, every native configuration used 0.00 to 0.01 s in 10 s. The WebView workbench used 0.10 to 0.12 s in both states.

### Reading

- The cost of a blink is decided by how much the host repaints, not by the editor view. With a surface it controls, the view meets the idle objective (0.05 s per 10 s) with a blinking caret. Inside a toolkit, the editor's own damage tracking does not help unless the toolkit also repaints partially: Slint's software renderer does (0.05), egui and Iced do not (about 0.24).
- The figures for the OpenGL and wgpu paths are dominated by software rasterising on this machine and say little about hardware. That they are **higher** than the software renderers here is a property of the virtual machine.
- A software surface costs memory in proportion to the window (two copies of the picture; 7.3 MiB at this size) and CPU in proportion to the damage. On a 4K display a full redraw is nine times the pixels of this test; **not measured**.

## C11: benchmark equivalence

Stage B compared figures taken at different boundaries. Every figure in this section is taken from **outside** the applications, by the same tool, so the boundary is the same for all of them.

| Figure | Boundary | Tool |
|---|---|---|
| Start-up readiness | Process spawn until the editor area of the X screen holds a stable picture with text for 400 ms; the time reported is when that picture first appeared | `xlatency/src/bin/xready.rs` |
| Presentation latency | Key event given to the X server until pixels in the caret's row change | `xlatency` |
| Memory | Proportional set size of the whole process tree 12 s after start, per process, split into anonymous and file-backed | `scripts/measure_c.py` |
| Idle CPU | CPU time of the whole process tree | `scripts/measure_c.py` |

What is compared is still not like for like in function: two rows are complete workbenches, the rest are an editor or a small slice. The tables say which is which, and no slice figure is an estimate of a native workbench.

### Measured: start-up, text shown (ms, two runs each)

| Application | What it is | small.rs | 900 K file |
|---|---|---|---|
| WebView workbench | product, complete | 530, 558 | 570, 671 |
| egui workbench | product, complete | 137, 147 | 283, 345 |
| Editor in egui (Stage B) | editor only | 135, 132 | 315, 337 |
| Editor in a bare window | editor only | 72, 67 | 263, 301 |
| Slice, egui | slice | 159, 147 | 328, 292 |
| Slice, Iced, software renderer | slice | 97, 92 | 257, 277 |
| Slice, Iced, wgpu | slice | 206, 215 | 279, 322 |
| Slice, Slint, software renderer | slice | 98, 93 | 271, 332 |
| Slice, Slint, FemtoVG | slice | 261, 214 | 322, 333 |

For the 900 K file every native row is within noise of the others: the 190 to 230 ms that the larger file adds is the same in each, so it is the core's work on the file and not the host's. The WebView workbench adds only 40 to 110 ms for the larger file, because part of that work overlaps its page load.

### Measured: key to pixels, 900 K file, 100 keys (ms, one run)

| Application | Median | p95 | p99 | Max |
|---|---|---|---|---|
| WebView workbench | 22.6 | 31.7 | 37.5 | 69.4 |
| egui workbench | 14.1 | 18.5 | 19.9 | 25.3 |
| Editor in egui (Stage B) | 9.8 | 14.7 | 17.2 | 20.9 |
| Editor in a bare window | 2.1 | 4.6 | 5.8 | 7.9 |
| Slice, egui | 10.9 | 14.3 | 16.3 | 23.5 |
| Slice, Iced, software renderer | 16.5 | 20.1 | 21.5 | 22.8 |
| Slice, Iced, wgpu | 20.1 | 26.7 | 28.9 | 30.0 |
| Slice, Slint, software renderer | 6.3 | 8.3 | 9.0 | 9.2 |
| Slice, Slint, FemtoVG | 16.7 | 21.6 | 22.0 | 22.4 |

### Measured: idle memory, small.rs, whole process tree (MiB)

| Application | Total | Anonymous | File-backed | Processes |
|---|---|---|---|---|
| WebView workbench | 254.2 | 97.0 | 155.4 | host 112.0, web process 120.1, network process 21.5, sandbox helpers 0.6 |
| egui workbench | 106.7 | 40.0 | 64.7 | one |
| Editor in egui (Stage B) | 108.8 | 41.8 | 65.0 | one |
| Editor in a bare window | 30.3 | 12.2 | 16.2 | one |
| Slice, egui | 112.9 | 43.5 | 67.4 | one |
| Slice, Iced, software renderer | 44.9 | 19.9 | 23.0 | one |
| Slice, Iced, wgpu | 166.7 | 91.8 | 73.0 | one |
| Slice, Slint, software renderer | 48.0 | 19.9 | 26.1 | one |
| Slice, Slint, FemtoVG | 147.1 | 74.2 | 71.0 | one |

With the 900 K file every row is 33 to 42 MiB higher (WebView 296.1, egui workbench 141.2, bare window 65.9, Iced software 77.8, Slint software 80.2).

### Memory by part, where it can be separated

Separated by subtraction between configurations that differ in one thing. These are differences of measured totals, not direct measurements of a component.

| Part | Figure | How it is derived |
|---|---|---|
| Core and editor view with one small file, a window, no toolkit, software surface | 30 MiB (12 anonymous, 16 mapped binary and fonts) | Editor in a bare window |
| The 900 K document in the core (text, syntax tree, highlighting) | about 35 MiB | 900 K file less small.rs, same in every native row |
| A toolkit and the slice's workbench parts, software rendering | 15 to 18 MiB | Iced or Slint software slice less the bare window |
| An OpenGL or wgpu renderer **on this machine** | 65 to 120 MiB | Same slice, hardware-style renderer less software renderer: Slint 99, Iced 122; egui (always OpenGL) is 78 above the bare window |
| The egui workbench's own interface beyond an editor | about 0 at idle | egui workbench 106.7 against the Stage B editor 108.8 |
| WebView subprocesses | 142 MiB | Web and network processes |
| WebView host process (core, bridge, GTK and WebKit libraries) | 112 MiB | The host process |

:::warning
The renderer row is the largest single item in every native total that uses OpenGL or wgpu, and it comes from Mesa's software rasteriser, which this machine uses in place of a GPU driver. On hardware a GPU driver replaces it and its cost is unknown from here. Stage A has to measure it. Until then the memory of the egui rows cannot be read as "what a native workbench costs", in either direction.
:::

## C1: the same slice in three toolkits

The slice is a lazily listed file tree, tabs, a bottom panel with 10,000 rows, theme tokens, a menu bar, a completion popup, a comparison view and the editor. The model is shared and toolkit-free (`core-bridge`: session, tree, panel, tokens, workbench; 1,384 lines with tests); each host renders it. All three use the same editor view crate and the same core, in process.

| | egui 0.38.0 | Iced 0.14.0 | Slint 1.19.1 |
|---|---|---|---|
| Host code for the whole slice | 468 lines | 610 lines | 738 lines (of which about 260 are Slint markup) |
| How the editor is drawn | Directly: the view's glyph atlas is a texture and the scene is one mesh | The retained software surface, shown as one image, replaced when it changes. Drawing from an atlas needs a custom wgpu primitive, which rules out Iced's software renderer | The retained software surface, shown as one image. No public way was found to draw custom glyph geometry from Rust |
| Renderers | OpenGL (glow) or wgpu; no software renderer | wgpu or tiny-skia (software) | FemtoVG (OpenGL), Skia, or its own software renderer with partial repaint |
| Idle memory of the slice (above) | 112.9 | 44.9 software, 166.7 wgpu | 48.0 software, 147.1 FemtoVG |
| Key to pixels p95 (above) | 14.3 | 20.1 software, 26.7 wgpu | 8.3 software, 21.6 FemtoVG |
| Caret blink, CPU in 9 s (above) | 0.24 to 0.28 | 0.23 software, 1.0 wgpu | 0.05 software, 0.40 FemtoVG |
| Virtualised lists | Built in (`show_rows`) | Written by hand in the slice (spacers and the scroll position) | Built in (`ListView`) |
| Docking and splitters | Built-in resizable panels; the product egui app already docks | Written with a drag area and pointer events; a `pane_grid` widget exists and was not used | Written with explicit geometry and a drag area |
| Menus and popups | Drawn in overlay areas | Drawn in a `stack` with pinned layers | Drawn as late siblings; a native `MenuBar` element exists and was not used, because the shared keyboard model drives the slice's menus |
| Platform accessibility tree, **measured** through AT-SPI with a menu open | 19 nodes: buttons for tree rows, tabs, menu titles and items | **Nothing on the accessibility bus.** Iced 0.14 has no accessibility integration | 29 nodes: buttons, a tab, a list, labels |
| Editor text in the accessibility tree | Possible and built in Stage B (the editor's AccessKit nodes go in through egui); not wired into the slice | Not possible today | No interface was found for a custom item to publish text nodes; the image is exposed as an image |
| Input method | Events and caret rectangle pass through; Stage B tested injected events only | Pre-edit and commit events and a caret rectangle are available to a custom widget and are wired; **not tested** | Key text arrives through a focus scope; no interface was found for pre-edit text or a caret rectangle on a custom item. **Not verified** either way |
| Styling | Tokens applied in code; every widget is restyled by hand | Tokens applied through style closures | Tokens are properties of the markup; restyling is declarative |
| Licence | MIT or Apache-2.0 | MIT | GPL-3.0-only, or Slint's royalty-free licence, or a commercial licence. The project is AGPL-3.0-or-later with commercial relicensing kept open, so GPL-3.0-only code would constrain relicensing and the royalty-free licence has conditions of its own. **An owner and legal question, not answered here** |
| Release and stability | Frequent breaking minor releases; the product already tracks it | 0.14.0 of 2025-12-07; breaking releases about yearly | 1.x with a stability promise for its markup |

"Not found" means the public documentation and the crate's API were searched during the slice work, not that the maintainers were asked.

### Result for C1

**No toolkit passes every criterion today**, so the result is "no suitable production host yet", with a ranking:

1. **egui** is the only one where the editor's text reaches assistive technology and where input-method events reach the view, and the project already maintains an egui application. Its weaknesses are measured: it repaints the whole window (blink cost), and it has no software renderer, so its memory depends on the GPU stack, which could not be judged on this machine.
2. **Slint with its software renderer** has the best measured efficiency of the three by a clear margin and declarative styling that would suit a design system. It is blocked by two unanswered capability questions for a custom editor (text accessibility, input method) and by the licence question.
3. **Iced** fails the accessibility requirement outright in its current release. It is not a candidate until that changes.
4. **A bare window with the project's own retained surface** has the best figures of all and full control over accessibility (AccessKit directly) and input methods (winit directly), and is what the editor view needs. It is not a toolkit: the workbench would have to be built on the project's own widgets. That is the largest implementation and maintenance cost of any option (see the estimate).

A combination was not built and is a **hypothesis**: a toolkit window for the workbench with the editor area presented from the retained surface through a child surface of its own, to get partial repaint for the editor inside a toolkit that repaints everything.

## C2, C3, C10: workbench functions

Each function below works in all three slices from one shared model, or is a stated gap. "Model" is toolkit-free code in `core-bridge/src/workbench.rs` and `session.rs`, tested without a window.

| Function | State | Evidence and cost |
|---|---|---|
| Docking: tree on the left or right, bottom panel, show and hide | Works in all three | Layout is the core's own `WorkbenchLayout`, stored through `WorkbenchState` per workspace in a file of the experiment's own. Unit test: layout survives a reload and is kept per workspace |
| Resize by dragging, stored when the drag ends | Works in all three | **Measured** by a scripted drag in each host: the stored width went from 240 to 340. One write per drag |
| Hidden panels do no work | By construction, **not measured by counters in this stage** | A hidden tree or panel is not built at all in any of the three hosts; the model has counters (`listings`, `rows_drawn`, `paints`) that a product test would assert on |
| Virtualised tree and list | Works in all three | 10,000 panel rows; built in for egui and Slint, hand-written for Iced |
| Menus with keyboard walking (F10, arrows, Enter, Escape) | Works in all three | Model unit test; scripted keys in each host with screenshots checked by eye. Native platform menus (macOS menu bar) were not built |
| Popup anchored at the caret (word completion from nearby text) | Works in all three | Placement (below, or above when there is no room) is model code with a unit test. The popup is drawn inside the window; a popup that leaves the window needs a second native window, **not built** |
| Overlays above the editor | Works in all three | The menu and popup are overlays. Inline widgets inside the text (inlay hints, ghost text) were shown in Stage B |
| Comparison (diff) view | Works in all three, limited | Unified view of the buffer against the saved file, computed by the product's own diff (`ide-vcs`), drawn by a second editor view. Side by side with aligned scrolling, and editing in the comparison, were **not built**; side-by-side layout of two views was shown in Stage B's split |
| Keyboard navigation between regions (F6), tree by arrows and Enter | Works in all three | Focus is in the model, not in the toolkit, so it behaves identically. Toolkit-native focus traversal (Tab through controls) is bypassed, which a product would need to reconcile with accessibility focus |
| Terminal | Works in the bare-window host only | The core's terminal screen drawn by the editor view. **Measured** flood of 200,000 lines until the last is shown: 317, 380, 460 ms over three runs, against 279, 348, 376 ms for the WebView workbench and 476, 476, 490 ms for the egui workbench in the existing benchmark. Within a quarter of the WebView figure. **Gap:** no colours, because the core's screen snapshot carries text only; adding them is a core change, outside this experiment. Selection comes from the view |
| Accessibility of the workbench parts | egui and Slint yes, Iced no | AT-SPI survey above |
| Theme tokens | Applied in all three | A neutral dark set stands in for the Architect tokens, whose design files are not in the repository |

What the slices do not show: tabs that can be dragged between groups, split editor groups in a toolkit host, tool windows that float, drag and drop from the file manager, native file dialogs, HiDPI and mixed-DPI monitors, tree virtualisation over a million entries, and every product view (version control, history, merge, debugger, AI, tasks, problems, search, settings).

## Core typing rules for several carets

Stage B found that the core applies its typing rules (auto-indent, bracket pairs, comment continuation) to one selection only; with several carets the experiment sends plain replacements. This is a property of the core, it limits the WebView frontend in the same way, and it is recorded as a backend candidate in the [backlog](./backlog.md), independent of any frontend decision. A second candidate from this stage belongs with it: the terminal screen snapshot carries no colours or attributes.

## C9: a path to accessibility of the whole document

**Problem from Stage B.** Only the visible lines were in the accessibility tree. A screen reader's "read from here" or a braille display's next line stops at the bottom of the window.

**Constraint.** AccessKit is a push interface: the application sends nodes, and the platform adapters answer the platform's text queries from those nodes. The platforms' own interfaces are pull interfaces (UI Automation text ranges, the NSAccessibility text protocol, AT-SPI Text), which would suit a view that reads the document in bounded pieces, but AccessKit does not pass those queries through to the application.

### Options

| Option | What it is | Bounded | Cost |
|---|---|---|---|
| 1. A window that follows the caret | The tree holds the visible lines and a margin of lines on both sides of the caret. When the user or the assistive client moves the caret, the window moves. Lines off screen are read from the document and segmented, not laid out | Yes: margin times two, plus the screen | Small. Built in this stage |
| 2. The whole document for small files | Below a size limit, push every line. Above it, option 1 | Bounded by the limit; it is a second copy of the text while an assistive client is connected | Small |
| 3. Platform text providers backed by the document | Implement the three platform text interfaces directly on bounded reads, beside AccessKit for everything else | Yes, and complete | Large: three platform implementations and their testing; whether AccessKit can share a window's accessibility root with a custom provider was not investigated |

### Built: option 1

`View::a11y_window(margin)` returns the visible lines as before and up to `margin` lines on either side of the caret (200 in the egui host). A line that is not on screen costs one bounded read and grapheme segmentation; it has text, character lengths and word starts but no positions, because it was not shaped. The host answers AccessKit's `SetTextSelection` request for any line in the tree, visible or not, by moving the caret there and revealing it; the window then moves with the caret.

**Measured** (`host-egui/tests/ui.rs`, through `accesskit_consumer`, the library the platform adapters use): in a 3,000 line document with about 25 lines on screen, a client reads line 180 without scrolling, then places the caret 190 lines further on, sixteen times, to the last line. After each step the caret is where the client put it, the tree's own caret agrees, and the tree never exceeds 460 lines.

### What this does and does not give

- A reader that moves the caret as it reads (continuous reading in an editable text field does this in the common screen readers, which is a **hypothesis** here, not something tested) can read the whole document.
- A client that asks for the document's full text or for absolute offsets gets the window, not the document. Offsets are relative to the window and change when it moves.
- Lines off screen have no character rectangles, so hit-testing and magnifier tracking work only on screen.
- A long line still exposes its first 4,096 bytes.
- On a visible line with inlay hints, a selection request is resolved against the display text; the hint's characters shift the position. Not corrected.
- No screen reader was run. Whether the window's movement confuses a reader's own cursor is the first thing to check on real platforms, and it stays a mandatory gate.

**Path.** Option 1 now, option 2 as a cheap complement for ordinary files, and option 3 only if testing with real screen readers shows that a moving window is not acceptable. Option 3 is the only one that is complete by construction.

## C5: security assessment of the hybrid

This is a written review, not a test. Three things in it were exercised in the C4 lab and are marked **measured**; everything else is analysis of the current design ([WebView bridge](../architecture/desktop-web.md#security), [security and workspace trust](../architecture/security.md), [extensions](../architecture/extensions.md)) against a hybrid of a native workbench and editor with WebViews created on demand.

### What changes in the trust picture

Today the page is treated as a party that could be compromised: it reaches the core only through typed commands with size limits, and anything that grants access is confirmed outside it. In a hybrid, the workbench and editor are first-party compiled code in the same process as the core. There is no script engine in that process, so the "compromised page" has no direct counterpart; text from files is drawn as glyphs and never interpreted. What remains untrusted is narrower and has to be named again:

1. **Content rendered in an on-demand WebView** (Markdown, HTML help, later extension panels).
2. **Extensions**, declarative today, executable only as a proposal.
3. **File content passed to native parsers and renderers** in the core's process: text shaping, font tables, images. In the WebView build this work happens inside the engine's sandboxed web process. In a native build it moves into the unsandboxed main process. This is the one place where the hybrid is weaker by construction.

### Each current protection and its hybrid equivalent

| Protection today | Hybrid equivalent | Status |
|---|---|---|
| Typed command contract; Tauri capabilities list only the app's commands; no plugins | Not needed between workbench and core: direct calls in one process. Needed again, much smaller, between the workbench and each preview host: a typed, versioned message set (content in; link activation, scroll position and size out) | Moved and reduced. Designed here, not built |
| Request size limits, queue bounds, `busy` backpressure | Kept as the core's own limits on its public API (they also protect against bugs). For previews: a cap on content size per message and on message rate, with the host ended on violation | Kept in the core. Preview limits not built |
| Content policy allowing only bundled scripts | Per-preview policy, stricter than today's: `default-src 'none'`, inline styles only, no scripts for plain Markdown, images only through a core-served scheme. **Measured:** the lab page ran under `default-src 'none'` with a navigation handler refusing every URL but its own | Kept for previews |
| Web processes in WebKit's sandbox (bubblewrap and seccomp), on by default | Same patched Wry options in the preview host. **Measured:** the lab's web processes ran under `bwrap` in both arrangements | Kept |
| Native dialogs for trust, sharing, AI sends, agent approvals; host-worded text; Cancel is the default; one at a time; refused in unattended runs | The same rules as code-review rules for native dialogs: worded by the code that asks the core, modal, Cancel default, never raised by a preview or an extension view, never drawn by contributed UI. With no bridge there is no page to keep them away from, so the rule has to be kept by construction: contributed UI cannot draw into or over a confirmation | Kept, but enforced by design discipline and tests in place of a process boundary |
| The page never names a path outside the workspace; the core resolves workspace-relative paths | The workbench calls the core's API, whose workspace-anchored checks are unchanged. A preview cannot name paths at all: its resources are served by a scheme handler that asks the core, read-only, inside the document's folder, subject to trust | Kept (core). Scheme handler not built |
| Session generation, transaction ids, replica divergence checks, reload journal | Not needed: there is no replica and no second copy of the text | Removed with the thing they protect. A class of consistency faults goes with them |
| IPC fuzzing of the command surface (`tests/ipc_fuzz.rs`) | Fuzzing of the preview channel (a handful of messages) and of the editor view's input path (already property-tested in Stage B) | Reduced. Not built |
| Engine security updates arrive with the operating system's WebView | Native dependencies (text shaping, rasterising, GPU abstraction, windowing, accessibility) are updated by us through `cargo deny` and advisories | **Maintenance cost moves to the project** |
| Known gaps: WebKit's network process is unsandboxed; X11 does not isolate clients | The same gaps, only while a preview is open. With an isolated host a compromised web process is two boundaries from the core (web process, then host) in place of one | Unchanged in kind, smaller in exposure |

### New exposure to account for

| Exposure | Why it is new | Mitigation, and what is unverified |
|---|---|---|
| Shaping and rasterising untrusted text in the main process | The engine's sandbox no longer contains it | The stack used (Parley, swash and their font readers) is Rust; fuzz the view with hostile text; never load fonts from a workspace. How much `unsafe` the stack contains was not audited |
| GPU drivers in the main process | The WebView keeps GPU work in its own processes | A software surface is possible (C7 shows its cost); otherwise accepted, as every native application accepts it |
| Embedding a preview host's window | Cross-process embedding differs per platform (see C4) | Unresolved. A fallback is a separate preview window |
| In-process UI contributed by extensions | A native toolkit has no cheap isolation for contributed UI | Rule: extension UI is declarative (rendered by first-party code) or lives in an isolated WebView host. No in-process native plugins |
| Focus and input | A preview that has focus receives keys. It must not receive keys meant for a confirmation | Confirmations are modal windows of the workbench process; previews are not focusable while one is open. Not built |

### Extension interfaces and executable extensions

- **Declarative contributions** (commands, menus, key bindings, capability declarations, manifest format 3) are data. A native workbench renders them itself. Nothing changes for security; the work is building native renderers for each kind of contributed view.
- **Extension panels with their own UI** would be WebViews in isolated hosts, one process per extension panel or per extension, with the same typed channel and sandbox as a preview. An extension's page then has less reach than today's design would give it inside a single workbench page, because it never shares a page with the workbench.
- **Executable extensions** (proposed in the extensions document, not built) are out-of-process whichever frontend is chosen and reach the core through capability contracts. The frontend decision does not change that design. It does remove one option: running extension code in the workbench's page.

### Assessment

No current protection is lost without an equivalent, and several exist only to defend a boundary that the hybrid removes. Two items need work before a migration could be called equivalent: the in-process parsing of untrusted content (new exposure) and cross-process embedding of previews (unresolved platform work). Neither was tested in Stage C beyond what is marked measured.

## Workbench parity: what a migration would cost

Everything in this section is an **estimate**. Its anchors are measured sizes; the multipliers are judgement.

### Anchors

| Fact | Size |
|---|---|
| WebView frontend, hand-written TypeScript and CSS-in-TS | about 14,900 lines (16,813 with the generated contract) |
| Its Rust side (session host and Tauri host: bridge, commands, wire types, dialogs) | 16,879 lines |
| egui application (covers the Phase 2 feature set only) | 11,622 lines, about 4,200 of them tests and benchmarks |
| Experiment: editor view | about 2,600 lines |
| Experiment: toolkit-free session and workbench model | 1,384 lines |
| Experiment: one host for the whole slice | 470 to 740 lines |
| Tests that exercise the WebView frontend today | about 1,100 unit tests, a browser accessibility audit, scripted window checks on three systems |
| Precedent in this project | The move from egui to the WebView took nine migration packages and ten hardening packages, and several real-window problems took most of the time |

### Estimate, in units of "the WebView migration plus its hardening" (= 1.0)

| Part | Estimate | What is in it | Confidence |
|---|---|---|---|
| Implementation | 1.0 to 1.5 | Every view again on a native toolkit: shell, docking, tabs and groups, explorer, search, problems, version control with history and merge, debugger, tasks, terminal, AI, settings, extensions, palette; the editor's remaining features (folding, sticky scroll, minimap if wanted, hovers, diagnostics, code lenses, snippets, find and replace, diff with editing). The bridge side shrinks: most of the 16,900 lines of Rust exist to cross a process boundary that would be gone | Medium. The view count is known; the per-view cost in a toolkit is extrapolated from a slice |
| Platform integration | 0.5 to 1.0 | What the browser engine gave for nothing: input methods on three systems, screen readers on three systems, bidirectional and complex text everywhere text appears (not only the editor), font fallback and emoji, HiDPI and mixed DPI, clipboard formats, drag and drop, native menus, an isolated preview host and embedding its window on each system | Low. None of it was verified on real platforms in this experiment; this is where the unknowns are |
| Testing | 0.4 to 0.6 | A new test harness for native UI, porting about 1,100 tests in spirit, accessibility checks per platform, screenshot or scene comparisons, the performance harness on hardware | Medium |
| Ongoing maintenance | Higher than today, continuously | Today the engine vendor maintains text, input, accessibility and rendering. After a migration the project tracks Parley (pre-1.0, breaking releases every few months), a toolkit, AccessKit, winit, a GPU layer and their advisories, and owns every text and input bug. Offsetting: no bridge contract, no generated wire types, no second copy of documents, no patched Wry in the main path | Medium |
| Double work during the transition | 0.2 to 0.4 on top | Phases 3 to 5 keep adding views. Each one built before the switch is built twice, or the phases wait | Depends entirely on when a migration would start |

In total, a migration is **estimated** at two to three and a half times the effort of the WebView migration, with the platform part the least certain. It is not a small step from the experiment: the experiment's code is about a tenth of the user interface a workbench needs.

### Effect on Phase 5

Phase 5 applies a design system to the whole workbench. Doing Phase 5 on the WebView and then migrating would restyle everything twice. If a migration is ever to happen, the least wasteful order is to decide before Phase 5 starts, which is what the specification's final gate already requires. A toolkit with declarative styling (Slint) would take a design system most directly; egui would take it as hand-written drawing code.

## Risks, stop conditions and open questions

### Technical risks

| Risk | Why it matters | State |
|---|---|---|
| Real input methods do not behave as the injected events did | A mandatory gate | Unverified on every platform |
| A moving accessibility window is not acceptable to screen readers | A mandatory gate; the complete alternative is three platform text providers | Unverified |
| GPU-backed native rendering costs far more memory on hardware than a software surface | It decides whether "lighter than the WebView" survives outside the editor | Unknown; needs Stage A |
| Software rendering does not scale to 4K or high refresh rates | The best figures here come from software surfaces at 1,200 by 800 | Not measured |
| No toolkit meets all needs, so the project ends up maintaining its own widget layer | Cost and bus factor | Partly realised already: no candidate passed C1 |
| Embedding a preview host's window on Wayland and macOS | The hybrid's memory case depends on the isolated host | Unresolved |
| Untrusted text shaped in the unsandboxed main process | New exposure (C5) | Stated; mitigation by fuzzing not started |
| Parley and its font stack change under us | 0.12 removed its accessibility feature during this project | Ongoing |
| Results from one virtual machine mislead | Every figure here | Standing warning |

### Stop conditions proposed for any further work

- Real input-method composition or screen-reader reading cannot be made correct on any one of the three platforms with the chosen stack.
- On physical hardware, a native slice with the chosen renderer does not stay under the 150 MiB objective, or does not beat the WebView workbench's key-to-pixels latency.
- The isolated preview host cannot be embedded acceptably on a supported platform and a separate preview window is not acceptable to the owner.
- The licence position of the chosen toolkit is not compatible with the project's licensing plans.
- The estimate above, re-made after hardware and platform checks, exceeds what the owner is willing to spend before Phase 5.

### Open questions

1. What does each renderer cost in memory and latency on real GPUs, on each platform? (Stage A.)
2. Do the three platforms' input methods and screen readers work with the view? (Needs people and machines.)
3. Can a Slint custom item publish text accessibility and receive pre-edit text? (A question for its maintainers or a deeper read of its internals.)
4. Is Slint's licence compatible with the project's plans? (Owner and legal.)
5. Would the editor's own surface inside an egui window remove egui's blink and repaint cost? (A small experiment.)
6. Does file-backed memory kept after an in-process preview go away under memory pressure? (Would change the C4 in-process result.)
7. How does a native workbench take the Architect design system, whose artefacts are not in the repository?

## Gate 2: comparative recommendation

### The three options against the evidence

| | Existing WebView workbench | Native workbench and editor | Hybrid: native workbench and editor, WebView on demand |
|---|---|---|---|
| Exists today | Complete, default, tested on three systems | An experiment's editor and slices | The same, plus a lab for the preview |
| Memory, measured here | 254 MiB with a small file | Editor 30 MiB on a bare surface; slices 45 to 167 MiB depending on renderer; no workbench measured | As native while no preview is open; about 170 MiB more while one is; returns fully only with an isolated host |
| Key to pixels p95, measured here | 31.7 ms | 4.6 ms (bare surface) to 26.7 ms (worst slice) | As native |
| Start to text, small file, measured here | 530 to 560 ms | 70 to 260 ms | As native |
| Idle CPU, measured here | 0.10 s per 10 s at rest, 0.7 while the caret blinks | 0.00 at rest; 0.00 to 1.1 while blinking depending on host | As native |
| Input methods, screen readers, complex text | Provided by the engine and verified by its vendor | To be built and verified by the project; **unverified** | The same as native |
| Rich content (Markdown, help, extension panels) | Free | Each needs a native renderer or is not offered | Free, at the preview's cost |
| Security boundary | Page sandboxed away from the core | No script engine; untrusted text shaped in the main process | As native, with previews two boundaries from the core |
| Cost to reach parity | None | **Estimated** 2 to 3.5 times the WebView migration | The same, plus the preview host and embedding |
| Ongoing cost | A bridge and a second copy of state; engine maintained by vendors | Text, input, accessibility and rendering maintained by the project | The same as native, plus a small preview channel |
| Largest unknown | None new | Hardware behaviour and platform verification | Those, and embedding another process's window |

### Recommendation

**Keep the WebView workbench as the product frontend, and do not request a migration plan at this gate.** The outcome of Stage C against its own criteria is **inconclusive**, not a failure:

- What is established: the host-independent editor on the authoritative core works, reads the document in bounded pieces, and on this machine is several times lighter and faster than the WebView editor at the same external boundary. An isolated preview host returns all of its memory. Long lines and off-screen accessibility have workable, bounded designs.
- What blocks a migration decision: no candidate toolkit passed C1; the two mandatory gates (real input methods and screen readers on three platforms) are untouched; the memory of GPU-backed rendering, which dominates every native total except the software ones, cannot be judged without hardware; and the cost estimate is large with its least certain part unverified.

If the owner wants the question taken to a decision, the evidence points to one bounded next step and no more: **Stage A together with platform verification on physical machines**, using the existing experiment binaries (the Stage B editor in egui, the bare-window editor, and the Slint and egui slices). That step needs the owner's hardware and people who use an input method and a screen reader; it needs little new code. Its results would either meet the stop conditions above, which closes the question in favour of the WebView, or justify a migration plan and a new ADR before Phase 5.

Independently of the frontend question, three findings are worth having in any outcome and are recorded as candidates, not started: the core's typing rules for several carets, colours in the core's terminal snapshot, and the caret-blink and idle costs of the WebView workbench that the same external tools now measure.

Closing the investigation here and staying on the WebView is a sound reading of the same evidence: the WebView meets the product's needs today, its measured costs are known, and every native advantage shown here is from a virtual machine.

### Owner decision, 2026-12-10

The owner did not take the recommendation above as the outcome. The decision at Gate 2 is that the evidence is sufficient to select an architecture and plan a migration towards a native workbench and editor with on-demand WebViews; that Stage A moves into implementation and hardening; and that hardware performance and accessibility verification stay mandatory before production. The plan, approved with amendments the same day, is [ADR 0044](../adr/0044-native-workbench-and-editor.md) and the [native frontend migration specification](./native-frontend-migration.md). The measurements, gaps and risks recorded in this ledger are unchanged by the decision and are carried into that plan's register of uncertainties.

### Budget

The specification proposed five working days for Stage C. The stage was done in one continuous session by an agent and was not tracked in days; it stopped when each task had a result or a stated gap, not at a spent budget.
