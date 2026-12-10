---
title: Native frontend validation
sidebar_label: Native frontend validation
---

# Native frontend validation

:::info[In progress]

Evidence for the [native frontend migration](./native-frontend-migration.md) ([ADR 0044](../adr/0044-native-workbench-and-editor.md)), queue `next-impl/native-frontend`. Approved as a coordinated parallel track beside Phase 3A Stage B on 2026-12-10. The WebView workbench stays the production default until the owner approves the switch (NF-027). A package is marked done only with the evidence in its section. Performance figures are advisory and never a CI, merge or release gate.

:::

| Package | Scope | Status |
|---|---|---|
| NF-001 | Promote the view and model crates; queue, ledger and CI | Done (limits listed) |
| NF-002 | Editor view text correctness | Done (one open defect, limits listed) |
| NF-003 | The native application uses the editor view | Pending |
| NF-004 | Rendering: presenters, renderer choice, retained surface, caret | Pending |
| NF-005 | Accessibility foundation and document-relative text | Pending |
| NF-006 | Input: input methods, key maps, clipboard, drag and drop | Pending |
| NF-007 | Workbench model: views, docks, tabs, commands, menus, focus, core events | Pending |
| NF-008 | Workspace service boundary and remote readiness | Pending |
| NF-009 | Test and measurement harness; budget instrumentation | Pending |
| NF-010 | Checkpoint A | Pending |
| NF-011 to NF-029 | Shell, views, parity, switch, hardening | Pending |

## Entry format

Each package section records changed files, decisions, a requirement-to-evidence trace, exact commands with tool versions and operating systems, measurements with their full conditions (display resolution, scale, refresh rate, renderer, workload, physical or virtual machine), parity lines closed, pending verification rows added or cleared, and limitations. Virtual-machine figures are labelled and never stand in for hardware.

## Pending verification

One row per claim that could not be verified where it should have been. Every row blocks the default switch (NF-027) and nothing else unless the owner says so.

| Id | What | Why pending | Evidence so far | Needed | Blocks |
|---|---|---|---|---|---|
| PV-1 | The promoted editor view's shaping, bidirectional caret movement and emoji on Windows and macOS system fonts | No physical Windows or macOS machine | Tests pass on Linux (Ubuntu 24.04 container); Windows and macOS CI runners run the same tests in the extended tier | A physical Windows 11 and macOS machine, `cargo test -p ide-editor-view` and a visual check of the `shot` example output | NF-027 |
| PV-2 | Everything the feasibility ledgers measured on a virtual machine (memory, start-up, key-to-pixels, idle CPU) | No physical hardware | VM-only figures in [Stage C](./frontend-feasibility-stage-c.md) | The NF-009 harness on physical machines of the three platforms | NF-027 |

## Requests for shared-crate changes

Changes the native frontend needs in crates owned by the Phase 3 queue (`ide-core` and below). Each is agreed with the Phase 3 owner before it lands.

