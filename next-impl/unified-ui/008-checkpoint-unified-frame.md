# UI-008 — Checkpoint: the unified frame

**Task identifier:** UI-008. **Queue:** unified UI integration. **Priority:** P0.

## Objective

Stop for the owner with the unified frame running: tokens, components, shell, toolbar, notifications and the retrofitted views, compared with the reference and with the baseline.

## Relevant architectural context

Unified UI U22 steps 1 to 3, U23, U24. This checkpoint takes the place of the Phase 5 checkpoint after P5-005 for confirming the visual direction before more views are built on it.

## Dependencies and prerequisites

UI-001 to UI-007.

## Existing implementation to inspect or reuse

The checkpoint protocol of /next-impl/README.md; the experimental artefact build of the native frontend queue.

## Functional requirements

- The checkpoint protocol in full: review of UI-001 to UI-007, CI and extended results on three systems, security and correctness assessment, cross-platform evidence labelled by kind, limitations, owner decisions needed.
- Screenshots of the application beside the reference for each surface, in both themes and at two scales, with every deliberate deviation listed and justified.
- The U20 measures after the retrofit against the UI-001 baseline; regressions investigated and explained before the checkpoint is presented.
- The inventory with its status: integrated, pending with the package named, unavailable with the reason.
- An interim report under the U24 headings.
- Unsigned experimental archives of the native application from the checkpoint commit for the four targets (run artefacts only).
- The open owner decisions of unified-ui.md, each with a recommendation.

## Architectural and integration requirements

- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input (ADR 0044).
- The rules for every package in /docs/docs/roadmap/unified-ui.md#rules apply.
- Shared crates (`ide-core` and below) belong to the Phase 3 queue: write the request in the ledger, agree it with that owner, land it as agreed. Nothing here relaxes a guard test without the owner's approval.
- No new UI framework, rendering engine, plugin runtime or state-management dependency. A new dependency (font, icon set) needs the licence, maintenance and size review of docs/docs/development/dependencies.md and the owner's approval.

## Performance and resource requirements

- A hidden view builds and polls nothing; every list is virtualised; every history, queue and buffer has a stated bound.
- Record the U20 measures the package can affect against the UI-001 baseline, with the full conditions the native frontend specification lists. Numbers are advisory; never invented.

## Security and data-integrity requirements

- Workspace trust, per-root permissions and approvals stay enforced in the core. Trust, approval and extension-attribution chrome is never themeable, contributable or hidden by layout.
- No control invokes anything the command registry and the access classes (ADR 0053) would not allow.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI. Evidence is labelled CI runner, virtual machine or physical machine; missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No new functionality.
- The WebView workbench (`apps/desktop-web`) is not changed.
- No mock data, simulated state or placeholder success message; the prototype is a visual reference only.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- The full applicable suites, including the extended tier on Linux, macOS and Windows.

## Measurable acceptance criteria

- The owner approves the frame, or lists changes; view packages other than NF-013 do not start before that.
- No critical correctness, security or data-loss issue is carried past the checkpoint.

## Required documentation and ADR updates

- The checkpoint section of the ledger; unified-ui.md updated with the owner's decisions.

## Known risks and limitations

- Without physical hardware the measurements are indicative only: say so.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the README in this directory, this file, /docs/docs/roadmap/unified-ui.md (the sections this package names) and ADR 0044. Load only the skills named here: code-review, performance, visual-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality.
- Run the checks of the queue README for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for UI-008 to /docs/docs/roadmap/unified-ui-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with conditions, inventory lines closed, pending verification rows, limitations and unverified behaviour.
- Commit as `ui(008): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
