---
title: Frontend feasibility ledger
---

# Frontend feasibility ledger

Evidence for Stages F and B of the [frontend feasibility specification](./frontend-feasibility.md). Work stopped at Gate 1. Stage C was not started, no product crate was changed, the WebView workbench is still the default and [ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md) is unchanged.

Everything here was measured on the development virtual machine (4 virtual CPUs, 15 GiB, Linux, Xvfb, software OpenGL through llvmpipe). **None of it is a hardware result.** Stage A (physical machines) has not run.

- Branch: `claude/project-thread-hkfn62`, created from the Phase 3 working branch and merged with it once more before measuring (commit `3725453`).
- Code: `experiments/native-frontend/`, its own Cargo workspace. Product crates are used as they are (`ide-core` by path).
- Raw data: [`data/frontend-feasibility-runs.json`](./data/frontend-feasibility-runs.json).

## Outcome by task

| Task | Outcome | Summary |
|---|---|---|
| F1 | Pass, with two gaps | Interleaved harness for all three frontends and an external key-to-pixels tool. No external long-line figure for egui; tab switching not re-measured for egui and the WebView. See [Measurements](#measurements). |
| F2 | Pass | The real core runs in-process under an egui window with no product change. |
| B1 | Pass | Design note below. Parley pinned at 0.14.0. |
| B2 | Pass | Viewport-only layout from bounded core reads; syntax colours, diagnostics underlines, line numbers, scrolling, a 100,000 byte line and a 50 MB file. |
| B3 | Pass | 924 typing vectors pass; a random two-view test keeps view and core identical; undo and redo are the core's. |
| B4 | Pass on Linux by script, **inconclusive** for a real input method | Injected composition events pass. No input method could be run here; Windows and macOS not run. |
| B5 | Pass, with two listed limits | Bidirectional caret and selection, combining marks, ligatures, CJK and colour emoji. |
| B6 | Pass for the Linux platform tree, **inconclusive** for screen readers | AT-SPI exposes text, caret, selection and edits. No screen reader was run on any platform. |
| B7 | Pass | Folding, inlay hints, inline completion, soft wrap, two views of one document. |
| B8 | Figures for every target on the VM; **inconclusive** on hardware | Six targets met, one missed by 0.03 MiB, caret-only repaint not possible in egui. See [Measurements](#measurements) and [Targets](#targets). |

## B1: design note

### Pinned versions

| Crate | Version | Use |
|---|---|---|
| parley | =0.14.0 (features `std`, `system`, `complex-scripts`) | Shaping, bidirectional layout, line breaking, cursor and selection geometry |
| swash | 0.2.10 | Glyph rasterisation (outlines, colour outlines, colour bitmaps) |
| unicode-segmentation | 1.13 | Grapheme boundaries for multi-caret deletion |
| eframe / egui | =0.38.0 (the product's version) | First experimental host only |
| accesskit | 0.25.2 through egui | Accessibility tree |

Parley's `PlainEditor` is not used: it owns its text buffer. Parley's AccessKit feature no longer exists (removed in 0.12.0), so the accessibility data is our own.

**Fallback check (cosmic-text).** cosmic-text is at 0.19.0 on crates.io. It was not built here. It remains the fallback if Parley stalls, with the known difference that its `Buffer` and `Editor` types are designed to hold the text, so using it under a core-owned document would again mean using only its shaping and layout layer. Nothing found in Stage B gave a reason to switch.

### Parley interfaces used

`FontContext::new`, `LayoutContext::new`, `LayoutContext::ranged_builder`; `RangedBuilder::{push_default, push, build_into}`; `StyleProperty::{FontFamily, FontSize, LineHeight, Brush, OverflowWrap}`, `FontFamily::Source`, `LineHeight::Absolute`, `OverflowWrap::Anywhere`; `Layout::{new, break_all_lines, len, full_width, lines, is_rtl}`; `Line::items`, `PositionedLayoutItem::GlyphRun`; `GlyphRun::{style, run, positioned_glyphs}`; `Run::{font, font_size, normalized_coords}`, `FontData { data, index }`, `Blob::id`; `Cursor::{from_byte_index, from_point, index, affinity, geometry, next_visual, previous_visual, next_visual_word, previous_visual_word}`, `Affinity`; `Selection::{new, geometry_with, word_from_point, text_range}`; `Cluster::{from_byte_index, text_range, visual_offset, advance, is_word_boundary, next_logical}`.

### Model

```mermaid
flowchart LR
  core["Shared core: rope, transactions, undo, selections of record"]
  src["Source: bounded reads (line count, line length, a byte range of one line, its styling)"]
  view["View: scroll anchor, selections, folds, pre-edit, ghost text"]
  shared["Shared: layout cache and glyph atlas"]
  scene["Scene: rectangles and textured quads in physical pixels"]
  host["Host (egui today): events in, one mesh out, IME rectangle, accessibility nodes"]
  core --> src --> view
  view <--> shared
  view --> scene --> host
  host -- "Action" --> view
  view -- "Intent" --> host
  host -- "core command or replica transaction" --> core
  core -- "selections of record, replica feed" --> view
```

- **No text in the view.** The view reads through `Source`: a line count, a line length, a byte range of one line and its styling. It keeps no buffer. The only text held outside the core is the display text of laid-out pieces in the layout cache, bounded as below.
- **Edits are intents.** A key press becomes an `Intent`. With one selection the host calls the core's own edit command, so the core's typing rules apply and nothing is mirrored. With several carets the view sends ascending changes and the host applies them as one replica transaction (`Ide::sync_replica`). Undo and redo are `Ide::undo` and `Ide::redo`. After every edit the view takes the selections of record back from the core.
- **Revision awareness.** `Source::revision` invalidates per-line measurements. Layouts are keyed by content, so a stale layout cannot be shown for changed text: the key would differ.
- **Other views of the same document** keep their own selections. They are carried across an edit by the core's replica feed (`Ide::sync_replica` with no updates returns the changes since a base revision).
- **Positions** are a line and a UTF-8 byte offset in that line, plus an affinity bit on the caret. The affinity is needed wherever one position has two places on screen: the end of a wrapped row, and the border between left-to-right and right-to-left text.
- **Scroll anchor** is a line and a pixel offset inside it. No table of all line heights exists, so opening a 50 MB file costs nothing per line in the view.
- **Inserted display text** is one mechanism for inlay hints, fold markers, inline completion, IME pre-edit and tab padding: text spliced into the display of a line with a map between document bytes and display bytes. The caret cannot rest inside it.
- **Long lines** (over 4,096 bytes) are laid out in pieces of 2,048 bytes. Only pieces that intersect the viewport are read from the core and laid out; the others are estimated from their byte length and replaced by real sizes when first laid out.
- **Drawing interface.** `Scene { below, glyphs, above, carets }`: solid rectangles and atlas quads in physical pixels. The host draws them in that order. The egui host turns a scene into one `egui::Mesh` with one texture.

### Bounds

| Cache | Bound | Notes |
|---|---|---|
| Layout cache | 600 pieces by default (`Shared::capacity`); pieces not used in the last two frames are dropped once the bound is passed | One piece is one line, or 2,048 bytes of a long line. A test pages through a 100,000 byte line 200 times and checks the bound. |
| Glyph atlas | 1,024 px wide, grows from 256 to at most 4,096 px high (1 to 16 MiB of RGBA); when full it is cleared and the layout cache with it | One atlas per window, shared by all views. |
| Syntax colours in the host | 32 blocks of 64 lines per document | Refetched when the revision changes or the core reports new highlights. |
| Per-view state | Selections, folds, one pre-edit string, one ghost string, sizes of the pieces of long lines laid out at the current revision | No text. |

### Accessibility without Parley's integration

The view emits plain data for each visible line: display text, the byte length of every character cluster, its x position and width, word starts, direction, and the caret and selection as (line, character index). The egui host maps this to an AccessKit multi-line text input with one text run per line. This is about 60 lines in the host and would be the same amount in another host that uses AccessKit.

## Evidence by task

Run everything with `cargo test` in `experiments/native-frontend` (19 tests) and the two scripts named below.

### F2: the core in-process

`host-egui` depends on `ide-core` by path and calls `Ide::new`, `open_file`, `poll`, `edit`, `undo`, `redo`, `set_selection`, `sync_replica`, `syntax_spans` and reads `OpenDocument`. No product change was needed. The stop condition of Stage F did not occur.

### B2: rendering

| Check | Evidence |
|---|---|
| Viewport-only layout | `an_edit_lays_out_only_the_lines_it_changed`: a repaint builds 0 layouts, an edit builds 1, a second view of the same document builds 0. |
| No text outside the viewport | `a_very_long_line_is_read_and_laid_out_in_bounded_pieces`: a frame on a 100,000 byte line reads under 8,000 bytes from the document; jumping to its end reads under 16,000. |
| Cache bound | Same test: 200 page-downs through the wrapped line stay within the bound. |
| Syntax colours, diagnostics underlines, line numbers | Drawn from `Ide::syntax_spans` and `OpenDocument::diagnostics` in the real window. Diagnostics underlines were exercised with synthetic ranges in the headless example only; no language server was attached. |
| 50 MB file | Opens and scrolls; start-up figure in [Measurements](#measurements). |

### B3: editing through the core

| Check | Evidence |
|---|---|
| Typing vectors | `typing_vectors_pass_through_the_view`: all 924 vectors of `apps/desktop-web/tests/typing-vectors.json` under the three option sets. They hold by construction because the core executes the command; the test proves the path from key press to core and back. |
| View and core never diverge | `view_and_core_never_diverge`: 6 seeds of 1,500 random actions (motions, typing in several scripts, deletion, paste, clicks, added carets) through two views, one of them wrapped. After every step each position is a character boundary in the core's text and what the view lays out equals the core's lines. |
| Undo history is the core's | Same test: undoing everything restores the original text, redoing restores the final text. |
| Several carets | `several_carets_edit_as_one_transaction`: three carets type and delete as one replica transaction; two undo steps restore the text; the other view's caret stays on its text. |
| Stale snapshots | Not applicable in this form: the view holds no snapshot. Layouts are keyed by content and measurements by revision. |

### B4: input methods

`ime_preedit_is_inline_and_only_a_commit_reaches_the_document` and `a_cancelled_composition_leaves_no_trace` inject the events winit delivers (`Ime::Preedit`, `Ime::Commit`). Pre-edit is drawn inline and underlined, is not in the document, moves the candidate rectangle reported to the platform, and a commit is one core undo step.

**Not verified:** composition with a real input method. No input method framework is installed on the VM (installing one was refused in an earlier session and was not retried). Windows and macOS were not run. The active segment inside the pre-edit (`active_range_chars`) is received but not drawn differently.

### B5: complex text

| Case | Evidence |
|---|---|
| Caret moves in visual order through right-to-left text | `the_caret_moves_in_visual_order_through_right_to_left_text` |
| One position, two places at a direction border | `one_position_between_directions_has_two_places` |
| A logical selection across directions is drawn in pieces | `a_logical_selection_across_directions_is_drawn_in_pieces` |
| Combining marks and emoji sequences are one step; a grapheme is deleted whole | `combining_marks_and_emoji_sequences_are_one_step` |
| A caret stop inside programming ligatures | `ligatures_keep_a_caret_stop_inside` |
| CJK and emoji come from fallback fonts; emoji in colour | `cjk_and_emoji_fall_back_to_other_fonts` |

Limits found:

1. A long line is laid out in pieces. A ligature, a grapheme cluster or a bidirectional run that straddles a piece border (every 2,048 bytes of a line longer than 4,096 bytes) is shaped as two parts. Choosing borders at whitespace would remove most cases; it was not done.
2. The emoji family has to come before the generic monospace family in the font list. With the system's monospace set first, a monochrome font that covers emoji (GNU Unifont here) was chosen. Characters that exist in both the emoji font and nowhere in the editor font will therefore render as emoji.

The WebView compatibility cases (`--compat`) are page checks and could not be run against the experiment; the cases above cover the same ground for text.

### B6: accessibility

- `the_accessibility_tree_has_lines_caret_and_selection` reads the tree through `accesskit_consumer`, the library platform adapters use: document text, caret, selection text, word and line navigation, bounding boxes, and the tree after typing.
- `scripts/atspi_check.py` reads the **Linux platform tree** (AT-SPI on a session bus) from the running window: role `entry`, the text, the line at an offset, the caret after key presses, the selection, the text after typing and character extents. Result: `ok`.

**Not verified:** a screen reader on any platform (the acceptance asks for two). UI Automation and NSAccessibility were not read. Only visible lines are in the tree, and a long line exposes its first piece.

### B7: architectural checks

| Check | Evidence | Document unchanged by presentation |
|---|---|---|
| Folding | `folded_lines_are_skipped_by_painting_and_motion` | Folds are hidden line ranges in the view |
| Inlay hints | `inlay_hints_are_drawn_but_are_not_positions` | Hints are inserted display text |
| Inline completion | `inline_completion_is_shown_after_the_caret_and_accepted_as_one_edit` | Ghost text is inserted display text until accepted |
| Soft wrap | `soft_wrap_breaks_rows_and_keeps_both_ends_of_a_row_reachable` | Rows are a layout property |
| Two views, one document | `two_panes_show_one_document_and_keep_their_own_carets`, and the property test | One core document, two views |

These are slices, not features: hints come from a stand-in and not from a language server, only the first line of a multi-line completion is shown, and folds are set by the host.

## Measurements

All figures: development VM, software rendering, medians over the runs stated, the three applications run in turn within each repetition. Harness: `experiments/native-frontend/scripts/measure.py`; external tool: `experiments/native-frontend/xlatency`. "egui" is the existing fallback application, "WebView" the default product build, "native" the experiment. The native window is an editor with tabs and nothing else, so it is not a like-for-like workbench (see [Limitations](#limitations)).

### Start-up

Milliseconds from process start. The boundaries differ and are not equivalent: egui and native report the first frame presented; the WebView reports its own "ready" mark.

| File | egui, first frame | native, first frame | WebView, ready | Runs |
|---|---|---|---|---|
| small.rs (20 KB) | 139.7 | 133.9 | 498.2 | 7 |
| r900k.rs (900 KB) | 148.1 | 149.3 | 558.4 | 7 |
| long100k.txt (one 100,000 byte line) | 149.9 | 131.8 | 584.5 | 3 |
| t50m.txt (50 MB) | 116.4 | 290.5 | 1386.1 | 3 |

The native experiment opens the file before its first frame, so its first frame contains the text. egui opens files asynchronously, so its first frame for the 50 MB file does not contain the text and the time to text was not measured for it.

### Idle memory

Proportional set size of the whole process tree, KiB, 3 runs.

| State | egui | native | WebView |
|---|---|---|---|
| Empty window | 102,482 | 104,771 | 235,125 |
| small.rs open | 108,211 | 108,709 | 259,813 |
| r900k.rs open | 142,857 | 144,733 | 302,125 |

Incremental memory, native only:

| Step | PSS, KiB | Increment |
|---|---|---|
| Empty window | 104,771 | |
| One 20 KB file | 108,709 | +3,938 |
| One 900 KB file (in place of the small one) | 144,733 | +39,962 over empty |
| Two views of small.rs | 106,985 | not distinguishable from one view (the difference is inside run-to-run variation) |
| 50 documents of 20 KB opened | 150,274 | +41,565 over one file, 848 KiB (0.83 MiB) per further document |
| After switching through the 50 tabs | 150,320 | +46 |

The per-document increment includes the core's rope, syntax tree and highlight state. The view keeps no per-document text, but the two shares were not separated. GPU allocations could not be measured: under llvmpipe they are ordinary process memory and are inside these totals.

### Typing: three latencies, kept apart

300 keys per run, 3 runs. These are different boundaries and must not be compared across columns.

**Application processing time** (inside the process, milliseconds, p95):

| File | native, editor view only | native, UI pass | native, frame CPU | egui, UI pass | egui, frame CPU | WebView, JS transaction | WebView, IPC round trip |
|---|---|---|---|---|---|---|---|
| r900k.rs | 0.47 | 0.56 | 1.83 | 0.72 | 2.39 | 4 | 1 |
| long100k.txt | 0.35 | 0.43 | 1.62 | 0.62 | 3.26 | 2 | 1 |

"Frame CPU" in egui and native is the CPU time of the whole frame including drawing, which under software rendering is also the rasterisation. It is the nearest available figure to frame submission for those two.

**Frame submission approximation** (WebView only): time to the next animation frame after the edit, p95 21 ms (r900k.rs) and 17 ms (long100k.txt). This is quantised by the 60 Hz frame clock and has no equivalent in the other two.

**Externally observed presentation** (key press injected through XTEST until the pixels at the caret change in the X server's framebuffer; 100 keys per run; capture period 0.2 ms for the small watch area, about 1.1 ms for the long-line one):

| File | | egui | native | WebView |
|---|---|---|---|---|
| r900k.rs | median | 14.5 | 9.3 | 22.2 |
| | p95 | 19.5 | 12.2 | 29.4 |
| | runs | 2 of 3 | 3 of 3 | 3 of 3 |
| long100k.txt | median | not obtained | 8.0 | 15.1 |
| | p95 | not obtained | 10.8 | 27.9 |
| | runs | 0 of 3 | 1 of 3 | 3 of 3 |

Missing runs are harness failures (the window was not found in time), not application failures. For egui on the long line, the watched area never changed within the timeout, so there is no figure. An earlier interrupted attempt on r900k.rs gave the same ordering (native p95 14.2 and 15.4, egui 23.4, WebView 31.4 and 33.0); it is in the raw data.

This is the only one of the three measurements that has the same boundary for all applications. It ends at the X framebuffer under Xvfb: there is no compositor and no display in the path.

### Tab switching and scrolling (native only)

| Workload | Editor view p95 | UI pass p95 | Frame CPU p95 |
|---|---|---|---|
| Tab switch over 50 documents | 0.74 ms | 0.98 ms | 2.32 ms |
| Scrolling r900k.rs | 0.62 ms | 0.71 ms | 2.10 ms |

egui and the WebView were not re-measured for tab switching in this stage. The Phase 2.5H report holds their earlier figures, taken with a different harness.

### Idle CPU

CPU seconds of the process tree over 10 s, 3 runs.

| State | egui | native | WebView |
|---|---|---|---|
| Unfocused | 0.00 | 0.00 to 0.01 | 0.11 |
| Focused, at rest | 0.00 | 0.00 | 0.10 |
| Focused, caret blinking for the whole window | no blink timer measured | 0.23 | not separated |
| Focused, blinking switched off | | 0.00 | |

In the native experiment the caret blinks for 10 s after the last input and then stays lit, the same rule the WebView uses. While it blinks, egui repaints the whole window on each change, which costs 0.23 s per 10 s on this VM. The "at rest" row is measured after the blinking has stopped.

## Targets

Native experiment, VM only. A pass here is a pass on the VM and says nothing yet about hardware.

| Measure | Objective | Stretch | Measured | Outcome on the VM |
|---|---|---|---|---|
| Idle memory, one file open | 150 MiB | 130 MiB | 106.2 MiB (20 KB file), 141.3 MiB (900 KB file) | Objective met for both. Stretch met for the small file only. An editor-only window: a floor, not a workbench. |
| Warm start to text shown | 300 ms | 250 ms | 133.9 ms (small), 149.3 ms (900 KB), 290.5 ms (50 MB) | Met, stretch met except for the 50 MB file |
| Typing, 900 K file, frame submission p95 | 16.7 ms | 8 ms | Frame CPU 1.83 ms; external presentation 12.2 ms | Met. The stretch is met by the in-process figure and not by the external one; the two are different boundaries. |
| Typing, 100,000 character line, p95 | 25 ms | 16.7 ms | Frame CPU 1.62 ms; external presentation 10.8 ms (one run) | Met |
| Tab switch over 50 documents, p95 | 25 ms | 16.7 ms | Frame CPU 2.32 ms | Met |
| Memory per open, unfocused document | 0.8 MiB | 0.5 MiB | 0.83 MiB, including the core's share | **Not met**, by 0.03 MiB. Attribution between view and core is inconclusive. |
| Idle CPU, focused | 0.05 s per 10 s | 0.02 s | 0.00 s at rest; 0.23 s while the caret blinks | Met at rest. **Not met while blinking.** |
| Idle CPU, unfocused | 0 | 0 | 0.00 to 0.01 s | Met within the resolution of the measurement |
| Caret blink repaints only the caret | required | | Whole window repainted | **Not met in the egui host.** One timer and stopping when unfocused are met. |

Stage B's early stop conditions did not occur: inline pre-edit, bidirectional editing and platform accessibility text all work with the stack, and neither idle memory nor warm start misses its objective.

## Gate 1 recommendation

**Continue to Stage C, and run Stage A as soon as hardware exists.** This is a recommendation for the owner; nothing beyond Stage B has been started.

Reasons:

1. The question Stage B was set to answer has a positive answer on the evidence available: a view that holds no text, reads the core in bounded pieces and sends edits as core commands can do bidirectional text, inline composition and a platform accessibility tree with Parley and AccessKit, in about 3,200 lines.
2. On every measure that could be taken with one boundary for all three applications, the experiment is at or ahead of both existing frontends on this VM: roughly 150 MiB less than the WebView at idle, a third of its start-up time, and under half its key-to-pixels time.
3. Nothing found is evidence of infeasibility. The two unmet items are a host property (egui repaints whole windows) and a 0.03 MiB margin that includes the core's own state.

What this does **not** establish, and what the owner should weigh:

- **The memory result is mostly the absence of WebKit, not the new editor.** The existing egui application already idles within 2 MiB of the experiment. What the experiment adds over egui is correct text, composition and accessibility, which are known weaknesses of the egui editor.
- **The expensive part is still ahead.** The editor is an estimated 10,000 to 15,000 lines to parity, and the workbench around it is not estimated at all. Stage C exists to find that out and to compare hosts.
- **Hardware may change the ordering of the latency and CPU figures.** Software rendering penalises whatever draws most.
- Real input methods, screen readers, Windows and macOS are unverified.

If Stage C is approved, the findings to carry into it are: caret-only repaint as a selection criterion for the host framework; the editor view is already host-independent (the egui host is 1,125 lines); and the on-demand WebView reclamation test (C4) decides whether the hybrid direction keeps the memory advantage once a preview has been opened.

Alternatives at this gate, as the specification lists them: stop and stay on the WebView (the experiment code stays on its branch and nothing is merged), or extend Stage B once to verify input methods and screen readers on real platforms before spending on Stage C.

Budget used: Stage F and Stage B were completed in one working session on 2026-12-09, against proposed budgets of several working days. No budget was exhausted.

## Limitations

What the figures and tests above do **not** show:

1. **No hardware.** Every figure is from a virtual machine with software rendering. Frame times, presentation latency, start-up and idle CPU will differ on real GPUs and compositors, in either direction. Stage A has not run, so there is also no hardware baseline of the existing frontends.
2. **GPU memory was not measurable.** Under llvmpipe, surfaces and textures are ordinary process memory and are inside the PSS totals. On hardware they move to the driver and need the platform's counters.
3. **A window with one editor is not a workbench.** The experiment has tabs and two panes and nothing else: no explorer, panels, terminal, debugger, settings or extensions. Its memory and start-up are a floor for a native workbench, not an estimate of one. The egui application, which has those things, is the nearer comparison for a whole native workbench today.
4. **Linux only.** Windows and macOS were not built or run. Font discovery, IME and accessibility adapters differ per platform.
5. **Input methods:** scripted events only. **Screen readers:** none run.
6. **Text quality was not judged by a person.** Glyphs are greyscale anti-aliased with hinting, placed on whole pixels. There is no subpixel anti-aliasing, no gamma tuning, and no synthesised bold or italic.
7. **egui as host cannot repaint part of a window.** Each caret blink repaints the whole window (see idle CPU). The specification asks for a caret-only repaint; that is a host property and is one input to the framework comparison in Stage C.
8. **Long lines** are shaped in 2,048 byte pieces (see B5).
9. **Several carets do not get the core's typing rules** (auto-close, auto-indent): the core's edit command works on one selection, so multi-caret edits are plain replacements. Bringing the rules to several carets is a core change, out of scope here.
10. **Diagnostics underlines, inlay hints and completions were fed from stand-ins**, not from a running language server. The drawing path is the same; the wiring to the core's semantic state was not done.
11. **No scroll bar, minimap, gutter markers, bracket matching, search highlights, popups, diff or merge view.** See the parity estimate.
12. The external latency tool measures to the X server's framebuffer under Xvfb. There is no compositor and no display scan-out in that path.

## Parity effort estimate

Actual cost of B2 to B7 (one working session on 2026-12-09, well inside every budget):

| Part | Lines of Rust |
|---|---|
| `editor-view` (layout cache, atlas, view, input, accessibility data) | 2,040 including test helpers |
| `host-egui` (core adapter, window, input mapping, mesh, IME, AccessKit) | 1,125 |
| Tests | 700 |

For comparison, the WebView editor is 4,392 lines of TypeScript on top of CodeMirror 6. About 1,100 of those (the replica protocol and the mirrored typing rules) have no native equivalent because the view talks to the core directly.

What Stage B built is the part that was in doubt: text layout, editing through the core, complex text, IME and accessibility plumbing. What CodeMirror gives the WebView editor today and a native editor would still have to build:

| Group | Items | Rough size |
|---|---|---|
| Editor chrome | Scroll bars, gutter markers (folds, breakpoints, change bars, blame), bracket matching, indent guides, rainbow brackets, whitespace marks, search highlights, sticky scroll | Small each; they are more rectangles and glyphs in the scene |
| Popups anchored to text | Completion list, hover, signature help, code actions, diagnostics tooltips, find bar | Workbench widgets; depend on the host framework chosen in Stage C |
| Line-map features | Code lens and other block widgets between lines, snippet tab stops, rectangular selection, drag and drop, wrap indent | Medium; the line map has to learn blocks |
| Views | Side-by-side diff with aligned gaps, three-way merge pane | Large; today this is `@codemirror/merge` |
| Platform work | Real IME on three platforms, screen readers on three platforms, text quality tuning, high-DPI and mixed-DPI | Large and mostly testing on hardware; cannot be done on this VM |

Estimate, stated as a judgement and not a measurement: reaching what the WebView **editor** does today is several times the Stage B code, in the order of 10,000 to 15,000 lines of Rust, with the platform work and the diff and merge views as the dominant and least predictable parts. That covers the editor only. The workbench (everything around the editor) is the subject of Stage C and is not estimated here.