| Id | Crate | Request | Needed by | State |
|---|---|---|---|---|
| NF-R1 | `ide-contracts` (test only) | The dependency test of ADR 0050 refuses any `ide-*` library that depends on `ide-core`. `ide-workbench` sits above the core by ADR 0044, with the applications. Add it to an explicit allow-list of frontend-layer crates in `tests/dependencies.rs`; the rule stays for everything below the core | NF-001 | Agreed with the Phase 3 owner; approved by the owner 2026-12-10 (only `ide-workbench`; any new entry needs the owner's approval). Done in NF-001 |

Known future requests, from the specification: typed core events to views (PF-004, consumed by NF-007), presentation registry shapes (PF-010) and execution-target places (PF-006A, consumed by NF-008); terminal snapshot colours and core multi-caret typing rules (backlog candidates recorded in Stage C).

## NF-001: Promote the view and model crates

**Commit** `nf(001): …` on `claude/project-thread-i1tcbp`, branched from the working branch at `c96c4eb` (013E decisions recorded) plus the ADR 0044 reconciliation `nf(plan)` commit (containment never weakened on macOS; local unsaved edits authoritative).

### Changed files

- `crates/ide-editor-view` (new): the experiment's `editor-view`, renamed. No toolkit, no `ide-core`. Tests `complex_text`, `features`, `long_lines`, `retained`; example `shot`.
- `crates/ide-workbench` (new): the experiment's `core-bridge` (`doc`, `session`, `slice`, `term`, `workbench`), renamed. Depends on `ide-core`, `ide-vcs` and `ide-editor-view`; no toolkit. Test `editing` moved from the experiment's `host-egui` (it used only the core adapter). Example `parity_commands` prints the core's command table.
- `Cargo.toml`, `Cargo.lock`: the two members; `parley =0.14.0`, `swash 0.2.10`, `unicode-bidi 0.3` as workspace dependencies.
- `tools/ci/test-tiers.toml`, `tools/ci/test_selection.py`: tiers for both crates, dependants lists, a test that a change to the editor view selects only the view and the workbench model and never the WebView build.
- `tools/native-frontend/parity_list.py` (new): generates the parity list and test inventory below.
- `experiments/native-frontend/Cargo.toml`: marked as a frozen record.
- `crates/ide-contracts/tests/dependencies.rs` (test only, NF-R1): `ABOVE_THE_CORE` allow-list holding only `ide-workbench`; the rule stays for every other library.
- Docs: this ledger, [native frontend structure](../architecture/native-frontend.md), [dependencies](../development/dependencies.md#native-frontend), [limitations](./limitations.md), sidebar.
- `next-impl/native-frontend/001-promote-crates-queue-ledger.md` deleted.

### Decisions

- **Crate names fixed:** `ide-editor-view` and `ide-workbench`, as proposed.
- **The experiment is frozen as a record**, not rebuilt against the promoted crates. It keeps its own lockfile and its pinned egui 0.38, Iced and Slint hosts, which are not promoted (ADR 0044). Product changes go to the promoted crates only; the experiment is not part of CI.
- **Behaviour unchanged.** The only source edits are the crate renames in paths, `Debug` implementations the workspace lints require (summaries; no pixel buffers printed), and five lint fixes clippy raised under the product's `-D warnings` (a type alias, `then_some`, an iterator instead of an index loop, `find_map(strong)`, a test helper moved above the test module).
- **The typing vectors grew** since the experiment (308 texts × 4 option sets = 1,232, adding a tab-indent set). The ported test now drives all four sets through the core (`[editor] insert_spaces = false` for the tab set); it previously knew three.
- The experiment's stand-ins stay until their packages replace them: `DecoCache.inlays` (language features, NF-014), the experiment's `workbench-experiment.toml` layout file (NF-007 moves to the core's layout storage), word completion from nearby lines (NF-014).

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| `ide-editor-view` from `editor-view`, with its tests | 19 tests pass: `cargo test -p ide-editor-view --locked` (complex text 6, features 6, long lines 6, retained 1) |
| `ide-workbench` from the session, tree, terminal source and workbench model, with tests | 7 tests pass: `cargo test -p ide-workbench --locked` (workbench model 4, editing 3: 1,232 typing vectors, view/core divergence property test, multi-caret transaction) |
| View depends on no toolkit and not on `ide-core`; workbench on `ide-core` and no toolkit | `cargo tree -p ide-editor-view -e normal` has no `egui`, `winit` or `ide-*`; `cargo tree -p ide-workbench -e normal` has no `egui`, `eframe` or `winit` |
| Experiment left in place, state recorded | Decisions above |
| Ledger with status table, sections, pending verification, shared-crate requests | This page |
| Line-by-line parity list, provisional | [Parity list](#parity-list), generated |
| Test inventory mapped to packages | [Test inventory](#test-inventory) |
| Dependency review entries | [Dependencies](../development/dependencies.md#native-frontend) |
| Test tiers, dependants, CI plan | `python3 -m unittest test_selection` in `tools/ci`: 29 pass |
| Both lockfile changes committed | Root `Cargo.lock` changed. `apps/desktop-web` lockfiles unchanged: the WebView workspace does not use either crate |
| No behaviour change in `apps/desktop`, `apps/desktop-web` or a shared crate | No file under those paths changed; the only other `crates/` change is the NF-R1 test allow-list in `ide-contracts` (`git diff --stat`) |
| `cargo deny` passes | `cargo deny --config deny.toml check`: advisories, bans, licences, sources ok. New duplicate warnings: `fontique`, `harfrust`, `skrifa`, `read-fonts` (egui 0.38's system font provider uses older releases than Parley 0.14). Warnings only; recorded in dependencies |
| Hidden views build nothing; bounds stated | Unchanged from the experiment: `Session.paints`, `Panel.rows_drawn` and `Tree.listings` count work; the workbench tests assert a hidden panel adds none. Bounds: layout cache `Shared.capacity` pieces, glyph atlas at most 1024 × 4096, colour cache per visible block, completion scan 400 lines either side and 50 items |
| Three systems | Linux here; Windows and macOS through CI's `other-platforms` job (build every push it is planned for, tests in the extended tier) — see CI below |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, cargo-deny 0.22.3, Python 3.13.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check` | Pass |
| `cargo clippy --locked --all-targets -p ide-editor-view -p ide-workbench -- -D warnings` | Pass |
| `cargo test --locked -p ide-editor-view -p ide-workbench` | 26 pass |
| `cargo test --workspace --locked` | 927 pass, 27 ignored (with the NF-R1 allow-list; without it the ADR 0050 dependency test fails on `ide-workbench`) |
| `cargo deny --config deny.toml check` | Pass (warnings above) |
| `cd tools/ci && python3 -m unittest test_selection` | 29 pass |
| `cd docs && npm ci && npm run build` | Pass |

### Measurements

None in this package: the crates are moved, not changed. The experiment's VM-only figures stay in the Stage C ledger and are not product measurements (PV-2).

### Parity lines closed

None (no view changed). The typing-vector line of "Editing" is carried by the ported test.

### Limitations and unverified behaviour

- The parity list is generated by pattern matching over the WebView sources. Strings built at run time (for example `Install ${tool}…`) appear in template form; empty and error states that do not use the `empty`, `error` or `notice` classes are not listed and are added by the package that ports each view. It is **provisional** until re-generated at the 013E freeze commit and reviewed.
- The editor view's tests depend on system fonts with Hebrew, Arabic, CJK and emoji coverage. Linux CI runners without them could fail; this is checked in CI, not assumed.

## NF-002: Editor view text correctness

Lines longer than 4,096 bytes are still laid out in pieces of about 2,048 bytes. The pieces now shape, order and wrap as the unbroken line does. The four limits the experiment recorded are closed, with the exceptions listed under limitations. How it works and its bounds: [native frontend structure, long lines](../architecture/native-frontend.md#long-lines).

### Changed files

- `crates/ide-editor-view/src/layout.rs`: a piece is laid out inside a `Context`. Before it come direction controls and stand-ins for the bidi context, then 32 bytes of the line. After it come 32 bytes of the line (without wrap) and stand-ins for what follows. Only the piece's own clusters are drawn, hit or measured. With wrap, the text before the piece gets a row of its own, and the piece keeps whole rows up to a cut. The width scan is one pass over the runs; it was quadratic, through Parley's `Cluster::visual_offset`. Word steps are bounded (`visual_word`), because Parley's `next_visual_word` can loop forever on some mixed-direction text, which the fuzz test found.
- `crates/ide-editor-view/src/view.rs`: `Scan` carries the explicit stack (X1 to X8, with real embedding levels and overflow) and, per level, the isolating run sequence state that later text depends on (`Seq`: open brackets for N0, the last strong character and number for W2, W7 and N1, and sos after an embedding). `suffix` writes what the rest of the line means at a piece's end. Paragraph direction is decided over the whole line (P2, P3), stopping at the first strong character. U+2068 is decided by its own content up to its U+2069. Borders without wrap are placed at grapheme boundaries next to paragraph-level characters, from 256-byte blocks analysed with the same context. With wrap, borders are row starts, laid out in sequence. The scroll anchor keeps the top row in place while estimates are replaced. Caret placement at a wrapped piece's first byte follows the unbroken line.
- `crates/ide-editor-view/src/lib.rs`: `Source::scan` lends text without copying it, and the default reads 16 KiB chunks. `crates/ide-editor-view/src/testing.rs` and `crates/ide-workbench/src/doc.rs` (rope chunks) implement it.
- `crates/ide-editor-view/tests/text_correctness.rs` (new), `tests/features.rs`, `tests/long_lines.rs`. The counting sources forward `scan`: scans are not counted as reads. Copy bounds are still asserted.
- `crates/ide-editor-view/examples/long_line_cost.rs` (new): frame costs on long lines.
- `tools/ci/test-tiers.toml`: `text_correctness` in the fast tier. `.github/workflows/ci.yml`: a 5-minute fuzz step in the extended job.
- `next-impl/native-frontend/002-editor-view-text-correctness.md` deleted.

### Decisions

- **Context, not window ranking.** The experiment ranked candidate borders by shaping trials in a 256-byte window. A piece is now shaped with its neighbours present and keeps its own clusters, so a joined run of any length keeps its letter forms. Without wrap, borders still sit next to paragraph-level characters, so that no reordered run is split. A run above the paragraph's level longer than 16,384 bytes (`MAX_RUN`) is cut. That is a stated limit.
- **Stand-ins for distant context.** The bidi algorithm looks arbitrarily far both ways (brackets, isolates, the next strong character). A piece gets that context as a few characters of the same bidi class. Each open bracket comes with the directions it encloses, along with the last strong character and number per level, the controls and the first strong characters after each control or bracket ahead. Lookahead is bounded at 65,536 bytes and 1,024 stand-ins. Past that the end of the line is assumed (stated).
- **Soft wrap reads more than it keeps.** A wrapped piece reads 1.5 pieces and keeps the rows that start up to one piece in, so the next piece starts where a row starts. A row longer than that read is read again, twice as long each time, up to 16,384 bytes. A row with no break opportunity in that is cut at a character boundary (stated).
- **Cost:** soft wrap reads and shapes about 1.5 times the text it shows, and each piece is laid out after the one before it. Without wrap, a scan of the line runs once per revision for direction state, with no copy. Measured below.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Shaping with context: no border changes a glyph for any run length | `a_joined_run_longer_than_any_window_keeps_its_letter_forms` (failed with the experiment's code: letter forms changed) |
| Direction state carried across borders | `explicit_direction_controls_are_carried_across_borders` (failed before) |
| Line direction by the paragraph rule over the whole line | `line_direction_follows_the_first_strong_character_anywhere_in_the_line` (failed before: decided from the first 1,024 bytes) |
| Continuous soft wrap, stable row count | `soft_wrap_runs_on_across_borders`, `the_row_count_of_a_wrapped_line_is_stable_once_laid_out` (both failed before) |
| Scroll position stable as estimates are replaced | `scrolling_through_a_wrapped_long_line_does_not_jump_when_rows_are_measured` (failed before) |
| Grapheme-correct caret, selection and deletion | `long_grapheme_clusters_move_and_delete_as_one` (emoji sequences, flags, keycaps, combining marks, variation selectors; a cluster longer than the old window) |
| Property test: any split matches the unbroken line, generated mixed-script text | `any_split_of_generated_text_matches_the_unbroken_line` (24 seeds), `any_split_of_generated_text_wraps_like_the_unbroken_line` (12 seeds); `SORITE_TEXT_SEEDS` raises the count. See limitations for a 300-seed run |
| Fuzzing: arbitrary bytes through layout, paint, hit-testing, caret movement, editing and the accessibility window | `arbitrary_text_never_panics`; extended tier runs it for 5 minutes (`SORITE_FUZZ_SECONDS`). It found a hang (Parley word steps), fixed above. The hanging input was not kept, so no separate regression case exists; the fuzz test covers it |
| Read and cache bounds still hold | `long_lines` (bytes copied per frame, cache sizes), `features` |
| No toolkit, no `ide-core` | Unchanged dependencies (`cargo tree -p ide-editor-view -e normal`) |
| Typing vectors, property tests | `ide-workbench` `editing`: 1,232 vectors, view/core property test, multi-caret transaction pass |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check` | Pass |
| `cargo clippy --locked --all-targets -p ide-editor-view -p ide-workbench -- -D warnings` | Pass |
| `cargo test --locked -p ide-editor-view -p ide-workbench` | 36 pass (complex text 6, features 6, long lines 6, retained 1, text correctness 10, workbench 4, editing 3) |
| `SORITE_FUZZ_SECONDS=120 cargo test --release -p ide-editor-view --test text_correctness arbitrary_text_never_panics` | Pass (120 s) |
| `SORITE_TEXT_SEEDS=300 cargo test --release -p ide-editor-view --test text_correctness any_split` | Without wrap 300 of 300 pass; with wrap 295 of 300 (seeds 48, 196, 205, 268, 289 differ; see limitations) |
| `cargo test --workspace --locked` | See CI |

### Measurements

Virtual machine (cloud container, no display, software only; layout and paint into a scene, no presentation). `cargo run --release -p ide-editor-view --example long_line_cost`. View 1,200 × 800 px, 15 px font, one line. Medians of 5 runs, in milliseconds. "Before" is the NF-001 commit (11efb12) with the same example.

| Line | Wrap | First frame before / after | Frame after an edit before / after | Scroll frame before / after |
|---|---|---|---|---|
| 100,000 chars ASCII code | no | 2.01 / 2.05 | 0.88 / 0.96 | 0.01 / 0.04 |
| 100,000 chars mixed Hebrew, Arabic, digits | no | 3.79 / 3.73 | 1.28 / 1.32 | 0.01 / 0.05 |
| 1.8 MB ASCII code | no | 2.02 / 2.08 | 0.94 / 1.08 | 0.04 / 0.07 |
| 100,000 chars ASCII code | yes | 3.58 / 4.00 | 2.52 / 2.95 | 0.85 / 1.18 |
| 100,000 chars mixed | yes | 6.81 / 9.07 | 4.66 / 6.24 | 1.91 / 3.51 |
| 1.8 MB ASCII code | yes | 4.16 / 4.23 | 2.67 / 3.33 | 0.95 / 1.37 |

The 1.8 MB line costs about the same as the 100,000-character one: work follows what is shown, not the line's length, apart from the one scan per revision. Wrapped mixed-direction text costs most: about 1.5 times the text is shaped, with more context.

### Parity lines closed

None (the native application does not use the view yet: NF-003).

### Limitations and unverified behaviour

- **Open defect, wrapped mixed-direction rows:** in a 300-seed run of generated text with many nested direction controls, 5 wrapped lines break one row differently from the unbroken line (a row ends a word earlier). Unwrapped lines all match. The cause is not yet found: a row's width differs when the stand-ins after the piece are present. This is a production requirement and stays open (not an accepted gap). Ordinary text, and the 12 seeds of the default test, match.
- Caret positions next to invisible format characters (direction controls, joiners) at row ends can differ from the unbroken line by a row end versus the next row start. Glyphs match.
- Stated bounds: context 32 bytes, lookahead 65,536 bytes and 1,024 stand-ins, a reordered run longer than 16,384 bytes is cut, a wrapped row longer than 16,384 bytes without a break opportunity is cut, at most 63 open brackets per level (as UAX #9), embedding depth 125.
- The bidi stand-ins approximate two rare cases: an empty embedding (UAX #9 X9 removes it, so no new level run starts), and the start of a sequence (sos) where a lower level follows a higher one.
- Fonts: as PV-1 (Linux system fonts only so far).

## Test inventory

The WebView frontend's tests at the NF-001 commit, by group, with the package that ports each one. Counts are generated (see the full list at the end of the [parity list](#parity-list)). Rule 10 of the specification applies: a test is ported, replaced by a native test of the same behaviour, or its removal is justified here.

| Group | Files (cases) | Ported by |
|---|---|---|
| Typing rules | `conveniences.test.ts`, `src-tauri/tests/typing_vectors.rs`, `typing-vectors.json` | **NF-001** (1,232 vectors through the view and the core, `ide-workbench` test `editing`) |
| Editor behaviour | `sync`, `highlight`, `snippets`, `sticky`, `semantics`, `lifecycle` (Vitest); `src-tauri/tests/editing.rs`, `documents.rs`, `disk.rs` | NF-013 (editing), NF-014 (language features), NF-024 (external changes) |
| Caret blink | `blink.test.ts` | NF-004 |
| Workbench layout, tabs, commands | `dock`, `tabsModel`, `workbench`, `roots` (Vitest); `src-tauri/tests/workbench.rs`, `roots.rs` | NF-007 (model), NF-011 (shell) |
| Explorer, files, history | `explorer`, `fileNames`, `history`; `src-tauri/tests/files.rs`, `history.rs` | NF-012 |
| Search, problems, symbols | `problems`; `src-tauri/tests/search.rs`; `session-host/src/search.rs` | NF-015 |
| Language services | `languageStatus`; `src-tauri/tests/language.rs`; `session-host/src/semantics.rs` | NF-014 (language status: NF-023) |
| Tasks and terminal | `tasks`, `terminal`; `src-tauri/tests/tasks.rs`, `terminal.rs` | NF-016 |
| Debugger | `debug`; `src-tauri/tests/debug.rs` | NF-017 |
| Version control | `vcs`, `vcsHistory`, `vcsOps`, `diff`, `merge`; `src-tauri/tests/vcs.rs` | NF-019 |
| AI | `ai`; `src-tauri/tests/ai.rs` | NF-020 |
| Markdown preview, sandbox | `markdownPreviewModel`; `src-tauri/src/sandbox.rs`, `src-tauri/tests/capabilities.rs`; script `sandbox_check.py` | NF-021 (preview host), NF-025 (review) |
| Extensions | `src-tauri/tests/extensions.rs` | NF-022 |
| Appearance, toolchains | `appearance`, `toolchains`; `src-tauri/tests/appearance.rs`, `toolchains.rs` | NF-023 |
| Dialogs, owner failure, recovery | `src-tauri/tests/owner.rs`, `src-tauri/src/app.rs`; script `dialog_check.py` | NF-024 |
| Polyglot acceptance | `src-tauri/tests/acceptance.rs` (real tools, opt-in) | NF-018 (daily editing), NF-026 (parity) |
| Bridge, transport, page refresh, contract, renderer policy | `protocol`, `transport`, `refresh`; `src-tauri/tests/ipc_fuzz.rs`; `src-tauri/src/contract.rs`, `renderer.rs` | **Not carried over**: the page bridge, its fuzzing, the replica reconciliation and the main-window renderer policy do not exist in the native application (specification, "Not carried over"). Bounded requests and the session-failure behaviour they protect are re-tested where they live in the native app (NF-008, NF-024) |
| Accessibility scripts | `a11y-browser.mjs`, `a11y_tree_check.py` | NF-005 |
| Input scripts | `input_check.py`, `keyboard_ime_check.py` | NF-006 |
| Measurement scripts | `idle_cpu`, `memory_cycles`, `startup_breakdown`, `workloads`, `workloads_table`, `native_bench`, `points`, `compare`, `app_log`, `cleanup_check` | NF-009 |
| Self-test, compatibility report | `selftest.py`, `compat.py`, `compat-browser.mjs` | NF-009 (harness), NF-027 (verification) |
| Packaging | `package_dev_build.py`, `notices.py` | NF-010 (checkpoint builds), NF-027 |

## Parity list

:::warning[Provisional]

Generated by `python3 tools/native-frontend/parity_list.py` from the WebView workbench at the NF-001 commit. It becomes the parity baseline when re-generated at the Phase 3 013E freeze commit and reviewed. Each line is closed in the package that ports its area, by a native test or a recorded manual check.

:::

The areas of the specification's [parity table](./native-frontend-migration.md#feature-parity) map onto these lines; unattended-mode behaviour is one rule for every line: a confirmation or chooser in an unattended run is refused, never answered (WebView host `app.rs`, `ask`), and the native application keeps that rule (NF-024).

### Commands of the core's registry

| Id | Title | Category | Default shortcut | Listed in | Needs | Trust |
|---|---|---|---|---|---|---|
| `file.new` | New File | File | Ctrl+N | Palette, MainMenu, ExplorerContext | Workspace |  |
| `file.openFolder` | Open Folder… | File | Ctrl+O | Palette, MainMenu |  |  |
| `file.save` | Save | File | Ctrl+S | Palette, MainMenu, TabContext, Toolbar | Editor |  |
| `file.saveAll` | Save All | File | Ctrl+Alt+S | Palette, MainMenu |  |  |
| `file.saveAs` | Save As… | File | Ctrl+Shift+S | Palette, MainMenu | Editor |  |
| `file.close` | Close Editor | File | Ctrl+W | Palette, MainMenu, TabContext | Editor |  |
| `file.rename` | Rename File… | File |  | Palette, MainMenu, ExplorerContext | Workspace |  |
| `file.delete` | Delete File… | File |  | Palette, MainMenu, ExplorerContext | Workspace |  |
| `file.recover` | Recover Unsaved Changes… | File |  | Palette, MainMenu |  |  |
| `edit.undo` | Undo | Edit | Ctrl+Z | Palette, MainMenu | Editor |  |
| `edit.redo` | Redo | Edit | Ctrl+Shift+Z | Palette, MainMenu | Editor |  |
| `edit.undoLastChangeSet` | Undo Last Multi-File Change | Edit |  | Palette, MainMenu |  |  |
| `edit.selectAll` | Select All | Edit | Ctrl+A | Palette, MainMenu | Editor |  |
| `edit.find` | Find | Edit | Ctrl+F | Palette, MainMenu | Editor |  |
| `edit.replace` | Replace | Edit | Ctrl+H | Palette, MainMenu | Editor |  |
| `search.findInFiles` | Find in Files | Search | Ctrl+Shift+F | Palette, MainMenu | Workspace |  |
| `go.quickOpen` | Go to File… | Go | Ctrl+P | Palette, MainMenu | Workspace |  |
| `go.toLine` | Go to Line… | Go | Ctrl+G | Palette, MainMenu | Editor |  |
| `app.nextTab` | Next Editor | View | Ctrl+Tab | Palette, MainMenu |  |  |
| `app.previousTab` | Previous Editor | View | Ctrl+Shift+Tab | Palette, MainMenu |  |  |
| `view.toggleTheme` | Toggle Light/Dark Theme | View |  | Palette, MainMenu |  |  |
| `view.commandPalette` | Command Palette | View | Ctrl+Shift+P | Palette, MainMenu |  |  |
| `view.toggleProblems` | Toggle Problems Panel | View | Ctrl+Shift+M | Palette, MainMenu |  |  |
| `workspace.trust` | Trust This Workspace | Workspace |  | Palette, MainMenu | Workspace |  |
| `workspace.restrict` | Restrict This Workspace | Workspace |  | Palette, MainMenu | Workspace |  |
| `workspace.allowSharing` | Allow Sharing This Folder with AI | Workspace |  | Palette, MainMenu | Workspace |  |
| `workspace.denySharing` | Turn Off Sharing This Folder with AI | Workspace |  | Palette, MainMenu | Workspace |  |
| `editor.triggerSuggest` | Trigger Suggestions | Language | Ctrl+Space | Palette, MainMenu | Editor |  |
| `editor.signatureHelp` | Show Parameter Hints | Language | Ctrl+Shift+Space | Palette, MainMenu | Editor |  |
| `editor.showHover` | Show Hover | Language | Ctrl+K | Palette, MainMenu | Editor |  |
| `language.gotoDefinition` | Go to Definition | Language | F12 | Palette, MainMenu, EditorContext | Editor |  |
| `language.findReferences` | Find References | Language | Shift+F12 | Palette, MainMenu, EditorContext | Editor |  |
| `language.goToImplementations` | Go to Implementations | Language |  | Palette, MainMenu, EditorContext | Editor |  |
| `language.showIncomingCalls` | Show Incoming Calls | Language |  | Palette, MainMenu, EditorContext | Editor |  |
| `language.showOutgoingCalls` | Show Outgoing Calls | Language |  | Palette, MainMenu | Editor |  |
| `language.showSupertypes` | Show Supertypes | Language |  | Palette, MainMenu | Editor |  |
| `language.showSubtypes` | Show Subtypes | Language |  | Palette, MainMenu | Editor |  |
| `language.renameSymbol` | Rename Symbol… | Language | F2 | Palette, MainMenu, EditorContext | Editor |  |
| `language.formatDocument` | Format Document | Language | Shift+Alt+F | Palette, MainMenu, EditorContext | Editor |  |
| `language.formatSelection` | Format Selection | Language |  | Palette, MainMenu | Editor, Editor, Selection |  |
| `language.quickFix` | Quick Fix… | Language | Ctrl+Period | Palette, MainMenu, EditorContext | Editor |  |
| `language.refactor` | Refactor… | Language |  | Palette, MainMenu | Editor |  |
| `language.extract` | Extract… | Language |  | Palette, MainMenu | Editor |  |
| `language.move` | Move… | Language |  | Palette, MainMenu | Editor |  |
| `language.organizeImports` | Organize Imports | Language |  | Palette, MainMenu | Editor |  |
| `language.removeUnusedImports` | Remove Unused Imports | Language |  | Palette, MainMenu | Editor |  |
| `language.fixAll` | Fix All | Language |  | Palette, MainMenu | Editor |  |
| `language.restartServers` | Restart Language Servers | Language |  | Palette, MainMenu | Workspace |  |
| `tasks.runTask` | Run Task… | Run |  | Palette, MainMenu | Workspace, Trusted | yes |
| `tasks.build` | Run Build Task | Run | Ctrl+Shift+B | Palette, MainMenu, Toolbar | Workspace, Trusted | yes |
| `tasks.test` | Run Test Task | Run |  | Palette, MainMenu | Workspace, Trusted | yes |
| `tasks.configure` | Configure Tasks… | Run |  | Palette, MainMenu | Workspace |  |
| `view.toggleTasks` | Toggle Tasks Panel | View | Ctrl+Shift+U | Palette, MainMenu | Workspace |  |
| `terminal.new` | New Terminal | Terminal | Ctrl+Shift+Backtick | Palette, MainMenu | Workspace, Trusted | yes |
| `debug.startOrContinue` | Start or Continue Debugging | Debug | F5 | Palette, MainMenu, Toolbar | Workspace, Trusted | yes |
| `debug.stop` | Stop Debugging | Debug | Shift+F5 | Palette, MainMenu |  |  |
| `debug.pause` | Pause | Debug | F6 | Palette, MainMenu |  |  |
| `debug.stepOver` | Step Over | Debug | F10 | Palette, MainMenu |  |  |
| `debug.stepInto` | Step Into | Debug | F11 | Palette, MainMenu |  |  |
| `debug.stepOut` | Step Out | Debug | Shift+F11 | Palette, MainMenu |  |  |
| `debug.toggleBreakpoint` | Toggle Breakpoint | Debug | F9 | Palette, MainMenu | Editor |  |
| `view.toggleDebug` | Toggle Debug Panel | View | Ctrl+Shift+D | Palette, MainMenu | Workspace |  |
| `view.focusEditor` | Focus Editor | View | Ctrl+1 | Palette, MainMenu |  |  |
| `ai.explainSelection` | AI: Explain Selection | AI |  | Palette, MainMenu, EditorContext | Editor, Selection |  |
| `ai.toggleChat` | AI: Toggle Chat | AI | Ctrl+Shift+I | Palette, MainMenu |  |  |
| `ai.inlineSuggest` | AI: Inline Suggestion | AI | Alt+Backslash | Palette, MainMenu | Editor |  |
| `ai.allowInline` | AI: Allow Inline Suggestions in This Folder… | AI |  | Palette, MainMenu |  |  |
| `ai.stopInline` | AI: Stop Inline Suggestions | AI |  | Palette, MainMenu |  |  |
| `ai.editSelection` | AI: Edit Selection… | AI |  | Palette, MainMenu, EditorContext | Editor, Selection |  |
| `ai.explainSymbol` | AI: Explain Symbol | AI |  | Palette, MainMenu | Editor |  |
| `ai.explainDiagnostic` | AI: Explain Diagnostics | AI |  | Palette, MainMenu |  |  |
| `ai.suggestFix` | AI: Suggest Fix | AI |  | Palette, MainMenu |  |  |
| `ai.generateTests` | AI: Generate Tests | AI |  | Palette, MainMenu | Editor |  |
| `ai.reviewChanges` | AI: Review Changes | AI |  | Palette, MainMenu |  |  |
| `ai.explainBuildFailure` | AI: Explain Build Failure | AI |  | Palette, MainMenu |  |  |
| `ai.explainTestFailure` | AI: Explain Test Failure | AI |  | Palette, MainMenu |  |  |
| `ai.explainDebuggerState` | AI: Explain Debugger State | AI |  | Palette, MainMenu |  |  |
| `ai.explainPrediction` | AI: Explain Prediction | AI |  | Palette, MainMenu |  |  |
| `ai.suggestDebugFix` | AI: Suggest Fix from Debugger | AI |  | Palette, MainMenu |  |  |
| `ai.allowDebuggerSharing` | AI: Allow Sharing Debugger State… | AI |  | Palette, MainMenu |  |  |
| `ai.stopDebuggerSharing` | AI: Stop Sharing Debugger State | AI |  | Palette, MainMenu |  |  |
| `ai.toggleAgent` | AI: Toggle Agent | AI |  | Palette, MainMenu |  |  |
| `extensions.manage` | Manage Extensions | Extensions |  | Palette, MainMenu |  |  |

### Commands of the WebView page

| Id | Title | Category |
|---|---|---|
| `view.splitEditor` | Split Editor | View |
| `file.compareWithSaved` | Compare with Saved | File |
| `view.selectTheme` | Select Color Theme | View |
| `go.workspaceSymbol` | Go to Symbol in Workspace… | Go |
| `workspace.addFolder` | Add Folder to Workspace… | Workspace |
| `workspace.openFile` | Open Workspace… | Workspace |
| `workspace.saveAs` | Save Workspace As… | Workspace |
| `view.localHistory` | Show Local History | View |
| `view.toolchains` | Show Development Environment | View |
| `view.outline` | Show Outline | View |
| `markdown.preview` | Open Markdown Preview | View |
| `view.toggleStickyScroll` | Toggle Sticky Scroll | View |
| `schema.download` | Download Schema for This File | File |
| `editor.surroundWith` | Surround With Template… | Edit |
| `vcs.refresh` | Refresh Version Control | Version Control |
| `view.toggleLeftSideBar` | Toggle Left Side Bar | View |
| `view.toggleRightSideBar` | Toggle Right Side Bar | View |
| `view.togglePanel` | Toggle Bottom Panel | View |
| `view.distractionFree` | Toggle Distraction-Free Mode | View |
| `view.resetLayout` | Reset Layout | View |
| `view.reopenClosedEditor` | Reopen Closed Editor | View |
| `view.togglePinEditor` | Pin or Unpin Editor | View |
| `editor.duplicateLine` | Duplicate Line | Edit |
| `editor.moveLineUp` | Move Line Up | Edit |
| `editor.moveLineDown` | Move Line Down | Edit |
| `editor.deleteLine` | Delete Line | Edit |
| `vcs.operations` | Version Control Operations… | Version Control |
| `vcs.history` | Show Repository History | Version Control |
| `vcs.fileHistory` | Show File History | Version Control |
| `vcs.annotate` | Toggle Line Annotations (Blame) | Version Control |
| `vcs.merge` | Open in Merge Editor | Version Control |
| `vcs.nextConflict` | Go to Next Conflict | Version Control |
| `vcs.previousConflict` | Go to Previous Conflict | Version Control |
| `vcs.openChanges` | Open Changes | Version Control |
| `vcs.compareWithRevision` | Compare with Revision… | Version Control |
| `vcs.nextChange` | Go to Next Change | Version Control |
| `vcs.previousChange` | Go to Previous Change | Version Control |

### Views and components

| File | What it is |
|---|---|
| `apps/desktop-web/src/workbench/AiPanel.tsx` | The AI view: chat (ask or propose edits, attachments, streaming answers, cancel and retry) and the agent. |
| `apps/desktop-web/src/workbench/AiPreview.tsx` | The exact request an AI action would send, shown before anything leaves the machine. |
| `apps/desktop-web/src/workbench/App.tsx` | The workbench shell (task 006): toolbar, activity bar, resizable sidebar, editor tabs, resizable bottom panel and status bar. |
| `apps/desktop-web/src/workbench/CommandPalette.tsx` | The command palette: every command the workbench or the core can run now, from the core's registry, filtered as you type (all words must match the title or id, in any order). |
| `apps/desktop-web/src/workbench/ContextMenu.tsx` | A small context menu: opens at the pointer (or under the focused element for the keyboard's menu key), moves with the arrow keys, runs with Enter and closes with Escape or a click elsewhere. |
| `apps/desktop-web/src/workbench/DebugPanel.tsx` | The Debug view: what can be debugged, the session's controls and state, the call stack, variables, watches, the debug console and predictions. |
| `apps/desktop-web/src/workbench/DiffView.tsx` | Read-only comparisons, side by side or unified. |
| `apps/desktop-web/src/workbench/Explorer.tsx` | The explorer: the core's file tree, read one folder at a time when it is expanded (`list_folder`). |
| `apps/desktop-web/src/workbench/Extensions.tsx` | Extension management, as in the egui app: the installed extensions with an enable switch (persisted; contributions are rebuilt by the core). |
| `apps/desktop-web/src/workbench/FindBar.tsx` | Find and replace in the active document, through the core's search (the same matching as the egui editor). |
| `apps/desktop-web/src/workbench/HistoryPanel.tsx` | Local history and recent file operations (Phase 3 task 004). |
| `apps/desktop-web/src/workbench/Locations.tsx` | Definitions and references from the core's language services. |
| `apps/desktop-web/src/workbench/MarkdownPreview.tsx` | The Markdown preview view: the active Markdown document rendered by the core as inert HTML (no script, nothing fetched), kept in step with the editor. |
| `apps/desktop-web/src/workbench/MergePane.tsx` | The three-way merge editor's pane: the provider-labelled sides above the file's own editor, which is the editable result. |
| `apps/desktop-web/src/workbench/Outline.tsx` | The outline view and the breadcrumbs above the editor. |
| `apps/desktop-web/src/workbench/Problems.tsx` | The Problems panel: the folder's diagnostics from the core, most severe files first. |
| `apps/desktop-web/src/workbench/Prompts.tsx` | Questions about unsaved changes and the conflict comparison, shown as banners in the workbench. |
| `apps/desktop-web/src/workbench/QuickOpen.tsx` | Go to File (Ctrl+P): the core's quick-open list, ranked by the core's fuzzy match as you type. |
| `apps/desktop-web/src/workbench/Review.tsx` | Review a change a language server proposed (a code action's edit) before anything is written. |
| `apps/desktop-web/src/workbench/SearchView.tsx` | Find in Files (Ctrl+Shift+F): the core searches the folders in the background with the shared ignore rules and limits, unsaved edits as edited; results stream in and are asked again on `searchChanged`. |
| `apps/desktop-web/src/workbench/Splitter.tsx` | A resize handle between two areas: drag with the pointer, or focus it and use the arrow keys (16 px a step, Home/End for the limits). |
| `apps/desktop-web/src/workbench/TaskEditor.tsx` | The task editor: a new command, or changes to a task (its name, extra arguments, folder and environment). |
| `apps/desktop-web/src/workbench/TasksPanel.tsx` | The Tasks panel: the folder's tasks (from project discovery and the user's own commands), runs with their output, problems and test results, and the toolchain a project uses. |
| `apps/desktop-web/src/workbench/TerminalPanel.tsx` | The Terminal panel. |
| `apps/desktop-web/src/workbench/Toolchains.tsx` | Development Environment (Phase 3 tasks 013A–013D): what each project needs and what it resolves to, what discovery found, the user's overrides, and the tools Sorite can install. |
| `apps/desktop-web/src/workbench/VcsHistory.tsx` | Version control history (Phase 3 task 009): a repository's, folder's or file's revisions read a page at a time, with graph lanes when the provider draws them (Git), a filter, the selected revision's details and changed files (opened in the shared diff view), and a file annotated as it was in a revision. |
| `apps/desktop-web/src/workbench/VcsOperations.tsx` | Version control operations (Phase 3 task 008): pick an operation the provider offers, fill in its arguments (values come from the provider), review the core's plan, run it, and follow its progress. |

### Keys the page handles itself

| Where | Keys |
|---|---|
| `apps/desktop-web/src/workbench/AiPanel.tsx` | Enter |
| `apps/desktop-web/src/workbench/AiPreview.tsx` | Escape |
| `apps/desktop-web/src/workbench/App.tsx` | ContextMenu, F10 |
| `apps/desktop-web/src/workbench/CommandPalette.tsx` | ArrowDown, ArrowUp, Enter, Escape |
| `apps/desktop-web/src/workbench/ContextMenu.tsx` |  , ArrowDown, ArrowUp, Enter, Escape |
| `apps/desktop-web/src/workbench/DebugPanel.tsx` | Enter |
| `apps/desktop-web/src/workbench/DiffView.tsx` | Escape, F5 |
| `apps/desktop-web/src/workbench/Extensions.tsx` | Escape |
| `apps/desktop-web/src/workbench/FindBar.tsx` | Enter, Escape |
| `apps/desktop-web/src/workbench/Problems.tsx` | ContextMenu, F10 |
| `apps/desktop-web/src/workbench/QuickOpen.tsx` | ArrowDown, ArrowUp, Enter, Escape |
| `apps/desktop-web/src/workbench/Review.tsx` | Escape |
| `apps/desktop-web/src/workbench/Splitter.tsx` | End, Home |
| `apps/desktop-web/src/workbench/TaskEditor.tsx` | Escape |
| `apps/desktop-web/src/workbench/VcsHistory.tsx` | Enter, Escape |
| `apps/desktop-web/src/workbench/VcsOperations.tsx` | Enter, Escape |

### Prompts in the page

`close`, `reload`, `switch`, `quit`, `saveAs`, `create`, `rename`, `moveTo`, `delete`, `goToLine`, `compareRevision`, `aiInstruction`

### Native dialogs of the WebView host (confirmations and choosers)

| Where | Title |
|---|---|
| `apps/desktop-web/src-tauri/src/app.rs` | Confirm: Remove Tool |
| `apps/desktop-web/src-tauri/src/app.rs` | Confirm: Download Schema |
| `apps/desktop-web/src-tauri/src/app.rs` | Confirm: Send this request? |
| `apps/desktop-web/src-tauri/src/app.rs` | Confirm: Allow inline suggestions in this folder? |
| `apps/desktop-web/src-tauri/src/app.rs` | Confirm: Allow sharing debugger state with AI? |
| `apps/desktop-web/src-tauri/src/app.rs` | PickFolder: Open Folder |
| `apps/desktop-web/src-tauri/src/app.rs` | PickFolder: Add Folder to Workspace |
| `apps/desktop-web/src-tauri/src/app.rs` | PickFile: Open Workspace |
| `apps/desktop-web/src-tauri/src/app.rs` | SaveFile: Save Workspace As |
| `apps/desktop-web/src-tauri/src/app.rs` | PickFile: Choose \{tool\} |

### Trust, consent and approval texts in the page

| Where | Text |
|---|---|
| `apps/desktop-web/src/workbench/AiPanel.tsx` | Allow inline suggestions… |
| `apps/desktop-web/src/workbench/AiPanel.tsx` | Approve plan… |
| `apps/desktop-web/src/workbench/AiPanel.tsx` | Describe what the agent should do. It first proposes a plan; nothing from your workspace is sent until you approve it. Changes are proposals you review, and build or test tasks run only when you approve each one. |
| `apps/desktop-web/src/workbench/AiPanel.tsx` | It runs with your workspace trust. Its actual exit status and test results are reported back. |
| `apps/desktop-web/src/workbench/AiPanel.tsx` | Task approval |
| `apps/desktop-web/src/workbench/App.tsx` | Inline suggestions are allowed in this folder |
| `apps/desktop-web/src/workbench/Problems.tsx` | No problems. Language servers run only in a trusted folder. |

### Context-menu entries

| Where | Entry |
|---|---|
| `apps/desktop-web/src/workbench/App.tsx` | Install $\{issue.tool\}… |
| `apps/desktop-web/src/workbench/App.tsx` | Override… |
| `apps/desktop-web/src/workbench/App.tsx` | Open Development Environment |
| `apps/desktop-web/src/workbench/App.tsx` | Close |
| `apps/desktop-web/src/workbench/App.tsx` | Close Others |
| `apps/desktop-web/src/workbench/App.tsx` | Copy Path |
| `apps/desktop-web/src/workbench/App.tsx` | Add Folder to Workspace… |
| `apps/desktop-web/src/workbench/App.tsx` | Save Workspace As… |
| `apps/desktop-web/src/workbench/App.tsx` | New File… |
| `apps/desktop-web/src/workbench/App.tsx` | New Folder… |
| `apps/desktop-web/src/workbench/App.tsx` | Open |
| `apps/desktop-web/src/workbench/App.tsx` | New File… |
| `apps/desktop-web/src/workbench/App.tsx` | New Folder… |
| `apps/desktop-web/src/workbench/App.tsx` | Rename… |
| `apps/desktop-web/src/workbench/App.tsx` | Duplicate |
| `apps/desktop-web/src/workbench/App.tsx` | Move To… |
| `apps/desktop-web/src/workbench/App.tsx` | Copy To… |
| `apps/desktop-web/src/workbench/App.tsx` | Delete… |
| `apps/desktop-web/src/workbench/App.tsx` | Copy Path |
| `apps/desktop-web/src/workbench/App.tsx` | Open Changes |
| `apps/desktop-web/src/workbench/App.tsx` | Compare with Revision… |
| `apps/desktop-web/src/workbench/App.tsx` | Version Control… |
| `apps/desktop-web/src/workbench/App.tsx` | Open in Merge Editor |
| `apps/desktop-web/src/workbench/App.tsx` | Show History |
| `apps/desktop-web/src/workbench/App.tsx` | Why Is This Ignored? |
| `apps/desktop-web/src/workbench/App.tsx` | Ignore in Version Control |
| `apps/desktop-web/src/workbench/App.tsx` | Move to $\{DOCK_NAMES[d]\} |
| `apps/desktop-web/src/workbench/App.tsx` | Move Up |
| `apps/desktop-web/src/workbench/App.tsx` | Move Down |
| `apps/desktop-web/src/workbench/App.tsx` | Hide |
| `apps/desktop-web/src/workbench/roots.ts` | Restrict $\{root.label\} |
| `apps/desktop-web/src/workbench/roots.ts` | Trust $\{root.label\}… |
| `apps/desktop-web/src/workbench/roots.ts` | Turn Off Sharing |
| `apps/desktop-web/src/workbench/roots.ts` | Allow Sharing… |
| `apps/desktop-web/src/workbench/roots.ts` | Move Up |
| `apps/desktop-web/src/workbench/roots.ts` | Move Down |
| `apps/desktop-web/src/workbench/roots.ts` | Remove Folder from Workspace |

### Empty, error and notice states

| Where | Kind | Text |
|---|---|---|
| `apps/desktop-web/src/workbench/App.tsx` | empty | Open a file from the Explorer. |
| `apps/desktop-web/src/workbench/MarkdownPreview.tsx` | empty | Open a Markdown file to preview it. |
| `apps/desktop-web/src/workbench/MarkdownPreview.tsx` | empty | Only the start of this large file is shown. |
| `apps/desktop-web/src/workbench/Outline.tsx` | empty | No editor is open. |
| `apps/desktop-web/src/workbench/Outline.tsx` | empty | No outline: the file's language service has none, or is starting. |
| `apps/desktop-web/src/workbench/Outline.tsx` | empty | No symbols. |
| `apps/desktop-web/src/workbench/Outline.tsx` | empty | The outline is cut short: the file has too many symbols. |

### Test files

| File | Cases |
|---|---|
| `apps/desktop-web/tests/ai.test.ts` | 8 |
| `apps/desktop-web/tests/appearance.test.ts` | 14 |
| `apps/desktop-web/tests/blink.test.ts` | 2 |
| `apps/desktop-web/tests/conveniences.test.ts` | 1 |
| `apps/desktop-web/tests/debug.test.ts` | 9 |
| `apps/desktop-web/tests/diff.test.ts` | 6 |
| `apps/desktop-web/tests/dock.test.ts` | 6 |
| `apps/desktop-web/tests/explorer.test.ts` | 7 |
| `apps/desktop-web/tests/fileNames.test.ts` | 2 |
| `apps/desktop-web/tests/highlight.test.ts` | 3 |
| `apps/desktop-web/tests/history.test.ts` | 4 |
| `apps/desktop-web/tests/languageStatus.test.ts` | 7 |
| `apps/desktop-web/tests/lifecycle.test.ts` | 4 |
| `apps/desktop-web/tests/markdownPreviewModel.test.ts` | 3 |
| `apps/desktop-web/tests/merge.test.ts` | 5 |
| `apps/desktop-web/tests/problems.test.ts` | 2 |
| `apps/desktop-web/tests/protocol.test.ts` | 1 |
| `apps/desktop-web/tests/refresh.test.ts` | 5 |
| `apps/desktop-web/tests/roots.test.ts` | 4 |
| `apps/desktop-web/tests/semantics.test.ts` | 8 |
| `apps/desktop-web/tests/snippets.test.ts` | 3 |
| `apps/desktop-web/tests/sticky.test.ts` | 3 |
| `apps/desktop-web/tests/sync.test.ts` | 27 |
| `apps/desktop-web/tests/tabsModel.test.ts` | 3 |
| `apps/desktop-web/tests/tasks.test.ts` | 5 |
| `apps/desktop-web/tests/terminal.test.ts` | 4 |
| `apps/desktop-web/tests/toolchains.test.ts` | 9 |
| `apps/desktop-web/tests/transport.test.ts` | 11 |
| `apps/desktop-web/tests/vcs.test.ts` | 3 |
| `apps/desktop-web/tests/vcsHistory.test.ts` | 7 |
| `apps/desktop-web/tests/vcsOps.test.ts` | 5 |
| `apps/desktop-web/tests/workbench.test.ts` | 9 |
| `apps/desktop-web/src-tauri/tests/acceptance.rs` | 3 |
| `apps/desktop-web/src-tauri/tests/ai.rs` | 5 |
| `apps/desktop-web/src-tauri/tests/appearance.rs` | 2 |
| `apps/desktop-web/src-tauri/tests/capabilities.rs` | 2 |
| `apps/desktop-web/src-tauri/tests/debug.rs` | 1 |
| `apps/desktop-web/src-tauri/tests/disk.rs` | 1 |
| `apps/desktop-web/src-tauri/tests/documents.rs` | 15 |
| `apps/desktop-web/src-tauri/tests/editing.rs` | 2 |
| `apps/desktop-web/src-tauri/tests/extensions.rs` | 1 |
| `apps/desktop-web/src-tauri/tests/files.rs` | 2 |
| `apps/desktop-web/src-tauri/tests/history.rs` | 2 |
| `apps/desktop-web/src-tauri/tests/ipc_fuzz.rs` | 3 |
| `apps/desktop-web/src-tauri/tests/language.rs` | 8 |
| `apps/desktop-web/src-tauri/tests/owner.rs` | 7 |
| `apps/desktop-web/src-tauri/tests/roots.rs` | 4 |
| `apps/desktop-web/src-tauri/tests/search.rs` | 3 |
| `apps/desktop-web/src-tauri/tests/tasks.rs` | 4 |
| `apps/desktop-web/src-tauri/tests/terminal.rs` | 2 |
| `apps/desktop-web/src-tauri/tests/toolchains.rs` | 3 |
| `apps/desktop-web/src-tauri/tests/typing_vectors.rs` | 1 |
| `apps/desktop-web/src-tauri/tests/vcs.rs` | 7 |
| `apps/desktop-web/src-tauri/tests/workbench.rs` | 3 |
| `apps/desktop-web/src-tauri/src/app.rs` | 1 |
| `apps/desktop-web/src-tauri/src/contract.rs` | 3 |
| `apps/desktop-web/src-tauri/src/renderer.rs` | 7 |
| `apps/desktop-web/src-tauri/src/sandbox.rs` | 3 |
| `apps/desktop-web/session-host/src/search.rs` | 1 |
| `apps/desktop-web/session-host/src/semantics.rs` | 1 |
| `apps/desktop-web/scripts/a11y-browser.mjs` | script |
| `apps/desktop-web/scripts/a11y_tree_check.py` | script |
| `apps/desktop-web/scripts/app_log.py` | script |
| `apps/desktop-web/scripts/cleanup_check.py` | script |
| `apps/desktop-web/scripts/compare.py` | script |
| `apps/desktop-web/scripts/compat-browser.mjs` | script |
| `apps/desktop-web/scripts/compat.py` | script |
| `apps/desktop-web/scripts/dialog_check.py` | script |
| `apps/desktop-web/scripts/idle_cpu.py` | script |
| `apps/desktop-web/scripts/input_check.py` | script |
| `apps/desktop-web/scripts/keyboard_ime_check.py` | script |
| `apps/desktop-web/scripts/memory_cycles.py` | script |
| `apps/desktop-web/scripts/native_bench.py` | script |
| `apps/desktop-web/scripts/notices.py` | script |
| `apps/desktop-web/scripts/package_dev_build.py` | script |
| `apps/desktop-web/scripts/points.py` | script |
| `apps/desktop-web/scripts/sandbox_check.py` | script |
| `apps/desktop-web/scripts/selftest.py` | script |
| `apps/desktop-web/scripts/startup_breakdown.py` | script |
| `apps/desktop-web/scripts/workloads.py` | script |
| `apps/desktop-web/scripts/workloads_table.py` | script |
