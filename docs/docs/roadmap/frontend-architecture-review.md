---
title: Frontend architecture review
---

# Sorite frontend architecture review

Date: 2026-12-09. Status: accepted in principle by the owner on 2026-12-09 as a direction for investigation. Nothing here is decided, implemented or migrated, and no ADR is changed. The experiment proposed below was revised and is specified in the [frontend feasibility experiment](./frontend-feasibility.md); where the two differ, that page applies. One correction: Parley removed its built-in AccessKit integration in version 0.12.0, so the accessibility work is larger than this review assumed.

## Short answer

1. **The WebView frontend cannot meet the memory and start-up targets on the one platform we have measured, and most of the gap is the engine, not our code.** An empty WebKitGTK page costs about 233 MiB and 330 ms before any Sorite script runs. Our workbench adds about 20 MiB.
2. **That evidence is from one software-rendered Linux VM.** Windows (WebView2) and macOS (WKWebView) are unmeasured. Physical hardware will probably improve frame times. I do not expect it to remove a multi-process browser engine's memory floor, but that is reasoning, not measurement.
3. **Native is not automatically better.** The first egui frontend was fast and small because it did little: one caret, no text shaping, no bidirectional text, weak IME, no screen-reader text. Those gaps are the reason we moved to the WebView. A native editor that closes them will cost more than egui's 103 MiB, and nobody has measured how much.
4. **If we are ever going to change, now is the cheapest moment.** The web frontend is about 18,500 lines today. Nearly every remaining package in Phases 3 to 5 adds to it, and Phase 5 is entirely frontend.
5. **Recommendation:** do not migrate now, and do not close the question either. Run a bounded two-part experiment before the UI-heavy Phase 3 packages. Part A measures the existing builds on real hardware. Part B builds one native editor component and tests the three things that sank egui: IME, complex text and accessibility. The long-term architecture I would choose if Part B passes is a **hybrid**: native Rust workbench and editor, with a WebView created only on demand for previews, documentation and extension interfaces. If Part B fails, keep the WebView and stop asking.

## What was reviewed

- ADR 0002 (egui), 0027 (WebView candidate), 0028 (runtime independence), 0029 (frontend roles).
- The Phase 2.5 feasibility and migration logs and the Phase 2.5H hardening log, including the H10 table and the H07 start-up and memory breakdowns.
- Code size and structure of `apps/desktop` (egui), `apps/desktop-web` (React, CodeMirror, Tauri host, session host) and the shared crates.
- The remaining roadmap written earlier today.
- Current public status of Iced, Slint, the Linebender stack, Lapce and Floem, and Zed (web pages fetched on 2026-12-09; some were cached copies up to six weeks old).

## Measured facts

All numbers are from the Phase 2.5H log, on a 4-vCPU Linux VM with software rendering (llvmpipe), same core, same harness.

| Measure | egui | WebView after 2.5H |
|---|---|---|
| Warm start, small file | 195 ms | 627 ms |
| Cold start | 321 ms | 803 ms |
| Idle memory, whole process tree (PSS) | 103 MiB | 249 MiB |
| Typing, 900 K file | 2.4 ms frame CPU | p95 27 ms to next frame (page work 4 to 7 ms) |
| Tab switch p95, 50 documents | 16 ms | 110 to 129 ms |
| 100 open documents, memory | 137 MiB | 412 MiB |
| Memory per open document | about 0.4 MiB | about 1.7 MiB |
| Scrolling a decorated file, p95 | 15 ms | 99 ms |
| Two windows | 152 MiB | 356 MiB |
| Edit to diagnostics | 21 ms | 46 ms |
| AI answer shown, terminal flood | 410 ms, 453 ms | 182 to 277 ms, 424 ms |

Where the WebView cost comes from:

| Component | Memory | Start-up |
|---|---|---|
| Engine and host before any Sorite script (empty page, bundle loaded) | 233 MiB | about 330 ms |
| Workbench without an editor | +7 MiB | about +90 ms to ready |
| Editor with a small file | +13 MiB | about +100 ms |

Process split at idle: host 104 MiB, WebKit web process 121 MiB, WebKit network process 21 MiB.

## Inherent limits versus our own overhead

**Ours, and already removed in 2.5H:** the diagnostic timer, long-line typing cost, per-tab views, bridge chatter (1,677 calls per 100 tab switches down to 564), a real leak (1,390 MiB down to 158 MiB), idle activity in the page.

**Ours, still open:** the React commit on a tab switch (33 to 39 ms), JSON transfer of large documents (1.5 s for 50 MB), the fixed limit of four live editor views. Phase 4H already plans these. Together they could plausibly bring tab switches and large files to acceptable levels. They do not touch the floor.

