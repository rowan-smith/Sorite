# NF-005 — Accessibility foundation and document-relative text

**Task identifier:** NF-005. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Give assistive technology one coherent tree for the workbench and the editor, with editor text that is document-relative, complete and bounded in memory.

## Relevant architectural context

Stage B exposed visible lines through AccessKit; Stage C9 added a window of lines that follows the caret and answers `SetTextSelection` for off-screen lines. Recorded limits: offsets relative to the window, no rectangles off screen, a long line exposes 4,096 bytes, inlay hints shift positions. AccessKit is a push interface; the platforms' text interfaces are pull interfaces.

## Dependencies and prerequisites

NF-003.

## Existing implementation to inspect or reuse

`ide-editor-view` `a11y_window`, `a11y_position`; `experiments/native-frontend/host-egui` AccessKit wiring and tests/ui.rs; `experiments/native-frontend/scripts/atspi_check.py`; apps/desktop-web scripts/a11y_tree_check.py (AT-SPI and UI Automation in CI).

## Functional requirements

- Positions exposed to assistive technology are stable and document-relative, whether or not the tree holds the whole text.
- Files under a stated size expose their whole text; larger files expose a window that follows the caret and any position a client asks for.
- Long lines are exposed completely, in bounded pieces.
- Character rectangles are supplied for any line in the tree, on request.
- Exact mapping between display text (inlays, folded regions) and document text.
- Caret, selection, text-changed and focus notifications; live-region announcements for status messages.
- Evaluate whether a platform text provider backed by the document is needed on any platform (option 3 of Stage C9) and what it would cost; build it only where real screen-reader testing shows the window approach is unacceptable.
- Write the manual screen-reader protocol: NVDA and Narrator on Windows, VoiceOver on macOS, Orca on Linux; reading by line, word and character, continuous reading, selection, find, completion popups, dialogs.

## Architectural and integration requirements

- One AccessKit tree per window, owned by the application; the editor contributes its subtree through a host-independent description from `ide-editor-view`.
- Bounded: the view never holds the document for accessibility.

## Performance and resource requirements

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

- accesskit_consumer tests: read and navigate the whole of a 3,000-line and a 100,000-line document; positions stay valid across window moves and edits.
- Platform tree checks in CI: AT-SPI on Linux, UI Automation on Windows, the macOS accessibility API.
- The manual protocol run where a tester is available; otherwise a pending verification row per platform.

## Measurable acceptance criteria

- The accessibility rows of the specification's correctness table are closed with tests, or carry an owner-accepted gap.
- The platform tree checks pass on three systems in CI.

## Required documentation and ADR updates

- Architecture page: accessibility model and its bounds.
- docs/docs/testing: the manual screen-reader protocol.
- Ledger section for NF-005.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Real screen readers may behave unlike the consumer library; that is exactly what the pending verification row is for.
- A platform text provider is large; it needs an owner decision before it is built.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: architecture, rust-engineering, accessibility-testing, cross-platform-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-005 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(005): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
