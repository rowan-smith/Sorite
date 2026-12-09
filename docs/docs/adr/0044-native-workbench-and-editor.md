# 0044: Native workbench and host-independent editor, with WebViews on demand

- Status: **Proposed** (2026-12-10). Prepared at the owner's request after Gate 2 of the [frontend feasibility investigation](../roadmap/frontend-feasibility.md). Not accepted, and no migration has started.
- Date: 2026-12-10
- Would supersede, on acceptance: the frontend roles in [0029](./0029-frontend-roles-after-phase-2-5h.md) (WebView as primary and default; "no other rendering framework migration"), and the page-side parts of [0040](./0040-docked-views-and-workspace-layout.md). Until accepted, 0029 stands unchanged.
- Builds on [0002](./0002-ui-framework.md) (egui), [0027](./0027-webview-frontend-candidate.md), [0028](./0028-rendering-runtime-independence.md), [0033](./0033-capability-and-command-contracts.md)
- Evidence: [Stage F and B ledger](../roadmap/frontend-feasibility-ledger.md), [Stage C ledger](../roadmap/frontend-feasibility-stage-c.md). Plan: [native frontend migration specification](../roadmap/native-frontend-migration.md)

## Context

The owner decided at Gate 2 (2026-12-10) that the investigation gave enough evidence to select an architecture and plan a migration, that the preferred direction is a native workbench and a host-independent native editor with WebViews created only where rich content needs them, and that physical-hardware benchmarking moves from a precondition of the decision to an acceptance criterion of the implementation.

What the investigation established, all on a virtual machine with software rendering:

- An editor view that holds no text and reads the core's document in bounded pieces passes the product's typing vectors and is several times lighter and faster than the WebView editor at the same external boundary.
- No toolkit passed every criterion. egui is the only candidate where the editor's text reaches assistive technology and input-method events reach the view today. Slint's software renderer was the most efficient, with two capability questions and a licence question open. Iced exposes nothing to assistive technology.
- A WebView that is closed returns its memory only when it lives in a separate process.

The owner's constraints for this decision: keep the shared Rust core and the authoritative document; reuse what exists; do not build a general-purpose GUI toolkit; record every remaining uncertainty; hardware performance and accessibility verification remain mandatory before production.

## Decision

### 1. Shape

```mermaid
flowchart LR
  subgraph proc[Sorite process]
    core[ide-core: documents, undo, trust, services]
    model[Workbench model: views, docks, tabs, commands, focus]
    view[Editor view: layout, scene, input to intents]
    tk[Toolkit layer: egui views, windowing, AccessKit]
    core --- model
    core --- view
    model --- tk
    view --- tk
  end
  tk -. typed, bounded channel .-> host[Preview host process: WebView, sandboxed]
```

One process holds the core, a toolkit-free workbench model, the editor view and a thin toolkit layer. Rich content runs in separate preview host processes that exist only while it is shown.

### 2. Toolkit: egui, kept thin and replaceable

**egui (through eframe and winit, with AccessKit) is the workbench toolkit.**

| Reason | Evidence |
|---|---|
| It is the only candidate that meets the accessibility and input-method requirements for a custom editor today | Stage B (AccessKit text ranges, injected IME events), Stage C AT-SPI survey |
| The project already has an egui workbench (`apps/desktop`, about 7,400 lines without tests: explorer, tabs, tasks, terminal, debugger, AI and agent panels) that stays buildable under 0029 | Reuse instead of a new start |
| Permissive licence (MIT or Apache-2.0), no effect on AGPL or commercial relicensing | Licence review |
| It needs no toolkit of our own | Owner constraint |

Its measured weaknesses are accepted with mitigations, and each has a stop condition in the specification:

| Weakness | Mitigation |
|---|---|
| Immediate mode repaints the whole window on any change | Repaint only on events (measured: 0.00 s CPU at rest). The editor's content is cached per line in the view, so a repaint re-submits geometry and does not re-shape text |
| A blinking caret costs a whole-window repaint (0.24 s per 9 s on software OpenGL) | The caret blinks for 10 s after input and then stays lit (as today). If hardware measurement still misses the idle budget, the editor area is presented from the view's retained surface, or the default becomes a steady caret. Decided by measurement at the first hardware checkpoint |
| No software renderer in eframe; memory depends on the GPU stack | See rendering below |
| Weak complex-text support in its own labels | Text that can contain user content (file names, tab titles, tree rows, problems, search results, terminal) is laid out by the editor view's Parley layout cache and drawn as glyphs. egui's own text is used for fixed interface strings only |

