# 0044: Native workbench and host-independent editor, with WebViews on demand

- Status: **Accepted in direction by the owner on 2026-12-10, with amendments** (all included below; listed under [Owner decisions](#owner-decisions-2026-12-10)). Implementation has not started and starts only on the owner's instruction. The owner approved the default switch on 2026-12-17: the native workbench is the default desktop frontend and the WebView workbench is the browser and cloud version ([amendment](#amendment-2026-12-17-native-default-checks-deferred)).
- Date: 2026-12-10
- Supersedes in part: [0029](./0029-frontend-roles-after-phase-2-5h.md), namely "no other rendering framework migration" and the WebView as the frontend for new user-interface work after the Phase 3 freeze. The WebView's role as production default in 0029 ended with the default switch on 2026-12-17. Amended 2026-12-15/16: both frontends are kept for good ([below](#amendment-2026-12-15-both-frontends-are-kept)). Will amend the page-side parts of [0040](./0040-docked-views-and-workspace-layout.md) when the native shell exists.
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

### 2. Toolkit: egui first, kept thin and replaceable

**egui (through eframe and winit, with AccessKit) is the initial workbench toolkit.** Slint is retained as a conditional alternative. The workbench model and the editor view stay independent of any toolkit, and the project does not build a general-purpose GUI framework.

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

**Conditional alternative: Slint**, should egui meet a stop condition. It cannot be chosen now: no way was found for a custom item to publish accessible text or receive pre-edit text, and its licence (GPL-3.0-only, or a royalty-free licence with an attribution duty and a ban on exposing Slint's interfaces, or a commercial licence) needs an owner and legal decision against the project's AGPL and relicensing plans. Iced is not a candidate until it has accessibility. GPUI stays a reference only.

### 3. Rendering

- **The editor view is the unit of rendering reuse.** It produces a scene (rectangles, glyphs from its own atlas, carets) and has two presenters, both built: a textured mesh given to the toolkit's GPU renderer, and a retained software surface with damage tracking in bands and the caret composed separately.
- **The retained software renderer and its damage tracking are a permanent part of the architecture**, not a fallback to be dropped: they are the reference presenter in tests, the path for machines without a usable GPU, and the means to present the editor independently of the toolkit's repaint if measurement calls for it.
- **The initial renderer is not fixed by this ADR.** Package NF-004 chooses it on evidence among the candidates: eframe with wgpu, eframe with glow, the editor's retained surface inside a GPU-rendered workbench, and a software path for the whole window (the operating system's software OpenGL or WARP, or a CPU backend for egui, of which a third-party crate exists at version 0.0.2). The choice is recorded with its measurements, stays behind one presenter interface, and can be revisited at any checkpoint without redesign.
- The renderer is selected before the first window, automatically with an override, as the WebView build does today.
- A retained scene graph for the whole workbench is not built. The workbench chrome is immediate-mode; retained rendering applies where the project owns the surface: the editor, the terminal (same view) and cached layouts.
- No GPU compute, shaders of our own or custom text rasteriser beyond the view's atlas.

### 4. Editor and core

- The core stays authoritative for text, revisions, undo, selections of record, persistence, trust and processes. The view owns layout, scrolling, carets in flight and nothing durable.
- The view's `Source` interface is synchronous and bounded (a line count, a line length, a byte range of one line). Documents therefore live in the same process as the view. See remote development below.
- Every edit is one core transaction applied by the core's own typing rules. The page-side replica, revision reconciliation and the document bridge of the WebView frontend have no successor.
- The experiment's limits are **not** accepted production gaps. Unicode shaping across piece borders, soft wrap, document-relative accessibility and typing rules with several carets are production correctness requirements, tracked item by item in the [specification](../roadmap/native-frontend-migration.md#correctness-requirements-carried-from-the-experiment).

### 5. WebViews on demand

A WebView exists only for content that needs a browser engine: Markdown and HTML preview, rendered documentation, and extension panels that bring their own page. No workbench chrome and no editor runs in a WebView.

**Four different things, kept apart:**

| Term | What it is | What it does and does not give |
|---|---|---|
| In-process WebView control | The embedding object (WebKitGTK widget, WebView2 control, WKWebView) lives in the Sorite process | Simple embedding. The engine's embedding-side code runs with Sorite's privileges and memory. Not a security boundary |
| Browser subprocesses | The engine's own content, network and GPU processes | The engine's architecture on every platform. Crash containment for page content. A boundary only if a sandbox is enforced on them |
| Independently isolated preview host | A separate Sorite process that owns the WebView control and can be ended | Full memory reclamation, and a process boundary between the engine's embedding side and the core. Not a sandbox by itself: the host runs as the user |
| Enforceable security sandbox | Restrictions the operating system enforces on the process that runs page content (bubblewrap and seccomp for WebKitGTK through the pinned Wry patch; the Chromium sandbox of WebView2; the WebContent sandbox of WKWebView) | The only one of the four that limits what compromised page content can do to the machine. Verified at start; content is not loaded if it is missing |

**Rules:**

1. Page content always runs in a browser subprocess under an enforceable sandbox, verified before content loads. If the sandbox cannot be established, the view is refused with an explanation, as the WebView build does today.
2. No WebView has core access beyond a typed, versioned, bounded channel (content in; scroll position, link activation and size out), with a strict content policy and a navigation handler that refuses everything but the served content. Resources come from a scheme handler that asks the core, read-only, inside the document's folder and subject to workspace trust.
3. **Untrusted extension content keeps an enforceable security boundary on every platform**: rule 1 and rule 2, plus an isolated preview host, plus its own data store and no shared page with the workbench, with first-party previews, or with another extension. Containment is never weakened to suit a platform's embedding limits: where an isolated host cannot be embedded, it is shown in a separate window, and where the boundary cannot be established at all, the feature is unavailable on that platform. This is one security model with the platform's ([platform security model](../architecture/platform/security-model.md#custom-content-and-preview-surfaces)), not a second one.
4. First-party content rendered from workspace files (Markdown with scripts disabled) may use an in-process control on a platform where measurement shows the memory is returned; otherwise it uses an isolated host.
5. **Lifecycle:** created when first shown, ended when closed or hidden for a set time, never kept warm. A crashed or hung host is ended and the view offers a reload.

**Per platform:**

| Platform | First-party preview | Extension panel | Open |
|---|---|---|---|
| Linux, X11 | Isolated host, window embedded by reparenting | Isolated host, sandboxed content process | Focus and input hand-over |
| Linux, Wayland | Isolated host. Integrated where a supported embedding route exists; **a separate preview window beside the workbench is the accepted fallback** | The same | Which embedding route is practical |
| Windows | In-process WebView2 control if measurement confirms reclamation, else isolated host with a child window | Isolated host with a child window; Chromium sandbox on the content process | Reclamation not measured |
| macOS | In-process WKWebView (content already out of process and sandboxed) | No supported way exists to embed another process's view, and containment is not weakened to work around that: extension panels run in an isolated host shown in its own window beside the workbench. If that cannot be made to hold the boundary, extension panels are unavailable on macOS until it can | Window placement and focus hand-over |

One `PreviewHost` interface hides the arrangement. A platform changes arrangement by measurement and review, not by redesign.

### 6. Extension user interface

- **Declarative contributions are rendered natively** by first-party code: commands, menus, key bindings and capability declarations (manifest format 3, [0033](./0033-capability-and-command-contracts.md)), and later declared views built from a fixed vocabulary (tree, list, table, form, status item, badge).
- **Custom extension UI is a web panel in an isolated preview host**, one process per extension at most, with the same channel and sandbox as a preview.
- **No in-process native extension UI**: no dynamic libraries, no plugin ABI, no contributed drawing code in the workbench process ([0042](./0042-ecosystem-language-crates.md) holds the same line for languages).
- Confirmations (trust, sharing, AI sends, agent approvals) are first-party modal dialogs that no contribution can draw into or over.
- This ADR does not choose an executable extension runtime. It only fixes where extension pixels may come from.

### 7. Remote development (WSL, SSH, development containers)

Remote development is not built by this migration. The native frontend is built so that it can be added without reworking the frontend. These are requirements on every migration package, checked by tests against a synthetic slow and disconnecting workspace (the approach the version-control architecture uses for its synthetic provider):

| Concern | Requirement |
|---|---|
| Where the split is | Below documents. The window, workbench model, editor view and the documents being edited are on the user's machine. File system, search, processes and terminals, version control, language servers, debuggers and toolchains are workspace services that may run elsewhere |
| Paths | The frontend never handles a bare local path for workspace content. A resource is an environment plus a path in that environment's own form (separator, case rules, drive or mount); display, comparison and joining go through the core. Local-only assumptions (`std::fs`, `canonicalize`, path separators) are not allowed in the workbench model or views |
| Document identity | A document is identified by its resource identity and a session-stable id, never by a local file path, so two environments can hold the same path |
| Revisions | Every exchange with a workspace service about a document names the revision it was computed for; results for an older revision are dropped or rebased by the core, as language results are today |
| Unsaved changes | Local unsaved editing state is immediately responsive and authoritative for the user's pending edits. Remote persistence, semantic synchronisation, conflict resolution and wider document authority are not decided here: they belong to P4-039 and [ADR 0057](./0057-execution-targets-and-remote-boundaries.md). Saving is an asynchronous request that can fail or be delayed; the buffer stays dirty until the service confirms the revision written. Recovery data for unsaved changes is kept locally |
| Asynchronous services | Every workspace service call from the frontend is asynchronous with cancellation, a visible pending state and a timeout. **The editor never waits synchronously on a workspace operation**: typing, scrolling, selection and undo use only local state |
| Reconnection | A service can become unavailable and return. Views show a disconnected state, keep their last data marked stale, and resynchronise by revision on return. Unsaved documents survive a lost connection |
| Events | Views learn of workspace changes through typed events from the core, not by polling or by watching files themselves |
| Contract | The command and event types of `sorite-session-host` are kept (the WebView bridge is no longer retired: see the 2026-12-15 amendment); they are the most complete description of the workspace-facing surface and the starting point for a remote protocol |
| Previews and extension panels | Served through the core's scheme handler, so they follow the workspace wherever it is |

Where the service boundary sits exactly, and which transport carries it, is decided by Phase 4 package P4-039 and the platform foundations plan (Phase 3A), within these constraints. The shared types for this boundary (execution targets, resource and document identities, disconnection and resynchronisation) are defined once, in the platform contracts; the native frontend consumes them and defines none of its own.

### 8. What is reused

| Existing | Fate |
|---|---|
| `ide-core` and every crate below it | Unchanged in role |
| `apps/desktop` (egui) | Becomes the native workbench; its editor widget is replaced by the editor view |
| Experiment crates `editor-view`, `core-bridge` (model and session) | Promoted into the product workspace with their tests |
| Pinned Wry, sandbox options, content policy | Reused in the preview host |
| WebView frontend's pure models (docking, tabs, commands, keys, problems, VCS, merge, diff) | Ported to the Rust workbench model with their test cases |
| WebView workbench and session host | Stay the production default, buildable, tested and available until the owner explicitly approves the native default switch; after it they stay maintained, buildable, tested and available (owner, 2026-12-15) |
| Typing vectors, acceptance scenarios, benchmark and window-check scripts | Reused against the native application |

## Consequences

- The WebView feature set is frozen for parity at the Phase 3 checkpoint after 013E. User-interface work after that point is built once, natively. Nothing is built twice by plan; see the sequencing in the specification.
- Phase 2.5 package 014 (integration hand-over, egui retirement) is closed as superseded. Phase 5 targets the native frontend, after parity.
- The project takes on text layout, input methods, accessibility and rendering as its own maintenance, with Parley (pre-1.0), egui (frequent breaking releases), AccessKit, winit and wgpu to track.
- The bridge, the generated wire contract in the page, the document replica and its consistency machinery are not on the native workbench's path. They stay in the WebView workbench, which is kept.
- Untrusted text is shaped in the unsandboxed main process. The view is fuzzed with hostile text and fonts are never loaded from a workspace.
- The WebView remains the product default until the owner switches it. Verification on physical hardware, with real screen readers and with real input methods is mandatory before that switch. It does not block intermediate checkpoints: where hardware or testers are not available, the verification is recorded as pending and development continues.

## Alternatives considered

| Alternative | Why not now |
|---|---|
| Stay on the WebView workbench | A valid outcome of the investigation and the fallback of this plan at every checkpoint. Not chosen because the owner selected the native direction at Gate 2 |
| Slint as the toolkit | Open capability and licence questions; see above. Named alternative |
| Iced | No accessibility |
| A bare window with the project's own widgets | Best measured figures, but it is a general-purpose toolkit, which the owner excluded without explicit approval |
| Native shell with the existing CodeMirror editor in a WebView | Keeps the engine's fixed memory and the document replica, which are the costs this decision removes |
| In-process WebViews everywhere | Fails memory reclamation on Linux |

## Owner decisions, 2026-12-10

| Decision | Where it is applied |
|---|---|
| Direction approved: native workbench, host-independent editor, WebViews on demand | This ADR |
| egui is the initial toolkit; Slint a conditional alternative; toolkit-independent model and view kept; no general-purpose GUI framework | Section 2 |
| The initial renderer is chosen by NF-004 on evidence; wgpu is not an irreversible choice; the retained software renderer and damage tracking are preserved | Section 3 |
| In-process controls, browser subprocesses, isolated hosts and sandboxes are distinguished; untrusted extension content keeps a security boundary on every platform | Section 5 |
| A separate preview window on Wayland is an acceptable fallback; integrated previews preferred | Section 5 |
| Remote readiness covers environment-aware paths, document identities, revision synchronisation, unsaved changes, asynchronous services and reconnection; the editor never waits on remote operations | Section 7 |
| Unicode shaping, soft wrap, document-relative accessibility and multi-caret correctness are tracked production requirements | Section 4, specification |
| Phase 3 freezes for parity after 013E; foundation packages may run alongside Phase 3; shared crate changes are coordinated with the foundational architecture review | Specification |
| Hardware unavailability does not block intermediate checkpoints; hardware, accessibility and input-method verification are mandatory before the production default switch | Consequences, specification |
| Performance budgets distinguish frontend overhead, core document costs, language services and the whole workspace, with display conditions recorded | Specification |
| Feature parity, existing test coverage, workspace trust and security requirements are preserved | Specification |
| Phase 2.5 package 014 is closed as superseded | Queue record |
| Phase 5 targets the native frontend after parity | Specification |
| The WebView application stays buildable and available until the owner approves the native default switch | Status, section 8 |
| No further stand-alone feasibility investigation unless a concrete blocker emerges | Specification |

## Uncertainties carried by this decision

Each is a mandatory item in the specification's register, with the package that resolves it: behaviour on physical hardware and real GPUs; real input methods on three platforms; real screen readers on three platforms; whether a moving accessibility window is acceptable; software-rendering cost at high resolutions; preview embedding on Wayland and focus hand-over everywhere; in-process WebView memory on Windows and macOS; whether an isolated host in its own window is workable for extension panels on macOS; egui's long-term direction and release churn; Slint's licence and capabilities, should the alternative be needed.

## Validation

Acceptance of the migration is by the checkpoints and budgets in the [specification](../roadmap/native-frontend-migration.md). Hardware performance and accessibility verification are production acceptance criteria that no checkpoint may waive.

## Owner decision at the 013E checkpoint (2026-12-10)

The owner approved the native frontend migration (NF packages) as a coordinated parallel track beside Phase 3A Stage B, respecting the ownership boundaries in ADR 0054 and the platform plan: shared core crates stay owned by the Phase 3 queue, and the migration consumes their contracts.

## Amendment 2026-12-15: both frontends are kept

Owner decision at checkpoint C (NF-026), reconciled with this record on 2026-12-16 (NF-027 checkpoint review). The native workbench is intended to become the preferred local desktop frontend, subject to production verification (NF-027) and the owner's separate approval of the default switch. The WebView workbench is **not** retired: it stays maintained, buildable, tested and available, with development artifacts, and may become the base for future browser and cloud work (separate future plan). Both use the shared core and service contracts; neither duplicates business logic. Where this record speaks of retiring the WebView bridge or of the WebView's fate as open, this amendment replaces it. ADRs 0027 and 0028 stay in force for the WebView workbench and the preview host.

## Amendment 2026-12-17: native default, checks deferred {#amendment-2026-12-17-native-default-checks-deferred}

The owner (2026-12-17):

> Remove any mandatory owner or hardware check until end of phase 5.
>
> Make native default, and webview as browser / cloud version

- The default switch of NF-027 is made: the native workbench is the default desktop frontend ([ADR 0029 amendment](./0029-frontend-roles-after-phase-2-5h.md#amendment-2026-12-17-native-default)).
- The WebView workbench becomes the browser and cloud version. It stays maintained, buildable and tested (amendment 2026-12-15 still holds).
- Physical hardware, real screen readers and real input methods are no longer a precondition of the switch or of any checkpoint before the end of Phase 5. They are run in FINAL-000, before final acceptance, and are never cleared by VM or CI evidence. Pending rows PV-1 to PV-15 stay open in the [ledger](../roadmap/native-frontend-validation.md#pending-verification).

The owner's standing decision the same day (Rowan, 2026-12-17 08:56Z, recorded in full in [ADR 0098](./0098-verification-policy-and-frontend-roles.md)):

- **Native workbench:** Sorite's default desktop IDE and the primary local workbench.
- **WebView workbench:** the architectural foundation for the future browser-based and cloud-hosted IDE. That IDE will reuse the WebView frontend's components, adapted to a browser-compatible transport and remote workspace services. The existing WebView desktop host is **not** assumed to be cloud-ready, and authentication, workspace isolation, permissions and security boundaries are designed for it, not inherited.
- **Both frontends:** both stay maintained, buildable and tested over the same authoritative core and versioned contracts. Neither duplicates business logic or language intelligence.
- **Deferred checks:** owner-run, manual hardware and physical-machine checks are deferred, not waived. They gate no intermediate phase and are collected in the final Phase 5 production qualification checkpoint (FINAL-000). Automated correctness, security, integration and CI verification stay mandatory.
- **No release:** no public release is authorised.
