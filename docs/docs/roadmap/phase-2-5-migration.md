---
title: Phase 2.5 migration
---

# Phase 2.5 migration: WebView workbench

:::info[Status]

On 2026-12-07 the owner accepted the feasibility work and Task 004K and approved migrating incrementally through tasks 005–013 with Tauri 2 + Wry ([ADR 0027](../adr/0027-webview-frontend-candidate.md), [ADR 0028](../adr/0028-rendering-runtime-independence.md)). The egui app stays the product frontend and the working fallback throughout. Work stops after task 013 for a final architectural and feature-parity review. Task 014 (making the new frontend the default, possibly retiring egui) needs separate approval.

:::

Feasibility evidence is in [Phase 2.5 feasibility](phase-2-5-feasibility.md). This page logs the migration: the review follow-ups first, then one section per task. Performance targets are advisory and not CI gates. Numbers come from the development VM (no GPU, llvmpipe, Xvfb) unless a section says otherwise. Nothing here is a native-platform result unless it names the hardware.

| Task | Scope | Status |
|---|---|---|
| Review | Sandbox on by default, renderer before creation, lazy loading, mounted memory cycles | Done |
| 005 | Production bridge | Done |
| 006 | Workbench | Done |
| 007 | Editor features | Done |
| 008 | Appearance and decorations | Done |
| 009 | Workspace and languages | Done |
| 010 | Tasks, terminal and debugging | Done |
| 011 | AI and extensions | Done |
| 012 | Platforms, accessibility and security | Done |
| 013 | Performance and parity | Done |

## Review follow-ups

### WebKitGTK sandbox on by default

