---
title: Native frontend migration specification
---

# Native frontend migration specification

Status: **approved with amendments by the owner on 2026-12-10**, together with [ADR 0044](../adr/0044-native-workbench-and-editor.md). The amendments are included below and listed under [Owner decisions](#owner-decisions-2026-12-10). The implementation queue is in `next-impl/native-frontend/`. **Checkpoint A (NF-010) was approved by the owner on 2026-12-11** ([decisions](./native-frontend-validation.md#owner-decision-2026-12-11)). **NF-011 to NF-017 are done, and checkpoint B (NF-018) was approved by the owner on 2026-12-11** ([checkpoint B](./native-frontend-validation.md#nf-018-checkpoint-b-daily-editing)). **NF-019 to NF-025 are done, and checkpoint C (NF-026, parity) was presented to the owner on 2026-12-15** ([checkpoint C](./native-frontend-validation.md#nf-026-checkpoint-c)). The WebView workbench remains the production default.

This page says how the product would move from the WebView workbench to a native workbench and editor with WebViews on demand: what must exist at the end, in which order it is built, how it is checked, and how the rest of the roadmap changes. The architecture itself is in the ADR and is not repeated here.

## Owner decisions, 2026-12-10

At Gate 2 the owner decided that the [feasibility evidence](./frontend-feasibility-stage-c.md) is sufficient for architectural selection and migration planning, and deferred physical-hardware benchmarking (Stage A) into implementation and hardening. On review of this specification the owner approved it with these amendments:

| Decision | Applied in |
|---|---|
| egui is the initial workbench toolkit; Slint stays a conditional alternative | ADR 0044 section 2; stop conditions |
| The workbench and editor stay toolkit-independent; no general-purpose GUI framework | Rules 2 and 3 |
| Phase 3 freezes for parity after 013E; foundation work may run alongside Phase 3; shared crate changes are coordinated with the foundational architecture review | Ownership and sequencing |
| Missing hardware does not block intermediate checkpoints: verification is recorded as pending and development continues. Hardware, accessibility and input-method verification are mandatory before the production default switch | Checkpoints; pending verification |
| NF-004 chooses the initial renderer on evidence; wgpu is not an irreversible choice; the retained software renderer and damage tracking are preserved | NF-004; ADR 0044 section 3 |
| In-process WebView controls, browser subprocesses, isolated preview hosts and enforceable sandboxes are distinguished; untrusted extension content keeps a security boundary on every platform | ADR 0044 section 5; Security |
| A separate preview window on Wayland is an acceptable fallback; integrated previews preferred | NF-021 |
| Remote readiness includes environment-aware paths, document identities, revision synchronisation, unsaved changes, asynchronous services and reconnection; the editor never waits on remote operations | ADR 0044 section 7; NF-008 |
| Unicode shaping, soft wrap, document-relative accessibility and multi-caret correctness are tracked; experimental limits are not accepted production gaps | Correctness requirements |
| Budgets distinguish frontend overhead, core document costs, language services and whole-workspace consumption, and record display and workload conditions | Performance budgets |
| Feature parity, existing test coverage, workspace trust and security requirements are preserved | Feature parity; Testing; Security |
| Phase 2.5 package 014 is closed as superseded | Reconciliation |
| Phase 5 targets the native frontend after parity | Reconciliation |
| The WebView application stays buildable and available until the owner approves the native default switch | Rule 4; NF-027 |
| No further stand-alone feasibility investigation unless a concrete blocker emerges | Stop conditions |

## Rules for the whole migration

1. The shared core and the authoritative document are kept. No package moves durable state into the frontend.
2. Reuse before writing: the egui application, the experiment's view and model crates, the WebView frontend's pure models and tests, the pinned Wry and its sandbox settings.
3. No general-purpose toolkit. A package may add a widget the workbench needs; it may not add layout engines, styling systems or widget sets for their own sake. Anything that looks like one stops and goes to the owner.
4. The WebView workbench stays the production default, buildable, tested and available until the owner explicitly approves the native default switch, and maintained, buildable, tested and available after it ([2026-12-15 amendment](#amendment-2026-12-15-both-frontends-are-kept)). The 013E parity freeze meant new views are built natively, not that the WebView is frozen towards removal; features reach it through the core.
5. Nothing is claimed without evidence. Virtual-machine figures are labelled as such and never stand in for hardware.
6. Views reach workspace services only through the core's interfaces and events, so that a remote workspace stays possible (ADR 0044, section 7).
7. Checkpoints stop for the owner. The fallback at every checkpoint is to stay on the WebView workbench.
8. A checkpoint is not held up by hardware or testers that are not available. What could not be verified is entered in the pending verification table with what is needed to do it, and development continues. Only the production default switch requires every entry to be cleared.
9. A limit of the experiment is a requirement to meet, not a gap to inherit. A production gap exists only where the owner has accepted it in the ledger.
10. Existing tests keep their coverage: a test of the WebView frontend is ported, or replaced by one that checks the same behaviour natively, or its removal is justified in the ledger because the thing it tested no longer exists.

## Target structure

```mermaid
flowchart TB
  app[apps/desktop: native application, egui views, windowing]
  wb[ide-workbench: toolkit-free model of views, docks, tabs, commands, menus, focus]
  ev[ide-editor-view: layout, scene, input, accessibility window, retained surface]
  core[ide-core and the crates below it]
  ph[preview-host: separate process, Wry, sandbox]
  app --> wb --> core
  app --> ev --> core
  app -. typed channel .-> ph
```

| Piece | Comes from | Notes |
|---|---|---|
| `ide-editor-view` | `experiments/native-frontend/editor-view` | Depends on no toolkit and not on `ide-core`; reads through `Source` |
| `ide-workbench` | `experiments/native-frontend/core-bridge` (session, workbench, tree models) and the WebView frontend's pure models | Depends on `ide-core`; no toolkit |
| Native application | `apps/desktop` | Its editor widget is replaced by the editor view; views are added per package |
| Preview host | `experiments/native-frontend/webview-lab` and `apps/desktop-web/vendor/wry` | Own binary; never loaded into the main process on Linux |

Crate names are proposals; the first package fixes them.

## Feature parity

Parity means: every capability the WebView workbench has at the freeze point (below) is present in the native application, or is listed as an accepted gap by the owner. The checklist is by area, with the existing implementation that defines the behaviour.

| Area | Defined today by | Reuse |
|---|---|---|
| Shell: rails, three docks, move, reorder, hide, reset, distraction-free, layout per workspace | `dock.ts`, ADR 0040, `WorkbenchLayout` | Model ported; storage unchanged |
| Tabs: pin, drag, reopen closed, splits | `tabsModel.ts`, `split.ts` | Model ported; splits are two views over one document |
| Commands, palette, key bindings, menus, context menus | `commandModel.ts`, `keys.ts`, ADR 0033 | One command path kept; menus native on macOS |
| Quick open, symbols, find in files, replace | `QuickOpen.tsx`, `SearchView.tsx`, core search | Core unchanged |
| Explorer, multi-root, file operations with undo, local history | `Explorer.tsx`, `HistoryPanel.tsx` | Core unchanged |
| Editing: typing rules, multi-caret, find and replace, folding, guides, rainbow brackets, sticky scroll, snippets, templates | `src/editor/*`, typing vectors | 924 typing vectors already pass through the view |
| Language features: diagnostics, completion, hover, signature help, inlay hints, semantic tokens, code lenses, outline, breadcrumbs, navigation, hierarchies, code actions, reviewed edits, formatting | `semantics.ts`, `Outline.tsx`, `Review.tsx`, `Locations.tsx` | Core `semantics` unchanged |
| Supporting files: schemas, structured outline, Markdown links and preview | `MarkdownPreview.tsx`, core `supporting` | Preview moves to the preview host |
| Problems, inspections | `Problems.tsx`, `problemsModel.ts` | Model ported |
| Tasks, task editor, terminal | `TasksPanel.tsx`, `TaskEditor.tsx`, `TerminalPanel.tsx` | Terminal drawn by the editor view; needs colours in the core's snapshot |
| Debugger and prediction | `DebugPanel.tsx`, `debugView.ts` | egui `debug_ui.rs` and `prediction_ui.rs` exist |
| Version control: status, gutter, diff, staging, operations, history, annotations, merge, submodules, worktrees | `vcs*.ts`, `DiffView.tsx`, `MergePane.tsx`, `VcsHistory.tsx`, `VcsOperations.tsx` | Models ported; core unchanged |
| AI: chat, preview, inline suggestions, agent runs and approvals | `AiPanel.tsx`, `AiPreview.tsx`, `inline.ts` | egui `ai_ui.rs` and `agent_ui.rs` exist |
| Extensions list and contributions | `Extensions.tsx` | Declarative rendering |
| Appearance: themes, tokens, decorations | `theme.ts`, `decorations.ts`, core appearance | Tokens become data for the native views |
| Dialogs, trust, external changes, recovery | Tauri host dialogs, core | First-party dialogs; rules unchanged |
| Toolchains: discovery, requirements, managed installations, development-environment settings (Phase 3 013A to 013E) | The views that exist at the 013E freeze | Core `ide-toolchains` unchanged |
| Diagnostics for developers: self-test, compatibility report, performance workloads | `src/perf/*`, scripts | Workloads re-pointed at the native binary |

**Freeze point.** The WebView feature set is frozen for parity at the Phase 3 checkpoint after package 013E (approved). NF-001 turns this table into a line-by-line parity list in the ledger, checked against the WebView workbench's commands, views and tests at the freeze commit; it is re-checked at 013E if NF-001 ran earlier. User-interface work that Phase 3 adds after that point is built once, natively.

Parity includes behaviour that is easy to miss: every trust and consent prompt, every keyboard shortcut, every context-menu entry, unattended-mode behaviour, and error and empty states.

Not carried over, because the thing they serve is gone: the document replica and its reconciliation, the bridge command contract in the page, bridge fuzzing, editor view parking (the native view is cheap to keep), the WebView renderer policy for the main window.

## Correctness requirements carried from the experiment

Each limit recorded in the feasibility ledgers is a production requirement with a package that owns it. None is accepted as a gap by default.

| Area | Limit in the experiment | Production requirement | Package |
|---|---|---|---|
| Unicode shaping | A joined run longer than the border window (256 bytes) is cut at a cluster boundary and two letters get the wrong form | Pieces are shaped with context on both sides so that no border changes a glyph, for any run length | NF-002 |
| Unicode shaping | Explicit direction controls (embeddings, overrides, isolates) are not carried across a piece border | Direction state at a border is computed and applied to the next piece | NF-002 |
| Unicode shaping | Line direction is taken from the first 1,024 bytes | Direction follows the Unicode rule for the whole line with a bounded, cached scan | NF-002 |
| Unicode shaping | Workbench labels use the toolkit's own text engine | Any label that can hold user text is shaped by the same layout as the editor, with font fallback and emoji | NF-011 |
| Soft wrap | Each piece of a long line starts a new row, leaving short rows at borders | Wrapping is continuous across piece borders; row count is stable while scrolling | NF-002 |
| Soft wrap | Wrapped-row estimates for lines never laid out | Scroll position and scroll bar stay stable as estimates are replaced; no visible jumps while typing | NF-002 |
| Accessibility | The tree holds a window of lines; offsets are relative to the window and change when it moves | Positions exposed to assistive technology are document-relative and stable, whole text for files under a limit, and a platform text provider where a moving window proves unacceptable | NF-005 |
| Accessibility | Lines off screen have no character rectangles | Rectangles are supplied on request for any line in the tree | NF-005 |
| Accessibility | A long line exposes its first 4,096 bytes | A long line is exposed completely, in bounded pieces | NF-005 |
| Accessibility | Selection requests on a line with inlay hints are shifted by the hint's characters | Positions map between display text and document text exactly | NF-005 |
| Multi-caret | With several carets the core applies plain replacements; typing rules (auto-indent, bracket pairs, comment continuation) apply to one selection only | The core applies its typing rules to every selection in one transaction, with the WebView's behaviour as the reference where it differs | NF-013, core change coordinated |
| Multi-caret | Caret affinity is carried per caret in the view only | Affinity survives undo, redo and external edits | NF-013 |
| Input | Input methods were tested with injected events only | Verified with real input methods on each platform | NF-006, pending verification |
| Terminal | No colours or attributes | Full colours and attributes from the core's snapshot | NF-016, core change coordinated |
| Comparison view | Unified, read-only | Side by side with aligned scrolling, staging and editing as the WebView has | NF-019 |
| Popups | Drawn inside the window | A popup may leave the window where the platform allows | NF-011 |

## Ownership and sequencing

Three lines of work touch the same code: this migration (NF), the Phase 3 queue, and the foundational architecture review (`docs/audits/platform/`, whose recommendations await the owner).

| Code | Owner | Rule for the others |
|---|---|---|
| `ide-core` and the crates below it (documents, events, contracts, services, layout state) | Phase 3 queue, within the architecture decided by the foundational review | NF packages do not change shared crates on their own. A needed change is written as a request in the NF ledger, agreed with the Phase 3 owner, and lands as a Phase 3 corrective commit or inside the NF package by agreement. Changes to contracts follow the review's decisions once the owner has made them |
| Events from the core to views (review recommendation R-02), registration of contribution points (R-01), the home of shared contract types (R-05), command handlers (R-07), view and status contributions in the core (R-09) | Foundational review for the decision, Phase 3 queue for the implementation | NF-007 consumes them. If a decision is still open when NF-007 starts, NF-007 uses an adapter inside `ide-workbench` and records the debt; it does not pre-empt the decision |
| `ide-editor-view`, `ide-workbench`, `apps/desktop`, the preview host | NF queue | Phase 3 packages do not add views here before checkpoint B; after it they add their views here and nowhere else |
| `apps/desktop-web` and the session host | Phase 3 queue until 013E; afterwards maintenance (fixes, core-contract adoption) agreed with the Phase 3 owner | NF packages read them as the reference for behaviour and port their tests. NF-028 keeps them maintained permanently; NF packages change them only for that maintenance |
| CI configuration, test tiers, test selection | Shared | Changes are additive and announced in both ledgers |
| ADR numbers | Next free number at the time of writing | No pre-assignment |

Sequencing against Phase 3:

```mermaid
flowchart LR
  P3a[Phase 3: 013A to 013E] --> F{013E: parity freeze}
  F --> P3b[Phase 3: 014 to 017, core first]
  P3b --> P3c[Phase 3: 018 onwards, views native]
  NFa[NF-001 to 010 foundation] --> NFb[NF-011 to 018 shell and editing] --> NFc[NF-019 to 026 remaining views] --> NFd[NF-027 to 029 switch]
  F -.-> NFb
  NFb -.-> P3c
```

- The foundation packages may run alongside Phase 3 before 013E. They add crates and change `apps/desktop`; they do not change shared crates without the rule above.
- The parity list is fixed at 013E. Anything the WebView workbench gains before that point is in scope for parity; nothing it lacks at that point is.
- Phase 3 packages 014 to 017 continue; their user-interface parts wait for the native shell (NF-011) or are built natively by the Phase 3 package once it exists.
- Phase 3 packages from 018 on build their views natively and only after checkpoint B (NF-018). Their core, contracts and tests may proceed earlier.
- When both queues are active, each commit belongs to one queue and names it; a package never spans both.

## Packages and sequence

Identifiers are `NF-nnn`, sequential, in `next-impl/native-frontend/`. The queue follows the existing conventions: lowest remaining numbered file, smallest working slice, tests, canonical documentation, evidence in the ledger (`native-frontend-validation.md`, created by NF-001), task file deleted in the same commit, commits named `nf(NNN): ...`.

```mermaid
flowchart LR
  A[Foundation NF-001 to 009] --> CA{NF-010 checkpoint A}
  CA --> B[Shell and editing NF-011 to 017] --> CB{NF-018 checkpoint B}
  CB --> C[Remaining views NF-019 to 025] --> CC{NF-026 checkpoint C: parity}
  CC --> D[NF-027 verification and switch] --> E[NF-028, NF-029] --> CD{Checkpoint D}
```

| Package | Title | Depends on |
|---|---|---|
| NF-001 | Promote the view and model crates; queue, ledger and CI | ADR 0044 |
| NF-002 | Editor view text correctness: shaping with context, direction, soft wrap, fuzzing | 001 |
| NF-003 | The native application uses the editor view | 001 |
| NF-004 | Rendering: presenter interface, renderer evaluation and choice, retained surface, caret | 003 |
| NF-005 | Accessibility foundation and document-relative text | 003 |
| NF-006 | Input: input methods, key maps, clipboard, drag and drop | 003 |
| NF-007 | Workbench model: views, docks, tabs, commands, menus, focus, core events | 001 |
| NF-008 | Workspace service boundary and remote readiness | 007 |
| NF-009 | Test and measurement harness; budget instrumentation | 003, 004 |
| NF-010 | **Checkpoint A:** foundation review | 001 to 009 |
| NF-011 | Shell: rails, docks, tabs, splits, status bar, palette, quick open, menus | 007, 010 |
| NF-012 | Explorer, multi-root, file operations, local history | 011 |
| NF-013 | Editor features and multi-caret correctness | 002, 010 |
| NF-014 | Language features in the editor | 013 |
| NF-015 | Search, problems, inspections, workspace symbols | 011 |
| NF-016 | Terminal and tasks | 011 |
| NF-017 | Debugger and prediction | 013 |
| NF-018 | **Checkpoint B:** daily editing | 011 to 017 |
| NF-019 | Version control views | 013, 018 |
| NF-020 | AI panel, preview, inline suggestions, agent approvals | 018 |
| NF-021 | Preview host and Markdown preview | 018 |
| NF-022 | Extensions view, declarative contributions, web panels | 021 |
| NF-023 | Appearance, settings, supporting files, development-environment settings | 018 |
| NF-024 | Dialogs, trust, external changes, recovery | 018 |
| NF-025 | Security review of the native application | 021, 022, 024 |
| NF-026 | **Checkpoint C:** parity | 019 to 025 |
| NF-027 | Production verification and default switch (owner approval required) | 026 |
| NF-028 | Two maintained frontends; workspace contract kept | 027 |
| NF-029 | Hardening and final acceptance (**checkpoint D**) | 028 |

### Checkpoints

Every checkpoint records the items of the queue's checkpoint protocol: review, CI on three systems, security and correctness assessment, measurements with their conditions, experimental builds, limitations, and the owner decisions needed.

| Checkpoint | Decides | Hardware and people |
|---|---|---|
| A (NF-010) | Renderer choice confirmed or revised; caret blink default; whether the foundation is sound enough to build views on | First opportunity for physical-hardware measurements and the screen-reader and input-method protocols. **If unavailable: recorded as pending, work continues** |
| B (NF-018) | Whether the native application is usable for daily editing; start of native views for Phase 3 packages | As A |
| C (NF-026) | Whether parity is complete | As A. Parity can be declared with verification pending |
| Switch (NF-027) | Whether the native application becomes the production default | **Mandatory:** every pending verification cleared on every supported platform; explicit owner approval |
| D (NF-029) | End of the migration | |

### Pending verification

Kept in the ledger from NF-001 on. One row per thing that could not be verified where it should have been:

| Field | Content |
|---|---|
| What | The claim or behaviour to verify |
| Why pending | Missing hardware, platform, assistive technology or tester |
| Evidence so far | Automated or virtual-machine evidence, labelled as such |
| Needed | The machine, software and steps (a link to the manual protocol) |
| Blocks | Always the default switch (NF-027); anything else only if the owner says so |

### Size

An **estimate**, unchanged from the Stage C ledger: two to three and a half times the effort of the WebView migration and its hardening, with platform integration the least certain part. Reuse of the egui application lowers the foundation and some views (debugger, AI, tasks, explorer); it does not lower platform integration or testing.

## Testing

| Layer | What | Where it runs |
|---|---|---|
| Model | Workbench model and view logic without a window | Fast tier, every push |
| Editor view | Typing vectors, property tests against the core, layout tests for long lines and bidirectional text, retained-surface tests | Fast tier |
| UI without a display | Views driven through the toolkit's test harness, including injected input-method events and the accessibility tree | Fast or integration tier |
| Scene snapshots | Scenes and rendered pictures compared with a tolerance, in both themes | Integration tier |
| Real window | Scripted window checks on Linux, Windows and macOS, as today | Deep tier |
| Platform accessibility tree | AT-SPI, UI Automation and macOS accessibility read by a script | Deep tier |
| Fuzzing | Hostile text into the view; the preview channel | Extended tier |
| Acceptance scenarios | The existing per-language scenarios with real toolchains | Extended tier |
| Remote readiness | Views and model against a synthetic workspace that is slow, fails and disconnects | Integration tier |
| Manual protocols | Screen readers (NVDA, Narrator, VoiceOver, Orca), input methods (Japanese, Chinese, Korean; dead keys; emoji picker), HiDPI and mixed-DPI monitors | Whenever hardware and testers are available, from checkpoint A; mandatory before the switch |

No test is weakened to pass, and no benchmark figure gates CI. Tests ported from the WebView frontend keep their cases; a case that no longer applies is removed with a stated reason.

## Security

The assessment is in the [Stage C ledger](./frontend-feasibility-stage-c.md#c5-security-assessment-of-the-hybrid). Requirements for the migration:

- Workspace trust, sharing rules and approvals stay in the core; the native application adds no path around them.
- Confirmations are first-party modal dialogs: worded by the code that asks, Cancel by default, one at a time, refused in unattended runs, never drawable by a contribution or a preview.
- WebViews follow the five rules of ADR 0044 section 5, which keep apart in-process controls, browser subprocesses, isolated preview hosts and enforceable sandboxes. Page content runs only in a sandboxed browser subprocess, verified before loading; there is no core access beyond the typed channel, which has size and rate limits and ends the host on violation.
- Untrusted extension content has a security boundary on every platform: sandboxed content process, typed channel only, own data store, never a page shared with the workbench or another extension, and an isolated host wherever the platform can embed one. The macOS arrangement is decided with a security review in NF-021, NF-022 and NF-025.
- Workspace trust and per-root permissions are enforced by the core exactly as today; the parity list includes every place the WebView workbench asks for trust or consent.
- Untrusted text is shaped in the main process: the view is fuzzed, fonts are never loaded from a workspace, and the `unsafe` in the text stack is reviewed in NF-025.
- Native dependencies are tracked by `cargo deny` and advisories; the project owns their updates.
- No in-process extension code or extension drawing.

## Accessibility

Mandatory before the production default switch, on every supported platform, and checked at each checkpoint as far as hardware and testers allow:

- Every workbench control is reachable by keyboard and present in the platform accessibility tree with a role and a name.
- Editor text can be read, navigated and selected by a screen reader through the whole document, with the caret and selection reported at document-relative positions.
- Focus is visible and its order is predictable; a menu or dialog traps focus until closed.
- Contrast and non-colour cues meet the existing rules for both themes.
- If a moving text window proves unacceptable to a screen reader on a platform, that platform gets a text provider backed by the document (ADR 0044; Stage C9, option 3) before the default switches there.

## Cross-platform

Linux (X11 and Wayland), Windows and macOS are equal targets from NF-001: every package builds and tests on all three in CI. Platform-specific code is limited to windowing glue, the preview host arrangement, native menus and dialogs, and is listed per package.

## Performance budgets and regression criteria

Budgets apply on physical hardware. Each figure belongs to one of four scopes so that a miss can be attributed, and so that frontend figures are not blamed for the core's work or the reverse.

| Scope | What it contains | How it is isolated |
|---|---|---|
| Frontend overhead | Window, toolkit, renderer, workbench model, editor view, glyph atlas and layout caches | The application with an empty document and no workspace, and by subtraction between configurations that differ in one thing |
| Core document cost | Text, syntax tree, highlighting, undo history for the documents open | Difference between an empty document and the workload's documents, with language services off |
| Language services | Language servers, debug adapters and other supervised processes | Their own process trees, reported per service |
| Complete workspace | Everything: the whole process tree with a workspace open and services running | Total, as a user sees it in a task manager |

### Budgets

| Measure | Scope | Budget | Stretch |
|---|---|---|---|
| Idle memory, empty document, no workspace | Frontend overhead | 110 MiB | 80 MiB |
| Idle memory, one small file | Frontend and core document | 150 MiB | 130 MiB |
| Memory per additional open, unfocused document | Frontend share | 0.3 MiB | 0.2 MiB |
| Memory per additional open, unfocused document | Core document | reported, compared with the WebView build's core share | |
| Memory of each language service | Language services | reported per service, not budgeted here | |
| Idle memory, reference workspace with its language server running | Complete workspace | no higher than the WebView workbench on the same machine, and reported in absolute terms | |
| Warm start until text is shown | Frontend and core document | 300 ms | 250 ms |
| Key to pixels, 900 K file, p95, measured outside the application | Frontend and core document | 16.7 ms at 60 Hz; one refresh interval at higher rates | 8 ms |
| Key to pixels, 100,000-character line, p95 | Frontend and core document | 25 ms | 16.7 ms |
| Tab switch over 50 documents, p95 | Frontend and core document | 25 ms | 16.7 ms |
| Idle CPU, focused, caret blinking allowed | Frontend overhead | 0.05 s per 10 s | 0.02 s |
| Idle CPU, unfocused | Frontend overhead | 0 | 0 |
| Memory returned 30 s after closing a preview | Preview host | within 15 MiB of the level before | |
| Terminal flood | Frontend and core | no slower than the WebView workbench on the same machine | |

The frontend-overhead memory budget is new and provisional: the only measurements behind it are from a virtual machine, where a GPU-style renderer cost 65 to 120 MiB by itself. NF-004 and checkpoint A replace it with a figure based on hardware.

### Conditions recorded with every measurement

Machine and CPU, memory, operating system and version, display server (X11 or Wayland), GPU and driver, renderer in use, **display resolution, scale factor and refresh rate**, window size, number of monitors, power state, build profile and commit, the workload (files, sizes, workspace, language services running), warm or cold, number of runs, and whether the machine is physical or virtual. A figure without its conditions is not entered in the ledger.

The workload matrix covers at least: 1080p at 100%, 1440p or 4K at a fractional scale, a high-refresh display, and a software-rendered session.

### Regression criteria

- **Against the WebView workbench**, on the same machine with the same external tools and the same workload, compared scope by scope: the native application must be better on frontend-and-document idle memory and on key-to-pixels latency, and no worse on start-up, tab switching, idle CPU and complete-workspace memory. If it is not, the default does not switch.
- **Against itself:** every checkpoint repeats the workload matrix and compares with the previous checkpoint. A regression beyond noise is explained or fixed before the checkpoint closes.
- **Attribution:** a miss is reported with its scope. A language service's memory is not a frontend regression, and a frontend regression is not excused by a light workspace.
- Figures are advisory in CI and decisive only at checkpoints, as the engineering rules require. Where hardware is unavailable at an intermediate checkpoint, virtual-machine figures are recorded, labelled, and the hardware comparison is entered as pending.

## Stop conditions

Work stops and returns to the owner, with staying on the WebView workbench as the default outcome, if:

- real input-method composition or screen-reader reading cannot be made correct on a supported platform with the chosen stack;
- on physical hardware, whenever it is first measured, the native editor misses the memory budget or does not beat the WebView workbench's latency, for a reason inherent to the toolkit and with every renderer candidate of NF-004;
- the preview cannot be embedded acceptably on a supported platform and a separate preview window is not acceptable;
- the toolkit blocks a required capability and the only way forward is a toolkit of our own;
- the effort, re-estimated at a checkpoint, exceeds what the owner will spend.

Meeting a toolkit stop condition first triggers a review of the conditional alternative (Slint), which needs its licence and capability questions answered before any code. No stand-alone feasibility investigation is run otherwise; a concrete blocker in a package is investigated inside that package and reported.

## Register of uncertainties

| Uncertainty | Kind | Resolved by |
|---|---|---|
| Memory, latency, start-up and idle CPU on physical hardware and real GPU drivers | Hardware | When hardware is available, from checkpoint A; mandatory at NF-027 (deferred Stage A) |
| Which renderer is the right initial choice | Hardware | NF-004, revisited at checkpoints |
| Software-rendering cost at 4K and high refresh rates | Hardware | NF-004 |
| Caret blink cost in egui on hardware | Hardware | NF-004, checkpoint A |
| Real input methods on Windows, macOS, X11 and Wayland | Input | NF-006; mandatory at NF-027 |
| Real screen readers; whether document-relative positions over a moving window are acceptable or a platform text provider is needed | Accessibility | NF-005; mandatory at NF-027 |
| Complex text in workbench labels drawn outside egui's text engine | Platform | NF-011 |
| Preview embedding on Wayland (separate window accepted as fallback); focus hand-over between workbench and preview | Platform | NF-021 |
| Whether an in-process control is an adequate boundary for extension content on macOS | Security | NF-022, NF-025 |
| Memory kept by an in-process WebView on Windows and macOS | Platform | NF-021 |
| HiDPI, mixed-DPI monitors, fractional scaling | Platform | NF-009 |
| egui release churn and direction; Parley before 1.0; AccessKit and winit changes | Maintenance | Tracked per release; reviewed at each checkpoint |
| The third-party CPU backend for egui is at 0.0.2 | Maintenance | NF-004; not relied on |
| Slint's licence against AGPL and relicensing; Slint custom text accessibility and input | Licensing, capability | Only if the alternative is needed; owner and legal first |
| The Architect design system's artefacts are not in the repository | Design | Phase 5 package 001; needed before NF-023 fixes token names |
| Remote workspaces: where exactly the service boundary sits and its transport | Architecture | NF-008 fixes the frontend's side; Phase 4 package 039 and the foundational review decide the rest |
| Open decisions of the foundational architecture review (events, registration, contract types) that NF-007 consumes | Architecture | Owner, on that review |
| Who performs the manual screen-reader and input-method protocols, and on which machines | People | Owner |
| Colours in the core's terminal snapshot; core typing rules for several carets | Core | NF-016 and NF-013, as coordinated core changes |

## Reconciliation with the roadmap

The principle from ADR 0029 is kept: user interface is built once. The owner approved migrating before the user-interface-heavy remainder of Phase 3, with the freeze after 013E.

| Roadmap item | Change |
|---|---|
| Phase 3, packages 013 and 013A to 013E (in progress) | Continue unchanged on the WebView workbench to the 013E checkpoint. That checkpoint is the parity freeze point |
| Foundation NF-001 to NF-010 | May run alongside Phase 3, on the owner's instruction to start; shared crate changes follow the ownership rules above |
| Phase 3, packages 014 to 017 (languages) | Continue alongside the migration. They are mostly core and language crates; their small user-interface parts are built natively once the shell exists (NF-011), or wait for it |
| Phase 3, packages 018 to 034 (run and debug configurations, advanced debugging, artefact inspection, decompilers, test explorer, coverage, dependencies, resource monitor, profiling, documentation) | Core, contracts and tests may proceed; **their views are built natively, after checkpoint B**. No new WebView views. Package 034's rendered documentation uses the preview host |
| Phase 3, package 035 (desktop maturity, welcome) and 038 (distribution, splash) | After checkpoint C, natively. Distribution of a native default additionally needs NF-027. The frontend decision the specification required "before 035" is this ADR |
| Phase 3, packages 036, 037, 039 | Unchanged in content; user interface natively |
| Phase 3 checkpoints (018, 025, 030, 035, 036, 039) | Kept. Checkpoints A to D of the migration are added between them where they fall |
| Phase 4 | Unchanged in content; all views natively. P4-023 (advanced editor capabilities) builds on the editor view. P4-035 (extension API maturity) and P4-036 (executable extension runtime evaluation) take ADR 0044 section 6 as a constraint. P4-039 (remote development assessment) takes section 7. P4-042 (cross-platform validation) repeats the manual protocols |
| Phase 4H | P4H-003 (native hardware benchmarks) repeats the checkpoint C measurements on the then-current build. P4H-005 (binary IPC for large documents), P4H-007 (adaptive editor view lifecycle) and P4H-008 (WebView idle overhead) lose their subject for the main window and are re-scoped to the preview host or dropped, by owner decision at the Phase 4H start. P4H-016 (rendering reassessment) becomes a confirmation of ADR 0044 against Phase 4H measurements |
| Phase 5 (Architect design system) | Applied to the native workbench only. P5-002 (tokens, themes, components) defines tokens as data consumed by native views; P5-003 (visual regression) uses the scene and picture snapshots of NF-009; P5-017 and P5-018 repeat the accessibility and performance verification. **Phase 5 targets the native frontend and does not start before parity (checkpoint C)** |
| Phase 2.5 package 014 (integration hand-over, egui retirement) | **Closed as superseded** by owner decision on 2026-12-10. Its default-selection part was done under ADR 0029; egui is not retired; the Phase 3 hand-over it described happened through the Phase 3 queue |
| ADRs | 0029 superseded in part by 0044; 0040 amended when the native shell exists (NF-011); 0027 and 0028 remain in force for the WebView workbench, which is kept for good (2026-12-15), and are the basis of the preview host |

What this ordering costs: Phase 3 views wait for the native shell, so visible Phase 3 progress slows during the foundation and shell stages. What it saves: every view after 013E is built once.

## Still open for the owner

1. The instruction to start: nothing in the queue is worked until then.
2. Who performs the manual screen-reader and input-method protocols, and on which machines.
3. The decisions of the foundational architecture review that NF-007 and NF-008 consume (core events, registration of contribution points, the home of shared contract types).
4. The Architect design artefacts, needed before theme token names are fixed in NF-023.
5. ~~The fate of the WebView workbench after the switch (NF-028).~~ Decided at checkpoint C: both frontends are kept (amendment below).

## Amendment 2026-12-11: unified UI integration

The owner asked for the [unified interface](./unified-ui.md) to be built as the migration proceeds. The queue `next-impl/unified-ui/` (UI-001 to UI-008: audit and baseline, tokens, shared components, shell retrofit, toolbar, notifications, retrofit of delivered views, checkpoint) runs in this track after the package in progress and before NF-013. NF-013 to NF-029 build on that shell as their amendments say. Parity (NF-026) is then shown on the unified shell, and the removal of superseded native panels is part of it. Nothing else in this specification changes: budgets, ownership, checkpoints and the default-switch conditions stand.

## Amendment 2026-12-15: both frontends are kept

The owner decided this at checkpoint C (NF-026). The native workbench is intended to become the preferred **local desktop** frontend, subject to production verification (NF-027). The default changes only with the owner's separate approval. The WebView workbench stays **maintained and available**. It may become the foundation for future browser-based and cloud development, so it is not frozen towards removal.

Both frontends use the shared core and service contracts. Neither duplicates business logic or language intelligence. Development artifacts keep being produced for both. Browser-based deployment is separate future work: the Tauri application is a local desktop process and is not cloud-ready.

```mermaid
flowchart LR
  N["Native workbench<br/>apps/desktop<br/>(intended local desktop default)"] --> C["Shared core and service contracts<br/>ide-core and lower crates"]
  W["WebView workbench<br/>apps/desktop-web via sorite-session-host<br/>(maintained; possible browser base)"] --> C
  B["Browser or cloud product<br/>(future work, own plan)"] -. "would build on" .-> S["Session host contract"]
  W --> S
```

NF-028 now keeps both and documents their roles (its task file has the details). Nothing else in this specification changes.

## Amendment 2026-12-16: freeze and removal language reconciled

The owner's NF-027 checkpoint review (2026-12-16, item 4) asked for this specification's original freeze/removal language to be reconciled with the permanent retention decided at checkpoint C. Read the older text this way:

- **"Freeze" (013E parity freeze)** fixed the feature set the native workbench had to match, and meant that new views are built once, natively. It never meant that the WebView is frozen towards removal. The WebView keeps receiving what the core delivers to both frontends, plus maintenance.
- **"Fate of the WebView after the switch"** is decided: kept, maintained, buildable, tested and available, with development artifacts, on three systems. No option to remove it remains.
- **"When the WebView bridge is retired"** (ADR 0044, section 7) no longer applies: the bridge stays. The session host's command and event types remain the documented workspace-facing contract either way.
- **Business logic lives in the core.** Duplicated logic found in either frontend is moved to the core or a shared crate, not maintained twice.

NF-028's task file was rewritten to state this; its original options are kept struck through. Dependent acceptance packages (NF-027, NF-028, NF-029) stay open until the owner accepts them.

## Amendment 2026-12-17: native default, checks deferred

The owner made the native workbench Sorite's default desktop IDE and the WebView workbench the foundation for the future browser and cloud IDE. All owner-run and physical-machine checks moved out of the migration's packages into the final Phase 5 production qualification checkpoint ([FINAL-000](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-5-final/000-deferred-owner-hardware-verification.md)); they are deferred, not waived ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).

- **NF-027** is closed. The default switch is made without the hardware, screen-reader and input-method results, and its pending rows PV-1 to PV-15 stay open for FINAL-000.
- **NF-028** keeps both frontends. The WebView's role is now the browser and cloud foundation; its desktop host is not assumed to be cloud-ready.
- **NF-029** closes on automated, CI and VM evidence.
- Automated correctness, security, integration and CI checks stay mandatory, and no test is weakened.

