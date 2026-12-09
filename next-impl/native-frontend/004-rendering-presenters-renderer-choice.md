# NF-004 — Rendering: presenter interface, renderer evaluation and choice, retained surface, caret

**Task identifier:** NF-004. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Put all drawing of the editor behind one presenter interface, evaluate the renderer candidates on evidence, choose the initial renderer without making it irreversible, and keep the retained software renderer with damage tracking as a permanent part.

## Relevant architectural context

Built already: a mesh presenter (glyph atlas texture, one mesh) and `raster::Retained` (bands hashed per frame, caret composed separately). Measured on a virtual machine only: whole-window repaint for a caret blink costs 0.24 s per 9 s in egui on software OpenGL; the retained surface costs 0.00 s; GPU-style renderers cost 65 to 120 MiB there. The owner ruled that NF-004 determines the initial renderer on evidence and that wgpu is not an irreversible decision.

## Dependencies and prerequisites

NF-003.

## Existing implementation to inspect or reuse

`ide-editor-view` raster.rs and tests/retained.rs; `experiments/native-frontend/host-direct` (winit and softbuffer, band damage); `experiments/native-frontend/scripts/measure_c.py`, xlatency and xready; apps/desktop-web renderer policy (renderer.rs) as the model for selection before the first window.

## Functional requirements

- One `Presenter` interface: scene in, pixels on screen out; implementations for the toolkit mesh path and the retained surface.
- Evaluate, with the same scene and workloads: eframe with wgpu; eframe with glow; the editor's retained surface presented inside a GPU-rendered workbench (texture upload of damaged bands, or a child surface where the platform allows); a software path for the whole window (system software OpenGL or WARP; the third-party CPU backend for egui only if it proves correct and maintained).
- Choose the initial default per platform from the measurements. Record the alternatives and what would change the choice.
- Renderer selection before the first window: automatic, with a command-line and settings override and a diagnostic line saying what was chosen and why.
- Caret: decide the default (blink for 10 s after input then steady, steady, or independent composition) by measured idle CPU against the budget.
- The retained surface stays the reference presenter for tests and the path for machines without a usable GPU.

## Architectural and integration requirements

- No view or model code names a renderer.
- The choice can be revisited at any checkpoint by changing the default, not the design.
- No shaders or GPU code of our own beyond what the toolkit needs for a textured mesh.

## Performance and resource requirements

- Per candidate and platform: idle memory by scope, start-up, key to pixels, idle CPU with a blinking caret, frame cost at 1080p and at 4K or the largest available resolution, with scale factor and refresh rate recorded.
- On hardware where available; otherwise virtual-machine figures labelled as such and a pending verification row.
- Every queue, cache, job and buffer has a stated bound and overload behaviour.
- Nothing runs or polls while a view is hidden or the feature is unused; a hidden view builds nothing (assert with the model's counters).
- The editor never waits synchronously on a workspace service; every service call is asynchronous with cancellation, a pending state and a timeout.
- Measurements are advisory, recorded with the full conditions the specification lists (display resolution, scale, refresh rate, renderer, workload, physical or virtual); no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust, per-root permissions, sharing rules and approvals stay enforced in the core; this package adds no path around them and keeps every prompt the WebView workbench has.
- Confirmations are first-party modal dialogs: worded by the asking code, Cancel by default, one at a time, refused in unattended runs.
- Untrusted input (file content, tool output, provider replies) is size-, depth- and time-bounded; fonts are never loaded from a workspace.
- No workspace-controlled code or configuration is executed without the execution permission.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI from this package on.
- Record which evidence comes from CI runners, virtual machines and physical machines; never claim a platform that was not exercised.
- Where physical hardware, a platform, assistive technology or a tester is unavailable, add a row to the pending verification table in the ledger and continue; do not block and do not claim.

## Exclusions and scope boundaries

- No general-purpose toolkit work: a widget the workbench needs is in scope; layout engines, styling systems and widget sets for their own sake are not. Stop and ask the owner if the package seems to need one.
- No change to the WebView workbench (`apps/desktop-web`) except fixes agreed with the Phase 3 owner; it stays the default, buildable and tested.
- No stand-alone feasibility investigation; a concrete blocker is investigated inside this package and reported.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Each presenter draws the same scene within a stated tolerance.
- Renderer override and fallback when a GPU cannot be initialised.
- Damage tracking: an unchanged scene redraws nothing; a one-line change redraws one band.

## Measurable acceptance criteria

- A recorded decision with measurements per candidate; the default works on three systems in CI, including a software-rendered run.
- Idle CPU at rest is zero; the caret default meets the idle budget on the machines measured or the miss is recorded with its scope.

## Required documentation and ADR updates

- Architecture page: rendering, presenters, selection policy.
- ADR (next free number) recording the initial renderer and caret decision as proposed for the owner.
- Ledger section for NF-004.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- No hardware available: the decision is then provisional by rule and revisited at checkpoint A or later.
- A child surface for the editor differs per platform; do not adopt it unless measurement requires it.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: architecture, rust-engineering, performance, cross-platform-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-004 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(004): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