**Inherent to a system WebView:**

- A browser engine runs as several processes, each with its own heap, JIT, style and layout engines, and a network stack we do not use. This is the 233 MiB.
- Start-up waits for those processes before our first line runs.
- Every document exists twice: once in the Rust core and once as a JavaScript replica with a DOM for the visible part.
- We ship three different engines (WebKitGTK, WKWebView, WebView2) with different performance, bugs and release cycles. We already carry a patched, vendored Wry to keep the Linux sandbox on.
- WebKitGTK does not let us inspect its heap, and its caret keeps the compositor awake at idle.

**What the VM distorts:**

- Frame times. The measurement cannot be shorter than two frames, and painting is done on the CPU. Typing and tab-switch figures on real GPUs should be better, for both frontends.
- Possibly memory, in either direction. A GPU process adds memory; software surfaces also cost memory. Unknown.
- It says nothing about Windows or macOS. WebView2 and WKWebView are generally regarded as better engines than WebKitGTK, and their shared system libraries are partly paid for already by the operating system. Unverified for Sorite.

**Can further optimisation reach the objectives?** Against the advisory targets of idle memory under 150 MiB and warm start under 300 ms: on Linux, no, unless hardware results are very different from the VM. On Windows and macOS: unknown. For typing and tab switches: probably yes on real hardware after the Phase 4H work.

One piece of context cuts the other way. rust-analyzer alone adds about 577 MiB. In a real session the frontend's extra 146 MiB is a minority of the total. It matters most for start-up feel, for light use, for several windows, and for the claim of being exceptionally lean.

## What the WebView gives us that native must replace

- Text shaping, bidirectional text, font fallback, emoji, ligatures.
- IME on three platforms.
- An accessibility tree that screen readers already understand.
- CodeMirror: multiple carets, rectangular selection, folding, bracket matching, search, decorations, the merge view.
- Flexible layout and styling. The Phase 5 Architect design (tokens, themes, compact chrome) is cheap to express in CSS.
- Markdown and documentation rendering, streamed AI output, future extension interfaces.

The egui frontend lacks most of this today (see known limitations: one caret, no shaping or bidi, CJK and emoji drawn as boxes, IME preview not inline, editor text not exposed to screen readers).

## What we can reuse

The important structural fact: **the frontend is already replaceable.**

- `ide-core` and the other shared crates (about 104,000 lines of Rust) have no UI dependency.
- The session host (about 11,000 lines) is Tauri-free, with one owner thread and a versioned, typed protocol. A native frontend could call it in-process without serialisation.
- The egui app (about 11,600 lines) already runs on the same core, with a headless UI test harness and measured baselines.
- Wry and our sandbox patch can keep serving on-demand WebViews in a hybrid.

Reusable native components (status from general knowledge unless noted; verify before adopting):

| Need | Candidates |
|---|---|
| Shaping, layout, text editing primitives | Parley (Linebender; an April 2026 update notes work on full AccessKit text properties and IME through a new input layer), cosmic-text (used by Iced and the COSMIC desktop, includes an editor model) |
| Accessibility | AccessKit (already used by egui) |
| Terminal emulation | `alacritty_terminal` (used by other Rust editors and terminals) |
| Rendering | wgpu, Vello (its hybrid renderer was described as roughly beta quality in April 2026), tiny-skia for CPU |
| Syntax | Tree-sitter, already in the core |
| Markdown | A Rust parser for simple native rendering; WebView for rich previews |
| Dialogs, menus, windows | rfd, muda, winit or tao |

No ready-made native Rust code-editor widget matches CodeMirror's feature set under a licence and ownership we would want. The editor component is the real cost of going native.

## Alternatives, ranked

Scores are judgement, not measurement, except where a number is cited.

