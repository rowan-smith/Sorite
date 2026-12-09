# NF-002 — Editor view text correctness: shaping with context, direction, soft wrap, fuzzing

**Task identifier:** NF-002. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Close the text correctness limits the experiment recorded, so that long lines, bidirectional text and soft wrap are correct by construction and the view withstands hostile input.

## Relevant architectural context

Stage C8 lays lines over 4,096 bytes out in 2,048-byte pieces with borders chosen in a 256-byte window and confirmed by shaping. Recorded limits: a joined run longer than the window is cut wrongly; explicit direction controls are not carried across a border; line direction comes from the first 1,024 bytes; with soft wrap each piece starts a new row. The owner ruled that these are production requirements, not accepted gaps.

## Dependencies and prerequisites

NF-001.

## Existing implementation to inspect or reuse

`ide-editor-view` view.rs (`border`, `rank_borders`, `splits_cleanly`, `direction_mark`, `line_rtl`), layout cache, tests/long_lines.rs; Stage C ledger section C8.

## Functional requirements

- Shape every piece with context on both sides and keep only its own glyphs, so no border changes a glyph for any run length. Bounded: context size is fixed and stated.
- Carry bidirectional state (embeddings, overrides, isolates) across piece borders.
- Line direction follows the Unicode paragraph rule over the whole line with a bounded, cached scan; no 1,024-byte cut-off.
- Soft wrap is continuous across piece borders: no short rows at borders; row count of a line is stable once laid out.
- Scroll position and scroll bar stay stable while estimated row counts are replaced by measured ones; no visible jump while typing or scrolling.
- Grapheme-correct caret movement, selection and deletion everywhere, including emoji sequences, combining marks and variation selectors.
- Fuzz targets: arbitrary bytes-as-text through layout, paint, hit-testing and the accessibility window, with long lines, control characters and mixed directions.

## Architectural and integration requirements

- Read and cache bounds of Stage B still hold and are asserted in tests (bytes read per frame, cache size).
- No dependency on a toolkit or on `ide-core`.

## Performance and resource requirements

- Typing in a 100,000-character line and in a 1.8 MB line stays within the Stage B frame costs on the development machine; record before and after.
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

- Each limit above has a test that failed before and passes now, comparing against the same text laid out unbroken.
- Property test: any split of a line into pieces yields the same glyph positions as the unbroken layout, for generated mixed-script text.
- Fuzzing in the extended tier with a time bound; crashes become regression tests.

## Measurable acceptance criteria

- The correctness table in the specification has every NF-002 row closed with a test name, or an owner-accepted gap.
- No regression in the 924 typing vectors or the property tests.

## Required documentation and ADR updates

- Architecture page: how long lines are laid out, with the bounds.
- Limitations page updated.
- Ledger section for NF-002.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Context shaping costs time per piece; measure. A font can define very long contextual chains; the bound must be stated and tested.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: rust-engineering, performance, property-based-testing, fuzz-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-002 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(002): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
