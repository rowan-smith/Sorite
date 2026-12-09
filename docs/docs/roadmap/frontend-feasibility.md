---
title: Frontend feasibility experiment
---

# Frontend feasibility experiment

Status: specification, approved in principle by the owner on 2026-12-09 with final amendments included below. Stages F and B are complete ([ledger](./frontend-feasibility-ledger.md)). The owner approved Gate 1 on 2026-12-09: Stage C is authorised with the added requirements listed under it, and work stops at Gate 2. This is not approval to migrate. It follows the [frontend architecture review](./frontend-architecture-review.md), which the owner accepted in principle. Stage C is complete ([Stage C ledger](./frontend-feasibility-stage-c.md)). **Gate 2, 2026-12-10:** the owner judged the evidence sufficient for architectural selection and migration planning, chose a native workbench and editor with on-demand WebViews as the preferred direction, deferred Stage A into implementation and hardening, and kept hardware performance and accessibility verification as mandatory production acceptance criteria. The owner then approved [ADR 0044](../adr/0044-native-workbench-and-editor.md) and the [migration specification](./native-frontend-migration.md) with amendments. The implementation queue is prepared; migration has not started, and the WebView workbench stays the production default until the owner approves the switch.

:::warning[This is not a migration]

The hybrid native workbench and editor with on-demand WebViews is the preferred direction **for investigation**. The WebView workbench stays the default frontend, [ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md) stands unchanged, and no migration starts without a further owner decision.

:::

## Question to answer

Can a native Rust editor and workbench reach Sorite's memory, start-up and responsiveness objectives while matching the WebView on text, input methods and accessibility, at a cost that justifies migrating before Phase 5?

## Rules

- **Core ownership.** Documents, transactions and undo history stay in the shared Rust core. The experimental view may hold bounded, revision-tagged snapshots of visible text and bounded layout caches. It may also make bounded contextual reads beyond the visible range, and keep layout metadata such as line heights, wrap counts and paragraph direction, where correct bidirectional text, shaping or long-line handling needs them. Anything stale by revision is discarded. IME pre-edit text is a view-only overlay until it is committed as a core transaction.
- **Host.** egui is the first experimental host because it exists with tests and baselines. This does not select egui for production. Iced, Slint and other suitable Rust-native frameworks stay candidates. GPUI is a technical reference only.
- **No speculative abstraction.** The editor view is one crate with a plain interface: it receives input events and core snapshots and returns a list of things to draw and an accessibility tree. There is no framework abstraction layer. The editor crate does not depend on the experimental host's types where that is practical, and host glue stays thin.
- **No parity work.** Only the features listed in a task are built.
- **Dependencies.** Each new dependency gets a licence and maintenance note. Nothing is added to the product's dependency tree.
- **Isolation.** All code lives in `experiments/native-frontend/`, in its own Cargo workspace excluded from the root, like the reference hosts. The product, both existing frontends and CI's required checks are unchanged.
- **Honest numbers.** Results are recorded with environment. Virtual-machine results are never presented as hardware results.

## Verified facts about Parley

Checked against Parley's changelog on 2026-12-09 (a cached copy dated 2026-10-12):

- The latest release is 0.12.0, dated 2026-10-09.
- 0.12.0 **removed the `accesskit` feature and the AccessKit integration**, including `LayoutAccessibility`, `PlainEditor::try_accessibility` and `Cursor::to_access_position`. The integration now lives only in Parley's `editor` example. New `Layout`, `Cursor` and `PlainEditor` methods were added so that an integration can be built outside Parley.
- `PlainEditor` owns its own text buffer and applies edits itself.

Consequences for the experiment:

- The AccessKit text integration is ours to write and maintain. This raises the cost and risk of task B6.
- `PlainEditor` is not used as the document: it would be a second owner of text. The view uses Parley's layout, cursor and selection geometry over core snapshots.
- Parley is pre-1.0 and makes breaking changes. Task B1 pins a version and records what an upgrade would touch.

## Measurement rules

Three latencies are kept apart. A comparison is called equivalent only where both frontends can be instrumented at the same boundary; where a platform or engine cannot provide one, the table says so and no equivalence is claimed.