**The toolkit is kept replaceable without building one.** All workbench state and behaviour lives in a toolkit-free model crate (shown in Stage C: one model, three hosts, 470 to 740 lines each). egui code draws the model and forwards input. No view keeps state in egui memory that the model does not own.

**Named alternative: Slint**, should egui meet a stop condition. It cannot be chosen now: no way was found for a custom item to publish accessible text or receive pre-edit text, and its licence (GPL-3.0-only, or a royalty-free licence with an attribution duty and a ban on exposing Slint's interfaces, or a commercial licence) needs an owner and legal decision against the project's AGPL and relicensing plans. Iced is not a candidate until it has accessibility. GPUI stays a reference only.

### 3. Rendering

- **The editor view is the unit of rendering reuse.** It produces a scene (rectangles, glyphs from its own atlas, carets) and has two presenters, both built: a textured mesh given to the toolkit's GPU renderer, and a retained software surface with damage tracking in bands and the caret composed separately.
- **Default:** GPU rendering through eframe (wgpu, with glow as the fallback), the editor as a mesh.
- **Software path:** where no usable GPU exists (remote desktops, virtual machines, broken drivers) the operating system's software OpenGL or WARP is used first, because it needs no new code. A CPU backend for egui exists as a third-party crate at version 0.0.2; it is evaluated in the rendering package and adopted only if it is correct and maintained. The renderer is chosen before the first window, automatically with an override, as the WebView build does today.
- **Retained rendering and damage tracking** apply where the project owns the surface: the editor's retained surface, the terminal (same view), and cached layouts. The workbench chrome is immediate-mode and cheap. A retained scene graph for the whole workbench is not built.
- No GPU compute, shaders of our own or custom text rasteriser beyond the view's atlas.

### 4. Editor and core

- The core stays authoritative for text, revisions, undo, selections of record, persistence, trust and processes. The view owns layout, scrolling, carets in flight and nothing durable.
- The view's `Source` interface is synchronous and bounded (a line count, a line length, a byte range of one line). Documents therefore live in the same process as the view. See remote development below.
- Every edit is one core transaction applied by the core's own typing rules. The page-side replica, revision reconciliation and the document bridge of the WebView frontend have no successor.
- Long lines are laid out in pieces with shaping-checked borders (Stage C8). Accessibility exposes a window of lines that follows the caret (Stage C9), with the whole document for files under a size limit.

### 5. WebViews on demand

- A WebView exists only for content that needs a browser engine: Markdown and HTML preview, rendered documentation, and extension panels that bring their own page. No workbench chrome and no editor runs in a WebView.
- **Lifecycle:** created when the view is first shown, ended when it is closed or has been hidden for a set time, never kept warm in the background. A crashed or hung host is ended and the view offers a reload.
- **Isolation:** the existing pinned Wry with the web process sandbox on, a per-view content policy, no core access except a typed, versioned, bounded channel (content in; scroll position, link activation and size out). Resources are served by a scheme handler that asks the core, read-only, inside the document's folder and subject to workspace trust.
- **Per platform:**

| Platform | Arrangement | Why | Open |
|---|---|---|---|
| Linux, X11 | Separate preview host process, its window embedded by reparenting | In-process WebKitGTK kept 93 MiB after closing | Focus and input hand-over |
| Linux, Wayland | Separate preview host process. Embedded if a supported route exists, otherwise a preview window placed beside the workbench | No general cross-process embedding | Which route; whether a separate window is acceptable |
| Windows | In-process WebView2 control, to be confirmed by measurement | WebView2 already runs its engine in separate processes | Memory kept after closing was not measured |
| macOS | In-process WKWebView, to be confirmed by measurement | Web content already runs out of process; there is no supported way to embed another process's view | Memory kept after closing was not measured |

One `PreviewHost` interface hides the arrangement. A platform changes arrangement by measurement, not by redesign.

### 6. Extension user interface

- **Declarative contributions are rendered natively** by first-party code: commands, menus, key bindings and capability declarations (manifest format 3, [0033](./0033-capability-and-command-contracts.md)), and later declared views built from a fixed vocabulary (tree, list, table, form, status item, badge).
- **Custom extension UI is a web panel in an isolated preview host**, one process per extension at most, with the same channel and sandbox as a preview.
- **No in-process native extension UI**: no dynamic libraries, no plugin ABI, no contributed drawing code in the workbench process ([0042](./0042-ecosystem-language-crates.md) holds the same line for languages).
- Confirmations (trust, sharing, AI sends, agent approvals) are first-party modal dialogs that no contribution can draw into or over.
- This ADR does not choose an executable extension runtime. It only fixes where extension pixels may come from.

### 7. Remote development (WSL, SSH, development containers)

Not designed here; constrained here so that it stays possible:

- The **split is below documents**. The window, the workbench model, the editor view and the documents being edited stay on the user's machine. What can move to a remote agent later are the workspace services: file system, search, processes and terminals, version control, language servers, debuggers, toolchains.
- The workbench model and views reach those services through the core's interfaces and typed change events, never through local paths, local process handles or direct file reads of their own. This is a review rule for every migration package.
- The typed command and event contract of `sorite-session-host` is kept as an asset when the WebView bridge is retired: it is the most complete description of the workspace-facing surface and the natural starting point for a remote protocol.
- Preview content and extension panels are served through the core's scheme handler, so they follow the workspace wherever it is.

### 8. What is reused

| Existing | Fate |
|---|---|
| `ide-core` and every crate below it | Unchanged in role |
| `apps/desktop` (egui) | Becomes the native workbench; its editor widget is replaced by the editor view |
| Experiment crates `editor-view`, `core-bridge` (model and session) | Promoted into the product workspace with their tests |
| Pinned Wry, sandbox options, content policy | Reused in the preview host |
| WebView frontend's pure models (docking, tabs, commands, keys, problems, VCS, merge, diff) | Ported to the Rust workbench model with their test cases |
| WebView workbench and session host | Stay the default until the parity checkpoint; then an owner decision |
| Typing vectors, acceptance scenarios, benchmark and window-check scripts | Reused against the native application |

## Consequences

- New user-interface work moves to the native frontend once its shell exists; until then the rule of 0029 holds. Nothing is built twice by plan; see the sequencing in the specification.
- The project takes on text layout, input methods, accessibility and rendering as its own maintenance, with Parley (pre-1.0), egui (frequent breaking releases), AccessKit, winit and wgpu to track.
- The bridge, the generated wire contract in the page, the document replica and its consistency machinery are removed from the main path.
- Untrusted text is shaped in the unsandboxed main process. The view is fuzzed with hostile text and fonts are never loaded from a workspace.
- The WebView remains the product default until the owner switches it at the parity checkpoint, on evidence from physical hardware and real assistive technology.

## Alternatives considered

| Alternative | Why not now |
|---|---|
| Stay on the WebView workbench | A valid outcome of the investigation and the fallback of this plan at every checkpoint. Not chosen because the owner selected the native direction at Gate 2 |
| Slint as the toolkit | Open capability and licence questions; see above. Named alternative |
| Iced | No accessibility |
| A bare window with the project's own widgets | Best measured figures, but it is a general-purpose toolkit, which the owner excluded without explicit approval |
| Native shell with the existing CodeMirror editor in a WebView | Keeps the engine's fixed memory and the document replica, which are the costs this decision removes |
| In-process WebViews everywhere | Fails memory reclamation on Linux |

## Uncertainties carried by this decision

Each is a mandatory item in the specification's register, with the package that resolves it: behaviour on physical hardware and real GPUs; real input methods on three platforms; real screen readers on three platforms; whether a moving accessibility window is acceptable; software-rendering cost at high resolutions; preview embedding on Wayland and focus hand-over everywhere; in-process WebView memory on Windows and macOS; egui's long-term direction and release churn; Slint's licence and capabilities, should the alternative be needed.

## Validation

Acceptance of the migration is by the checkpoints and budgets in the [specification](../roadmap/native-frontend-migration.md). Hardware performance and accessibility verification are production acceptance criteria that no checkpoint may waive.