Design and limitations: [Linux engine setup](../architecture/desktop-web.md#linux-engine-setup). Wry 0.58.2 is vendored with a reviewed patch (`apps/desktop-web/patches/wry-0.58.2-sorite.patch`) and pinned with `=0.58.2`.

| Check | As root | As uid 65534 (`setpriv`) |
|---|---|---|
| `selftest.py` | Pass | Pass |
| `compat.py` | 41/41 | Pass |
| `input_check.py` | 4/4 | Pass |
| `keyboard_ime_check.py` | 5/5 | Pass |
| `sandbox_check.py --assert` | Pass | Pass (own user, PID, network, mount and UTS namespaces) |

- With `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`, `sandbox_check.py --assert` fails as it should, and the window shows a notice.
- With xdg-dbus-proxy missing, the app prints the cause and the fix and exits with status 78. It does not fall back to running unsandboxed.
- CI (`web-candidate` job) installs bubblewrap and xdg-dbus-proxy and runs the isolation assertion, input and keyboard checks as the runner's non-root user.

### Renderer policy before WebView creation

`--renderer auto|gpu|software` is decided before the WebView exists, from the render node, its kernel driver and the cached result of an earlier probe. The post-paint probe checks whether the web process really holds the render node open. WebGL's renderer string cannot be used, because WebKit reports "Apple GPU". On the VM, `--renderer gpu --diag renderer-probe` logged `render node open Some(false), software true` and cached the switch.

| Measure (VM, sandbox on) | 004K (policy after creation) | Now |
|---|---|---|
| Full app, launch to ready | 984 ms | 447 ms |
| Full app PSS | 372 MiB | 238 MiB |
| Idle CPU per 10 s | 2.79 s | 0.21 s |

The gain comes from not initialising the accelerated path that the VM cannot use. On a working GPU, `auto` keeps WebKit's default path. That still needs measuring on real hardware.

### Lazy-loaded diagnostics

Self-test, compatibility, bridge, typing and memory benchmark code are dynamic imports, loaded only in their modes. The main chunk went from 565 KB to 538 KB.

### Memory cycles with CodeMirror mounted

`--perf-cycles N` now mounts each opened document in the real workbench editor, scrolls to its end (viewport, gutter and highlight spans render) and unmounts the view before the core closes the document. `--diag cycles-bridge` (`memory_cycles.py --bridge-only`) keeps the 004K bridge-only cycle. The editor counts views created, destroyed and garbage collected (`FinalizationRegistry`). The script fails if a closed view was not destroyed or a `.cm-editor` element is left behind. Closing now also clears the pending span timer and drops the sync's reference to the view.

10 MB document, 500 cycles, release build, sandbox on. PSS in MiB:

| Checkpoint | Host (mounted) | Web process (mounted) | Host (bridge only) | Web process (bridge only) |
|---|---|---|---|---|
| Start | 99 | 102 | 99 | 102 |
| Before cycles | 145 | 160 | 136 | 170 |
| After 1 | 188 | 180 | 177 | 156 |
| After 20 | 210 | 274 | 222 | 163 |
| After 100 | 214 | 256 | 222 | 186 |
| After 500 | 207 | 259 | 218 | 193 |
| 30 s idle | 200 | 149 | 210 | 98 |

| Editor views | After 20 | After 100 | After 500 | 30 s idle |
|---|---|---|---|---|
| Created / destroyed | 20 / 20 | 100 / 100 | 500 / 500 | 500 / 500 |
| Collected by GC | 19 | 98 | 500 | 500 |
| `.cm-editor` left in the DOM | 0 | 0 | 0 | 0 |

Open plus close took a median of 191 ms (p95 217 ms) with the editor mounted and 132 ms (p95 156 ms) through the bridge only. A second mounted run gave a median of 185 ms.

What this shows:

- **Editor views are reclaimed.** Every closed view was destroyed, and the garbage collector reclaimed all 500. The web process's memory stops growing after about 20 cycles, and it drops back below its pre-cycle level once idle (149 MiB against 160 MiB). Mounting CodeMirror adds about 50 to 90 MiB of web-process memory while cycling. That is the GC's working set and is returned at idle.
- **The host's retention is unchanged.** It is the same plateau as 004K (about 200 MiB after the first cycles, flat to 500), and 004K showed it is glibc arena memory, not live data. Per the review, the default allocator stays. Mimalloc will be evaluated once concurrent workbench, indexing and language-service workloads exist.

## 005 — Production bridge

Task 005 landed in slices, one commit each (sections below).

**Summary.** The bridge now has:

- A generated TypeScript contract with drift tests.
- Request ids with cancellation, plus bounded and coalesced events.
- Multi-range transactions, so a multi-cursor edit is one core undo step.
- Several views of one document, and a reconciliation UI for resync conflicts.
- Save As, reload, close, folder switch and quit with unsaved changes.
- The recovery store.
- Native host dialogs for choosing a folder and for granting trust or sharing.

Everything is covered by Rust tests against the real core, Vitest, the WebView self-test, and window checks driven through X11 (input, keyboard, dialogs), which also run in CI as the unprivileged runner user.

**Limitations and what is not verified.**

- Native dialogs exist only on Linux (GTK); on Windows and macOS those requests are refused until task 012, and none of this was run there.
- The workbench's file actions and banners are placeholders for task 006 (toolbar, tabs, dialogs), and multi-cursor editing is switched on in task 007.
- AI approvals and debugger-state sharing are not bridged yet (tasks 010 and 011).
- Recovery and Open Folder read and write on the session owner thread. Both are bounded: one recovery record up to 16 MiB, and for Open Folder only the folder's top-level listing, since the tree expands lazily.
- No new performance numbers were taken in 005; the review follow-up numbers still apply.
- In CI, the unprivileged input check failed from the sandbox change until task 006. The cause was the check, not the sandbox: it clicked relative to a hidden 10×10 window (see 006, Window checks).

### Typed contract with a drift test

- **What changed.** Every command now takes one argument object, closed with `deny_unknown_fields`. Document command arguments live in the shared session host (`sorite_session_host::contract`); app commands and the command table live in `src-tauri/src/contract.rs`. The frontend's wire types and its `Commands` map come from a file generated from the Rust types (`src/bridge/generated/contract.ts`, via ts-rs). `protocol.ts` re-exports them under the existing names. Notice levels became a Rust enum, so the generated type keeps the `"info" | "warning" | "error"` union the frontend relied on.
- **Drift tests.**
  - `contract_typescript_matches_the_rust_types` fails when the committed TypeScript differs from what the Rust types render.
  - `contract_lists_exactly_the_registered_commands` fails when `build.rs` (permissions) or the invoke handler list a different set of commands.
  - In the WebView, the self-test now also checks that an argument object with an extra field, or with a missing one, is refused before any handler runs.
- **Checks run** (VM, Xvfb, sandbox on): `cargo fmt --check`, `cargo clippy --all-targets -D warnings` and `cargo test --locked` in `src-tauri`; clippy in `session-host` with and without the `ts` feature; `cargo check` of the Tauri 3 host; `npm run check`, `npm test` (27 passed), `npm run build`. In the app: self-test PASS, compatibility 41/41, input checks pass.
- **Limitation.** The Servo record host includes the new module but was not rebuilt (it is not maintained, per ADR 0028).

### Request ids, cancellation, backpressure and event coalescing

- **Cancellation.** `open_document` takes an optional client request id (1 to 64 bytes), and the new `cancel_request` command withdraws it. A cancelled open answers `cancelled` (a new `BridgeError` kind). When its background read finishes, the document is closed again unless the frontend holds it or another open of the same file is waiting. The core cannot stop a read that has started, so only its result is discarded. On the frontend, `Host.open(path, signal)` sends a request id only when given a signal, and aborting the signal withdraws the request. The workbench aborts an open that is still loading when the user opens another file.
- **Event coalescing and overload.** The owner now collects each turn's events (a job plus the poll after it) and sends them together. Repeated `changed` events become one; `documentChanged` keeps only the latest revision per document. At most 64 events go out per turn. Notices are dropped first and replaced by one summary notice, and save results and document changes always go out. Request backpressure was already in place: a bounded job queue answers `busy`, and at most 16 opens run at once.
- **Tests.**
  - `cancelled_open_answers_cancelled_and_does_not_leave_the_document_open` cancels in the same owner turn as the open, so the cancel is certain to find it pending. It also covers unknown and over-long ids.
  - `events_of_one_turn_are_coalesced_and_bounded` covers coalescing, the bound and the summary notice.
  - The Vitest test `aborting an open withdraws it on the host by request id` checks the client side. 28 frontend tests pass.
- **Checks run.**
  - Rust: `cargo fmt --check`, clippy (`-D warnings`) and `cargo test --locked` in `src-tauri`, all passing (25 tests). `session-host` clippy and the Tauri 3 host `cargo check` also pass.
  - Frontend: `npm run check`, `npm test` and `npm run build` pass.
  - In the app (debug build): self-test PASS, input checks 4/4.
- **Not done here.** Long-running commands (search, AI) do not exist yet. When they arrive they will use the same request ids and stream their results as events.

### Multi-range transactions and selections

- **Core (`ide-text`).** There is a new `SelectionSet` type: a primary selection plus up to 999 others. `Document::apply_set`, `undo_set` and `redo_set` keep the whole set in history. The existing `apply`, `undo` and `redo` wrap them, so the egui editor is unchanged. History merging now works for any number of changes. When each step's changes are in descending order (each in the coordinates before the step), typing or backspacing at the same cursors merges into one undo step, as with one cursor, and a space still ends the word at every cursor. Other shapes never merge.
- **Core (`ide-core`).** `OpenDocument::secondary_selections` holds the extra ranges. Replica updates carry `secondary` next to `selection`, and replica state reports them. Undo and redo restore them. Any edit that does not set them clears them. Out-of-range or too many ranges refuse the whole request.
- **Wire and editor.** `WireUpdate.secondary` and `WireState.secondary` are new, and the TypeScript contract was regenerated. The editor sends every range. It also sends a selection-only update before an edit that follows a caret move, so the core's "selection before" is right: without that, undo put the caret where the core last heard of it, which the new self-test caught. After undo or redo, the editor restores every range. Multi-cursor editing is not yet switched on in the workbench editor (`allowMultipleSelections` is off); task 007 turns it on now that the core supports it.
- **Tests.**
  - `ide-text/tests/multi_cursor.rs` covers a word at three cursors as one step, a space splitting the word, backspace at two cursors, no merge across a different cursor count or order, and 200 random multi-cursor sessions where undoing everything and redoing everything round-trip exactly. It is registered in the fast tier.
  - `ide-core/tests/replica.rs` adds two tests: one undo step with every caret restored, across a 😀 surrogate pair; and core edits clearing the extra ranges, with bad ranges and too many ranges refused.
  - Vitest adds a test that a multi-cursor edit sends every range and undo restores them.
  - The WebView self-test adds a check that multi-cursor typing is one core undo step with every caret restored.
- **Checks run.**
  - Rust: `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -D warnings` pass. `cargo test -p ide-text -p ide-core --lib --tests` passes, as do the egui app's tests (`axiom-desktop`: 22 passed). `src-tauri` clippy and tests, `session-host` clippy and the Tauri 3 host `cargo check` also pass.
  - Frontend: `npm run check` passes, and `npm test` gives 29 passed.
  - In the app (debug build): self-test PASS with 18 checks, input checks 4/4, keyboard checks 5/5.

### One document in several views; reconciliation UI

- **Host.** The session host counts views per document. Opening an open document adds a view; closing removes one, and the core document closes with the last view. A cancelled open still closes its document when it finishes, unless a view holds it.
- **Frontend.** `src/editor/registry.ts` (`SyncRegistry`) routes `documentChanged` to every view of a document. Each editor journals under its path plus a view slot, so two views never overwrite each other's journal.
- **Reconciliation.** The conflict banner gains Compare (`src/editor/reconcile.ts`: the first differing block of lines, trimmed of common lines, at most 200 lines per side) and Keep my version for resync conflicts. Keep my version applies the kept text as one edit (`input.paste`), so it is undoable in the core.
- **Tests.**
  - `src-tauri/tests/documents.rs`: two views share one document until the last closes (the first close leaves the document editable, the second closes it).
  - Vitest: two views converge under interleaved edits; keeping my version after a resync replaces the text as one edit; `diffBlock` trimming and limits.
  - WebView self-test: two views of one document converge, and closing one keeps the other working.
- **Checks run.** `src-tauri` and `session-host` fmt and clippy pass; `src-tauri` tests pass (documents: 8); `npm run check` passes, `npm test` gives 32 passed, `npm run build` passes; in the app (debug build) the self-test passes, including the new check.

### Save As, reload, close, folder switch and quit with unsaved changes

- **Host.** New commands `save_document_as`, `reload_document` and `switch_workspace`; `quit` gained `saveAll`. New events `documentRenamed` and `workspaceChanged`. Save As resolves the target inside the workspace (an absolute path or `..` is refused, an existing file is never replaced) and records its transaction, so a lost reply is not written twice. Reload is refused with unsaved changes unless forced. Folder switch lists unsaved documents first; with `force` it closes them, checks the folder before discarding anything, answers opens still reading with `cancelled` and resets the view counts.
- **Native dialogs.** The host shows the folder chooser (GTK `FileChooserDialog`, modal, starting next to the current folder) through `Host::ask`, which the Tauri 2 host implements on Linux. Unattended runs never show one, and other platforms refuse until task 012. The same mechanism carries the trust confirmation (next slice).
- **Frontend.** The sync queues Save As behind pending edits like save, reports a refusal once instead of retrying, and moves the journal with the document. The workbench offers Save, Save As…, Reload and Close in the tab row, and Open Folder… in the sidebar. These are placeholders until task 006 builds the toolbar; the tab row keeps the editor in place for the window checks. Questions about unsaved changes always offer Cancel, and nothing is discarded without an explicit button. Switching files closes the previous view; a document with unsaved changes stays open in the core, covered by the recovery store.
- **Tests.**
  - `src-tauri/tests/documents.rs`:
    - Save As refuses paths outside the workspace and existing files, catches up from a stale base, moves the language with the name, emits `documentRenamed` and answers a repeat from the record.
    - Reload is refused with unsaved changes, and forced reload reads the disk.
    - Folder switch reports unsaved documents, refuses a missing folder without discarding, then discards on `force` and lists the new folder.
  - Vitest:
    - Save As waits for pending edits.
    - A refusal is reported once.
    - A lost reply is not saved twice.
    - The journal follows the rename.
  - WebView self-test:
    - Save As, reload and close with unsaved changes against the real core, with the bytes on disk checked.
    - Another folder only opens through the native chooser: refused in an unattended run even with `force`, and the unsaved document is kept.
  - `scripts/dialog_check.py` (new, in CI as the unprivileged user) drives the real GTK chooser with xdotool. It opens the chooser from the sidebar, cancels (nothing changes), opens it again, types the other folder and accepts. Then it checks that the workspace switched and the new folder's files are listed.
- **Checks run.**
  - Rust: `src-tauri` and `session-host` fmt and clippy pass, `src-tauri` tests pass (documents: 11), and the Tauri 3 reference host `cargo check` passes; its capability file was brought up to date with the command list.
  - Frontend: `npm run check` passes, `npm test` gives 36 passed, and `npm run build` passes.
  - In the app (debug build, Xvfb): self-test PASS, dialog check 5/5 (three runs), input check 4/4, keyboard check 5/5.

### Recovery store over the bridge

- **Host.** New commands `list_recoverable`, `recover_document` and `discard_recovery`, plus the capability `recovery`. They use the core's existing recovery store unchanged. A recovered document is one more view; the file on disk is never written.
- **Core fix.** `Ide::next_wakeup` did not include the recovery debounce. An idle host that polls only when woken (the WebView host's owner thread) therefore never wrote the debounced copy of the last edits, if they came within 2 s of the previous copy. Typing `zz` and then killing the app recovered only one `z`. The deadline is now included (`Ide::recovery_deadline`). The egui app also schedules its repaints from `next_wakeup`, so it benefits too.
- **Frontend.** A banner lists unsaved changes from earlier sessions (newest first, five at a time) with Recover and Discard. The dirty marker now starts from the opened document's state, so a recovered document shows as modified at once.
- **Tests.**
  - `ide-core/tests/files.rs`: the last edit is backed up without another event. This test fails without the fix.
  - `src-tauri/tests/documents.rs`: unsaved changes from session 1 are offered to session 2 once session 1's lock is gone. They recover as unsaved text, the file stays untouched, and the snapshot is no longer offered. A discarded snapshot's record is deleted.
  - WebView self-test: a fresh config offers nothing; unknown and empty keys are refused.
  - By hand in the app (Xvfb): open, type, kill -9, restart. The banner offers the file, and Recover shows every typed character with the modified marker.
- **Checks run.** `cargo fmt --all --check` passes. `ide-core` clippy and tests (lib and integration) pass, as do the egui app's tests (22 passed). `src-tauri` tests pass (documents: 13). The self-test passes.

### Native confirmation for trust and sharing

- **Host.** New command `set_workspace_permission` (`trust` or `sharing`, granted or revoked), event `permissionsChanged`, and capability `permissions`. `WorkspaceInfo` now reports `sharing` next to `trusted`. A grant goes through `Host::ask` as a native confirmation that the host words itself, with the folder's real path; the page supplies only which permission. The session host applies the change only if the confirmed root is still the open folder. A revocation needs no dialog. The GTK dialog makes Cancel the default button and gives both buttons mnemonics (Alt+C, Alt+first letter of the action).
- **Frontend.** The status bar's Restricted/Trusted and Sharing on/off are now buttons that ask for the change. As before, nothing in the page can grant without the native dialog.
- **Scope.** AI approvals and debugger-state sharing are not bridged yet. They move to the WebView with tasks 011 and 010, and will use the same confirmation path.
- **Tests.**
  - `src-tauri/tests/documents.rs`: a confirmation for another folder changes nothing. Trust and sharing changes emit `permissionsChanged` and are saved for the next session.
  - WebView self-test: defaults are restricted with sharing on. Grants are refused in an unattended run (no dialog can be shown); revoking sharing applies, and an unknown permission is refused by the contract.
  - `scripts/dialog_check.py` now also covers trust. Clicking Restricted shows the native confirmation, Enter alone cancels, Alt+T trusts, and clicking Trusted restricts again without a dialog. Two runs: 9 of 9 checks each.
- **Checks run.** `src-tauri` and `session-host` fmt, clippy and tests pass (documents: 14), and the Tauri 3 host `cargo check` passes. `npm run check` passes and `npm test` gives 36 passed. In the app: self-test PASS and dialog check 9/9.

## 006 — Workbench

The WebView app now has a full workbench shell instead of the single file list and editor.

- **Layout.** Toolbar, activity bar (Explorer), resizable and collapsible sidebar, editor tabs, resizable and collapsible bottom panel (Problems placeholder and Output), and the status bar. A plain CSS grid with two splitters (`Splitter.tsx`: pointer drag, or arrow keys and Home/End when focused; exposed as ARIA separators).
- **Tabs.** Several documents stay open, each with its own CodeMirror view, kept mounted while hidden so caret, scroll and pending edits survive a switch. Close with ×, middle-click or the context menu; the dirty marker is per tab.
- **Command palette.** Lists the core's command registry (`list_commands`: titles, the effective shortcut after user overrides, owning extension) filtered to what can run here. Commands the workbench implements run in the page; core commands go through `execute_command`, which runs only extension actions and `language.restartServers` and refuses everything else (trust in particular). Shortcuts are matched from the same registry by physical key code, with Command as primary on macOS.
- **Context menus.** Tabs (Close, Close Others, Copy Path) and Explorer files (Open, Copy Path), keyboard-operable.
- **Launcher.** With no folder open: Open Folder… and up to 10 recent folders. A recent folder is reopened by its index in the host's own list, so the page cannot name an arbitrary path. Opening never runs tasks or starts language engines; those stay lazy.
- **Saved layout.** `workbench.toml` in the existing configuration folder (`ide_core::config::WorkbenchState`): sidebar and panel visibility and size, active view, recent folders. The host clamps sizes and validates the view id; a damaged or oversized file (over 64 KiB) gives the defaults. Commands `workbench_state`, `save_layout`, `open_recent`; capabilities `commands` and `workbenchState`.
- **Decisions.** Docking: our own split layout. dockview (floating and tabbed groups) and Radix primitives were not added: nothing measured needs them yet, and each would be a new dependency to review. Revisit when split editors or detachable panels are in scope.
- **Overlap with the Phase 3 launcher and collapsible areas.** This is that work for the WebView workbench; the egui app is unchanged. When the egui app is retired (task 014), it should not be built again there.
- **Window checks.** The checks now find the app window with `xdotool search --onlyvisible`. Without it they picked an unmapped 10×10 GTK window at (10,10), so every click was offset by 10 px. The old fixed points absorbed that offset by accident, and on CI it is why the unprivileged input check failed since the sandbox change: the CI log reported `Position: 10,10`. Click points now live in `scripts/points.py`. Failed window checks save a screenshot when `SORITE_SHOTS` is set, and CI uploads them.
- **Tests.**
  - `crates/ide-core` config: the workbench state round-trips, sizes and view ids are clamped, recent folders are deduplicated and capped, and a damaged file gives defaults.
  - `src-tauri/tests/workbench.rs` (2): commands come from the core registry with their effective shortcuts, and only safe core commands run (trust and unknown ids are refused); the layout is clamped and, with recent folders, survives a restart, and `open_recent` reopens by index and refuses an index out of range.
  - Vitest `tests/workbench.test.ts` (5): key names, exact modifier matching (Ctrl vs Command), chord labels, palette filtering. 41 tests in total.
- **Checks run.** `npm run check`, `npm test` (41 passed) and `npm run build` pass. `cargo fmt --all --check`, `ide-core` clippy and tests, and `session-host` and `src-tauri` fmt, clippy and tests pass. In the app under Xvfb: self-test PASS, input check 4/4, keyboard and IME check 5/5, dialog check 9/9 (twice).
- **Limitations.** The Explorer still lists only top-level files (the tree, file operations and quick open are task 009). Problems are not shown yet. Only one activity (Explorer) exists. No split editors or floating panels. The main bundle is 563 kB (179 kB gzip), measured with `npm run build`; no startup or memory numbers were taken for 006.

## 007 — Editor features

Task 007 lands in slices, one commit each.

### Typing conveniences, multi-cursor, folding, brackets, find and replace

- **Who owns typing conveniences.** The core owns the rules (`ide_text::EditOptions`: auto-close of `( [ { "`, step over a closer, Backspace in an empty pair, wrap a selection, indent after an opener) and the user's `[editor]` settings. The WebView applies the same rules locally in `src/editor/conveniences.ts`, so typing never waits for a round trip, and the results reach the core as ordinary changes. CodeMirror's `closeBrackets` and language indentation are not used: their rules differ from the core's. To keep the two in step, the Rust test `src-tauri/tests/typing_vectors.rs` runs 924 cases through the core and writes `tests/typing-vectors.json`, and Vitest runs every case through the TypeScript rules. The Rust test fails if the core's behaviour changes without regenerating the table, so the frontend test then shows what to change.
- **Settings.** `workbench_state` now also returns the `[editor]` settings (auto indent, auto close, automatic completion and its delay). The editor reads them on each key.
- **Multi-cursor.** Switched on: Ctrl+Alt+Up/Down, Alt+drag for a rectangular selection, and Ctrl+click (Cmd+click on macOS) to add a caret. Every range is a selection of record in the core, and a multi-range edit is one core undo step (task 005).
- **Folding and brackets.** Folding by indentation with a fold gutter and CodeMirror's fold keys. It is presentation only: folded text stays in the replica and the core. Language-server folding ranges can replace it later. Bracket matching is CodeMirror's.
- **Find and replace.** Ctrl+F and Ctrl+H open a find bar. Matching runs in the core's search (`find_in_document`), so literal, regex, case and whole-word matching are the same as in the egui editor. Matches come back in UTF-16 with the revision they were found in. The editor draws them only when they describe the text it shows, and searches again when the core's revision moves. Replace and Replace All are core edits (`replace_in_document`, against that revision; a stale revision or a range that is no longer a match is refused as `stale`). The editor receives them like any backend change. New core API `Ide::replace_match` replaces one match without moving the core's selection.
- **Fix.** `DocumentSync.settled()` waited forever when only the selection had moved: a moved selection is sent lazily, and nothing sent it. `settled()` now sends it. This also affected core commands from the palette, which wait for `settled()`.
- **Tests.**
  - Rust: `typing_vectors` (924 cases); `src-tauri/tests/editing.rs` (find in UTF-16 after an astral character, replace one with a regex capture, stale revision, not a match, replace all, empty and invalid patterns, an offset inside a surrogate pair); `ide-core` `replace_match_replaces_only_a_current_match_and_keeps_the_selection`.
  - Vitest: the 924 typing cases and a `settled()` regression test (it fails without the fix).
  - WebView self-test: "find and replace run in the core; the editor follows".
  - `scripts/dialog_check.py` now picks the folder in the chooser's list with the pointer and clicks Open. Typing the path (Ctrl+L) sometimes left GTK's location completion looping on a disposed model under Xvfb, so the chooser never answered. 9/9 on three runs in a row.
  - Self-test PASS, input check 4/4, keyboard and IME check 5/5.
  - By hand in the app under Xvfb: typing `if y {` and Enter indents and puts `}` on its own line; `f(` closes the parenthesis; Ctrl+F finds 4 matches; Replace and All change the text and the editor follows.

### Diagnostics and the Problems panel

- **Host.** `document_diagnostics` returns a document's diagnostics in UTF-16 with the core revision they belong to; `problems` returns the folder's problems grouped by file (workspace-relative paths, open documents marked), as `Ide::problems` orders them. Both are bounded (2,000 per document, 5,000 in all, messages cut at 4 KiB). The owner sends one `diagnosticsChanged` event when what the frontend can see changed: after a core poll that reported `Changed`, it compares a fingerprint of every diagnostic. Capability `diagnostics`.
- **Editor.** Wavy underlines by severity and a hover tooltip with the messages. An answer is drawn only for the replica's confirmed revision and mapped through unconfirmed edits; an answer for another revision is asked again once the replica catches up. CodeMirror maps the marks through later typing.
- **Problems panel.** Lists the problems; choosing one opens the file with the caret at the position. In a restricted folder it says that language servers run only in a trusted folder.
- **Tests.**
  - `src-tauri/tests/language.rs` runs the owner with the deterministic fake language server (`ide-fake-lsp --semantic`, built from the main workspace by the test; `OwnerOptions.server_overrides` is new for this). It checks the `diagnosticsChanged` event, an error's UTF-16 range after an astral character, the revision tag, and a closed file's problems (`PUBLISH_OTHER`).
  - By hand in the app with Pyright 1.1.414, after trusting the folder through the native dialog: two type errors are underlined and listed; choosing one moves the caret to 4:12; hovering shows the message.

### Completion, hover and signature help

- **Who decides.** The core, as in the egui editor. Replica updates now run the core's typing hooks (`Ide::sync_replica` calls `semantics_typed` for typing and deleting, and `semantics_caret_moved` for other edits and caret moves). So the server's trigger characters, the completion delay and the `[editor]` auto-completion setting apply unchanged, and the core filters the list and keeps the selected entry. Typed text is the inserted text up to the caret, so an auto-closed `()` counts as typing `(`.
- **Host.** `semantic_request` asks for completion (Ctrl+Space), signature help (Ctrl+Shift+Space) or hover at a UTF-16 offset, against a revision (`stale` when the core moved on; `unavailable` with the reason when no server can answer). `semantic_action` moves, accepts or closes. `semantic_state` returns what is open for a document, in UTF-16 with its revision, bounded (200 entries, text cut at 4 KiB). The owner sends `semanticChanged {doc}` when a fingerprint of the popups changes, after any job or poll. Capability `semantics`.
- **Editor** (`src/editor/semantics.ts`). Draws the core's completion list (with the selected entry's detail and documentation), signature help with the active parameter, and hover text. Arrow keys, Page Up/Down, Enter, Tab, Escape and clicks go to the core. An accepted entry is a core edit (after `completionItem/resolve`, so imports arrive too) and reaches the editor as a backend change. Answers are used only for the confirmed revision and mapped through unconfirmed edits. Because the replica sends a moved caret lazily, the editor closes completion and signature help itself when only the caret moves, and tells the core.
- **Fix found by hand.** Pulling the state dispatched a transaction even when nothing visible changed, and any transaction cancels CodeMirror's pending hover, so hover asked again in a loop. The editor now dispatches only on a real change (regression test).
- **Tests.**
  - `ide-core` unit test `typing_is_the_text_up_to_the_caret`.
  - `src-tauri/tests/language.rs` with the fake server: typing `al` opens completion after the core's delay (anchor in UTF-16 after an astral character); selecting and accepting `alpha_one` edits the core and moves the caret; typing `(` opens signature help with the active parameter in UTF-16; hover answers at a confirmed revision and refuses a stale one; closing hover keeps signature help; a caret-only update closes signature help.
  - Vitest `tests/semantics.test.ts` (4): revision gating and retry, anchor mapping and length mismatch, no dispatch without a change, event routing.
  - By hand in the app with Pyright 1.1.414 (trusted folder): typing `alp` lists `alpha_one` with its signature and docstring; Enter inserts it; typing `(1, ` shows the signature with `second: str` highlighted; resting the pointer on `alpha_one` shows its hover.

### Go to definition, references and code actions

- **Requests.** `semantic_request` also takes `definition`, `references` and `codeActions`, at the caret or selection of record (the editor flushes its selection first). The shortcuts are the core registry's commands (`language.gotoDefinition` F12, `language.findReferences` Shift+F12, `language.quickFix` Ctrl+., `editor.triggerSuggest`, `editor.signatureHelp`), run by the workbench, so user keybindings apply. A request no server can answer shows its reason in the Output panel.
- **Navigation.** The core decides, as in egui: one definition navigates, several become a list. The owner forwards the core's `Navigate` as `navigate {doc, line, character}`. A document the frontend does not show yet (one the core opened itself) gets a view through the new `attach_document`. The core also reports a finished background open as `Navigate`; the owner drops it while that open is the frontend's own (it is answered by its reply), with a regression test.
- **Location list.** `locations` returns the list (workspace-relative paths, `outside` for files outside the folder, UTF-16 positions, line previews; at most 2,000) and `location_action` goes to an entry or closes the list. `locationsChanged` is sent when the list changes. The workbench shows it in a new References panel tab.
- **Code actions.** The menu is part of `semantic_state` (`codeActions`, at most 200, with the core's reasons for disabled entries such as server commands Sorite does not run). It opens at the caret with the preferred action selected; choosing one (`chooseCodeAction`) never edits directly. The core turns its edit into a proposal (after `codeAction/resolve` if needed); the owner previews it with `Ide::preview_proposal` and sends `reviewRequested`. The review dialog shows each file and edit (before and after) with a checkbox; Apply calls `review_answer`, which applies with `Ide::apply_reviewed`, so a file that changed since the preview is refused. Proposals over 200 files or 2,000 edits are refused with a notice rather than shown cut. New core accessor `Ide::code_actions_document`.
- **Not in this slice.** Rename (it uses the same review) and Ctrl+K hover at the caret (hover follows the pointer).
- **Tests.**
  - `src-tauri/tests/language.rs` with the fake server: definition navigates to the other document's UTF-16 position after an astral character, and `attach_document` gives a second view of it; references list both files and opening entry 1 navigates; an out-of-range entry is refused; the code-action menu lists four actions with the preferred and disabled ones marked; choosing the first sends `reviewRequested` and changes nothing; the review shows the line before and after; applying edits the core document; answering twice is refused.
  - `src-tauri/tests/documents.rs`: an open the frontend asked for sends no `navigate`.
  - Vitest: code-action selection (preferred first, kept across refreshes of the same menu).
  - By hand in the app with the fake server installed as `rust-analyzer` on `PATH` (trusted folder): F12 on `helper` switches to `lib.rs` at 2:4; Shift+F12 opens References with both files; Ctrl+. on `ERROR` shows the menu with the server-command and disabled entries greyed; Enter opens the review; Enter applies, and the editor shows `OK`.

### Split view, read-only and diff presentation

- **Split editor** (Split Editor in the palette). The second view shares the first view's replica (`src/editor/split.ts`): it has no DocumentSync of its own, every change on either side is passed to the other at once, and the follower's edits reach the core through the leader. So a split costs no extra core sync traffic, and both views can never diverge. Each view keeps its own selection and scroll position and asks for the syntax spans of the lines it shows; diagnostics and find matches are passed from the leader. Undo, redo and save in the follower act on the leader's replica. Separate tabs of one document still use separate replicas (task 005).
- **Read-only.** `readOnly` on an editor or split pane refuses typing locally; the diff view is read-only on both sides.
- **Diff.** Compare with Saved shows the file on disk and the buffer side by side with `@codemirror/merge` (evaluated and adopted, see [Dependencies](../development/dependencies.md)): changed lines and text highlighted, unchanged runs collapsed. The new host command `compare_with_disk` reads the file with the core's bounded reader (`Ide::disk_text`, the same limit as open) and returns it with the buffer at one revision. Capability `compare`. The package loads only when a comparison opens.
- **Not in this slice.** Language popups (completion, hover, signature help, code actions) appear only in the leader of a split, whose caret is the core's selection of record. Split Editor and Compare with Saved are workbench commands; the core's registry does not list them because the egui app has neither.
- **Tests.**
  - `src-tauri/tests/editing.rs`: `compare_with_disk` returns the file changed by someone else and the edited buffer, both with LF line endings, and refuses a file that is gone.
  - WebView self-test: "a split shares one replica: edits in either view reach the core once" (typing in both views, undo, and a backend replace reach both views and the core).
  - By hand in the app: typing in the right pane of a split shows in the left at once, both highlighted; Compare with Saved shows the changed line on each side and collapses 36 unchanged lines.
- **Bundle.** `npm run build`: main bundle 606 kB (192 kB gzip), up from 563 kB at task 006 with the editor features; the merge chunk is separate (23 kB). Advisory only, no startup or memory numbers taken for 007.

### 007 done

Task 007 is complete: typing conveniences, multi-cursor, folding and brackets, find and replace, diagnostics and problems, completion, hover and signature help, definition, references and code actions with review, splits, read-only and diff. Every language feature goes through the core's existing requests, so the egui and WebView editors behave alike.

## 008 — Appearance and decorations

- **Themes as CSS variables.** The host sends the core's theme as colours (`appearance`): application colours and editor colours separately, plus one colour per syntax class. The page writes them as custom properties on the root (`src/workbench/theme.ts`); every rule in `workbench.css` uses them. Only `#rrggbbaa` values formatted by the host from parsed colours and known names are written, so no theme file reaches the page as CSS text. Extension themes change editor colours only, as in the egui app.
- **Switching without reopening.** Toggle Theme and Select Color Theme call `set_theme` (saved in the user's settings); the host sends `appearanceChanged` and the page swaps variables. Open editors keep their views, selections and unconfirmed edits.
- **Decoration adapter.** `document_decorations` returns the core's decoration providers (`Ide::decorations`, for example the bundled TODO highlights) for the visible lines in UTF-16, tagged with the core revision. Like spans and diagnostics they are used only at the replica's confirmed revision and mapped through unconfirmed edits (`src/editor/decorations.ts`). Diagnostics stay on their own command, with messages.
- **Breakpoints.** `breakpoints` and `toggle_breakpoint` use the core's breakpoints (1-based lines of the file, the same set the debugger sends), with `breakpointsChanged`. A gutter click toggles the line after the replica has settled. As in the core, breakpoints stay on their line number when text is edited.
- **Ghost text.** A widget primitive (`setGhost`) draws dimmed text after a position and clears on any edit or caret move. Inline AI suggestions will use it in task 011.
- **Indentation guides and rainbow brackets** are drawn by the editor for visible lines only, from its own text. New `[editor]` settings `indent_guides` (default on) and `rainbow_brackets` (default off). Rainbow brackets skip strings and comments from the core's syntax spans and count depth from at most 20,000 characters above the viewport, so a very long block may start at the wrong colour.
- **Not in this slice.** Icon themes (the workbench has no file icons yet), rainbow indentation, and guides or rainbow brackets in the egui editor. Settings changes apply to editors opened afterwards.
- **Tests.**
  - `src-tauri/tests/appearance.rs`: built-in themes have well-formed colours and dashed syntax keys; switching changes the editor background, sends `appearanceChanged`, refuses an unknown theme and persists across a restart; the TODO decoration is returned in UTF-16 after an astral character at the document's revision; an oversized range is refused; breakpoints toggle on and off with `breakpointsChanged`, and line 0 is refused.
  - Vitest (`tests/appearance.test.ts`): variable mapping and rejection of non-colour values and odd names; removal of variables a new theme lacks; toggle target; provider decorations mapped through an unconfirmed edit and refused for other text; breakpoint markers by line; ghost text clearing and bound; guide levels through blank lines; rainbow depth with skipped strings.
  - WebView self-test: "themes repaint through CSS variables; provider decorations carry the revision" (computed editor background follows a theme switch in the same view).
  - By hand in the app: the TODO highlight, a breakpoint set by a gutter click, guides through a blank line, rainbow brackets that skip `"("`, and Toggle Theme from the palette repainting the open editor in the light theme.
- **Bundle.** Main bundle 614 kB (195 kB gzip), up from 606 kB. Advisory only.

## 009 — Workspace and languages

### Explorer and file operations

- **Tree.** The explorer shows the core's lazily read tree (`list_folder`): a folder is read in the background the first time it is expanded, then `explorerChanged` tells the page to read the folders it shows again. The core's `FileTree::version` moves with every stored listing and reset, so the host notices changes without walking the tree. Paths from the page are only looked up among nodes the core listed; the host never reads the file system for the explorer. Keyboard: arrows, Enter, the menu key.
- **File operations** are the core's checked `create_file`, `create_folder`, `rename_path` and `delete_path` (`create_entry`, `rename_entry`, `delete_entry`; capability `fileOps`), from the context menu. The page settles every editor's edits first so the core's unsaved check sees them. Delete asks first; a folder with unsaved documents asks again before discarding. Open documents follow the core: a rename moves them (`documentRenamed`, unsaved edits kept), a delete closes them (`documentClosed`), and a new file opens.
- **Not in this slice.** Expansion is kept by path, so a renamed folder shows collapsed. No drag and drop (the egui app has none either).
- **Tests.**
  - `src-tauri/tests/files.rs`: the root is listed, a subfolder answers `loading` and then its entries after `explorerChanged`; `..`, absolute and `.` paths are refused, unlisted folders are not found and files are not folders; creating a file opens it (`navigate`) and bad or existing names are refused; renaming a folder moves an open document with an unsaved edit (`documentRenamed`, text kept); deleting asks about unsaved changes, then closes the document (`documentClosed`) and removes the folder; the open folder itself cannot be deleted.
  - `ide-core` unit test: the tree version moves for an empty folder's listing and for a reset.
  - Vitest: explorer rows for expanded, collapsed and loading folders.
  - By hand in the app: expanding `src`, opening `src/main.rs`, New File from the context menu (opens `new.rs`), renaming `src` to `lib` (the open tab follows), and the delete confirmation.

### Quick open, find in files, go to line

- **Go to File** (Ctrl+P) asks the core's `quick_open` as you type: the core lists the folder once in the background with the explorer's exclusions (`request_file_list`, cached until files change) and ranks with its fuzzy match, so results equal the egui app's. Until the list arrives the reply says `ready: false`, and `searchChanged` follows.
- **Find in Files** (Ctrl+Shift+F, the Search view in the activity bar) runs the core's `search_workspace` in the background: same matching options, exclusions, size and match limits, cancellation. The host sends at most 2,000 hits, each with a 200-character window of the line and the match in UTF-16; columns are characters, converted to the editor's units from the line text when a result opens.
- **Go to Line** (Ctrl+G) accepts `line` or `line:column` and is done in the editor.
- **Tests.** `src-tauri/tests/search.rs`: quick open answers `ready: false`, then fuzzy results after `searchChanged`, skipping excluded folders, and refuses an oversized query; find in files reports both files with the match position in characters after an astral character and the preview highlight in UTF-16; empty and invalid patterns are refused. Unit test for the preview window. Vitest: hits grouped by file. By hand in the app: Ctrl+P with `deepx` opens `src/deep/x.rs`; Ctrl+Shift+F for `needle` lists one match and opening it puts the caret on `needle_😀`.

### Files changed by other programs

- **When.** As in the egui app, the host checks every open file in the background whenever the window regains focus (Tauri's native focus event, so it does not depend on the page; `check_external_changes` is also a command).
- **What happens** is the core's rule: a clean document reloads by itself (its new text reaches every view as `documentChanged`); a document with unsaved edits is never replaced. The host reports its disk state (`diskChanged`, `disk_state`): modified, deleted, replaced by a link or folder, or unreadable. The editor shows a banner with **Reload** (asks before discarding), **Compare** (the read-only diff from 007) and **Keep mine** (`keep_buffer`, the core's `keep_buffer_over_disk`: the next save overwrites exactly the version that was seen, and a newer change is another conflict). A save that hits a conflict sets the same state.
- **Tests.** `src-tauri/tests/disk.rs`: after both files change on disk, the clean document reloads, the dirty one keeps `mine two` and gets `diskChanged: modifiedOnDisk`; Keep mine returns it to `inSync`; deleting the file while dirty reports `deletedOnDisk`. By hand in the app: typing in `a.txt`, changing it from outside and focusing another window and back shows the banner; Keep mine and Ctrl+S write `a mine`.


### Language servers: lazy start, idle stop, status

- **Unchanged core rules.** Nothing starts when a folder opens. The first document that needs a server starts it, and only in a trusted folder. A server with no documents stops after the profile's idle grace (`[resources] idle_grace_seconds`). The owner wakes itself for the core's timers, so an idle server stops even when the page sends nothing.
- **Status bar.** `language_status` (capability `languageStatus`) gives the document's language, whether it is parsed, and its server's state: none, off by profile, restricted (folder not trusted), starting, running, stopping, idle, crashed or failed (with the message). `languageChanged` announces a change for an open document. Failures are highlighted, and the tooltip carries the message.
- **Tests.**
  - `src-tauri/tests/language.rs` uses a one-second-grace profile and the fake server. A plain-text file starts nothing and reports no server. The Rust file's status moves to running through `languageChanged`. After the file closes, the server process exits with no further request (checked in `/proc`) and is not restarted.
  - Vitest covers the badge text.
  - By hand in the app (polyglot `rust` folder): the badge shows `rust-analyzer: restricted`, then `running` after trusting the folder. Launched once without a toolchain that has rust-analyzer, it showed `rust-analyzer: failed`.

### Acceptance with the real servers

`src-tauri/tests/acceptance.rs` runs the language part of the egui polyglot acceptance (`apps/desktop/src/acceptance_tests.rs`) through the session host, as the WebView page drives it. It uses a copy of `fixtures/polyglot` and the real rust-analyzer, csharp-ls and Pyright. Steps:

1. Nothing starts eagerly; opening the entry file starts its server.
2. Hover over the call to `classify` shows its documentation.
3. Definition navigates to `classify` in the library (`navigate`, then attach).
4. A type error is typed and saved, and is reported on its line in Problems.
5. Undo returns to the saved text.
6. Completion inserts `with_vat` (`WithVat` in C#), and one undo removes exactly that insertion.
7. The document ends clean.

The tests are opt-in (`#[ignore]`). CI's real-toolchains job runs `cargo test --locked --manifest-path apps/desktop-web/src-tauri/Cargo.toml --test acceptance -- --ignored --test-threads=1` after installing the WebKitGTK headers.

Locally, Rust (rust-analyzer 1.97.0) passes in 6.6 s and Python (Pyright 1.1.414) in 2.0 s. C# needs the .NET SDK and runs in CI only.

Tasks, debugging and AI in that scenario belong to 010 and 011.

### 009 done

Task 009 is complete. Its parts:

- Explorer and file operations, quick open, find in files and go to line, all through the core.
- External changes with reload, compare and keep mine.
- Lazy activation and idle eviction preserved and shown in the status bar.
- The three-language acceptance through the session host.

Recovery and native trust confirmation came with 005. The egui app is unchanged.

## 010 — Tasks, terminal and debugging

### Tasks

- **Same core, same rules.** The Tasks panel (bottom panel, `view.toggleTasks`) lists what project discovery found plus the user's commands. Discovery starts the first time the panel or a task command asks (`task_list`); it reads file names and small manifests and runs nothing. Running needs a trusted folder, and the core says so when it refuses. Queue limits, cancellation with a grace period, and the bounded output rings are the core's. **Run Build Task** and **Run Test Task** pick the task of the active file's project (`run_task_action`) and wait for a first discovery to finish. **Run Task…** lists every task in a picker. A Python project's interpreter is chosen in the panel (`task_toolchain`, `select_toolchain` by index, so the page never names a path).
- **Output** is read incrementally. The core counts the bytes each stream has received; `task_output(run, stream, offset)` returns at most 64 KiB from an offset. A chunk never ends inside a UTF-8 character, and it reports bytes the ring already dropped. `tasksChanged` (coalesced) follows any change in discovery, the task list, a run's state or results, or its output size. The panel then pulls until `more` is false, one pull at a time, and keeps the newest 200 KiB on screen, as the egui panel does.
- **Results.** Problems and test results are listed with their run (`run_results`, at most 2,000 each). Opening one goes to its line through the core (`open_task_result`, then `navigate`). Locations outside the folder are listed but cannot be opened.
- **Tests.**
  - `src-tauri/tests/tasks.rs` uses the real Rust provider and Cargo:
    - Discovery waits for the first `task_list`. In a restricted folder the build is refused with the trust message and no run is created. Unknown tasks and runs are refused.
    - A crate with a type error: Run Build Task for its file fails with exit code 101. The error on line 2 is navigable and opening it moves the caret to that line. Cargo's progress arrives on stderr and the compiler's JSON messages on stdout.
    - A 300,000-byte output with a two-byte character in every line arrives intact in bounded chunks. Reads from the end are empty and a bad offset is refused. A `sleep 30` task is cancelled in well under 10 s.
  - `ide-core` unit test: chunked reads never split a character, report dropped bytes and clamp offsets.
  - Vitest covers the output buffer (appending, the dropped marker, trimming at a line start) and the run state text.
  - By hand in the app (a broken crate):
    - Run Build Task while restricted shows "this folder is restricted; trust it to run its tools".
    - After trusting, the same command shows the failed run with Cargo's output.
    - Problems (1) lists `src/main.rs:2:18 mismatched types`, and clicking it puts the caret at Ln 2, Col 18.

### Task editor

- **Same rules as the egui editor.** **+ Command…**, **Edit…** and **Configure Tasks** open an editor for:
  - a custom command: name, kind, program, arguments one per line passed exactly as written with no shell, folder and environment;
  - a discovered task: its name, extra arguments, folder and environment (its command stays the provider's).

  The core checks the result (`save_task`, `remove_task`, `task_draft`): a name and program are required, there are no NUL characters, arguments and variables are bounded, and the folder must be inside the workspace. Custom commands last for the session, as in the egui app.
- **Secrets stay in the host.** A variable marked secret is sent to the page by name only. Its field shows "unchanged", and saving without a new value keeps the stored one.
- **Tests.**
  - In `src-tauri/tests/tasks.rs`, a new `sh -c` command with a working folder and a secret variable is created. The draft read back has no secret value. It is renamed and saved back with the secret untouched, then run, and prints both values.
  - A folder outside the workspace, an empty program, and a new secret without a value are refused.
  - A Cargo task keeps its command when the draft claims another program, and stores its extra arguments. It cannot be removed, while the custom command can.
  - Vitest covers argument lines.
  - By hand in the app, Configure Tasks with `echo` and an argument saved the task "say hi (run)" and selected it in the panel.

### Terminal

- **One emulator, in Rust.** The core's `ide-terminal` stays the only emulator: the pseudo-terminal, vt100 parsing, scrollback and input bounds, as in the egui app. The page draws the screen snapshot the core reports (`terminal_screen`: rows, cursor, size, scroll position, title, exit) and sends input. Raw program output never crosses the bridge, and the WebView adds no xterm.js.
  - Both apps behave the same.
  - No second parser needs bounding or securing.
  - No new npm dependency.
  - Limitation, as in the egui app: no colours or text attributes.
- **Input** is typed text from a hidden input element, so IME composition works, plus keys the core encodes the xterm way. Named keys and Ctrl/Alt chords are sent by physical letter (Ctrl+C interrupts), along with F1 to F12 and pastes (bracketed when the program asks). Ctrl+Shift chords stay with the workbench: the palette, and Ctrl+Shift+C to copy a selection. The core refuses input that is too large or that the program has not read yet, and the page shows the reason.
- **Size and scrolling.** The panel measures a character cell and resizes the terminal (`terminal_resize`, bounded to 500×1000 cells) when the panel changes. The wheel scrolls back through the core's scrollback, and typing returns to the live screen.
- **Events.** `terminalsChanged` covers a terminal that opens, closes or exits. `terminalChanged` (coalesced per terminal) is sent when the core's screen version moves.
  - `ide-terminal` now counts screen versions (output, resize, scroll).
  - It wakes through a small per-terminal thread: at most every 16 ms while output is busy, and always once after the last output. Before, a burst that ended within 16 ms of a wake was not announced until the next output. The egui app redraws on its own, so it did not show this.
- **Trust** is the core's rule. A terminal opens only in a trusted folder. Restricting the folder or opening another closes every terminal, and closing one kills its program and everything that program started.
- **Tests.**
  - `src-tauri/tests/terminal.rs` (Unix) covers:
    - A restricted folder refuses to open a terminal, and bad sizes are refused.
    - Typed commands run in the folder.
    - A ten-line burst with 3 ms gaps is fully drawn on the screen read after the last `terminalChanged`.
    - Ctrl+C interrupts `sleep 30`.
    - A paste plus Enter runs.
    - A resize reaches the program (`stty size` prints `10 40`).
    - Scrolling back hides the cursor, and typing returns to the live screen.
    - 1 MiB of input is refused.
    - Closing forgets the terminal.
    - An exited shell is listed with code 3.
    - Restricting the folder closes the rest.
  - Vitest covers key mapping and cell fitting.
  - By hand in the app: New Terminal fitted the panel (8×110). `echo hello from $((6*7)) && ls` printed `hello from 42`, Ctrl+C stopped `sleep 30`, and Up recalled the last command.

### Debugger

- **Owner.** The core's debug session stays the owner. It decides trust, the launch plan from the language provider, the suspend generation, the bounds on frames, open nodes and the console, and the predictions. The session host (`session-host/src/debug.rs`) passes its state across, with ids and references as decimal strings. One `debugChanged` event is sent when a fingerprint of that state moves, including every opened node.
- **Commands.** `debug_targets` lists the active Python file of its project and the executables of finished builds, as in the egui app. The other commands are:
  - `debug_start`, which checks that the project or build output exists;
  - `debug_action` (continue, pause, step over/in/out, stop, more frames);
  - `debug_select_frame`, plus `debug_expand`, `debug_collapse` and `debug_children` for the variables tree;
  - watches, of at most 1 KiB, evaluated only on request because evaluating runs code;
  - `set_prediction`, globally or for the paused file's language;
  - `debug_state`.
- **Run and Debug view.** It sits in the activity bar and has:
  - a target picker;
  - controls, with F5, Shift+F5, F10, F11, Shift+F11 and F9 from the core's key bindings;
  - the session state, the exception, and a warning when the file differs from what is running;
  - the prediction switches and status, with the evidence as a tooltip;
  - the call stack, a variables tree (getters are marked), watches and the debug console.
  
  The stack and variables are shown only while the session is live. A new stop opens its file at the paused line.
- **Editor marks** (`src/editor/debugView.ts`). These show the paused line, prediction notes at line ends ("predicted: c = 16", one widget per line), lines predicted not to run, the predicted next line, and a certain failure. Lines are the core's, drawn by number like breakpoints. Every note says "predicted" or "prediction stops", so the meaning never rests on colour.
- **Tests.**
  - `src-tauri/tests/acceptance.rs` (opt-in, CI real-toolchains job) now follows the egui acceptance for each language. A test changed to fail is reported once and navigates to its source. Restored, the tests pass. The program builds. At breakpoints in `main`, `classify` and `divide`:
    - the predictions say why they stop at a call;
    - the return of 5 and `c = 16` are predicted;
    - a division by zero is predicted;
    - Locals show `a = 9`;
    - a watch evaluates to 9;
    - selecting the caller frame moves the position and not the suspend generation;
    - stepping never runs the line predicted not to run;
    - turning prediction off for the language shows "off";
    - the program then fails as predicted, and Stop ends the session and hides the prediction.
  - Rust passes locally with lldb-dap 18 (7.8 s). Python passes up to debugging, which needs debugpy; it could not be installed in this container, so Python and C# debugging run in CI only.
  - `src-tauri/tests/debug.rs` (every push, no adapter): targets come from discovery; an untrusted folder refuses to start; unknown projects, build runs and paths outside the folder are refused; malformed ids, empty or oversized watches and unknown languages are refused; prediction settings switch.
  - Vitest covers marks, decorations and their bounds, F5's choice and the wording.
  - By hand in the app (Rust fixture): build, F9 on `classify`, F5. It paused at line 8 with "predicted: c = 16", "predicted: condition true" and "predicted return: 5", and Locals showed `a = 9`, `b = 2`. F10 moved to line 9 and showed `c = 16`. Shift+F5 ended the session.

### 010 done

Task 010 is complete. Its parts:

- Tasks: discovery, run and cancel, bounded output read in chunks, problems and test results that navigate, toolchains, and the task editor, which never sends secret values to the page.
- Terminals: the core's vt100 emulator is the only one, with bounded input, resize, scrollback, Ctrl+C and close.
- The debugger: launch from discovered programs or build output, breakpoints, stepping, frames, variables, watches and predictions. The core's suspend-generation checks are unchanged.

Extended CI run 47986406059 on `60325b0` passed. That includes the session-host acceptance for C#, Python and Rust (3 passed in 24.8 s), so debugging with netcoredbg and debugpy is verified there.

Shutdown is the core's: closing or switching the folder, or losing trust, ends tasks, terminals and the debug session. The egui app is unchanged.

## 011 — AI and extensions

### One AI session for both apps

`ide_core::ai_session` now holds the AI orchestration that lived in the egui panels: the chat and its history, previews held by id with their sealed request, inline suggestions and their opt-in, debugger sharing, and the agent with its tools. It has no UI types. The egui app uses it unchanged in behaviour: its AI and agent UI tests and the desktop acceptance test pass.

### AI over the bridge

- **Owner.** The session host (`session-host/src/ai.rs`) owns the session. The page reads a bounded state (`ai_state`): setup, turns, attachments, status, usage, the open preview, the inline and debugger permissions, and the agent's step, progress and activity. It never holds provider settings, keys or URLs beyond the destination text. `aiChanged` announces changes; the owner's run loop wakes for streamed answers and the inline typing pause.
- **Approvals are native.** The page asks the host to prepare a request and shows the exact preview (destination, history, redactions, body). `ai_send` then shows a native confirmation naming the destination and the files, and sends the sealed request under that id; the page never sends text of its own and never contacts a provider. The inline opt-in, debugger sharing, and the agent's plan and task approvals are native confirmations too. Unattended runs refuse them.
- **Edits are reviewed.** Edit answers and agent proposals open the existing review dialog; nothing changes until it is applied, and the agent learns the outcome.
- **Inline suggestions** are asked by the core after a typing pause, only where the folder opted in, or with AI: Inline Suggestion. The editor draws the suggestion as ghost text while it still matches the replica's revision and caret (`src/editor/inline.ts`). Tab inserts it through the core as one undoable change, and Escape drops it.
- **Views.** An AI view in the activity bar has Chat (ask or propose edits, attachments, Cancel, Retry, Clear, turning AI off and on) and Agent tabs. The core's `ai.*` commands run from the palette, including the debugger commands, which ask for the debugger-sharing consent first.

### Extensions and profile

`extensions_state` lists installed extensions with their state and the active profile; `set_extension_enabled` persists the choice and rebuilds the contributions, as the egui Extensions dialog does. Manage Extensions opens the same list with switches. The profile name is in the status bar.

### Tests

- `src-tauri/tests/ai.rs` uses a loopback OpenAI-compatible fake provider:
  - without a provider the state explains the setup;
  - chat sends nothing before approval, only the open preview's id sends, the answer streams, cancel stops it, attaching is refused while folder sharing is denied, and the state holds no provider settings;
  - an edit answer opens a review and changes the file only when applied;
  - inline suggestions need the opt-in and insert as one change;
  - the agent sends no workspace content before plan approval, its proposal is reviewed and applied, and it finishes.
- `src-tauri/tests/extensions.rs`: listing, toggling, persistence, command changes, and refusal of unknown or oversized ids.
- Vitest covers ghost placement against unconfirmed edits and caret moves, and the command mapping.
- By hand in the app with a fake provider: AI: Explain Selection showed the preview, the native dialog named the destination and `main.rs`, and the answer streamed in; nothing was sent before. The inline opt-in dialog, then the ghost text, then Tab inserted it with the caret after it. Manage Extensions listed the built-in and user extensions.

### 011 done

Task 011 is complete: the AI orchestration is a UI-free core session used by both apps; chat, edits, inline suggestions, debugger sharing and the agent work over the bridge with native approvals and sealed requests sent by id; extension management and the profile match the egui app. Deep CI run 47991632794 on `52f1a31` passed, including the WebView window checks on Linux. The egui app's AI tests pass unchanged.

## 012 — Platforms, accessibility and security

### IPC fuzzing

`src-tauri/tests/ipc_fuzz.rs` builds the real app (`app::build`, the same handlers, capability and ACL) on Tauri's mock runtime with a folder and an open document, and sends every command in the contract malformed and hostile payloads. The argument fields come from the generated contract, which the drift test keeps equal to the Rust types. Cases:

- wrong shapes for the argument object (missing, null, array, string, number);
- unknown fields, including an injected one next to valid fields;
- each field missing in turn;
- a stale session generation;
- each field set to hostile values: empty, negative and overflowing decimal ids, exponents, padding, NUL, bidi override and non-characters, URL-encoded `..`, a 2 MiB string, negative, fractional, huge and extreme numbers, booleans, objects, arrays, and arrays nested 200 deep;
- random combinations from a fixed seed, so a failure reproduces.

Every request must be answered within 20 s with a typed refusal or Tauri's own argument error, and arguments that parse with a stale generation must get `staleSession`. Commands outside the contract (a plugin command, an unknown name) are refused. Afterwards `hello` and `list_files` still work. `quit` gets only malformed payloads, since valid ones end the process. Result: 5,515 payloads, all answered, 5,075 refused, in 2.6 s.

### Accessibility audit

`src/perf/a11y.ts` audits the rendered workbench for what assistive technology needs from the DOM: an accessible name for every visible control, named and modal dialogs, `aria-selected` on tabs, unique ids, no positive `tabindex`, hidden or named SVG, named landmarks where there are several of a kind, and editors exposed as multi-line textboxes. It runs in two places:

- In the bridge self-test (`--selftest`), in the engine actually running: WebKitGTK here and in Linux CI, and WebView2 and WKWebView in the macOS and Windows CI jobs. It passes in WebKitGTK.
- In `scripts/a11y-browser.mjs` (Chromium, Playwright from the machine), which mounts the real workbench on an in-memory host (`a11y/harness.tsx`) and opens the explorer and editor, search, Run and Debug, AI chat and agent, the command palette and the Extensions dialog.

The first run found the command palette and quick open inputs without a name and four dialogs without `aria-modal`; both are fixed, and all seven views now pass. This is a DOM-level check, not a screen reader run.

### Dependency audit and third-party notices

- **Cargo.** `cargo deny` with the repository policy (`deny.toml`) now also checks the WebView app's two workspaces (`--manifest-path apps/desktop-web/src-tauri/Cargo.toml` and `session-host`), in CI's dependency job. Advisories, bans and sources pass. Licences pass once the four MPL-2.0 crates of Servo's CSS parsing (used unmodified through `tauri-utils`, already recorded in [dependencies](../development/dependencies.md)) are listed as per-crate exceptions, like `option-ext`.
- **npm.** `npm audit` reports 0 vulnerabilities, with and without dev dependencies; CI runs it at moderate level.
- **Notices.** `scripts/notices.py` lists every third-party package that ships: 442 crates reachable through normal dependencies on any target, plus 18 bundled npm packages. For each it gives the licence, the source and the licence and notice files the package carries; identical texts are printed once. `--check` fails on an undeclared licence or one outside the policy; today there are none. 38 crates carry no licence file, so their declared SPDX licence applies. CI uploads the generated file (about 800 KiB) as an artifact; shipping it inside the installers belongs to packaging (014).

### Platform runs

CI's `web-other-platforms` job (deep and extended tiers) builds and runs the WebView app on GitHub's macOS and Windows runners; the Linux job runs the same checks plus the X11 window checks as the unprivileged runner user. All of it runs in a real window on a virtual display or a runner desktop, not on owned hardware.

| Check | Linux (WebKitGTK) | macOS (WKWebView) | Windows (WebView2) |
|---|---|---|---|
| Rust tests incl. IPC fuzzing | Pass | Pass | Pass |
| Bridge self-test (startup, documents, a11y audit) | Pass | Pass | Pass |
| Engine checks: clipboard API, IME events, bidi, graphemes, fonts, CSP (41) | 41/41 | 41/41 | 41/41 |
| Real keyboard input, IME commit path, folder chooser (X11) | Pass | — | — |
| Platform accessibility tree | AT-SPI, 39 nodes | Not run (needs an accessibility grant) | UI Automation, 67 nodes |
| Shutdown and process cleanup (descendants seen, all gone) | Pass (WebKit web, network, bwrap) | Pass (WebKit content, networking) | Pass (7 msedgewebview2) |

**Shutdown and process cleanup.** `scripts/cleanup_check.py` runs the app until it exits by itself, records every descendant process it sees (on macOS also every `com.apple.WebKit.*` service that started during the run, since those belong to launchd), and fails on a non-zero exit, on any recorded process still alive 10 s later, or if the listing never showed the app itself.

**Fixed by these runs.** Save As returned `sub\b.rs` on Windows; every document path on the wire now uses `/`. Two drift tests compared CRLF checkouts byte for byte. Windows needed an `.ico` resource. macOS shortcuts now show Cmd. Native confirmations and the folder chooser exist on macOS and Windows (`rfd`), with Cancel first and default, as on Linux.

:::warning[Not verified]

- **Interactive native dialogs on macOS and Windows.** They compile and are wired, but no run clicked them; unattended modes never show them.
- **DPI scaling.** Every run was at scale 1; no HiDPI or mixed-DPI display was available.
- **Real input methods.** Composition is tested with synthetic events in every engine and through XIM commit on Linux; no IBus, macOS or Windows IME was driven.
- **Screen readers.** The trees above are what Orca and Narrator read; no screen reader was run, and macOS VoiceOver was not checked.
- **Real keyboard input and clipboard on macOS and Windows** beyond the in-page checks.

These need a person with the hardware; the steps are in [manual platform checks](../development/native-benchmarks.md#manual-platform-checks).

:::

### 012 done

Task 012 is complete: the WebView app builds, passes its Rust tests (including IPC fuzzing), the bridge self-test, the 41 engine checks and the shutdown check on Linux, macOS and Windows runners, and its accessibility tree reads correctly through AT-SPI and UI Automation. Dependencies pass `cargo deny` and `npm audit`, and the notices file is generated in CI. Deep CI run 48036796296 on `08d1787` passed. What still needs hardware and a person is listed above.

## 013 — Performance and parity

**Result: the WebView workbench now does everything the egui app does, and more, but on this VM it is still slower and uses more memory.** Startup takes about three times as long. Memory is more than twice as high. Most interactive steps take three to ten times longer. Very long lines are its weakest case. It is ahead on streamed AI answers and terminal floods, and it has features egui lacks: multi-cursor editing, folding, split views, a side-by-side diff, guides and rainbow brackets, an accessible editor and native dialogs. Since 004G its own numbers have improved a lot (startup, idle memory, idle CPU and typing latency are roughly halved or better). Every number is advisory and comes from one VM without a GPU.

### Method

- **Machine.** The 004G VM: 4 vCPU Intel Xeon @ 2.10 GHz, 16 GB, kernel 6.18, Xvfb with llvmpipe (no GPU), WebKitGTK 2.52.6, default renderer policy (`--renderer auto`, so software compositing here), sandbox on. Release builds of both apps from the same tree (`6e144de` plus this task's changes).
- **Workloads.** `scripts/workloads.py` generates one folder, starts a local fake AI provider and runs each workload in a fresh process with a fresh configuration, three times per app. Both apps implement the same scripts: `src/perf/workloads.ts` (WebView) and `apps/desktop/src/perf_workloads.rs` (egui), selected with `--perf-workload NAME`. A unit test keeps the two lists equal.
- **What a step measures.** The time from an action to the first frame that is produced after its result is in the view. In the WebView that is the second animation frame after the result reached CodeMirror or the DOM. In egui it is the start of the frame after the one that drew the result. Neither is input-to-photon latency. WebKit's timers have 1 ms resolution.
- **Memory and CPU** come from `/proc` for the whole process tree (PSS; WebKit's web and network processes and the sandbox included). The driver samples them at the app's `progress` marks.
- **Approvals are real.** The AI request leaves only after the confirmation: the WebView app's native dialog answered with Alt+S, and egui's preview Send button clicked with the mouse. The `--perf-workload` mode is not unattended, so dialogs are shown.
- **Language server.** The repository's fake server stands in for rust-analyzer, in a trusted folder, with a profile that stops idle servers after 5 s.
- **Baseline.** `scripts/compare.py --runs 5` re-ran 004G's startup, idle and typing measurements on the same builds.

Raw results: [phase-2-5-013-runs.json](data/phase-2-5-013-runs.json).

### Workloads

Medians over three runs of each run's median and p95, in milliseconds.

| Workload | egui | WebView | Notes |
|---|---|---|---|
| Open 50 documents, per open | 24 / 30 | 124 / 167 | PSS after: 122 vs 479 MiB |
| Switch tabs across 50 open documents | 11 / 14 | 58 / 74 | All tabs stay mounted in the WebView |
| Scroll a 900 KB Rust file, 40 lines per step | 10 / 12 | 43 / 83 | The WebView also draws guides and rainbow brackets; egui draws neither |
| Open a 10 MB file | 75 | 313 | |
| Type at the end of the 10 MB file | 13 / 16 | 32 / 33 | |
| Open one 1 MB line | 22 | 266 | |
| Type at the end of the 1 MB line | 9 / 13 | 120 / 191 | CodeMirror re-measures the line on every edit |
| Split the 900 KB file; type with both views shown | — | 58; 73 / 106 | egui has one view per document |
| Terminal: `seq 1 200000` until the last line shows | 383 | 313 | Frame p95 during the flood: egui 51 ms, WebView 16 ms |
| AI: request received to the whole streamed answer shown (about 2,000 chunks, 57 KB) | 536 | 230 | CPU during the answer: egui 3.0 s, WebView 0.7 s |
| Language server: open to first diagnostic | 59 | 81 | |
| Language server: edit to its new diagnostic | 18 / 20 | 145 / 146 | 100 ms of this is the workbench's diagnostics coalescing timer |
| Language server stopped 12 s after its file closed | Yes | Yes | One server before, none after, in every run |
| Two windows on two folders, PSS of both | 154 MiB | 359 MiB | 1 process each vs 5 each |

### Baseline against 004G

| Metric | egui now (004G) | WebView now (004G, default renderer) |
|---|---|---|
| Startup, empty folder | 192 ms (119) | 409 ms (816) |
| Startup, small file | 172 ms (132) | 522 ms (918) |
| Startup, 1 MB / 10 MB file | 144 / 159 ms (112 / 120) | 545 / 684 ms (941 / 1047) |
| Idle PSS, small file | 105 MiB (103) | 252 MiB (358) |
| Idle CPU over 10 s | 0.00 s (0.00) | 0.24 s (2.50) |
| Typing in 100 KB / 900 KB Rust, to next frame, median / p95 | frame CPU 2.1 / 2.8 and 2.2 / 4.3 ms | 17 / 26 and 20 / 28 ms (42 / 53, 43 / 53) |

The WebView gains come from the review follow-ups: the renderer policy picks software compositing when there is no GPU, and diagnostics load lazily. egui's startup is 30–60 ms slower than in 004G; the cause was not investigated.

Against the advisory targets (idle under 150 MiB, about 200 at first; warm startup under 300 ms; input p95 under 25 ms; near-zero idle CPU), egui meets all of them on this VM. The WebView meets none yet. It is close on typing p95 (26–28 ms) and idle CPU (2.4 % of one core).

### What the runs found

- **Diagnostics wait 100 ms in the WebView.** The workbench coalesces `diagnosticsChanged` events with a 100 ms timer (`App.tsx`). Showing the first change at once and coalescing only the rest would remove most of the difference with egui.
- **Long lines are slow in CodeMirror.** Typing into a 1 MB line takes 120 ms per key, and opening it 266 ms. egui lays out only the visible part of the line.
- **egui re-lays out a growing AI answer every frame.** Streaming a 57 KB answer costs egui 3 s of CPU and makes it twice as slow as the WebView.
- **egui's frames stutter during a terminal flood** (p95 51 ms). The WebView stays at 16 ms.
- **Memory grows with open documents in the WebView**, about 5 MiB per small open document, against under 0.5 MiB in egui, because every tab keeps a mounted CodeMirror view.

### Functional parity

| Area | egui | WebView |
|---|---|---|
| Files: open, save, Save As, reload, close, recovery, external changes | Yes | Yes |
| Explorer and file operations, quick open, find in files, go to line | Yes | Yes |
| Typing conveniences, find and replace | Yes | Yes (same core rules, checked by parity vectors) |
| Multi-cursor editing, folding | No (the core supports several ranges) | Yes |
| Language features: diagnostics, completion, hover, signature, definition, references, code actions with review | Yes | Yes |
| Several views of one document (split) | No | Yes |
| Compare with saved | Summary of the first difference | Side-by-side diff |
| Themes, provider decorations, breakpoints, ghost text | Yes | Yes |
| Indentation guides, rainbow brackets | No | Yes |
| Tasks, task editor, terminals, debugger and predictions | Yes | Yes |
| AI chat, edits, inline suggestions, agent, debugger sharing | Yes | Yes, approvals in native dialogs |
| Extensions and profile | Yes | Yes |
| Trust and sharing confirmations | In-app modal | Native OS dialog |
| Accessibility tree | AccessKit for widgets; the editor text is not exposed (backlog P0-4) | AT-SPI and UI Automation, including the editor text, checked in CI |
| macOS and Windows | Real toolchains verified in CI | Tests, self-test, engine checks and shutdown verified in CI |
| Icon themes, terminal colours | No | No |

The two apps share the core for everything except drawing, so behaviour matches wherever both have a feature. The WebView app is ahead on presentation features. egui is ahead only on resource use.

### Recommendation for the review

The migration has reached functional parity, so 014 is now a performance and platform decision, not a feature decision. Based on these results, the recommendation is not to make the WebView frontend the default yet. First:

1. Fix the three hotspots found here: diagnostics latency, long-line editing, and the per-tab memory of mounted views (for example, unmount hidden tabs).
2. Measure on real hardware with a GPU on all three platforms, following [native benchmarks](../development/native-benchmarks.md). This VM's software rendering is the worst case for WebKit.
3. Run the manual platform checks (dialogs, DPI, IME, screen readers).

Keep egui as the default and fallback until then. The decision belongs to the owner.

### 013 done

Task 013 is complete: both apps run the same workload matrix, the baseline was re-measured, and the parity matrix and recommendation above are ready for the final architectural and feature-parity review. Deep CI run 48052083495 on `5094d87` passed on Linux, macOS and Windows. Migration work stops here. Task 014 (default frontend, retiring egui) needs separate approval.

## 014: closed as superseded

On 2026-12-10 the owner closed task 014 (final integration and hand-over) as superseded. The parts of it that were done: the WebView workbench became the default frontend in documentation and builds ([ADR 0029](../adr/0029-frontend-roles-after-phase-2-5h.md)), and the Phase 3 hand-over happened through the Phase 3 queue. The part that will not be done: retiring egui. Under [ADR 0044](../adr/0044-native-workbench-and-editor.md) egui is the initial toolkit of the native workbench. The WebView workbench stays the production default until the owner approves the switch described in the [native frontend migration specification](./native-frontend-migration.md).