| Quantity | Definition |
|---|---|
| Application processing time | From the application receiving the input event to its own work for that input being finished (core transaction, layout, draw list). Measurable in every frontend. |
| Frame submission | From receiving the input event to handing the frame that shows the result to the system or compositor. In a WebView this point is inside the engine and can only be approximated by animation-frame callbacks; that approximation is labelled. |
| Externally observed presentation | From an injected input event to the changed pixels being observable from outside the process (screen capture or a camera on hardware). The only boundary that is the same for every frontend; coarse, and on a VM limited by the capture rate. |
| Start-up | Process start to first frame presented, and to first frame with the file's text, both reported. |
| Memory, Linux | Proportional set size summed over the process tree. |
| Memory, macOS | Physical footprint summed over the process tree, including WebKit helper processes. |
| Memory, Windows | Private working set summed over the process tree, including WebView2 processes. |
| Incremental memory | The change from a stated earlier state (empty window, one file, N files, a preview opened and closed), reported beside every absolute total. |
| GPU memory | Allocations attributable to the application where the platform exposes them (driver or compositor counters); otherwise recorded as not measurable. Under software rendering, surfaces are part of process memory and that is stated. |
| Idle CPU | CPU seconds over 10 s, 12 s after start, focused and unfocused. |

The existing WebView figures end at the second animation frame after the result is visible, which is a frame-submission approximation. Task F1 adds application processing time to both frontends and an external presentation measurement, and re-measures both.

## Targets

| Measure | Initial objective | Stretch |
|---|---|---|
| Idle memory, one file open | 150 MiB | 130 MiB |
| Warm start to text shown | 300 ms | 250 ms |
| Typing, 900 K file, frame submission p95 | 16.7 ms | 8 ms |
| Typing, 100,000-character line, p95 | 25 ms | 16.7 ms |
| Tab switch over 50 documents, p95 | 25 ms | 16.7 ms |
| Memory per open, unfocused document | 0.8 MiB | 0.5 MiB |
| Idle CPU, focused | 0.05 s per 10 s | 0.02 s |
| Idle CPU, unfocused | 0 | 0 |

Caret blinking is allowed. It must repaint only the caret area, use one timer, stop when the window is unfocused, and stay within the idle CPU figure.

## Stages and tasks

```mermaid
flowchart LR
  F[F: foundations] --> B[B: editor feasibility]
  A[A: hardware baseline] --> G1
  B --> G1{Gate 1}
  G1 -->|pass| C[C: workbench feasibility]
  C --> G2{Gate 2}
  G2 --> D[D: rendering decision]
  G1 -->|fail| D
```

### Stage F: foundations

| Task | Work | Depends on | Done when |
|---|---|---|---|
| F1 | Align the benchmark harness to the measurement rules. Re-measure egui and the WebView on the development VM. | none | Both frontends have figures under the same definitions, with raw data. |
| F2 | Create `experiments/native-frontend/` with a minimal egui host that opens a session on the real core in-process. | none | The host opens a file through the core. No product crate changes. |

### Stage A: hardware baseline of the existing frontends

Needs people at machines. It can run at any time and does not block Stage B.

| Task | Work | Depends on | Done when |
|---|---|---|---|
| A1 | Run the development archives and the benchmark kit on physical Windows x64, macOS (Apple Silicon, Intel if available) and Linux x64. | F1 | Results for each platform, or the platform is listed as not available. |

### Stage B: editor feasibility

| Task | Work | Depends on | Acceptance |
|---|---|---|---|
| B1 | Design note: pinned Parley version, the snapshot and cache model, the drawing interface, and the plan for accessibility without Parley's integration. Check cosmic-text as the fallback. | F2 | The note names every Parley API used. Cache and snapshot bounds are stated. |
| B2 | Rendering: viewport-only layout from core snapshots, syntax colours, diagnostics underlines, line numbers, scrolling, a 100,000-character line, a 50 MB file. | B1 | Opens and scrolls the fixtures. Layout cache stays within its bound in a test. No text outside the visible range and margin is held by the view. |
| B3 | Editing through the core: typing, deletion, selection, multiple carets, undo and redo as core transactions; stale snapshots rejected by revision. | B2 | The existing typing vectors pass. Undo history is the core's only. A property test shows view and core never diverge. |
| B4 | Input methods: inline pre-edit, candidate window position, commit and cancel. | B3 | Scripted composition passes on Linux. Manual composition recorded on Windows and macOS, or listed as not yet run. |
| B5 | Complex text: bidirectional caret movement and selection, combining marks, ligatures, CJK and emoji fallback. | B3 | The compatibility cases used for the WebView pass, or each failure is listed with its cause. |
| B6 | Accessibility: an AccessKit tree with lines, caret, selection and text changes, built on our own integration. | B3 | The platform tree exposes the text on Linux. A screen reader reads the current line and follows the caret on at least two platforms, or the gap is listed. |
| B7 | Architectural checks, each the smallest slice that proves the model and not a feature: folding (hidden ranges in the line map), inlay hints (inline boxes that are not document text), inline completion (ghost text that is not document text), soft wrapping (visual lines differing from document lines, with caret movement), and two editor views on one authoritative document with independent carets and scroll. | B3 | Each check has a test showing the core document is unchanged by presentation-only content, and that both split views follow an edit made in either. |
| B8 | Measure against the targets on the VM, interleaved with the WebView build, and on hardware where Stage A made it available. Write the Stage B report with a parity effort estimate based on the actual cost of B2 to B6. | B2 to B7, F1 | Every target has a figure, with incremental memory. The report states what was not verified. |

