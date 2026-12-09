# NF-006 — Input: input methods, key maps, clipboard, drag and drop

**Task identifier:** NF-006. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Make text input correct on every platform: composition with real input methods, the product's key maps, clipboard formats and drag and drop.

## Relevant architectural context

Stage B tested injected composition events only. The WebView workbench has a key model in src/workbench/keys.ts with platform differences (Cmd on macOS) and a real-window check scripts/keyboard_ime_check.py.

## Dependencies and prerequisites

NF-003.

## Existing implementation to inspect or reuse

apps/desktop-web/src/workbench/keys.ts and its tests; scripts/keyboard_ime_check.py; `ide-editor-view` `Action::Preedit` and `Action::Commit`, caret rectangle; ADR 0033 command contracts.

## Functional requirements

- Inline pre-edit text with its own styling, caret rectangle reported to the platform, commit and cancel, composition with a selection and with several carets.
- Dead keys, compose sequences, AltGr layouts, the emoji picker on each platform.
- Port the key map model to Rust in `ide-workbench`: chords, when-contexts, platform modifiers, user overrides, conflicts shown; one command path.
- Clipboard: plain text with line-ending rules, multi-caret paste, large pastes within the core's limits; primary selection on Linux.
- Drag and drop of files into the window and of text inside the editor.
- Write the manual input-method protocol: Japanese, Chinese (Pinyin), Korean on Windows, macOS, X11 (IBus and Fcitx) and Wayland.

## Architectural and integration requirements

- Key handling goes: platform event, key map, command; a view never matches raw keys for commands.
- Input never blocks on a workspace service.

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

- Port the test cases of keys.ts.
- Injected composition tests for every case listed.
- Real-window keyboard check on three systems.
- The manual protocol where testers are available; otherwise pending verification rows.

## Measurable acceptance criteria

- All shortcuts of the parity list resolve to the same commands as in the WebView workbench on each platform.
- Composition tests pass; manual protocol recorded or pending.

## Required documentation and ADR updates

- docs/docs/testing: the manual input-method protocol.
- Keyboard reference page generated from the key map.
- Ledger section for NF-006.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- winit's input-method behaviour differs per platform and release; record the versions tested.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: rust-engineering, cross-platform-testing, end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-006 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(006): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
