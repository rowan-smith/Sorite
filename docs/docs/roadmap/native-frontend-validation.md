---
title: Native frontend validation
sidebar_label: Native frontend validation
---

# Native frontend validation

:::info[Checkpoint C (NF-026) presented; awaiting the owner]

Evidence for the [native frontend migration](./native-frontend-migration.md) ([ADR 0044](../adr/0044-native-workbench-and-editor.md)), queue `next-impl/native-frontend`. Approved as a coordinated parallel track beside Phase 3A Stage B on 2026-12-10. The WebView workbench stays the production default until the owner approves the switch (NF-027). A package is marked done only with the evidence in its section. Performance figures are advisory and never a CI, merge or release gate.

:::

| Package | Scope | Status |
|---|---|---|
| NF-001 | Promote the view and model crates; queue, ledger and CI | Done (limits listed) |
| NF-002 | Editor view text correctness | Done (open defect reduced at NF-026: 8 of 4,000 generated lines; limits listed) |
| NF-003 | The native application uses the editor view | Done (limits listed) |
| NF-004 | Rendering: presenters, renderer choice, retained surface, caret | Done (VM-only evidence, ADR 0045 proposed) |
| NF-005 | Accessibility foundation and document-relative text | Done (screen readers pending, PV-5) |
| NF-006 | Input: input methods, key maps, clipboard, drag and drop | Done (real input methods pending, PV-6) |
| NF-007 | Workbench model: views, docks, tabs, commands, menus, focus, core events | Done (NF-R3 (1) done; toolchain and output events pending PF-011) |
| NF-008 | Workspace service boundary and remote readiness | Done (exceptions listed) |
| NF-009 | Test and measurement harness; budget instrumentation | Done (external measurement X11 only, PV-7) |
| NF-010 | Checkpoint A | Approved by the owner 2026-12-11 (after the checkpoint CI fixes) |
| NF-011 | Shell: rails, docks, tabs, splits, status bar, palette, quick open, menus | Done (gaps and pending verification listed; ADR 0040 amendment proposed) |
| NF-012 | Explorer, file operations, local history | Done (real window pending, PV-9) |
| NF-013 | Editor features and multi-caret correctness | Done (real window pending, PV-3, PV-6) |
| NF-014 | Language features in the editor | Done (real window pending, PV-3, PV-6) |
| NF-015 | Search, problems, inspections, workspace symbols | Done (real window on Linux only; Windows and macOS pending, PV-3) |
| NF-016 | Terminal and tasks | Done (real window on Linux only; Windows and macOS pending, PV-3) |
| NF-017 | Debugger and prediction | Done (real window with debugpy on Linux only; Windows and macOS pending, PV-3) |
| NF-018 | Checkpoint B (daily editing) | Approved by the owner 2026-12-11 (extended CI green; pending verification listed) |
| NF-019 | Version control views | Done (real window on Linux only, PV-10) |
| NF-020 | AI views | Done (real window on Linux only, PV-11) |
| NF-021 | Preview host and Markdown preview | Done (Linux only; ADR 0084 proposed; PV-12) |
| NF-022 | Extension user interface | Done (panels on Linux only, PV-13) |
| NF-023 | Appearance, settings and development environment | Done (PV-14) |
| NF-024 | Dialogs, trust, external changes, recovery | Done |
| NF-025 | Security review | Done (self-review; S-4 and S-5 await the owner; PV-15) |
| NF-026 | Checkpoint C (parity) | Presented to the owner 2026-12-15; awaiting approval |
| NF-027 to NF-029 | Switch, disposition, hardening | Pending |

## Entry format

Each package section records changed files, decisions, a requirement-to-evidence trace, exact commands with tool versions and operating systems, measurements with their full conditions (display resolution, scale, refresh rate, renderer, workload, physical or virtual machine), parity lines closed, pending verification rows added or cleared, and limitations. Virtual-machine figures are labelled and never stand in for hardware.

## Pending verification

One row per claim that could not be verified where it should have been. Since 2026-12-17 no row blocks anything before the end of Phase 5: the owner switched the default without them and moved them to the final Phase 5 production qualification checkpoint ([FINAL-000](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-5-final/000-deferred-owner-hardware-verification.md), [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)). They stay open, deferred and not waived; VM and CI evidence never clears them. The "Blocks" column below records what each row blocked before that decision.

| Id | What | Why pending | Evidence so far | Needed | Blocks |
|---|---|---|---|---|---|
| PV-1 | The promoted editor view's shaping, bidirectional caret movement and emoji on Windows and macOS system fonts | No physical Windows or macOS machine | Tests pass on Linux (Ubuntu 24.04 container) and, since a41f6c9, on the Windows and macOS CI runners (extended run 48543393263) | A physical Windows 11 and macOS machine, `cargo test -p ide-editor-view` and a visual check of the `shot` example output | NF-027 |
| PV-3 | The application's editor with a real input method (IBus, Fcitx, Windows IME, macOS input sources) and a real screen reader (Orca, NVDA, Narrator, VoiceOver) | No physical machine or assistive technology here | Injected IME events and the AccessKit tree in the app's tests (NF-003); window check under Xvfb with the X keyboard | NF-005 and NF-006 scripts on physical machines with the named tools | NF-027 |
| PV-2 | Everything the feasibility ledgers measured on a virtual machine (memory, start-up, key-to-pixels, idle CPU) | No physical hardware | VM-only figures in [Stage C](./frontend-feasibility-stage-c.md) | The NF-009 harness on physical machines of the three platforms | NF-027 |
| PV-4 | The renderer defaults (glow on Linux, wgpu on Windows and macOS) and the caret's blink cost with a GPU | No physical hardware; no GPU in the VM | NF-004 measurements with software rendering only; Windows and macOS start-up in CI (runners) | `tools/native-frontend/measure_renderers.py` (or the NF-009 harness) on physical machines of the three platforms at 1080p and 4K | NF-027; reviewed at checkpoint A |
| PV-5 | Real screen readers with the native editor: NVDA and Narrator (Windows), VoiceOver (macOS), Orca (Linux); whether a moving text window is acceptable for large documents or a platform text provider is needed | No tester, physical machine or screen reader here | Platform trees read by `tools/native-frontend/a11y_tree_check.py` in CI (AT-SPI, UI Automation, AX); AccessKit consumer tests | The [screen-reader protocol](../testing/screen-reader-protocol.md) on each platform | NF-027; first run wanted at checkpoint A |
| PV-6 | Real input methods (Japanese, Pinyin, Korean), emoji pickers, dead keys and AltGr with the native editor on Windows, macOS, X11 (IBus, Fcitx) and Wayland | No tester or physical machine; only X11 under Xvfb here | Injected composition tests; `tools/native-frontend/keyboard_check.py` on X11 (dead key, AltGr, primary selection) | The [input-method protocol](../testing/input-method-protocol.md) on each platform | NF-027; first run wanted at checkpoint A |
| PV-7 | Start-up readiness and key-to-pixels measured from outside the process on Windows, macOS and Wayland | `xready` and `xlatency` use X11 screen capture and XTEST; no equivalent tool exists yet for the other systems | The app's own start-up and typing figures on all three CI systems (`kit.py --only self`); external figures on X11 under Xvfb | An external tool per system (or a high-speed camera on physical hardware), run with the kit | NF-027 |
| PV-8 | The native shell in a real window: docks, splitter drags, tab drag between groups, the picker, the status bar, at 100 %, 150 % (fractional) and 200 % scale | No physical machine; NF-011 was checked headless only (egui_kittest), with no real-window run | `shell_tests.rs` (10 tests) and the scene snapshots on the CI runners of the three systems; used in a real window on Linux under Xvfb at scale 1 at checkpoint B ([dogfooding script](#dogfooding-script-week-equivalent-by-hand)) | The [native measurement kit](../development/native-benchmarks.md#native-application-and-the-measurement-kit) and a manual pass on each system at the three scales | NF-027 |
| PV-9 | The native Explorer and Local History in a real window on the three systems: pointer and keyboard, file choosers for workspace folders, a large tree on real disks | No physical machine; NF-012 was checked headless only | `explorer_tests.rs` (7 tests) on the CI runners of the three systems; `explorer_scale` on the VM; used in a real window on Linux under Xvfb at checkpoint B | A manual pass on each system; `explorer_scale` on physical machines | NF-027 |
| PV-10 | The native version control views (NF-019) in a real window on Windows and macOS, at 150 % and 200 %, and with a screen reader: changes list, comparison and merge editors, history graph, line annotations, operation forms | No physical machine, tester or assistive technology; Linux under Xvfb only | kittest tests on three systems in CI (names, roles, keyboard); real-window screenshots on Linux | A person on each system, and NVDA, VoiceOver and Orca | NF-027 |
| PV-11 | The native AI window (NF-020) in a real window on Windows and macOS, at 150 % and 200 %, and with a screen reader: the conversation, the preview and approval dialogs, the review dialog, the agent's steps, inline suggestions | No physical machine, tester or assistive technology; Linux under Xvfb only, with a local fake provider | kittest tests on three systems in CI (names, roles, keyboard, slow and lost provider); real-window screenshots on Linux | A person on each system, and NVDA, VoiceOver and Orca, against a real provider | NF-027 |
| PV-12 | The native Markdown preview (NF-021) on Wayland (its own window), on Windows and macOS (isolated host, own window, since 2026-12-16; CI-runner evidence only), on physical hardware at 150 % and 200 %, and with a screen reader reading the page | No Wayland session, Windows or macOS arrangement, physical machine or assistive technology; Linux X11 under Xvfb only | Fake-host window tests on three systems in CI; the real host under Xvfb in CI; reclamation measured on a Linux VM | A Wayland desktop, a person on each system, and Orca, NVDA and VoiceOver | NF-027 |
| PV-13 | Extension web panels (NF-022) on Wayland, Windows and macOS, each passing the hostile-page test. On Windows and macOS panels are refused since 2026-12-16 (WebRTC escapes, ADR 0084 amendment; owner accepted the refusal as a deliberate limitation). **Still outstanding:** a reviewed containment mechanism that passes the hostile-content tests there, scheduled with Phase 4's executable extension runtime (P4-036); until then the refusal must show on hardware | No Windows or macOS host, Wayland session or physical machine; Linux X11 under Xvfb only | The real host with a hostile page under Xvfb in CI; fake-host tests of one process per extension on three systems | A Windows and a macOS host build, a Mac to verify the sandbox, and a Wayland desktop | NF-027 |
| PV-14 | The native Settings dialog (NF-023) in a real window on Windows and macOS, at 150 % and 200 %, and with a screen reader: categories, search, scopes, theme preview, environment pages, embedded extension settings | No physical machine, tester or assistive technology; Linux under Xvfb only | kittest tests on three systems in CI (names, roles, keyboard, contrast, scenes); real-window screenshots on Linux | A person on each system, and NVDA, VoiceOver and Orca | NF-027 |
| PV-15 | The native text, label and channel fuzz campaigns (NF-025) on Windows and macOS builds | The long campaigns run only on the Linux extended job | Fast-tier fuzz tests pass on three systems in CI; long campaigns on Linux | Long campaigns on Windows and macOS runners (no physical machine needed) | NF-027 |

## Requests for shared-crate changes

Changes the native frontend needs in crates owned by the Phase 3 queue (`ide-core` and below). Each is agreed with the Phase 3 owner before it lands.

| Id | Crate | Request | Needed by | State |
|---|---|---|---|---|
| NF-R1 | `ide-contracts` (test only) | The dependency test of ADR 0050 refuses any `ide-*` library that depends on `ide-core`. `ide-workbench` sits above the core by ADR 0044, with the applications. Add it to an explicit allow-list of frontend-layer crates in `tests/dependencies.rs`; the rule stays for everything below the core | NF-001 | Agreed with the Phase 3 owner; approved by the owner 2026-12-10 (only `ide-workbench`; any new entry needs the owner's approval). Done in NF-001 |
| NF-R3 | `ide-core` | Mark core invalidations the workbench model needs: (1) `DocumentClosed` when a document closes (`close_document`, a removed folder, a deleted file); the contract variant exists but nothing marks it. (2) An invalidation for toolchain discovery and installs. (3) One for output channels. Until then the workbench forgets tabs of documents it closed itself, and the Development Environment and Output views pull when shown (`events::WITHOUT_EVENTS`) | NF-007 (adapters), NF-016 and NF-023 (views) | Agreed 2026-12-10. (1) Done in the Phase 3 queue's PF-010 commit (a83e919): `close_document` marks it, and the workbench's own-close adapter is gone (`workbench_model` now requires the mark). (2) and (3) done in PF-011 (3603ee7: `Invalidation::Toolchains`, `Output { channel }`, `RegistryKind::OutputChannels`, contract version 1.1). Consumed in NF-011 (7bcf161); the pull-on-show adapters are removed. **Done** |
| NF-R12 | `ide-core`, `ide-text` | The core's typing rules (auto-indent, closing brackets and quotes, deleting a pair, comment continuation) applied at every selection in one transaction, one undo step, with the WebView editor's behaviour as the reference where it differs from the one-caret rule. Reference: `apps/desktop-web/tests/typing-vectors-multicaret.json` (generated from the WebView's code by `tools/native-frontend/multicaret_vectors.mjs`) | NF-013 | Landed 2026-12-11 (`phase3(fix)` 89f0a17: `Document::execute_each_with`, `Ide::set_selections`; merged here d0debca). The core's `typing_vectors.rs` checks the vector file with an allow-list of two deliberate differences |
| NF-R17 | `ide-terminal`, `ide-core` | The terminal screen snapshot carries the cells' colours and attributes, in runs per row with their bytes and cells | NF-016 | Landed 2026-12-11 (41b0c5a: `ScreenSnapshot.styles`, `StyleRun { bytes, cols, style: CellStyle }`, `TermColor`; rows built in the same pass and still equal vt100's text). No cursor shape: vt100 does not report it. Consumed in NF-016 (3670a52). **Done** |
| NF-R22 | `ide-core` | Write or remove one entry of a map setting (`[files] associations`, `[schemas] associations`) through the settings catalogue, with validation and the same invalidation | NF-023 (Languages page) | Requested 2026-12-15; not blocking: the page lists the associations and opens the settings file |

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

## NF-003: The native application uses the editor view

The egui application (`axiom`) now opens, edits, saves, splits and closes documents through the editor view and `ide-workbench`'s core adapter. Its own editor widget (`apps/desktop/src/editor.rs`) is deleted. How it fits together: [native frontend structure, editor in the application](../architecture/native-frontend.md#editor-in-the-application).

### Changed files

- `apps/desktop/src/editor_host.rs` (new): input to view actions, intents to the core, selections kept in step both ways, the application's decorations (`AppSource`), popups, the rest of an inline suggestion, hover, the scroll bar, AccessKit nodes and IME output.
- `apps/desktop/src/present.rs` (new): the presenter. One call draws a scene as one egui mesh over the glyph atlas texture.
- `apps/desktop/src/app.rs`: the host and per-document view state, a Split button in the tab bar (two panes), colours read again after core events. `ai_ui.rs`, `main.rs`, `Cargo.toml`: the new modules and dependencies. `apps/desktop/src/editor.rs`: deleted.
- `crates/ide-editor-view`: `LineDeco` gains `backgrounds`, `squiggles` and `strikes`; `Source::marks` gives a line tint and gutter marks (`Mark`, `MarkShape`). `View` gains `set_mark_columns`, `gutter_width`, `line_at`, `pos_at` and `point_of`, and draws the gutter background and the current line's number in the text colour. `Shared::set_colors`. Fix: where colours split a shaped run, each glyph is drawn once (NF-002's faster width pass drew every cluster of the run for each glyph run).
- `crates/ide-workbench/src/doc.rs`: the theme's syntax palette, a switch for diagnostics the host draws itself, `selection_state` and `push_selections`.
- Tests: `apps/desktop/src/editor_tests.rs` (new, 11 tests), two new tests in `crates/ide-editor-view/tests/features.rs`. `tools/ci/test_selection.py`: `axiom-desktop` now depends on the editor view.
- Docs: architecture page, ADR 0002 note, limitations, this section; raw data `data/native-frontend-nf003.json`.

### Decisions

- **The application keeps its own `Ide`.** `axiom` owns the core and many panels around it. It uses `ide-workbench`'s adapter (`doc`: `CoreSource`, `apply`, `apply_shared`, selection sync), which is what `Session` is built on, rather than moving the whole application into `Session`. The workbench shell that replaces the application's panels is NF-011.
- **The core stays the selection of record.** The old widget moved the caret through the core; the experiment kept moves in the view. A move is now sent to the core at once (one caret: `Ide::set_selection`; several: a replica update without changes). This keeps hover, completion, go to definition and every command that reads the caret correct. When something else moves the selections, the focused pane takes them in the next frame.
- **No core change.** Several carets reach the core through the existing replica API. Nothing was asked of the Phase 3 owner.
- **Colours after core events.** The application drops cached syntax colours whenever the core's poll returns events, as the experiment's session did. This is not a fingerprint; a typed invalidation for highlights does not exist yet (PF-004 lists document and language state as not yet marked).
- **No caret blink** (as the old widget): an idle editor draws nothing. NF-004 adds the bounded blink.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Open, edit, save, split, close through the view | `editor_tests`: typing, `split_panes_show_one_document_and_keep_their_own_carets`; existing `ui_tests` (open, save, close); window check: real X keyboard typed and saved (`xdotool`, Xvfb) |
| Typing vectors through the application's editor | `typing_vectors_pass_through_the_application_editor`: 1,232 of 1,232 (four option sets; `tabs` through `.editorconfig`) |
| Two views of one document | `ide-workbench` `editing` property test (two views, 6 seeds × 1,500 steps); the split test in the application |
| Selections, multi-caret, undo and redo through the core | `moves_reach_the_core_and_core_moves_reach_the_view`, `several_carets_type_as_one_undo_step` |
| Decorations: diagnostics, breakpoints, ghost text | `application_decorations_and_gutter_marks_are_drawn`, `a_click_in_the_gutter_sets_and_clears_a_breakpoint`; ghost text: `ghost_text_needs_the_opt_in_yields_to_completion_and_is_invalidated` (existing) |
| Syntax colours | `syntax_colours_arrive_after_opening`, `coloured_spans_draw_each_glyph_once` (both failed before their fixes; found in the window check) |
| Popups, hover, go to definition, find | Existing `ui_tests`: `semantic_features_through_the_real_ui`, `editing_workflows_through_the_real_ui` pass unchanged |
| Scroll and caret restore per tab | One view per document and pane, kept in the application's view state; `tabs`/`tabsrandom` workloads |
| IME and AccessKit from the experiment | `ime_preedit_is_inline_and_only_a_commit_reaches_the_document`, `a_cancelled_composition_leaves_no_trace`, `the_accessibility_tree_has_lines_caret_and_selection`, `assistive_technology_reaches_text_outside_the_viewport` |
| Existing tests unchanged in intent | 25 `ui_tests` pass with no assertion changed. The editor node is now a multi-line text input, so it needed explicit bounds (kittest clicked at a NaN point without them) |
| 900 K file and a 100,000-character line | `large_files_and_long_lines_are_edited`; `large` and `longline` workloads |
| One presenter call | `present::present`, called once per shown pane |
| A hidden view builds nothing | The split test counts scenes: one per shown pane per frame, two with a split, one after it closes. Inactive tabs build none |
| Bounds | Core decorations: per 64-line block and per line, for one frame. Syntax colours: 32 blocks per document. Accessibility: visible lines and 200 either side. Two panes at most. Layout and atlas caches as before |
| No synchronous wait on services | Hover, completion and signature help stay asynchronous core requests, as before |
| Old widget removed | `apps/desktop/src/editor.rs` deleted; nothing else draws text editing |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check` | Pass |
| `cargo clippy --locked --all-targets -p ide-editor-view -p ide-workbench -p axiom-desktop -- -D warnings` | Pass |
| `cargo test --locked -p ide-editor-view -p ide-workbench -p axiom-desktop` | All pass: `axiom` 36 (25 existing, 11 new) with 4 ignored; editor view 39; workbench 7 |
| `cargo test -p axiom-desktop -- --ignored` (real-tool acceptance) | Not run: needs `lldb-dap`, `csharp-ls`, Pyright and debugpy, not installed here. CI's real-toolchains job runs them on dispatch |
| `python3 -m unittest test_selection` (tools/ci) | Pass |
| Window check: release `axiom` under Xvfb, `xdotool` click, type, Ctrl+S | Text typed and saved; Hebrew, CJK and emoji drawn in order (the old widget drew Hebrew left to right) |
| `cd docs && npm run build` | Success |

### Measurements

Advisory. Virtual machine: cloud container, Xvfb 1920 × 1080 × 24 at scale 1, eframe 0.38 with glow on Mesa llvmpipe 25.2.8 (software GL), no physical display. Release builds of the old widget (7070d59) and the editor view (84afa95). Raw data: `data/native-frontend-nf003.json`.

Startup, idle memory and typing, both builds run in the same session, a 200-line Rust file:

| | Old widget | Editor view |
|---|---|---|
| First frame presented (median of 5) | 106.8 ms | 116.0 ms |
| Idle PSS after 10 s (2 runs) | 93.9, 93.7 MiB | 99.0, 98.8 MiB |
| Frames drawn in 10 s idle | 34, 36 | 8, 8 |
| Typing, application's frame time, median / p95 (3 runs × 200 keys) | 0.43 / 0.54 ms | 0.90 / 1.04 ms |
| Typing, eframe frame CPU incl. software GL, median / p95 | 1.56 / 2.09 ms | 1.95 / 2.43 ms |

Workloads (`apps/desktop-web/scripts/workloads.py --runs 3`, medians of step medians, old / new). Peak memory is not compared: the old build's runs were an hour earlier, and its idle PSS moved by 22 MiB between sessions on this VM.

| Workload | Passed | Steps (ms, old / new) |
|---|---|---|
| open50, open100 | 3/3, 3/3 | open 19.9 / 17.7, 19.1 / 17.4 |
| tabs, tabsrandom | 3/3, 3/3 | switch 8.6 / 7.6, 8.3 / 7.3 |
| cycles | 3/3 | open 18.1 / 15.2, close 7.2 / 6.9 |
| workspace | 3/3 | switch 5.7 / 5.2 |
| scroll | 3/3 | open 39.7 / 47.4, page 9.0 / 8.2 |
| large (900 KB) | 3/3 | open 54.0 / 62.3, type 9.7 / 8.1 |
| longline (1 MB line) | 3/3 | open 18.6 / 27.9, to end 7.9 / 13.9, type 7.3 / 13.6 |
| files: minified JS / JSON | 3/3 | type 8.2 / 18.6, 9.0 / 17.7 |
| files: log, lock, 50 MB, Unicode | 3/3 | type 11.1 / 8.4, 10.0 / 8.6, 10.2 / 8.4, 11.7 / 7.9 |
| terminal, ai | 3/3, 3/3 | flood 343 / 306, stream 278 / 260 |

Reading: ordinary editing, tab switches and scrolling cost the same or less. Startup is about 9 ms later and idle memory about 5 MiB higher (fonts and layout through Parley). Long single lines cost more to type at their end: 7 → 14 ms (1 MB line) and 8–9 → 18 ms (minified files). The old widget drew only the first 10,000 characters of a line, so its figure is not like for like. The likely cause, not yet profiled, is the direction scan the view repeats from the line start after each edit: it keeps no scan state from before the edited byte. This is recorded as an open item below.

### Parity lines closed

None in the parity list (it lists the WebView's commands and views). Behaviour gained against the old widget: several carets, split panes, complex-script shaping and right-to-left text, emoji, inline IME composition, and the editor's text exposed to assistive technology.

### Pending verification

PV-3 added (real input methods and screen readers with the application's editor).

### Limitations and unverified behaviour

- **Open item, long-line typing cost:** typing at the end of a 1 MB line costs about 14 ms per key on this VM, twice the old widget (which did not draw past 10,000 characters). Keeping direction scan state from before an edit should remove most of it. It is not yet done.
- Differences from the old widget: row height is 1.45 × the font size (was egui's row height). Fonts come from the system (JetBrains Mono, then the system monospace font), not egui's bundled fonts. Escape first clears a selection or extra carets, then leaves the editor. The scroll bar is the editor's own. Diagnostics are wavy lines made of short dashes.
- Inline AI suggestion: the first line is drawn in the text; further lines are an overlay box (as before).
- The 4 real-tool acceptance tests were not run here (tools not installed).
- The window check ran under Xvfb with software GL; nothing on physical hardware (PV-2, PV-3).
- NF-002's open defect (wrapped mixed-direction rows) is unchanged.

## NF-004: Rendering: presenters, renderer choice, retained surface, caret

The editor now draws through one presenter interface with two implementations. The window renderer is chosen before the window opens, with overrides and a fallback. The caret blinks for 10 s after input on a GPU and stays steady with software rendering. The decision is proposed as [ADR 0045](../adr/0045-initial-renderer-and-caret.md). How it works: [native rendering](../architecture/native-rendering.md).

### Changed files

- `apps/desktop/src/present.rs`: the `Presenter` trait, `Target`, `MeshPresenter` (the NF-003 mesh), `RetainedPresenter` (a `raster::Retained` surface per pane, damaged rectangles uploaded to a texture), and the tolerance test with a small reference rasteriser for egui meshes.
- `apps/desktop/src/renderer.rs` (new): `Choice`, `Backend`, `Platform`, `Gpu` probe (DRM render nodes, `/dev/dxg`), `decide` (command line, environment, settings, automatic), and `start` (fallback to the other renderer if the first cannot start). Six tests.
- `apps/desktop/src/caret.rs` (new): the bounded blink (`Caret::phase` gives the visibility and when the next change is due), `Mode`, `auto`. Two tests.
- `apps/desktop/src/main.rs`: `--renderer`, `--presenter`, `--caret`, `--window-size`; reads `[native]` from `settings.toml` before the window; the decision line; the app is created once by whichever renderer starts. `app.rs`: the decision in the `--perf-*` reports. `editor_host.rs`: the presenter and caret in the host; a repaint is requested only at the next caret phase.
- `apps/desktop/Cargo.toml`: feature `wgpu` (eframe's wgpu renderer), on by default. `Cargo.lock`.
- `crates/ide-editor-view`: `raster::Retained` and `testing::rasterize` blend translucent rectangles (they copied them as opaque; NF-003's tints are translucent). New test in `tests/retained.rs`.
- `.github/workflows/ci.yml`: the Linux smoke test starts the application twice under Xvfb (automatic choice, then `--renderer wgpu`). The Windows and macOS jobs start it with the automatic choice.
- `tools/native-frontend/measure_renderers.py` (new): the measurements below.
- Docs: [native rendering](../architecture/native-rendering.md) (new), ADR 0045 (proposed), ADR index, native frontend page, limitations, dependencies (`wgpu`, `softbuffer`), this section. Raw data: `data/native-frontend-nf004.json`.
- Core (Phase 3 owner): `[native]` settings table, NF-R2.

### Decisions

- **Mesh presenter by default; the retained surface is the reference.** Inside egui, which repaints the whole window, the retained surface saved no CPU (same blink cost, same frame cost at 1080p, more at 4K) and cost 10 MiB at 1280 × 800 and 100 MiB at 4K. It stays maintained, tested, and selectable.
- **Glow on Linux, wgpu on Windows and macOS, each the other's fallback.** On the measured machine, glow used about 40 MiB less memory, started about 30 ms sooner, had lower key-to-pixels latency, and cost a third to a fifth of the frame CPU. Windows runners cannot start glow (no OpenGL 2), and OpenGL is deprecated on macOS. The Windows and macOS defaults rest on that platform fact, not on a measurement of wgpu there.
- **Caret: auto = steady in software, bounded blink on a GPU.** The blink's whole-window repaint cost 7 to 60 times the idle budget in software. Its cost on a GPU is not measured (pending).
- **No child surface, no third-party CPU backend.** The measurements did not call for either (ADR 0044's rule).
- **Settings key through the Phase 3 owner.** `[native] renderer` and `caret` were added to the core's settings (NF-R2, Phase 3 commits 6dc4226 and 7c44a64, where the caret default became `auto`).

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| One presenter interface; mesh and retained implementations | `present::Presenter`, `MeshPresenter`, `RetainedPresenter`; the host calls `presenter.present` once per shown pane |
| Each presenter draws the same scene within a stated tolerance | `presenters_draw_the_same_scene`: both presenters' egui output, rasterised, against `testing::rasterize` at scales 1, 1.5 and 2, with tints, squiggles, strikes, a translucent overlay, mixed scripts, a caret on and off. Tolerance: every channel within 2; observed: identical |
| Damage tracking: unchanged scene redraws nothing; one line redraws its band | `tests/retained.rs`: `a_frame_costs_what_changed_and_a_blink_costs_the_caret`, `translucent_rectangles_blend_and_an_unchanged_scene_redraws_nothing`; the presenter test checks that the second frame uploads less than a quarter of the surface |
| Evaluate glow, wgpu, retained inside a GPU workbench, software path | Measurements below: four combinations at two resolutions. The software path is this machine (llvmpipe and lavapipe) |
| Default per platform, alternatives, what would change it | ADR 0045 |
| Selection before the first window, overrides, diagnostic line | `renderer::decide` tests (`command_line_beats_environment_beats_settings`, `unknown_values_are_ignored_and_reported`, `the_automatic_choice_per_platform`); real runs logged `renderer wgpu (settings) ...` with a `settings.toml`, and `renderer wgpu (--renderer) ...` |
| Fallback when a renderer cannot start | `a_renderer_that_cannot_start_is_followed_by_the_other`, `a_renderer_missing_from_the_build_falls_back`; real run with the OpenGL libraries replaced by empty files (`LD_LIBRARY_PATH`): glow failed ("no glutin configs"), wgpu started, report `[running: wgpu]` |
| Caret default by measured idle CPU | Idle CPU rows below; `caret::tests` |
| Idle CPU at rest is zero | 0.00 s per 10 s, focused after the blink and unfocused, for every candidate at both resolutions |
| No view or model code names a renderer | Renderer names appear only in `apps/desktop/src/renderer.rs`, `main.rs` and `present.rs` |
| No shaders of our own | Both presenters use egui meshes and textures only |
| Bounds | Retained surfaces at most 4; caret repaints only during the 10 s blink; [native rendering, bounds](../architecture/native-rendering.md#bounds) |
| The default works on three systems in CI, including a software-rendered run | Linux: the smoke step (Xvfb, llvmpipe) for every push touching the app. Windows and macOS: new launch step in the extended tier; first result reported in the checkpoint A report |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check` | Pass |
| `cargo clippy --locked --all-targets -p ide-editor-view -p axiom-desktop -- -D warnings`, and again with `--no-default-features` | Pass |
| `cargo test --locked -p ide-editor-view -p axiom-desktop` | All pass: `axiom` 44 (8 new), 4 ignored real-tool tests not run (tools not installed); editor view all pass (1 new) |
| `cargo deny --locked check licenses bans sources` | Pass (`wgpu` added) |
| `tools/native-frontend/measure_renderers.py` at 1920 × 1080 and 3840 × 2160 | Results below; one run gave "no window" (wgpu, mesh, idle CPU, 1080p run 3) and is excluded |
| `cd docs && npm run build` | Success |

### Measurements

Advisory, **virtual machine only**: cloud container, 4 vCPU (Xeon 2.1 GHz), no GPU device; Mesa 25.2.8 llvmpipe for OpenGL (glow) and lavapipe for Vulkan (wgpu); Xvfb at 24 bit, scale 1, no refresh rate. Release builds. Medians of 3 runs. Window 1280 × 800 for start-up, memory, idle CPU and key to pixels on the 1920 × 1080 screen. Window 3840 × 2160 for every 4K figure. The frame figures use a 1920 × 1080 window on the smaller screen.

| | glow, mesh | glow, retained | wgpu, mesh | wgpu, retained |
|---|---|---|---|---|
| Text shown after start, small file | 137 ms | 144 ms | 165 ms | 177 ms |
| Text shown after start, 900 K file | 300 ms | 311 ms | 338 ms | 333 ms |
| Idle PSS, small file, 1280 × 800 | 95.7 MiB | 105.2 MiB | 135.7 MiB | 148.4 MiB |
| Idle PSS, 900 K file, 1280 × 800 | 130.6 MiB | 139.5 MiB | 170.6 MiB | 181.1 MiB |
| Idle PSS, small file, 4K | 122.1 MiB | 222.8 MiB | 227.9 MiB | 361.6 MiB |
| Key to pixels, 900 K file, median / p95 | 10.9 / 14.1 ms | 11.0 / 14.7 ms | 14.2 / 17.8 ms | 14.5 / 18.3 ms |
| Frame CPU while typing, median / p95, 1920 × 1080 | 1.7 / 2.0 ms | 1.7 / 2.2 ms | 6.0 / 25.4 ms | 6.1 / 9.7 ms |
| Frame CPU while typing, median / p95, 4K | 3.0 / 4.4 ms | 3.7 / 4.5 ms | 14.7 / 18.0 ms | 15.7 / 37.0 ms |
| CPU while the caret blinks, per 9 s, 1280 × 800 | 0.36 s | 0.35 s | 0.44 s | 0.42 s |
| CPU while the caret blinks, per 9 s, 4K | 2.30 s | 2.59 s | 2.76 s | 3.06 s |
| CPU at rest, focused or unfocused, per 10 s | 0 | 0 | 0 | 0 |

Memory split (PSS, small file, 1280 × 800): wgpu adds about 22 MiB of file-backed and 15 MiB of shared memory (Vulkan driver and its buffers). The retained presenter adds anonymous memory: 9.6 MiB at 1280 × 800 and 103 MiB at 4K. Stripped binary: 50.1 MB with glow only, 55.5 MB with both renderers.

Reading: on a machine without a GPU, glow with the mesh presenter is the cheapest on every measure. The blink misses the 0.05 s per 10 s budget in every combination, so the caret is steady by default there. None of this says how a GPU behaves (PV-4).

### Parity lines closed

The caret-blink test group (`blink.test.ts`): the WebView stops blinking 10 s after a transaction or focus change. The native caret does the same (`caret::tests`), and also stays steady with software rendering.

### Pending verification

PV-4 added (renderer defaults and blink cost on hardware; Windows and macOS start-up with wgpu on physical machines).

### Limitations and unverified behaviour

- Every figure is from one virtual machine with software rendering. The Windows and macOS defaults rest on the OpenGL facts above, not on measurements of wgpu on those systems.
- Software rendering is known before the window only on Linux. On Windows and macOS the automatic caret blinks even when the adapter turns out to be a software one (WARP, or Apple's software renderer).
- The retained presenter is opt-in and costs memory at high resolutions; it does not reduce CPU inside egui.
- Scale and refresh rate were fixed (1, none). Behaviour at fractional scales is covered by the presenter test, not measured.

## NF-005: Accessibility foundation and document-relative text

Screen readers now get the document's own text at document positions: the whole text of a document up to 5,000 lines and 256 KiB, and a window that follows the caret and the screen beyond that, with long lines in bounded runs. Notices are announced. A script reads the editor through each platform's accessibility interface in CI. How it works: [accessibility model](../architecture/native-frontend.md#accessibility-model).

### Changed files

- `crates/ide-editor-view/src/view.rs`: `A11yTree` (runs, anchor, focus, whether whole), `A11yLine` as a run of one line (line, start byte, text, character lengths, positions, widths, word starts, direction, flags), `A11yLimits`, `View::a11y_tree`; `a11y_window` and `a11y` kept as narrower forms; `a11y_position` for document positions. Characters are grapheme clusters, with an ASCII fast path.
- `crates/ide-editor-view/src/layout.rs`: inserted text knows whether it is a tab's padding; `Laid::doc_clusters` gives where each document character is drawn, without inlays, ghost text or pre-edit, a tab's padding merged into the tab, in one visual pass.
- `apps/desktop/src/editor_host.rs`: run nodes keyed by (line, start byte); selection requests resolved through runs; `ScrollIntoView` on an off-screen run scrolls there. `app.rs`: notices are live regions, the dismiss button is named.
- Tests: `apps/desktop/src/editor_tests.rs` (three new, IME tests now expect document text), `ui_tests.rs` (one new), `ide-editor-view` `tests/features.rs` (inlays, ghost text, folds, tabs), `ide-workbench` `tests/editing.rs` (runs equal the document range, tabs included).
- `crates/ide-editor-view/examples/a11y_cost.rs` (new), `tools/native-frontend/a11y_tree_check.py` (new), `.github/workflows/ci.yml` (Linux step after the smoke test; Windows and macOS step after the launch).
- Fix found by the NF-004 extended run (commit 32ef126): two `complex_text` assertions measured distances in multiples of the Latin character width, which depends on the fallback font for Hebrew; they now ask for more than one width and half a width (the asserted behaviour, two separate places, is unchanged), and the Linux job installs the fonts the text tests use. The Windows and macOS builds failed on an unused `Gpu` variant; fixed.
- Fix found by the first Windows and macOS test runs (commit a41f6c9): without JetBrains Mono the editor took digits and spaces from Apple Color Emoji on macOS and a proportional font on Windows. The font list now names each system's monospace font before the emoji fonts, and the Windows and macOS colour emoji fonts by name ([limitations](./limitations.md)).
- Docs: [native frontend, accessibility model](../architecture/native-frontend.md#accessibility-model), [screen-reader protocol](../testing/screen-reader-protocol.md) (new), [limitations](./limitations.md#native-workbench-in-progress), this section.

### Decisions

- **The window approach, no platform text provider.** A provider means one adapter of our own per platform beside AccessKit's. It is built only where the manual protocol shows the window is unacceptable (PV-5).
- **Limits sized by cost.** The whole-document limit was lowered from 1 MiB to 256 KiB and the caret line's window from 256 KiB to 64 KiB, after measuring the description: a 1 MB single-line document cost about 45 ms a frame exposed whole.
- **Rectangles on request means on screen.** Off-screen runs carry no positions; a client's scroll-into-view request brings the line on screen, where it gets them.
- **Display-only text is not exposed.** Inlay hints, inline suggestions and pre-edit text are left out so positions stay exact; folded lines stay in.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Positions are document-relative and stable | Run identity is (line, start byte); `a_document_under_the_limit_is_read_whole_and_positions_survive_edits`; the 100,000-line test keeps a position at line 150 across a window move |
| Whole text under a stated size; a window that follows otherwise | `a_document_under_the_limit_is_read_whole_and_positions_survive_edits` (3,000 lines); `a_large_document_is_read_end_to_end_through_a_window_that_follows` (100,000 lines read to the end through the AccessKit consumer) |
| Long lines exposed completely, bounded pieces | `a_long_line_is_exposed_completely_in_bounded_runs` (84 KB line, 250-character runs, global index across runs) |
| Rectangles for any line in the tree, on request | Runs on screen carry positions (features and IME tests); `ScrollIntoView` handled in `editor_host.rs`; platform check reads character extents (AT-SPI) and bounding rectangles (UI Automation) |
| Exact display-to-document mapping (inlays, folds) | `features.rs`: inlay, ghost text, folds, and `assistive_technology_gets_document_text_around_inlays_and_tabs`; `ide-workbench` `editing` (runs equal the document, tabs included) |
| Caret, selection, text and focus notifications; live regions | Tree updates per frame (IME and selection tests); `notices_are_announced_to_assistive_technology` |
| Evaluate a platform text provider | [Architecture page](../architecture/native-frontend.md#a-platform-text-provider): not built; decided by PV-5 |
| Manual protocol | [Screen-reader protocol](../testing/screen-reader-protocol.md); not run (PV-5) |
| Platform tree checks in CI on three systems | Pass on Linux (AT-SPI), Windows (UI Automation) and macOS (AX), extended run 48543393263 |
| Bounded; the view keeps no document text | `A11yLimits`; the description is rebuilt per frame only while a client is connected (`accesskit_node_builder` returns nothing otherwise) and dropped after it |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --all-targets -p ide-editor-view -p ide-workbench -p axiom-desktop -- -D warnings` | Pass |
| `cargo test -p ide-editor-view -p ide-workbench -p axiom-desktop` | All pass (`axiom` 46 and 4 ignored real-tool tests; 4 new tests here) |
| `dbus-run-session -- xvfb-run python3 tools/native-frontend/a11y_tree_check.py target/debug/axiom` | Pass locally and in CI (Linux): role `entry`, name "Editor: a11y_probe.rs", 7,389 characters equal to the document |
| Same script, Windows (UI Automation) and macOS (AX) in the extended tier, runs 48539675169 and 48543393263 | Pass on both runners (run 48543393263, commit a41f6c9): Windows `ControlType.Edit` and macOS `AXTextArea`, 7,389 characters equal to the document, line 350 and rectangles read. The macOS runner grants the AX permission. The first macOS run read `AXValue`, which AccessKit leaves empty; the script now reads `AXStringForRange` as VoiceOver does |
| `cargo test --workspace` on the Windows and macOS runners, run 48543393263 | macOS: pass. Windows: all native-frontend crates pass; two `ide-core` fixture tests fail on CRLF checkouts (Phase 3 owner told) |
| `cd docs && npm run build` | Success |

### Measurements

Advisory, **virtual machine only** (4 vCPU, no GPU), release build, medians of 30 calls of `View::a11y_tree` (`a11y_cost` example), window 1200 × 800:

| Document | Runs | Characters | Unchanged | After an edit |
|---|---|---|---|---|
| 100 lines (whole) | 100 | 4,509 | 0.15 ms | 0.17 ms |
| 4,999 lines of ASCII (whole) | 4,999 | 242,760 | 3.0 ms | 3.5 ms |
| 2,000 mixed-script lines (whole) | 2,000 | 122,699 | 7.5 ms | 7.5 ms |
| 100,000 lines (window) | 201 | 9,256 | 0.20 ms | 0.22 ms |
| 200 KB line (whole) | 801 | 200,029 | 1.0 ms | 1.0 ms |
| 1 MB line (window) | 263 | 65,536 | 0.43 ms | 0.44 ms |

Before the one-pass placement, the 1 MB line cost 42 ms and 100 lines 1.0 ms. The cost of building AccessKit nodes in the host is not separated: a typing run of the application on a 5,000-line file with the accessibility bus enabled showed no difference from one without, but it was not confirmed that the adapter was active during the run.

### Parity lines closed

None of the WebView's parity lines; the accessibility scripts group of the test inventory is now covered by the native script.

### Pending verification

PV-5 added (real screen readers; whether a platform text provider is needed).

### Limitations and unverified behaviour

- No real screen reader has been used (PV-5). The checks read the platform tree, not what is announced.
- Lines off screen in a windowed document expose only their first 4,096 bytes; runs off screen have no rectangles until scrolled into view.
- Inlay hints, inline suggestions and pre-edit text are not read.
- Only piece 0 and the caret's piece of a long visible line carry positions.

## NF-006: Input: input methods, key maps, clipboard, drag and drop

Every key press in the native app now goes through one key map model with when-contexts, shared with any other host. Composition, clipboard and drag and drop follow the WebView editor's rules. How it works: [input](../architecture/native-frontend.md#input).

### Changed files

- `crates/ide-workbench/src/keys.rs` (new): `Platform`, `Mods`, `Press`, `matches`, `label`, `Focus`, `route`, `reference`; seven tests. `tests/keyboard_reference.rs` (new) generates [the keyboard reference](../guides/keyboard.md).
- `crates/ide-workbench/src/doc.rs`: `Intent::Drop` (changes, then the dropped text selected, one undo step).
- `crates/ide-editor-view`: `View::copy` and `View::cut` (line-wise copy of empty selections), `Clip`, paste rules (line-wise above the line, one line per selection), `Shared::linewise_clip`; pre-edit drawn at every caret; text drag (`Action::Release`, `drop_target`, drop caret in the scene). New test in `tests/features.rs`.
- `apps/desktop/src/app.rs`: keys routed through `ide_workbench::keys` with the focused widget's context; dropped files; closing the find bar refocuses the editor. `editor_host.rs`: copy and cut through the view, paste size limit, release ends a text drag, primary selection offered and pasted with the middle button. `clipboard.rs` (new): line breaks per system, `Primary`. `workflows.rs`: the find bar's field ids.
- `apps/desktop/Cargo.toml`: `arboard` on Linux (already in the tree).
- `tools/native-frontend/keyboard_check.py` (new); `.github/workflows/ci.yml` runs it on Linux.
- Docs: [input](../architecture/native-frontend.md#input), [input-method protocol](../testing/input-method-protocol.md) (new), [keyboard reference](../guides/keyboard.md) (new, generated), [running](../getting-started/running.md), [dependencies](../development/dependencies.md), [limitations](./limitations.md#native-workbench-in-progress), this section.

### Decisions

- **The key map model lives in `ide-workbench` over the core's `Keymap`.** Chords, overrides and conflict notices were already the core's; the workbench crate adds matching, labels and when-contexts, so the chords cannot differ between workbenches.
- **Physical keys.** The native app matches the physical key where winit reports it, as the WebView matches `KeyboardEvent.code`.
- **Text fields keep their keys.** As in the WebView, a field gets Ctrl+A, Ctrl+S and the rest; the egui app used to run the editor's command from any field.
- **Clipboard rules are the WebView editor's** (CodeMirror's line-wise copy, one line per selection).
- **Primary selection through `arboard`**, which eframe already ships; offered once per selection change, at most 1 MiB.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Inline pre-edit with its own styling, caret rectangle | `ime_preedit_is_inline_and_only_a_commit_reaches_the_document` (NF-003), underline in the scene; `IMEOutput` each frame |
| Commit and cancel; with a selection; with several carets | `a_cancelled_composition_leaves_no_trace`, `a_composition_replaces_the_selection_when_committed`, `a_composition_with_several_carets_is_drawn_and_committed_at_each` |
| Dead keys, compose, AltGr, emoji picker | `keyboard_check.py` (X11): dead_acute then e, AltGr+s. Compose sequences and emoji pickers: manual protocol (PV-6) |
| Key map in Rust: chords, when-contexts, platform modifiers, overrides, conflicts; one command path | `keys::tests` (seven), `shortcuts_follow_the_focused_widget`; overrides and conflicts: the core's `keybindings` tests and notices |
| Clipboard: line endings, multi-caret paste, large pastes, primary selection | `clipboard::tests`, `copy_cut_and_paste_follow_the_editor_rules`, `several_selections_copy_as_lines_and_paste_one_line_each`; size limit in `editor_host.rs`; primary selection both ways in `keyboard_check.py` |
| Drag and drop of files and of text | `files_dropped_on_the_window_open`, `dragging_selected_text_moves_it_in_one_step`, `selected_text_is_dragged_and_dropped` |
| Manual input-method protocol | [Written](../testing/input-method-protocol.md); not run (PV-6) |
| Real-window keyboard check on three systems | Linux X11 in CI. Windows and macOS: no real-window driver yet; the injected tests run there in the extended tier (PV-6) |
| Shortcuts resolve to the same commands as the WebView | Both read the core's map; the WebView matches `code` and the native app the physical key, with the same primary-modifier rule; the [reference](../guides/keyboard.md) lists every chord |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, winit 0.30.13, Xvfb.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --all-targets -p ide-editor-view -p ide-workbench -p axiom-desktop -- -D warnings` | Pass |
| `cargo test -p ide-editor-view -p ide-workbench -p axiom-desktop` | All pass (`axiom` 56 and 4 ignored real-tool tests; 9 new tests across the crates) |
| `xvfb-run python3 tools/native-frontend/keyboard_check.py target/debug/axiom` | Five of five pass. Its first runs found that closing the find bar left focus nowhere (fixed); writing it found that a release in a split view pushed the other pane's selection (fixed) |
| `cargo deny --locked check licenses bans sources` | Pass |
| `cd docs && npm run build` | Success |

### Measurements

None: input latency is measured by NF-009's harness.

### Parity lines closed

The keyboard and input-method script group of the test inventory is covered by `keyboard_check.py`, except GTK's Unicode entry (WebKitGTK's own input path).

### Pending verification

PV-6 added (real input methods, emoji pickers and layouts on every platform).

### Limitations and unverified behaviour

- No real CJK input method, candidate window or emoji picker has been used (PV-6).
- The real-window keyboard check runs on X11 only.
- A line-wise paste leaves each caret at the start of its original line; the WebView editor keeps the column.
- Primary selection on Wayland depends on the compositor's data-control protocol.

## NF-007: Workbench model: views, docks, tabs, commands, menus, focus, core events

The native workbench now has a toolkit-free model of everything the shell decides apart from drawing. It ports the rules and test cases of the WebView workbench's pure models. The application does not use it yet: NF-011 builds the shell on it. How it works: [workbench model](../architecture/native-frontend.md#workbench-model).

### Changed files

- `crates/ide-workbench/src/model/` (new): `views` (view table, docks, `ViewSet`), `layouts` (per workspace through the core's `WorkbenchState`), `tabs` (groups), `commands` (one run path), `menus` (state, keyboard, placement), `focus` (regions, history, modal trap), `events` (core invalidations to views), `roots` (folder rows), `geometry`. 47 unit tests in the crate, 36 of them new.
- `crates/ide-workbench/tests/workbench_model.rs` (new): the command path and invalidation routing against a real core.
- `tools/ci/test-tiers.toml`: the new test target.
- Docs: [workbench model](../architecture/native-frontend.md#workbench-model), note on [ADR 0040](../adr/0040-docked-views-and-workspace-layout.md), [limitations](./limitations.md#native-workbench-in-progress), this section, request NF-R3.

### Decisions

- **The same layout file as the WebView workbench.** `Layouts` takes the file. The app will pass the core's `workbench.toml`, with the same view ids, so a layout carries over between the two workbenches. The format is the core's and is bounded and clamped there.
- **Commands run through `Ide::execute_command_in`.** The workbench reports only where a command was invoked (selection, Explorer file or folder); the core decides workspace, trust and the active editor. As in the WebView, a command that needs trust is shown enabled, and the core refuses it with a reason.
- **A hidden view does no work.** `ViewSet` builds a view the first time it is shown. A change to a built but hidden view sets one stale flag, and the view pulls once when it is shown again.
- **Adapters, not new core shapes.** The view table stays static until PF-010's presentation registry lists views. Missing core events are covered by pulling when a view is shown, and are requested (NF-R3). The experiment's slice model (`ide_workbench::workbench`) stays until NF-011 replaces the shell.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| View registry, default docks, lazy construction | `views::tests` (seven), including `a_hidden_view_builds_nothing_and_refreshes_once_when_shown` (counters) |
| Move, reorder, hide, reset, distraction-free; layout per workspace through the core | Ported `dock.test.ts` cases (six); `layouts::tests::layout_survives_a_restart_and_is_kept_per_workspace`, `a_damaged_file_gives_defaults` |
| Editor groups and tabs: pin, reorder, drag between groups, reopen closed, splits | Ported `tabsModel.test.ts` cases (three); `groups_split_move_and_close`, `cycling_wraps_and_closing_activates_a_neighbour`, `splits_are_bounded` |
| One command path with metadata, when-contexts and availability from the core | Ported `workbench.test.ts` command-surface and palette-filter cases (five); `built_in_entries_come_from_the_core_registry`; `every_surface_runs_through_the_core` (refusal with reason, frontend command, core command, unknown command) |
| Menus and popups as state, keyboard walking | `menus::tests` (six): skip and wrap, letters, Enter and Escape, menu bar Left and Right, caret popup, placement inside the window |
| Focus regions, history, modal trap | `focus::tests` (three) |
| Views learn of changes through typed core events; adapters listed | `events::tests` (three), including `every_view_has_an_event_or_a_reason`; `core_changes_reach_shown_views_and_closed_documents_leave_their_tabs`; NF-R3 |
| Folder rows (`roots.ts`) | `roots::tests` (three, ported) |
| The experiment slices' behaviours against one model | Docking per workspace, menu walking, focus skipping hidden regions and the caret popup are in the cases above. The slice model's own four tests still pass until NF-011 removes it |
| Bounded queues and state | Groups 8, closed files 20, focus history 16, one stale flag per view, one modal; layouts bounded by the core |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy -p ide-workbench --all-targets -- -D warnings` | Pass |
| `cargo test -p ide-workbench` | Pass: 47 unit tests, `editing` 3, `keyboard_reference` 1, `workbench_model` 2 |
| `cd docs && npm run build` | Success |

### Measurements

None. The model does no work per frame beyond the shown views, and NF-009's harness measures the shell.

### Parity lines closed

The pure-model cases of `dock.test.ts`, `tabsModel.test.ts`, `roots.test.ts` and the command surfaces and palette filter of `workbench.test.ts`. The shell behaviour of `src-tauri/tests/workbench.rs` (recent folders, the bridge) moves with NF-011.

### Pending verification

None added: the model has no platform behaviour.

### Limitations and unverified behaviour

- The application does not use the model yet (NF-011).
- The core does not mark `DocumentClosed`. Tabs of a document the core closes on its own (a removed folder) stay until the workbench notices (NF-R3).
- The Development Environment and Output views have no core event; they pull when shown (NF-R3).
- The view table is static until PF-010.

## NF-008: Workspace service boundary and remote readiness

The workbench now names files by resource id, makes every workspace call through one request pattern, and shows connection and save state from the core. Tests run it against the synthetic target of PF-006A with latency, failures and a lost connection. A check keeps direct file, process and path handling out of the workbench and its views. How it works: [workspace service boundary](../architecture/native-frontend.md#workspace-service-boundary).

### Changed files

- `crates/ide-workbench/src/model/resources.rs` (new): `Resources`, `Root`, `PathForm`, `from_local` and `to_local`, `application`; three tests.
- `crates/ide-workbench/src/model/service.rs` (new): `Request`, `Ticket`, `Phase`, `Connection`, `connection`, `Saves`, `SaveState`; two tests.
- `crates/ide-workbench/src/lint.rs` (new): the boundary check; `tests/boundary.rs` (new) runs it on the crate, and `apps/desktop/src/ui_tests.rs` runs it on the application's views.
- `crates/ide-workbench/tests/workspace_boundary.rs` (new): four tests against `ide_core::testing::TestTarget`.
- `crates/ide-workbench/examples/boundary_latency.rs` (new): the typing measurement below.
- `crates/ide-workbench/src/session.rs`: "compare with saved" reads the file through the core (`Ide::disk_text`) instead of `std::fs`.
- `crates/ide-workbench/Cargo.toml`: dev-dependencies `ide-core` with feature `testing` and `tempfile` (both already in the tree). `tools/ci/test-tiers.toml`: the new test targets.
- Docs: [workspace service boundary and local-workspace assumptions](../architecture/native-frontend.md#workspace-service-boundary), [backlog](./backlog.md) row on remote development, P4-039's inputs, [limitations](./limitations.md#native-workbench-in-progress), this section.

### Decisions

- **No identity, target or error type of our own.** Everything uses `ResourceId`, `Place`, `DocumentId`, `ExecutionTarget` and `ContractError` from `ide-contracts`, as well as the core's target state and `TestTarget` (PF-002, PF-006A).
- **One crossing to local paths.** The core still keys documents and roots by local path. `Resources::from_local` and `to_local` are the only places the workbench converts. Loose files get session tokens, at most 256 kept.
- **Path spelling belongs to the root.** A root records the form its host uses (`Posix` or `Windows`) for display and comparison. Nothing parses a remote path as a local one.
- **The check is text-based**, not a Clippy lint. It is fast and has no tool dependency. Exceptions are listed in the test with their reason and removing package, and an exception that no longer matches fails the test.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Resource identity; display, comparison, joining and relativising in one place | `resources::tests` (three); `views_name_files_by_resource_not_by_local_path` |
| Document identity independent of local paths | Tabs and saves are keyed by `DocumentId` (NF-007, `Saves`); `ResourceId` never encodes a local path |
| Every request about a document carries its revision; stale results dropped | `a_newer_request_or_an_edit_makes_an_answer_stale`, `a_failed_reply_is_an_error_and_an_edit_makes_a_result_stale` |
| Save asynchronous, may fail or be delayed; dirty until confirmed; unsaved text local | `typing_never_waits_on_a_slow_or_lost_workspace` (save held by 2 s latency, shown slow), `a_lost_connection_keeps_unsaved_text_and_reconnection_resynchronises` (file on disk unchanged, text kept, dirty, saved after reconnecting) |
| Facade: request, pending, result or error, cancel, timeout; connection state | `requests_time_out_and_cancel_and_keep_the_last_result`; `connection` connected, degraded, disconnected, resynchronising in the reconnection test |
| Synthetic workspace with latency, failures, dropped connection, non-local path form | PF-006A's `TestTarget` (latency, `fail_replies`, disconnect and reconnect); a Windows-form root on a Unix host in `a_windows_form_root_on_a_unix_host_is_shown_and_compared_by_its_own_rules` |
| Forbidden-API check in the fast tier | `tests/boundary.rs` (crate), `views_reach_files_only_through_the_core` (application); unit test of the scanner |
| List of local-workspace assumptions for P4-039 | [Local-workspace assumptions](../architecture/native-frontend.md#local-workspace-assumptions); linked from P4-039 and the backlog |
| Typing unchanged with 2 s latency and disconnected | Measurements below; `typing_never_waits_on_a_slow_or_lost_workspace` asserts no keystroke waits (each under 500 ms against a 2 s reply) |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --all-targets -p ide-workbench -p axiom-desktop -- -D warnings` | Pass |
| `cargo test -p ide-workbench` | Pass: 53 unit tests, `boundary` 1, `editing` 3, `keyboard_reference` 1, `workbench_model` 2, `workspace_boundary` 4 |
| `cargo test -p axiom-desktop` | Pass (57, 4 ignored real-tool tests) |
| `cargo run --release -p ide-workbench --example boundary_latency` | Below |
| `cargo deny --locked check licenses bans sources` | Pass |
| `cd docs && npm run build` | Success |

### Measurements

Virtual machine, no display: keystrokes through `View::act`, `doc::apply_shared` and `View::paint` (layout and scene; no rasterising or presenting). The document is a 100 KB Rust file in a folder served by the synthetic target, with a save started every 100 keystrokes and 500 keystrokes per case. Release build. Advisory.

| Target | p50 | p95 | Max |
|---|---|---|---|
| Local target, no latency | 0.247 ms | 0.345 ms | 2.740 ms |
| 2 s latency, save in flight | 0.241 ms | 0.337 ms | 2.581 ms |
| Disconnected | 0.237 ms | 0.331 ms | 2.592 ms |

The three cases are the same within noise: editing never consults the target.

### Parity lines closed

None: the WebView workbench has no remote boundary of its own (the session host's command and event types stay the candidate workspace contract and are unchanged).

### Pending verification

None added. The figures are VM figures, covered by PV-2.

### Limitations and unverified behaviour

- The core still keys documents and roots by local path. The synthetic target wraps local services, so a real non-local path is only exercised by display and comparison tests.
- Views do not yet use `Request` or `Saves`. The application's save path is the egui app's own until NF-011 and NF-012.
- Two exceptions to the boundary check remain (the AI view's links, NF-020; the experiment's slice, NF-011 and NF-012).

## NF-009: Test and measurement harness; budget instrumentation

Native views now have a UI test kit, the editor has picture and scene snapshots in both themes, and one command measures the native app (and the WebView app, when given) and writes a result file with the machine's conditions. The native app reports its memory by budget scope, and CI builds unsigned native archives beside the WebView ones. How to use it: [native benchmarks](../development/native-benchmarks.md#native-application-and-the-measurement-kit) and [CI strategy](../testing/ci-strategy.md#native-frontend-tests-snapshots-and-measurements).

### Changed files

- `apps/desktop/src/ui_kit.rs` (new): the UI test kit: `Workspace` fixture (files, settings, `open`, `open_file`), `press`, `type_text`, `click`, `drag`, `char_point`, `wait_until`, `wait_for_label`; accessibility `outline`, `unnamed_controls`, `assert_every_control_named`; `editor_scene` and `compare_scenes`. Four tests.
- `crates/ide-editor-view/tests/snapshots.rs` (new) and `tests/snapshots/editor-{dark,light}.{scene,png}`; `src/testing.rs`: `scene_summary` (font-independent text form of a scene) and `differing` (picture tolerance). Dev-dependency `png` 0.18.
- `crates/ide-workbench/src/scopes.rs` (new): the memory split by budget scope; two tests.
- `apps/desktop/src/perf_workloads.rs`: workloads `split`, `multiselect` (10 carets) and `idle`; `editor_host.rs`: scripted carets and actions for them, `metrics()` for tests; `app.rs`: `--perf-idle-memory` also prints the scopes.
- `tools/native-frontend/kit.py` (new): `run`, `check`, `selftest`. `tools/native-frontend/package_dev_build.py` (new): the native archive with `THIRD_PARTY_NOTICES` from `cargo metadata`.
- `.github/workflows/ci.yml`: kit self-test (fast), kit run with artifacts (extended: Linux self and workloads; macOS and Windows self), job **Native dev build** (four targets, after **CI result**).
- `tools/ci/test-tiers.toml`: `snapshots`. Docs: [native benchmarks](../development/native-benchmarks.md), [CI strategy](../testing/ci-strategy.md), [limitations](./limitations.md#native-workbench-in-progress), this section; raw kit result `data/native-frontend-nf009-kit.json`.

### Decisions

- **The kit reuses the WebView matrix.** `kit.py` imports `apps/desktop-web/scripts/workloads.py` unchanged and points it at the native binary, so both apps run the same workload definitions (no change to `apps/desktop-web`).
- **Boundaries are labelled per row.** Every result row says whether it was measured inside the app, from `/proc`, or from outside the process on X11. The kit never merges rows of different boundaries.
- **Conditions are mandatory, not best effort.** Every condition is written, as a value or as `{"unavailable": reason}`; `check` rejects a file with one missing.
- **Snapshots are split by what is portable.** The scene snapshot (quarter-cell positions and colours) runs on every system; the picture snapshot runs on Linux only, where CI pins the fonts.
- **Accessibility checks use the tree a screen reader sees.** `egui_kittest`'s own check already refuses unnamed widgets on every frame; the kit's check walks the whole tree and names the offending controls.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| UI test helpers: workspace fixture, keys and pointer, accessibility tree, scene comparison | `ui_kit.rs`; tests `the_kit_drives_the_application_and_compares_scenes` (type, undo, scene back to the start, tree read, every control named) and `the_kit_opens_from_the_explorer_and_drags_a_selection` |
| A deliberately broken view fails a UI test and a snapshot test | `a_broken_view_fails_the_accessibility_check` (unnamed buttons fail both `egui_kittest`'s check and the kit's); `a_changed_scene_fails_the_comparison`; `a_broken_view_fails_both_snapshots` (selection drawn in the background colour fails the scene and picture snapshots) |
| Scene and picture snapshots with a tolerance, both themes, reviewed like code | `snapshots.rs`: dark and light, picture tolerance 1 % of pixels beyond 48 per channel; files committed under `tests/snapshots/` and looked at before committing |
| Real-window checks on three systems | Existing: `a11y_tree_check.py` (Linux, Windows, macOS runners), `keyboard_check.py` (X11); the kit's runs on all three CI systems (extended tier) |
| External measurement per platform | `xready` and `xlatency` on X11 through the kit; Windows, macOS and Wayland stated as not available (PV-7, [limitations](./limitations.md#native-workbench-in-progress)) |
| Memory by scope | `ide_workbench::scopes` and `"metric": "memory_scopes"` from `--perf-idle-memory`; result below |
| WebView matrix pointed at the native binary; one command for both | `kit.py run --native ... --web ...` |
| Hardware kit with every condition; a file without conditions is rejected | `kit.py run`; `kit.py check` exits 2 with "no conditions" on a file stripped of them; `kit.py selftest` covers a missing and an empty condition |
| Experimental native builds from CI, unsigned, unpublished | Job **Native dev build**; `package_dev_build.py` run locally (archive with notices for 434 crates) |
| Measurements never gate CI | The kit's CI steps fail only when the kit cannot run or a file lacks conditions ([CI strategy](../testing/ci-strategy.md#native-frontend-tests-snapshots-and-measurements)) |
| A hidden view builds nothing | Unchanged from NF-003 and NF-007 (`ViewSet` counters, `Host::paints`); the `idle` workload records 4 frame intervals in its 10 s window |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, Xvfb.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --all-targets -p axiom-desktop -p ide-workbench -p ide-editor-view -- -D warnings` | Pass |
| `xvfb-run cargo test -p axiom-desktop` | Pass (61, 4 ignored real-tool tests) |
| `cargo test -p ide-workbench -p ide-editor-view` | Pass (all targets, including `snapshots` 3) |
| `python3 tools/native-frontend/kit.py selftest`; `python3 tools/ci/selection.py check-tiers`; `python3 tools/ci/test_selection.py` | Pass |
| `xvfb-run -s "-screen 0 1920x1080x24" python3 tools/native-frontend/kit.py run --native target/release/axiom --tools <xlatency dir> --workloads open50,split,multiselect,idle --runs 1 --machine virtual` | Conditions complete, 11 results (below) |
| `kit.py check` on the same file with its conditions removed | Rejected (exit 2) |
| `cargo deny --locked check licenses bans sources`; `cd docs && npm run build` | Pass; success |

The WebView side of the kit was not run here: no release build of `sorite-web` exists in this container, and building one was not needed to prove the kit. `--web` uses the same code path as the existing WebView scripts.

### Measurements

Virtual machine, software rendering. One run, advisory. Conditions: Linux 6.18, Intel Xeon 2.1 GHz (4 logical CPUs), 15.7 GiB, Xvfb 1920x1080, scale 1.0, no refresh rate, llvmpipe (Mesa 25.2.8), renderer glow with the mesh presenter, binary built from 3a487ed plus the NF-009 working tree. Raw file: `data/native-frontend-nf009-kit.json`.

| Measurement | Boundary | Result |
|---|---|---|
| Start-up to first frame presented | Inside the app | 123.0 ms |
| Typing, 100 KB Rust, frame CPU | Inside the app | p50 2.29 ms, p95 2.62 ms (200) |
| Idle memory after 12 s, `small.rs` | Process tree | PSS 104.5 MiB (one process) |
| Memory scopes, same run | Process tree | Frontend 104.5 MiB, document text 1 KiB, no services or other processes |
| `open50` | Steps inside the app | p50 17.4 ms, p95 20.2 ms per open; PSS 96.8 to 125.9 MiB |
| `split`, typing in two panes | Steps inside the app | p50 9.5 ms, p95 11.5 ms (100) |
| `multiselect`, 10 carets | Steps inside the app | p50 9.0 ms, p95 12.2 ms (50) |
| `idle`, 10 s window | Steps inside the app; CPU from `/proc` | 4 frame intervals; 0.14 CPU s over the whole workload (16 s) |
| `xready` | Outside the process (X11) | First pixels 114.3 ms, text shown 131.7 ms |
| `xlatency`, 100 KB Rust | Outside the process (X11) | p50 11.0 ms, p95 13.7 ms, max 18.8 ms (100, capture period 0.15 ms) |

### Parity lines closed

None: this package adds test and measurement infrastructure only.

### Pending verification

PV-7 added (external measurement on Windows, macOS and Wayland). The figures above are VM figures, covered by PV-2.

### Limitations and unverified behaviour

- External measurement exists for X11 only (PV-7).
- The document scope counts text bytes only; the core's other per-document state is inside the frontend line until the core reports it.
- The CI kit runs use debug builds and runners: they prove the kit works, and their figures are not comparable with release figures.
- The kit's WebView path was not exercised in this package.

## NF-010: Checkpoint A (foundation review)

**Stopped for the owner's review.** The foundation is in place and was reviewed: the editor view in the native app, the renderer and caret defaults, the accessibility and input foundations, the workbench model, the service boundary and the harness. The extended CI run found three regressions in the native app, and all three are fixed. No critical correctness, security or data-loss issue is carried forward. What is still unverified is hardware, real screen readers and real input methods, all listed below. None of it blocks this checkpoint by owner decision, and all of it blocks the default switch (NF-027).

### Review against ADR 0044 and the specification

| Rule | Finding | Evidence |
|---|---|---|
| Model and editor view are toolkit-free | Holds. `ide-workbench` and `ide-editor-view` name no egui, eframe, winit, wgpu or glow type; their only dependencies are Parley, fontique, swash, the Unicode crates and the core | `grep` over both crates; `Cargo.toml` of each |
| Views reach files, processes and paths only through the core | Holds, with three listed exceptions (AI view links, NF-020; the experiment slice, NF-011 and NF-012) | `tests/boundary.rs`, `views_reach_files_only_through_the_core` |
| No unsafe code | Holds in `ide-workbench`, `ide-editor-view` and `apps/desktop` | `grep unsafe` |
| Every queue, cache and buffer bounded | Holds: layout cache (aged per frame, capacity in pieces), glyph atlas (1024 × 4096 maximum, then cleared), long-line pieces (4 KiB lines, 2 KiB pieces), accessibility windows, tabs (8 groups, 20 closed), focus history (16), loose files (256), primary selection (1 MiB), dropped files (32), retained surfaces (4), diff text (4 MiB) | Constants in the crates; tests in each package section |
| Editor never waits on a workspace service | Holds | NF-008 `typing_never_waits_on_a_slow_or_lost_workspace` and `boundary_latency` |
| Hidden views build nothing | Holds | `ViewSet` counters (NF-007); `Host::paints` (NF-003) |
| Fonts never come from a workspace | Holds: fontique's system collection only | `ide-editor-view/src/layout.rs` |
| Trust, permissions and confirmations stay in the core | Holds: no NF package added a confirmation or a path around the core's checks | Packages 001 to 009; the boundary check |
| Shared crates changed only by agreement | Holds: NF-R1 (approved), NF-R3 (agreed, (1) done by Phase 3) | [Requests](#requests-for-shared-crate-changes) |

### Regressions found and fixed at this checkpoint

| Commit | What | Found by | Regression test |
|---|---|---|---|
| 06c1f21 | A jump to a location (a task's error) left focus in the panel. Since NF-006, editor shortcuts follow focus, so undo after the jump did nothing. A jump now focuses the editor, as the WebView reveal does | Real-tool acceptance tests (Rust, Python, C#) in extended CI 48551320953 | `a_jump_to_a_location_focuses_the_editor` |
| cd3356d | The editor's widget id depended on its place in the window. Closing the Problems panel changed it, and the editor lost the keyboard | Python real-tool acceptance in extended CI 48562350261 | `undo_works_after_jumping_from_the_problems_panel` |
| 7bdd919 | The scene snapshot counted glyphs, which depends on the font (JetBrains Mono draws `//` as one glyph). It failed on macOS and Windows | Extended CI 48562350261 | `the_scene_snapshot_does_not_depend_on_the_font` |

Phase 3's Windows test `writers_are_enumerated_and_agents_only_propose` (CRLF in its scan) was fixed by the Phase 3 queue in 96fe0ae and merged here.

### Security and correctness assessment

- **Trust boundaries.** The native app adds no new entry into the core: commands run through `execute_command_in`, and file access goes through the core. The boundary check keeps it that way in the fast tier.
- **Untrusted text.** File content reaches the editor view only. Shaping, bidirectional text and long lines are bounded (NF-002), and five minutes of arbitrary-text fuzzing finds no panic: `SORITE_FUZZ_SECONDS=300 cargo test --release -p ide-editor-view --test text_correctness arbitrary_text_never_panics` passed locally in 300 s and in CI.
- **Clipboard and drops.** Bounded (1 MiB primary selection, 32 dropped files); dropped files open through the core (NF-006).
- **Open defect (not critical).** NF-002's wrapped mixed-direction rows: in a 300-seed run, 5 generated lines with nested direction controls break one row differently from the unbroken line. This is a display issue with no data effect, and it stays a production requirement.

### CI and cross-platform evidence

| Run | Commit | Result |
|---|---|---|
| Extended 48551320953 | af04e00 (NF-006) | Linux, macOS, licences and docs passed. Windows: Phase 3 fixture failures (since fixed). Real toolchains: the focus regression above |
| Extended 48562350261 | 06c1f21 | Linux, docs, licences, .NET 10 and 11, WebView candidate on three systems passed. macOS and Windows: the snapshot font issue (fixed in 7bdd919), and on Windows the Phase 3 writer scan (fixed in 96fe0ae). Real toolchains: Rust passed; Python failed on the panel focus issue (fixed in cd3356d); C# hover with AI off timed out at `acceptance_tests.rs:1143`, which also failed at a41f6c9 (before NF-006) and is open |
| Extended with development builds | Checkpoint commit | Dispatched with this commit; results are reported in the thread, and any failure is fixed before NF-011 |

Locally (Ubuntu 24.04 container, rustc 1.97.0, Xvfb), after cd3356d: `cargo test -p axiom-desktop` passed 63 (4 ignored). The real-tool acceptance tests `rust_through_the_desktop_app` (rust-analyzer 1.97.0, lldb-dap 18) and `python_through_the_desktop_app` (pyright 1.1.414, pytest, debugpy) pass. C# was not run here (no .NET SDK or csharp-ls).

Evidence by source: Linux from the container and the CI runner; Windows and macOS from the CI runners only. No physical machine and no Wayland session was used.

### Measurements by scope: native and WebView, same workloads

Virtual machine, 4 vCPU (Xeon 2.1 GHz), 15.7 GiB, Xvfb 1920 × 1080, scale 1, no refresh rate, llvmpipe (Mesa 25.2.8). Release builds of both apps from 7bdd919. The native app ran with glow and the mesh presenter. Command: `kit.py run --native ... --web ... --tools ... --workloads open50,split,multiselect,idle --runs 3 --machine virtual`. Raw file: `data/native-frontend-nf010-kit.json`. Medians of 3 runs unless stated. Advisory.

| Measurement | Boundary | Native | WebView |
|---|---|---|---|
| Key to changed pixels, 100 KB Rust (100 keys) | Outside the process (X11) | p50 11.3 ms, p95 14.2 ms | p50 21.7 ms, p95 29.4 ms |
| First pixels after spawn | Outside the process (X11) | 116 ms (text shown 137 ms) | 159 ms (text not detected by `xready`) |
| Start-up to ready | Each app's own mark | 152 ms to first frame presented | 415 ms to ready (2,037 ms on the first, cold run) |
| Idle memory, whole tree, `small.rs` | Process tree (PSS) | 117.9 MiB, 1 process (one run) | 253.5 MiB, 5 processes (app 117.1, web content 114.3, network 21.5, sandbox 0.6) |
| Memory scopes, native | Process tree | Frontend 117.9 MiB, document text under 1 KiB, no services or other processes | Not split |
| `open50` per open | Each app's own steps | p50 18.0 ms, p95 21.7 ms; PSS 136.7 MiB at the end | p50 60 ms, p95 86 ms; PSS 388.6 MiB |
| `split`, typing in both panes | Each app's own steps | p50 10.0 ms, p95 12.5 ms; PSS 156.1 MiB | p50 62 ms, p95 77 ms; PSS 371.6 MiB |
| `multiselect`, 10 carets | Each app's own steps | p50 19.9 ms, p95 27.0 ms in this paired run; 9.3 to 9.6 ms p50 when run alone | p50 23 ms, p95 32 ms; PSS 350 MiB |
| `idle`, 10 s window | CPU from `/proc` | 0.14 CPU s over the workload (16 s); PSS 116.5 MiB | 0.13 CPU s; PSS 253.9 MiB |

Reading the figures:

- Key-to-pixels is the only row with the same boundary for both apps. The `steps` rows use each app's own marks: they come from the same workload definitions, but the two apps mark different points.
- Native `multiselect` doubled in the paired run. Run alone with the same binary, it was 9.3 to 9.6 ms (two runs). The paired figure is kept as measured. The likely cause is the WebView app's processes still settling from the previous step, but this is not proven.
- Native idle memory is 13 MiB above NF-009's figure (104.5 MiB). The NF-009 commit rebuilt and measured in the same session gives 119 to 120 MiB, against 115 to 116 MiB for the current code. So the rise comes from the VM session, not the code. Figures from different sessions are not compared.

### Renderer and caret decisions (ADR 0045)

**Confirmed, unchanged.** No measurement since NF-004 contradicts the defaults: glow with the mesh presenter on Linux, wgpu on Windows and macOS with a fallback, and a steady caret with software rendering. The paired run's key-to-pixels (p95 14.2 ms) is in line with NF-004 (14.1 ms on the 900 K file). ADR 0045 stays **proposed** for the owner's decision. It is provisional by rule until PV-4 is measured on hardware.

### Screen-reader and input-method protocols

Not run: no tester, physical machine or assistive technology was available. PV-5 and PV-6 stay open. The platform accessibility trees (AT-SPI, UI Automation, AX) and the X11 keyboard check still pass in CI.

### Parity list

Regenerated at the checkpoint commit and compared with the NF-001 list (see [Parity list](#parity-list)). The 013E freeze commit is ac92833. The only addition since NF-001 is Phase 3A Stage B's contributed views (`DeclarativeView.tsx`, PF-010) with their tests, which will be ported in NF-022. `parity_list.py` now also reads the page commands that PF-007 moved into the session host's table.

### Pending verification

No rows cleared. PV-7 was added in NF-009. The rows marked "first run wanted at checkpoint A" (PV-4, PV-5, PV-6) were not run, because no hardware or testers were available.

### Experimental builds

Both frontends' development builds come from the extended run dispatched on the checkpoint commit (jobs **WebView dev build** and **Native dev build**). They are unsigned run artifacts kept for 14 days. The run id is posted in the thread.

### Owner decisions needed

1. **Continue to NF-011** (shell: rails, docks, tabs, splits, status bar, palette, quick open, menus).
2. **ADR 0045:** accept the initial renderer, presenter and caret defaults as provisional (PV-4 on hardware before NF-027), or ask for changes.
3. **NF-002's open defect:** agree that it is fixed before checkpoint C (NF-026) rather than now.
4. **NF-R3 (2) and (3)**, toolchain and output invalidations: they wait for PF-011. Phase 3A Stage B is stopped for review, so the Development Environment and Output views keep pulling when shown until then (needed by NF-016 and NF-023).
5. **Hardware and testers:** who runs the kit, the screen-reader protocol and the input-method protocol on physical Windows, macOS and Linux (X11 and Wayland) machines, and when. They are required before NF-027 and wanted before checkpoint B.
6. **C# real-tool hover** (`acceptance_tests.rs:1143`): it has been open since before NF-006, and the cause is not found. Agree that it is investigated in NF-014 (language features), or earlier if it fails again on the checkpoint run.

### Owner decision, 2026-12-11

The owner approved checkpoint A, subject to green extended CI before NF-011, and decided:

1. Continue with NF-011 to NF-018 and stop at checkpoint B (NF-018) under the existing specification and review gates.
2. [ADR 0045](../adr/0045-initial-renderer-and-caret.md) is accepted provisionally. The defaults are glow on Linux, wgpu on Windows and macOS, a fallback to the other renderer, the mesh presenter by default, the retained presenter kept for tests and later optimisation, and an automatic caret that stays steady under software rendering. They stay provisional until physical hardware verification (PV-4). No other frontend or rendering framework is evaluated without evidence of a material problem.
3. NF-002's mixed-direction wrapping defect is deferred to before NF-026. Its failing seeds (48, 196, 205, 268, 289) and tests are kept. It remains a production requirement, not an accepted limitation.
4. NF-R3 (2) and (3): the pull-on-show adapters stay until PF-011, coordinated with the platform owner. The shared invalidations are consumed when they land, and the adapters are then removed.
5. Development continues without waiting for hardware or testers. Evidence is gathered progressively, preferably before NF-018. Every PV row stays mandatory before NF-027, and unverified behaviour is never marked verified.
6. Fix the C# real-tool hover failure at its root without weakening the test, fix the remaining Windows snapshot failure, and get green extended CI on all three systems.

Standing requirements added:

- Unsigned native development builds for the four targets at each checkpoint.
- The WebView workbench stays the default until NF-027 is approved.
- The editor view and workbench model stay toolkit-independent; security boundaries, resource bounds and shared-crate ownership stay as they are.
- Long-line editing performance is tracked in the remaining editor packages (NF-013, NF-014).
- Historical Axiom names (crate `axiom-desktop`, executable `axiom`, `AXIOM_CONFIG_DIR`) are reconciled with the Sorite branding in NF-027, with packaging and the default switch.
- The approved UI direction and parity requirements stay.
- Native and WebView measurements continue to be recorded side by side, and VM figures are never hardware evidence.
- No merge to main, release, production installer or new major dependency without approval.

### Fixes after the owner's review (checkpoint CI 48572970452)

| Commit | What | Regression test |
|---|---|---|
| eae7e49 | The scene summary still depended on the font on Windows (Consolas). The view's width in cells and the ink edge of `{` differed. Rectangles that reach the right edge now say so, and glyphs map to cells by their middle (wider glyphs by their left edge) | `the_scene_snapshot_does_not_depend_on_the_font` |
| 4ddca58 | **Root cause of the C# hover failure** (since NF-003): a pointer resting on a word asked the language server for hover on every frame, so it kept replacing a Show Hover asked from the keyboard. In the C# test the pointer rested on `s` while the caret was on `Classify`. It now asks once per rest, as the WebView editor asks on pointer movement only. The acceptance test is unchanged | `keyboard_hover_is_not_replaced_by_a_resting_pointer` (fails without the fix) |

Locally, after 4ddca58, `cargo test -p axiom-desktop` passed 64 (4 ignored), and `cargo test -p axiom-desktop acceptance -- --ignored --test-threads=1` passed all four. The versions were .NET SDK 10.0.405, csharp-ls 0.28.0, netcoredbg 3.1.3, rust-analyzer 1.97.0, lldb-dap 18, Pyright 1.1.414, pytest and debugpy.

### Limitations and unverified behaviour

- No new behaviour differences from the WebView workbench at this checkpoint; the [limitations page](./limitations.md#native-workbench-in-progress) is current.
- All figures come from one VM session with software rendering. Nothing here is a hardware claim.

## NF-011: Shell: rails, docks, tabs, splits, status bar, palette, quick open, menus

The native application now draws its shell from the workbench model: left and right rails, three docks with splitters, editor groups with tab strips, one picker for commands, files and symbols, the status bar from the core's registry, the Output view on the core's channels, and the run toolbar. User text in the shell is laid out by the editor view's layout. How it works: [shell](../architecture/native-frontend.md#shell).

### Changed files

- `crates/ide-workbench/src/model/`: `shell` (new: `Shell`, the shell's commands registered as frontend commands, `offered`, `ShellRun`), `palette` (new: commands, quick open with `#` symbols, choices), `status` (new: built-in status items from the presentation registry, `trust_label` moved here), `output` (new: core channels plus a Workbench channel), `events` (toolchain and output invalidations; `WITHOUT_EVENTS` now lists only `locations`).
- `crates/ide-workbench/src/{slice,workbench,session}.rs` removed: the Stage C comparison slice, unused by the product since the shell replaced it. The frozen experiment keeps its own copy. The boundary check's last exception (`slice.rs`) went with it, and `ide-vcs` is no longer a dependency of the crate.
- `crates/ide-editor-view/src/layout.rs`: `Shared::label`, `Label`, `LABEL_MAX_CHARS`; `tests/labels.rs` (new, five tests).
- `apps/desktop/src/shell_ui.rs` (new): the frame, rails, docks, view headers and menus, panel tabs, tab strips, the picker, the status bar and the Output view. `labels.rs` (new): editor-view labels in egui. `app.rs`: the shell replaces the app's own tabs, split, panel flags and palette dialogs; core invalidations are drained every frame. `editor_host.rs`: `focus_pane` replaces `unsplit`, and a pending focus request for another pane wins. Panels lost their own `open` flags; `ai_ui.rs`, `perf_workloads.rs`, `present.rs` adjusted.
- `apps/desktop/src/shell_tests.rs` (new, 10 tests) and `apps/desktop/snapshots/shell-{dark,light}.scene` (new); `ui_tests.rs` and `editor_tests.rs` updated for the shell. `Cargo.toml`: dev-dependency on `ide-core`'s `testing` feature.
- `tools/ci/test-tiers.toml` (`labels`), `.gitattributes` (LF for the shell snapshots).
- Docs: [shell](../architecture/native-frontend.md#shell), the [ADR 0040](../adr/0040-docked-views-and-workspace-layout.md) amendment (proposed), [limitations](./limitations.md#native-workbench-in-progress), [dependencies](../development/dependencies.md#native-frontend), this section.

### Decisions

- **The model owns the frame.** `Shell` holds the layout, groups, closed list, focus, built views and picker; egui keeps no state of its own. Panel sizes are copied into the layout after a drag, and an egui size left over from another layout is dropped (`forget_stale_size`).
- **Shell actions are frontend commands in the core's registry** (`view.splitEditor`, `view.toggleLeftSideBar`, `view.togglePanel`, `view.distractionFree`, `view.resetLayout`, `view.reopenClosedEditor`, `view.togglePinEditor`, `go.workspaceSymbol`, …), the same ids as the WebView workbench. The core checks them and answers `Frontend`, and the shell runs them.
- **Views come from the presentation registry.** A view is shown in a rail or menu only when the core's conditions hold. `ai` is always offered, as in the WebView (whose page declares it statically).
- **A document closes in the core only when no group shows it.** Closing one of two tabs of the same document keeps it open (ADR 0040 amendment, point 4).
- **User text uses the editor view's layout.** Tab titles, tab tooltips (paths) and status bar text go through `Shared::label` in a second `Shared` with the interface font family and size. Fixed interface words stay with egui. Other views move in their own packages (NF-012 to NF-017).
- **The status bar shows the folder's target connection** where the WebView shows its replica's sync state (the native shell edits the core's documents directly).
- **The experiment's slice model is removed rather than kept** (it was a Stage C comparison aid, and the frozen experiment has its own copy).

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Rails, three docks with splitters; show, hide, move, reorder, reset, distraction-free; layout per workspace | `shell::tests::dock_commands_change_and_store_the_layout`, `view_commands_toggle_their_view_and_skip_unavailable_ones`; `docks_follow_the_model_and_the_layout_is_kept_per_workspace`, `the_side_bar_width_is_the_layouts` (pointer drag), `the_rails_are_reachable_from_the_keyboard` |
| Tab strip per group: pin, drag, close, reopen, overflow; split groups | `shell::tests::tabs_split_pin_close_and_reopen`; `tabs_pin_split_close_reopen_and_drag` (pointer drag within and between groups, overflow menu, middle click); `editor_tests` split test (focus follows the clicked group) |
| Status bar items from the model | `status::tests` (three); `status_items_run_their_commands`; `the_shell_is_named_for_assistive_technology` |
| Command palette, quick open (files, `#` symbols), prompts | `palette::tests` (six); `the_palette_and_quick_open_work_from_the_keyboard`. Prompts are the app's existing dialogs (unchanged here, NF-024) |
| Menu bar, native on macOS; context menus; popups out of the window | Menu bar drawn in the window with the View menu from the model; tab and view context menus. **Gaps:** no native macOS menu (it needs a new dependency such as `muda`, which needs the owner's approval), popups stay inside the window, context menus open with the pointer only |
| Run toolbar bound to task and debug commands | `the_shell_is_named_for_assistive_technology` (buttons by command title) |
| User text shaped by the editor view's layout, with fallback and emoji | `labels.rs` tests (bidirectional, CJK, ellipsis, bounds, cache); `tab_titles_are_laid_out_by_the_editor_layout` |
| Toolkit-free model; no egui state the model does not own | The model's tests run without a window; panel sizes round-trip (`the_side_bar_width_is_the_layouts`) |
| Views reach services only through the core | `tests/boundary.rs` now has no exceptions in the crate; `views_reach_files_only_through_the_core` |
| Keyboard reachable, role and name for every control | `the_shell_is_named_for_assistive_technology` (`assert_every_control_named`, `selected` on tabs), `the_rails_are_reachable_from_the_keyboard`, the picker by keys only. **Gap:** splitters resize with the pointer only |
| A hidden view builds nothing | `views::tests::a_hidden_view_builds_nothing_and_refreshes_once_when_shown` (NF-007), and the app builds views through `ViewSet::frame` only when shown (Tasks, Debug, AI and Output load on first show) |
| The editor never waits on a workspace service; slow and disconnected states | `a_slow_or_disconnected_folder_never_blocks_the_shell` (NF-008's `TestTarget` with 2 s latency, then disconnect and reconnect: frames keep coming, the status bar shows the state, editing continues) |
| Bounds | Picker: 50 rows, query 512 bytes, symbols asked 150 ms after the last key. Groups 8, closed 20. Output: four pages per pull, trimmed to the core's `MAX_LINES`; Workbench channel 200 lines. Labels: 1,024 characters, shared layout cache bound |
| Trust, sharing and approvals stay in the core | The status items run `workspace.trust`, `workspace.restrict`, `workspace.allowSharing` and `workspace.denySharing` through the core; trusting is still confirmed first (`status_items_run_their_commands`) |
| Scene or picture snapshots in both themes | `the_shell_scene_in_both_themes` (tree plus large fills; font-independent, runs on all three systems) |
| Port `dock.ts`, `tabsModel.ts`, `commandModel.ts` cases | Done in NF-007 (model); the shell's `src-tauri/tests/workbench.rs` behaviour (layout persistence) is covered by `docks_follow_the_model_and_the_layout_is_kept_per_workspace`. Recent folders stay the app's existing menu |
| Amend ADR 0040 | [Amendment](../adr/0040-docked-views-and-workspace-layout.md), proposed |
| Real-window check on three systems; HiDPI and fractional scaling | Not done here: **PV-8** |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, Xvfb for the window-free UI tests.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy -p ide-workbench -p ide-editor-view -p axiom-desktop --all-targets -- -D warnings` | Pass |
| `xvfb-run -a cargo test -p axiom-desktop` | Pass: 74, 4 ignored (the ignored real-tool acceptance tests, as before) |
| `cargo test -p ide-workbench` | Pass: 65 unit tests (the slice model's four tests went with it), `boundary` 1, `editing` 3, `keyboard_reference` 1, `workbench_model` 2, `workspace_boundary` 4 |
| `cargo test -p ide-editor-view` | Pass, including `labels` 5 |
| `python3 tools/ci/selection.py check-tiers`; `python3 tools/ci/test_selection.py` | Pass (29 tests) |
| `cd docs && npm run build` | Success (the CSS minimizer's font-size warning is pre-existing) |

The WebView workbench (`apps/desktop-web`) is unchanged by this package.

### Measurements

None in this package. The shell's typing, idle and memory figures are measured with the NF-009 kit at checkpoint B (NF-018).

### Parity lines closed

From the [parity list](#parity-list): the page commands `view.splitEditor` and `go.workspaceSymbol`; the shell parts of `App.tsx` (toolbar, rails, docks, editor tabs, bottom panel, status bar), `CommandPalette.tsx`, `QuickOpen.tsx`, the `Splitter.tsx` pointer behaviour, and the palette and quick-open keys (ArrowUp, ArrowDown, Enter, Escape). Registry commands `app.nextTab`, `app.previousTab`, `view.commandPalette`, `go.quickOpen`, `view.toggleProblems`, `search.findInFiles` (opens the view) and the trust and sharing commands from the status bar.

**Open shell gaps**, carried to the checkpoint B review: the native macOS menu bar (new dependency), popups outside the window, keyboard resizing of splitters (`Splitter.tsx`: arrows, Home, End), context menus from the menu key or Shift+F10 (`App.tsx`), and status items with capability text (NF-022).

### Pending verification

PV-8 added (the shell in a real window, three systems, three scales).

### Limitations and unverified behaviour

- The gaps above; see [limitations](./limitations.md#native-workbench-in-progress).
- Most views inside the shell are still the egui application's own and draw file names with the toolkit (boxes for characters its fonts lack), until NF-012 to NF-017.
- Nothing here was seen in a real window or on hardware.

## NF-012: Explorer, file operations, local history

The Explorer, file operations and Local History are now the workbench model's, drawn by the native application, with the WebView's behaviour. How it works: [Explorer, file operations and local history](../architecture/native-frontend.md#explorer-file-operations-and-local-history).

### Changed files

- `crates/ide-workbench/src/model/`: `explorer` (new: `Key`, `Explorer` with lazy flattening, keyboard navigation, reveal, rows with change marks and badges, root rows), `files` (new: place parsing and display, duplicate names, transfer plans, preview, run, operations, undo), `history` (new: the active file's copies, deleted files, `HistoryView` with one waiting read, Clear confirmation, operation status, ages), `shell` (`workspace.addFolder`, `workspace.openFile`, `workspace.saveAs` as frontend commands). Tests: `tests/explorer.rs` and `tests/files.rs` (new), unit tests in each module.
- `crates/ide-workbench/examples/explorer_scale.rs` (new): the million-entry measurement.
- `apps/desktop/src/explorer.rs` (rewritten): the virtualised tree with editor-view labels, a roving tab stop, keys, row and folder menus. `history_ui.rs` (new): the Local History view. `app.rs`: dialogs `ConfirmRootPermission` and `Transfer`, Compare with a title (disk or a copy), workspace folder commands with native choosers, the layout switched when a saved workspace is opened. `shell_ui.rs`: the Explorer header and folder actions, the History view offered (`localHistory`).
- `apps/desktop/src/explorer_tests.rs` (new, 7 tests); `ui_tests.rs`, `ui_kit.rs`, `editor_tests.rs` updated for tree items; shell snapshots gained the Local History rail tab.
- `tools/ci/test-tiers.toml` (`explorer`, `files`).
- Docs: [architecture](../architecture/native-frontend.md#explorer-file-operations-and-local-history), [limitations](./limitations.md#native-workbench-in-progress), this section.

### Decisions

- **Rows are named by folder and relative path** (`Key { root, rel }`); a local path is made only where the core is called (`to_local`, `from_local`), as NF-008's boundary requires.
- **Move To… and Copy To… show the steps first.** The dialog shows the core's preview live as the destination is typed; the button is enabled only when the preview has steps. Duplicate runs at once (its name is chosen by the core's `duplicate_name`), as in the WebView.
- **Local History restore is the review dialog**, as in the WebView: nothing is written until the change is applied and saved.
- **Focus by row index.** A click or key gives the model the row's index (`focus_row`); finding a row by its key reads every row, which `explorer_scale` showed costs 256 ms at a million rows (now 27 ms when it is needed, after a change above the focus).

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Virtualised tree over lazily listed folders | `folders_are_read_when_expanded_and_keys_walk_the_tree`; `the_tree_is_named_with_levels_and_expansion`; `explorer_scale` (below) |
| Multi-root with labels; per-root trust and permissions | `several_folders_are_top_level_rows_with_their_state`; `several_folders_are_rows_with_their_own_menu` (remove, reorder, trust asks first) |
| Version-control and ignore badges | `badges_read_like_the_webview`; row names carry the change (`doc.txt, modified`) |
| Create, rename, delete, duplicate, move to, copy to with preview; undo; partial failure | `duplicate_move_and_undo_with_a_preview_first`, `places_are_typed_with_the_folder_label_when_there_are_several`; `duplicate_and_move_to_show_the_steps_before_running`; `operations_read_like_the_webview` |
| Workspace folders: add, remove, reorder, open and save workspace files | Commands registered and run through native choosers (`app.rs`); remove and reorder in `several_folders_are_rows_with_their_own_menu`. The choosers themselves are seen only in a real window (**PV-9**) |
| Local history: enable per root, browse, compare, restore reviewed, deleted files | `local_history_compares_and_restores_through_review` (opt in, two copies, Compare, Restore opens the review, Clear asks first); deleted files use the same restore path |
| External changes through core events | The tree is flattened again when the core's tree version changes (`refresh` stamp); `folders_are_read_when_expanded_and_keys_walk_the_tree` |
| Keyboard only; every control named | `the_tree_works_from_the_keyboard_alone` (arrows, Home, End, Enter, Shift+F10); `assert_every_control_named` in the tree and history tests |
| User text by the editor view's layout | `names_are_laid_out_by_the_editor_layout` (names with emoji and right-to-left text); history entries, deleted files and operations use labels |
| Slow and disconnecting workspace | `a_slow_folder_shows_loading_and_never_blocks` (NF-008's `TestTarget`, 2 s latency then disconnect: frames continue, *Loading…* shown) |
| A hidden view builds nothing | `Explorer::flattens` counts flattening; a hidden Explorer is not drawn and never flattens. The History view reads the core only while drawn |
| Bounds | Shown steps 50, conflicts 10, listed operations 20, deleted files 500, one waiting copy read, copy ids 128 bytes; the core's 5,000 entries a folder |
| Scene snapshots in both themes | The shell scenes include the tree rows and the Local History tab |
| Port the WebView and session-host tests | `explorer.test.ts`: depth-first rows and parents ported (`tests/explorer.rs`, `keys_know_their_parents_and_what_they_contain`); its search cases belong to NF-015 and `#` to the NF-011 picker. `history.test.ts`: operation status ported; times differ (limitation); the two review-dialog cases (operations listed in a review) move to the review port in NF-020. `fileNames.test.ts` checks the WebView page's own source names and does not apply. `src-tauri/tests/files.rs` and `history.rs`: covered by the model tests and `local_history_compares_and_restores_through_review` |
| Real-window check on three systems | Not done here: **PV-9** |

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, Xvfb for the UI tests.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` | Pass |
| `xvfb-run -a cargo test -p axiom-desktop` | Pass: 81, 4 ignored (the real-tool acceptance tests, as before) |
| `cargo test -p ide-workbench` | Pass: 71 unit tests, `explorer` 2, `files` 2 and the earlier targets |
| `python3 tools/ci/selection.py check-tiers`; `python3 tools/ci/test_selection.py` | Pass |
| `cd docs && npm run build` | Success |

The WebView workbench (`apps/desktop-web`) is unchanged by this package.

### Measurements

`cargo run --release -p ide-workbench --example explorer_scale -- 200 5000`: 200 folders of 5,000 empty files, all expanded. Virtual machine, 4 vCPU Intel Xeon 2.1 GHz, Linux 6.18, release build, no window (model only). Advisory; not hardware evidence (PV-2, PV-9).

| Measure | 100,020 rows | 1,000,200 rows |
|---|---|---|
| Listing every folder (core, background) | 126 ms | 1,384 ms |
| Flattening all rows after a change | 5.4 ms | 73 ms (max 99) |
| One screen of 50 rows | 0.014 ms | 0.013 ms (p95 0.019) |
| A key (Up) | 0.001 ms | 0.001 ms |
| Focus a clicked row | 0.001 ms | 0.001 ms |
| Find a row by key (after a change above it) | 1.7 ms | 25 ms (256 ms before the fix above) |
| Resident memory after listing | 42 MiB | 277 MiB (about 290 bytes a row, mostly the core's tree) |

A frame at a million rows costs what it costs at a hundred. A change in such a tree costs a few frames for the flattening; flattening incrementally is a follow-up if real trees show it.

### Parity lines closed

From the [parity list](#parity-list): `Explorer.tsx`, `HistoryPanel.tsx` and `roots.ts`; the commands `workspace.addFolder`, `workspace.openFile`, `workspace.saveAs`, `file.new`, `file.rename`, `file.delete` from the Explorer menu; the Explorer and folder context-menu entries (New File…, New Folder…, Add Folder to Workspace…, Remove Folder from Workspace); the empty state *Open a file from the Explorer*. The Explorer's version-control entries (Show History, Open in Merge Editor, ignore rules) arrive with version control in NF-019.

### Pending verification

PV-9 added (Explorer and Local History in a real window on three systems; the large tree on physical machines).

### Limitations and unverified behaviour

- Local History shows relative times where the WebView shows the local time or date.
- The tree container is not a named *Files* tree for assistive technology; its rows are tree items with level and state.
- Move To… and Copy To… preview synchronously on the interface thread (the core's `preview_resources` reads the disk); a slow disk delays the dialog's frame.
- A reviewed change with file operations does not list them in the native review dialog yet (NF-020).
- Nothing here was seen in a real window or on hardware.

## NF-013: Editor features and multi-caret correctness

The native editor has the WebView editor's editing features, and several carets type through the core's rules at every caret (NF-R12). Guide: [editing in the native editor](../guides/editor.md).

### Changed files

- `crates/ide-editor-view`: `lines.rs` (new: line operations as one computed edit, CodeMirror's semantics), `structure.rs` (new: indentation folds and sticky headers, bounded scans), `view.rs` (folds, sticky headers, column selection on Alt+drag, gutter mark shapes `Chevron`, `Bar`, `Wedge` and the `EDGE_COLUMN` between line numbers and text, `set_affinity`), `lib.rs` (`Intent::Replace`, `Action::Lines`, `Source::line_break`, `Guides`).
- `crates/ide-workbench/src/model/`: `folding` (server ranges, else indentation; folds carried through edits), `snippets` (tab stops through the change feed, live templates), `changes` (change marks from the core's hunks, carried through edits), `brackets` (bracket matching), and the commands in `shell`, `keymap` and `app_menu`. `doc.rs`: `Intent::Replace`, `map_offsets`, `select_chars`, `Affinity`, `rainbow_spans`.
- `apps/desktop/src/editor_host.rs`: fold column and keys, guides, rainbow brackets, sticky scroll, Tab and Escape for snippets, Surround With, change marks, find marks, bracket marks, caret affinity. `app.rs`: line, fold and surround commands, format on save, the find bar's matches and count, the core's diff notifications. `workflows.rs`: the find bar's *n of m*.
- `tools/native-frontend/multicaret_vectors.mjs` (new) and `apps/desktop-web/tests/typing-vectors-multicaret.json` (new, generated data; the WebView workbench's code is unchanged).
- Tests: `ide-editor-view` `features.rs` and unit tests; `ide-workbench` `editing.rs`, `change_marks.rs` (new); `apps/desktop` `editor_tests.rs`, `ui_tests.rs`.
- Docs: [editing guide](../guides/editor.md) (new), [limitations](./limitations.md#egui-fallback), the [UI inventory](./unified-ui-inventory.md), this section.

### Decisions

- **Typing rules stay in the core.** The view computes only edits that are not typing rules: line operations, column selection, folds, and pastes and cuts of several pieces. Typing, Enter, Backspace, Delete and Tab with several carets now reach the core as the same command as with one (`Intent::Type`, `Newline`, ...), after the view's selections are made the core's (`Ide::set_selections`); the core applies its rules at each caret in one undo step (NF-R12). Line operations reach the core as one replacement with the selections afterwards (`Intent::Replace`), one undo step.
- **Multi-caret reference from the WebView's own code.** The 1,650 cases are generated by running the WebView's `conveniences.ts` and CodeMirror rather than written by hand. The part the WebView does not export is mirrored, and checked against the core's 1,150 single-caret cases. They are in a file of their own: the core's file is regenerated from the core.
- **Presentation state follows the text through the core's change feed.** Folds, snippet stops and change marks are kept as UTF-16 offsets and moved with `doc::map_offsets`: a start keeps left of an insert at it and an end takes it. When the feed no longer reaches back, they are dropped. The text is never touched.
- **Caret affinity is the view's.** The core keeps positions only. The view remembers affinity for the last 32 selection sets, so undo and redo get it back, and carets carried through an edit keep theirs.
- **Change marks are drawn here; acting on them belongs to version control.** The preview with Revert, Alt+F5 and the annotations gutter come with NF-019, which owns `changes.ts` and `annotations.ts`. A click on a change mark never sets a breakpoint.
- **Fold keys are the editor's own.** The key map cannot hold bracket keys yet, so Ctrl+Shift+[ and ] and Ctrl+Alt+[ and ] are handled in the editor. The fold commands are in the palette and the View menu.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Find and replace with the core's search | Existing find bar (`ui_tests` find and replace); every match marked and *n of m*: `find_marks_every_match_and_counts_the_selected_one` |
| Folding (server ranges, else indentation) with persistence | `folds_follow_their_block_through_edits`; `blocks_fold_by_key_and_gutter_and_stay_folded_through_edits` |
| Indent guides; rainbow brackets | `indent_guides_follow_the_setting`; `rainbow_brackets_count_depth_and_skip_strings_and_comments` |
| Sticky scroll | `sticky_scroll_pins_the_enclosing_headers_and_goes_to_them`; `sticky_scroll_is_on_and_toggles_for_every_editor` |
| Snippets with tab stops; templates and surround | `templates_expand_and_tab_stops_follow_typing`; `surround_templates_wrap_the_selection`; `tab_expands_live_templates_and_walks_their_stops`; `escape_ends_a_snippet_session`; `surround_with_wraps_the_selection_with_the_picked_template`; `live_templates_match_whole_words_and_prefer_the_longest` |
| Line operations | `line_operations_go_through_the_core_as_one_undo_step`; `line_keys_move_copy_and_delete_lines_as_the_webview_editor`; `lines` unit tests |
| Format on save and range | `save_formats_first_when_format_on_save_is_on`; Format Document and Format Selection are core commands (inventory) |
| Gutter: numbers, folds, breakpoints, change marks, annotations | Folds and breakpoints above; `marks_come_from_the_core_and_follow_edits_until_it_diffs_again`; `change_marks_show_beside_lines_changed_since_the_index`. The annotations gutter belongs to NF-019 |
| Decorations: diagnostics, highlights, inlays, ghost text, lens anchors | Diagnostics and highlights (the core's decorations) and ghost text were drawn before this package (NF-003) and are unchanged. The view draws inlays, which carry the predictions' notes and ghost text today; inlay hints and code lenses come with NF-014, which owns them (its task lists both). Bracket matching added: `brackets_match_around_the_caret_and_skip_strings`, `the_bracket_at_the_caret_and_its_partner_are_marked` |
| Multi-caret typing rules in the core | `multicaret_vectors_pass_through_the_view_as_the_core_types_them`: all 1,650 cases typed through the view give exactly the core's result (text and selections); the core's own test lists the two deliberate differences from CodeMirror (102 cases; [limitations](./limitations.md)). `backspace_at_several_carets_deletes_a_whole_grapheme_at_each`; `several_carets_edit_as_one_transaction` |
| Caret affinity survives undo, redo, external edits | `caret_affinity_survives_undo_redo_and_edits_made_elsewhere` |
| Column selection and add-caret commands | `alt_drag_selects_a_column_on_every_line`; Ctrl+Alt+Up and Down and Alt+click from NF-003 |
| Property test: several carets with undo and redo | `several_carets_undo_and_redo_through_the_core` (8 seeds, 120 edits each); `view_and_core_never_diverge` (NF-003) |
| Tool windows keep the editor's state (unified UI) | `tool_windows_shown_hidden_and_resized_keep_the_editor_state`: every tool window shown and hidden, the three docks resized; text, selections, scroll, view, focus and undo unchanged |
| Port the editor modules' tests | `snippets.test.ts` (3 of 3), `sticky.test.ts` (indentation and bounds; the outline case is NF-014's), `conveniences.test.ts` (the vectors). `find.ts`, `folding.ts`, `guides.ts` and `split.ts` have no tests of their own in the WebView; `changes.ts` and `annotations.ts` belong to NF-019 |

### Unified UI

The editor chrome from UI-007 is extended, not redrawn. Every colour comes from the theme or the shared tones: guides from the foreground, rainbow brackets from the six tones, change marks green, information and error, and find, snippet and bracket marks from the highlight colour. Find and Surround use the shared picker and find bar, and every command is in the registry, the key map and the application menu. Showing, hiding and resizing tool windows keeps the editor's state (test above).

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, Node 22.23, Xvfb for the UI tests.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy -p ide-editor-view -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` | Pass |
| `cargo test -p ide-editor-view`; `cargo test -p ide-workbench` | Pass |
| `xvfb-run -a cargo test -p axiom-desktop` | Pass: 131, 4 ignored (the real-tool acceptance tests, as before); again after NF-R12 was merged: same |
| `node --experimental-strip-types tools/native-frontend/multicaret_vectors.mjs --check` | 1,650 cases up to date; 1,150 single-caret cases agree with the core |
| `cargo test -p ide-workbench --test editing` (after NF-R12) | Pass: 1,650 of 1,650 multi-caret cases as the core types them; the text equals CodeMirror's in at least 1,548 |

### Pending verification

None added. The editor's features were checked headless (egui_kittest) and are covered by PV-3, PV-6 and PV-8 for real windows, input methods and screen readers.

### Limitations and unverified behaviour

- With several carets, the core applies its rules at each caret where CodeMirror lets the main caret decide, and Backspace in leading blanks deletes one character (the two differences the core lists).
- Change marks have no preview, Revert or navigation, and there is no annotations gutter (NF-019).
- There is no editor context menu yet; Surround With Template… is in the Edit menu and the palette.
- Fold keys are not in the key map, so they cannot be rebound.

## NF-014: Language features in the editor

The native editor shows what the core's language intelligence delivers, as the WebView editor does. It adds the Structure tool window, a symbol path in the breadcrumbs and an editor context menu from the command registry. Guide: [language features](../guides/editor.md#language-features).

### Changed files

- `crates/ide-editor-view`: `Inlay.background` (hint pills), drawn in `layout.rs`.
- `crates/ide-workbench/src/model/`: `semantics` (new: which results to ask for, when, for which lines; carries them through edits; bounded), `structure` (new: the Structure tree with filter, folds, follow caret and keyboard), `app_menu::editor_context` (the context menu from the registry), `shell` (commands `editor.codeLensActions`, `edit.cut`, `edit.copy`, `edit.paste`, `schema.download`, `view.outline`, and the shell's entries in the editor context menu), `views` (the outline view is *Structure* on the right bar). `doc.rs`: diagnostic underlines take the theme's colours.
- `apps/desktop`: `editor_host.rs` (semantic colours, occurrences, hints, lenses at the line end, a lens click, a right click that moves the caret, the clipboard commands, the caret rectangle for the menu), `structure_ui.rs` (new), `shell_ui.rs` (Structure view, breadcrumb symbols), `app.rs` (Code Lens Actions picker, context menu, Download Schema dialog), `clipboard.rs` (`system_text`), `components.rs` (`context_menu_at`), `Cargo.toml` (arboard on every platform).
- Tests: `ide-workbench` `tests/semantics.rs` (new), unit tests in `semantics`, `structure`, `app_menu` and `shell`; `apps/desktop` `ui_tests.rs` (7 new tests); shell scene snapshots (one line: the Structure button).
- Docs: [editing guide](../guides/editor.md#language-features), [limitations](./limitations.md#egui-fallback), [dependencies](../development/dependencies.md), the [UI inventory](./unified-ui-inventory.md), this section.

### Decisions

- **Requests follow what is shown.** Colours, lenses and the outline are asked for after a 400 ms typing pause, hints for the visible lines plus 60 on either side after 150 ms, and occurrences for a resting caret after 250 ms. A request the core refuses while the server starts is retried five times, two seconds apart and then longer. Nothing is asked for a hidden editor (`nothing_is_asked_for_what_is_not_shown`).
- **Old results follow the text until new ones come.** The core keeps one answer per revision. The model moves the last answer through the change feed (`doc::map_offsets`; token and occurrence ranges do not grow at their ends) and marks the outline as not current. Results are bounded: 100,000 tokens, 4,096 hints, 2,048 lenses, 4,096 occurrences, labels of 120 characters, and a cache of 1,024 lines.
- **Code lenses sit at the end of their line.** This is JetBrains' *right of the declaration* code vision placement, and it keeps lines from moving as lenses arrive. The WebView draws them above the line ([limitations](./limitations.md#egui-fallback)). Only lenses the core allows can be clicked.
- **The context menu comes from the registry.** It lists every command marked for `editorContext` (built-ins, extensions' and the shell's), grouped by category, with the titles, shortcuts and enablement of the application menu, as the WebView lists them. Cut, Copy and Paste are shell commands so the menu runs through the one command path; their keys still go through the windowing layer.
- **arboard on every platform.** The menu's Paste must read the clipboard, which egui only does for a paste key. arboard 3.7 is already in the tree on all three platforms through eframe, with the same features, so no crate is added ([dependencies](../development/dependencies.md)).
- **A refresh or a dropped request is asked again, boundedly.** When a server asks the client to refresh (rust-analyzer does once it has indexed), the core drops what it held and counts the refresh (`Ide::semantic_refreshes`, NF-R14); the model asks again once when the count moves. rust-analyzer also drops some requests while busy, so a request the core took but that stays unanswered for 2 s is asked again, at most 5 times per revision. The client declares refresh support (NF-R16). Found with screenshots against real rust-analyzer, where hints were missing until the first edit.
- **Schema downloads are confirmed in the app.** The status entry and the palette command open a first-party dialog with the WebView host's wording, Cancel first; only then is the core called with the confirmation.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Diagnostics in the editor and gutter; hover; completion with documentation and snippets; signature help | Drawn before this package from the core's decorations and popups (`semantic_features_through_the_real_ui`, NF-003 and NF-013 tests); underlines in the theme's roles. Neither workbench marks diagnostics in the gutter ([limitations](./limitations.md#egui-fallback)) |
| Inlay hints, semantic tokens over syntax, occurrences, code lenses (client allow-list) | `results_arrive_for_the_revision_and_follow_typing_until_asked_again`; `language_results_are_drawn_in_the_text`; `code_lens_actions_run_a_lens_the_client_allows`; token decoding unit tests (UTF-16, unknown types, modifiers) |
| Outline and breadcrumbs | `structure_lists_the_outline_follows_the_caret_and_moves_it`; `breadcrumbs_end_with_the_symbols_at_the_caret`; `structure` unit tests; `view_commands_toggle_their_view_and_skip_unavailable_ones` (Show Structure) |
| Definition, implementations, references, call and type hierarchy, locations | Core commands in the palette, menus and keys (inventory); from the context menu: `the_editor_context_menu_runs_language_and_clipboard_commands`. Go to declaration has no core request (open) |
| Code actions, refactors, organise imports, rename, reviewed edits | Native since NF-011 and NF-012 (palette, Quick Fix, Rename dialog, review dialog); rename and quick fix also in the context menu |
| Schemas: status, download prompt, completion and hover | `a_remote_schema_downloads_only_after_the_person_agrees`; completion and hover from schemas are the core's and reach the editor's popups unchanged |
| Markdown links | `go_to_definition_follows_a_markdown_link` |
| Language status in the status bar | Native since NF-011 (`model::status`, port of `languageStatus.test.ts`) |
| Real servers that answer early or drop requests | `results_asked_while_the_server_indexed_are_asked_again_when_it_refreshes` (fake server's `--indexing`); `an_unanswered_request_is_asked_again_a_bounded_number_of_times`; real rust-analyzer 1.97 in a real window: all hints without an edit (screenshots below) |
| Slow workspace: pending and stale states, input never blocked | `a_slow_server_never_holds_the_editor_and_old_results_stay_marked` (1.5 s per answer: updates return at once, results carried and marked not current). Disconnection of a language server is the core's *crashed* status (NF-011) |
| Port `semantics.test.ts` and the session-host language tests | Revision-bound results and retries: `results_arrive_…` and the `Ask` retries. Anchors through edits: the carry through the change feed (same test); the *length mismatch* case does not apply, because the native editor reads the core's text instead of a copy. *Nothing dispatched when nothing changed*: `Semantic::version` and `nothing_is_asked_…`. Preferred code action: the native Quick Fix (NF-011). Every view of a document: one `ViewState` per document, invalidated from `Invalidation::Semantics`. Outline for the confirmed revision and dropped for another: `results_arrive_…`. Token decoding: unit tests |
| Keyboard and accessibility | Structure rows are tree items with level, expanded and selected state and one tab stop; arrows, Home, End and Enter. Breadcrumb symbols are links. The context menu opens by Shift+F10 and the menu key (test above) |

### Unified UI

Structure is a registered right tool window on the shared bar, drawn with the shared labels, tokens, selection and focus ring. The breadcrumb symbols use the row's small muted style. The context menu uses the application menu's entries and the shared context-menu component. Lens and hint colours come from the theme (hint pills are the gutter colour on a tint, runnable lenses the information colour), and diagnostics use the theme's error, warning and information roles.

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, rust-analyzer 1.97.0, Xvfb for the UI tests and screenshots. Run on 739418d plus the close-out changes (after merging the Phase 3 branch with NF-R14, NF-R15 and NF-R16); the real-window check and the workbench and desktop tests repeated after merging the Phase 3 lens fix (462ea44).

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy -p ide-editor-view -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` | Pass |
| `python3 tools/ci/unsafe_check.py` | Pass (38 manifests) |
| `cargo test -p ide-editor-view` | Pass |
| `cargo test -p ide-workbench` | Pass: 170 (the inventory page regenerated once for the commands NF-R15 put in the context menu) |
| `xvfb-run -a cargo test -p axiom-desktop` | Pass: 138, 4 ignored (the real-tool acceptance tests, as before) |
| Real window against rust-analyzer (screenshots) | Hints, colours, occurrences, Structure, breadcrumbs and the context menu shown; after 462ea44, rust-analyzer's *implementations* lenses ("3 implementations") at the end of the struct lines |

### Screenshots

Real window (Xvfb, 1600×1000, glow in software) with real rust-analyzer 1.97 on a small Cargo project: `nf014-structure-breadcrumbs-dark.png`, `nf014-context-menu-dark.png`, `nf014-inlay-hints-dark.png`, `nf014-structure-hints-light.png`, `nf014-lenses-dark.png` in the project files (`unified-ui/`).

### Pending verification

None added. Real windows, screen readers and input methods remain under PV-3, PV-6 and PV-8. The context menu's Paste reading the clipboard was exercised on Linux (X11, Xvfb) only.

### Limitations and unverified behaviour

- rust-analyzer's *Run* and *Debug* lenses stay off: the client announces only `rust-analyzer.showReferences` (462ea44), so rust-analyzer sends its *implementations* and *references* lenses. Run and Debug lenses are a separate Phase 3 package.
- Code lenses at the end of the line (see decisions).
- Go to declaration has no core request.

## NF-015: Search, problems, inspections, workspace symbols

Find in Files and Problems are native tool windows on toolkit-free models, replacing the slice panels. Workspace symbols were already in Search Everywhere (NF-011). Guide: [Search and Problems](../guides/search-and-problems.md).

### Changed files

- `crates/ide-workbench/src/model/`: `search` (new: fields, scope globs, hits grouped by file, rows, keyboard selection, status wording, stale and disconnected notes, replace all or per file as a proposal), `problems` (new: group by file or project, severity and text filters, inspection choices, profiles, rows and keyboard).
- `apps/desktop`: `search_ui.rs` and `problems_ui.rs` (new), `components.rs` (`tree_row`, shared by both), `app.rs` (actions: open, quick fixes, inspections, profile, replace), `shell_ui.rs` (opening Search focuses its field), `toolbar_ui.rs` (Keymap picker in Keyboard Shortcuts), `workflows.rs` (the slice's search panel removed), `perf_workloads.rs`.
- Tests: `ide-workbench` `tests/search_problems.rs` (new, 4) and unit tests in `search` (5) and `problems` (5); `apps/desktop` `ui_tests.rs` (2 new), `shell_tests.rs` (1 new; the rail test now expects focus in the search field), `editor_tests.rs` (row label); shell scene snapshots (the Problems header).
- Docs: [Search and Problems](../guides/search-and-problems.md) (new), [limitations](./limitations.md#egui-fallback), this section.

### Decisions

- **Rows index the core's hits.** The view groups the core's hit list by file without copying it and builds only the rows in sight (`show_rows`). The core bounds the search (5,000 matches, 50,000 files, 2 MiB per file); the view adds no queue.
- **The selection is kept by what it shows** (file, line, column), so streaming results do not move it.
- **Replace is a reviewed proposal.** *Replace All…* and *Replace in This File…* both use the core's `proposal_from_search`; the per-file one keeps that file's changes. Nothing is written before the review dialog.
- **Stale and disconnected are said, not hidden.** Results are marked out of date when an open document changed after the search; roots whose machine is disconnected are named. Search itself is not gated by targets (PF-006A).
- **Names go through the resources model.** File names and suppression paths come from `model::resources` (the boundary lint refuses separator rewriting in the model).
- **Problems groups by project** with the language modules' projects, else the root, and keeps file grouping as the default.
- **Opening Search takes the keyboard**, as in other IDEs; the rail button still collapses the side bar again. Found in the real window.
- **Keymap picker** (asked by the owner through the extensions thread): until the native Settings window (NF-023) it sits at the top of Keyboard Shortcuts and lists the core's base keymaps.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Find in files: streaming over dirty buffers, scopes, exclusions | `results_group_by_file_include_unsaved_text_and_replace_after_review`; `options_and_scope_narrow_the_search_and_rerun_it`; `find_in_files_results_are_reached_and_opened_with_the_keyboard` |
| Replace with preview | Same test (proposals per file and for all, nothing written); `replace_in_files_is_reviewed_before_buffers_change` (review dialog, partial accept) |
| Problems: grouping, filtering, inspection levels, suppress, profiles | `problems_group_filter_and_follow_inspection_changes` (fake server's errors and linter warnings; suppress in a file, turn a rule off, saved); `problems_are_filtered_and_inspections_change_from_the_menu` (keyboard: Shift+F10, Turn Off, settings file) |
| Quick fixes | Same UI test: *Show Quick Fixes* opens the problem and the core's code actions |
| Workspace symbol search | Search Everywhere's Symbols category (NF-011: `palette` unit tests and the Search Everywhere tests in `shell_tests.rs`) |
| Port `problems.test.ts` and the search tests | `rules_are_named_by_source_and_code_then_code_then_source`, `choices_suppress_per_file_and_folder_or_set_the_level` (problems.test.ts); `explorer.test.ts` search cases: `globs_split_on_commas_and_newlines`, `hits_group_by_file_in_the_order_found`. `src-tauri/tests/search.rs`: quick open (NF-011), hits with previews (`previews_split_around_the_match_by_characters`; UTF-16 counting is the WebView bridge's own and does not apply), scope (`options_and_scope_…`). `session-host` `previews_keep_the_match_and_count_utf16`: bridge only, does not apply |
| Slow and disconnecting workspace | `a_disconnected_root_is_named_and_the_view_never_blocks` (2 s latency, then disconnect and reconnect: no frame over 500 ms, the root named while disconnected) |
| Keyboard and accessibility | Rows are tree items with level, expanded and selected state and one tab stop; arrows and Enter; filters and toggles are named buttons; the status line is a live status. Both UI tests are keyboard-only and pass kittest's accessibility check |
| Hidden view builds nothing | The models are built only from `render_view`; `Search::builds` and `Problems::builds` count builds |

### Unified UI

Search is the second entry of the left bar and Problems a bottom tab opened from the bar's bottom group, as the plan places them. Both use the shared tree row, labels, tokens, selection, focus ring, toggles and context menu; severities use the theme's error, warning and muted roles.

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, rust-analyzer 1.97.0, Xvfb for the UI tests and screenshots. Run on 437d216 plus the docs.

| Command | Outcome |
|---|---|
| `cargo fmt --all -- --check` | Pass for the NF crates; one file of the Phase 3 merge (`ide-extensions/src/manifest.rs`) is reported to its owner |
| `cargo clippy -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` | Pass |
| `python3 tools/ci/unsafe_check.py` | Pass (38 manifests) |
| `cargo test -p ide-editor-view` | Pass: 51 |
| `cargo test -p ide-workbench` | Pass: 189 |
| `xvfb-run -a cargo test -p axiom-desktop` | Pass: 141, 4 ignored (the real-tool acceptance tests, as before) |
| `cd docs && npm run build` | Pass |
| Real window (screenshots) | Search with streamed, grouped results and the replace row; Problems against real rust-analyzer; the Keymap picker with IntelliJ keys |

### Screenshots

Real window (Xvfb, 1600×1000, glow in software): `nf015-search-dark.png`, `nf015-problems-light.png` (real rust-analyzer), `nf015-keymap-picker-dark.png`, `nf015-keymap-intellij-dark.png` in the project files (`unified-ui/`).

### Pending verification

None added. Real windows on Windows and macOS, screen readers and input methods remain under PV-3, PV-6 and PV-8.

### Limitations and unverified behaviour

- Replace reaches only matches within the first 400 characters of a line (the core's preview), as in the WebView.
- Out-of-date results are detected for open documents only, not for changes on disk.
- The WebView's development-environment section of Problems (missing tools) is not shown; it comes with the Development Environment view (NF-023).
- Search Everywhere has no key in the IntelliJ keymap (double Shift cannot be bound yet).

## NF-016: Terminal and tasks

The terminal and the Run window's tasks are native, on toolkit-free models, and drawn by the editor view. Guides: [Terminal](../guides/terminal.md), [Build, run and test](../guides/tasks.md).

### Changed files

- `crates/ide-workbench/src/model/`: `terminal` (new: key routing ported from `terminalKeys.ts`, cells that fit, selection text, links, cursor column to bytes, the theme's 16 colours with the 256-colour cube and true colour, tabs), `tasks` (new: run state text and arguments ported from `tasksModel.ts` and `TaskEditor.tsx`, the bounded output buffer, the output as an editor-view source, selection of task and run, Run Again and Stop targets). `term.rs`: the terminal source draws the core's style runs (NF-R17) and pads the cursor's row. The crate now depends on `ide-terminal` for the style types, which `ide-core` does not re-export.
- `crates/ide-editor-view`: `View::set_line_numbers` and `set_current_line` (a terminal or output has neither).
- `apps/desktop`: `terminal_ui.rs` (new; replaces the slice terminal in `tasks_ui.rs`), `text_view.rs` (new: read-only editor-view text with selection, copy, follow, links and the accessibility tree), `tasks_ui.rs` (Run window on the model, shared toolbar, the editor no longer holds secret values), `editor_host.rs` (`Host::prepare` and `draw` for views that are not editors; the accessibility publishing shared as `publish_text`), `present.rs` (presenter slots for the output and the terminal), `app.rs` (links open under the terminal's or the workspace's folder).
- Tests: `ide-workbench` unit tests in `terminal` (8) and `tasks` (5), `tests/terminal_tasks.rs` (new, 2); `apps/desktop` `ui_tests.rs` (2 new: colours and links, the scene in both themes; the tasks tests read output from text runs and now cover Run Again and a hidden window), `tasks_ui.rs` (1 new: secrets); scenes `terminal-dark.scene`, `terminal-light.scene`.
- Docs: [Terminal](../guides/terminal.md) (new), [Build, run and test](../guides/tasks.md), [limitations](./limitations.md#egui-fallback), this section. Data: `data/native-frontend-nf016-flood.json`.

### Decisions

- **The terminal is the editor view.** Each terminal keeps its own view (selection and scroll survive switching tabs) and draws in its own presenter slot; the 16 program colours are the theme's tones, so a program's red is the theme's error red. Bold is the bright colour, as the view has no bold face.
- **The cursor is the view's caret** while nothing is selected. Rows drop trailing blanks, so the cursor's row is padded with blank cells when the cursor stands past its text (after a prompt's space).
- **Ctrl+C copies only with a selection**, as Windows Terminal and IntelliJ do; otherwise it interrupts. Ctrl+Shift+C always copies.
- **Links are new.** The WebView's terminal has none. Ctrl+click opens `http(s)` addresses in the browser and `path:line[:column]` in the editor through the core's `open_file`, so trust and folder rules apply.
- **Task output is the core's, read in steps.** The model reads at most 256 KiB per frame from the core's byte offsets and keeps the newest 200 KiB from a line start (the WebView's `appendChunk`); the core's ring bounds the rest.
- **Outcomes stay the core's notifications.** The core already reports a run's start, progress and outcome; the window adds no second report (a first version did, and the notification test caught the duplicate).
- **Secrets never reach the native task editor.** It shows a secret's name with an empty field; leaving it empty keeps the saved value, as in the WebView.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Terminal drawn by the editor view: colours, attributes | `the_terminal_scene_in_both_themes` (16, bright, 256 colours, underline, inverse, as cells and colours); `the_terminal_shows_colours_and_opens_file_links`; `programs_colours_map_to_the_theme_and_the_xterm_cube`; real window (screenshot) |
| Cursor styles | Bar only: vt100 does not report the cursor shape (NF-R17). Limitation |
| Selection and copy, scrollback, resize, several terminals | `a_selection_copies_rows_without_trailing_blanks`; drag selection and copy in the real window; resize through `fit_cells` (`cells_fit_the_panel_within_bounds`) every frame; tabs in `Terminals` with one view each |
| Links | `rows_link_addresses_and_compiler_locations`; `the_terminal_shows_colours_and_opens_file_links` (Ctrl+click opens the file) |
| Key encoding as `terminalKeys.ts`; bracketed paste; input methods | `named_keys_go_with_their_modifiers`, `ctrl_and_alt_chords_go_by_letter`, `text_composition_and_workbench_chords_are_left_alone` (the four `terminal.test.ts` cases; key bytes are the core's `key_bytes`); paste through the core's `paste` (bracketed when asked); preedit at the cursor, only committed text is sent (no real input method used: PV-6) |
| Tasks: output, problem matching, rerun, stop | `tasks_run_from_the_keyboard_with_separate_output_and_cancel` (output and errors apart, Stop Task, Run Task Again); `the_tasks_panel_shows_provider_tasks_and_their_toolchain`; real `cargo build` in the real window (1 problem, failed outcome notification) |
| Task editor, secrets never shown | `the_editor_never_holds_a_secret_and_keeps_it_when_unchanged`; the masking of kept output is the core's (018) |
| Port `tasksModel.ts` and the tasks and terminal tests | `tasks.test.ts`: `output_appends_chunks_and_moves_the_offset`, `output_marks_bytes_the_run_dropped`, `output_keeps_the_newest_within_the_limit_from_a_line_start`, `run_states_describe_results_and_activity`, `arguments_are_one_per_line_exactly_as_written`. `src-tauri/tests/tasks.rs`: discovery and trust and problems are the core's (`the_tasks_panel_…`, `tasks_run_…`); bounded chunks `a_flood_of_output_is_read_in_bounded_steps_and_kept_bounded`; secrets as above. `src-tauri/tests/terminal.rs`: `the_terminal_runs_the_shell_in_the_folder` (shell, screen, restricting the folder closes it). Exit reporting: the window's footer shows the exit code (real window) |
| Slow and disconnected workspace | `a_slow_or_disconnected_root_never_blocks_the_views` (2 s latency: no model step over 500 ms; disconnected: the terminal and the task are refused with a reason) |
| Hidden view builds nothing | `Tasks::builds` unchanged while the Run window is hidden (`tasks_run_…`); the terminal draws only from its view (`TerminalUi::frames`) |
| Keyboard and accessibility | Toolbars are the shared toolbar (named buttons, More menu); the terminal and the output are multi-line text inputs with text runs (`the_terminal_shows_…` checks the role; the tasks test reads output from text runs) |
| Flood benchmark | Below |

### Unified UI

Terminal and Run are bottom-dock tabs opened from the left bar's bottom group. Their buttons are the shared toolbar with the prototype's icons (play, restart, stop, settings, plus, close); colours come from the tokens and the editor theme. The task list and editor stay inside the Run window and the toolbar's run selector; closing or hiding the dock never ends a process.

### Measurements

Advisory. Cloud VM, Xvfb 1600×1000, software rendering, release builds of both applications from a0ba247, `apps/desktop-web/scripts/workloads.py --workloads terminal --runs 3` (`seq 1 200000` in the terminal until the marker line). Full records: `data/native-frontend-nf016-flood.json`.

| | Native | WebView |
|---|---|---|
| Flood, median of 3 run medians | 290 ms (274, 290, 302) | 326 ms (296, 326, 383) |
| Frame interval during the run, p95 | 31 to 35 ms | 16 to 17 ms |
| Process tree PSS, peak | 145 to 146 MiB | 286 to 292 MiB |

The flood is no slower than the WebView's. Frames are longer during the flood (each frame lays out a full screen of new rows); this is recorded for NF-018's attribution work, not fixed here.

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, Xvfb for the UI tests and screenshots.

| Command | Outcome |
|---|---|
| `cargo fmt` (NF crates) and `cargo clippy -p ide-workbench -p ide-editor-view -p axiom-desktop --all-targets -- -D warnings` | Pass |
| `cargo test -p ide-workbench -p ide-editor-view` | Pass (workbench lib 159; every integration test, including the boundary lint and `terminal_tasks`) |
| `xvfb-run -a cargo test -p axiom-desktop` | Pass: 144, 4 ignored (the real-tool acceptance tests, as before) |
| `cd docs && npm run build` | Pass |
| Real window | The terminal with colours, underline, inverse, 256 and true colour, `ls --color`; the Run window with a failing `cargo build` and its notification |

### Screenshots

Real window (Xvfb, 1600×1000, glow in software): `nf016-terminal-colours-dark.png`, `nf016-terminal-light.png`, `nf016-run-window-dark.png` in the project files (`unified-ui/`).

### Pending verification

None added. The terminal and Run window on Windows and macOS, a real input method in the terminal and a screen reader reading it remain under PV-3, PV-6 and PV-8.

### Limitations and unverified behaviour

See the [limitations](./limitations.md#egui-fallback): bold as bright colour, no italic, no background fill past a row's text, bar cursor only, approximate wide-character widths at the cursor, two link forms.

## NF-017: Debugger and prediction

The Debugger is native and sits in the bottom dock. One toolkit-free debugger state drives the editor's gutter and notes, the toolbar's Stop and Restart, F5 and the dock, and a test checks that they agree after every transition. Guide: [Debug and predict](../guides/debugging.md#the-native-debugger).

### Changed files

- `crates/ide-workbench/src/model/debug.rs` (new). It ports `debugModel.ts`: `marks`, `session_text`, `prediction_text`, `watch_text`, `start_or_continue`, `stop_key`. It takes in the egui app's prediction helpers (`notes`, `unreachable`, `explanation`) and adds `prediction_parts`, which splits a prediction into observed, static and predicted parts. The dock model (`Debugger`) holds the targets, the intents it hands to the core, rows for the call stack, variables (on demand, keyboard, at most 2,000 rows and depth 8), watches, breakpoints by kind with the debugger's status (at most 1,000), threads and sessions. It also holds the console as an editor-view source (the newest 2,000 lines, at most 256 KiB, rebuilt only when it changes).
- `crates/ide-workbench/tests/debugger.rs` (new, 5 tests).
- `apps/desktop`:
  - `debug_ui.rs` is rebuilt on the model. It uses the shared toolbar and tree rows; rows are laid out by the editor view's text layout, and the console is drawn by the editor view in its own presenter slot (`DEBUG_CONSOLE_SLOT`; `MAX_SURFACES` is now 7).
  - `editor_host.rs` reads its marks from `debug::marks`: breakpoint kinds by shape (dot, `?` conditional, `»` logpoint) and switched-off breakpoints as a muted ring.
  - `app.rs`: F5, the toolbar's Stop and the dock go through `Debugger::apply`.
  - `prediction_ui.rs` is removed (moved into the model).
- Tests:
  - `ui_tests.rs`: 2 new tests, `the_debugger_dock_from_the_keyboard_and_the_session_outlives_it` and `the_debugger_scene_in_both_themes`. The two existing debug tests now use the new labels.
  - Scenes `debugger-dark.scene` and `debugger-light.scene`.
- Docs: [Debug and predict](../guides/debugging.md#the-native-debugger), [limitations](./limitations.md#egui-fallback), this section.

### Decisions

- **One state, read by everyone.** The gutter (`marks`), the toolbar (`RunControls::controls`), F5 (`start_or_continue`) and the dock (`Debugger::view`) all read the core's focused session. None of them keeps a copy, so none can fall behind.
- **Intents go through the model.** `Debugger::apply` hands each intent to the core. It remembers the last target for Restart, keeps the open variable nodes for the current stop only, and trims and bounds typed expressions (4 KiB).
- **Observed, static and predicted stay apart.** The prediction details list what the paused program reported, what the source alone says (lines that run or do not, running to the end) and what was predicted without running anything, each under its own heading, plus the assumptions. Notes in the editor still start with "predicted".
- **Restart** stops the focused session and starts its target again; there is no adapter restart request yet.
- **Closing the dock never ends a session.** Visibility belongs to the shell; nothing in the model stops a session.
- **Breakpoint conditions and log messages are shown, not edited.** The dock lists them and switches them on and off; an editor for them is left for later (limitation).

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Sessions, threads, stack, variables, watches, stepping, console | `variables_open_on_demand_and_watches_evaluate_only_when_asked` (stack, threads, Locals opened from the keyboard, lazy values marked, watch not evaluated until asked, console input and error looks, console not rebuilt when unchanged, a new stop forgets open nodes); `debugging_through_the_debug_panel_and_gutter` (F9, F10, Continue, exit code); real window with debugpy |
| Breakpoints: line, conditional, log | `gutter_toolbar_and_dock_agree_after_every_transition` (all three kinds set while paused, one switched off, the logpoint writes to the console and does not stop); `the_debugger_dock_…` (switched off in the dock, the gutter follows); scenes show the shapes |
| Editor marks: current line, breakpoints, inline values | Marks from `debug::marks` (the paused line, breakpoints by kind and state, prediction notes, unreachable lines, next and failure lines); the WebView has no inline values beyond the prediction notes, and neither does the native view |
| Predictive debugging views | `notes_say_predicted_and_never_observed` (moved, plus the three parts), `prediction_says_off_waiting_and_why_not`; `a_prediction_is_shown_while_paused_and_hidden_on_resume`; real window: Locals opened, a prediction note in the editor |
| One debugger state; agreement after every transition | `gutter_toolbar_and_dock_agree_after_every_transition`: nothing, a breakpoint, starting, paused, three kinds, one off, stepping, after the step, continuing, ended, no breakpoints |
| Port `debugModel.ts` and the debug tests | `debug.test.ts` "debug marks" → `agree` (paused line only in its own file, dropped while running, the prediction carried); "debug model" → `describes_the_session_and_watches_in_words`, `prediction_says_…`, F5 and stop key in `agree`. "debug decorations" (CodeMirror widgets) → the editor view's marks and the scenes; the 200-note bound is `MAX_NOTES`. `src-tauri/tests/debug.rs` → `refused_starts_leave_no_session` (unknown target and untrusted folder); its malformed-path cases test the page bridge, which the native app does not have (not carried over) |
| Keyboard and accessibility | `the_debugger_dock_…`: controls are buttons named with their keys, variables are tree items, Left closes a scope, the console field is named; the console is a multi-line text with text runs |
| Slow and disconnected workspace | `a_slow_or_disconnected_root_never_blocks_the_debugger` (2 s latency: no step over 500 ms; disconnected: the view still builds at once) |
| Hidden view builds nothing; dock collapse keeps the session | `Debugger::builds` unchanged while hidden and the session still live (`the_debugger_dock_…`); `a_hidden_debugger_builds_nothing_and_restart_needs_a_start` |
| Old panels removed at parity | `prediction_ui.rs` deleted; `debug_ui.rs` now only draws the model |

### Unified UI

The Debugger is a bottom-dock tab opened from the left bar's bottom group (bug icon), as the plan places it (U14). Its controls are the shared toolbar with the prototype's icons: bug (start), play, pause, step over, into and out, restart and stop. Rows are shared tree rows; colours come from the tokens and the editor theme. The toolbar's Debug, Stop and Restart read the same state as the dock.

### Commands and outcomes

Ubuntu 24.04.5 container, Linux 6.18 x86_64, rustc 1.97.0, Xvfb for the UI tests and screenshots, debugpy 1.8.22 with Python 3.12 for the real window.

| Command | Outcome |
|---|---|
| `cargo fmt` (NF crates) and `cargo clippy -p ide-workbench -p axiom-desktop --all-targets -- -D warnings` | Pass |
| `cargo test -p ide-workbench -p ide-editor-view` | Pass. Workbench lib 165; every integration test, including `debugger` (5) and the boundary lint |
| `xvfb-run -a cargo test -p axiom-desktop` | Pass: 145, 4 ignored (the real-tool acceptance tests, as before) |
| `cd docs && npm run build` | Pass |
| Real window | A Python file debugged with debugpy: breakpoint from the gutter, Debug from the toolbar, paused line and call stack, Locals opened with a prediction note, an expression evaluated in the console (light theme) |

The fake debug adapter binary must be rebuilt after `ide-debug` changes (`cargo build -p ide-debug --bin ide-fake-dap`): tests build it only when it is missing, and a stale one has no conditional or log breakpoints.

### Screenshots

Real window (Xvfb, 1600×1000, glow in software), in the project files (`unified-ui/`): `nf017-debugger-paused-dark.png`, `nf017-debugger-locals-prediction-dark.png`, `nf017-debugger-console-light.png`.

### Pending verification

None added. Debugging in the native window on Windows and macOS, and a screen reader reading the Debugger, remain under PV-3 and PV-8. Per-language debugging acceptance (lldb-dap, netcoredbg, debugpy) is the existing real-tool tier, unchanged.

### Limitations and unverified behaviour

See the [limitations](./limitations.md#egui-fallback). The dock has no editor for breakpoint conditions or log messages. Function, exception and data breakpoints are listed by name only. Links in the debug console are not followed. Restart is a stop followed by a new start.

## NF-018: Checkpoint B (daily editing)

**Approved by the owner on 2026-12-11** ([decision](#nf-018-owner-decision)). NF-011 to NF-017 were reviewed together, in the unified frame of UI-001 to UI-008. The native application can now be used for daily editing of Rust, Python and C#:

- shell, files, editor, language features, search, problems, terminal, tasks and the debugger;
- checked by the real-tool acceptance tests in CI, and by hand in a real window under Xvfb (see the dogfooding script below).

The checkpoint found nine defects and fixed all of them:

- **CI defects.** Five: the push CI's plan had been red since NF-013, there were macOS and Windows test failures, and one CI job ran without a build.
- **Performance regressions against the UI-001 baseline.** Four:
  - 10-caret typing;
  - long-line typing;
  - typing below a long indented block;
  - the terminal flood's frame time, fixed through the core as NF-R18.

No critical correctness, security or data-loss issue is carried forward. Still unverified, and listed below:

- hardware;
- Windows and macOS in a real window;
- real screen readers;
- real input methods.

### Changed files

- `crates/ide-workbench/src/model/events.rs`, `model/explorer.rs`, `apps/desktop/src/app.rs`: the explorer fingerprint review (`af81c63`).
- `apps/desktop/src/perf_workloads.rs`, `tools/native-frontend/kit.py`: the notification-load workload (`db911be`).
- `crates/ide-workbench/src/model/brackets.rs`, `doc.rs`: the bracket and rainbow regressions (`2463f18`).
- `crates/ide-editor-view/src/structure.rs`, `crates/ide-workbench/src/model/folding.rs`, `apps/desktop/src/editor_host.rs`: fold markers (`56b8656`).
- `crates/ide-editor-view/src/testing.rs`, `apps/desktop/src/shell_tests.rs` and the scene snapshots: font-independent scene summaries (`24a0eda`, `0a3c11c`).
- `apps/desktop/src/app.rs`: no native menu bar in tests (`bce1290`).
- `apps/desktop/src/clipboard.rs`, `crates/ide-workbench/tests/terminal_tasks.rs`, `apps/desktop/src/acceptance_tests.rs`, `apps/desktop/src/ui_tests.rs`: test fixes.
- `.github/workflows/ci.yml`, `tools/ci/test-tiers.toml`, `tools/ci/test_selection.py`: CI (`56066c7`, `24a0eda`).
- `docs/docs/roadmap/data/unified-ui-inventory.json` and its page, `data/native-frontend-nf018-kit.json` (new, raw measurements), this section, the status table, the pending verification table, [limitations](./limitations.md), [unified UI validation](./unified-ui-validation.md#nf-018-checkpoint-b), the specification status; the queue's task file (removed).

### Review of NF-011 to NF-017 against ADR 0044 and the specification

| Rule | Finding | Evidence |
|---|---|---|
| Model and editor view are toolkit-free | Holds. NF-011 to NF-017 added `model::{shell, palette, menus, app_menu, explorer, structure, semantics, search, problems, terminal, tasks, debug, folding, brackets, status, notifications}`, all without egui, eframe, winit, wgpu or glow types | `grep` over `crates/ide-workbench` and `crates/ide-editor-view` |
| Views reach files, processes and paths only through the core | Holds. Names come from `model::resources`, and the boundary lint now also refuses `replace('\\')` path munging (NF-015). The three listed exceptions are unchanged | `tests/boundary.rs`, `views_reach_files_only_through_the_core` |
| No unsafe code | Holds in `ide-workbench`, `ide-editor-view` and `apps/desktop` (the macOS menu bar uses `muda`'s safe API) | `grep unsafe` |
| Every queue, cache and buffer bounded | Holds. Added since checkpoint A: search results (core bound, 400 characters a line), problems rows, terminal output (newest 200 KiB in the Run window, parse in 4 KiB slices), task output per frame (`READ_PER_FRAME`), the debug console (core bound), fold-end cache (`CACHE_LINES`), rainbow brackets (64 lines of syntax above the view, lines over 4,096 characters passed over), notifications (500), breadcrumbs (8) | Constants in the crates; tests in each package section and below |
| Editor never waits on a workspace service | Holds. Language features, search and task output are requests or polled snapshots. The terminal flood stall was a lock wait, fixed in the core (NF-R18) | `typing_never_waits_on_a_slow_or_lost_workspace`; the terminal flood measurement below |
| Hidden views build nothing | Holds. Search, Problems, Run, Terminal and Debugger build only while shown; the project views read the projects only after the core marks them (`af81c63`) | `ViewSet` counters; `the_projects_are_read_again_only_after_the_core_marks_them` |
| Fonts never come from a workspace | Holds | `ide-editor-view/src/layout.rs` |
| Trust, permissions and confirmations stay in the core | Holds. Every new control runs a registered command through `execute_command_in` (one command path, unified-UI rule 3); the access-class fixture was not changed by an NF package | `ide-core/tests/fixtures/access-classes.txt` history |
| Shared crates changed only by agreement | Holds: NF-R10 to NF-R18, each agreed with and landed by the Phase 3 owner | [Requests](#requests-for-shared-crate-changes) |

### Regressions found and fixed at this checkpoint

| Commit | What | Found by | Regression test |
|---|---|---|---|
| `56066c7` | The push CI's plan job had been red since NF-013: the new `ide-workbench` test targets were not classified in `tools/ci/test-tiers.toml`, so no push run tested anything after the plan | Checking push CI conclusions at this checkpoint | `python3 -m unittest discover -s tools/ci` (the plan's own check) |
| `74a2b3f`, `36c7b79` | Once the plan ran, two lints failed off Linux: a clippy lint in a clipboard test on macOS and Windows, and unix-only imports in `terminal_tasks` on Windows | Push CI | The lints themselves |
| `24a0eda` | Scene snapshots still depended on the system font on Windows. The debugger's gutter marks were drawn as font-sized spans, and the editor tab's width is its name in the interface font. Small marks are now summarised by cell, and a fill that is exactly a tab prints as a tab. The other-OS launch and accessibility steps ran after a failed build; they now run only when the build exists | Push CI on Windows | `the_shell_scene_in_both_themes`, `the_debugger_scene_in_both_themes` (no tolerance added; `compare_scenes` unchanged) |
| `bce1290` | On macOS every UI test panicked: `muda`'s menu bar (polish after UI-008) must be created on the main thread, and test harnesses run off it. Tests do not install the native menu bar, which keeps its own model tests. The Rust acceptance test still named Problems rows as before NF-015 | Push CI on macOS; extended CI real toolchains | The macOS desktop suite; `rust_through_the_desktop_app` |
| `0a3c11c` | Two macOS test failures that the menu bar's panic had hidden: the tab line of the scene was dropped by the size filter (a shorter name in SF), and the editor context menu test spelt the shortcut as Linux writes it (`Shift+F12` where macOS shows `⇧F12`) | Extended CI `48840394231` on macOS | The same tests |
| `2463f18` | **Typing with 10 carets: p50 22 ms (UI-001 10.2 ms).** Bracket matching asked the core for syntax spans around the caret even when no bracket was near. **Long-line typing: 28 ms (16.3 ms).** Rainbow brackets asked for syntax from the top of the document and coloured lines of any length. Both now stay near the view | The checkpoint's measurement kit; callgrind | `bracket_and_rainbow_syntax_requests_stay_near_the_view`, `rainbow_brackets_pass_over_a_very_long_line` (both fail on the old code) |
| `56b8656` | **Typing in a long indented block: 4.3 ms a frame in the app's own measure (UI-001 1.3 ms).** The fold marker of every visible line asked where its block ends, and each edit empties the cache, so a header over a 1,391-line function scanned the whole block on every frame. The gutter now asks whether a line folds, which reads the header and the first line with text below it | The kit's `--perf-typing` on its 100 KB sample; callgrind (`Folding::end` 13 % of instructions) | `whether_a_line_folds_agrees_with_its_fold_end_and_reads_two_lines` (agreement with the old answer, and two reads for a 20,000-line block) |
| Phase 3 `36028eb` (NF-R18) | **Terminal flood frame p95 27 to 30 ms.** The interface waited on the terminal parser's lock while the reading thread parsed 16 KiB chunks. The core now parses in 4 KiB slices | The NF-016 flood measurement (carried to this checkpoint) | The core's terminal tests; the flood measurement below |

Two of the Phase 3 owner's fixes were found here and fixed in their queue, then merged:

- the `declared_lsp` test hardening (`043283d`);
- the debugger's source evidence when a build lands outside the project (`f96740f`). Locally the Rust acceptance test reached it because of this container's `CARGO_TARGET_DIR`.

### Explorer fingerprint review (UI-008 decision)

**Done without a new abstraction** (`af81c63`):

- The core has no projects revision counter. It marks the typed `Tasks` invalidation whenever project discovery starts, finishes or is forgotten, and on resync.
- The events router reports that as `Effects::projects`. The Explorer then forgets its cached fingerprint and computes it once on the next refresh. No frame scans the discovery report.
- Task output also marks `Tasks`. That costs one hash and no re-flattening unless the projects changed.
- Test: `the_projects_are_read_again_only_after_the_core_marks_them` (`tests/project_views.rs`).

A dedicated projects invalidation would make this exact. It would need a change to the core contract, so it is listed as a possible NF-R request, not made.

### Idle memory attribution (UI-008 decision)

**Conditions:** the same session, release builds of the UI-001 baseline (`9f4bff6`) and of this checkpoint, `small.rs` open, 12 s after start. The figures are Valgrind massif heap profiles and PSS from `/proc`.

- **Measured:** PSS 122.3 MiB (baseline) against 130.7 MiB (this checkpoint), +8.5 MiB. The massif peak heap is 52.5 MiB against 58.1 MiB, +5.6 MiB.
- **Heap: +5.0 MiB from extra text atlases.** Since UI-002 and the UI-008 polish, `Labels` creates one editor-view `Shared` per type size: body, small, and the icon badge size. The baseline had 2 and this checkpoint 4. Each `Shared` holds a 1 MiB glyph atlas, its GL texture and a font collection:
  - editor view +2.0 MiB;
  - Mesa (llvmpipe texture storage) +2.7 MiB;
  - fontconfig +0.35 MiB.
- **Heap: the rest.** About 0.6 MiB is spread over smaller allocations and was not itemised.
- **Outside the heap: about 3 MiB.** The binary grew by 3 MB of code and read-only data (NF-013 to NF-017 and UI-002 to UI-008), mapped and partly resident.
- **Proposed fix (not done at a checkpoint).** Either one `Shared` for all label sizes (a size in each layout key), or a smaller atlas for the label sizes. Either would recover about 4.5 MiB of the 5. See the owner decisions.

### Notification load (UI-008 decision)

`--perf-workload notifications` (`db911be`) works as follows:

- It posts 12 bursts of 50 notifications through the core, 600 in all, past the store's bound of 500.
- It types 10 characters after each burst, then opens the notification centre.
- It is native only: the frozen WebView workbench gains no workloads.

The results are in the measurement table below. The store stays at its bound, and typing under load stays at the idle typing figure.

### Measurements by scope

**Conditions.**

- **Machine:** a virtual machine with 4 vCPU (Xeon 2.1 GHz) and 15.7 GiB, running Linux 6.18. Display: Xvfb at 1920 × 1080, scale 1, no refresh rate. Rendering: llvmpipe (software).
- **Native application:** release build of this checkpoint's code (`56b8656`; the later commits change only tests and docs) in `target/perf`, with glow, the mesh presenter and a steady caret.
- **Baseline:** the UI-001 baseline (`9f4bff6`) release build, run in the same session immediately before it.
- **WebView workbench:** its release build, unchanged since its freeze, from the earlier run of the same session.
- **Runs:** three per measurement, with medians reported. Warm start only.
- **Commands:**
  - Native and baseline: `xvfb-run -a -s "-screen 0 1920x1080x24" python3 tools/native-frontend/kit.py run --native BINARY --tools ... --machine virtual --runs 3 --workloads open50,tabs,scroll,large,longline,split,multiselect[,idle,terminal,panels,search,notifications]`.
  - WebView: the same command with `--web` added.
- **Raw file:** `data/native-frontend-nf018-kit.json` (native, baseline and WebView rows).
- Advisory: a virtual machine, not hardware (PV-2).

| Measurement | Boundary | Checkpoint A (NF-010) | UI-001 baseline, same session | NF-018 native | WebView |
|---|---|---|---|---|---|
| Key to changed pixels, 100 KB Rust (100 keys) | Outside the process (X11) | p50 11.3, p95 14.2 ms | p50 11.4, p95 13.5 ms | p50 12.0, p95 14.3 ms | p50 22.2, p95 30.5 ms |
| First pixels after spawn | Outside the process (X11) | 116 ms (text 137) | 122 ms (text 144) | 155 ms (text 179) | 212 ms (text not detected) |
| Start-up, warm, to first frame / ready | Each app's own mark | 152 ms | 139 to 147 ms | 164 to 184 ms | 450 to 535 ms to ready |
| Typing frame, 100 KB sample (200 keys) | App's own (`ui_pass` / frame CPU) | Not recorded | 1.25 / 2.44 ms | 1.48 / 3.05 ms | Next frame 15 ms (its own mark) |
| Idle memory, whole tree, after 12 s | Process tree (PSS) | 117.9 MiB, 1 process | 109.6 MiB, 1 process | 126.1 MiB, 1 process | 257.9 MiB, 5 processes |
| `open50` per open | Steps | p50 18.0, p95 21.7 ms | p50 20.2, p95 22.8 ms | p50 20.3, p95 23.7 ms; PSS 151 MiB | p50 76, p95 125 ms; PSS 391 MiB |
| `tabs` switch | Steps | Not run | p50 9.7, p95 11.8 ms | p50 10.5, p95 12.5 ms | p50 65, p95 95 ms |
| `scroll` page | Steps | Not run | p50 10.3, p95 13.5 ms | p50 10.6, p95 13.0 ms | p50 44, p95 74 ms |
| `large` (10 MB) open / typing | Steps | Not run | 62.2 ms / p50 9.2, p95 13.4 ms | 73.4 ms / p50 9.7, p95 12.1 ms | 306 ms / p50 32, p95 33 ms |
| `longline` (1 MiB line) open / typing | Steps | Not run | 27.1 ms / p50 14.3, p95 16.6 ms | 39.9 ms / p50 16.2, p95 20.4 ms | 106 ms / p50 32, p95 34 ms |
| `split`, typing in both panes | Steps | p50 10.0, p95 12.5 ms | p50 10.7, p95 13.1 ms | p50 13.8, p95 16.3 ms; PSS 169 MiB | p50 63, p95 87 ms; PSS 391 MiB |
| `multiselect`, 10 carets | Steps | p50 9.3 to 9.6 ms alone | p50 9.7, p95 13.1 ms | p50 10.0, p95 13.3 ms | p50 25, p95 33 ms |
| `terminal` flood | Steps | Not run | 263.5 ms (UI-001 run) | 218.8 ms | 232 ms |
| `idle`, 10 s window | CPU from `/proc` | 0.14 CPU s | 0.16 CPU s (UI-001 run) | 0.2 CPU s; PSS 128.8 MiB | 0.2 CPU s; PSS 261.8 MiB |
| `panels`, show a tool window | Steps | Not run | p50 7.6, p95 9.1 ms (UI-001 run) | p50 7.5, p95 8.9 ms | Native only |
| `search`, workspace text search | Steps | Not run | p50 20.4, p95 23.8 ms (UI-001 run) | p50 24.8, p95 31.2 ms | Native only |
| `notifications` (new) | Steps | None | None | Burst frame p50 7.8, p95 8.8 ms; typing under load p50 7.8, p95 9.3 ms; opening the centre 11.7 ms; PSS peak 133.2 MiB | Native only |

The baseline column was measured in this session for the first eleven rows. Where it says "UI-001 run", the figure is the UI-001 baseline's own table, because those workloads were not run again.

**Reading the figures.**

- **Native and WebView.** The native workbench is faster than the WebView workbench on every row:
  - two to six times on the editing steps;
  - about half the key-to-pixels time;
  - half the memory, in one process instead of five;
  - the terminal flood is now also faster.
- **Native against the UI-001 baseline.** Key-to-pixels, `open50`, `scroll` and `multiselect` are within this machine's run-to-run spread.
- **Still above the baseline:**
  - Start-up to the first frame is +20 to +35 ms, and first pixels +33 ms.
  - Opening `large` takes +11 ms and opening `longline` +13 ms.
  - Typing in `split` is +3 ms, and `tabs` +0.8 ms.
  - The app's own typing frame is +0.6 ms of CPU.
  - Search is +4 ms.

  A callgrind comparison of `tabs`, `longline` and typing finds the cost spread over the unified UI's drawing: tessellated meshes (`paint_mesh`), tab strips, explorer rows, gutter marks, guides and rainbow brackets. Under llvmpipe, fill dominates and no single function stands out. After the three fixes above, nothing localised is left to fix in a checkpoint. This is owner decision 3.
- **Memory.** Idle memory is 16.5 MiB above the baseline in this session (126.1 against 109.6 MiB). In the attribution session it was 8.5 MiB (130.7 against 122.3). Figures from different sessions are not compared. About 5 MiB is the label atlases (above).
- **Terminal flood.** It is now faster than the WebView (218.8 against 232 ms). With NF-R18, the native frame during the flood has a median of about 10 ms and a p95 of 15 to 20 ms in four of five runs (one run 37 ms), against 27 to 30 ms before.

Not measured here:

- cold start (UV-1);
- memory with language servers running (the kit's workloads start none);
- CPU while a language server indexes;
- any of this on hardware (PV-2, PV-4).

### Dogfooding script (week-equivalent, by hand)

**Setup:** a real window under Xvfb (1600 × 1000, scale 1, Sorite Dark), the release build above, and real tools: rust-analyzer 1.97.0, cargo 1.97.0, lldb-dap 18, Pyright 1.1.414 and debugpy. Two workspaces: a small Cargo binary with two modules, and a Python script with `pyproject.toml`. The pointer and keyboard were driven by `xdotool`, the way a person would use them. Screenshots are in the owner's folder (`/mnt/project-files/unified-ui/nf018-*.png`).

**What a week of daily use exercises, step by step:**

| Step | Done | Result | Screenshot |
|---|---|---|---|
| Open a folder; the Project window shows the project, targets and files; open `main.rs` from the tree | Pointer | As expected; inlay hints from rust-analyzer | `nf018-01-open-project-dark` |
| Type a line with a type error; save with Ctrl+S | Keyboard | The error appears on save (cargo check), underlined; Problems lists it with the related note | `nf018-02-diagnostic-problems-dark` |
| Undo with Ctrl+Z | Keyboard | Each press undoes one word or punctuation group, the core's rule (shared with the WebView workbench), so nine presses removed the typed line | None |
| Go to Definition (F12) on `stock.total()` | Keyboard | Opens `stock.rs` at `total`, with the breadcrumbs and lenses | `nf018-03-go-to-definition-dark` |
| Search for `names` in the Search tool window | Keyboard | 4 matches in 2 files, highlighted; after the next edit, the results are marked out of date with Search Again | `nf018-04-search-dark` |
| Run the `cargo build` task in the Run window; then Run from the toolbar | Pointer | Both succeed; output, tabs for errors, problems and tests; two "Finished" notifications | `nf018-05-run-from-toolbar-dark`, `nf018-07-notifications-dark` |
| Open a terminal (+) and run commands | Pointer, keyboard | The shell starts in the folder; output and prompt as expected | `nf018-06-terminal-dark` |
| Set a breakpoint in the gutter; Debug from the toolbar (Rust, lldb-dap) | Pointer | Builds, stops at the breakpoint; call stack, prediction note, gutter marks | `nf018-08-debug-rust-paused-dark` |
| Step over; Stop | Pointer | Steps to the next line; the prediction note follows | `nf018-09-debug-rust-step-dark` |
| Python: breakpoint, Debug, expand Locals | Pointer | Stops; Locals lists `discount` and `prices` | `nf018-10-debug-python-locals-dark` |

**Differences and findings recorded:**

1. The Run window's output shows cargo's JSON `build-finished` line. It is the core's kept output, not filtered by either workbench. This is not native-specific; it is noted for the Phase 3 cargo task owner.
2. In the Rust session, one click on Locals did not expand it before the next step. In the Python session the same click did. It was not reproduced further, so it is recorded here, not claimed as a defect.
3. With the default layout at 1000 px, the debugger dock shows two rows of variables. The dock can be resized, and the layout is kept.
4. Python's toolbar shows "No run targets" for a plain script project, as the core offers no run target for it. The Debug button still debugs the open file.
5. Nothing else differed from the WebView workbench beyond the [limitations](./limitations.md#egui-fallback) already listed.

Not done by hand here:

- Windows and macOS;
- scales 1.5 and 2;
- a real input method or screen reader;
- C#. C# runs only in the real-tool acceptance test in CI, with csharp-ls and netcoredbg.

### Parity status by area

The inventory has 216 entries (format 1, generated from the registries; [inventory](./unified-ui-inventory.md)): **169 working, 19 partial, 28 missing** (UI-008: 196 entries, 139, 26, 31; the 20 new entries came with NF-013 to NF-017 and Phase 3 018 to 025). The list below says what the native workbench does against the WebView workbench in each area this checkpoint covers. The differences that remain are on the [limitations page](./limitations.md#egui-fallback).

| Area | Status | Packages | What differs or is missing |
|---|---|---|---|
| Shell | At parity, with additions | NF-011, UI-004, UI-005 | Popups and pickers stay inside the window. Extension capability status items are not shown. The macOS menu bar has not been tried on a Mac (UV-6) |
| Files | At parity | NF-012, UI-007 | Local History shows relative times. Move To and Copy To preview on the interface thread. A reviewed change does not list its file operations (NF-020) |
| Editor | At parity, with two recorded multi-caret differences | NF-013 | The two core multi-caret rules. No soft wrap toggle. Change marks have no Revert or navigation, and there is no annotations gutter (NF-019). Fold keys are not in the key map. The find bar is still the egui application's own (inventory: partial) |
| Language features | At parity except the lens position | NF-014 | Lenses are drawn at the end of the line. No Run or Debug lenses (a Phase 3 package). The references list is still the egui application's own (inventory `locations`: partial; it was not converted in NF-014, found here) |
| Search and problems | At parity | NF-015 | Replace reaches the first 400 characters of a line, as in the WebView. Out-of-date results are detected for open documents only. Problems does not list missing tools until NF-023 |
| Terminal | Ahead of the WebView (colours, selection, links) | NF-016 | Bold as bright, no italic, no background fill past the text, bar cursor only |
| Tasks | At parity, partial in style | NF-016 | The Run window's problem and test lists use toolkit labels (inventory `tasks`: partial). The task editor is the egui application's own (Phase 3 018) |
| Debugger | At parity except for editors | NF-017 | No editor for conditions or log messages. Function, exception and data breakpoints are listed by name only. Debug console links are not followed |
| Run configurations | Not yet native | Phase 3 018, after this checkpoint | `run.selectConfiguration`, `run.editConfigurations` and the `sorite.status.run` item are missing; the toolbar lists run targets |

The inventory lines for Search, Problems, Terminal and Debugger (views and components) still said "the egui app's own view" after NF-015 to NF-017. They are corrected here to working. The Run window stays partial. The other open lines name their package: NF-019 version control (15 missing, 1 partial), NF-020 AI (4 partial, one shared with NF-024), NF-021 Markdown preview (3 missing), NF-022 contributed views (1 missing, 1 partial), NF-023 Development Environment (2 missing, 2 partial), NF-024 and UI-003 prompts (2 partial), run configurations under NF-015 and Phase 3 018 (3 missing, 2 partial), Phase 3 024 artifacts (4 missing), and the shell's two open UI-004 and UI-005 lines (2 partial).

The [parity list](#parity-list) of the WebView workbench is unchanged since checkpoint A. The WebView has been frozen since 013E.

### Older egui panels

| Panel | State |
|---|---|
| Debugger (`debug_ui.rs`) | Converted in NF-017 to `model::debug`, shared tree rows and the toolbar |
| Prediction (`prediction_ui.rs`) | Removed in NF-017. The debugger's prediction parts come from `model::debug` |
| Search, Problems | Replaced in NF-015 (`search_ui.rs`, `problems_ui.rs`) |
| Terminal, Run | Replaced in NF-016 (`terminal_ui.rs`, `tasks_ui.rs` on `text_view.rs`). The Run window's problem and test lists still use toolkit labels |
| Explorer, Local History | Replaced in NF-012 and UI-007 |
| Notices | Replaced by the notification centre (UI-006) |
| Still the egui application's own | References list (`references_panel`), find bar (`workflows::find_bar`), AI and agent views (`ai_ui.rs`, `agent_ui.rs`, NF-020), review and request preview dialogs (NF-020), Extensions dialog (NF-022), Development Environment list (NF-023), task editor (Phase 3 018), prompt banners (NF-024) |

### Security and correctness assessment

- **Trust boundaries.** NF-011 to NF-017 added no entry into the core. Every toolbar button, menu entry, context menu entry and key runs a registered command through `execute_command_in`, which applies the access classes (ADR 0053). Terminals and tasks start only through the core's commands. The workspace trust prompt and execution permission are unchanged, and debug sessions start through the core's launch checks.
- **Untrusted output.** Terminal output is parsed in the core with bounded slices. The native view draws at most the screen and bounded scrollback. Links open only on Ctrl+click: `http(s)` through the system browser, and `path:line` through the core's `open_file`, as a file opened from the menu, resolved under the terminal's folder. Task and debug console output is bounded (200 KiB shown, the core's limits kept). Language server replies (hover, lenses, hints) are drawn as text; nothing in them runs.
- **Secrets.** Run-configuration secrets are masked by the core in kept output (Phase 3 018). The native views show only the masked text.
- **Fuzzing.** `arbitrary_text_never_panics` (five minutes, NF-002) still passes in CI. No new parser was added in NF-011 to NF-017; the ANSI router in `model::terminal` is tested with malformed sequences.
- **Open defect (not critical).** NF-002's mixed-direction wrapping (5 of 300 seeds), deferred by the owner to before NF-026.
- **Correctness found here.** The regressions above were performance and test defects. No data-loss or security issue was found.

### Handover to Phase 3 (from this checkpoint)

Proposed for the owner's confirmation:

1. **From Phase 3 019 on, a package that adds a view builds it natively only**, in the unified shell (ADR 0062's eleven rules), with an inventory line. The WebView workbench stays frozen.
   - The view lives in new files: a `model::<feature>` module in `ide-workbench` (toolkit-free, tested with the core) and a `<feature>_ui.rs` drawn with the shared components in `apps/desktop`.
   - It is registered through the presentation registry and the command registry.
2. **Phase 3 018 to 025 views that are not native yet** (run configurations, artifacts) are adopted natively by this queue first: run configurations right after this checkpoint, as the owner decided, then the artifact commands.
3. **Interleaving.** One queue's package per commit. Phase 3 keeps `ide-core` and below, and NF keeps `ide-workbench`, `ide-editor-view` and `apps/desktop`.
   - A Phase 3 package that needs a view adds its model module and view as its own commit on its branch.
   - The NF thread merges it, reviews it against the rules, and fixes shell integration if needed.
   - Shared-crate changes stay NF-R requests.
   - The inventory (`data/unified-ui-inventory.json`) lives on this branch only. The Phase 3 owner offered to own its lines for their packages once the file is on their branch, so merging this branch's inventory into `yyz7ay` is proposed (owner decision 4).
4. **NF-019 onward** (version control views, AI, Markdown, contributed views, settings) continue in queue order after the owner's approval, with run configurations first.

### Unified UI

This checkpoint presents the unified frame with NF-013 to NF-017 inside it:

- **Screenshots.** The dogfooding screenshots above, and the dock beside the prototype's dock (`nf018-side-by-side-dock-dark.png`, prototype left).
- **U20 measures.** The table above, against the UI-001 baseline.
- **Inventory status.** In [unified UI validation](./unified-ui-validation.md#nf-018-checkpoint-b), with the older egui panels listed above.
- **Interim report.** There, under the U24 headings.

The frame itself is unchanged since the UI-008 polish. No view added a private chrome, colour or command path; `views_use_tokens_only` and the command registry tests pass.

### CI and cross-platform evidence

| Run | Commit | Result |
|---|---|---|
| Push runs from `56066c7` on | NF-018 commits | The plan job is green again. The fixes for each OS are listed above |
| Extended `48840394231` | `bce1290` | Linux and Windows green. macOS: the two hidden test failures (fixed `0a3c11c`). Real toolchains: still running when this section was written |
| Extended with development builds (checkpoint) | This section's commit | Dispatched with it; the result is recorded under [CI results](#nf-018-ci-results) when it finishes |

Evidence by source:

- **Linux:** from this container (Ubuntu 24.04, rustc 1.97.0, Xvfb) and the CI runner.
- **Windows and macOS:** from the CI runners only.
- No physical machine and no Wayland session was used.

### Commands and outcomes (local, Linux VM, rustc 1.97.0)

- `cargo fmt --check -p ide-editor-view -p ide-workbench -p axiom-desktop`: clean.
- `cargo clippy -q -p ide-editor-view -p ide-workbench -p axiom-desktop --all-targets -- -D warnings`: clean.
- `cargo test -q -p ide-editor-view --lib structure`: 3 passed.
- `cargo test -q -p ide-workbench`: all suites pass (`editing` 15, `project_views`, `ui_inventory`, `terminal_tasks`, `debugger`, `search_problems` among them).
- `xvfb-run -a cargo test -q -p axiom-desktop`: 145 passed, 4 ignored (the real-tool acceptance tests, which CI runs).
- `python3 -m unittest discover -s tools/ci`: OK.
- `cd docs && npm run build`: success.

### Pending verification

- **No row is cleared.**
- **PV-8 and PV-9.** The shell, Explorer and Local History have now been used in a real window on Linux under Xvfb (the dogfooding script). Windows, macOS, the 150 % and 200 % scales, and physical machines are still needed.
- **PV-3.** Still open for the input method and screen reader parts. The keyboard in a real window was used on X11 only.
- **UV-1 to UV-6.** Unchanged.
- **Not run:** the screen-reader and input-method protocols. No tester, physical machine or assistive technology was available.

### Experimental builds

The four unsigned native development builds come from the push run on the checkpoint commit:

- `sorite-native-experimental-x86_64-unknown-linux-gnu`
- `sorite-native-experimental-x86_64-pc-windows-msvc`
- `sorite-native-experimental-aarch64-apple-darwin`
- `sorite-native-experimental-x86_64-apple-darwin`

They are run artifacts kept for 14 days: no signing, no release. The WebView builds for the same targets are in the same run. The run id is reported in the thread.

### Owner decisions needed

| | Decision | Recommendation |
|---|---|---|
| 1 | Continue to NF-019, after native run configurations (Phase 3 018 adoption) | Approve |
| 2 | Idle memory: fix the label atlases (one `Shared` for all label sizes, or a smaller label atlas), about 4.5 MiB back | Approve as a small `nf(fix)` before NF-019. It changes only `ide-editor-view` and `labels.rs` |
| 3 | The remaining per-frame cost of the unified UI on typing and tab switching under software rendering (table above) | Accept as measured. Track it in the editor-view work and on hardware (PV-2, PV-4): with llvmpipe the cost is pixel fill, and no single function dominates |
| 4 | Handover rule above, and moving the UI inventory into `yyz7ay` so the Phase 3 owner keeps its lines | Approve |
| 5 | The two egui lists found here (references and find bar) | Convert them with the next editor-adjacent package (NF-019 touches the gutter and lists) rather than now: the checkpoint adds no features |
| 6 | Hardware and testers | Unchanged: required before NF-027 |

### CI results {#nf-018-ci-results}

- **Extended run [`48861858906`](https://github.com/rowan-smith/Sorite/actions/runs/48861858906) on `cf69f08`: green.** Every job passed: Rust on Linux, Windows and macOS, real toolchains, .NET 10 and 11, the WebView candidate on three systems, licences and the documentation build, plus the development builds.
- **The first extended run on the checkpoint commit failed** ([`48848370505`](https://github.com/rowan-smith/Sorite/actions/runs/48848370505) on `34594a3`). The C# and Python real-tool acceptance tests timed out opening Locals at their third stop, because the click landed on the transient notification layer. That layer still showed an AI notification from the step before. `cf69f08` makes the test do what a person would: dismiss the transient notification when it lies over the row. The product and the wait for loaded Locals are unchanged. It is the same effect as dogfooding finding 2 above.
- **Push runs:** [`48848372798`](https://github.com/rowan-smith/Sorite/actions/runs/48848372798) (`34594a3`) and [`48866038132`](https://github.com/rowan-smith/Sorite/actions/runs/48866038132) (`71d87f5`, with the label atlas change below) are green.
- **Unsigned native development builds from the extended run** on `cf69f08`. They are run artifacts only, kept 14 days, with no signing and no release:
  - [`sorite-native-experimental-x86_64-unknown-linux-gnu`](https://github.com/rowan-smith/Sorite/actions/runs/48861858906/artifacts/16567921973)
  - [`sorite-native-experimental-x86_64-pc-windows-msvc`](https://github.com/rowan-smith/Sorite/actions/runs/48861858906/artifacts/16566003680)
  - [`sorite-native-experimental-aarch64-apple-darwin`](https://github.com/rowan-smith/Sorite/actions/runs/48861858906/artifacts/16565948677)
  - [`sorite-native-experimental-x86_64-apple-darwin`](https://github.com/rowan-smith/Sorite/actions/runs/48861858906/artifacts/16567107555)

  The WebView builds for the same four targets are in the same run.

### Owner decision, 2026-12-11 {#nf-018-owner-decision}

The owner approved checkpoint B and all six owner decisions, subject to successful extended CI (met above), with these clarifications.

1. **Progression.** Native run configurations come next, then the agreed native adoption of Phase 3 019 to 025, then NF-019 onward. The unified UI architecture and the existing checkpoints stay. The native Extensions view (EM-005, requested by the extension management queue for its EM-006 review) was placed right after native run configurations, because the owner was away. The owner can still move it.
2. **Memory.** The label atlas optimisation comes before NF-019. Evaluate sharing the glyph atlas and font collection across label sizes first, and use smaller separate atlases only if measurements favour them. Verify memory, cache behaviour, text correctness, scaling, theme changes and latency, record before-and-after figures, and claim no saving until measured. Done: [label atlas](#after-checkpoint-b-label-atlas-owner-decision-2).
3. **Performance.** The remaining software-rendering overhead is accepted provisionally. The objectives stay. Start-up, typing, split editing, tab switching, large-file opening and terminal responsiveness keep being tracked. Physical-hardware measurements stay outstanding. Later verification includes cold start, active language servers and indexing.
4. **Native UI handover.** Approved: new Phase 3 views are native only, and the inventory is handed over. The conditions:
   - workbench models stay toolkit-independent, and the shared UI components are reused;
   - there is one authoritative inventory, with explicit ownership and coordinated changes;
   - ownership is agreed before shared frontend components change;
   - no duplicate implementations, conflicting edits or circular branch dependencies;
   - the shared-crate request process stays;
   - the WebView workbench stays frozen and buildable until its disposition is approved.
5. **Legacy views.** The references list and the find bar are converted in NF-019 or the next suitable editor-adjacent package, with the shared components.
6. **Verification.** Hardware, high-DPI, accessibility, screen-reader, input-method and platform verification all stay mandatory before NF-027. The mixed-direction wrapping defect is resolved before NF-026. Correctness, security and performance limitations are recorded explicitly.
7. **Acceptance.** Record the extended CI outcome and the four builds (above). The approval covers progression and experimental dogfooding, not a production release or a switch of the default frontend.

### Limitations and unverified behaviour

- See the [limitations page](./limitations.md#egui-fallback). This checkpoint adds rainbow brackets passing over lines of more than 4,096 characters, and the two egui lists (references, find bar).
- The remaining per-frame cost against UI-001 (measurements above) is measured with software rendering only.
- All figures come from one virtual machine. Nothing here is a hardware claim.

## After checkpoint B: label atlas (owner decision 2)

The label atlas change that checkpoint B's owner decision 2 approved before NF-019.

**Change.** All type sizes of the shell's labels (interface, `small`, icon badges) now share one editor-view `Shared` (font collection, layout cache, glyph atlas) and one GL texture.

- **Option chosen.** The owner asked for sharing to be evaluated first. It needed no smaller atlas, because layouts are already keyed by font size, row height and family (tab width is now in the key too) and glyphs by size.
- **How it works.** `Shared::label_in(style, …)` lays a label out at another style without clearing the cache. `labels.rs` holds one `Rc<RefCell<…>>` for every tier.
- **Cache bound.** The layout cache's bound (600 pieces, entries used in the last two frames always kept) now covers all sizes together, where each size had its own.
- **Tests:**
  - `one_cache_lays_labels_at_several_sizes_without_clearing` (`ide-editor-view/tests/labels.rs`): the same geometry as a cache of that size alone; the own style and its entries are kept; cache hits for both sizes.
  - `every_label_size_shares_one_cache_and_texture` (`labels.rs`): one shared state across tiers and frames.
  - The desktop suite (scene snapshots in both themes) and `ide-editor-view` pass unchanged.

**Measurements.** Same virtual machine and session, release builds alternated: before (the checkpoint's code), after, before, after. Command: `kit.py run --runs 3 --workloads tabs,panels,idle,open50 --only self,workloads,external`. Heap with Valgrind massif, `--perf-idle-memory 12 small.rs`. Raw file: `data/native-frontend-label-atlas.json`. Advisory.

| Measurement | Before (runs 1, 2) | After (runs 1, 2) |
|---|---|---|
| Idle PSS after 12 s, whole tree | 134.3, 133.4 MiB | 127.9, 127.8 MiB |
| Heap peak (massif) | 60.0 MiB | 55.1 MiB |
| PSS peak: idle / panels / tabs / `open50` workloads | 137.5 / 137.9 / 161.2 / 159.6 MiB (run 1) | 130.8 / 131.4 / 153.0 / 151.3 MiB (run 1) |
| Typing, app's own `ui_pass`, 100 KB sample, 4 alternating pairs | 1.47 to 1.57 ms | 1.43 to 1.59 ms |
| `tabs` switch p50 | 11.0, 13.3 ms | 11.5, 11.5 ms |
| `panels` show p50 | 8.8, 9.1 ms | 9.7, 10.1 ms |
| Key to pixels p50 (X11) | 13.7, 14.3 ms | 13.9, 14.0 ms |
| Start-up to first frame | 178 to 267 ms | 152 to 190 ms |

**Reading the figures.**

- **Memory.** Idle memory is 5.6 to 6.4 MiB lower, and the heap peak 4.9 MiB lower. This is measured, against the estimate of about 4.5 MiB.
- **Timings.** They are within this session's run-to-run spread. The session was slower overall than checkpoint B's, so the figures here are compared only with each other. `panels` is about 1 ms higher in both pairs, inside the spread of earlier sessions (7.5 to 9.7 ms). It is tracked, not claimed as a change.
- **Text, scaling and themes.** Real-window screenshots of the same workspace with the before and after builds are pixel-identical in Sorite Dark and Sorite Light, at scales 1 and 2 (Linux, Xvfb).

## After checkpoint B: native run configurations {#native-run-configurations}

The first package after checkpoint B, by owner decision 1: the core's run and debug configurations (Phase 3 018, [ADR 0063](../adr/0063-run-configurations.md)) in the native workbench, as U15 describes. The WebView is not extended.

**What changed.**

- **Model** (`ide_workbench::model::run_configs`, toolkit-free):
  - the selector's and the editor's rows, with favourites first in the selector;
  - the fields each configuration type shows;
  - the form (`Draft`) and its conversion to a configuration, checked with the core's own `runconfig::check` as you type;
  - the editor's state: apply, copy, delete, and asking before changes are discarded;
  - the status item.
- **Toolbar.** With configurations, the selector, Run and Debug act on them, and a disabled button's tooltip gives the core's reason (`Ide::run_selection`). Without any, the selector lists tasks as before (`model::toolbar::State::configurations`). F5 debugs the selected configuration when nothing is being debugged.
- **Editor dialog** (`apps/desktop/src/run_configs_ui.rs`). It is built from the shared components: dialog, setting rows, icon buttons, tree rows and the focus ring.
  - **List side:** add (a type, or a suggestion from discovery), copy, delete (confirmed) and favourite.
  - **Form side:** the form, its problems, and what Run and Debug start (the core's preview, once applied).
- **Status item** `sorite.status.run`.
- **No per-frame checks.** The reason a configuration cannot start involves trust and toolchain checks, so it is not worked out on every frame. The app caches it (`RunCache`) and works it out again when `model::events` reports `run`. That happens on `RunConfigurations`, `Tasks`, `Toolchains`, `Roots`, `Permissions` or `Resync`.
- **Secrets.** A secret's value never reaches the form. A typed value is stored with `Ide::set_run_secret` on Apply; an empty one keeps the stored value.

**Tests.**

- `ide-workbench` model unit tests (7): round trip of every field a type shows; fields a type does not show are not saved; the id follows the name; the form's own and the core's problems; secret names and values; compound readiness.
- `ide-workbench/tests/run_configurations.rs` (5, against a real core):
  - a shared command is saved to `.sorite/run.toml` and selected, with the status item and the preview;
  - an invalid launch is refused and the form keeps the changes;
  - a secret goes to the secrets file and never back into the form, the private file or a preview;
  - a rename keeps the selection, and a changed form asks before it is left or closed;
  - copy and delete go through the core, and favourites lead the selector.
- `apps/desktop` `run_configurations_are_edited_selected_and_run_from_the_toolbar`: creates a configuration through the dialog, checks the toolbar selector's value and the status item, clicks Run and finds the program's output in the Run tool window, then checks that a configuration needing a missing tool disables Run and names the tool.
- `model::toolbar`: the selector and Debug commands with and without configurations.
- Local results: desktop 147 passed (4 ignored); all `ide-workbench` targets pass; clippy and fmt clean.

**Screenshots** (Linux, Xvfb, release build): `/mnt/project-files/unified-ui/runcfg-*.png`.

**Limitations.**

- Where a configuration is kept is chosen only when it is created: to move one, copy it, then delete the other.
- Per-platform values are kept, but edited in the file.
- Import has no native entry yet (the core's `import_run_configurations`).
- Session history and a session chooser beyond Stop and Rerun are not built; the Run and Debug tool windows show the sessions' runs.
- None of this is verified on physical hardware, with a screen reader or on Windows or macOS locally; CI runs the tests on all three.

**Inventory.** These are now working: `run.selectConfiguration`, `run.editConfigurations`, `run.debug` and `sorite.status.run`. The planned "Run configuration selector" entry is removed. Totals: 173 working, 18 partial, 25 missing, of 216.

## After checkpoint B: native Extensions view (EM-005) {#native-extensions-view}

The Extensions tool window, its settings frame and the native consent prompt, over the core's extension view and settings models. Evidence and tests: [EM-005 in the extension management ledger](extension-management-validation.md#em-005--native-extensions-view).

- New shared component: frame replacement with a breadcrumb header (`model::frames`, `components::frame_header`), used by the Extensions view and tested with a second tool window.
- New workbench effect: `Effects::extensions` (from `Extensions`, `ExtensionSettings`, `Permissions`, `Roots` and resync); `extensions` is a window view and a left-dock view in `model::views`.
- New icon `Up` (Move Up in reorderable lists).
- The token lint (`views_use_tokens_only`) now also covers `extensions_ui.rs` and `run_configs_ui.rs`; the latter had four unmarked width ratios, now marked.
- Scene snapshots `apps/desktop/snapshots/extensions-{dark,light}-{list,settings}.scene`.
- Not yet: the Settings dialog link (NF-023). Native drawing of the computed decorations followed in [EM-005B's native part](#native-rainbow-decorations).

## After checkpoint B: native rainbow decorations (EM-005B) {#native-rainbow-decorations}

The native editor draws the core's computed decorations (decoration contract 2), so Rainbow Brackets and Rainbow Indents work in the native workbench. The editor reads them through `Ide::decorations` like every other decoration and colours them through `Ide::colour_role`; nothing in the frontend names an extension or a provider.

- `Foreground(role)`: the text in the role's colour, over syntax and semantic colours. `Error`: the text in the theme's error colour (an unmatched bracket).
- `Guide`: a new per-line list in the editor view, `LineMarks::placed_guides` (`PlacedGuide { column, band, color, active }`), drawn under the text at the guide's display column. A line is one pixel wide at 70 % of the role colour; the active scope's line is opaque and as wide as the caret (at least 2 px). A band fills up to the next guide (the last to the line's indentation, else one indent unit) at the extension's band opacity, 1.5 times stronger for the active scope.
- On a line that has guides from a provider, the ordinary single-colour guides are not drawn. On lines without them (Rainbow Indents off, or a far line whose checkpoints are still being filled) the ordinary guides stay, as before.
- Role colours are resolved once a frame (at most the twelve nesting roles), so theme changes and appearance overrides show on the next frame.
- **Retired:** the frontend's own rainbow brackets (`doc::rainbow_spans`, `DecoCache.rainbow`, `RAINBOW_*` constants and the setup in the editor host), with its three tests in `ide-workbench` `tests/editing.rs`. The bracket-matching half of the NF-018 regression test stays (`bracket_syntax_requests_stay_near_the_caret`). Depth, strings and comments, and long lines are now the core provider's and are tested there (`ide-editor-decorations`, `ide-core` `tests/rainbow.rs`).
- Tests (`axiom-desktop`): `rainbow_extensions_draw_the_cores_computed_decorations` (bracket colours by depth, guides per level in their role colours with no ordinary guides beside them, the active scope wider and opaque after a caret move, bands columns wide after a settings change) and `without_the_rainbow_extensions_the_ordinary_guides_stay`. The existing `indent_guides_follow_the_setting` still passes.
- Screenshots (real window, debug build): `em005b-01-rainbow-dark` (whole window), `em005b-02-rainbow-dark-zoom`, `em005b-03-band-dark-zoom` (band style), `em005b-04-rainbow-light-zoom`.
- Not measured: drawing cost in the native editor with the extensions on. The core's scan costs are in the EM-005B ledger; the per-frame cost here is one lookup per decoration of the visible lines. Not verified: high-DPI and physical hardware (mandatory before NF-027).

## After checkpoint B: native artifacts and listings (Phase 3 021 to 025) {#native-artifacts}

The first part of the native adoption of Phase 3 019 to 025. Inspected artifacts and compiler listings open as read-only editor tabs, over the core's artifact store (`Ide::inspect_artifact`, `open_artifact_document`, `artifact_target`, `compare_artifacts`, `generate_listing`). The core inspects, makes documents, maps lines and compares; the frontend only keeps what the person picked. User guide: [inspecting build outputs](../guides/artifacts.md).

- **Editor tabs hold more than documents.** `model::shell::TabKey` (`Document` or `Artifact`) is the key of the editor groups; `Shell::active()` still answers the active document, `Shell::active_tab()` the tab. Split, pin, move, reorder and the tab strip work for both; an artifact tab says *Read-only* and its tooltip the path. An artifact shown in two groups shares one text view (scroll and caret).
- **Model:** `model::artifacts` (toolkit-free): `Page` (shown document, filter, line to reveal, notice, comparison), `rows` (a filter keeps the rows above each match; at most 2 000 rows), `symbols`, `follow` and `follow_symbol` (to another document of the artifact, or to a source file), `compare`, `listing_choices` (debug and release where they differ), `status`, `subtitle`, `document_notes`, and `DocumentSource` (the document for the editor view, a gutter bar on each line that leads somewhere).
- **View:** `artifacts_ui.rs`: header (name, *Read-only*, kind and provider, state, Inspect Again, Cancel, Compare With…), the comparison above the columns, the left column (filter, summary, warnings, contents, symbols), and the document drawn by the shared read-only text view with line numbers; double-click or **Follow Line** follows a marked line.
- **Commands:** `artifact.inspect` (palette, project tool window file menu: **Inspect Artifact**), `artifact.compare` (chooser of the other inspected artifacts), `artifact.cancel` (the active tab's artifact, else all) and `artifact.showListing` (editor context menu; chooser of the file's listing kinds). Closing the last tab of an artifact closes it in the core. The four inventory lines are now *working*.
- Tests (`axiom-desktop`): `an_artifact_opens_in_a_read_only_tab_and_its_lines_lead_to_the_source` (a JAR with sources: tab active and read-only, a tree row opens the bytecode, a mapped line follows to the source stored in the jar, a comparison through the chooser, closing both tabs closes both artifacts) and `show_listing_offers_the_files_listings_and_respects_trust`. `model::artifacts` unit tests (filter keeps ancestors, mapped-line marks). `project_views.rs` and the shell model tests use the tab key.
- Screenshots (real window, debug build): `artifacts-00-file-menu`, `artifacts-01-bytecode-dark`, `artifacts-02-followed-to-source-dark`, `artifacts-03-compare-dark`, `artifacts-04-bytecode-light`.
- **Found while checking:** in this container Show Compiler Listing is refused because two rustup toolchains provide `rustc` equally well; the core asks for a selected toolchain and the native app shows that reason. A listing tab was therefore not seen in a real window here; it is the same tab as an inspected artifact.
- Not yet: syntax colours in artifact documents (the document's language is known but not used), and the artifact view inside the native Debugger. The debugger additions of Phase 3 019 follow in [the next section](#native-debugger-019).

## After checkpoint B: native Debugger additions (Phase 3 019) {#native-debugger-019}

The second part of the native adoption: what the core's advanced debugger (Phase 3 019) offers that the native Debugger did not show. Each is offered only when the focused session's debugger advertises it (`model::debug::Features`, from the session's capabilities), and says so when it does not. User guide: [the native Debugger](../guides/debugging.md#the-native-debugger).

- **Breakpoints tab:** the focused session's exception filters as check boxes (**Break on exceptions**), an input and **Add Function Breakpoint** (kept without a session, like line breakpoints), function breakpoints listed with a remove button and what the debugger said (*set*, *not set*), and the session's data breakpoints with remove.
- **Variables:** a variable's menu (right-click) offers **Break When Value Changes / Is Read / Is Accessed** (data breakpoints; the row carries its container and name) and **View Memory** when the variable has a memory reference. Scopes have no menu.
- **New tabs:** **Loaded Sources** (asked for once per session when shown; **Refresh**; a source with a file opens in the editor, one served by the debugger is shown read-only beside the list), **Disassembly** (fetched when shown, once per stop, from the selected frame's instruction; source lines between instructions; the paused instruction highlighted and scrolled into view; **Step Instruction**, **Step Into Instruction**, **Refresh**) and **Memory** (a typed reference or a variable's, 256 bytes, read only, as address, hex and ASCII rows).
- **Model:** intents `AddFunctionBreakpoint`, `RemoveFunctionBreakpoint`, `SetExceptionFilter`, `AddDataBreakpoint`, `RemoveDataBreakpoint`, `StepInstruction`, `RefreshSources`, `ShowSource`, `OpenSource`, `Disassemble`, `ReadMemory`, `ShowTab`; `Debugger::wanted` names what a shown tab fetches by itself (none of it runs the program's code), remembering what it asked so a refusal is not asked again every frame. `TextPanel` is the read-only text of a served source, a disassembly or a memory dump; `hex_rows` the dump.
- **Disassembly starts at the paused instruction.** Asking lldb-dap for instructions before it (a negative offset) returned bytes decoded from the middle of instructions on x86 in a real session here, without the paused address among them; code of variable-length instructions cannot be decoded backwards reliably. The view therefore starts at the paused instruction.
- **Attach** was already reachable through native run configurations (an Attach configuration with a process); the core's attach policy applies.
- Tests: `ide-workbench` `tests/debugger.rs` `the_dock_offers_what_the_debugger_can_do` (fake adapter with `--native --threads`: filters, function and data breakpoints, a variable's container, name and memory, memory rows, disassembly fetched once with the paused line marked, loaded sources fetched once, a served source, an instruction step) and `a_basic_debugger_offers_none_of_them` (`--basic`: nothing offered or fetched, Disassemble refused); `model::debug` unit test of the memory rows; `axiom-desktop` `the_debuggers_019_additions_from_the_dock` (the same from the window: filter check box, function breakpoint input, a variable's menu for a data breakpoint and its memory, the Disassembly tab and Step Instruction, a served source in Loaded Sources).
- **Real window, lldb-dap 18 on a Rust program (debug build):** exception filters (C++, Objective-C and Swift filters as lldb offers them), a function breakpoint `names` *set* and stopped in `Stock::names`, `inventory::stock::Stock::names` reported *not set* by lldb, disassembly at the paused instruction with source lines. lldb-dap 18 advertises no data breakpoints, loaded sources or instruction stepping, and gives variables no memory reference; the Debugger says so. Data breakpoints, memory, loaded sources and instruction steps were therefore checked only against the fake adapter here. Screenshots: `dbg-01-variable-menu-lldb`, `dbg-02-disassembly-lldb`, `dbg-03-breakpoints-lldb`, `dbg-04-function-breakpoint-hit-lldb`, `dbg-05-disassembly-light`.
- Not yet: conditions and hit counts on function breakpoints from the dock (the core takes them), editing memory (the core reads only), and the artifact view at the paused instruction.

## After checkpoint B: rainbow extensions in the native window (EM-006 owner review) {#native-em006-measurements}

The owner's EM-006 review asked for editing, scrolling, large-document navigation and rapid edits with neither, either and both rainbow extensions, measured in the native window. The core-side figures are in the [extension management ledger](extension-management-validation.md#em-006-amendment-measurements); these are the window's. Advisory; no gate.

**Conditions.** Virtual machine: cloud container, 4 vCPUs (Intel Xeon 2.10 GHz), 15 GiB, Xvfb 1600 × 1000 × 24 at scale 1, glow on Mesa software GL (no GPU, no physical display). Release build of `9473aa3` plus the workload below. File: the workload folder's `big.rs` (615 KB, 17 723 lines of Rust). Three runs per setting, settings in turn; medians of the per-run medians and p95s. Raw data: `data/native-frontend-em006-decorations.json`.

**Workload.** `--perf-workload decorations` (new): open `big.rs`, jump to its end with nothing cached, 60 page moves of 40 lines, 12 go-to-line jumps around the file, 60 typed characters, then 100 rapid edits (a key per step, every tenth a new line). A step ends at the frame after the one that drew its result **and**, for every step but typing, once the lines around the caret carry each enabled provider's computed decorations, so filling counts. Typing steps end when drawn.

| ms, median / p95 | neither | brackets | indents | both |
|---|---|---|---|---|
| page move (scroll) until decorated | 12.5 / 15.2 | 13.4 / 16.0 | 13.5 / 15.7 | 13.7 / 16.2 |
| go-to-line until decorated | 12.2 / 13.7 | 12.9 / 14.0 | 13.5 / 15.0 | 12.9 / 15.6 |
| typing, until drawn | 12.1 / 14.7 | 13.0 / 15.4 | 12.4 / 14.9 | 13.7 / 15.8 |
| rapid edit until decorated | 13.3 / 16.8 | 14.0 / 16.4 | 13.2 / 15.8 | 13.3 / 16.3 |
| frame interval over the whole workload (max) | 12.5 / 15.6 (22) | 13.4 / 16.2 (22) | 13.2 / 15.7 (20) | 13.6 / 16.3 (21) |
| jump to the end, nothing cached, until decorated | 13.3 | 136.5 | 82.3 | 211.2 |

- **Editing, scrolling and navigation:** every step is one frame (about 12 to 14 ms here, the software renderer's frame at this size), with or without the extensions; the extensions add about 1 ms to the median frame. No frame took longer than 22 ms.
- **The cold jump to the end** takes 136 ms with Rainbow Brackets, 82 ms with Rainbow Indents and 211 ms with both, against the core's 36, 23 and 43 ms. The core's figures run fill turns back to back; the window runs **one fill turn per frame**, so the fill's wall time is its turns times the frame time (the app polls the core once a frame). Input is not held up meanwhile: the frames in that time are ordinary frames, the text is drawn at once and the colours arrive when filled (lines not yet filled keep the ordinary guides). With both, the fill took about as long as the two alone added together (211 against 219 ms), where the core's back-to-back turns took less than the sum.
- The go-to-line jumps come after the cold jump, so their checkpoints are already filled; the cold jump is the uncached case.
- **Memory:** process-tree PSS at the end of the workload was 263 to 301 MiB in every setting (the 100 edits and their undo history included); the spread between runs of one setting (up to 38 MiB) is larger than any difference between settings, so this workload shows no memory cost of the extensions. The core's figure (2 MiB more with both) stands.
- **Conclusion:** nothing here asks for moving the work off the owner thread. If the cold fill's wall time matters, the native app could run more than one fill turn per frame while idle; that is a scheduling choice in the frontend, not a provider change, and it is not made here.
- Not measured: a physical display and GPU, high-DPI, other platforms (pending verification rows stay open).

## NF-019: Version control views {#nf-019-version-control-views}

The native workbench's version control: the Version Control tool window, comparison tabs with staging of hunks and lines, history with the graph, line annotations, the three-way merge pane, operations with plan, review and progress, ignore explanations, submodules and worktrees, and the change marks' preview with Revert. With them, the references list and the find bar moved to the shared components (owner decision 5 at checkpoint B). Everything comes from the core's version control subsystem and the provider's offers; no Git word is written in the frontend. User guide: [version control](../guides/version-control.md).

**Commits** (`nf(019)`): fbe509e tool window, 363749e comparison tab, 871282f editing in a comparison, cc65286 history, ae6455b line annotations, 456ff37 merge pane, bfd94d3 operation results and Explorer entries, 0d48d6e references, 823415a find bar, f683b9a scenes and the slow or lost connection test, 22f5d63 plan editor and run progress, 87616e8 the remaining commands, ec7e129 change mark preview, and 72e3e15 close-out.

**Changed files.**

- **Models** (`crates/ide-workbench/src/model/`, toolkit-free):
  - `vcs.rs` (new): repositories, changes grouped by the provider's states, actions, pending, stale and failed reads, running operations, ignore explanations, results of inspections.
  - `diff.rs` (new): rows, layouts, line selection for staging, editing sides.
  - `vcs_history.rs` (new): graph lanes, pages, filters, annotation labels.
  - `merge.rs` (new): blocks, sides, resolve blocker.
  - `references.rs` (new): references grouped by file.
  - Extended: `vcs_form.rs` (plan items, plan notes, run summary), `changes.rs` (stepping, preview, revert), `status.rs` (bare repositories own no files), `shell.rs` (tab keys `Comparison` and `History`; 13 version control commands), `keymap.rs` (Alt+F5, Shift+Alt+F5).
- **Views** (`apps/desktop/src/`): `vcs_ui.rs`, `diff_ui.rs`, `vcs_history_ui.rs`, `merge_ui.rs`, `references_ui.rs` (new); `workflows.rs` (find bar), `toolbar_ui.rs` (operation form, plan editor, results dialog), `explorer.rs`, `editor_host.rs` (change mark click), `present.rs` (11 surfaces: diff and three merge sides), `app.rs`.
- **Editor view:** `View::painted()` (the drawn lines, for the annotation column).
- **Scenes:** `apps/desktop/snapshots/vcs-{dark,light}-{diff,history,merge}.scene`.

**Decisions.**

- Comparisons, history and merges are editor tabs (`TabKey::Comparison`, `TabKey::History`; the merge pane sits above the file's own editor), so splitting, pinning and closing work as for documents.
- The working side of a comparison is the real editor (the WebView's was read-only); the comparison follows after a 300 ms pause.
- A plan's items offer a new message on every item, not only for the provider's *reword*: the provider ignores a message where its action takes none, and no action name is written in the frontend.
- A change mark's preview opens where the mark was clicked, in a small window above the editor.
- Pending, stale and failed reads are shown in the tool window itself (a status line, the list kept while re-read, Try Again).

**Requirement to evidence** (`axiom-desktop` tests unless named):

| Requirement | Evidence |
|---|---|
| Changes view, stage and commit | `the_version_control_tool_window_stages_and_commits` (real Git) |
| Status bar, Explorer badges, ignore explanations | `the_explorer_says_why_a_file_is_ignored_and_results_lead_on`; model `explains_ignore_decisions_in_one_line`, `summarises_status_for_the_status_bar` |
| Comparison side by side and unified, staging hunks and lines | `a_comparison_tab_stages_one_change_of_a_file` |
| Editing the working side | `the_working_side_of_a_comparison_is_edited_in_place` |
| Operations with plan, confirmation and progress | `an_interactive_plan_is_edited_reviewed_and_run` (real Git rebase); model `explains_a_plan_most_serious_first`, `summarises_runs` |
| History graph, file history, revision details | `the_history_tab_lists_revisions_and_opens_their_changes`; `vcs_history` model tests (7) |
| Annotations | `line_annotations_label_each_run_and_open_its_revision` |
| Three-way merge: take, edit, resolve | `the_merge_pane_takes_sides_and_marks_the_file_resolved`; `merge` model tests (6) |
| Submodules and worktrees | `the_explorer_says_why_a_file_is_ignored_and_results_lead_on` (results lead to Add Folder and Merge); real window with a submodule and a linked worktree |
| Change marks: preview, Revert, moving between changes | `the_editors_version_control_commands` (also Open Changes, Compare with Revision, Operations…, Refresh) |
| Slow and disconnecting workspace never blocks input | `version_control_on_a_slow_or_lost_connection_never_blocks_input`: a synthetic provider (1.5 s status, then a lost connection); pending, stale and failed states shown, every frame under 500 ms, typing goes on |
| Provider-neutral | The slow test's provider is not Git; nothing in the views names Git |
| Keyboard and accessibility | Every test above drives the window through names and roles (`Role::Status` counts, toggle states, tree items); arrow keys and Enter in the references and change lists |
| Scenes in both themes | `the_version_control_scenes_in_both_themes` (fixed Git dates, so ids repeat) |
| References list and find bar on shared components | `the_references_window_groups_by_file_and_opens_from_the_keyboard`, `the_find_bar_speaks_its_options_and_count_and_steps_with_its_buttons` |

**Ported WebView tests.**

- `vcs.test.ts` (3 of 3): `status.rs` `finds_the_deepest_repository_across_providers` and `summarises_status_for_the_status_bar`, and `vcs.rs` `explains_ignore_decisions_in_one_line`.
- `vcsHistory.test.ts` (7 of 7): `vcs_history.rs`.
- `merge.test.ts` (5 of 5): `merge.rs`.
- `vcsOps.test.ts` (5 of 5): `vcs_form.rs`.
- `diff.test.ts`, 4 of 6 ported (`diff.rs`; `changes.rs` `finds_each_change_and_wraps` and `reverts_a_change_to_the_bases_lines`). The other 2 are replaced:
  - *Turns line hunks into character ranges* is CodeMirror decoration work; the editor's marks from hunks are tested by `change_marks_show_beside_lines_changed_since_the_index`.
  - *Marks added, modified and deleted lines* is replaced by that same test.
- `src-tauri/tests/vcs.rs` (7 host flows): each is covered by the window test of the same flow (status, ignore, staging, operations, history and annotations, merge, worktree).

**Measurements.** None claimed beyond the slow test's bound (no frame over 500 ms while a 1.5 s status read runs). The views read the core's state once a frame and cache what the core reports as changed; their cost was not measured separately.

**Parity lines closed.** In the inventory every NF-019 line is now working: the version control commands, `DiffView`, `MergePane`, `VcsHistory`, `VcsOperations`, `locations` and `FindBar`. Totals: 197 working, 13 partial, 6 missing. The checkpoint B rows *Editor* (change marks without Revert, no annotations, the find bar) and *Language features* (the references list) and the list *Still the egui application's own* no longer apply to these items.

**Pending verification.** PV-10 added (real windows on Windows and macOS, high DPI, screen readers). PV-8 still covers the shell. No row is cleared.

**Limitations and unverified behaviour.** See [limitations](./limitations.md#version-control):

- The merge sides and the read-only comparison side have no syntax colours.
- The change preview opens at the click, not inline under the line.
- Line annotations are a single accessible element.
- The results dialog cuts long messages.
- The References window shows line text only where the core has it.
- Checked in a real window on Linux under Xvfb only (screenshots `unified-ui/nf019-*`); nothing was verified with a screen reader.

## NF-020: AI views {#nf-020-ai-views}

The native workbench's AI: a registered tool window on the right bar with Chat and Agent tabs, the request preview, edit proposals through a review dialog, inline ghost text, and the approvals for the agent's plan and tasks, inline suggestions and debugger sharing. Everything comes from the core's AI session (`ide_core::ai_session`); the model in `ide-workbench` is toolkit-free and reads no files. The old `ai_ui.rs` chat panel and `agent_ui.rs` were replaced at parity and `agent_ui.rs` deleted. User guide: [use AI](../guides/ai.md#chat).

**Commits** (`nf(020)`): b136880 tool window, model and approvals; 2c970ba window tests and scenes; 8c2ffd4 review dialog and short approvals; and 89dcad7 close-out.

**Changed files.**

- **Model** (`crates/ide-workbench/src/model/ai.rs`, new): the command map (`AI_REQUESTS`), role and step names, transcripts with looks (heading, plain, muted, code, added, removed) as an editor-view `Source`, answer link candidates, first-party confirmations (`send_confirmation`, `agent_confirmation`, `inline_confirmation`, `debugger_confirmation`), `AiView` (conversation, attachments, statuses, agent steps, cost and limits), bounded `Inputs` and the `Panel` that rebuilds only when the session's version or the file list changes.
- **Views** (`apps/desktop/src/`): `ai_ui.rs` (rewritten: tabs, chat, agent, preview, approval and review dialogs, inline and debugger flows), `agent_ui.rs` (deleted), `app.rs` (one `Dialog::AiApproval` replaces `AllowInline` and `AllowDebugger`), `workflows.rs` (review keeps its transcript and view), `present.rs` (14 surfaces: conversation, agent log, dialog text), `style.rs` (chat syntax colours removed), `shell_ui.rs`.
- **Scenes:** `apps/desktop/snapshots/ai-{dark,light}-{chat,preview}.scene`; `shell-{dark,light}-small.scene` regenerated (the AI window's header).

**Decisions.**

- Approval chrome is fixed and first-party: titles, bodies and buttons come from the model's confirmation functions, never from the provider. The dialog re-checks the confirmation on approve and refuses if what was asked changed while it was open. Focus starts on Cancel; Escape declines.
- The request preview and its confirmation are one dialog (the WebView shows the page's preview and then the host's native confirmation with the same wording).
- Answer links are checked against the core's quick-open file list instead of the disk, so the views keep no file access (the last two allowances in `views_reach_files_only_through_the_core` were removed).
- Code in answers is monospace with muted fences, without syntax colours (the WebView's answers are plain text too).
- The window is always registered on the right bar and explains provider setup when none is configured; when hidden, the model is not rebuilt.
- No debugger control by AI: the debugger commands only explain; sharing state needs its own approval.

**Requirement to evidence** (`axiom-desktop` tests unless named):

| Requirement | Evidence |
|---|---|
| Chat, context selection, preview, cancel, retry, links | `chat_previews_exactly_streams_cancels_retries_and_links_only_real_files` |
| Proposals through the reviewed-edit flow | `ai_edit_proposals_are_reviewed_partially_or_fully_and_undone_together`; model `a_review_is_one_document_with_each_edits_first_line` |
| Inline ghost text: opt-in, accept, dismiss | `ghost_text_needs_the_opt_in_yields_to_completion_and_is_invalidated` |
| Agent plan and task approvals | `the_agent_plans_reads_proposes_for_review_and_stops_on_request`; model `confirmations_keep_the_first_party_wording` |
| Debugger sharing through its own approval, no AI control | `debugger_state_is_shared_only_after_its_own_permission`; model `commands_know_which_need_the_debugger_permission` |
| Sharing rules shown as today | `confirmations_keep_the_first_party_wording` (the WebView host's wording) |
| Keyboard reachable and named | `the_ai_window_is_named_works_from_the_keyboard_and_idles_while_hidden` (every control named; tabs, Ctrl+Enter, Escape, Enter on Cancel) |
| No work while hidden | the same test (`builds` stays 0 while hidden) |
| Slow or disconnecting provider | `the_ai_window_shows_a_slow_or_lost_provider_and_never_blocks_typing` |
| User text laid out by the editor view | Conversation, agent log, preview and review text are editor-view text views (`text_view::show`); `views_use_tokens_only` |
| No std::fs or polling in models or views | `views_reach_files_only_through_the_core` with no allowances |
| Scenes in both themes | `the_ai_scenes_in_both_themes` |

**Ported WebView tests.**

- `ai.test.ts` "AI commands" (4 of 4): `commands_map_the_cores_ids_to_requests`, `commands_know_which_need_the_debugger_permission`, `confirmations_keep_the_first_party_wording` (preview, consent or refusal), `roles_and_agent_steps_are_named`.
- `ai.test.ts` "inline ghost placement" (4): not ported. They test the page's replica of the document (revision, caret, unconfirmed edits, length checks); the native editor has no replica, the core owns the caret and the revision, and placement and invalidation are covered by `ghost_text_needs_the_opt_in_yields_to_completion_and_is_invalidated`.
- `src-tauri/tests/ai.rs` (host flows): each is covered by the window test of the same flow above.

**Measurements.** None claimed. The slow-provider test bounds frames while a request hangs and then fails; the window's cost was not measured separately.

**Parity lines closed.** View `ai` and components `AiPanel`, `AiPreview` and `Review` are working in the inventory (totals: 201 working, 9 partial, 13 missing). The checkpoint B list *Still the egui application's own* no longer applies to the AI and agent views or to the review and request preview dialogs.

**Pending verification.** PV-11 added (real windows on Windows and macOS, high DPI, screen readers, a real provider). No row is cleared.

**Limitations and unverified behaviour.** See [limitations](./limitations.md#extensions-profiles-ai):

- No syntax colours in answers.
- Links follow the core's file list.
- The review dialog lists edits beside one document of the proposed text.
- An unchecked checkbox is faint on some backgrounds.
- Checked in a real window on Linux under Xvfb only, with a fake local provider, up to the agent's plan approval (screenshots `unified-ui/nf020-ai-0[1-5]-*`); nothing was verified with a screen reader.

**Later (AW-009).** The AI tool window was retired: the chat is the **Chat** mode of conversation tabs and the agent is the Agents window; stored layouts move from `ai` to `sorite.ai.agents`. Parity is tracked in the [agentic workbench ledger](./agentic-workbench-validation.md#aw-009).

## NF-021: Preview host and Markdown preview {#nf-021-preview-host}

The native workbench's first web content: the Markdown preview, shown by an isolated preview host (`axiom-preview-host`) that owns one WebKitGTK view, talks to the workbench over a typed, bounded channel, and is ended when its tab closes. Design: [preview host](../architecture/preview-host.md) and the proposed [ADR 0084](../adr/0084-preview-host-arrangement-per-platform.md) (arrangement per platform).

**Commits** (`nf(021)`): 8e06f39 channel, host and model; 3633de3 preview tab; 3ba0f38 window tests with a fake host; a6229b2 CI job and real host test; 83f3e4d reclamation workload and the `XAUTHORITY` fix; and the close-out. Owner fixes on this branch during the package: c3c51c3 (X11 handles gated to Linux, formatting) and 007ea5a (one shared sandbox preflight for both hosts).

**Changed files.**

- **Channel** (`crates/ide-preview-channel`, new): messages, limits, `Outbox`, `RateLimit`, `read_line`, the page document, content policy, theme and page script (`page.rs`), and the fake host for tests (`src/bin/ide-fake-preview-host.rs`).
- **Host** (`apps/preview-host`, new package outside the workspace with its own lockfile): `main.rs` (refuses outside Linux), `linux.rs` (sandbox check, wry view, scheme handler, X11 embedding, focus), `tests/real_host.rs`.
- **Model** (`crates/ide-workbench/src/model/markdown_preview.rs`, new): stages, page sending per revision and theme, caret follow, host answers to actions, status texts, theme from tokens; `shell.rs` (`TabKey::Preview`, command `markdown.preview`).
- **Views** (`apps/desktop/src/`): `preview_host.rs` (process, supervision, ping, hidden end), `markdown_preview_ui.rs` (tab, frame, placement, focus, toasts), `app.rs`, `shell_ui.rs`, `notifications_ui.rs`, `perf_workloads.rs` (`preview`), `preview_tests.rs`.
- **CI**: job *Preview host (Linux)* (format, lint, tests, then the real host under Xvfb); `tools/ci/selection.py` selects it for the host, the channel and the vendored Wry.
- **Measurement**: `tools/perf/preview_reclamation.py`, data `data/native-frontend-nf021-reclamation.json`.

**Decisions.**

- Linux X11 embeds the host's window by reparenting; Wayland uses the host's own window (fallback); Windows and macOS refuse with a reason until measured there (ADR 0084, proposed).
- The host is a separate package so WebKitGTK never links into `axiom`; it reuses the WebView candidate's sandbox preflight and vendored Wry.
- The keyboard stays with the workbench: on X11 the embedded window gets no key events until the workbench hands focus over, because X11 sends keys to the window under the pointer.
- The preview hides under dialogs, popups and the palette (it is never focusable under a confirmation) and shrinks above transient notifications.
- The scheme handler serves only the page. Images show the WebView's placeholder; a trust-checked resource route waits until a preview needs one.
- `XAUTHORITY` is passed to the host explicitly: the secrets filter drops it because of its name, and without it the host cannot open most X displays (found by the reclamation run, regression test `the_display_cookie_path_reaches_the_host_and_nothing_else_is_added`).

**Requirement to evidence.**

| Requirement | Evidence |
|---|---|
| `PreviewHost` interface with the per-platform arrangements | `preview_host.rs`; host `place` (X11 embed, else own window); refusal outside Linux; ADR 0084 |
| Created on first show, ended on close or hidden timeout, never warm | `a_markdown_preview_opens_beside_its_document_and_its_host_lives_only_with_it`, `a_hidden_preview_is_hidden_then_ended_and_comes_back_when_shown` |
| Crash and hang detection with reload | `a_crashed_hung_or_rule_breaking_host_is_ended_and_reloads` (crash, hang, oversize, flood, wrong version; every frame under 500 ms) |
| Typed, versioned, bounded channel; host ended on violation | channel tests `the_host_may_say_only_what_is_listed_within_its_limits`, `the_rate_limit_allows_a_burst_then_the_average`, `a_slow_host_gets_only_the_latest_of_each_kind`, `lines_are_read_within_their_limit`, `the_first_message_is_a_greeting_of_this_version`; the window test above |
| Channel fuzzing | `fuzzed_lines_never_panic_and_accepted_ones_keep_their_bounds` (40,000 inputs) |
| Strict content policy, navigation refused, scripts off | `the_page_refuses_scripts_fetches_and_navigation`; real host: the page's own script does not run |
| Sandbox verified before content loads, refusal explained | `a_refused_sandbox_is_explained_and_nothing_is_loaded`; real host: `WebKitWebProcess` in new pid, net and mount namespaces (user namespace when not root), seccomp 2, no new privileges |
| Unprivileged sandbox run | CI job *Preview host (Linux)* runs the real host as the runner's user |
| Markdown parity: scroll sync and links | `the_caret_is_followed_block_by_block`, `clicks_and_links_in_the_page_move_the_caret_and_open_files`, `classifies_links_anchors_local_files_web_links` |
| Focus hand-over, no focus under a confirmation | `markdown_preview_ui.rs` (`preview_covered`); checked by hand in a real window (below) |
| Reclamation over 1, 20 and 100 cycles; open time | `tools/perf/preview_reclamation.py` (below) |
| Nothing polls while hidden | the hidden window test (no ping while hidden); `pages_are_sent_once_per_revision_and_theme_and_only_with_a_sandbox` |
| Theme as data, both variants | `the_page_theme_comes_from_the_tokens_in_both_variants`, `the_theme_follows_light_and_dark` |

**Ported WebView tests.** `markdownPreviewModel.test.ts` (3 of 3): `finds_the_carets_block`, `classifies_links_anchors_local_files_web_links`, and the UTF-16 conversion case inside the model tests.

**Measurements** (advisory; Linux x86_64 cloud VM, 4 vCPU Xeon 2.30 GHz, 16 GiB, no GPU, Xvfb 1600×1000, scale 1, software rendering, WebKitGTK 2.52.6, run as root; release build; two runs; data in `data/native-frontend-nf021-reclamation.json`):

| | Run 1 | Run 2 |
|---|---|---|
| Process tree before (README open) | 134.7 MiB | 134.7 MiB |
| While open (host, 2 bwrap, web and network process) | +159.7 to +160.2 MiB | +160.0 to +160.5 MiB |
| 30 s after closing cycle 1 / 20 / 100 | +0.7 / +1.3 / +1.5 MiB | +0.8 / +1.5 / +1.6 MiB |
| Open time, first / median of 99 / slowest | 297 / 297 / 470 ms | 288 / 300 / 398 ms |

Every close left only `axiom` in the tree; the limit (15 MiB) holds on Linux. Windows and macOS were not measured, because the preview is unavailable there.

**Checked by hand** in a real window (Linux, Xvfb): the preview opens beside its document in the theme's colours; a click in the page moves the caret; the caret marks its block; typing updates the page; the keyboard stays in the editor with the pointer over the page; a file link opens the file at its heading; a web link shows a note above the preview; Reload. Screenshots `unified-ui/nf021-preview-0[1-5]-*`.

**Unified UI.** The preview is an editor-workspace tab beside its document (U8), opened by the registered command `markdown.preview`. Its frame (header, Reload, status lines for starting, loading, unavailable and stopped) uses tokens and the shared header; the page gets the theme as data. The inventory's `markdown.preview` command (palette and the View menu, added beside Reopen Closed Editor), `preview` view and `MarkdownPreview` component are working (totals: 204 working, 9 partial, 10 missing).

**Extension gap.** The owner's amendment makes Markdown preview a bundled extension, enabled by default, under the ADR 0072 disable contract. EM-008 (binding bundled features to their extensions) is not done, so the preview has no manifest or Extensions entry yet and cannot be disabled; it is recorded for EM-008.

**Pending verification.** PV-12 added (Wayland window, Windows and macOS arrangements, physical hardware, a screen reader in the page). No row is cleared.

**Limitations and unverified behaviour.** See [limitations](./limitations.md#native-workbench-in-progress): Linux only; images as placeholders; WebKit's link tooltip is its own window and the workbench's tooltips are covered by the preview; not yet an extension.

## NF-022: Extension user interface {#nf-022-extension-ui}

What an extension can put on screen in the native workbench: its commands on the toolbar and in the Explorer's and tab menus, its declared views drawn by the window's own tree, its status items' text, and (built and tested, not yet reachable) a web panel in its own sandboxed host. Design: [extension user interface](../architecture/extension-ui.md), including the macOS security review; ADR 0084 §6 (proposed) amended for panels.

**Owner decision** (Dec 14): build the web panel boundary on the preview host now, with no manifest field; no extension can declare a page until the Tier 3 page contract.

**Commits** (`nf(022)`): 0ffbb91 declared views; cc33e56 views without a grant, shadowing, unregistering (after NF-R19); 1810c96 contributed commands; a2ce09d status items (after NF-R20); bd5d3ef web panel boundary; f2f508c confirmation, slow source and scenes; and the close-out.

**Requests to Phase 3.** NF-R19 (layout view ids accept presentation ids; 16aa738) and NF-R20 (`request_status_text` / `status_text`, run as the contributor; c2aae19). Both landed and were merged.

**Changed files.**

- **Model** (`crates/ide-workbench/src/model/`): `declarative.rs` (new: the WebView's tree model, panels shown or hidden, paging), `views.rs` (contributed views in the catalogue, interned ids up to 512), `commands.rs` (`contributed`), `status.rs` (`Texts`, `entries_with`), `events.rs` (invalidation kinds).
- **Views** (`apps/desktop/src/`): `contributed_ui.rs` (new), `panel_hosts.rs` (new), `toolbar_ui.rs`, `explorer.rs`, `shell_ui.rs`, `components.rs`, `app.rs`; tests `contributed_tests.rs` (new).
- **Channel and host**: `crates/ide-preview-channel/src/panel.rs` (new), channel version 2; `apps/preview-host` `--panel` mode; real-host test.

**Requirement to evidence.**

| Requirement | Evidence |
|---|---|
| Extensions view (list, enable, details, contributions) | Done in EM-005 ([native Extensions view](#native-extensions-view)) |
| Contributed commands, menus and keys through the one command path | `an_extensions_commands_join_the_toolbar_explorer_and_tab_menus`, `surfaces_add_only_extensions_commands_enabled_by_their_scene`; keys and the palette already in NF-011; real window (below) |
| Declared views only as far as the contracts define | Tree drawn; other models say not available (`only_trees_are_drawn`); `a_contributed_tree_view_is_shown_named_driven_by_keys_and_paged`, `an_extensions_view_without_a_grant_says_why_and_an_unregistered_one_leaves` |
| Capability status text (NF-011 gap) | `a_contributed_status_item_shows_its_capabilitys_text_as_plain_text` |
| Web panels: sandboxed, typed channel, own data, one process per extension, never shared | Real host: `an_extension_panel_reaches_nothing_but_its_channel_and_keeps_its_data_to_itself`; fake host: `one_host_per_extension_and_messages_reach_only_their_own`, `bad_ids_extra_hosts_and_oversized_pages_are_refused`, `a_host_without_a_sandbox_or_that_breaks_the_rules_is_forgotten`; channel `messages_are_bounded_both_ways_and_delivered_as_strings`, `only_the_panel_is_navigable_and_ids_are_plain`, `the_policy_comes_first_and_refuses_every_fetch` |
| macOS arrangement with a written review | [Security review](../architecture/extension-ui.md#macos-arrangement-for-panels-security-review): isolated host in its own window (proposed); refused until verified (PV-13) |
| Contributions cannot draw over a confirmation | `a_confirmation_keeps_the_keyboard_from_a_contributed_view`; the preview's covered rule (NF-021) |
| Nothing runs while hidden | `requests` stays 0 while hidden (first window test); status items asked once, not per frame |
| Slow and lost sources | `a_slow_contributed_view_shows_loading_never_blocks_and_then_says_why` (every frame under 250 ms, typing goes on, the time limit gives a reason) |
| Keyboard and accessibility | First window test (tree role and name, roving focus, arrows, Enter); `assert_every_control_named` |
| Scenes in both themes | `the_contributed_view_scene_in_both_themes` (`contributed-{dark,light}-tree.scene`) |

**Hostile page, real host** (Linux x86_64 VM, Xvfb, WebKitGTK 2.52.6, run as root; two extensions at once, then a fresh host): file, loopback, preview-scheme, own-origin and other-extension-origin fetches, XHR, WebSocket and a worker were refused; images, frames, `window.open`, a beacon and navigation reached nothing (a loopback listener heard 0 connections); `window.sorite` could not be replaced; no bridge but `window.sorite` was present; the other extension's and the earlier host's `localStorage` and cookies were empty; a 5,000-byte message was dropped; of 2,000 flood messages 121 to 123 passed (burst 120 plus refill). Control run: with the panel policy relaxed (`connect-src *`, `worker-src *`) the own-scheme fetch was reached, so the test sees what the policy allows; the loopback fetch was still refused, for a reason not established here.

**Ported WebView tests.** `declarativeTree.test.ts` (9 of 9): the registry list and a removed view (window tests: the view joins the catalogue and leaves when unregistered); children under expanded rows, keyboard moves, names by label and cells (model tests); tree role and roving focus, markup as text, next page, origin and pending state (window tests); data cut (`says_when_data_was_cut`).

**Checked by hand** in a real window (Linux, Xvfb), with a local extension contributing two insert-text commands to the palette, toolbar, tab and Explorer menus: the toolbar's Extension Commands button lists the toolbar command and runs it; the tab menu and the Explorer menu list both after their own entries and run them. Screenshots `unified-ui/nf022-commands-0[1-3]-*`. Declared views and status items are covered by the window tests and scenes: no bundled extension contributes one yet.

**Unified UI.** Contributed views take their dock and the shared tool window frame (registry-driven, no per-view code, as the agentic workbench plan asks); contributed menu entries follow the surface's own entries after a separator; the toolbar keeps room for its one extension button before fitting its own items; status items follow the bar's order and its menu.

**Pending verification.** PV-13 added (panels on Windows, macOS and Wayland). No row is cleared.

**Limitations.** See [limitations](./limitations.md#native-workbench-in-progress): only the tree model; no main menu entries; Explorer commands run on the active document; no extension can open a panel yet; panels Linux only.

## NF-024: Dialogs, trust, external changes, recovery {#nf-024-dialogs}

Every dialog and safety behaviour of the WebView host in the native window. Most flows already existed from earlier packages (trust and per-root permission, save conflict, external changes, unsaved changes on close and quit, crash recovery, schema download, deletion, AI and extension consent); this package audits them against the WebView host's `DialogRequest` and `confirm` calls and closes the gaps.

**Commits** (`nf(024)`): 213a966 one dialog at a time; 3c02df6 managed-tool removal confirmation and override executable picker; 8daaf45 safe answer by default and Compare with Saved; 8e0a010 shared banner and tests; and the close-out.

**Changes.**

- **One at a time** (`model::dialogs::Waiting`, bounded at 4): a dialog raised by an event (a save conflict, a closing window, a proposal for review, recovery on opening a folder) waits for the open one instead of replacing it, and shows when it closes; waiting questions about a document that closed are dropped. Before, a close request replaced an open Settings dialog and left its theme preview in place.
- **Unattended runs** (`--perf-startup`, `--perf-idle-memory`, `--perf-typing`): event dialogs are refused and logged, as the WebView host refuses `ask` when unattended. Benchmark workloads answer dialogs as a person would and are not unattended.
- **Cancel by default** (`components::safe_button`): every confirmation's safe answer (Cancel, Stay restricted, Later, Don't Allow) takes the keyboard focus when the dialog opens, so Enter answers it. The AI dialogs already did this (NF-020).
- **Missing prompts**: removing a Sorite-installed tool now asks first, with the WebView host's wording; an override's executable is chosen with the platform's file chooser (`rfd`, as for folders and files).
- **Compare with Saved** (`file.compareWithSaved`) in the palette and the editor tab menu.
- **Banners** (restricted mode, external changes) are one shared component; the message is an alert for assistive technology. Scenes changed by that role only (16 lines).

**Requirement to evidence.**

| Requirement | Evidence |
|---|---|
| First-party modal confirmations, Cancel by default, one at a time | `enter_on_a_fresh_confirmation_takes_the_safe_answer`, `a_save_conflict_waits_for_the_open_dialog`; model `a_raised_dialog_waits_for_the_open_one_and_shows_in_order` |
| Refused in unattended runs | Model `unattended_runs_and_a_full_queue_refuse`; `App::unattended` covers the three measurement modes |
| File and folder pickers through the platform | `rfd` for Open Folder, Inspect Artifact, Save As and override executables (not driven in CI: a platform chooser cannot be scripted there) |
| Trust and per-root permission | `enter_on_a_fresh_confirmation_takes_the_safe_answer` (stays restricted); explorer per-root grant test (NF-012) |
| External changes: detect, compare, keep or reload | `an_external_change_is_shown_and_reloading_asks_first`, `compare_with_saved_shows_the_file_on_disk` |
| Unsaved changes on close | `closing_an_unsaved_tab_asks_and_cancel_keeps_it`; quit asks the same way (`ConfirmExit`, not driven: kittest cannot send a window close) |
| Recovery of unsaved documents; data survives a crash | `unsaved_changes_are_offered_after_a_crash` (NF-012); the core's recovery tests |
| Managed tool removal asks | `removing_a_managed_tool_waits_for_the_persons_answer` |
| Self-test and diagnostics | `kit.py selftest` and the renderer note (NF-009); no separate native flag |

**Not carried over or different.** Neither workbench has a hot exit: on quit with unsaved changes the person is asked (save all, quit without saving, cancel), and recovery copies cover crashes only. A crash writes no report file; the panic message goes to standard error and nothing is sent anywhere, as in the WebView host.

**Pending verification.** PV-8 (shell, including dialogs) still covers real windows on Windows and macOS and screen readers. No row is cleared.

## After NF-023: native Resources window (Phase 3 030) {#native-resources-window}

Asked by the Phase 3 owner for the 030 checkpoint. `crates/ide-workbench/src/model/resource_monitor.rs` (new; 5 tests: unavailable never zero, RSS only where given, grouping, row text, cost and disk text) and `apps/desktop/src/resources_ui.rs` (new), tests `resources_tests.rs`. The view joins the catalogue as `resources` (right dock, not on the bar; opened from the View menu), and `Invalidation::Resources` routes to it.

| Requirement (Phase 3 030 note) | Evidence |
|---|---|
| Tell the core when shown or hidden; nothing samples while hidden | `the_resources_window_samples_only_while_shown`: no sampler and no read while hidden, a sampler while shown, none after hiding |
| None shown as unavailable, never 0; RSS only for one-process rows | `missing_measures_read_unavailable_never_zero`, `rss_is_shown_only_when_the_core_gives_it` |
| Owner actions with the core's refusal shown | Row buttons call `resource_action`; `Monitor::act` keeps the error |
| Redraw on `Invalidation::Resources` | Window test: a refresh arrives through the invalidation |
| Sample cost visible | Cost line (window test checks it is shown) |
| Hidden by default, opened from the View menu | Window test; real window |

**Checked by hand** in a real window (Linux, Xvfb, debug build): rust-analyzer (with its proc-macro server, one row), a running task and a terminal, each with its controls; dark and light. Screenshots `unified-ui/p030-resources-{dark,light}-0[12].png`. The status-bar memory label's own timer is the Phase 3 owner's open decision and is unchanged.

## NF-023: Appearance, settings and development environment {#nf-023-settings}

The native Settings dialog (U16), the development environment pages, and icons and sizes from the appearance settings. Guide: [settings and appearance](../guides/settings.md); design: [theming](../architecture/theming.md#design-tokens-native-workbench).

**Commits** (`nf(023)`): a825f66 icons from the core's resolver; eb67e8b the settings dialog; 1b17533 development environment pages; d2ac5cd settings in Search Everywhere; 1f73afe pages from the core's settings catalogue (after NF-R21); 1204c2a icon size; 6f269e5 scenes, contrast check, embedded extension follows changes; 7808129 file associations; and the close-out.

**Requests to Phase 3.** NF-R21 (settings catalogue: `settings_catalogue`, `setting`, `set_setting`, `reset_setting`, `Invalidation::Settings`; 6718bc1) landed and was merged. **NF-R22** (new, not blocking): a call that writes or removes one entry of a map setting (`[files] associations`, `[schemas] associations`), so the Languages page can edit associations instead of listing them.

**Changed files.**

- **Model** (`crates/ide-workbench/src/model/`): `settings.rs` (new: categories, fields from the catalogue and the dialog's own fields, draft and apply, scopes, planned features, search, associations), `toolchains.rs` (new: the environment pages' cache and texts), `file_icons.rs` (new: icons through `IconRef`), `tokens.rs` (`with_icon_size`), `shell.rs` (`view.selectTheme`, `view.toolchains`), `explorer.rs`, `breadcrumbs.rs`, `events.rs`.
- **Views** (`apps/desktop/src/`): `settings_ui.rs` (new), `style.rs`, `app.rs`, `toolbar_ui.rs`, `shell_ui.rs`, `explorer.rs`, `extensions_ui.rs`; tests `settings_tests.rs` (new, 12).

**Requirement to evidence.**

| Requirement | Evidence |
|---|---|
| Tokens as data, light and dark, contrast rules | `both_themes_pass_contrast_for_every_text_pair` (tokens); `the_dialog_colours_pass_contrast_in_both_themes` (the visuals actually drawn) |
| Dialog from the toolbar, searchable, categories only when they have settings, Experiments last | `settings_open_from_the_toolbar_with_their_categories`, `the_search_filters_categories_from_the_keyboard` |
| Scopes, effective value and origin, validation, apply, cancel, reset, restart notes | `catalogued_editor_settings_apply_per_language` (language scope, refusal kept pending); model tests in `settings.rs` |
| Settings in Search Everywhere | `search_everywhere_opens_a_setting` |
| Live theme preview, Cancel restores | `the_theme_previews_at_once_and_cancel_puts_it_back` |
| Experiments: real switches, planned features with their package | `experiments_apply_on_apply_and_list_planned_features` |
| Development environment pages, nothing read while hidden | `the_development_environment_pages_read_only_while_shown` (read counter 0 while hidden, again only when versions move); model tests in `toolchains.rs` |
| Supporting-file views | Schema status: status bar item (`sorite.status.schema`, NF-011) and `a_remote_schema_downloads_only_after_the_person_agrees`; associations: `the_languages_page_lists_file_associations`, `associations_list_languages_then_schemas` |
| Icon resolver seam, lint, icon size, redraw on appearance | `views_use_tokens_only` (kind-and-icon rule); `the_icon_size_setting_sizes_icons`; `Effects.appearance` repaints |
| Settings > Extensions embeds the extension settings | `an_extensions_settings_open_inside_the_dialog`, `an_embedded_extension_page_follows_a_change_made_elsewhere` |
| Rainbow colours in Appearance | Under Extensions, with the contrast note (EM-006); Appearance points there |
| Keyboard and accessibility | `assert_every_control_named` in each dialog test; search, arrows, Escape |
| Scenes in both themes | `the_settings_scene_in_both_themes` (`settings-{dark,light}-appearance.scene`) |
| Slow and changing states | Discovery in progress shows *Looking for installations…* and never blocks (the read-counter test waits for it); an extension changed elsewhere (above); a refused value stays pending with the core's reason |

**Ported WebView tests.** `appearance.test.ts` and `src-tauri/tests/appearance.rs`: the theme list, preview and restore, icon size and high contrast (dialog and model tests); `toolchains.test.ts`: offers, job texts, requirement status, grouping (model tests in `toolchains.rs`); `src-tauri/tests/toolchains.rs`: covered by the core's own tests, which the pages call.

**Checked by hand** in a real window (Linux, Xvfb): every category, the theme preview and Cancel, the Languages and Build pages, an extension's settings, and large icons. Screenshots `unified-ui/nf023-settings-0[1-8].png`, `unified-ui/nf023-icons-large.png`.

**Pending verification.** PV-14 added (the dialog on Windows and macOS, at 150 % and 200 %, with a screen reader). No row is cleared.

**Limitations.** See [limitations](./limitations.md#native-workbench-in-progress): associations and other map settings are listed, not edited (NF-R22); scopes are the application and a language only; a `theme` key written by hand shows its origin as the default.

## NF-025: Security review {#nf-025-security}

A review of the native application and the preview channel against the [security model](../architecture/security.md), before parity is declared. **It was written by the same author who built the native frontend**: it is a self-review, done with the security, fuzz-testing and code-review checklists, and not an independent audit. What was not examined is listed at the end.

**Commits** (`nf(025)`): c46617c preview channel fuzz campaign; b40674c scheme handler decision as one tested function, label fuzz; c0c4239 terminal paste fix, preview host under `cargo deny`; d01af62 hostile drops; 515cc80 caller source check; NF-R23 from Phase 3 (145acb3, merged as 14e8647); and the close-out.

**Conditions.** Linux x86_64 container (Ubuntu 24.04, no GPU, Xvfb), `rustc 1.97.0`, `cargo-deny 0.22.3`. Windows and macOS run the same tests in CI (the fast tier); the long fuzz campaigns run on the Linux extended job only.

### Findings

| Id | Finding | Severity | State |
|---|---|---|---|
| S-1 | **Terminal paste could end its bracket early.** `ide-terminal` removed the end-of-paste marker `ESC[201~` from pasted text once; a nested marker (`ESC[20` `ESC[201~` `1~`) became a marker after one pass, so the rest of a hostile clipboard would run as typed commands even with bracketed paste on. Only the native terminal calls this path (xterm.js brackets pastes itself in the WebView). | High | **Fixed**: the core removes the marker until none is left (NF-R23, 145acb3, Phase 3 unit test); the native terminal also passes pastes through `clipboard::for_terminal` (`a_terminal_paste_cannot_end_its_bracket_early`). |
| S-2 | The preview host is its own Cargo workspace (WebKitGTK and Wry bindings) and its lock file was not checked by `cargo deny` in CI. | Low | **Fixed**: the CI dependency job now checks `apps/preview-host` with the same `deny.toml` (advisories, bans, licences, sources: all ok locally). |
| S-3 | The native development builds do not ship the preview host, so their third-party notices list only the workbench binary's crates. If the host is bundled (NF-027), its lock file must feed the notices too. | Info | Recorded for NF-027; nothing shipped is missing a notice today. |
| S-4 | Untrusted text is shaped and rasterised in the main process, which no sandbox contains (Stage C C5). | Medium, residual | **Owner to accept or direct.** Mitigations: the stack is Rust; fonts come from the system or the binary, never a workspace; text, label and channel fuzzing in CI (below); labels and lines are bounded. |
| S-5 | `fontique` memory-maps system font files (`memmap2`). Another process truncating a mapped font could crash the workbench (SIGBUS). | Low, residual | **Owner to accept.** System fonts only; the same is true of most native applications. |
| S-6 | GPU drivers run in the main process (the WebView keeps them in its own processes). | Low, residual | Accepted in Stage C; a software renderer remains available. |

No critical finding was found. The one high finding is fixed with regression tests in both layers.

### Threat review

- **Parsing and shaping of untrusted content in the main process.** File text, file names, tool output, provider replies and extension titles reach the screen only as glyphs: the editor view for documents, `Shared::label` for every other piece of user text (one row, at most `LABEL_MAX_CHARS` glyphs, controls and line breaks shown as one row). Nothing is interpreted as markup or script; there is no script engine in the process. Fuzzing: `arbitrary_text_never_panics` (editor view, 5 minutes in the extended tier since NF-002) and new `arbitrary_labels_are_bounded_and_never_panic` (labels: arbitrary bytes, direction controls, joiners, any width; one row, bounded glyphs, a cut label fits its room; 2 minutes in the extended tier, 60 s local release run passed).
- **Preview channel and scheme handler.** The channel is line-based JSON with typed messages and size limits per direction; the host is ended on any violation (NF-021). New `channel_fuzz.rs`: a seeded mutation fuzzer over every message of both directions, the page script's messages, navigation and extension-id checks, the script calls built from text, and the scheme handler's decision. Oracles: no panic; an accepted message is bounded and round-trips; the line reader never holds more than its limit; only the page itself (or `about:blank`) may be navigated to; a panel id cannot contain `/`, `:` or `%`; text given to a page script reads back as the same text (no break-out); the page is served only at its exact address and every answer, 404 included, carries the content policy and `no-store`; each input is handled within 250 ms. Fast tier 3,000 inputs; extended tier 1,000,000 with a new seed each run; locally 200,000 (seed 12345) passed in 2.25 s. `the_scheme_serves_the_page_only_at_its_exact_address` covers near misses (query, fragment, case, encoded and `..` paths, user info, another extension's origin). The scheme handler's decision moved into `ide_preview_channel::scheme_answer` so the host and the tests share it.
- **Extension panels per platform.** Linux: one isolated host process per extension (`sorite-panel://<id>`), incognito store, no devtools, clipboard or new windows, strict policy; the real-host hostile-page test (NF-022) shows that a panel reaches nothing but its channel. Windows and macOS: panels are refused (no host), so there is nothing to attack; PV-13 stays open. No manifest field can open a panel yet.
- **Confirmations and focus.** First-party modal dialogs worded by the asking code, safe answer focused, one at a time, refused in unattended runs (NF-024). Contributed views cannot take the keyboard from a confirmation (`a_confirmation_keeps_the_keyboard_from_a_contributed_view`); native child windows (preview, panels) are hidden while a dialog or popup is open (NF-021). Extension themes contribute editor colours only and share the chrome tokens of their kind, so they cannot hide or imitate trust, approval or attribution chrome (`extension_themes_keep_their_editor_colours_and_share_the_chrome`). Unified UI surfaces (toolbar selectors, Search Everywhere, notification actions and targets, contributed activity-bar entries and settings pages) run commands through the one command path and the core's checks; none of them can raise a confirmation.
- **Access check at the frontend boundary.** The frontend never names a caller: the core sets the user caller at its entry and `Caller` has no `Deserialize`. New source check `the_frontend_never_names_a_caller` over `apps/desktop` and `ide-workbench`.
- **Clipboard and drag and drop.** Copy writes plain text; the X11/Wayland primary selection is offered only up to 1 MiB. Paste into the editor is an edit through the core (undoable); paste into the terminal is S-1. Files dropped on the window are the person's choice and open like files from the Open dialog, at most 32 per drop and then only as far as the core's bounded background queue allows (a full queue refuses with a notice); a folder opens as a workspace in restricted mode, never while one is open. A dropped pipe or device is refused by the core before any read, so it cannot block the frame or a worker (`hostile_drops_are_bounded_and_never_block`).
- **Recovery data.** Written and read by the core (`<config>/recovery/`, owner-only folder, atomic records, header and scan limits, one owner session per record). The native workbench only offers it (one dialog, waiting behind another if one is open) and shows names as labels.

### `unsafe`

The project's native frontend crates (`axiom-desktop`, `ide-editor-view`, `ide-workbench`, `ide-preview-channel`, the preview host) contain no `unsafe`: each forbids it (the workspace lint `unsafe_code = "forbid"`, and the preview host's own manifest), and `tools/ci/unsafe_check.py` passes for 45 manifests.

The text stack (occurrences of the `unsafe` keyword in each crate's source, a count, not a review): `skrifa` and `read-fonts` forbid it; `harfrust` forbids it; `parley` 0 (the hits are the word in comments); `egui` 0 in code; `epaint`, `accesskit`, `accesskit_unix` 0; `swash` about 50 (unchecked reads in its font table parser and text tables); `fontique` about 60 (system font enumeration through fontconfig, DirectWrite and Core Text, and the font file memory map, S-5); `zeno` and `unicode-bidi` 1 each. Windowing and rendering are native-API wrappers with much more (`winit` about 900, `glow` about 2,700, `wgpu-hal` about 2,600, `wgpu-core` about 600), as is `webkit2gtk` in the preview host (about 1,800). Untrusted input reaches `swash`, `parley`/`harfrust` and `skrifa` as text only; font bytes are never taken from a workspace.

### Dependencies

`cargo deny check` (advisories, bans, licences, sources) passes for the workspace (588 packages) and for the preview host (237 packages); CI now checks both (S-2), plus the WebView app's two workspaces as before. Advisories policy (`deny.toml`): a RustSec vulnerability or a yanked version fails the job; an unmaintained notice for a crate the workspace depends on directly is reported for triage; exceptions are listed with a reason. The advisory database is fetched on every CI run, so a new advisory fails the next run of the dependency job. `cargo audit` was not installed in this container; `cargo deny` reads the same RustSec database. Notices for the native build: `tools/native-frontend/package_dev_build.py` lists every crate the binary links on its target (S-3 for the host).

### WebView protection to native equivalent

| WebView workbench protection | Native equivalent | Test or gap |
|---|---|---|
| Typed command contract; Tauri capabilities list only the app's commands; no plugins | No bridge: the workbench calls the core in-process. Previews and panels reach the workbench only through the typed, versioned, bounded channel | `channel_fuzz` (both tests), `an_extension_panel_reaches_nothing_but_its_channel_and_keeps_its_data_to_itself` |
| Content policy allowing only bundled scripts | Preview: no script at all; panel: its own inline script only, no network; the policy is sent with every answer of the scheme handler | `the_scheme_serves_the_page_only_at_its_exact_address`, scheme oracle in `channel_fuzz` |
| Paths from the page are workspace-relative, resolved by the core | Views reach files only through the core; a preview or panel cannot name a path (only its page is served) | `views_reach_files_only_through_the_core`, scheme tests |
| Trust and sharing grants only in a host-worded native dialog with the real path, Cancel by default | Native modal dialog worded by the workbench, safe answer focused | `enter_on_a_fresh_confirmation_takes_the_safe_answer` |
| AI sends, inline opt-in, debugger sharing and agent approvals confirmed natively; sealed preview | Native AI approval dialog over the core's sealed preview | `chat_previews_exactly_streams_cancels_retries_and_links_only_real_files` and the NF-020 tests |
| One dialog at a time; refused in unattended runs | `model::dialogs::Waiting`, `App::unattended` | `a_save_conflict_waits_for_the_open_dialog`, model tests (NF-024) |
| WebKit web processes sandboxed (bubblewrap, seccomp) | The preview host checks the sandbox before any content and refuses otherwise | `a_refused_sandbox_is_explained_and_nothing_is_loaded`; preview host CI job |
| Network process and X11 connection not isolated | Same, only while a preview or panel is open | **Gap** (unchanged in kind) |
| Bounded payloads, `busy` backpressure | The core's own limits; channel limits; labels (`LABEL_MAX_CHARS`); drops (32, then the core's queue); waiting dialogs (4) | `long_labels_are_bounded`, `hostile_drops_are_bounded_and_never_block`, channel fuzz |
| IPC fuzzing (`ipc_fuzz.rs`) | Channel, scheme, editor text and label fuzzing | Four campaigns in the fast and extended tiers |
| Page cannot assert who it is | The frontend never names a caller | `the_frontend_never_names_a_caller` |
| Extension themes cannot restyle chrome | Shared chrome tokens per kind | `extension_themes_keep_their_editor_colours_and_share_the_chrome` |
| Engine security updates come with the operating system | Native dependencies updated by the project | `cargo deny` on both lock files in CI; **maintenance cost moves to the project** |
| Text shaped inside the engine's sandboxed web process | Shaped in the main process | **Gap** (S-4, owner decision) |
| Bracketed paste handled by xterm.js | The core's terminal paste | S-1 fixed; `a_terminal_paste_cannot_end_its_bracket_early` |

**Checks.** `cargo fmt --check`; `cargo clippy` on the four native crates (clean); `axiom-desktop` 206 passed, 4 ignored (under Xvfb); `ide-workbench`, `ide-editor-view` and `ide-preview-channel` all pass; `selection.py check-tiers` and `unsafe_check.py` pass; docs build. One NF-024 test (`an_external_change_is_shown_and_reloading_asks_first`) failed once under full-suite load because it counted frames for a background reload; it now waits for the reload.

### Not examined

- No independent reviewer, and no external tool beyond `cargo deny` and the project's own fuzzers (no `cargo-fuzz`, sanitizers or Miri).
- The `unsafe` in dependencies was counted, not reviewed.
- Windows and macOS: panels and previews are refused there; the fuzz campaigns ran on Linux only.
- Accessibility output as an attack surface (a screen reader reading hostile text) was not examined beyond the bounded windows of NF-005.
- Pasting a very large clipboard into the editor was not measured for time.
- The core's own protections (workspace-anchored reads, trust, recovery storage) belong to Phase 3 and were read, not re-reviewed.

**Pending verification.** PV-15 added (fuzzing on Windows and macOS builds). PV-12 and PV-13 still cover previews and panels on other systems.

## NF-026: Checkpoint C (parity) {#nf-026-checkpoint-c}

**Presented to the owner on 2026-12-15; not yet approved. NF-027 does not start without the owner's approval.** NF-019 to NF-025 were reviewed together. Every feature of the frozen WebView workbench now has a native equivalent, line by line, except the gaps listed below, each with a package or a request for the owner's decision. The native workbench is still not the default, and hardware, real screen readers, real input methods, and Windows and macOS in a real window remain unverified (pending verification table).

**Commits** (`nf(026)`): 9bbb3c6 the wrapped mixed-direction defect (two causes found and fixed) and three inventory corrections; and the close-out. NF-019 to NF-025 are recorded in their own sections.

### Changed files

- `crates/ide-editor-view/src/layout.rs`: with soft wrap, a zero-width space separates a piece's own text from the stand-ins written after it.
- `crates/ide-editor-view/src/view.rs`: the bidi scan writes a sequence's start stand-in from the entry's settled level (`Seq::opened`, `open_start`), so an isolate opened by U+2068 and decided later starts in its decided direction.
- `crates/ide-editor-view/tests/text_correctness.rs`: two regression tests, minimised from generated seeds 48 and 182; both fail without the fix.
- `docs/docs/roadmap/data/unified-ui-inventory.json` and its page: three corrections (below).
- This section, the status table, the pending verification table, the [specification](./native-frontend-migration.md) status, the [remaining roadmap](./remaining-roadmap.md), [unified UI validation](./unified-ui-validation.md#nf-026-checkpoint-c), [limitations](./limitations.md); the queue's task file (removed).

### Review of NF-019 to NF-025 against ADR 0044 and the specification

| Rule | Finding | Evidence |
|---|---|---|
| Model and editor view are toolkit-free | Holds. New models since checkpoint B: `vcs`, `diff`, `vcs_history`, `merge`, `references`, `ai`, `markdown_preview`, `declarative`, `settings`, `toolchains`, `file_icons`, `dialogs`, `resource_monitor`, all without egui, eframe, winit, wgpu or glow types | `grep` over `crates/ide-workbench` and `crates/ide-editor-view`; `tests/boundary.rs` |
| Views reach files, processes and paths only through the core | Holds, with no allowance left (NF-020 removed the last one) | `views_reach_files_only_through_the_core` |
| The frontend asserts no identity | Holds | `the_frontend_never_names_a_caller` (NF-025) |
| No unsafe code | Holds in every native frontend crate and the preview host (`forbid`) | `tools/ci/unsafe_check.py`; NF-025 |
| Every queue, cache and buffer bounded | Holds. Added since checkpoint B: version control pages and annotation labels, AI transcripts, preview channel lines and messages, panel hosts (4), declarative pages and interned view ids (512), waiting dialogs (4), dropped files (32), the Resources window's sample | The packages' sections; NF-025 |
| Editor never waits on a workspace service | Holds. Version control, AI, preview, contributed views and the resource monitor are requests with a pending state | `typing_never_waits_on_a_slow_or_lost_workspace`; the slow or lost tests of NF-019, NF-020, NF-022 |
| Hidden views build nothing; nothing polls | Holds. Each new view reads only while shown (counters in its model); the preview host ends when hidden; the resource monitor samples only while its window is shown | `the_resources_window_samples_only_while_shown`, `a_hidden_preview_is_hidden_then_ended_and_comes_back_when_shown`, `the_ai_window_is_named_works_from_the_keyboard_and_idles_while_hidden` |
| Trust, permissions, confirmations | Holds; NF-024 made confirmations one at a time, safe by default and refused in unattended runs | NF-024, NF-025 |
| Shared crates changed only by agreement | Holds: NF-R19 to NF-R23, each landed by the Phase 3 owner | [Requests](#requests-for-shared-crate-changes) |

### Defect fixed at this checkpoint

NF-002's open defect (wrapped mixed-direction rows), which the owner asked to have fixed before this checkpoint, had two causes:

1. **Stand-ins after a piece moved a row break.** With soft wrap, a piece reads further than it keeps, and after what it reads come stand-ins for the rest of the line's direction context. They were shaped on the same row as the piece's text, so a row that the unbroken line ends at a later break could end earlier, and the piece kept that row. A zero-width space (a boundary neutral, which the bidi algorithm ignores) now lets the stand-ins move to a row of their own; that row is never kept.
2. **An isolate decided after it opened.** An isolate opened by U+2068 counts as left to right until a strong character decides it. Its sequence's start stand-in was fixed when it opened, so one decided right to left later still started left to right in the next piece's prefix, and a number after a nested isolate moved. The start stand-in is now written from the entry's settled level.

| Generated lines (`SORITE_TEXT_SEEDS=2000`, release) | Before | After |
|---|---|---|
| Wrapped (`any_split_of_generated_text_wraps_like_the_unbroken_line`) | 45 of 2,000 differ | 6 of 2,000 differ (seeds 414, 810, 856, 1305, 1800, 1850) |
| Unwrapped (`any_split_of_generated_text_matches_the_unbroken_line`) | 2 of 2,000 differ | 2 of 2,000 differ (seeds 660, 1046) |
| 300 seeds of each (the earlier record) | 3 wrapped differ (48, 182, 196) | All pass |

**Still open, not accepted as a gap:** 8 of 4,000 generated lines with many nested, unmatched direction controls still lay out one glyph run differently in pieces than whole. Only lines longer than the piece threshold (4,096 bytes in the application) are cut into pieces, and only the drawing differs; the text is unchanged. The causes of the remaining seeds were not investigated at this checkpoint. See the owner decisions.

### Parity status by area

| Area | Status | Packages | What differs or is missing |
|---|---|---|---|
| Shell | At parity, with additions | NF-011, UI-004, UI-005 | Popups and pickers stay inside the window. The macOS menu bar has not been tried on a Mac (UV-6) |
| Files | At parity | NF-012, UI-007 | Local History shows relative times; Move To and Copy To preview on the interface thread |
| Editor | At parity, with two recorded multi-caret differences | NF-013, NF-019 | The two core multi-caret rules (accepted at checkpoint B). The find bar is on the shared components since NF-019 |
| Language features | At parity except the lens position | NF-014 | Lenses at the end of the line |
| Search and problems | At parity | NF-015 | As at checkpoint B |
| Terminal | Ahead of the WebView | NF-016 | As at checkpoint B; a pasted end-of-paste marker is now removed however nested (NF-025) |
| Tasks | At parity, partial in style | NF-016, Phase 3 018 | The Run window's problem and test lists use toolkit labels; the task editor is the egui application's own dialog |
| Debugger | At parity except for editors | NF-017, Phase 3 019 | No editor for conditions or log messages |
| Run configurations | Native only (Phase 3 018 came after the WebView freeze) | After checkpoint B | None |
| Version control | At parity | NF-019 | As listed in [limitations](./limitations.md#version-control) |
| AI | At parity | NF-020 | As listed in [limitations](./limitations.md#extensions-profiles-ai) |
| Markdown preview | Linux only | NF-021 | Windows and macOS refuse (no host); Wayland opens its own window (PV-12) |
| Extensions | At parity | EM-005, NF-022 | Tree views only, as in the WebView; web panels refuse on Windows and macOS (PV-13) |
| Appearance and settings | At parity, with additions | NF-023 | Associations are listed, not edited (NF-R22 has now landed in the core; the editor is not built) |
| Dialogs, trust, recovery | At parity | NF-024 | No hot exit in either workbench |
| Security | Mapped protection by protection | NF-025 | Text shaping in the main process (S-4) and the font file map (S-5) await the owner |

**Inventory.** 244 entries: **214 working, 7 partial, 23 missing** (checkpoint B: 216 entries, 169, 19, 28). Three lines were corrected here: `view.localHistory` (the native command is `view.toggleHistory`), the shell component `App` (UI-004 and UI-005 are done) and `DeclarativeView` (the tree is drawn and other models say they are not available, exactly as `DeclarativeView.tsx` does).

The 7 partial and 23 missing lines fall into two groups:

- **WebView features (parity):** the Run window's two lists (`tasks`, `TasksPanel`) and the task editor (`TaskEditor`). Each works natively; they are partial because they are drawn with toolkit labels or the egui application's own dialog rather than the shared components.
- **Phase 3 features delivered after the WebView freeze (native only, not parity):** the Tests tool window and coverage marks (026, 027: 12 commands, one view, one status item), the Dependencies tool window (028: 4 commands, one view) and the package dialogs (029: 4 missing, 4 partial). The WebView workbench has none of them. The owner decided at checkpoint B that new Phase 3 views are native only; no package in the queue builds these yet (owner decision below).

### Correctness requirements of the specification

| Requirement | State | Evidence or reason |
|---|---|---|
| Shaping with context across borders | Closed (NF-002) | `a_joined_run_longer_than_any_window_keeps_its_letter_forms` |
| Direction controls carried across borders | Closed for the tests; 2 of 2,000 generated unwrapped lines still differ | `explicit_direction_controls_are_carried_across_borders`; the seed run above |
| Line direction from the whole line | Closed (NF-002) | `line_direction_follows_the_first_strong_character_anywhere_in_the_line` |
| Labels shaped by the editor's layout | Closed (NF-011); fuzzed since NF-025 | `labels.rs`, `arbitrary_labels_are_bounded_and_never_panic` |
| Continuous soft wrap across borders | Closed for the tests; 6 of 2,000 generated wrapped lines still differ | `soft_wrap_runs_on_across_borders`, the two new regression tests; the seed run above |
| Stable wrapped-row estimates | Closed (NF-002) | `scrolling_through_a_wrapped_long_line_does_not_jump_when_rows_are_measured` |
| Document-relative accessibility positions | Closed in tests (NF-005); screen readers pending | PV-5 |
| Rectangles for lines off screen | Open: runs off screen have no rectangles until scrolled into view | Limitations; owner decision |
| A long line exposed completely | Open in part: lines off screen in a windowed document expose their first 4,096 bytes | Limitations; owner decision |
| Inlay hints do not shift selection requests | Closed (NF-005, NF-013) | `assistive_technology_gets_document_text_around_inlays_and_tabs` |
| Typing rules at every caret | Two differences recorded at checkpoint B | NF-013 |
| Caret affinity survives undo, redo and external edits | Closed (NF-013) | NF-013 section |
| Real input methods | Pending | PV-6 |
| Terminal colours and attributes | Closed (NF-016) | NF-016 section |
| Side-by-side comparison with staging and editing | Closed (NF-019) | `a_comparison_tab_stages_one_change_of_a_file` |
| Popups may leave the window | Open: popups and pickers stay inside the window | Limitations; owner decision |

### Older egui panels (U22 step 9)

- **Removed or converted since checkpoint B:** the references list and the find bar (NF-019), the AI and agent views and the review and preview dialogs (NF-020, `agent_ui.rs` deleted), the Extensions dialog (EM-005, NF-022), the Development Environment list (NF-023, into Settings), and the prompt banners (NF-024, one shared banner).
- **Still present:** the task editor dialog (`tasks_ui::task_editor`) and the Run window's two lists. No duplicate entry point remains: each of these is the only native way to its feature.

### Pending verification: plan for clearing each row

No row is cleared at this checkpoint; PV-15 was added by NF-025. Every row blocks the default switch (NF-027) and nothing else.

| Rows | What clears them | Who and what is needed | When |
|---|---|---|---|
| PV-2, PV-4 | The checkpoint C measurement set (below) repeated on a physical Linux, Windows and macOS machine with a GPU, with `kit.py` and the renderer overrides | The owner's machines, or Stage A hardware; about half a day a machine | Before NF-027 |
| PV-3, PV-5, PV-6 | The manual screen-reader and input-method protocols (NF-005, NF-006) with Orca, NVDA, Narrator, VoiceOver and real input methods on each system | A tester with each system and assistive technology (an open owner question since the specification) | Before NF-027 |
| PV-1, PV-8 to PV-14 | A real window on Windows and macOS at 100, 150 and 200 %: the per-package scripts in each package's section (shell, Explorer, version control, AI, preview, panels, settings) | A person on each system; a few hours each | Before NF-027 |
| PV-7 | External start-up and key-to-pixels tools for Windows, macOS and Wayland, or an accepted replacement (the application's own figures) | Tool work (NF-027) or an owner decision | NF-027 |
| PV-12, PV-13 (platform part) | A preview and panel host for Windows and macOS (ADR 0084 §6), then the hostile-page test on each | Implementation; a Mac for the WebContent sandbox check | NF-027 or later, by owner decision |
| PV-15 | The long fuzz campaigns on the Windows and macOS extended jobs | CI only (no machine needed) | NF-027 |

### Re-estimate of the remaining effort

- **Done:** NF-001 to NF-025 (25 of 29 packages), plus the native adoption of Phase 3 018 to 025, EM-005, the resource monitor (030) and the unified UI queue.
- **Implementation still owed before the switch:** native Tests and coverage, Dependencies and package dialogs (Phase 3 026 to 029); the Run window lists and task editor on the shared components; popups outside the window; the remaining 8 generated text lines; off-screen accessibility rectangles and whole long lines. Together about four to six packages of the size of NF-019 to NF-023.
- **Verification (NF-027):** bounded by access to physical machines, testers and assistive technology, not by implementation. If the owner provides them, the protocols are a few days of a person's time per system; any defects they find are not estimable now.
- **NF-028 and NF-029:** as specified; NF-028 is mostly documentation and build changes, NF-029 a hardening pass.
- **Against the specification's estimate** (two to three and a half times the WebView migration): the implementation is within it so far; platform verification, which the estimate named as the least certain part, has not started.

### Owner decisions needed

1. **Approve checkpoint C**, with the parity gaps above, so that NF-027 may be prepared.
2. **The 8 remaining generated text lines** (nested, unmatched direction controls in lines over 4,096 bytes): fix before NF-027 (recommended), or accept as a recorded limit.
3. **Native views for Phase 3 026 to 029** (Tests and coverage, Dependencies, package dialogs): which package builds them, and whether they must exist before the default switch. Recommended: one native adoption package now, before NF-027, as was done for 018 to 025.
4. **Remaining unified-UI partials** (Run window lists, task editor): convert before NF-027 (recommended, small) or accept.
5. **Popups inside the window and the two open accessibility limits** (off-screen rectangles, long lines in large documents): fix before NF-027 or accept until real screen-reader results (PV-5) show whether they matter. Recommended: decide after PV-5.
6. **NF-025 residual risks:** accept S-4 (untrusted text shaped in the main process) and S-5 (memory-mapped system fonts), or direct further work.
7. **Who verifies, and on which machines** (unchanged open question): needed to start PV-2 to PV-14.
8. **For information:** GitHub reports 21 Dependabot alerts on the default branch `main` (3 critical, 8 high). They concern `main`, not these branches, and were not examined here.

### Measurements by scope

**Conditions.**

- **Machine:** a virtual machine with 4 vCPU (Xeon 2.1 GHz) and 15.7 GiB, running Linux 6.18. Display: Xvfb at 1920 × 1080, scale 1, no refresh rate. Rendering: llvmpipe (software, Mesa 25.2.8).
- **Native application:** release build of `9bbb3c6` (the checkpoint's code; later commits change documentation only) in `target/perf`, with glow, the mesh presenter and a steady caret.
- **Baseline:** the UI-001 baseline (`9f4bff6`) release build, the same binary as at checkpoint B (same SHA-256), run in the same session right after.
- **WebView workbench:** its frozen release build, the same binary as at checkpoint B (same SHA-256), measured in the same run as the native application.
- **Runs:** three per measurement, medians reported; warm start.
- **Commands:** `xvfb-run -a -s "-screen 0 1920x1080x24" python3 tools/native-frontend/kit.py run --native target/perf/release/axiom --web /home/user/bins/sorite-web --tools <xready, xlatency> --machine virtual --runs 3 --workloads open50,tabs,scroll,large,longline,split,multiselect,idle,terminal,panels,search,notifications`; the baseline with its binary, without `--web` and without `notifications` (it has no such workload).
- **Raw file:** `data/native-frontend-nf026-kit.json`. Advisory: a virtual machine, not hardware (PV-2).

| Measurement | Boundary | UI-001 baseline, same session | Checkpoint B (NF-018), its session | NF-026 native | WebView, same session |
|---|---|---|---|---|---|
| Key to changed pixels, 100 KB Rust (100 keys) | Outside the process (X11) | p50 13.2, p95 17.0 ms | p50 12.0, p95 14.3 ms | p50 12.8, p95 15.2 ms | p50 23.9, p95 29.4 ms |
| First pixels after spawn | Outside the process (X11) | 133 ms (text 155) | 155 ms (text 179) | 145 ms (text 169) | 174 ms (text not detected) |
| Start-up, warm, to first frame / ready | Each app's own mark | 153 to 169 ms | 164 to 184 ms | 156 to 177 ms | 499 to 533 ms to ready |
| Typing frame, 100 KB sample (200 keys) | App's own (`ui_pass` / frame CPU) | 1.39 / 2.88 ms | 1.48 / 3.05 ms | 1.83 / 3.67 ms | Next frame 16 ms (its own mark) |
| Idle memory, whole tree, after 12 s | Process tree (PSS) | 120.1 MiB, 1 process | 126.1 MiB | 130.3 MiB, 1 process | 255.5 MiB, 5 processes |
| `open50` per open | Steps | p50 22.7, p95 31.0 ms; PSS 145 MiB | p50 20.3, p95 23.7 ms | p50 26.9, p95 35.2 ms; PSS 155 MiB | p50 87, p95 139 ms; PSS 395 MiB |
| `tabs` switch | Steps | p50 10.4, p95 13.0 ms | p50 10.5, p95 12.5 ms | p50 12.6, p95 17.2 ms | p50 64, p95 74 ms |
| `scroll` page | Steps | p50 10.2, p95 12.9 ms | p50 10.6, p95 13.0 ms | p50 12.7, p95 16.6 ms | p50 46, p95 73 ms |
| `large` (10 MB) open / typing | Steps | 66.3 ms / p50 10.6, p95 12.4 ms | 73.4 ms / p50 9.7, p95 12.1 ms | 81.8 ms / p50 11.6, p95 14.0 ms | 310 ms / p50 32, p95 35 ms |
| `longline` (1 MiB line) open / typing | Steps | 33.0 ms / p50 17.6, p95 21.2 ms | 39.9 ms / p50 16.2, p95 20.4 ms | 35.1 ms / p50 18.3, p95 24.0 ms | 107 ms / p50 32, p95 33 ms |
| `split`, typing in both panes | Steps | p50 14.1, p95 17.5 ms; PSS 165 MiB | p50 13.8, p95 16.3 ms | p50 14.4, p95 17.8 ms; PSS 174 MiB | p50 71, p95 86 ms; PSS 393 MiB |
| `multiselect`, 10 carets | Steps | p50 11.8, p95 16.4 ms | p50 10.0, p95 13.3 ms | p50 11.6, p95 14.9 ms | p50 25, p95 33 ms |
| `terminal` flood | Steps | 279.2 ms; frame p50 19.5 ms | 218.8 ms | 239.6 ms; frame p50 12.0 ms | 281 ms |
| `idle`, 10 s window | CPU from `/proc` | 0.16 CPU s; 4 frame gaps | 0.2 CPU s | 0.24 CPU s; 7 frame gaps; PSS 133.8 MiB | 0.18 CPU s; PSS 266 MiB |
| `panels`, show a tool window | Steps | p50 9.0, p95 11.7 ms | p50 7.5, p95 8.9 ms | p50 8.2, p95 10.0 ms | Native only |
| `search`, workspace text search | Steps | p50 25.4, p95 28.5 ms | p50 24.8, p95 31.2 ms | p50 28.0, p95 38.9 ms | Native only |
| `notifications` | Steps | None | Burst p50 7.8, typing under load p50 7.8, centre 11.7 ms | Burst p50 8.9, p95 10.0; typing under load p50 8.4, p95 10.7; centre 12.0 ms; PSS peak 137.6 MiB | Native only |

**Reading the figures.** Figures from different sessions are not compared directly; each checkpoint is read against the baseline of its own session.

- **Native and WebView.** The native workbench is still faster than the WebView workbench on every editing step (two to six times), about half the key-to-pixels time, about half the memory in one process instead of five, and a faster terminal flood. The WebView, the same binary as at checkpoint B, measured between 2 % faster and 21 % slower than in checkpoint B's session (for example `open50` 87 against 76 ms, the flood 281 against 232 ms), which shows this machine's spread between sessions.
- **Native against the baseline, unchanged since checkpoint B:** key-to-pixels, start-up, `split`, `multiselect`, `longline` and `panels` are within the run-to-run spread. The terminal flood is faster (NF-R18).
- **Native against the baseline, grown since checkpoint B (regressions to investigate):**
  - `scroll` page: +2.5 ms p50 (+0.3 at checkpoint B);
  - `tabs` switch: +2.2 ms p50 (+0.8 at checkpoint B);
  - `open50`: +4.2 ms p50 (+0.1 at checkpoint B);
  - opening `large`: +15 ms (+11 at checkpoint B);
  - the app's own typing frame: +0.4 ms `ui_pass` and +0.8 ms frame CPU (+0.2 and +0.6 at checkpoint B);
  - idle: +0.08 CPU s and three more frames in 10 s.

  The packages since checkpoint B added per-frame drawing to the editor and shell (version control change marks and annotations, rainbow decorations, contributed toolbar, status and menu items, file icons) and more state to the shell. **These were not profiled at this checkpoint.** They are listed for investigation before NF-027 (owner decisions).
- **Memory.** Idle memory is 10.2 MiB above the baseline in this session (130.3 against 120.1 MiB); at checkpoint B it was 16.5 MiB in its session, before the label atlas change.

Not measured here: cold start (UV-1); memory with language servers running; CPU while a language server indexes; anything on hardware (PV-2, PV-4).

### CI {#nf-026-ci}

Both runs are on 9bbb3c6, the commit with the NF-002 fix. Status when this report was written (2026-12-15):

| Run | Kind | Finished and passed | Still running |
|---|---|---|---|
| [49456127466](https://github.com/rowan-smith/Sorite/actions/runs/49456127466) | push | Plan, Rust on Linux, macOS and Windows, Unsafe boundary check, Licences and advisories, Documentation build, Preview host (Linux), WebView candidate (Linux); CI result: success | Native and WebView dev builds for 4 targets each |
| [49456697321](https://github.com/rowan-smith/Sorite/actions/runs/49456697321) | extended, real tools on other OS, dev builds | Plan, Rust (Linux), Unsafe boundary check, Licences and advisories, Documentation build, Preview host (Linux), .NET SDK 10.0 and 11.0 | Rust on macOS and Windows, real toolchains, real tools on macOS and Windows, WebView candidates on 3 OSes, then dev builds |

No job had failed. The final conclusions and the dev-build artifact names are recorded here when the runs finish; until then this checkpoint does not claim them. The last fully green run with all 8 dev builds is [49449166630](https://github.com/rowan-smith/Sorite/actions/runs/49449166630) on 213a966, which predates the NF-002 fix.

## NF-026 conditions: work before NF-027 {#nf-026-conditions}

The owner approved checkpoint C on 2026-12-15 with seven conditions to meet before NF-027. This section records each one. Commits: `b2dcaa1` to `045fb48` on the native branch, with Phase 3 merges `3a8dc7f`, `80bb119` and `0ff6869`.

| Condition | State | Where |
|---|---|---|
| 1. Text failures, native views for Phase 3 026 to 029, Run window | Done | Below; screenshots in the project files (`p026-tests-*`, `p028-deps-*`, `p030-resources-*`, `p031-profiler-*`) |
| 2. Performance regressions | Causes found; cheap ones fixed; the rest recorded for Phase 4H | [Condition 2](#nf-026-perf) |
| 3. Popups and accessibility deferred to PV-5 | Recorded as not permanent; reassessed before the switch | [Production verification](../testing/production-verification.md) |
| 4. S-4 and S-5 | Assessed: no new process boundary | [Condition 4](#nf-026-s4-s5) |
| 5. Keep both frontends | NF-028, the migration specification, architecture and WebView pages updated | `91cd446` |
| 6. Prepare NF-027 | Verification plan, missing hardware and testers listed | `15bd934`, [production verification](../testing/production-verification.md) |
| 7. Report | This section | |

### Condition 1: text, views and the Run window

**Generated-text failures.** The checkpoint listed eight failing seeds; on the checkpoint's own code ten failed (1969 and 1999 as well). All ten pass now, on this container's fonts and on the CI font set (`b2dcaa1`, `aea29f7`, `57d280a`). The causes were in the bidi border and stand-in logic of `ide-editor-view` (scripts carried across a piece border, empty embeddings, a number after a bracket pair, override neutrals, a piece ending in spaces) and one in Parley (a caret at a wrapped row's end was placed on the neighbouring row; `Laid::caret` now keeps it on its own character's row). Every seed stays as a test: `the_seeds_open_at_checkpoint_c_stay_fixed`, plus seven minimised tests named after their cause. No input class was excluded and no assertion was weakened.

:::warning Wider search finds four more
Running 5000 seeds instead of the checkpoint's 2000 finds four more wrapped-text differences (seeds 2883, 3811, 3846, 4467: one glyph lands at a different x). They are new findings, not regressions, and are still open. Command: `SORITE_TEXT_SEEDS=5000 cargo test --release -p ide-editor-view --test text_correctness any_split`.
:::

**Native views for Phase 3 026 to 031.** All use the core's models only; no logic is duplicated from the WebView.

| Window | Commit | What it shows | Test |
|---|---|---|---|
| Tests (left bar) | `be40c63`, `a906d4d` | Test tree by project, suite status rolled up from children, runs, rerun failed, continuous testing, run with coverage and the per-file coverage summary | `test_explorer_tests.rs` |
| Dependencies (right bar) | `4a76cf7`, `ac4feb7` | Dependency graph per project, resolve, outdated, audit, restore, search, add, update and remove as plans that run only after review and consent | `dependencies_tests.rs` |
| Resources (View menu) | `51e8cc6`, `7c131b7`, `045fb48` | Each platform's own memory measures; *unavailable* rather than zero | `resources_tests.rs` |
| Profiler (bottom panel tab) | `48f2ec1`, `ac4feb7` | Captures, hotspots, flame graph, compare, benchmarks | `profiler_tests.rs` |

Still missing natively: coverage import and compare (they need file pickers) and editor coverage marks. The parity inventory lists them.

**Run window.** The problem and test lists are shared tree rows with keyboard navigation and accessible names, and the task editor uses the shared dialog and fields (`3c4b48a`). The inventory entries `tasks`, `TasksPanel` and `TaskEditor` are now working. The rows in earlier sections that say these use toolkit labels describe checkpoint C as it was.

**Parity inventory.** 245 working, 7 partial, 10 missing, from 214, 7 and 23 at checkpoint C ([inventory](./unified-ui-inventory.md)). Of the open entries, 3 partial and 7 missing are Phase 3 034 (HTTP Requests and Documentation), which arrived after these conditions and have no native windows yet.

### Condition 2: performance {#nf-026-perf}

**How the causes were found.** Callgrind on the release build, the `tabs` workload (209 frames), against the UI-001 baseline built the same way. The app's own frame (`AxiomApp::ui`) cost 3.45 G instructions against 2.29 G for the baseline. The added cost, by function:

| Cause | Instructions over the run | State |
|---|---|---|
| Fold markers: `can_fold` re-read indentation of every visible line, every frame | 252 M | Fixed: remembered until the text or tab width changes |
| Indentation guides: the same reads again | 146 M | Fixed: shares the remembered indentation |
| File icons: every tab and Explorer row classified its path each frame (a symlink system call and pattern matching) | 255 M | Fixed: remembered per path until settings, files, appearance or extensions change |
| Computed decorations (rainbow brackets and indents, Phase 3 EM-006): the core rescans the visible block each frame | 200 M | Recorded for Phase 4H: a cross-frame cache needs a decoration generation from the core (an NF-R to Phase 3); it is inside the ADR 0073 budget |
| Tab strips and Explorer rows drawing more (icons, change marks, contributed items) | about 250 M | Recorded for Phase 4H |
| Editor paint and line lengths (more decoration layers) | about 800 M | Recorded for Phase 4H |

After the fixes (`c518d4e`), the same run costs 2.86 G instructions (−17 %; the baseline is 2.29 G).

**Before and after, same session.** Release builds of `045fb48` without the caches (before), with them (after), and the UI-001 baseline, three runs each, interleaved; medians of the step medians. The same virtual machine as the checkpoint (4 vCPU, Xvfb, llvmpipe). Advisory only.

| Step | Before | After | UI-001 baseline |
|---|---|---|---|
| `tabs` switch, p50 | 10.7 ms | 10.2 ms | 8.5 ms |
| `scroll` page, p50 | 11.3 ms | 11.1 ms | 9.8 ms |
| `open50` per open, p50 | 20.7 ms | 20.2 ms | 18.8 ms |
| `large` (10 MB) open | 90.8 ms | 76.5 ms | 81.4 ms |
| `large` typing, p50 | 12.2 ms | 12.2 ms | 11.7 ms |

Reading them: the instruction count fell by a sixth, but wall-clock steps moved by less than the run-to-run spread, because software rendering dominates each frame on this machine. Opening and typing in a large file are within the spread of the baseline. `tabs`, `scroll` and `open50` remain 1.3 to 1.7 ms above the baseline; their causes are the recorded rows above. The `scroll` runs overlapped a build for part of the time. Not re-measured here: idle CPU and frame gaps, and the typing frame (see the checkpoint's table).

**For Phase 4H.** Reproduce with `valgrind --tool=callgrind target/perf/release/axiom --perf-workload tabs <workspace>` and compare `AxiomApp::ui` inclusive cost against the UI-001 baseline built the same way. No renderer or framework change is proposed.

### Condition 4: S-4 and S-5 {#nf-026-s4-s5}

**Recommendation: keep the text stack in the main process (no new process boundary), and accept both as residual risks with the mitigations below.** The evidence does not show a reachable memory-safety path from untrusted text that a separate process would contain better than the language does.

**What untrusted text reaches.** File contents, file names, language-server and tool messages, and AI output reach the text stack only as Unicode text. Font bytes never come from a workspace: fonts are the system's or the binary's. Each stage gets the following input, and has the following amount of `unsafe` (a count of the keyword in each crate's source, not a review):

| Stage | Crate | Input from untrusted text | `unsafe` |
|---|---|---|---|
| Bidi, line breaking, graphemes | `unicode-bidi` 0.3.18, `icu_segmenter` 2.4, `unicode-segmentation` | The text | 1 (a `repr(transparent)` slice cast); 2 (length-checked loops in the LSTM word breaker); 0 |
| Shaping | `harfrust` 0.15, `parley` 0.14 | The text, font chosen by script | Forbidden; 0 |
| Font tables | `skrifa` 0.49, `read-fonts` 0.46 | Glyph ids from shaping | Forbidden |
| Editor glyph rasteriser | `swash` 0.2.11 (scale and render only) | Glyph ids and size | 54, all in its font-table parser: bounds-checked readers, with unchecked reads at offsets taken from the font's own tables. Its `text` module (the other unchecked conversions) is not called. |
| Toolkit glyphs (labels, menus) | `epaint` 0.38 (`skrifa`, `harfrust`, `vello_cpu`) | The text | 0, 0, 0; `fearless_simd` (112) takes geometry, not text |
| Font enumeration and loading | `fontique` 0.13, `memmap2` | None: system font files | 66, 79 (S-5) |

So text drives only safe Rust. The `unsafe` in the stack reads font files, and those come from the system. A glyph id outside a font's range is handled by the checked readers. What text can do is cost time and memory. Those costs are bounded: the editor lays out a line longer than 4 KiB in pieces of about 2 KiB (a joined run keeps up to 16 KiB and a cluster up to 64 KiB together), labels are cut to a bound, and the generated-text, label and drop fuzz tests run in CI (extended: 120 s each).

**What a process boundary would cost.** Shaping is on the typing path: every changed line is shaped before the frame. A separate shaping process would put a round trip, plus copies of glyph runs and atlas images, into each keystroke. It would also add a process to the tree's memory, against the 150 MiB objective. A WebView's text is shaped in its sandboxed web process only because the web engine is built that way. The checkpoint C measurements show that the native workbench's lower memory and latency come largely from not doing that.

**Residual risk.** A logic bug in `swash`'s parser, triggered by a system font with an unusual table and a glyph id that text selects, stays possible. It is not reachable with a workspace's font, because there is none. Severity: low to medium. A memory-safety bug would need a crafted system font, and installing one already requires the user's rights.

**S-5, memory-mapped fonts.** `fontique` maps the font files it loads. Truncating a mapped file in place would raise SIGBUS in the workbench. The files are in system directories (writable only by an administrator) or the user's own font directories (writable only by processes with the user's rights, which can already end the workbench). Package managers replace fonts by writing a new file and renaming it, so the old mapping keeps its file. Severity: low. Recommendation: accept, as for most native applications.

**Follow-ups, no new work needed now.** Keep the generated-text and label fuzz tests in the extended tier. Re-run this count whenever `swash`, `fontique` or `parley` is upgraded (the dependency review in NF-025's register). Revisit the process boundary only if a reachable memory-safety defect in the text stack is found.

### CI

| Run | Commit | Result |
|---|---|---|
| [49480119389](https://github.com/rowan-smith/Sorite/actions/runs/49480119389) | `2dd651a`, extended | Failed: the new minimised text tests on all three systems (fonts; fixed in `57d280a`), a settings test and a frame limit under load on Linux |
| [49486575155](https://github.com/rowan-smith/Sorite/actions/runs/49486575155) | `57d280a`, extended | Failed: workbench view tests, rustfmt (`7b8eeaf`), session-host lock and schema (Phase 3 `fbb615a`), Windows resources test (`7c131b7`); real toolchains: runner shutdown |
| [49494208215](https://github.com/rowan-smith/Sorite/actions/runs/49494208215) | `7c131b7`, extended | Failed: the parity inventory lacked Phase 3's profiler commands (`c518d4e`), Windows resources total with no supervised process (`045fb48`); real toolchains: runner shutdown |

| [49502042395](https://github.com/rowan-smith/Sorite/actions/runs/49502042395) | `912b069`, extended | Failed: a core race in unloading a language server (Phase 3 `e371b05`, merged), Windows resources total, real-toolchain acceptance labels (`23e6da1`) |
| [49502036318](https://github.com/rowan-smith/Sorite/actions/runs/49502036318) | `912b069`, push | Passed, with all 8 dev builds (native and WebView, 4 targets each) |
| [49511740234](https://github.com/rowan-smith/Sorite/actions/runs/49511740234) | `23e6da1`, extended | Failed: a run-output bound on macOS and a comparison on Windows, both timing in the tests (`7b04767`); Phase 3's .NET path test on Windows (`c53f180`, merged); real toolchains: runner shutdown |
| [49524469450](https://github.com/rowan-smith/Sorite/actions/runs/49524469450) | `7b04767`, extended | Cancelled by the next run; it had shown a Unix-only import on Windows and a resources total read while a test's child exited (`40680f4`) |
| [49531870409](https://github.com/rowan-smith/Sorite/actions/runs/49531870409) | `40680f4`, extended | Failed: Phase 3's writer list (fixed on its branch, merged), AI window rebuild count on macOS (`a62f802`); real toolchains: runner shutdown |
| [49538548646](https://github.com/rowan-smith/Sorite/actions/runs/49538548646) | `a62f802`, extended | Linux, Windows, WebView candidates, documentation, licences and the unsafe check passed. macOS: one Phase 3 035 test (settings export shortcut text), reported to Phase 3. Real toolchains: runner shutdown; failed jobs re-run |
| [49538548646](https://github.com/rowan-smith/Sorite/actions/runs/49538548646), attempt 2 | `a62f802`, macOS and real toolchains re-run | macOS: the same Phase 3 test (fixed on its branch, merged) and a version-control frame of 630 ms against a 500 ms bound on the loaded runner (`ef3eb74`: 1 s, still under the provider's 1.5 s delay). Real toolchains: runner shutdown during setup |
| [49558136094](https://github.com/rowan-smith/Sorite/actions/runs/49558136094) | `ef3eb74`, extended | **Every test job passed** on Linux, macOS and Windows, with the WebView candidates, documentation, licences, the unsafe check, preview host and .NET SDK jobs. Real toolchains: runner shutdown again (the fifth today, every time before its tests), so the real-toolchain slices have no CI result on this branch today |
| [49554946517](https://github.com/rowan-smith/Sorite/actions/runs/49554946517) | `ef3eb74`, push | Tests passed; 6 of 8 dev builds (two macOS builds cancelled by the runner) |

The real-toolchain acceptance tests (Rust, Python, the mixed workspace) were run locally on `514cd4e` and passed; C# passed its new steps and stopped at the debugger, which is not installed in that container (CI installs it). After merging Phase 3 034 and 035 the inventory reads 245 working, 7 partial, 52 missing: the 45 new entries are Phase 3 commands, views and status items that arrived after these conditions and are not yet wired natively.


## NF-027: production verification {#nf-027}

**Status: in progress.** The default is not switched; the WebView application stays the production default.

### Owner approval

On 2026-12-15 the owner wrote: "Accept the checkpoint C close-out and approve commencement of NF-027 [...] This approval authorises verification, not switching the production default. WebView remains the default until the mandatory verification requirements are satisfied and I provide separate, explicit approval. Both frontends remain permanently maintained, buildable and tested. [...] Do not merge, publish, tag or remove either frontend." The conditions are listed in the package file's amendment of the same date.

### Decisions recorded

- **S-4 and S-5 are accepted residual risks** (owner, 2026-12-15), with the mitigations of [checkpoint C](#nf-026-s4-s5): text drives only safe Rust, fonts never come from a workspace, the line and label bounds, the generated-text, label and drop fuzz tests in the extended tier, and a fresh `unsafe` count whenever `swash`, `fontique` or `parley` is upgraded. No new process boundary without new evidence.
- **Real-toolchain runner shutdowns are infrastructure failures.** The single `Real toolchains` job of runs 49469412663, 49486575155, 49494208215, 49511740234, 49531870409, 49538548646 (both attempts) and 49558136094 ended with the runner shutting down, every time before or during setup. None of those runs counts as a pass of any real-toolchain slice. Locally, the Rust, Python and mixed-workspace acceptance tests passed on `514cd4e`; C# stopped at the debugger, which was not installed here.

### Checkpoint review (2026-12-16)

The owner accepted the engineering work and the automated evidence. **The default switch is not approved, and NF-027 stays open** until the mandatory verification is done. Before the next checkpoint:

- Gutter marks for Run and Debug at Cursor, from the test registry, the editor decorations and the existing command handlers.
- Windows and macOS hosts for the preview and extension panels under [ADR 0084](../adr/0084-preview-host-arrangement-per-platform.md). Third-party content stays isolated in its own process; a separate window is acceptable. The arrangement is chosen on measured memory reclamation, start-up cost and containment, and recorded in the ADR.
- The label layout cache stays bounded even when no frame is started, with a regression test (done, below).
- **PV-7 decision:** the application's own start-up and input timing is accepted for initial verification on platforms without an external tool. Internal timing is always labelled apart from external key-to-pixels latency, with its boundary, what was unavailable and the platform conditions. External cross-platform tooling stays a Phase 4H follow-up. This waives neither physical hardware nor the workload matrix: where the kit cannot drive a workload outside X11, the kit gives a reproducible manual procedure.
- Hardware, accessibility, input-method and scaling checks stay mandatory. Popups, off-screen accessibility rectangles and long-line reading are reassessed after real screen-reader evidence. No pending row is cleared by a virtual machine or CI.
- NF-028 preparation is authorised: reconcile the original freeze and removal wording with permanent retention of both frontends, keep the shared workspace contract, and remove duplicated business logic. Dependent acceptance packages stay open.
- Phase 3 integration continues; Phase 4H follow-ups stay advisory. No default switch, merge to main, publication, tag, frontend removal or declaration that verification is complete.

### Checkpoint approval (2026-12-16, second review)

The owner accepted the engineering work, the automated validation and the amended [ADR 0084](../adr/0084-preview-host-arrangement-per-platform.md#owner-decision-2026-12-16). Recorded decisions:

- The isolated, on-demand preview host is accepted on all three systems, with separate windows where required.
- Refusing extension panels on Windows and macOS is a deliberate security limitation. They stay disabled until reviewed containment passes the hostile-content tests; that work is scheduled with P4-036 (amended). **PV-13 stays open.** The dead proxy is not a general-purpose security boundary.
- Preview start-up is a Phase 4H follow-up (P4H-004, amended); no permanently warm preview processes.
- NF-028 implementation may proceed while NF-027 waits for physical verification: the WebView's rainbow brackets move to the core decoration contract; indentation, folding and sticky-scroll get shared test vectors generated from the Rust implementation; local presentation calculations stay where latency needs them, with no synchronous core round trips in typing or rendering; the duplicated-logic audit is completed; both frontends, their CI, development artifacts and the shared workspace contract stay.
- NF-029: prepare the final hardening and requirements-to-evidence audit and do the independent parts.
- Physical hardware, accessibility, input-method and real-window verification remain outstanding. NF-027 and the packages that depend on it are not closed. The WebView stays the production default; no switch, merge to main, publication, tag or frontend removal.

**Label cache without frames.** The layout cache now has a hard bound, four times its per-frame bound, that holds even when nobody starts a frame. Past it, layouts this frame has not used are dropped, and if one frame alone passes it the cache starts again. `the_label_cache_is_bounded_without_frames` lays out three times the bound on a single frame and asserts the count after each label. Run with no frames at all, the 2-minute label campaign stayed at about 105 MB (it reached about 6 GB before).

**Run and Debug at Cursor in the gutter.** Each test or suite that the core's test registry knows in a document (`Ide::test_marks`) gets a run mark in its own gutter column after the fold markers. The column is reserved only while the document declares tests. The marks show their state by shape: `▶` not run, stale or skipped, `✓` passed, `✗` failed or errored, `●` running. On a line with several tests, the worst state shows. The marks are read again only when the core reports a tests change or the document changes. A click opens a menu with Run Test and Debug Test, which moves the caret to the test's line and runs `test.runAtCursor` or `test.debugAtCursor` through the core's handlers, so there is no second way to start a test. The inventory now has no partial lines: 310 working. Test: `the_gutter_marks_tests_and_runs_one_from_its_menu`. Checked in the real application on Linux: the menu, and `✓` after a run in a trusted folder (`nf027-gutter-run-menu-dark.png`, `nf027-gutter-test-passed-dark.png`).

**PV-7 in the kit.** Every timed result now says `"timing": "internal"` or `"external"`, and `kit.py check` rejects a timed result without it (result format 2). On Windows, macOS and Wayland, or with `--portable` on X11, the kit runs the native app's workload matrix itself through `--perf-workload`. The app reports its own step timings. Memory comes from psutil when it is installed, named as USS or RSS, and is otherwise recorded as unavailable. `windows` runs as two instances, `language` runs with a copy of `ide-fake-lsp`, and `ai` waits for a person to press Send. The external measurement is recorded as unavailable, with its reason. The [owner-run kit](../testing/owner-run-kit.md) describes the procedure. Checked locally with `--portable` on Linux: `open50`, `tabs`, `scroll`, `windows` and `language` completed, `ai` waited for Send as designed, and `check` passed.

**Finding: the `language` workload had not been measuring the fake server.** The frozen WebView driver decides whether a build accepts a `[toolchains]` table by searching the binary for the string `managedToolchains`. Current builds no longer contain that string, so the driver left out the override. Both apps then started rustup's real rust-analyzer, and the workload timed out waiting for the fake server's diagnostic. The kit now treats both apps as builds that accept the table, without changing the frozen script, and the workload passes through both the X11 driver and the portable path. Any `language` figures recorded after that string disappeared are not valid.

**Windows and macOS hosts (ADR 0084 amendment).** `e599386` splits the preview host into a shared part (`host.rs`: channel, page, scheme, navigation and IPC rules) and per-system parts: `linux.rs` (GTK, embedding, unchanged behaviour) and `desktop.rs` (Tao and the pinned Wry: WebView2 on Windows, WKWebView on macOS, the host's own window, which takes the keyboard only when the preview is focused). The real-host tests, the reclamation workload and the development builds (`axiom-preview-host` beside `axiom`) now run on all three systems. Findings on CI runners, each fixed or decided:

- Windows: a navigation the host refused (`location.href`) was still requested from the network by WebView2 before the refusal (`0d27dbb`). Every request that leaves the browser now goes to a proxy that is never there, and the test's listener hears nothing.
- Windows and macOS: a panel page's WebRTC STUN request reached a loopback UDP listener (`87c60ef`, `bdbb945`). Neither the content policy nor any engine switch stops it, so extension panels are **refused** there with that reason (tested); Linux panels pass the same hostile page. The preview runs no page script and is unaffected.
- Windows: the host was a console program, so a console host process ran beside each preview; it is now a GUI-subsystem program and the next run's tree has none (`1248681`).
- macOS: WebKit's WebContent processes are launchd's XPC services and ended between 57 ms and 13.7 s after the host in different runs; the test allows 30 s there.
- macOS: the first reclamation run read no memory (psutil needs root for USS of another process) and reported zeros as a pass. The script now reads RSS on macOS and reports `ok: false` for an unreadable mark.
- The panel test's rate-limit bound (BURST + 10) assumed a fast runner; it now allows the bucket's refill over the time the flood took to arrive.

Measurements (CI runners, not hardware), from the [ADR 0084 amendment](../adr/0084-preview-host-arrangement-per-platform.md#amendment-2026-12-16-windows-and-macos): Windows returns the preview's memory to within 0.7 to 1.6 MiB of the start 30 s after closing (USS, cycles 1, 20 and 100, two runs) and opens a preview in a median of about 1.1 s. macOS returns it to within 0.3 to 1.8 MiB of the start (RSS, run 49709857600) and opens in a median of 1.3 to 1.5 s. PV-12 and PV-13 are updated, not cleared.

**Pull and merge requests (Phase 3 037).** `b496fc5` adds a *Pull Requests* (GitHub) or *Merge Requests* (GitLab) section to the Version Control window over the core's hosting API: find the hosted repository, sign in and out with a token kept by the credential store, filter, a paged list, details with labels and body, checks, changed files with their patches and a *Comment on Line N* menu, comments, and *Compare Locally*. A comment is written in a dialog, then shown as the exact request (method, address and body) in a confirmation with Cancel focused, and sent once. Nothing is read until the section is opened. The five `vcs.*` hosting commands and the `changerequests` view are working in the inventory (316 working, 0 partial, 0 missing). Test: `merge_requests_are_read_when_asked_and_a_comment_is_sent_once_as_shown` against a loopback server with the GitLab fixtures.

### CI: real toolchains in legs

`6f55ab6` splits the job into a matrix of eleven legs, `Real toolchains (<leg>)`, with `fail-fast: false`, so one shutdown costs one leg and a re-run of failed jobs repeats only that leg: `fuzz`, `core`, `python`, `java`, `javascript`, `cpp`, `tests-coverage`, `dependencies-packages`, `profiling`, `debug-acceptance`, `webview-acceptance`. Each leg installs only the tools its tests use and keeps its own build cache (`real-<leg>`). Every test step of the old job runs in exactly one leg, with the same `*_REQUIRED` switches, so no assertion or security check is dropped. Each leg frees unused runner images and prints the disk space at the start and the end, to tell a full disk from a lost runner. The required-job list (`tools/ci/selection.py`) names all eleven; [ci-strategy.md](../testing/ci-strategy.md) describes the legs.

### Text: the four remaining generated seeds

The 5000-seed run at checkpoint C left four wrapped seeds differing from the unbroken line: 2883, 3811, 3846 and 4467. Minimising 3846 showed the cause. An embedding opened near the end of a piece and never closed (U+202B followed only by a space) is still a level run of its own in the whole line, and that run ends the run before it (UAX #9, X10: the end of a run takes the higher of the two levels). The suffix after the piece wrote the U+202B but nothing for the space after it, so in the piece the embedding held no character, vanished (X9), and the neutral characters before it resolved left-to-right instead of right-to-left. The suffix now writes a neutral stand-in for the first character after an opening embedding or override that has no stand-in of its own. All four seeds pass at their own cut points; they join `the_seeds_open_at_checkpoint_c_stay_fixed`, and the minimised line of 3846 is `an_embedding_with_only_neutral_text_after_it_still_ends_the_run_before_it`.

### Native integration of Phase 3 034 to 036

Condition 4 asked for the Phase 3 features to be wired into the native workbench through the shared registries and core APIs. Every inventory line is now working or partial: 306 working, 2 partial, 0 missing.

| Commit | What |
|---|---|
| `feca6e8` | HTTP Requests and Documentation windows (034) |
| `a11ce5f` | Run-configuration secrets through the credential store (036) |
| `5f24921` | Welcome page: recent projects, New Project (file and tool templates), Clone (035) |
| `3fd200f` | Core AI workflows open the native preview before anything is sent (036) |
| `e6706d0`, `c572251` | Tab, Explorer, editor and recent-project context menus from the core registry; status-bar items and pickers (line endings, language, indentation, trust, language status, activity) |
| `8a1ae91` | Coverage: import, compare and clear, and editor gutter marks |

The two partial lines were `test.runAtCursor` and `test.debugAtCursor`: they ran from the palette and menus, but the editor gutter had no run marks. The gutter marks were added after the checkpoint review (above), and both lines are working. Tests: `welcome_tests.rs`, `menus_tests.rs`, `a_core_ai_workflow_previews_before_sending`, the status model tests and the scene snapshots. Screenshots: `nf027-tab-menu-dark.png`, `nf027-explorer-menu-dark.png` and `nf027-line-endings-picker-dark.png`.

### Owner-run kit

The [owner-run kit](../testing/owner-run-kit.md) lists every check that needs a physical machine, a screen reader or an input method, as 28 checks in four sessions (M4 and W11 added for Phase 3 038: start-up with a slow session, and the splash and first launch in a real window) (M measurements, S screen readers, I input methods, W real windows). `tools/native-frontend/owner_results.py` writes the result file, and its summary becomes one section here per machine and tester. A file from a virtual machine or a CI runner clears no row. No owner-run result has been received yet.

### CI during NF-027

- Extended run 49624011019 (`3fd200f`): the fuzz leg's runner received a shutdown signal after the editor-view fuzzing had passed. This was first recorded as an infrastructure failure. The same leg stopped at the same step twice in run 49646103343, which showed the cause (see the corrected entry below). Rust (Linux) failed with "No space left on device" on the runner. `95fafe1` frees unused runner images and reports the free space before the build.
- The same run's Windows Rust job failed two version-control tests (211 passed, 2 failed). When the failure dump was taken, the change row's context menu was not open and a status read was running. A status read that the file watcher starts while the menu opens can drop the menu there. The tests could not reproduce this on Linux, even with forced reads at the click. The two tests now open the menu again after the read settles, at most five times. Every menu item is still asserted. Whether a background read closes a menu that a person has open is a real-window check on Windows (W4).
- Extended run 49635291136 (`c6eaf1e`): the two version-control tests passed on Windows, macOS and Linux. The Rust job failed on all three systems in one core test, `tools_are_found_only_through_the_toolchain_service`, because `reveal_in_os` searched `PATH`. Phase 3 had already fixed it in `7e0ae70`, merged here as `401d529`. The `java` and `dependencies-packages` legs failed on HTTP 429 from Maven Central, which is an external service limit and not a pass. Every other leg passed, including `debug-acceptance`.
- Extended run 49646103343 (`97a5723`, development builds requested): every job passed except the fuzz leg, which stopped twice about two minutes into `arbitrary_labels_are_bounded_and_never_panic`. **This was not an infrastructure failure.** Locally the test grew to about 6 GB, because it never started a frame, and the label layout cache is trimmed only at the start of a frame. The application starts a frame every time it draws, so its cache stays bounded. The test now starts a frame each round, as the application does, and asserts that the cache stays within its bound. The 2-minute campaign stays at about 70 MB. The earlier runner shutdowns in this leg were probably the same cause. No development builds were made, because they are built only after a passing CI result.
- Extended run 49666570178 (`61c4431`): all eleven real-toolchain legs passed, including `fuzz` (the bounded label campaign), `java` and `dependencies-packages`. The Rust job failed on all three systems in one core test, `consumers_share_the_ignore_service_with_their_own_policies`, which still expected files ignored by version control to be shared with AI. Phase 3 fixed it in `473c2c4`, merged here as `2dc3613`, and the test passes locally. The macOS WebView job was cancelled without running a step and left no log (runner lost: infrastructure, not a pass).
- **Extended run 49674944051 (`2dc3613`, development builds): every test job passed** on Linux, Windows and macOS: Rust, the WebView candidates, the preview host, documentation, licences, the unsafe-boundary check, both .NET opt-in jobs, and all eleven real-toolchain legs. The CI result passed, so the development builds of both frontends for all five targets were made from this commit. These are the builds for the [owner-run kit](../testing/owner-run-kit.md).
- After the checkpoint review: extended run 49701330656 (`3a36c12`) failed three tests. The settings page's read count rose once after discovery when a core version moved (the test now checks reads against the versions, `b37fa06`); the WebView view list lacked the new `changerequests` view and a Windows hosting test timed out (both Phase 3's, fixed on their branch and merged, `0982f2a`). Its Windows preview-host job gave the first Windows reclamation figures; the macOS job found the WebRTC escape. Push run 49706027646 (`bdbb945`): preview host green on three systems, with the Windows and first macOS reclamation reports.
- **Extended run 49709857600 (`e6f9319`, development builds requested):** every job passed on Linux, Windows and macOS, including the preview host with real-host tests and reclamation on all three, except `Real toolchains (dependencies-packages)`: Phase 3's Maven tests (`maven_resolves_what_the_poms_declare`, `gradle_resolves_what_its_lockfiles_pin`, `maven_edits_the_pom_and_reports_updates`) got "the tool wrote no graph (exit code 1): no message". The leg passed when re-run, with no change, so the CI result passed: an external Maven failure, as in earlier runs. Development builds of both frontends for all five targets were then made from `e6f9319`; the native builds now include `axiom-preview-host` (BUILD-INFO `preview_host: included`, smoke test passed). These replace the builds from 49674944051 for the [owner-run kit](../testing/owner-run-kit.md).
- C# debugger acceptance (condition 3): `csharp_through_the_desktop_app` passed with netcoredbg 3.1.3 in the `debug-acceptance` leg of runs 49624011019 and 49635291136 (Linux runner). Windows and macOS are covered only by the owner-run kit.

### NF-028 preparation (2026-12-16) {#nf-028-prep}

Authorised by item 4 of the checkpoint review while NF-027 stays open. NF-028 is **not** closed and its task file stays.

**Wording reconciled.** The freeze and removal language written before checkpoint C now agrees with permanent retention of both frontends:

| Where | Before | Now |
|---|---|---|
| NF-028 task file | "frozen fallback for a stated period or removed"; "if kept / if removed"; "remove only the transport that no longer has a user"; "delete this file in the same commit" | Objective, context and requirements state two maintained frontends over one core; the old options are kept struck through; the file is deleted only when the package is accepted, after NF-027 |
| [Migration specification](./native-frontend-migration.md) | Principle 4 "after the 013E freeze it receives fixes, not new views"; ownership row "fixes only afterwards"; NF-028 titled "after the switch"; ADR row "0027 and 0028 in force while it is the default" | The 013E freeze is explained as "new views are built natively", not freezing towards removal; maintenance includes core-contract adoption; new amendment [2026-12-16](./native-frontend-migration.md#amendment-2026-12-16-freeze-and-removal-language-reconciled) |
| NF queue README, NF-027 task | "buildable until NF-028 decides its fate" | Maintained, buildable, tested and available for good |
| [ADR 0044](../adr/0044-native-workbench-and-editor.md) | "when the WebView bridge is retired"; fate "a separate owner decision"; bridge "removed from the main path" | Amendment 2026-12-15 (both kept); the bridge stays in the WebView workbench |
| [ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md) | Status line only | Amendment note pointing to ADR 0044's |
| README, [architecture overview](../architecture.md), [desktop-web.md](../architecture/desktop-web.md), getting started (building, running, prerequisites) | `apps/desktop` called "the egui fallback" | Called the native workbench; the WebView is the stated default until the owner approves the switch |

**Duplicated logic: audit.** The stated purpose (header comments) of every TypeScript module of `apps/desktop-web/src` over about 100 lines was reviewed, and the candidates were read, for logic that the core or a shared crate could hold. This is a first pass, not a line-by-line audit; NF-028 completes it. Findings:

| Logic | WebView | Native | Decision |
|---|---|---|---|
| Rainbow bracket nesting colours | `editor/guides.ts` computes them | Core decoration contract, `sorite.rainbow-brackets` (ADR 0073) | **Duplicate.** The documented transitional exception of ADR 0073. NF-028 removes it and draws the core's decorations through `editor/decorations.ts`, agreed with the Phase 3 owner (it changes `apps/desktop-web`) |
| Indentation guides, indentation folding, sticky-scroll scopes from indentation | `editor/guides.ts`, `folding.ts`, `sticky.ts` | `ide-editor-view` `structure.rs` and `view.rs` (a port of the same rules) | **Duplicate rules**, presentation-level, computed per frame on the view's own text; a core round trip would put the core in the typing and scrolling path (ADR 0044, section 7). Proposed for NF-028: one table of cases generated from the Rust implementation that both test suites read, as `typing-vectors.json` already does for typing |
| Typing conveniences (auto-close, auto-indent) | `editor/conveniences.ts` applies the rules locally | Core `ide_text::EditOptions` directly | **Kept by design** for latency. The core owns the rules; `tests/typing-vectors.json`, generated by the Rust test `typing_vectors`, fails the WebView tests if the two differ |
| Workbench models: docking, tabs, keys, problems, version control, diff and merge shaping, operations, toolchains | `workbench/*Model.ts`, `dock.ts` | `ide-workbench` (ported with their test cases) | **Not business logic**: each shapes core state for its own toolkit; the core decides (risk, diffs, ranking). Left in each frontend |
| Quick open and completion ranking | Calls the core | Calls the core | One implementation (`ide_core::search::fuzzy_score`) |

No business decision (trust, permissions, risk, diffing, ranking, persistence, language results) was found implemented in a frontend. The two duplicates above are NF-028 work items; nothing was changed in `apps/desktop-web` in this preparation.

### NF-028 implementation while NF-027 waits (2026-12-16) {#nf-028-work}

Authorised at the second checkpoint review. NF-028 stays open; its task file stays until NF-027 is accepted.

**Rainbow Brackets from the core (`19ada47`).** The WebView's TypeScript nesting algorithm is gone. `document_decorations` carries the core's computed text colours (`foreground`: UTF-16 range and a `#rrggbbaa` colour the host resolves from the theme role, or the error colour for an unmatched bracket); the page draws them over syntax colours and drops anything that is not a host-formatted colour. They arrive with the visible lines' syntax spans, so nothing waits in typing or scrolling. ADR 0073's transitional exception is closed. Rainbow Indents' guides are not drawn by the WebView (limitations page). Tests: `rainbow_brackets_arrive_as_the_cores_text_colours` (host) and the page's colour tests; WebView Rust suite and 1431 page tests pass locally.

**Shared structure vectors (`1b7313c`).** `crates/ide-workbench/tests/structure_vectors.rs` runs 12 texts through the canonical Rust rules and writes `tests/data/structure-vectors.json` (indentation, indentation fold ends, guide columns, sticky headers per line). The WebView's `tests/structure.test.ts` runs the same cases through `guides.ts`, `folding.ts` and `sticky.ts`: all 49 cases agree. The WebView keeps its local copy for latency. CI selection runs the WebView job when the vectors change. Limit: the native guide for a blank line looks at most 64 lines away, the WebView's within the visible window; the vectors are shorter than that.

**Duplicated-logic audit, completed.** Every module of `apps/desktop-web/src` (88 files, generated contract excluded) was classified by its stated purpose, and each candidate was compared with the native code:

| Finding | Decision |
|---|---|
| Rainbow Brackets computed in TypeScript | **Removed** (above) |
| Indentation, folding, sticky-scroll rules in both editors | **Kept for latency, tied by shared vectors** (above) |
| Typing conveniences (`conveniences.ts`) | Kept for latency, tied by `typing-vectors.json` from the core (since Phase 2.5) |
| Plain comparisons (Compare with Saved, local history): the WebView diffs with `@codemirror/merge`; the native dialog shows both texts side by side without a diff | Not a duplicate, a **gap**: neither uses the core's line diff (`ide_vcs::diff`, already used for version-control comparisons). Compare with Saved **closed** (dacbd78 native, then the WebView): both open the core's comparison (`vcs_compare` Disk ↔ Buffer, which Phase 3 NF-R27 4f3e0af made work outside a repository), falling back to the two texts only when the core can't compare the file. Local history copies **closed** too: both open the core's comparison against the editor (`DiffSide::LocalCopy`, Phase 3 d938d5d), with the same fallback |
| Command palette filter (every word, in any order) | Same rule in `commandModel.ts` and `ide_workbench::model::commands`, tested on both sides; presentation of the core's registry. Kept |
| Merge pane's "why not resolved yet", conflict navigation | Same presentation rules in `mergeModel.ts` and `model/merge.rs`; the core computes the unresolved lines and refuses to mark a file resolved. Kept |
| Docking, tabs, keys, problems, version control, toolchains, tree, debug, AI, tasks, terminal-key models | Each shapes core state for its toolkit; decisions stay in the core. Kept |
| Bridge, sync, replica, metering, perf and compatibility modules | WebView-only transport and measurement; no native counterpart |

No business decision (trust, permissions, risk, diffing of version-control changes, ranking, persistence, language results) is implemented in either frontend.

**CI.** Extended run 49744105375 on 8839f8d (with development builds): 23 jobs passed, including the WebView candidate on three systems, the preview hosts and the real-toolchain legs. Four failed:

- Rust (macOS): the Languages settings page test's pointer click after scrolling missed the button. It now presses the button through its accessibility action (700e6ba).
- Rust (Windows): core test `targets::a_lost_reply_is_reported_and_not_replayed` timed out. This is a core test, reported to the Phase 3 owner.
- .NET SDK 11.0 opt-in: `ilspycmd_decompiles_an_inspected_assembly` hit the 30 s tool limit under load. This is the known core issue backlog P2-9.
- CI result: the summary of the three failures above.

Extended run 49749536861 on 700e6ba checks the fixes.

### Phase 3 038 in the native workbench: version, splash, first launch {#nf-038}

Built natively on the core's `ide_core::startup` (ADR 0097, proposed); the WebView workbench is unchanged.

- **`--version`** prints `Sorite <version · channel · commit>` and exits before a window, a session or any write to the settings folder (`tests/cli.rs`).
- **Splash.** The window reports the stages it runs (Session, Project, Tabs, FirstFrame, Interactive) to the core's tracker. The splash appears only when startup has run past the core's 250 ms and something is still running after the first frame (the last session's tabs). A splash for a single frame would only flash, so it is skipped. Tabs on a slow drive keep the workbench from input for at most 3 s, then go on loading behind it. `--splash` and `--no-splash` win over `startup.splash`. Tests: `startup_tests.rs`.
- **`--perf-startup`** adds `first_visible_frame_ms`, `usable_ms`, `splash_shown` and the stage times.
- **First launch** is a dialog shown once the workbench takes input, until Done or Skip writes the record. Escape leaves it for the next start. It offers the theme, what opens on startup and the splash as the settings dialog's own fields, and names a settings folder copied from `axiom`. It looks for installed toolchains only when asked. Unattended runs never show it. Screenshot: `/mnt/project-files/unified-ui/038-first-launch-dark.png`.

**Owner decision (2026-12-16).** The native 038 work is accepted, subject to green extended CI. The conditional splash and the 250 ms threshold are accepted, with no artificial startup delays. The first-launch experience is accepted. The `axiom` executable keeps its name during NF-027; the branding cleanup is backlog P2-6, before the first public release.

Still required:

- Exercise the splash in a real window with a controlled slow-start fixture, including high DPI and both themes.
- Verify first launch for a fresh installation, a migrated configuration, interrupted setup, Skip, restart persistence and unattended runs.
- Keep startup figures with their exact conditions, cold apart from warm, and VM evidence apart from physical hardware.

**Slow-start fixture.** `tools/native-frontend/slow_start.py` makes a last session that reopens many large source files (`startup.mode = "restoreSession"`). Reading them keeps the `Tabs` stage running after the first frame. It adds no delay to the product. `run` captures a real window and `perf` prints `--perf-startup` lines, with `--cold` dropping the file cache first.

In real windows on Xvfb (48 files of 12 MiB), the splash showed with the real stage ("Reopening editor tabs…") and went when the tabs were read:

- dark theme at scale 1 and at scale 2 (`WINIT_X11_SCALE_FACTOR=2`, a 2560×1600 screen);
- light theme at scale 1.

The fixture found two problems, both fixed:

- **Tabs were dropped as busy.** A long session asked the core to read more files than its bounded queue takes (64 jobs, 512 MiB). The rest were refused as "busy" and those tabs were lost. Waiting tabs now open as reads finish. Test: `a_long_session_reopens_every_tab`.
- **The splash faded in over the workbench.** It is now opaque from its first frame.

A third finding, that reopened tabs took the order their reads finished in, was fixed in NF-029. Once the session's tabs are open, they are put back in the session's order within the places they hold (`Group::arrange` in `crates/ide-workbench/src/model/tabs.rs`). The tab that was active becomes active again, unless the user has moved to a tab of their own meanwhile. `a_long_session_reopens_every_tab` checks the order and the active tab over 81 files; it failed without the change. `arrange_restores_an_order_within_the_places_tabs_hold` covers pinned and unlisted tabs.

Screenshots in `/mnt/project-files/unified-ui/`: `038-splash-dark-1x.png`, `038-splash-dark-2x.png`, `038-splash-light-1x.png`.

**First launch in the real application** (Xvfb, debug build), besides the tests in `startup_tests.rs`:

| Case | Result |
| --- | --- |
| Fresh installation with an older `axiom` folder | Settings copied to `sorite`; the dialog names the copy (`038-first-launch-migrated-dark.png`); the old folder unchanged |
| Fresh installation, no older folder | Dialog shown (`038-first-launch-dark.png`) |
| Process killed while the dialog is open | No record; shown again at the next start |
| Done after turning the splash off | `first-launch.toml` with `skipped = false`; `startup.splash = false` and the migrated `tab_size` saved; not shown at the next start |
| Skip after turning the splash off | `skipped = true`; nothing saved; not shown at the next start |
| Unattended (`--perf-startup`) on a fresh folder | Not shown, no record |

**Startup figures.** These are advisory and come from a VM, not physical hardware.

Conditions: release build of 3edb2f2 plus these changes; 4 vCPU Intel Xeon at 2.30 GHz with 16 GiB; Linux; Xvfb at 1280×800 and scale 1; glow on software rendering (no GPU); three runs each. Cold means the page cache was dropped before each run (`/proc/sys/vm/drop_caches`), so the binary and files come from the VM's virtual disk. Warm means repeated runs.

| Start | First visible frame | Usable | Splash |
| --- | --- | --- | --- |
| `ide-workbench` folder, cold | 171–329 ms | same | not shown |
| `ide-workbench` folder, warm | 96–104 ms | same | not shown |
| Fixture, 24 tabs of 8 MiB, cold | 177–198 ms | 448–551 ms | shown |
| Fixture, 24 tabs of 8 MiB, warm | 109–122 ms | 331–360 ms | shown |

Hardware figures (cold and warm, on Windows, macOS and Linux machines) remain owner-run kit work and are not claimed here.

**Extended CI.** The owner's acceptance waits on a green extended run. The runs so far:

| Run | Commit | Result |
| --- | --- | --- |
| 49762716854 | 744cef6 | Linux Rust failed on formatting of `startup_tests.rs` (fixed in 872397f). macOS Rust: `the_resources_window_samples_only_while_shown` expected a summed total, but macOS reads physical footprint and RSS, which don't sum (fixed in 13c48ad). The core and schema tests that also failed were fixed on the Phase 3 branch. |
| 49769656209 | 13c48ad | 22 jobs passed, 4 failed. Linux Rust: the real-window keyboard check started with a fresh configuration, so first launch opened and took its keys. The check scripts now start with first launch done (e7c48bb), and the keyboard check passes locally. Unsafe check: the new SQL comparison harness of Phase 3 lacked the policy lints (fixed there in 8688e1d, merged). macOS Rust: core test `a_flood_from_a_background_caller_is_limited_and_the_person_is_not` timed out: a race between three core tests sharing static flags, fixed on the Phase 3 branch (0ccb8453, merged). Java coverage: Maven Central answered HTTP 429, an external failure, not a pass. Dev builds were skipped because the run failed. |
| 49784076516 | e7c48bb | Green: every test job passed on Linux, Windows and macOS, including the real-window keyboard and accessibility checks, the preview hosts, the unsafe check and all eleven real-toolchain legs (29 jobs). Dev builds 8 of 8 passed: `sorite-native-experimental-<target>` and `sorite-web-experimental-<target>` for x86_64 Linux, x86_64 Windows, and arm64 and x86_64 macOS. |

### Java, TypeScript and C++ through the native app with real tools (owner decision D3) {#nf-real-tools}

The independent review found that the native app's real-tool acceptance covered Rust, .NET and Python only; Java, JS/TS and C/C++ reached the native UI through fixtures (MV-8). The owner required representative real workflows before NF-029 closes (decision D3, 2026-12-16), on Linux CI, reusing the existing fixtures and the native acceptance harness.

`apps/desktop/src/acceptance_tools_tests.rs` (opt-in, `--ignored`) drives each through the desktop app as a person would, with the real tools: no fake server, task or adapter.

| Step | Java (Maven, jdtls) | TypeScript (npm, typescript-language-server, Vitest, js-debug) | C++ (CMake, GoogleTest, clangd, lldb-dap) |
| --- | --- | --- | --- |
| Open and trust the folder; project discovery | `maven_shop` fixture | npm package | CMake `calc` with a static library |
| Prepare | none | `install` (Run Task) | `cmake:configure:Debug` (Run Task) |
| Diagnostics | a type error typed in `Main.java` appears in Problems at its line; clicking the row moves the caret there; undone | same, `main.ts` | same, `main.cpp` |
| Completion | Ctrl+Space, `Prices.withV` completes to `withVat`; one undo step | `withV` to `withVat` | `ops_s` to `ops_sub` |
| Build and tests | Build and Test commands; `MainTest.addsVat` passed, shown as "Tests (1 passed" | `tsc:build` and the Vitest task picked in Run Task; one test passed | `cmake:build:Debug` and `cmake:test:Debug` picked in Run Task; `Ops.Adds` and `Ops.Subtracts` passed |
| Debugging | not run: Java debugging is deferred to P4-026 (owner decision D2) | breakpoint by F9 in `tools/cli.js`, F5, stop at the line, the local `count = 1` shown in the variables tree, F5 to the end, "answer 42" in the console | the same with the `calc` executable the build reported: `value = 5`, "calc 5" |

Run locally on 2026-12-16 (Linux VM, Xvfb): all three passed (Java 17 s with JDK 25 and jdtls 1.64.0; TypeScript 8 s; C++ 5 s once clangd had indexed). CI runs them in the `debug-acceptance` real-toolchain leg, which now also installs the Java tools; a missing tool fails the workflow, never skips it. **CI:** all three passed in that leg of extended run 49898027119 on the reconciled revision 18d34f33 (Linux).

What the workflows found:

- **Core race (fixed, `ide-core`).** A build started just after a project opened was refused with "No C or C++ compiler was found": opening the project activates the C++ toolchain probes and starts a discovery run, and until that run arrived the older snapshot (Git only) was taken as covering C++. A snapshot now covers only the ecosystems it was discovered for; until then the quick discovery answers. Test `a_newly_activated_ecosystem_is_not_read_from_an_older_snapshot` (fails without the fix).
- **The Build and Test commands take the first task of their kind** (`run_task_action_for`). In a CMake project that is the ASan build, which is refused until ASan is configured; in an npm package with a `test` script it is the script, whose output is not read as test results. The C++ and TypeScript workflows therefore pick their tasks in Run Task. Reported to Phase 3 (the core owns the choice).
- **clangd prefixes completion labels with a space** (its header-insertion marker); the workflow matches the trimmed label.
- **jdtls 1.64.0 on JDK 21** fails to start: the JVM's "Using incubator modules" warning reaches its standard output before the first LSP header. CI and the local run use JDK 25. Reported to Phase 3.

### MV-3: native workflows on macOS and Windows, and SQL (2026-12-17) {#nf-mv3}

The owner reopened MV-3 (2026-12-17 11:16Z): real-tool workflows for six ecosystems on macOS and Windows, including representative workflows through the native workbench, and (11:16Z) SQL and database tooling.

- **CI leg.** "Native workflows (os, manual)" runs on macos-latest and windows-latest with `real_tools_other_os`. It uses the shared tool action (`.github/actions/real-tools`, the Linux job's versions) and runs `acceptance_tests.rs` (Rust, .NET, Python) and `acceptance_tools_tests.rs` (Java, TypeScript, C++) unchanged. A missing tool fails a test; nothing is skipped. The results go into the Phase 3 platform-by-ecosystem matrix ([Phase 3 acceptance](./phase-3-acceptance.md)).
- **SQL (`sql_tests.rs`, an ordinary test on all three systems).** A `.sql` file's analyser diagnostic appears in Problems, and its row moves the caret. Keyword completion, and Format Document as one undo step. A saved PostgreSQL `EXPLAIN (FORMAT JSON)` opens as a read-only plan tab. Database connections, schema introspection, query execution and cancellation are **not implemented** (P4-028, P4-029), so they have no native workflow to verify.
- **Bug found and fixed.** After a completion was accepted with Enter or Tab, the next key typed in the same session went to the caret's old place. The core had moved the caret past the inserted word, but the view kept its own caret: the native editor recorded the core's selections as agreed without taking them. The view now takes the core's caret when a popup key changes it. `sql_tests.rs` fails without the fix (`ord by a;er`).

- **Windows CRLF.** A Windows checkout has CRLF files. The AI-edit step checked that the disk was unchanged by comparing it with the LF buffer text; it now compares the file with its earlier self (`1b75611`, also run locally on CRLF fixtures).
- **Results.** Both systems pass every workflow in [50147504744](https://github.com/rowan-smith/Sorite/actions/runs/50147504744) and again on the Phase 3 acceptance revision 6890acc9 in [50169233574](https://github.com/rowan-smith/Sorite/actions/runs/50169233574) (jobs "Native workflows (macos-latest, manual)" and "(windows-latest, manual)": 8 of 8 desktop-app workflows each), Windows Rust debugging included. macOS C# debugging is the named "Unsupported" refusal below. Earlier, [50099513817](https://github.com/rowan-smith/Sorite/actions/runs/50099513817) passed everything except Windows Rust debugging.

| Workflow (native workbench) | Windows | macOS (arm64) |
|---|---|---|
| Rust: LS, diagnostics, completion, build, tests | Pass | Pass |
| Rust: debugging (lldb-dap) | Pass ([50147504744](https://github.com/rowan-smith/Sorite/actions/runs/50147504744), `rust_through_the_desktop_app`) with lldb-dap from LLVM 22.1.8, which CI now pins on Windows (`.github/actions/real-tools`). LLVM 20.1.8's lldb-dap exited on the first `scopes` request for a Rust frame of the MSVC (PDB) build ([50092706818](https://github.com/rowan-smith/Sorite/actions/runs/50092706818)); that crash reproduces without Sorite and is fixed in 22.1.8 | Pass |
| .NET (C#): LS, diagnostics, completion, build, tests | Pass | Pass up to debugging |
| .NET (C#): debugging (netcoredbg) | Pass | **Unsupported**: netcoredbg publishes no arm64 macOS build. The job names it (`TESTS_REAL_UNSUPPORTED=netcoredbg`, as the core's `tests_real` does), and the test checks the refusal instead: F5 shows "netcoredbg was not found" and starts no session. Passed in [50099513817](https://github.com/rowan-smith/Sorite/actions/runs/50099513817); in 50063973224, before that change, the test failed waiting for the breakpoint |
| Python full workflow | Pass | Pass |
| Mixed workspace | Pass | Pass |
| Java (no debugging: P4-026, D2) | Pass | Pass |
| TypeScript, with js-debug | Pass | Pass |
| C++: build, tests, LS | Pass ([50068430834](https://github.com/rowan-smith/Sorite/actions/runs/50068430834)) | Pass |
| C++: debugging (lldb-dap) | Pass ([50068430834](https://github.com/rowan-smith/Sorite/actions/runs/50068430834); the MinGW g++ build) | Pass |
| SQL (analyser, completion, format, saved plan) | Pass | Pass |

Earlier runs [50043228116](https://github.com/rowan-smith/Sorite/actions/runs/50043228116), [50049336020](https://github.com/rowan-smith/Sorite/actions/runs/50049336020) and [50056255789](https://github.com/rowan-smith/Sorite/actions/runs/50056255789) failed on core and set-up issues since fixed by Phase 3: `.cmd` and `.bat` launchers, `\\?\` tool homes breaking `mvn.cmd`, and the tool-cache Python lacking pytest. In those three runs no macOS runner started within the job's queue limit (infrastructure, not a pass).

### NF-027 closed: native default, checks deferred (2026-12-17) {#nf-027-switch}

Owner decision, quoted (Rowan, 2026-12-17 08:52Z, repeated 08:55Z, thread "Implement native frontend migration"):

> Remove any mandatory owner or hardware check until end of phase 5.
>
> Make native default, and webview as browser / cloud version

The fuller standing decision the same day is recorded in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

- **Default switched.** The native workbench (`apps/desktop`) is the default desktop IDE in the README, getting started (building, installing), the architecture overview, the frontend architecture pages, limitations and the dev-build docs. ADRs 0029, 0044 and 0084 are amended.
- **Names unchanged.** The dev artifacts keep their names (`sorite-native-experimental-<target>`, `sorite-web-experimental-<target>`) and the executable stays `axiom`, until the branding cleanup before the first public release (P2-6).
- **WebView workbench.** It is now the foundation for the browser and cloud IDE. It is still built, tested and shipped as a dev artifact; its desktop host is not cloud-ready.
- **Pending verification.** PV-1 to PV-15, the owner-run kit (28 checks) and the popup and accessibility reassessment move to [FINAL-000](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-5-final/000-deferred-owner-hardware-verification.md). They are deferred, not waived, and none is cleared.
- **Evidence for the switch.** The reconciled acceptance revision 18d34f33, extended run 49898027119, with every test job green on Linux, Windows and macOS and all 8 dev builds verified.
- **No release.** Nothing is merged to main, tagged or published.

### NF-028 and NF-029 closed (2026-12-17) {#nf-028-029-closed}

Closed under the owner's decision to close packages whose only remaining blockers were deferred manual or hardware checks ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).

- **NF-028, two maintained frontends.** Its acceptance criteria are met:
  - Both applications build and test on three systems, and CI produces dev artifacts for both (run 49898027119).
  - The documentation names one default, the native workbench, and the WebView's role as the browser and cloud foundation (README, getting started, architecture overview, `desktop-web.md`, `native-frontend.md`, limitations).
  - The duplicated-logic audit is complete ([NF-028 work](#nf-028-work)): the TypeScript rainbow brackets are removed, and the structure rules are tied by shared vectors.
  - ADRs 0029 and 0044 record both frontends; 0027 and 0028 stay in force for the WebView workbench and the preview host.
- **NF-029, hardening and final acceptance.** The [acceptance trace](./native-frontend-acceptance.md) is final at revision 18d34f33 with run 49898027119. Every uncertainty is resolved or handed to a named package, and the hand-over notes to Phase 4H and Phase 5 are final. Hardware measurements, the owner-run kit and the steady-state budget proposal move to FINAL-000.
- **Still open, not waived:** PV-1 to PV-15 and the 28 kit checks (FINAL-000). Extension web panels on Windows and macOS stay refused until a reviewed containment passes the hostile-page test (P4-036). That is a security requirement, not a hardware check.

## Test inventory

The WebView frontend's tests at the NF-001 commit, by group, with the package that ports each one. Counts are generated (see the full list at the end of the [parity list](#parity-list)). Rule 10 of the specification applies: a test is ported, replaced by a native test of the same behaviour, or its removal is justified here.

| Group | Files (cases) | Ported by |
|---|---|---|
| Typing rules | `conveniences.test.ts`, `src-tauri/tests/typing_vectors.rs`, `typing-vectors.json` | **NF-001** (1,232 vectors through the view and the core, `ide-workbench` test `editing`) |
| Editor behaviour | `sync`, `highlight`, `snippets`, `sticky`, `semantics`, `lifecycle` (Vitest); `src-tauri/tests/editing.rs`, `documents.rs`, `disk.rs` | NF-013 (editing), NF-014 (language features), NF-024 (external changes) |
| Caret blink | `blink.test.ts` | **NF-004** (`caret::tests`) |
| Workbench layout, tabs, commands | `dock`, `tabsModel`, `workbench`, `roots` (Vitest); `src-tauri/tests/workbench.rs`, `roots.rs` | **NF-007** (model: `ide_workbench::model` tests and `tests/workbench_model.rs`; the shortcut cases went to `keys` in NF-006), NF-011 (shell) |
| Explorer, files, history | `explorer`, `fileNames`, `history`; `src-tauri/tests/files.rs`, `history.rs` | NF-012 |
| Search, problems, symbols | `problems`; `src-tauri/tests/search.rs`; `session-host/src/search.rs` | NF-015 |
| Language services | `languageStatus`; `src-tauri/tests/language.rs`; `session-host/src/semantics.rs` | NF-014 (language status: NF-023) |
| Tasks and terminal | `tasks`, `terminal`; `src-tauri/tests/tasks.rs`, `terminal.rs` | NF-016 |
| Debugger | `debug`; `src-tauri/tests/debug.rs` | **NF-017** (model `ide_workbench::model::debug` and `tests/debugger.rs`; see [NF-017](#nf-017-debugger-and-prediction)) |
| Version control | `vcs`, `vcsHistory`, `vcsOps`, `diff`, `merge`; `src-tauri/tests/vcs.rs` | **NF-019** (see [NF-019](#nf-019-version-control-views)) |
| AI | `ai`; `src-tauri/tests/ai.rs` | **NF-020**: `model/ai.rs` (10); `axiom-desktop` AI window tests (7) and `the_ai_scenes_in_both_themes` |
| Markdown preview, sandbox | `markdownPreviewModel`; `src-tauri/src/sandbox.rs`, `src-tauri/tests/capabilities.rs`; script `sandbox_check.py` | NF-021 (preview host), **NF-025** (see [NF-025](#nf-025-security)) |
| Extensions | `src-tauri/tests/extensions.rs` | **EM-005** (list, details, settings and native consent: `tests/extensions_view.rs` and the desktop flow test; see [native Extensions view](#native-extensions-view)), NF-022 (the rest) |
| Appearance, toolchains | `appearance`, `toolchains`; `src-tauri/tests/appearance.rs`, `toolchains.rs` | **NF-023** (see [NF-023](#nf-023-settings)) |
| Dialogs, owner failure, recovery | `src-tauri/tests/owner.rs`, `src-tauri/src/app.rs`; script `dialog_check.py` | **NF-024** (see [NF-024](#nf-024-dialogs)) |
| Polyglot acceptance | `src-tauri/tests/acceptance.rs` (real tools, opt-in) | NF-018 (daily editing), NF-026 (parity) |
| Bridge, transport, page refresh, contract, renderer policy | `protocol`, `transport`, `refresh`; `src-tauri/tests/ipc_fuzz.rs`; `src-tauri/src/contract.rs`, `renderer.rs` | **Not carried over**: the page bridge, its fuzzing, the replica reconciliation and the main-window renderer policy do not exist in the native application (specification, "Not carried over"). Bounded requests and the session-failure behaviour they protect are re-tested where they live in the native app (NF-008, NF-024) |
| Accessibility scripts | `a11y-browser.mjs`, `a11y_tree_check.py` | **NF-005** (`tools/native-frontend/a11y_tree_check.py`: AT-SPI, UI Automation, AX; the WebView-only browser check is not carried over) |
| Input scripts | `input_check.py`, `keyboard_ime_check.py` | **NF-006** (`tools/native-frontend/keyboard_check.py`; GTK's Unicode entry is a WebKitGTK path and is not carried over) |
| Measurement scripts | `idle_cpu`, `memory_cycles`, `startup_breakdown`, `workloads`, `workloads_table`, `native_bench`, `points`, `compare`, `app_log`, `cleanup_check` | **NF-009** (`tools/native-frontend/kit.py` runs `workloads.py` on both apps and adds the app's own figures, memory scopes and `xready`/`xlatency`; the WebView-only scripts stay with the WebView app until NF-028) |
| Self-test, compatibility report | `selftest.py`, `compat.py`, `compat-browser.mjs` | **NF-009** (`kit.py selftest`; the result file's conditions), NF-027 (verification) |
| Packaging | `package_dev_build.py`, `notices.py` | NF-010 (checkpoint builds), NF-027 |

## Parity list

:::info[Baseline]

Generated by `python3 tools/native-frontend/parity_list.py`. Reviewed at checkpoint A (NF-010) and regenerated at the checkpoint commit. The Phase 3 013E freeze commit is ac92833. Between it and the NF-001 commit (c96c4eb) the WebView workbench received only WSL2 renderer fixes. Since then Phase 3A Stage B added one view, `DeclarativeView.tsx` (contributed views from capability data, PF-010), with its tests. It is platform-foundation work in scope for parity and is ported in NF-022. Each line is closed in the package that ports its area, by a native test or a recorded manual check.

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
| `apps/desktop-web/src/workbench/DeclarativeView.tsx` | A contributed view drawn by the page's own components from a capability's data (PF-010). |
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
| `apps/desktop-web/tests/declarativeTree.test.ts` | 9 |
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
| `apps/desktop-web/src-tauri/tests/presentation.rs` | 2 |
| `apps/desktop-web/src-tauri/tests/roots.rs` | 4 |
| `apps/desktop-web/src-tauri/tests/search.rs` | 3 |
| `apps/desktop-web/src-tauri/tests/tasks.rs` | 4 |
| `apps/desktop-web/src-tauri/tests/terminal.rs` | 2 |
| `apps/desktop-web/src-tauri/tests/toolchains.rs` | 3 |
| `apps/desktop-web/src-tauri/tests/typing_vectors.rs` | 1 |
| `apps/desktop-web/src-tauri/tests/vcs.rs` | 7 |
| `apps/desktop-web/src-tauri/tests/workbench.rs` | 4 |
| `apps/desktop-web/src-tauri/src/app.rs` | 1 |
| `apps/desktop-web/src-tauri/src/contract.rs` | 3 |
| `apps/desktop-web/src-tauri/src/renderer.rs` | 7 |
| `apps/desktop-web/src-tauri/src/sandbox.rs` | 3 |
| `apps/desktop-web/session-host/src/invalidation_tests.rs` | 7 |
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