### Stage C: workbench feasibility

Starts only after Gate 1.

| Task | Work | Depends on | Acceptance |
|---|---|---|---|
| C1 | Framework comparison. Build the same small slice (a file tree, tabs, one docked panel, theme tokens, the editor view embedded) in egui, Iced and Slint. Record memory, start-up, code size, accessibility and input-method behaviour, styling effort and licence position. Other frameworks may be added only with a stated reason. | Gate 1 | A comparison table with measurements and a recommended production host, or "none suitable". |
| C2 | Terminal rendering in the chosen host using an existing terminal emulation crate, connected to the core's terminal sessions. | C1 | Colours, selection and a flood test meet the existing terminal benchmark within a quarter. |
| C3 | Docking and theming: left, right and bottom docks with resize and persistence through the core's layout model; the Architect dark tokens applied. | C1 | Layout survives restart. Hidden panels do no work, shown by counters. |
| C4 | On-demand WebView: a Markdown preview created when opened and destroyed when closed, using the existing Wry and sandbox configuration. Measure 1, 20 and 100 create and destroy cycles. If memory is not reclaimed in-process, investigate an isolated preview host process that can be ended, before drawing any conclusion about the hybrid. | C1 | After closing, memory returns to within 15 MiB of the earlier level within 30 s, and growth over 100 cycles is bounded, in-process or with the isolated host. Opening never blocks the editor. |
| C5 | Security assessment of the hybrid: workspace trust and native confirmations without a bridge boundary, isolation of on-demand WebViews (sandbox, content policy, no core access beyond a typed, bounded channel), and how extension interfaces and executable extensions would be isolated. | C1, C4 | A written threat review with each current WebView protection mapped to its hybrid equivalent or marked as a gap. |
| C6 | Stage C report: measurements, the security assessment, a migration outline with a parity checklist and effort estimate, and the effect on Phase 5. | C1 to C5 | The owner has what Gate 2 needs. |

#### Requirements added at Gate 1

The owner approved Gate 1 on 2026-12-09 with these additions. They are part of Stage C and of its report. The task table above is unchanged; where an addition widens a task, the addition wins.

| Task | Work | Acceptance |
|---|---|---|
| C1 (widened) | Evaluate rendering hosts objectively, without committing to a framework early. Keep the core's document model authoritative and the editor view host-independent. | The comparison uses the same slice, the same measurements and the same editor view crate in every host. "None suitable" and "keep the WebView" stay valid results. |
| C7 | Retained rendering, damage tracking and independent caret composition. The measure is idle CPU and rendering cost, not a particular repaint mechanism. | Idle CPU while the caret blinks, and the cost of a frame that changes one line, measured per host and per technique tried. |
| C8 | Long-line shaping that is correct in bounded memory: piece borders respect grapheme boundaries, contextual shaping and bidirectional text. | Tests show that a cluster, a ligature and a bidirectional run across a former piece border are laid out as in an unbroken line, with the read and cache bounds of Stage B still holding, or the remaining gap is stated. |
| C9 | A path to accessibility of the whole document, not only the visible lines. | A design with a working slice: an assistive client can read and navigate text outside the viewport without the view holding the document. Limits stated. |
| C10 | Representative workbench functions in the candidate host or hosts: docking, virtualised trees, menus, popups, terminals, overlays, a diff view, keyboard navigation and accessibility. This widens C2 and C3. | Each function has a working slice or a stated gap, with what it cost. |
| C11 | Benchmark equivalence: start-up readiness, frame submission, externally observed presentation and the resources of a complete workbench, with the same boundary for every application wherever the platform allows. Memory separated into core, editor, workbench, rendering and subprocesses where practical. | Each figure names its boundary. Figures with different boundaries are not placed in one comparison. |
| C4 (widened) | The reclamation experiment covers repeated creation and destruction, subprocesses that stay alive, memory growth and the time to reopen. | Figures for each, in-process and with an isolated host process. |
| C6 (widened) | The report gives a workbench parity estimate that separates implementation, platform integration, testing and ongoing maintenance; lists technical risks, stop conditions, maintenance costs and open questions; keeps measured results apart from estimates and hypotheses; and gives a comparative recommendation covering the existing WebView, native alternatives and the hybrid. | Keeping the existing architecture is a valid recommendation. |