| Rank | Option | For | Against | Ceiling |
|---|---|---|---|---|
| 1 | **Hybrid: native Rust workbench and editor; WebView only on demand** for previews, documentation, extension interfaces | Native floor at idle; one renderer on all platforms; in-process core, no bridge; web content still possible where it is the right tool; reuses core, session host, egui app and Wry | We must build and own a code editor component, including IME and accessibility; highest engineering risk; Architect styling must be rebuilt natively | High, if the editor component succeeds |
| 2 | **Stay on the WebView and optimise** (current decision, ADR 0029) | Working today; mature text, IME, accessibility; cheapest; Phase 4H work already planned | Engine memory and start-up floor; three engines; replica of every document; Linux is the weakest platform | Medium for memory and start-up; high for features |
| 3 | **Qt** (Widgets or Quick, through Rust bindings) | The most mature native toolkit; strong text, IME and accessibility; proven by several IDEs; existing editor and terminal components | C++ toolchain and a large runtime; Rust bindings are thinner than the toolkit; LGPL or commercial licensing to manage beside AGPL and relicensing; conflicts with a Rust-first, few-dependency policy | High |
| 4 | **Slint** for the whole UI | Stable 1.x, commercial backing, declarative and design-system friendly, accessibility and IME supported, small footprint | No code editor component, and its drawing model makes a custom one awkward; licence is GPLv3, royalty-free with attribution, or commercial, which needs a legal check against AGPL-3.0-or-later and the relicensing plan | Medium to high for chrome; uncertain for the editor |
| 5 | **Iced** for the whole UI | Rust-native, shaping through cosmic-text, IME added in 0.14, proven by a full desktop environment including an editor and a terminal | No accessibility in the releases reviewed; pre-1.0 with breaking changes | Medium to high once accessibility lands |
| 6 | **egui for everything, as it was** | We have it and its numbers; simplest | No shaping or bidi in its own text; immediate mode makes a polished, dense IDE harder; this is the option we already left | Medium |
| 7 | **Linebender stack** (Xilem, Masonry) | Architecturally the most promising Rust-native path: Vello, Parley, AccessKit designed in | Not presented as production-ready; APIs moving | High later; revisit in a year |
| 8 | **Floem** (Lapce's toolkit) | Proven for a code editor | Small team; slow release cadence (latest Lapce release January 2026); accessibility unverified | Medium |
| 9 | **GPUI** | Proves a native Rust GPU IDE can reach 1.0 quality | Not wanted for independence from Zed; reference only | High |
| 10 | Own toolkit from scratch; three native per-platform UIs; a bundled engine (CEF, Electron, Servo) | | Cost, triple work, or more memory than today | |

For the shell inside option 1, I would try **egui first**, because we already have it, its tests and its baseline, then compare **Slint** for the chrome if egui cannot carry the Architect design. The editor component should be written so that it does not depend on the shell framework.

## Recommended long-term architecture

Conditional on the experiment below:

```mermaid
flowchart LR
  Core[ide-core and crates] --- Host[Session host, in-process]
  Host --- Shell[Native workbench shell]
  Shell --- Ed[Editor view crate: Parley, AccessKit, IME]
  Shell --- Term[Terminal view: alacritty_terminal]
  Shell -. on demand .-> WV[WebView: preview, docs, extension UI]
```

- The Rust core stays authoritative. The session protocol stays, so the WebView workbench could remain a supported second frontend during any transition.
- One new crate holds the editor view: layout, painting, input, IME and the accessibility tree. It takes text and decorations from the core and draws; it holds no document of its own. This removes the replica.
- A WebView exists only while a preview, documentation page or extension interface is open, and is destroyed afterwards.

If the experiment fails, the recommended architecture is the current one, with Phase 4H as planned, and the question is closed in an ADR so it is not reopened without new evidence.

## Trade-offs, plainly

| | Stay on WebView | Hybrid native |
|---|---|---|
| Idle memory (VM, measured) | 249 MiB | egui today 103 MiB; a full native editor will be higher, unknown |
| Start-up (VM, measured) | 627 ms | egui today 195 ms |
| Text, IME, accessibility | Solved by the engine | Ours to build and keep working on three platforms; the top risk |
| Editor features | CodeMirror | Reimplement multi-caret, folding, search, decorations, inlays, merge view |
| Consistency across OSes | Three engines | One renderer |
| Styling for Architect | CSS | Native theming; more work per component |
| Extension interfaces | Natural | Through on-demand WebViews or declarative contributions |
| Bridge | JSON and replicas | In-process calls |
| Maintenance | Engine updates, vendored Wry patch | Our own editor component for the life of the product |
| Delivery risk | Low | High until the editor is proven |

## Now or later

- The shared core and session host are unaffected by the choice. Only presentation moves.
- Today's web frontend is about 18,500 lines. Phase 3 packages 013D, 018, 019, 021 to 035 and all of Phase 5 add user interface. A rough expectation is that the frontend at least triples by the end of Phase 5. That is an estimate, not a measurement.
- Phase 5 would be designed around web styling. Redoing it natively afterwards would repeat the whole phase.
- So a switch after production maturity costs several times a switch now. If the experiment says switch, it should happen before the UI-heavy part of Phase 3. If it says stay, we proceed with confidence and stop paying for doubt.
- The backend-only packages (013A to 013C and most of 014 to 017) can continue during the experiment without waste.

## Bounded feasibility experiment

Nothing in the product, the default frontend or the ADRs changes. Work happens on a separate branch.

### Part A: measure what we have on real hardware

No code. Run the existing development archives and benchmark kit on a physical Windows, macOS and Linux machine. This has been outstanding since Phase 2.5H.

| Result on all three platforms | Meaning |
|---|---|
| Idle process-tree memory at or under 150 MiB, warm start at or under 300 ms, typing p95 at or under 25 ms | The VM misled us. Stay on the WebView. Skip Part B. |
| Memory clearly above 200 MiB on any platform | The floor is real there. Run Part B. |
| In between | Owner's call; Part B is still informative. |

### Part B: one native editor component, hosted in the existing egui app

Scope, fixed:

- A renderer-independent editor view crate using Parley (or cosmic-text if Parley blocks), fed by the existing core. Viewport-only layout.
- Syntax colours, diagnostics underlines, multiple carets, selection, folding of one region kind, a 100,000-character line, a 50 MB file.
- Inline IME composition.
- Bidirectional and complex-script text, CJK and emoji fallback.
- An AccessKit tree exposing lines, caret and selection.
- One on-demand WebView showing a Markdown preview, created and destroyed.
- Not in scope: workbench redesign, feature parity, the terminal, any change to the web frontend.

Acceptance criteria, measured with the 2.5H harness on the same VM, interleaved with the WebView build, and repeated on hardware where available:

| Area | Criterion |
|---|---|
| Idle memory, process tree | At or under 130 MiB with one file open |
| Warm start, small file | At or under 250 ms on the VM |
| Typing on the 900 K file | Frame CPU p95 at or under 8 ms |
| Typing on the 100,000-character line | p95 at or under 16 ms |
| Tab switch across 50 documents | p95 at or under 25 ms |
| Memory per open document | At or under 0.6 MiB |
| Idle CPU, editor focused | No repaints without input |
| Preview WebView | After closing, memory returns to within 15 MiB of the level before opening, within 30 s |
| Unicode | The existing typing-vector and compatibility cases pass: graphemes, combining marks, bidi caret movement, ligatures, CJK and emoji |
| IME | Scripted composition passes on Linux; manual composition works on Windows and macOS |
| Accessibility | The platform tree exposes line text, caret and selection; a screen reader reads the current line and follows the caret on at least two platforms |
| Effort | A written estimate, from the spike's real cost, of the work to reach editor parity and workbench parity |

Stop rules:

- A fixed budget set by the owner in advance. When it is spent, the experiment ends with whatever was learned.
- If inline IME, screen-reader text or bidirectional editing cannot be made to work within the budget, the result is "stay on the WebView".
- If memory or start-up miss their criteria by more than a quarter, the advantage is too small to justify the migration.

### Part C: decision

The owner chooses between staying (ADR 0029 confirmed, question closed) and a migration plan (a new ADR, a parity checklist, and a revised Phase 5). Until then the roadmap stands as written.

## Challenges to earlier decisions

- **ADR 0029 made the WebView the production default before any hardware measurement.** The 2.5H report itself recommended validating on hardware first. Part A corrects that.
- **ADR 0027 compared the WebView with egui as it was,** not with a native editor built on a real text stack. That comparison was fair for the time and is the gap Part B fills.
- **The advisory targets (150 MiB, 300 ms) were set and then left unmet without a decision.** Either the targets or the architecture should change; the experiment tells us which.
- **Phase 4H package P4H-016 (rendering reassessment) is scheduled after Phase 4.** If this question matters, that is too late. It should be answered by this experiment and P4H-016 reduced to a confirmation.

## Limits of this review

- No new measurements were taken. All numbers are from the existing logs.
- No physical hardware, and nothing on Windows or macOS.
- Framework status is from public pages read today and from general knowledge, marked where unverified. Accessibility status of Iced, Floem and GPUI, and typical memory of Qt and other native editors, should be checked before they influence a decision.
- Licence notes are not legal advice. Slint and Qt in particular need a proper check against AGPL-3.0-or-later and the commercial relicensing plan.

## Sources read today

- [Iced releases](https://github.com/iced-rs/iced/releases)
- [Linebender, first quarter 2026 update](https://linebender.org/blog/tmil-25/)
- [Slint licence](https://raw.githubusercontent.com/slint-ui/slint/HEAD/LICENSE.md)
- [Lapce releases](https://github.com/lapce/lapce/releases)
- [Zed 1.0 announcement (title only)](https://zed.dev/blog/zed-1-0)
- [A Tauri and Electron comparison (one machine, one run; weak evidence)](https://dev.to/gethopp/tauri-vs-electron-performance-bundle-size-and-the-real-trade-offs-1el4)