Standing conditions from the same decision:

- Verification with real input methods, real screen readers and on every supported platform stays a mandatory gate before any migration. Stage C cannot waive it.
- Editor-only figures from the virtual machine are not to be extrapolated into claims about a production workbench.
- The core applies its typing rules to one selection only. That limit is recorded as a backend improvement candidate in the [backlog](./backlog.md), separate from this experiment.
- No migration and no change to an accepted architectural decision without further approval.

### Stage D: rendering decision

The rendering reassessment planned as Phase 4H package P4H-016 is brought forward to here. P4H-016 becomes a confirmation of this decision against the Phase 4H measurements.

## Decision gates

| Gate | When | Owner decides | Evidence |
|---|---|---|---|
| Gate 1 | After B8 | Continue to Stage C, stop and stay on the WebView, or extend Stage B once with a new budget | Stage B report; Stage A results if available |
| Gate 2 | After C6 | Stay on the WebView, or request a migration plan and a new ADR | Stage C report |
| Final | After Gate 2, and in any case before Phase 3 package 035 and before Phase 5 starts | The production frontend direction | Both reports |

Before any production migration, accessibility, input methods and complex text must be validated on every supported platform. Gaps left by Stages B and C are conditions on a migration plan, not reasons to skip the validation.

## Outcomes

Every task, stage and gate reports one of three outcomes.

| Outcome | Meaning |
|---|---|
| Pass | The acceptance criteria were met, with evidence. |
| Fail | Evidence shows the approach cannot meet a criterion: a measured floor, a missing platform capability, or a model that cannot stay correct. |
| Inconclusive | The work was not finished or could not be verified, for example because the budget ran out or a platform was unavailable. |

Running out of budget is inconclusive, not a failure. Only evidence of infeasibility is a failure.

## Budgets and stop criteria

Each stage has its own budget. The figures are proposals for the owner to set; work stops when a budget is spent, whatever the state.

| Stage | Proposed budget | Stop early if |
|---|---|---|
| F | 1 working day | The core cannot be hosted in-process without product changes. |
| A | Owner's time at each machine | Not applicable. |
| B | 5 working days, with B4, B5 and B6 capped at 1 day each | Stop and report **fail** if evidence shows that inline pre-edit, bidirectional editing or screen-reader text is impossible with the stack, that idle memory or warm start miss the initial objective by more than a quarter after B2 for a reason inherent to the approach, or that the view cannot stay consistent with the core without owning text. Stop and report **inconclusive** for a task whose cap is spent without such evidence, and continue with the next task. |
| C | 5 working days, with C1 capped at 2 | Report **fail** if no candidate framework can meet the objectives with accessibility and input methods, or if neither an in-process nor an isolated-process preview returns its memory. Budget exhaustion alone is **inconclusive**. |

A stage is never extended silently. One extension per stage is possible, only by the owner at a gate.

## Working arrangement

- The experiment runs on its own branch, created from the Phase 3 working branch, and takes merges from that branch often. Nothing from the experiment merges back before a gate decision, except documentation such as this page.
- Phase 3 continues unchanged. Until the final decision, new Phase 3 frontend work should avoid presentation-only polish that a migration would discard; function and the shared core are unaffected.
- Commits are prefixed `feasibility(F1)`, `feasibility(B2)` and so on. Evidence goes in a ledger page beside this one, created by F1.

## Out of scope

Migrating any product feature, changing the default frontend, amending ADR 0029, retiring either existing frontend, full editor parity, the Architect redesign, and any framework abstraction meant to keep several hosts alive in production.
