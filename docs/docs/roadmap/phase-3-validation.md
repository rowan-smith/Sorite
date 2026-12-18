---
title: Phase 3 validation
---

# Phase 3 validation

:::info[In progress]

Baseline `77b2f9398066446c4978b8052d33bad625fdb9dc`. See [Phase 3 requirements](./phase-3.md). A task is marked done only with the evidence in its section below.

:::

| Task | Scope | Status |
|---|---|---|
| 001 | Phase 2 and 2.5 handoff review | Done (no open P0; P1 findings listed) |
| 002 | Multi-root workspace ownership and trust | Done (limits listed) |
| 003 | Shared filesystem monitoring, exclusions and incremental search | Done (limits listed) |
| 004 | Local history and extended document transactions | Done (limits listed) |
| 005 | Versioned capability, schema and command contracts | Done (limits listed; awaiting review) |
| 006 | Version control foundation; Git discovery, status and ignore integration | Done (limits listed) |
| 007 | Shared diffs and change decorations; Git staging | Done (limits listed) |
| 008 | VCS operation framework; Git repository and branch operations | Done (limits listed) |
| 009 | Shared history and annotations; Git commit graph | Done (limits listed) |
| 010 | Shared three-way merge; Git submodules and worktrees | Done (limits listed; checkpoint review recorded) |
| 011 | Desktop shell, shared commands, editor groups and docking | Done (limits listed) |
| 012 | Advanced semantic intelligence, refactoring and inspections | Done |
| 013 | Supporting files, shared schemas and EditorConfig | Done (limits listed) |
| 013A | Shared toolchain model, discovery and launch environment | Done (limits listed) |
| 013B | Project requirement detection and version resolution | Done (limits listed) |
| 013C | Sorite-managed tool installations with verified acquisition | Done (limits listed; owner decisions open) |
| 013D | Development-environment settings and migration of existing providers | Done (limits listed) |
| 013E | Language compatibility matrices and toolchain checkpoint | Done; checkpoint approved by the owner 2026-12-10 |
| P0 fix | Windows console windows and background launch storms | Fixed; check on Windows hardware open |
| WSL fix | .NET, C# server and WebView issues found under WSL2/WSLg | Partly fixed; causes confirmed separately from hypotheses; owner details awaited |
| 014 | Java bundled vertical slice | Done (limits listed) |
| 015 | JavaScript and TypeScript bundled vertical slice | Done (limits listed) |
| 016 | C and C++ bundled vertical slice | Done (limits listed) |
| 017 | Rust, .NET and Python integration improvements | Done (limits listed; later packages named) |
| 018 | Persistent run/debug profiles and global execution toolbar | Done in the core (limits listed; UI after UI-008); approved 2026-12-11 |
| 019 | Advanced shared debugger | Done (limits listed); approved 2026-12-11 |
| 020 | Predictive debugging across six ecosystems | Done (limits listed) |
| 021 | Shared compiled artifact inspection and virtual documents | Done (limits listed) |
| 022 | .NET IL viewer and C# decompiler | Done (limits listed) |
| 023 | Java bytecode viewer and Java decompiler | Done (limits listed) |
| 024 | Rust and C/C++ assembly, disassembly and IR | Done (limits listed) |
| 025 | Python bytecode and generated JavaScript viewers | Done (limits listed); checkpoint approved 2026-12-12 with one recorded verification exception |
| 026 | Shared test discovery and explorer | Done (limits listed); approved at the 030 checkpoint |
| 027 | Coverage and opt-in continuous testing | Done (limits listed); approved at the 030 checkpoint |
| 028 | Dependency discovery, manifest/lockfile navigation and graphs | Done (limits listed); approved at the 030 checkpoint |
| 029 | Package management, version browsing and vulnerability information | Done (limits listed); ADR 0086 approved 2026-12-15 |
| 030 | IDE resource monitor and service controls | Done; checkpoint approved 2026-12-15 |
| 031 | Shared profiling, flame graphs and benchmark infrastructure | Done; ADR 0088 approved 2026-12-15 |
| 032 | .NET and JVM profiling | Done (P2 deferrals approved); approved at the 035 checkpoint |
| 033 | Rust, C/C++, Python and JS/TS profiling | Done; approved at the 035 checkpoint |
| 034 | HTTP development client and documentation viewer | Done; approved at the 035 checkpoint |
| 035 | Welcome, recent projects, context menus and desktop maturity | Done; checkpoint approved 2026-12-15 |
| 036 | AI context, tools and workflow expansion | Accepted 2026-12-16 |
| 037 | Hosted Git integration and outstanding advanced features | Accepted 2026-12-16 ([037](#037-decision)) |
| 038 | Distribution, branded splash and first launch | Accepted 2026-12-16 with an intermediate verification exception ([038](#038-decision)) |
| 039 | Independent final acceptance and advisory performance assessment | Done: accepted by the owner 2026-12-18, revision `29b47db9` ([acceptance trace](./phase-3-acceptance.md#owner-final-acceptance)) |

## Evidence log

For each task add a heading with ID and commit subject/SHA, changed paths, requirement coverage, tests and exact commands/results, environment and tool versions, discovered fixes, known limitations, unverified cases, blockers and owner-approved deferrals. Update the status table only after applicable acceptance. Do not record secrets or raw logs.

## 001 — Phase 2 and 2.5 handoff review

Commit `phase3(001): reconcile Phase 2/2.5 handoff and bound bridge request memory`. Review of `77b2f93` plus the queue commit `6c8ca50`, by source inspection and the checks below. Findings come from static review and tests in this container, not from reproduced attacks.

**Changed:** `apps/desktop-web/session-host/src/{owner,documents}.rs`, `apps/desktop-web/src-tauri/src/app.rs`, `apps/desktop-web/src-tauri/tests/{owner,ipc_fuzz}.rs`, `docs/docs/architecture/desktop-web.md`, `docs/docs/adr/0013-bounded-transports.md`, `docs/docs/roadmap/limitations.md`, this page.

### Frontend handoff and task 014

ADR 0029 stands: the WebView workbench is the development and production default, egui is a buildable fallback with no new UI features, and no other framework migration is planned. The default-selection and documentation part of Phase 2.5 task 014 was done under ADR 0029 on 2026-12-09. Its remaining parts (CI and build-instruction changes for a retired frontend, egui retirement, the Phase 2.5 handoff note) are still gated by separate approval. Phase 3 needs none of them: every Phase 3 UI task builds on `apps/desktop-web`, which is already the default. `next-impl/014-integration-handoff.md` is unchanged. **No technical blocker; no owner decision is required to continue.**

### Audit findings

| Area | Finding | Disposition | Evidence |
|---|---|---|---|
| Transport aggregate memory | **Confirmed.** Edits waiting for the owner were limited per request (16 MiB of inserted text) and by queue slots (256), not in total: a page could hold about 4 GiB in queued `sync_document` arguments. Other commands had no request size limit before their own validation, which runs on the owner thread, so an oversized string argument would wait in the queue (found by inspection). | **Fixed (P0, resource safety).** Per-request size limit in the Tauri invoke handler before any command runs; 64 MiB budget across queued edits with exactly-once release (`PayloadPermit`). | `queued_payload_bytes_are_bounded_and_released_once`, `oversized_requests_are_refused_before_their_command_runs` (new; they exercise APIs added by the fix) |
| Process startup and thread failures | **Confirmed (P1).** A panic on the session owner thread ended it silently: the page saw every request fail with `sessionEnded` and kept retrying, with no message. | **Fixed.** The owner catches the panic, sends one error notice, shuts down child processes and ends; it never runs another job on possibly broken state. Recovery records survive (a stopping session never removes them). | `owner_panic_ends_the_session_with_a_notice` |
| Owner thread start | `OwnerHandle::start` panics if the OS refuses a new thread. | Accepted (P2): fatal at startup with no session to save. | Inspection |
| Exactly-once completion, wake-ups, cancellation | Replies are one-shot; a dropped job answers `sessionEnded`; cancelled opens are answered once and closed unless still used; waker drops are safe because a full queue already wakes the owner. | No defect found. | `owner.rs` tests, `cancel_request`/`finish_opens` inspection, `async_core` tests |
| Revisions and stale results | Decimal-string revisions, base checks, duplicate transactions, stale definition/reload/open rejection. | No defect found. | `replica.rs`, `async_core.rs`, `typing_vectors.rs`, Vitest `sync.test.ts` |
| Safe saves | Handle-anchored folder, exclusive temporary file, exchange-and-verify, rollback that never deletes an unknown version, metadata and owner kept, symlink and non-regular refusal. | No new defect. Known residuals stay: ACLs and extended attributes are not copied, hard links are split, Windows publishes by checked rename (not compare-and-swap). | `fsio.rs` unit tests (concurrent writer, rollback, exchange), [hardening 002](./phase-2-hardening.md#002--save-publication-and-rollback-integrity) |
| Trust and nested permissions | Scope checks for servers, tasks, debugger, terminal and AI sharing; aliases refused at launch. | No defect found. Multi-root ownership is task 002. | `nested_trust.rs`, `hardening_acceptance.rs` (3/3 pinned to one CPU) |
| Windows containment, escaped descendants, PTY cleanup | Unix process groups with zombie-guarded kill; Windows job objects; terminals remove leftover jobs. | Accepted, documented limits: a Windows grandchild started before job assignment can escape (fix needs `unsafe` suspended start); Unix daemons that leave the group survive; macOS terminal jobs that leave the group and ignore hang-up survive. Windows and macOS run in CI only. | `supervisor.rs`, `pty.rs` (31/31, three runs pinned to one CPU) |
| Debugger snapshots | AI snapshot labelled as observed and marked stale on resume and stop; revocation ends the session. | No defect found. | `debugger.rs`, `sessions.rs` |
| AI transport abort and secrets | Cancel closes stalled streams; bounded response time; redirects refused; secrets scrubbed from errors. | No defect found. | `ide-ai/tests/transport.rs` |
| Owner-thread bridge | Handlers never hold the session; generation check first; bounded queue answers `busy`. | No defect beyond the two fixed above. | `owner.rs`, `ipc_fuzz.rs` |
| Hidden panel and cache lifecycle | At most four live editor views; parked views keep text, selection, folds, breakpoints and scroll; no idle timers or bridge traffic (2.5H). | No defect found. Panel registration and hidden-panel subscriptions are task 011. | Vitest `lifecycle.test.ts`, [H03](./phase-2-5h.md#h03--editor-lifecycle-and-memory), [H08](./phase-2-5h.md#h08--idle-cpu-background-work-and-reclamation) |
| Stale documentation | The known-limitations page still described the egui editor as the product (one caret, no IME preview, boxes for CJK, no screen reader text). | **Fixed.** Rewritten for the WebView default, with the egui limits kept in their own list. | `limitations.md` |
| Flaky and native tests | No flaky result in three repeated runs pinned to one CPU (process, terminal, acceptance, owner and IPC fuzz tests). Native-hardware validation is still outstanding (below). | Accepted. | Commands below |
| Dependency automation | GitHub's dependency updates for the record-only `hosts/tauri2-servo` workspace fail on every run (glib, rsa, cookie on 2026-12-08). | Owner decision (P2), not blocking: exclude that workspace from security updates or remove the record-only host. | Actions runs 48150464274, 48150464231, 48150462952 |

### WebView evaluation (no rewrite)

Accessibility, IME, shaping and fallbacks come from the platform web engine. On this VM, the 42 in-page checks pass (bidi caret motion, grapheme stepping over ZWJ emoji, CJK and emoji font fallback, composition events, accessible multi-line textbox, CSP) and the real-window keyboard check passes GTK Unicode pre-edit and commit. Docking and relocatable panels are not built yet (task 011). Measured costs are unchanged from [H10](./phase-2-5h.md#h10--report-and-recommendation): the new checks add one JSON walk per request (stops at the limit) and one atomic counter per edit; no performance claim is made.

### Commands (Linux x86_64 VM, 4 vCPU, Rust 1.97.0, Node 22.23.5, WebKitGTK 2.52.6, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace --locked --no-fail-fast` (baseline, before changes) | 565 passed, 0 failed, 24 ignored |
| `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` in `apps/desktop-web/src-tauri` | clean; all pass, including the three new tests |
| `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` in `apps/desktop-web/session-host` | clean |
| `npm ci`, `npm run check`, `npm test`, `npm run build` in `apps/desktop-web` | pass |
| `selftest.py`, `compat.py`, `input_check.py`, `keyboard_ime_check.py`, `sandbox_check.py --assert` (debug build, Xvfb, as root) | pass; 42/42; pass; pass; one web process isolated |
| `taskset -c 0` × 3: `ide-process` + `ide-terminal`; `hardening_acceptance`; `owner` + `ipc_fuzz` | all pass every run |
| `python3 -m unittest discover -s tools/ci` | pass |
| `npm run build` in `docs` | success |

Main CI on `77b2f93` passed (run 48150201953). Not run here: real language-tool suites (unchanged code), `cargo deny`, macOS and Windows (CI), unprivileged sandbox runs (CI `web-candidate` job), and any physical-machine check.

### Native validation still outstanding

No physical-machine result exists for either frontend. GPU compositing, WebView2, WKWebView, IME candidate windows, screen readers, DPI and multi-monitor behaviour, and the real language tools on macOS and Windows remain unverified. The [development builds](../development/web-dev-builds.md) and [native benchmark guide](../development/native-benchmarks.md) are the route; this needs the owner or a tester with hardware.

## 002 — Multi-root workspace ownership and trust

Commits `phase3(002): multi-root core: ordered roots, owner routing, per-root permissions, saved workspaces` (`b572865`) and `phase3(002): multi-root workspaces in the bridge and the WebView workbench`. Design: proposed [ADR 0030](../adr/0030-multi-root-workspaces.md).

**Changed:** `crates/ide-core/src/{roots.rs (new), workspace, session, background, tasks, terminals, debug, fileops, transaction, semantics, recovery, toolchains, search, ai_host, lib}.rs`, `crates/ide-core/tests/multi_root.rs` (new), `apps/desktop-web/session-host/src/{roots.rs (new), owner, files, diagnostics, navigation, ai, protocol, lib}.rs`, `apps/desktop-web/src-tauri/{src/app.rs, src/main.rs, src/contract.rs, src/lib.rs, build.rs, capabilities/main.json, permissions/autogenerated/*, tests/roots.rs (new)}`, `hosts/tauri3-wry/{capabilities/main.json, src/main.rs}`, `src/workbench/{roots.ts (new), App.tsx, Explorer.tsx, Prompts.tsx}`, `src/bridge/{host.ts, protocol.ts, generated/contract.ts}`, `tests/roots.test.ts` (new), `tools/ci/test-tiers.toml`, docs (ADR 0030, security, desktop-web bridge, limitations).

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Stable identities | `RootId` per open root, unique labels fixed while open, documents keyed by canonical path (one per file), project ids prefixed by label with several roots | `overlapping_aliased_and_unrelated_roots_have_one_owner_each` |
| Add, remove, reorder, saved definitions | `add_roots` and `open_workspace_definition` on a background job (one at a time, ≤ 64 roots); `remove_root`, `move_root`; `*.sorite-workspace` TOML (≤ 64 KiB, versioned, unknown fields refused, no trust stored) | `saved_workspaces_reopen_and_damaged_ones_change_nothing`, `definitions_round_trip_and_reject_damage`, host `saved_workspace_files_reopen_and_damaged_ones_change_nothing` |
| Canonical paths, overlap, links | Deepest canonical root owns a path; an alias of an open root is skipped; one document via link, `..` and direct path | `deepest_root_owns_a_path`, overlapping test |
| Per-root decisions and epochs | `Authorization` carries owner root and its epoch; a decision bumps only affected roots; nested deny refuses scopes that reach it | `no_root_runs_or_shares_on_another_roots_authority`, `revoking_one_root_stops_only_its_work`, existing `nested_trust` |
| Routing to the owner | Language servers, tasks, terminals, debugger, search, recovery, toolchains, project discovery and AI sharing use the owner root. Git does not exist yet (tasks 006–009 must use `owner_root`) | `projects_and_toolchain_choices_belong_to_their_root`, sharing assertions |
| Remove only the removed root's resources | Stops its services, tasks, terminals, debugger; cancels its listings and opens in flight; refuses while its documents have unsaved changes | `removing_a_root_cancels_only_its_work_even_in_flight`, host `removal_with_unsaved_changes_and_permissions_stay_per_folder` |
| Old single-folder settings | No migration needed: with one root, wire paths, project ids and toolchain keys are unchanged; every pre-existing test passes unchanged | 568 earlier workspace tests and 67 host tests still pass |
| Bridge and UI | Label-qualified wire paths with several roots and `documentRenamed` when that changes; six new commands with native folder/file dialogs and native grant confirmation per folder; Explorer lists folders with state badges and folder menus; status bar shows the active document's folder | host `several_folders_have_labelled_paths_and_documents_follow`, `unknown_root_ids_and_the_last_folder_are_refused`, `ipc_fuzz` (new commands included), Vitest `roots.test.ts`, real-window check below |

A defect found while testing and fixed: the IPC fuzz test removed the only folder through a valid request, leaving no workspace; removing the last folder is now refused (open another folder instead).

### Commands (Linux x86_64 VM, Rust 1.97.0, Node 22, WebKitGTK 2.52.6, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace --locked --no-fail-fast` | 574 passed, 0 failed, 24 ignored (568 before plus 6 new) |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean (egui fallback included) |
| `taskset -c 0 cargo test -p ide-core --test multi_root` × 3 | 6/6 each run |
| `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked --no-fail-fast` in `src-tauri` | clean; 71 passed, 0 failed, 3 ignored (real toolchains) |
| `cargo fmt --check`, clippy in `session-host` | clean |
| `npm run check`, `npm test`, `npm run build` | pass; 1036 tests |
| `selftest.py`, `compat.py` (debug build, Xvfb) | pass; 42/42 |
| Real window: `sorite-web both.sorite-workspace` | Explorer titled "both" lists `app` and `lib` with "restricted" badges; status bar "app: Restricted, Sharing on" |
| `python3 -m unittest discover -s tools/ci` | pass (`multi_root` classified fast) |
| `npm run build` in `docs` | success |

Not run here: native dialogs by hand (unattended runs refuse dialogs; covered by type checks and the existing dialog check pattern), macOS and Windows (CI), real language tools in a multi-root workspace.

### Limitations

- The AI agent's workspace tools and multi-file edit plans work in the first folder only; custom tasks without a project run in the first folder.
- Ownership on case-insensitive file systems relies on the platform's canonical paths; verified on Linux only.
- The egui fallback shows the first folder only (ADR 0029: no duplicate UI).
- Removing the last folder is refused; Open Folder replaces it.

## 003 — Shared filesystem monitoring, exclusions and incremental search

Commits `phase3(003): shared ignore service; scoped, streaming search over unsaved edits` (`edb1ab2`) and `phase3(003): shared file watcher and workspace symbol search`. Design: [Files, watching and search](../architecture/files-and-search.md), proposed [ADR 0031](../adr/0031-shared-watcher-and-ignore-service.md).

**Changed:** `crates/ide-core/src/{exclusions.rs, watch.rs, symbols.rs (new), workspace, search, session, semantics, roots, ai_tools, lib}.rs`, `crates/ide-core/tests/{exclusions, search_scope, watch (new), search, semantics}.rs`, `crates/ide-languages/src/lsp/semantic.rs` and the fake server, `apps/desktop/src/workflows.rs` (scope default only), `session-host/src/{search, files, editing, owner, contract}.rs`, `src-tauri/{src/app.rs, src/contract.rs, build.rs, capabilities, permissions, tests/search.rs, tests/language.rs}`, `hosts/tauri3-wry/capabilities/main.json`, `src/workbench/{QuickOpen, SearchView, Explorer, App}.tsx`, `src/bridge/*`, `tests/explorer.test.ts`, `deny.toml` (both), `tools/ci/test-tiers.toml`, lock files, docs.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| One bounded event service | `watch.rs`: one `notify` watcher; non-recursive watches on roots, `.git`, `.git/info`, open documents' folders, project folders and loaded Explorer folders; budgets 2048 native / 256 polled; 100 ms debounce; bounded queue (4096) and batch (8192 paths) | `subscriptions_respect_both_budgets`, `polling_budget_is_bounded_and_extra_folders_are_left_to_focus_checks` |
| Consumers: documents, folders, manifests, Git metadata, ignore files, EditorConfig, schemas | Batch refreshes folders (ids and expansion kept), checks changed documents (clean reload, dirty flagged), re-marks on rule changes, re-runs discovery on manifests, bumps Git and config versions for tasks 006 and 013 | `created_renamed_and_deleted_files_refresh_loaded_folders`, `documents_changed_outside_reload_when_clean_and_are_flagged_when_dirty`, `ignore_rule_changes_re_mark_the_tree_and_ignored_folders_are_polled` |
| Overflow and rescan; native plus fallback | Full queue, too many paths or lost events trigger a rescan; without a platform watcher everything is polled; a folder moving to polling is read once more | `an_overflowing_event_queue_becomes_one_rescan`, `without_a_platform_watcher_everything_is_polled` |
| No traversal of generated folders or external links | Ignored/excluded folders polled only while open, links leaving the workspace not watched; reads (`Access` events) ignored | `links_out_of_the_workspace_are_not_watched`, ignore test, discovery test (`languages`) |
| Root removal | Subscriptions follow roots | `removing_a_root_drops_its_subscriptions` |
| Repository-aware ignore service | `exclusions.rs` (first commit): nested `.gitignore`, `info/exclude`, global excludes, negation, escapes, whitespace, anchoring, `**`, case, excluded-parent limit, nested repos, worktrees, tracked status from the index; invalidated by watcher | `decisions_match_git_check_ignore` and three more compared with real `git check-ignore` |
| Separate Git ignore, tracked, indexing exclusion, AI privacy | Three answers per path, `Consumer` policies; AI sharing unchanged and separate | exclusions tests, existing `ai_privacy` |
| Search unsaved documents, scopes, include ignored, streaming, cancellation | First commit: dirty buffers searched as edited, include/exclude globs, include-ignored, partial hits streamed | `search_scope`, `search`, host `find_in_files_takes_a_scope_from_the_page` |
| Cancellable streaming symbol navigation, reuse provider indexes | `symbols.rs`: `workspace/symbol` to running servers only, merged per answer, newer query cancels older, permission change and restart make answers stale, bounded; `#` in Go to File and *Go to Symbol in Workspace…*; dependency results marked external | core `workspace_symbols_stream_from_running_servers_and_go_stale`, decode unit test, host `workspace_symbols_stream_to_the_page_and_open_where_they_are`, Vitest `go to symbol` |
| Incremental index only if justified | No index built (see design page) | — |

Defects found while testing and fixed: discovery never finished because reading manifests produced access events that restarted it (reads are now ignored); a folder could change unseen while moving from native to polled watching (it is now read once more).

### Commands (Linux x86_64 VM, Rust 1.97.0, Node 22, WebKitGTK 2.52.6, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace --no-fail-fast` | 599 passed, 0 failed, 24 ignored |
| `cargo test -p ide-core --test watch` × 8 | 8/8 each run |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `src-tauri`: `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --no-fail-fast` | clean; 73 passed, 0 failed, 3 ignored |
| `session-host`: `cargo fmt --check`, clippy | clean |
| `npm run check`, `npm test`, `npm run build` | pass; 1040 tests |
| `selftest.py`, `compat.py` (debug build, Xvfb) | pass; 42/42 |
| `python3 -m unittest discover -s tools/ci` | pass (`watch` classified fast) |
| `npm run build` in `docs` | success |

Not run here: `cargo deny` (not installed in this container; CI runs it; new licences checked by hand: `notify` CC0-1.0 exception added to both `deny.toml` files), FSEvents and ReadDirectoryChangesW (macOS and Windows CI), a real-window check of `#` symbol search with a real language server.

### Limitations

- Folders over the budgets, and polled folders between checks (5 s), are caught on focus; a change during a file open is caught on focus.
- Symbol search uses running servers only; nothing starts for it. Results that give only a file open at its start.
- No editor-specific ignore file; ignore decisions are not a security boundary.
- The egui fallback benefits from the watcher and ignore service but gets no symbol search UI (ADR 0029).

## 004 — Local history and extended document transactions

Commits `phase3(004): local history core: opt-in private copies, bounds, rename and delete recovery, reviewed restore` (`8e94511`) and `phase3(004): resource transactions, reviewed server file operations, history and file operations in the WebView`. Design: [Local history and file operations](../architecture/history-and-file-operations.md), proposed [ADR 0032](../adr/0032-local-history-and-resource-transactions.md).

**Changed:** `crates/ide-core/src/{history.rs, resources.rs (new), transaction, session, background, fileops, fsio, config, recovery, documents, lib}.rs` (and `EditProposal` users: `ai_edit, ai_session, search, semantics`), `crates/ide-core/tests/{history, resources (new), transactions}.rs`, `crates/ide-languages/src/lsp/manager.rs` (resource operation capability), `session-host/src/{history.rs (new), navigation, owner, protocol, contract, lib}.rs`, `src-tauri/{src/app.rs, src/contract.rs, src/lib.rs, build.rs, capabilities, permissions, tests/history.rs (new)}`, `hosts/tauri3-wry/capabilities/main.json`, `src/workbench/{HistoryPanel.tsx (new), App, DiffView, Review, Prompts}.tsx`, `src/bridge/*`, `tests/history.test.ts` (new), `tools/ci/test-tiers.toml`, docs.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Bounded history independent of Git, significant snapshots with time and label | Copies at open, save, reload, reviewed change, delete; identical copies skipped; age, count, file size, total size bounds; no repository needed | core `opening_saving_and_reloading_keep_bounded_private_copies`, host `history_is_opt_in_…` (fixtures have no `.git`) |
| Side-by-side comparison, reviewable restore | *Compare* opens the read-only diff; *Restore…* is a reviewed proposal (open document as one undoable change, closed file checked against what was read, deleted file as a new unsaved file) | core `restore_is_a_reviewed_undoable_change_and_refuses_a_conflicting_disk_edit`, host restore through `review_answer`, Vitest review rendering |
| Deleted and renamed file recovery | Renames keep copies (keys reused, meta moved); delete takes copies first (buffer text if open); *Deleted Files* list | core `renamed_files_keep_history_and_deleted_ones_can_be_recovered`, host deleted-file restore |
| Opt-in, retention, size, clear; private, secrets excluded, no upload | Off until enabled per root (stored in config dir); `[history]` settings; clear per folder; `0700`/`0600`; secret/generated files and `[history] exclude` never copied; nothing leaves the machine | core `history_is_off_until_turned_on_and_never_copies_secrets`, host `.env` excluded |
| Create, move, copy, duplicate, rename, delete as transactions | `resources.rs`: ordered steps simulated first; Explorer *Duplicate*, *Move To…*, *Copy To…*; rename and delete keep their existing checked paths | core `ordered_steps_run_documents_follow_and_undo_reverses_everything`, host `file_operations_are_checked_listed_and_undone` |
| Exact revision and disk version, path checks, no silent overwrite | Each step re-checks the stamp it was planned with on the worker; never overwrites; inside a root only, roots not movable; links not followed | `nothing_is_overwritten_…_paths_checked`, `a_disk_change_during_review_is_refused`, `undo_leaves_changed_results_alone_and_links_are_not_followed` |
| Unsaved protection | Moves carry the buffer; copies of dirty files and deletes of dirty files refused (delete asks); undo refused over unsaved edits unless an earlier move takes them away first | `nothing_is_overwritten_unsaved_buffers_are_protected_and_paths_checked`, `ordered_steps_…` (moved dirty buffer, undo) |
| Partial failure reported, recovery and undo | Completed steps kept and reported (*step N of M failed*), partial copies removed, undo reverses completed steps if unchanged | `a_failure_midway_keeps_completed_steps_reports_them_and_undo_reverts_them` |
| Reviewed semantic resource edits | `EditProposal.resources`; servers may send create, rename, delete; shown in the review; text edits first, then one transaction; text undone if the operations cannot start; overwriting rename refused; never applied without review | `reviewed_semantic_rename_edits_text_then_moves_the_file`, `transactions` LSP test, Vitest review |
| Rust stays text and undo authority, save semantics unchanged | All changes are core transactions; restores and edits stay unsaved until the user saves | as above |

Defects found while testing and fixed: a created folder looked like it already contained everything planned under it (the simulation now separates single entries from copied trees); undo refused a created folder because its time changed as files were added (folders are now checked by kind and removed only when empty); undo refused when a later move had already taken the dirty buffer out of a created folder (undo now follows planned moves).

### Commands (Linux x86_64 VM, Rust 1.97.0, Node 22, WebKitGTK 2.52.6, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace` | 609 passed, 0 failed, 24 ignored |
| `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `src-tauri`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --no-fail-fast` | clean; 75 passed, 0 failed, 3 ignored |
| `session-host`: `cargo fmt`, clippy | clean |
| `npm run check`, `npm test`, `npm run build` | pass; 1044 tests |
| `selftest.py`, `compat.py` (debug build, Xvfb) | pass; 42/42 |
| `python3 -m unittest discover -s tools/ci` | pass (`history`, `resources` classified fast) |
| `npm run build` in `docs` | success |

The first full `src-tauri` run failed once in `workspace_symbols_stream_to_the_page_and_open_where_they_are` (task 003 test, symbols did not arrive within its wait while other tests ran); it passed alone and in the next full run. Recorded as a possible timing flake to watch in CI.

Not run here: `cargo deny` (no new dependencies), macOS and Windows (CI), a real-window walk through the Local History panel (covered by host, core and render tests only), a real language server sending a file rename.

### Limitations

- Whole-file copies at significant moments, not per keystroke; files deleted outside the IDE keep only earlier copies.
- File operations are not atomic across steps; the completed part is reported and undoable instead of rolled back.
- No drag and drop or trash yet; *Move To…* takes a typed path.
- The egui fallback takes copies through the shared core but has no history panel or new Explorer commands (ADR 0029).

## 005 — Versioned capability, schema and command contracts

Commit `phase3(005): versioned capability contracts, manifest format 3, command metadata and one command path`. Design: [Capability and command contracts](../architecture/contracts.md), proposed [ADR 0033](../adr/0033-capability-and-command-contracts.md). The same commit records the owner's provider-neutral version control direction: [Version control (design)](../architecture/version-control.md), proposed [ADR 0034](../adr/0034-provider-neutral-version-control.md), rewritten requirements for 006–010, 036 and 037, and `sorite.vcs.*` contracts listed as Unsupported.

**Changed:** `crates/ide-extensions/src/{contracts.rs (new), manifest, lib}.rs`, `crates/ide-core/src/{commands, keybindings, session, lib}.rs`, `crates/ide-core/tests/contracts.rs` (new), `session-host/src/{commands, contract, extensions, owner}.rs`, `src-tauri/{src/app.rs, src/contract.rs, tests/workbench.rs, tests/language.rs}`, `src/bridge/{host, protocol}.ts`, generated `contract.ts`, `src/workbench/{commandModel.ts (new), App, Extensions}.tsx`, `a11y/harness.tsx`, `tests/{transport, workbench}.test.ts`, `tools/ci/test-tiers.toml`, docs and Phase 3 queue files 006–010, 036, 037.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Narrow contracts with stable qualified ids, versions and explicit Unsupported | `ide_extensions::contracts` table: language roles (v3), theme, decorations, commands implemented; semantic, inspections, refactor, templates, execution suggestions, testing, coverage, packages, artifacts, profiler, docs, supporting-file format, embedded regions, schema, AI context and tools, and VCS listed as Unsupported with their task | `contract_ids_are_valid_unique_and_language_roles_map_to_contracts`, `bindings_say_available_unsupported_or_incompatible`, core `language_role_contracts_track_the_provider_contract` |
| Old manifest migration | Formats 1 and 2 load unchanged; format 2 `providers` read as `sorite.language.*` bindings; format 3 fields refused in older formats | `format_3_bindings_and_migrated_format_2_references_reach_the_same_model`, manifest unit tests |
| Unavailable role, duplicate and wrong ids | Unknown provider or missing role skips that language with a warning; newer version Incompatible; planned contract Unsupported; malformed ids and duplicate bindings or commands rejected | `duplicate_and_wrong_ids_are_refused_with_a_reason`, manifest tests |
| Independent activation and disable with cleanup | Bindings follow their extension; disabling stops its language services and cancels in-flight provider work; other extensions unaffected | `disabling_an_extension_cancels_its_work_in_flight_and_drops_its_results` |
| Command metadata: label, description, icon, category, default shortcut, selection context, capabilities, availability, permission, handler | `CommandMeta` in the core registry for built-ins and contributions; `availability()`; trusted commands (run, build, test, terminal, debug) need trust; built-in default keys win over extension defaults | `contributed_commands_have_contexts_default_keys_and_permissions`, `built_ins_carry_metadata_and_tool_commands_need_trust` |
| One command path for menus, palette, keys, toolbar, rails, context menus | One `runCommand` in the page; palette, keys, toolbar buttons, Explorer and tab menus and the editor's registry menu use it; the page sends only where it was invoked and the core decides workspace, trust and editor | host `command_metadata_contexts_and_contract_versions_reach_the_page`, Vitest command surfaces |
| Validate registrations and bridge inputs | Manifest limits (description, category, icon set, contexts, menus); `WireInvocation` refuses unknown fields and a file and folder together | manifest tests, host test |
| Contract generation and version skew | Generated `contract.ts` ends with its digest; the host reports it in `hello` with the contract list; a page from another contract refuses to connect | `the_built_in_digest_is_the_generated_files`, Vitest `refuses a host built from another command contract` |
| Candidate crates only if justified | None created; each task creates the crate it needs (ADR 0033) | — |
| Owner and consumer relationships documented | Table in [contracts](../architecture/contracts.md) | docs build |

Fixed while testing: `workspace_symbols_stream_to_the_page_and_open_where_they_are` (task 003) re-sent its query every 50 ms, and each new query cancels the previous one, so under a loaded full run a slow server never finished. The test now waits for each query to complete before re-sending. This was the flake noted in 004; it failed once more here before the fix and passed after.

### Commands (Linux x86_64 VM, Rust 1.97.0, Node 22, WebKitGTK 2.52.6, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace --locked` | 619 passed, 0 failed |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `src-tauri`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --no-fail-fast` | clean; 77 passed, 0 failed, 3 ignored |
| `session-host`: `cargo fmt --check`, clippy | clean |
| `npm run check`, `npm test`, `npm run build` | pass; 1050 tests |
| `selftest.py`, `compat.py` (debug build, Xvfb) | pass; 42/42 |
| `python3 -m unittest discover -s tools/ci` | pass (`contracts` classified fast) |
| `npm run build` in `docs` | success |

Not run here: `cargo deny` (no new dependencies), macOS and Windows (CI), the Tauri 3 reference host, a real-window check of the new context menu items and toolbar buttons (covered by host, core and Vitest tests).

### Limitations

- Most contracts are Unsupported until their tasks; only language roles, theme, decorations and commands are live.
- Extension command actions are still insert text and switch theme, so Explorer and tab menu commands act on the active editor.
- No main menu bar in the WebView yet (task 011); the editor's registry menu opens from the keyboard, right-click keeps the platform menu.
- The egui fallback keeps its palette and runs commands without the new context checks (ADR 0029: no new UI there).

## Corrective changes after 005 (before 006)

The owner asked for every build warning, CI failure, dependency issue and cross-platform regression from 001–005 to be fixed at the cause before 006. Commit `phase3(fix): cross-platform, real-toolchain, dependency and warning fixes for 001-005`. The extended CI run on `cea7ecf` (48197824706) had failed on Linux real toolchains, macOS and Windows Rust tests, the Windows WebView tests and licences.

| Problem | Cause | Fix | Evidence |
|---|---|---|---|
| Real toolchains: Cargo tasks failed with "the task's provider or project is no longer available"; the desktop polyglot test ran the C# test task for a Rust file | 003: a build writes `Cargo.lock`, the watcher treated it as a manifest change and dropped the project report; a run queued meanwhile found no project, and the active file's project could not be chosen | Provider tasks wait in the queue for the new report (discovery is requested if needed); the previous report is kept for choosing the active file's project while discovery re-runs | `a_task_queued_while_a_manifest_change_rediscovers_waits_for_the_new_report`, `the_active_files_project_is_chosen_while_discovery_re_runs` (both failed before the fix); `rust_real` cargo tests pass locally |
| Windows: no `.gitignore` rule applied (exclusions, search scope, watcher, quick open) | 003: the "not through a link" check compared `fs::canonicalize` (Windows `\\?\` form) with the drive-form path, so rule files were never read | Compare with `workspace::canonicalize`, which the roots use | Windows CI (local Windows cross-build compiles; tests need Windows) |
| macOS and Windows: AI file context refused files under the workspace | 002: multi-root ownership compared paths lexically, so `/var/...` (macOS) or a short name (Windows) did not match the canonical root | `respell_under` / `owner_root_respelled`: canonicalise ancestors shortest first, the rest stays lexical | `a_file_named_through_another_spelling_of_the_root_is_inside` (Unix link as the alias; failed before the fix) |
| Windows WebView: quick open sometimes empty | 003: every file change dropped the cached list, so a late watcher event between two queries emptied quick open | The list is kept and marked stale while a new listing runs; the page is told when it arrives | src-tauri `search` tests |
| Tests with platform-specific expectations | `git init` turns on `core.ignorecase` on macOS and Windows; shortcuts show `Cmd` on macOS; results are spelled under the canonical root; AI text uses `/` paths everywhere | Tests now set or compute the platform value; no assertion was removed | `exclusions`, `contracts`, `semantics`, `toolchains` |
| Licences job | `serde` 1.0.229 was yanked upstream | 1.0.230 in all five lockfiles | `cargo deny check` clean for the root, `src-tauri` and `session-host` |
| 19 Dependabot alerts in the docs site's npm tree (tinypool, websocket-driver, serialize-javascript, uuid via sockjs, katex) | Docusaurus 3.10.2 (latest) still depends on the vulnerable ranges | `overrides` in `docs/package.json` to patched versions | `npm audit`: 0; docs build and dev server work |
| Warnings on Windows and macOS (unused imports and variables, never-used test helpers and enum variants) | Code used only behind `cfg(unix)` or Linux-only conditions | The items moved behind the same conditions, or the test now covers the platform (Windows kills the crashed server with `taskkill`) | `cargo check --workspace --all-targets --target x86_64-pc-windows-gnu`: no warnings; macOS and Windows CI builds now run with `-D warnings` |
| Vendored Wry warnings | `run_javascript` deprecated since WebKitGTK 2.40; a `v2_42` branch named a feature that does not exist | Scripts run through `evaluate_javascript` (Tauri already requires 2.40); the dead branch is gone; patch file updated | WebView build has no warnings; selftest, compat 42/42 and input checks pass |
| ts-rs notes "failed to parse serde attribute" | ts-rs does not model `deny_unknown_fields` on enums (it does on structs) | `no-serde-warnings` for ts-rs only, plus `tagged_inputs_refuse_unknown_fields`, which checks that the six tagged input enums still refuse extra fields | src-tauri `ipc_fuzz` |

### Commands (Linux x86_64 VM)

| Command | Result |
|---|---|
| `cargo test --workspace --locked --no-fail-fast` | 622 passed, 0 failed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo fmt --check` | clean |
| `cargo check --workspace --all-targets --target x86_64-pc-windows-gnu` (and `src-tauri`) | no warnings |
| `RUSTUP_TOOLCHAIN=1.97.0 cargo test -p ide-core --test rust_real -- --include-ignored` | Cargo task tests pass; the rust-analyzer test cannot run here (the container's toolchain lacks the component; it passes in CI) |
| `src-tauri`: clippy, `cargo test --no-fail-fast` | clean; 78 passed, 3 ignored |
| `selftest.py`, `compat.py`, `input_check.py` (debug build, Xvfb) | pass; 42/42 |
| `cargo deny check` (three workspaces), `npm audit` (docs, app) | clean |

Not fixed here, with reasons: Dependabot alerts for `glib` 0.18 (Tauri 3 alpha reference host; 3.0.0-alpha.6 is the latest and pins gtk 0.18) and `glib`, `rsa`, `cookie` in the Servo record host (not maintained under ADR 0028). Neither host is built into any shipped artifact. They need an owner decision (keep, or remove the reference hosts' lockfiles).

## 006 — Version control foundation; Git discovery, status and ignore integration

Commit `phase3(006): provider-neutral version control with Git discovery, status and ignore rules`. Design: [Version control](../architecture/version-control.md), proposed [ADR 0034](../adr/0034-provider-neutral-version-control.md) and [ADR 0035](../adr/0035-git-provider-cli-and-read-policy.md).

**Changed:** new crate `crates/ide-vcs` (`model`, `provider`, `registry`, `git/{mod, command, status, ignore, index, files}`; tests `git.rs`, `synthetic.rs`); `crates/ide-core/src/{vcs.rs (new), exclusions, watch, session, search, lib}.rs`, `crates/ide-core/tests/{vcs.rs (new), exclusions.rs}`; `crates/ide-extensions/src/contracts.rs`; `session-host/src/{vcs.rs (new), files, owner, protocol, contract, lib}.rs`; `src-tauri/{src/app.rs, src/contract.rs, src/lib.rs, build.rs, capabilities, tests/vcs.rs (new), tests/documents.rs}`; `hosts/tauri3-wry/capabilities`; generated `contract.ts`; `src/bridge/{host, protocol}.ts`, `src/workbench/{vcs.ts (new), Explorer, App}.tsx`, `workbench.css`, `tests/{vcs.test.ts (new), explorer.test.ts}`; `tools/ci/{test-tiers.toml, test_selection.py}`; lockfiles (new path crate only); docs.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Versioned provider contract with capability negotiation | `VcsProvider` (`offer()`: contract version, shared capabilities `status`/`ignore`, provider capabilities); `Registry::new` refuses a newer contract version or a duplicate id, with a notice; `sorite.vcs.provider` v1 Implemented, the other `sorite.vcs.*` still Unsupported | `a_newer_contract_is_refused_and_a_provider_can_be_turned_off`, `the_provider_contract_is_listed_at_the_version_this_build_implements` |
| Repository registry, deepest owner across providers, mixed workspaces | Bounded walk of every root plus the enclosing repository; deepest working tree owns a path whatever its provider; consumers filter a provider's report by owner | `a_mixed_workspace_has_one_owner_per_path_across_providers` (synthetic in Git in synthetic-root workspace and Git inside synthetic), core `nothing_runs_until_activated_…` |
| Provider-neutral status model and change events | `Change` (modified, added, deleted, renamed, copied, type changed, untracked, ignored, conflicted) plus provider `Label` states; `vcs_version` and `vcsChanged` | `status_reports_every_kind_of_change`, `porcelain_v2_records_become_shared_changes` |
| One lazy activation, watcher refresh, bounded cache, cancellation | `ide-core` `vcs.rs`: activation on first request; discovery and status on threads with `Cancel`; generation drops stale results; dirty set with 300 ms debounce from the watcher, metadata folders watched, focus marks all dirty; limits on folders, repositories, changes, concurrent reads | `discovery_is_bounded_and_cancellable`, `nothing_runs_until_activated_then_status_is_indexed_and_refreshed` (staging in a terminal and a new file are picked up; an unwatched folder on focus) |
| Consumers use only the shared interfaces | Explorer badges, status bar, *Refresh Version Control*, watcher folders and exclusions all go through `ide_vcs` views; Git ignore matching moved from `ide-core` into the Git provider behind `IgnoreRules` | code review; existing `exclusions`, `search_scope`, `watch` tests unchanged and passing |
| Git discovery: root, nested, submodule (incl. uninitialised), worktree, pointer file, detached HEAD, bare | File-only `probe` | `discovery_finds_nested_submodule_worktree_and_bare_repositories` |
| Status staged/unstaged/untracked/ignored/conflicted/renamed/deleted and Explorer indicators | Porcelain v2 mapping; Explorer badges and folder summaries; ignored entries dimmed | `status_reports_every_kind_of_change`, host `status_reaches_the_explorer_and_status_bar_after_the_page_asks`, real-app screenshot (badges, status bar `⎇ main · 2 changed` in a restricted folder) |
| Explain the matching rule, navigate, propose a rule, reveal ignored | `IgnoreRules::explain` (file, line, pattern, negation, parent folder) and `propose` (anchored, escaped); *Why Is This Ignored?* opens the rule; *Ignore in Version Control* is a reviewed edit; ignored files stay listed (dimmed) | `ignore_explanations_match_git_check_ignore` (every decision and rule compared with `git check-ignore -v --no-index`; the proposed rule verified with Git), core and host review tests, real-app check of the notice and navigation |
| Real Git semantics, tracked files and nested boundaries | Tracked files over rules; a nested repository of another provider stops the outer rules | existing `decisions_match_git_check_ignore`, `nested_repositories_and_case_are_their_own`; `ignore_rules_are_explained_proposed_and_stop_at_other_repositories` |
| Reads never run hooks, filters, external diff/textconv, helpers, signing or monitor | Trusted invocation policy (ADR 0035) | `reading_status_runs_nothing_the_repository_configures`: control `git status` trips the monitor and filter sentinels; the provider's read leaves none; removing the monitor or filter override makes the test fail (checked) |
| Close/revoke/root removal cleanup | Root change or permission change cancels and forgets; deactivation clears; no live processes after | `closing_or_removing_folders_cancels_and_forgets` |
| Synthetic provider (tests only) | `tests/synthetic.rs` (crate) and `tests/vcs.rs` (core): no ignore rules, no provider capabilities, so no ignore items, staging or branch UI for it | as above; Vitest `finds the deepest repository across providers` |
| Evaluate Git CLI, gix, alternatives and licences | ADR 0035 | — |

### Corrective changes found while testing

| Problem | Cause | Fix | Evidence |
|---|---|---|---|
| A file created while a folder was first listed never appeared in the Explorer | 003: a folder is watched only after it is listed; a change in between produced no event | Newly watched folders that were already listed are listed once more, right after the watch is added (folder refresh only; it does not re-read status) | host `vcs` tests failed without it (checked by reverting) and pass with it |
| macOS WebView CI: `events_of_one_turn_are_coalesced_and_bounded` failed on run 48212847019 | The test counted events from the workspace's own initial load, which a slow runner delivers after the measured turn | The test waits for the owner to go quiet before the measured turn; the coalescing assertions are unchanged | passes locally; CI on this commit |

The rest of extended run 48212847019 (on `060c0b1`) was green on Linux, macOS and Windows: Rust, WebView candidate (Linux, Windows), real toolchains, .NET 10 and 11, licences, documentation.

### Commands (Linux x86_64 VM, Rust 1.97.0, Git 2.43.0, Node 22, WebKitGTK, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace` | 636 passed, 0 failed (ide-vcs: 7 unit, 5 Git, 2 synthetic; core `vcs`: 4) |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `RUSTFLAGS="-D warnings" cargo check --workspace --all-targets --target x86_64-pc-windows-gnu` | no warnings |
| `src-tauri`: fmt, clippy `-D warnings`, `cargo test` | clean; 80 passed, 3 ignored |
| `session-host`: fmt, clippy, tests | clean; pass |
| `npm run check`, `npm test`, `npm run build` | pass; 1053 tests |
| `selftest.py`, `compat.py`, `input_check.py` (debug build) | pass; 42/42 |
| Real app on a Git folder (Xvfb screenshots) | badges, dimmed ignored files, status bar, explanation notice and navigation to `.gitignore` line 1 |
| `cargo deny check` (root, `src-tauri`) | ok |
| `python3 -m unittest discover -s tools/ci` | pass (`ide-vcs` tests classified fast) |
| `npm run build` in `docs` | success |

Not run here: macOS and Windows (CI on push), the sentinel test on Windows (Unix only: it needs executable scripts; the policy itself is platform-independent), the Tauri 3 reference host.

### Limitations

- Status, ignore explanations and proposals only; diffs, staging and the rest follow in 007–010.
- Status needs Git on `PATH`; it runs one short `git config` before each status read.
- Folders that are not expanded are not watched; their changes show after the window regains focus.
- Not yet an AI context source (task 036). The egui fallback shows no version control.

## 007 — Shared diffs and change decorations; Git staging

Commit `phase3(007): shared diffs, editor change marks and Git staging`. Design: [Version control § Diffs](../architecture/version-control.md#diffs), proposed [ADR 0036](../adr/0036-shared-diff-and-git-staging.md). Dependencies 004 and 006 are done.

**Changed:** `crates/ide-vcs/src/{diff.rs (new), git/changes.rs (new), model, provider, lib, git/mod, git/command}.rs`, `crates/ide-vcs/tests/staging.rs (new)`; `crates/ide-core/src/{vcs_diff.rs (new), vcs}.rs`, `crates/ide-core/tests/{vcs_diff.rs (new), vcs.rs}`; `crates/ide-extensions/src/contracts.rs` (`sorite.vcs.diff` Implemented); `session-host/src/{vcs_diff.rs (new), contract, owner, protocol, lib}.rs`; `src-tauri/{src/app.rs, src/contract.rs, src/lib.rs, build.rs, capabilities, tests/vcs.rs}`; `hosts/tauri3-wry/capabilities`; generated `contract.ts`; `src/bridge/{host, protocol}.ts`, `src/editor/{changes.ts (new), Editor.tsx}`, `src/workbench/{diffModel.ts (new), DiffView, App, Prompts}.tsx`, `workbench.css`, `tests/diff.test.ts (new)`; `tools/ci/test-tiers.toml`; docs.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Provider supplies base content; the core diffs the same way for every provider | `VcsProvider::content` / `base_revision` / `comparisons` (capability `content`); `ide_vcs::diff` (bounded Myers, interned lines, cancellation) used by gutter, comparisons and actions | `every_hunk_reproduces_the_other_side` (300 random edits: applying all hunks gives the right side, reverting gives the left), `hunks_cover_insertions_deletions_and_changes` |
| Gutter indicators, change navigation, inline preview | Core `vcs_document_changes` (base per repository epoch, diff 150 ms after typing, two jobs at most); `editor/changes.ts` gutter marks (added, modified, deleted), Alt+F5 / Shift+Alt+F5, click a mark for the base lines with *Revert* | core `a_provider_without_actions_gets_marks…`, `buffer_disk_and_index_stay_apart…` (marks follow typing and the new index), Vitest `change marks in the editor`, real-app screenshot |
| Unified and side-by-side, binary summary | `DiffView` draws the core's hunks through `@codemirror/merge` `diffConfig.override`; *Unified* toggle; binary, too-large and missing sides summarised | Vitest `diff model`; `renames_new_binary_and_line_ending_files`; real-app screenshot |
| Buffer vs disk vs provider base kept apart | `DiffSide::{Buffer, Disk, Revision}`, each labelled (`Editor (unsaved)`, `On disk`, `Index (staged)`); a comparison without the buffer says when the editor has unsaved changes | `buffer_disk_and_index_stay_apart_and_staging_uses_the_saved_file` |
| Git HEAD/index/working tree/branch/commit comparisons | Git presets (unstaged, staged, all) and *Compare with Revision…* (validated revision ↔ disk) | `revisions_are_validated_and_converted_paths_refused` (branch, `HEAD~1`, refused option-like and pathspec-magic input), core `comparisons_are_bounded_and_need_an_open_folder` |
| Stage/unstage file, hunks and line selections; exact repo/index/file revision; stale patch rejected | `git.stage`, `git.unstage` provider actions; partial requests carry both sides' tokens and the hunks; Git recomputes and refuses on any difference, re-checks the index before writing | `hunks_and_lines_are_staged_and_unstaged_exactly` (exact index after each step checked with `git show` and `git diff`), `a_preview_that_moved_on_is_refused` (index changed during preview, file saved during preview, forged hunks, selection outside changes; nothing written) |
| Staging is a Git capability; providers without it show no staging UI | Actions come only from `change_actions`; the synthetic provider supplies content and no actions | core `a_provider_without_actions_gets_marks_and_diffs_through_the_same_path` (marks and comparison through the same path, no actions, a Git action refused) |
| Bounded diff and virtualised rendering | Diff bounds (2,000 edit cost, 50 M steps, 400,000 lines; then one coarse hunk, flagged), 8 MiB content cap, 8 open comparisons, 200 base lines per preview; CodeMirror draws only visible lines | `bounds_give_a_coarse_hunk_and_cancellation_stops`, `comparisons_are_bounded_and_need_an_open_folder` |
| No external diff or arbitrary execution; mutation permission and review; no accidental staging of unsaved contents | Content via `ls-files`/`ls-tree`/`cat-file blob` under the trusted invocation policy; partial staging via `hash-object --no-filters` and `update-index`; filtered paths refused; actions only inside an open folder, from the diff the person reviewed; refused while the editor holds unsaved changes | `staging_runs_no_hook_or_filter` (control: plain Git runs the hook), `buffer_disk_and_index…` (`Save a.txt first`) |
| Cancellation | Comparisons and gutter reads carry `Cancel`; closing a comparison or the document cancels; late results dropped by request number | core tests (close forgets), unit test |

Host: `change_marks_comparisons_and_staging_through_the_host` (marks, offer, comparison, staging one hunk, marks follow, close). Real app (Xvfb): gutter marks on a modified Git file, *Open Changes* from the palette shows the core's hunks side by side, *Stage Selection* with the cursor on one change stages exactly that line (`git diff --cached --stat`: 1 insertion, 1 deletion), *Stage File* stages the rest.

### Corrective changes found while testing

| Problem | Cause | Fix |
|---|---|---|
| The diff view stayed closed when the comparison finished after the first read | The page's event handler is created once and saw no host | It reads the comparison through a ref |

### Commands (Linux x86_64 VM, Rust 1.97.0, Git 2.43.0, Node 22, WebKitGTK, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace` | 651 passed, 0 failed (ide-vcs diff 6 unit, staging 6; core `vcs_diff` 3) |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `RUSTFLAGS="-D warnings" cargo check --workspace --all-targets --target x86_64-pc-windows-gnu` | no warnings |
| `src-tauri`: fmt, clippy `-D warnings`, `cargo test` | clean; 81 passed, 3 ignored |
| `session-host`: fmt, clippy | clean |
| `npm run check`, `npm test`, `npm run build` | pass; 1059 tests |
| `selftest.py`, `compat.py`, `input_check.py` (debug build) | pass; 42/42 |
| `python3 -m unittest discover -s tools/ci` | pass |
| `npm run build` in `docs` | success |

Not run here: macOS and Windows (CI on push); the hook/filter sentinel test is Unix only.

### Limitations

- Line-ending-only differences are not marked; the view says when line endings differ.
- Partial staging refuses paths converted by `filter` or `working-tree-encoding` attributes (Git LFS among them).
- A short window remains between the final index check and the index write (Git's index lock prevents a torn write).
- Gutter marks compare with the index only; other bases are available in the diff view.
- The egui fallback has no diff or staging UI (ADR 0029).

## Corrective changes after 007 (CI on 316f4a6 and 8ad3081)

Extended CI run 48226172649 failed on Windows and macOS; Linux was green.

- **Windows, `ide-vcs` status unit test.** The expected paths were built
  with `/` inside one `join`, so they never matched the `\`-separated paths
  the provider returns. The test now joins component by component; the
  provider was already correct.
- **Windows, `staging::revisions_are_validated_and_converted_paths_refused`.**
  The test file `*.txt` cannot exist on Windows (OS error 123), so the
  pathspec-magic check never ran there. It now uses `[f].txt`, a valid name
  on every platform that, read as a glob, would match the tracked `f.txt`;
  the provider must still report it as missing from the index
  (`GIT_LITERAL_PATHSPECS=1`).
- **macOS, `files::the_last_edit_is_backed_up_without_another_event`**
  (regressed with 006). After the last snapshot something still asked for a
  wakeup. One cause is fixed: a watcher batch was armed by *any* drained
  event, including read (`Access`) events that the batch then ignores, so
  reads of watched folders (Git discovery and status read metadata since
  006) kept scheduling empty batches. Only events that can change something
  now arm the batch. The test's failure message now names every pending
  wakeup source (`Ide::wakeup_reasons`, test/diagnostic only) so a remaining
  cause on macOS is identified rather than guessed.

## 008 — VCS operation framework; Git repository and branch operations

Commit `phase3(008): shared VCS operation framework and Git operations`. Design: [Version control § Operations](../architecture/version-control.md#operations), proposed [ADR 0037](../adr/0037-shared-vcs-operation-framework.md). Dependencies 006 and 007 are done.

**Changed:** `crates/ide-vcs/src/{operation.rs (new), git/operations.rs (new), git/command, git/mod, model, provider, lib}.rs`, `Cargo.toml`, `tests/operations.rs (new)`; `crates/ide-process/src/output.rs` (URL credentials redacted, `\r` ends a line); `crates/ide-core/src/{vcs_ops.rs (new), vcs, vcs_diff, watch}.rs`, `tests/{vcs_ops.rs (new), vcs.rs, files.rs}`; `crates/ide-extensions/src/contracts.rs` (`sorite.vcs.operations` Implemented); `session-host/src/{vcs_ops.rs (new), contract, owner, protocol, lib}.rs`; `src-tauri/{src/app.rs, src/contract.rs, src/lib.rs, build.rs, capabilities, permissions, tests/vcs.rs}`; `hosts/tauri3-wry/capabilities`; generated `contract.ts`; `src/bridge/{host, protocol}.ts`, `src/workbench/{VcsOperations.tsx (new), vcsOpsModel.ts (new), App.tsx}`, `workbench.css`, `tests/vcsOps.test.ts (new)`; `tools/ci/test-tiers.toml`; docs.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Shared descriptors: target repository, arguments, affected objects, network/destructive impact | `ide_vcs::operation`: `OperationSpec` (params with kinds, choices, dependencies), `Impact` (network, destructive, rewrites history, changes working tree, runs repository code), `OperationPlan` (argv summary, affected objects, impact); capability `operations` | unit tests in `operation.rs`; core `a_synthetic_provider_runs_a_confirmed_operation` |
| Preview and explicit confirmation of risky operations | The page asks for a plan and shows it; the core keeps the plan and runs exactly that once. Network, destructive or history-rewriting plans need `confirmed`, which only the native host sets after its own dialog (`src-tauri` `vcs_run_operation` → native confirm) | core `unsaved_buffers_and_stale_plans_are_protected` (unconfirmed refused), host `operations_are_planned_confirmed_and_run_through_the_host`, real app (Fetch shows the native dialog) |
| Ownership/trust recheck at start; refresh afterwards | At run: repository generation, registry owner, the provider's plan again, `WorkspaceExecution` permission for operations that run repository code, one operation per repository. After: rediscovery, diff epochs, open documents and loaded folders under the root rechecked | core `git_operations_target_the_owning_repository_and_need_permission` (mixed workspace: nested repository chosen; refused without permission), `…stale_plans…` (repository changed after review → stale) |
| Dirty-buffer and external-change protection | Operations that change the working tree are refused while a document under the root has unsaved changes; afterwards documents are checked against disk (external-change flow) | core `unsaved_buffers_and_stale_plans_are_protected` |
| Supervised argv processes, cancellation, progress, bounded output, secret redaction | `git::command::run_operation` (argv only, `GIT_TERMINAL_PROMPT=0`, no editor or askpass, cancel kills the process tree), last 200 output lines kept, credentials in URLs redacted, progress split on `\r` | `a_hanging_remote_can_be_cancelled`, `remote_authentication_failure_is_reported_without_prompting` (local HTTP 401: fails at once, password not in output), `ide-process` `redacts_credentials`, `carriage_returns_end_lines_once` |
| Providers contribute operations with capability gating | Operations come only from `VcsProvider::operations`; the dialog and command `vcs.operations` list what the owning provider offers | synthetic provider offers one operation through the same path; Vitest `vcsOps` |
| Git: init/clone, commit/amend, fetch/pull/push, remotes and tracking | `git.init`, `git.clone`, `git.commit` (amend), `git.fetch`, `git.pull` (merge/rebase/ff-only), `git.push` (never forced; upstream option), `git.remote-*`, `git.set-upstream` | `commits_branches_remotes_and_tags`, `pull_push_rejection_and_clone` (bare remote; non-fast-forward push rejected and reported) |
| Branches, merge/rebase (incl. interactive), cherry-pick/revert | `git.branch-*`, `git.switch`, `git.merge`, `git.rebase`, `git.rebase-interactive` (reviewed todo: pick, reword, squash, fixup, drop, reorder), `git.cherry-pick`, `git.revert` | `rebase_cherry_pick_and_revert`, `interactive_rebase_follows_the_reviewed_plan` (a todo that no longer matches `base..HEAD` is stale) |
| Stash, tags, reflog, bisect, continue/abort | `git.stash-*`, `git.tag-*`, `git.reflog`, `git.bisect-*`, `git.continue`, `git.abort` | `stash_create_inspect_apply_and_delete`, `merge_conflicts_continue_and_abort`, `bisect_finds_the_first_bad_commit` |
| Hooks/helpers/filters/signing under execution consent | Ref-only operations run with the hardened read policy; others run in consented mode with the repository's configuration and only with the folder's execution permission | `destructive_and_unconsented_requests_are_refused` |
| No automatic force push, destructive reset, clean or discard | Not offered; `git.reset`, `git.clean`, path checkout refused; `+refspec` refused; deleting the current branch refused | same test; unit tests in `git/operations.rs` |
| Git concepts stay in the Git provider | Branch, stash, rebase, reflog, bisect exist only as Git operation specs; the core, host and page handle generic specs | code review; synthetic provider test |

Real app (Xvfb, debug build): *Version Control…* from the Explorer, create and switch to a branch, *Fetch* shows the native confirmation; accepting it fetches (`FETCH_HEAD` written).

### Corrective changes found while testing

| Problem | Cause | Fix |
|---|---|---|
| `stash push -u` stashed nothing | `GIT_LITERAL_PATHSPECS` (set for reads) changes pathspec handling | Not set for operations; reads keep it |
| A ref named `+main` passed validation | `+` is valid inside Git ref names | A leading `+` is refused (forced refspec) |
| macOS `files::the_last_edit_is_backed_up_without_another_event` (still failing after the earlier fix; reported `recovery: in 85 ms`) | The test slept until the *first* wakeup and assumed it was the snapshot's. On macOS late file-system events (and the repository refresh they cause since 006) come first, so the test polled before the snapshot was due | The test now does what the host does: sleep to the next wakeup and poll until none is left (bounded at 10 s). The behaviour under test is unchanged |

### Commands (Linux x86_64 VM, Rust 1.97.0, Git 2.43.0, Node 22, WebKitGTK, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace` | 670 passed, 0 failed (ide-vcs operations 10; core `vcs_ops` 3) |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `RUSTFLAGS="-D warnings" cargo check --all-targets --target x86_64-pc-windows-gnu` (ide-vcs, ide-core, ide-process, session-host) | no warnings |
| `src-tauri`: fmt, clippy `-D warnings`, `cargo test` | clean; 82 passed |
| `session-host`: clippy | clean |
| `npm run check`, `npm test`, `npm run build` | pass; 1064 tests |
| `selftest.py`, `compat.py`, `input_check.py` (debug build) | pass; 42/42 |
| `python3 -m unittest` in `tools/ci` | pass |
| `npm run build` in `docs` | success |

Not run here: macOS and Windows (extended CI after push).

### Limitations

- No credential prompts: HTTPS remotes need a credential helper, SSH remotes an agent or key.
- Interactive rebase has no `edit` or `exec` steps.
- Conflicts are listed; resolving them uses the editor or a terminal until the merge editor (010).
- The egui fallback has no operations UI (ADR 0029).

## Corrective changes after 008 (extended CI 48235921810 on a79c87e)

- **macOS, `files::the_last_edit_is_backed_up_without_another_event`**
  passes on macOS with the 008 change to the test (the host-style wakeup
  loop); Linux and Windows also pass.
- **All three platforms, `operations::bisect_finds_the_first_bad_commit`.**
  The CI runners have Git 2.56, which prints `is the first 'bad' commit`;
  the provider looked for the older `is the first bad commit` and so
  reported only "done" when bisect finished. The provider now recognises
  both and reports the same message in every version
  (`the_first_bad_commit_reads_the_same_in_every_git`). The local VM has
  Git 2.43, which is why it passed here.

## 009 — Shared history and annotations; Git commit graph

Commit `phase3(009): shared history and annotations; Git commit graph`. Design: [Version control § History and annotations](../architecture/version-control.md#history-and-annotations), proposed [ADR 0038](../adr/0038-shared-history-and-annotations.md). Dependencies 006, 007 and 008 are done.

**Changed:** `crates/ide-vcs/src/{history.rs (new), git/history.rs (new), git/mod, git/changes, model, provider, lib}.rs`, `tests/history.rs (new)`; `crates/ide-core/src/{vcs_history.rs (new), vcs, vcs_diff}.rs`, `tests/{vcs_history.rs (new), vcs.rs}`; `crates/ide-extensions/src/contracts.rs` (`sorite.vcs.history` Implemented); `session-host/src/{vcs_history.rs (new), vcs, contract, owner, protocol, lib}.rs`; `src-tauri/{src/app.rs, src/contract.rs, src/lib.rs, build.rs, capabilities, permissions (12 new), tests/vcs.rs}`; `hosts/tauri3-wry/capabilities`; generated `contract.ts`; `src/bridge/{host, protocol}.ts`, `src/editor/{annotations.ts (new), Editor.tsx}`, `src/workbench/{VcsHistory.tsx (new), vcsHistoryModel.ts (new), App.tsx}`, `workbench.css`, `tests/vcsHistory.test.ts (new)`; `tools/ci/test-tiers.toml`; docs.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Provider-neutral paged history of a repository, file or folder (id, author, date, message) | `ide_vcs::history` (`HistoryScope`, `HistoryQuery` with an opaque cursor, `HistoryPage`, `RevisionInfo`); `VcsProvider::history`; capability `history`. Pages of at most 200; the core loads 100 at a time and keeps at most 5000 per view, 4 views | ide-vcs `a_merge_graph_reads_the_same_in_pages`; core `git_history_pages_a_merge_graph_and_answers_per_repository` (151 commits in pages, oldest view evicted) |
| Revision details, changed files, comparisons and historical content | `VcsProvider::revision` → `RevisionDetail` (message, parents, changed files with renames, the revision compared with; `:empty` for a first revision); core LRU of 32; comparisons reuse the 007 diff view with an `old_path` for renames; *Compare with Current* | core tests above and `a_synthetic_provider_shows_linear_history…` (`:empty` comparison); host `history_details_and_annotations_through_the_host` |
| Repository switching and context commands | Commands `vcs.history` (repository of the active file, or chosen when several), `vcs.fileHistory`, `vcs.annotate`; Explorer *Show History* on files and folders; a view names its repository and each repository answers for its own files | core and ide-vcs `each_repository_answers_for_itself_and_unborn_ones_are_empty` (nested and unborn repositories) |
| Per-line annotation in the gutter with author, time, revision, message; link to diff and history | `VcsProvider::annotate`, capability `annotation`; editor gutter (`annotations.ts`) labels the first line of each run; hovering shows the message; clicking opens the revision in the history view | Vitest `labels the first line of each run…`, `puts labels in the gutter…`; real app |
| Annotation of a selected revision | `AnnotateTarget::Revision`; read-only annotated view from the revision details (at most 4 open) | ide-vcs `blame_covers_unsaved_edits_older_revisions_and_detached_heads`; core `annotations_mark_unsaved…` |
| Uncommitted and unsaved lines marked accurately | The provider blames the saved file; the core maps lines from disk to the buffer with a diff: lines changed since the last save are *Unsaved*, saved lines not in HEAD *Uncommitted*; recomputed after edits (400 ms) and when the repository changes | core `annotations_mark_unsaved_and_uncommitted_lines_and_follow_edits`, unit `unattributed_lines_are_unsaved_or_uncommitted` |
| Lazy, cancellable, bounded | Nothing is read until a view or annotation is opened; results are taken by generation, so a new filter or an edit drops older answers; at most 8 annotated documents, 200k annotated lines, 2000 changed files per revision, 64 KiB per message; closing a view or turning annotation off frees it | core tests (eviction, off/close); unit `filters_are_bounded` |
| Providers declare support | `history`/`annotation` capabilities; commands and the Explorer item appear only when the owning provider offers them | synthetic provider test (history and annotation, no graph) |
| Git: commit DAG with merges, local/remote refs and tags | `git log --topo-order --parents --decorate=full`; `Lanes` lays out the graph (`GraphRow`); refs and tags shown on rows; provider capability `git.graph` | `a_merge_graph_reads_the_same_in_pages`, unit `a_merge_opens_and_closes_a_lane`, `decorations_become_refs` |
| Lanes preserved across pages; no whole-history load | The lane state travels in the cursor (`skip;lanes;from;path`); every page is read with `--skip -n` | `lanes_survive_the_cursor`, `cursors_round_trip_and_refuse_garbage`; the paged graph equals the one read at once |
| Filtering and search | Message and author filters (`--fixed-strings --regexp-ignore-case`, bounded, no control characters); a filtered list has no graph because parent lines would be wrong | `filters_narrow_the_list_without_a_graph` |
| Graph is a Git capability, not imposed on others | The view draws a graph only when rows carry one; the synthetic provider shows a plain list | `a_synthetic_provider_shows_linear_history_and_annotations_without_a_graph` |
| Renamed file history | `--follow --name-status -M`; paging continues from the last revision with the path it had there (`--follow` is wrong with `--skip`) | `a_renamed_file_keeps_its_history` (pages of 1 across the rename) |
| Detached HEAD, multiple repositories | History and blame read from HEAD whatever it points at | `blame_covers_unsaved_edits_older_revisions_and_detached_heads`, `each_repository_answers…` |
| Keyboard navigation and accessibility | History list is a `listbox` with `aria-activedescendant`, Up/Down/PageUp/PageDown/Home/End, Enter opens details, Escape closes; filters labelled; status line `role="status"`; only rows near the viewport are drawn | Vitest `draws only rows near the viewport and moves the selection by key`; real app |
| Bounded large-history fixture | 2000 commits via `git fast-import`, read in 11 pages, never more than one page at a time | `a_large_history_is_read_a_page_at_a_time` |

Real app (Xvfb, debug build): *Show History* on the workspace shows the merge graph with branch and tag labels; arrow keys move the selection and show the revision's files; Escape closes. *Toggle Annotations* shows `id author time` labels, and a newly typed line reads *Unsaved*.

### Corrective changes found while testing

| Problem | Cause | Fix |
|---|---|---|
| File history pages repeated or skipped revisions | `git log --follow` does not combine with `--skip` | Pages continue from the last revision shown, under the path it had there |
| Keys did not reach the history list in the real app | The list was not focused when the view opened | The list takes focus on open |

### Commands (Linux x86_64 VM, Rust 1.97.0, Git 2.43.0, Node 22, WebKitGTK, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace` | 688 passed, 0 failed (ide-vcs history 6 + 7 unit; core `vcs_history` 3 + 1 unit) |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `RUSTFLAGS="-D warnings" cargo check --all-targets --target x86_64-pc-windows-gnu` (ide-vcs, ide-core, session-host) | no warnings |
| `src-tauri`: fmt, clippy `-D warnings`, `cargo test` | clean; 83 passed |
| `session-host`: clippy, `cargo test` | clean; pass |
| `npm run check`, `npm test`, `npm run build` | pass; 1071 tests |
| `selftest.py`, `compat.py`, `input_check.py` (debug build) | pass; 42/42 |
| `python3 -m unittest` in `tools/ci` | pass |
| `npm run build` in `docs` | success |

Not run here: macOS and Windows (extended CI after push).

### Limitations

- A filtered history has no graph; the graph stops (plain list) past 64 lanes.
- File history follows one path (Git's `--follow`), not copies or a whole folder's renames.
- Annotation uses Git's default rename detection, no `-C` copy detection or ignored revisions file.
- The egui fallback has no history or annotation UI (ADR 0029).

## 010 — Shared three-way merge; Git submodules and worktrees

Commit `phase3(010): shared three-way merge; Git submodules and worktrees`. Design: [Version control § Conflicts and merge](../architecture/version-control.md#conflicts-and-merge) and [§ Submodules and worktrees](../architecture/version-control.md#submodules-and-worktrees-git), proposed [ADR 0039](../adr/0039-shared-conflicts-merge-submodules-worktrees.md). Dependencies 004, 006, 007, 008 and 009 are done.

**Changed:** `crates/ide-vcs/src/{merge.rs (new), git/conflicts.rs (new), git/modules.rs (new), git/operations, git/changes, git/mod, operation, provider, model, lib}.rs`, `tests/{conflicts.rs, modules.rs}` (new); `crates/ide-core/src/{vcs_merge.rs (new), vcs, vcs_ops, search}.rs`, `tests/{vcs_merge.rs (new), vcs.rs}`; `crates/ide-extensions/src/contracts.rs` (`sorite.vcs.conflicts` Implemented); `session-host/src/{vcs_merge.rs (new), vcs_ops, contract, owner, protocol, lib}.rs`; `src-tauri/{src/app.rs, src/contract.rs, src/lib.rs, build.rs, capabilities, permissions (7 new), tests/vcs.rs}`; `hosts/tauri3-wry/capabilities`; generated `contract.ts`; `src/bridge/{host, protocol}.ts`, `src/workbench/{MergePane.tsx (new), mergeModel.ts (new), VcsOperations.tsx, App.tsx}`, `workbench.css`, `tests/merge.test.ts (new)`; `tools/ci/test-tiers.toml`; docs.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Provider-neutral conflict model | Capability `conflicts`; `VcsProvider::conflict` → `ConflictInfo` (operation, kind, sides with role, label, detail and content, opaque token); `resolve_conflict(token)` refuses with `Stale` when the token no longer matches | core `a_synthetic_conflict_is_resolved_through_the_shared_merge_editor` (synthetic provider, no Git concepts) |
| Three-way editor: base/ours/theirs labelled for the operation, editable result | Merge pane above the file's own tab: three read-only side views with the provider's labels; the result is the document itself (language features, recovery, undo) | host `a_conflict_is_merged_and_resolved_through_the_host`; real app (below) |
| Conflict navigation; accept either or both where meaningful | Blocks parsed from the current text (`merge::blocks`, diff3-style markers, at most 10,000); *Go to Next/Previous Conflict*; *Accept* ours, theirs, both, base (base only when the block has one); *Merge Automatically* from the shared line merge (touching or overlapping changes conflict, as in Git) | unit `separate_changes_merge_cleanly`, `overlapping_and_touching_changes_conflict`, `shifted_lines_stay_aligned`, `blocks_are_found_taken_and_checked`, `crlf_and_missing_final_newline_are_kept`; Vitest `merge.test.ts` (5) |
| Manual edits and undo | A take is one undoable edit through the transaction path, keyed to the document revision (a stale revision is refused); manual typing needs nothing special | core synthetic test (take both, undo, reset) |
| Validate before marking resolved through the provider | Refused while unsaved or with marker lines (stray `<<<<<<<`/`>>>>>>>` count, a lone `=======` does not); the worker re-reads the disk, refuses if it differs from the buffer or has markers, then calls the provider; `Stale` reloads the sides | core tests: markers refused, unsaved refused, disk changed externally → Stale, token changed → Stale, then resolved |
| Git labels sides accurately in merge, rebase, cherry-pick | Merge: branch / `MERGE_MSG` name; rebase: *Upstream (onto X)* / *Your commit X*; cherry-pick: *Cherry-picked X*; revert: base *Reverted commit X*, theirs *Before X*; base *Common ancestor*; kind from the stages | ide-vcs `merge_conflicts_are_labelled_merged_and_resolved`, `rebase_and_cherry_pick_sides_say_what_they_are` |
| Stale and unsaved conflict protection | Token = stage entries + head in progress; resolve with an old token → Stale; deleted-by-us resolves to a deletion; Git's markers agree with the shared merge on the fixture | ide-vcs conflict tests; core `a_git_merge_conflict_is_resolved_and_disk_changes_are_caught` (also: merge opened after resolution fails plainly) |
| Submodules: `.gitmodules`, initialised/uninitialised, recorded vs checked-out, dirty/detached | `modules::declared` (unsafe paths dropped); `git.submodule-list` (recursive, ≤ 8 levels): recorded (`ls-files -s`) and checked-out (`rev-parse`) commits, modified and untracked from each submodule's hardened status, detached | `submodules_are_inspected_and_updated_only_when_asked`; unit `gitmodules_sections_are_read_and_unsafe_paths_dropped` |
| Init/update/sync, recursive inspection and updates | `git.submodule-init` (hardened), `git.submodule-update` (network, `--init`, optional `--recursive` with a warning), `git.submodule-sync`; nothing runs on open | same test: nested submodules with local remotes; recursive update refused without consent, then run |
| Add/remove with metadata review | `git.submodule-add` validates URL and path, refuses existing or declared paths, shows the `.gitmodules` entry; `git.submodule-remove` destructive (`deinit` + `rm`), refused while dirty | `submodules_are_added_and_removed_with_their_metadata_shown` |
| Parent/submodule navigation; separate status/stage/history/blame | Each initialised submodule is its own registry repository; list items open its history; parent shows the gitlink, the submodule its own changes | modules test: parent gitlink vs submodule staging, per-submodule history |
| Worktrees: list/branch, create/open/remove, branch already checked out, shared vs local state | `git.worktree-list` (also for bare/read-only; sharing note: refs, stashes, config shared, index and checkout own), `git.worktree-add` (refuses existing folder and a branch checked out elsewhere; `new_branch`), `git.worktree-remove` (destructive, never the current one), `git.worktree-prune`; `git.switch` also refuses a branch checked out elsewhere; *Add to Workspace* only for folders the provider lists (`related_folders`) | `worktrees_are_listed_created_and_branch_conflicts_refused`, unit `worktree_records_are_parsed`; host `a_listed_worktree_can_be_added_but_no_other_folder` |
| Explicit network/execution/destructive consent; shared file safety | Operations run through the ADR 0037 framework (plan, re-check, native confirmation, execution permission); `protocol.file.allow` is only added by tests via `with_operation_config` | modules tests (refusals before consent) |

Real app (Xvfb, debug build, Git 2.43): a merge conflict in `a.txt`; *Open in Merge Editor* shows *main / Ours*, *Common ancestor / Base*, *topic / Theirs* above the result with Git's markers and "2 conflict marker lines left"; *Go to Next Conflict*, *Accept topic*, save, *Mark Resolved* → notice "a.txt: marked resolved", the pane closes, `git status` shows `M  a.txt` with topic's text.

### Corrective changes found while testing

| Problem | Cause | Fix |
|---|---|---|
| *Go to Next Conflict* was missing from the palette while a merge was open | The palette's list of available commands was memoised without the merge state | The merge state is a dependency |
| *Mark Resolved* wrapped onto a second toolbar row at 1200 px | The bar wrapped instead of shrinking the title | The bar does not wrap; the title and long side labels shrink with an ellipsis |
| The pane stayed at "Reading the conflict…" after resolving | The core ends the session, and the page kept asking for it | An ended session closes the pane |
| Submodule removal failed after an uncommitted add | Git's `deinit` refuses a submodule the parent has not committed | Test commits the addition first; the refusal is reported as Git's |

### Commands (Linux x86_64 VM, Rust 1.97.0, Git 2.43.0, Node 22, WebKitGTK, Xvfb)

| Command | Result |
|---|---|
| `cargo test --workspace` | 702 passed, 0 failed (ide-vcs conflicts 2, modules 3, units 7; core `vcs_merge` 2) |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `RUSTFLAGS="-D warnings" cargo check --all-targets --target x86_64-pc-windows-gnu` (ide-vcs, ide-core, session-host) | no warnings |
| `src-tauri`: fmt, clippy `-D warnings`, `cargo test` | clean; 85 passed |
| `session-host`: clippy, `cargo test` | clean; pass |
| `npm run check`, `npm test`, `npm run build` | pass; 1076 tests |
| `selftest.py`, `compat.py`, `input_check.py` (debug build) | pass; 42/42 |
| `python3 -m unittest` in `tools/ci` | pass |
| `npm run build` in `docs` | success |

Extended CI on `5e334da`: run 48246841163 (Linux, macOS, Windows, real toolchains) and push run 48246842329 both passed.

### Limitations

- Git may join nearby conflicting changes into one marker block where the shared merge sees two; the blocks acted on are always the file's, and side highlights then do not apply per block.
- Non-textual conflicts have no automatic merge: save or delete the file as wanted, then mark it resolved. At most 8 merge sessions.
- Submodule recursion stops at 8 levels; update and add need network consent and execution permission.
- The egui fallback has no merge, submodule or worktree UI (ADR 0029).

## Checkpoint review after 010

Owner-requested targeted review of 001–010 before 011. Commits `phase3(review): …` (`a6ff671`, `5073806`) and this section. Data: [`phase-3-checkpoint-010.json`](./data/phase-3-checkpoint-010.json).

### Findings and fixes

| Area | Finding | Fix | Evidence |
|---|---|---|---|
| Filter discovery failure | Any non-`fatal` failure of `git config --get-regexp ^filter\.` (a malformed or unreadable configuration file, a timeout, too much output) was taken as "no filters", so the read could run with a filter left on | Only Git's silent exit 1 means "none"; every other failure refuses the read ("could not list the repository's filters, so Git was not run") | ide-vcs `filter_discovery_failures_and_late_filters_are_refused` (malformed config → refused, status refused, works again after repair) |
| Configuration changed between inspection and execution | The filter list is taken before the read; a filter added in between (for example through an `include.path` to a tracked file changed by a checkout) would not be overridden | After reads that can apply a filter (status, working-tree blame) the list is taken again; a new filter makes the result `Stale` and it is discarded. The core keeps the last status and reads again after the debounce | same test (late filter → `Stale`, then accepted once known); residual below |
| Concurrent index writes inside Sorite | Two stage/unstage requests, or a stage and *Mark Resolved*, could run Git at once in one repository and race for `index.lock`; staging and resolving were not refused while an operation (commit, rebase…) ran there | Index writes take a per-repository lock in the worker (quick clicks queue); stage/unstage and resolve are refused while an operation runs in that repository (or one nested in or around it), and an operation is refused while an index write is pending | core unit `writes_are_counted_per_repository_and_cover_nesting`; existing staging/merge tests |
| Index held by another Git process | Git's "Unable to create …/index.lock: File exists" was shown raw | Reported as "another Git process is using the repository (index.lock exists); try again"; the lock is never removed | ide-vcs `a_held_index_lock_is_reported_and_left_alone` |
| Stale state | Partial staging re-checks the index token before `update-index`; merge resolve re-checks the provider token and the disk; operations re-plan before running (unchanged, re-reviewed) | — | existing tests from 007, 008, 010 |
| Credential prompts | `ssh` could ask for a passphrase or host-key confirmation on the terminal Sorite was started from, stopping the process until its 30-minute deadline | Operations run `ssh` with `SSH_ASKPASS_REQUIRE=force` and a program that always declines, so it fails at once with SSH's message (OpenSSH 8.4+). Git's own prompts were already off (`GIT_TERMINAL_PROMPT=0`, empty `GIT_ASKPASS`) | ide-vcs `ssh_never_prompts_on_a_terminal` (fake `core.sshCommand` records the environment) |
| Secret redaction | Progress lines were redacted, but an operation's error text and summary (Git's messages can quote `https://user:token@host`) went to notices unredacted; bare GitHub/GitLab tokens were not recognised | Errors and summaries are redacted like progress; `ghp_…`, `gho_…`, `github_pat_…`, `glpat-…` are masked anywhere | ide-process `redacts_credentials` |
| Destructive safeguards and cancellation | Reviewed: destructive operations (branch, stash and tag delete, worktree and submodule remove) need native confirmation and are re-planned before running; cancellation kills the process tree; merge, history and diff jobs are cancelled on close or supersede | No change needed | `destructive_and_unconsented_requests_are_refused`, `a_hanging_remote_can_be_cancelled`, core cancellation tests |

### Benchmarks (advisory, Linux VM, Xvfb, llvmpipe)

Release builds of Phase 2.5H final (`77b2f93`, main) and this checkpoint (`5073806`), same machine and target directory, run back to back. Whole process tree = host, WebKit web and network processes and `bwrap`.

| Measure | 2.5H | Now | Note |
|---|---|---|---|
| Startup to ready, empty folder (median of 5) | 491 ms | 459 ms | |
| Startup to ready, `small.rs` (median of 5; runs) | 469 ms (441–605) | 580 ms (523–615) | Host and bundle start are unchanged; the time after the page script grew by ~50 ms (more panels and the version control, diff and history bridges at start). Investigate in 011 (start-up requests) |
| Startup to ready, 1 MB / 10 MB file | 504 / 668 ms | 580 / 685 ms | |
| Whole-tree PSS after start, `small.rs` | 249 MiB | 257 MiB | host +8 MiB (larger binary: `ide-vcs`, merge, history) |
| Idle 10 s whole-tree PSS (end) | 247 MiB | 254 MiB | |
| Typing to next frame, 100k-line file p50 / p95 / p99 | 16 / 23 / 30 ms | 15 / 20 / 25 ms | 300 keystrokes |
| Typing to next frame, 900k-line file p50 / p95 / p99 | 17 / 23 / 27 ms | 15 / 21 / 25 ms | |
| Idle CPU, 10 s window (median of 3, whole tree) | 0.09 s | 0.08 s | 0.0 s unfocused in both |
| Memory cycles 20 × 10 MB: start / after cycles / after 30 s idle | 234 / 520 / 368 MiB | 236 / 509 / 372 MiB | WebKit web process returns to ~150 MiB in both |
| Repository refresh, 20,000 files, 200 changed (provider status p50 / p95) | — | 33.6 / 37.9 ms | plain `git status` 26.1 / 31.9 ms: the difference is the filter discovery and re-check. `cargo run --release -p ide-vcs --example status_bench` |

### CI and builds

Extended run [48256527104](https://github.com/rowan-smith/Sorite/actions/runs/48256527104) on `5073806`: Rust on Linux, Windows and macOS, WebView candidate on all three, real toolchains, .NET SDKs, licences and advisories, documentation — all passed. The same run built the experimental archives for `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`, `aarch64-apple-darwin` and `x86_64-apple-darwin` (artifacts kept until 23 Dec 2026; a failed smoke test fails its job). Since `54b8655` these builds are made automatically after every passing push that touches the WebView app or its crates. Local: `cargo fmt`, clippy `-D warnings` and tests for `ide-process`, `ide-vcs`, `ide-core` pass.

### Remaining limitations

- The filter re-check detects a filter added during a read and discards the result; it cannot stop a filter that was added and used inside that window from having run. Reads stay protected against every filter configured when the read starts.
- `ssh` older than OpenSSH 8.4 ignores `SSH_ASKPASS_REQUIRE` and may still prompt on a terminal Sorite was started from (the operation's deadline still applies).
- Index writes are serialised within Sorite; a different Git process writing at the same time gets Git's own lock refusal, reported plainly.
- Ref-only operations that run hardened (branch, tag) do not repeat the filter check: they do not read file content.
- Startup with a file is ~50 ms slower than Phase 2.5H on this VM (advisory; no gate).
- Dependabot alerts in the reference hosts' lockfiles (`hosts/tauri3-wry`, `hosts/tauri2-servo`) remain an owner decision.

## 011 — Desktop shell, shared commands, editor groups and docking

Commits `37dfdd9` and `phase3(011): …`. Design: [WebView frontend § Docks, views and tabs](../architecture/desktop-web.md#docks-views-and-tabs-phase-3-task-011), proposed [ADR 0040](../adr/0040-docked-views-and-workspace-layout.md). Dependencies 002, 004 and 005 are done.

**Changed:** `crates/ide-core/src/config.rs` (`WorkbenchLayout` right side bar, panel view, `docks`, `order`, `zen`; `WorkspaceLayout`, `layout_for`, `set_layout`); `session-host/src/workbench.rs` (wire layout, per-workspace load/save); generated `contract.ts`; `src/workbench/{dock.ts (new), tabsModel.ts (new), App.tsx, workbench.css}`; `tests/{dock, tabsModel}.test.ts (new)`; `src-tauri/tests/workbench.rs`; docs, ADR 0040.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Multiple carets/selections, Rust-owned undo, canonical document across views (verify, no duplicate) | Already in place since 2.5 (007): `allowMultipleSelections`, undo through the core, split views of one core document (`split.ts`, `SyncRegistry`). Not rebuilt | selftest "multi.txt" check, `input_check` *Ctrl+Z undoes through the core*, 007 split tests |
| Line duplicate/move/delete | CodeMirror keys (Alt+Up/Down, Shift+Alt+Down, Shift+Ctrl+K) plus palette commands *Duplicate Line*, *Move Line Up/Down*, *Delete Line*; edits sync to the core, so undo is the core's | real app: *Move Line Down* moved line 1 below line 2, buffer marked modified |
| Split groups | The existing split (`view.splitEditor`, leader/follower of one core document) | 007 tests |
| Draggable and pinned tabs, reopen closed | `tabsModel.ts`: pinned first and skipped by *Close Others*; drag within the pinned or unpinned group; *Reopen Closed Editor* (20, skips open files, reopens from disk via the core); dirty close still asks | Vitest `tabs` (3); real app (pin mark, dirty close prompt, reopen) |
| Shell: central editor, run toolbar foundation, independent left/right rails and bottom panel | CSS grid with seven columns; right rail appears when a view is docked right; *Run* group (Build, Test, Debug, Stop) runs registry commands | real app screenshots |
| Dock, relocate, reorder, pin, hide, resize, toggle | `dock.ts` (`moveView`, `reorderView`, `toggleView`, `toggleDock`, `hideView`); rail/tab context menu; splitters for both side bars and the panel | Vitest `dock layout` (6) |
| Shortcuts, tooltips, accessible labels, focus restore | Rail buttons have `aria-label`/`title`/`aria-pressed`; menu key opens the view menu; collapsing the focused dock returns focus to the editor; commands in the palette | real app; Vitest |
| Distraction-free and reset | `zen` hides rails, side bars, panel and run toolbar; *Reset Layout* | Vitest; real app |
| Persistent global and workspace layout | Core keeps the global layout and per-workspace layouts (10); damaged values clamped | `layout_and_recent_folders_persist_and_recent_reopens_by_index` (clamping, docks validated, two workspaces keep their own); real app restart restored the right side bar |
| Default views per dock | Left: Explorer, Search, Run and Debug, Local History. Right: AI. Bottom: Problems, References, Tasks, Terminal, Output | `places views by default` |
| Lazy views; no hidden rendering; hiding does not kill sessions | Only a dock's shown view mounts; Problems are fetched only when shown; tasks, terminals and debugging are owned by Rust | Vitest; code path (`renderView`) |
| Shared commands | Layout, tab and line actions are registry commands; the toolbar calls existing ones | palette |
| egui fallback | Unchanged, builds (`cargo clippy --workspace`) | — |

### Commands (Linux x86_64 VM)

| Command | Result |
|---|---|
| `cargo clippy --workspace --all-targets -D warnings`, `cargo fmt --check` | clean |
| `src-tauri`: clippy, `cargo test --test workbench` | clean; pass |
| `npm run check`, `npm test`, `npm run build` | pass; 1085 tests |
| `selftest.py`, `compat.py`, `input_check.py` (debug build) | pass; 42/42; 4/4 |
| `npm run build` in `docs` | success |

### Limitations

- Views planned for later tasks (structure, tests, dependencies, documentation, resources, artifacts, profiling, notifications, run, build) are not registered yet; they join the registry with their tasks.
- Pinned tabs and the reopen list last for the session; the layout itself persists.
- Views move between the three docks; floating windows and tabbed groups inside a side bar are not offered.
- Hidden views were checked not to mount by code path and the real app; there is no automated DOM test in a real WebView for it.
- egui has no docks or right side bar (ADR 0029).

## 012 — Advanced semantic intelligence, refactoring and inspections

**Result:** done. Every advanced language feature is a request to the language server, sent only when the server advertises it. Each result is tied to a document revision. Every edit is one undo step or goes through review. Design: [ADR 0041](../adr/0041-advanced-semantic-intelligence.md) (proposed).

**Commits:**
- `4833a82`, `bd47e6e`, `331dcc4`, `9d8be54`: outline, breadcrumbs, occurrences
- `c9bcc2c`, `c7fa9d6`: folding ranges, inlay hints
- `9eb519b`, `dd84734`, `26ba8fa`: semantic tokens
- `b29ed21`: implementations and hierarchies
- `0fa8a58`: code lenses
- `341f149`: formatting settings
- `20c6fc1`, `1a00049`: snippet tab stops
- `bc4df67`: templates and sticky scroll
- `99260d7`: refactorings and imports
- `dcb57da`: inspections
- this commit: contracts, docs and ADR

**How each feature is built:**
- **LSP layer** (`ide-languages` `semantic.rs`): adds an operation that is sent only when the server advertises it, and caps its answer.
- **Core** (`ide-core` `semantics.rs`): stores one result tied to the document revision. Results are dropped when stale, and typing cancels requests in flight.
- **Session host:** converts results to UTF-16. Large results have their own commands: `semantic_outline`, `semantic_tokens` and `semantic_templates`.
- **Editor:** maps each result through edits that are not yet confirmed.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Document symbols, outline, breadcrumbs | `DocumentSymbols`, flattened with depth (at most 5,000 symbols, depth 32). An *Outline* view in the left dock; breadcrumbs above the editor | core `outline_and_occurrences_follow_the_document_revision`; bridge `outline_and_occurrences_reach_the_page_in_utf16`; Vitest; real app |
| Sticky scroll | `src/editor/sticky.ts`: headers of the enclosing scopes, at most 5. Scopes come from the outline, otherwise from indentation (scan bounded to 500 lines). Updated once per animation frame. *Toggle Sticky Scroll* | Vitest `sticky.test.ts` (indentation, outline, bound); real-app screenshot |
| Folding, bracket matching | Server `FoldingRanges` replace indentation folding when present; bracket matching is CodeMirror's (as before) | core `folding_ranges_and_inlay_hints_follow_the_revision`; Vitest |
| Occurrences and related declarations | `DocumentHighlight` at the asked offset, read and write marks, at most 1,000 | same tests; real app |
| Search matches | All matches of the find bar (unchanged since 2.5 task 007) | existing find tests |
| Inlay hints | Visible lines with a 60-line margin; labels at most 120 chars, with control characters removed | core and bridge tests |
| Semantic tokens with delta and cancellation | Deltas against the kept set; fall back to the whole set when a delta does not fit; at most 200,000 tokens | core `semantic_tokens_use_deltas_and_fall_back_to_the_whole_set`; `token_edits_apply_in_order_and_refuse_bad_ranges` |
| Call and type hierarchy, implementations, usages | Two-step requests become location lists; one implementation navigates; usages are *Find References* | core `implementations_and_call_and_type_hierarchies_become_location_lists` |
| CodeLens; server commands allowlisted | Lenses resolve one at a time, at most 200. Only the location commands in `CLIENT_LENS_COMMANDS` run; nothing is sent with `workspace/executeCommand` | core `code_lenses_resolve_and_only_allowlisted_commands_run`; bridge refusal test |
| Extract (variable, function, method, interface), change signature, rename, moves, safe delete | *Refactor…*, *Extract…*, *Move…*: the server's code actions asked for by kind and filtered again on arrival, then reviewed. Rename and safe delete are reviewed proposals; file operations use resource transactions (004) | core `refactorings_and_imports_are_the_servers_code_actions_filtered_by_scope`; existing rename and resource tests |
| Imports, unused imports, bulk fixes | *Organize Imports*, *Remove Unused Imports*, *Fix All*: whole-file code actions; a single action goes straight to review | same core test (quick fix with another title not offered; empty scope gives a notice) |
| No fake semantic text replacement | No refactoring is done by text rules: an empty answer is a notice | same test; ADR 0041 |
| Completion insert/replace, resolve, additional edits, auto imports, docs | Insert mode for insert/replace edits; resolve before accepting; additional edits are shifted and checked; documentation in the popup (2.5 task 007) | core `resolved_import_edits_snippets_and_refused_edits` |
| Linked snippet tab stops | `expand_snippet_fields`: stops in order with `$0` last, linked copies, mirrored placeholders. The core selects the first stop (linked copies as extra selections); Tab and Shift+Tab move between stops, Escape leaves; one undo step | `snippet_fields_are_linked_and_ordered_with_the_final_stop_last`; core snippet test (undo ends the session); Vitest `snippets.test.ts`; real app |
| Live and surround templates | `[[template]]` settings plus built-in bracket and quote surrounds. Tab after a prefix expands it; *Surround With Template…*; indentation follows the line; refused when the text changed | core `live_and_surround_templates_expand_with_tab_stops_and_undo_as_one_step`; bridge `templates_expand_in_utf16_with_linked_stops_and_refuse_stale_text`; Vitest; real-app screenshots |
| Language-aware indentation, format on save and range | `[editor]` and `[language.<id>]` `tab_size`, `insert_spaces`, `format_on_save`. Saving waits for formatting but never depends on it | core `format_on_save_range_formatting_and_language_indentation` |
| Inspections, severity, profiles, suppressions, lint diagnostics | `[inspections]` levels in base rules or a named profile, plus glob suppressions. A rule is `source/code`, `code` or `source`. Lint diagnostics from servers get the same treatment. The Problems menu writes settings, and open editors follow at once | `inspections::tests`; core `inspection_levels_profiles_and_suppressions_follow_the_settings`; Vitest `problems.test.ts` |
| Reviewable individual and bulk fixes | Quick fix (individual) and Fix All or Remove Unused Imports (bulk) are proposals for review | core tests above |
| Bounded background scheduling | One request per feature per document; visible-line windows; rest delays (occurrences 250 ms, outline 400 ms); lens resolve one at a time; answers capped | ADR 0041; tests above |
| Revision, project and service generation, cancellation | Results are keyed by document revision and server generation; typing cancels through tickets | existing ticket tests plus each feature test |
| No unsupported requests | Capability gates on every new operation | `servers_without_a_capability_are_not_asked` covers every 012 operation |

**Contracts.** `sorite.semantic.advanced`, `sorite.semantic.inspections` and `sorite.semantic.refactor` are now implemented.

### Commands run (Linux x86_64 VM)

| Command | Result |
|---|---|
| `cargo clippy -p ide-core -p ide-languages --all-targets -D warnings`; `src-tauri` clippy `--all-targets -D warnings` | clean |
| `cargo test --workspace` (after `99260d7`) | all pass (72 result lines, no failures) |
| `cargo test -p ide-core --test semantics`; `-p ide-languages`; `-p ide-extensions` | 18 pass; all pass; pass |
| `src-tauri`: `cargo test --test language --test documents`, contract test | 7 and 15 pass; pass |
| `npm run check`, `npx vitest run`, `npm run build` | pass; 1,096 tests; pass |
| Real app (`sorite-web` debug, Xvfb, fake server) | templates with linked stops, surround, sticky scroll: screenshots in the project files |

### Limitations

- Real language servers were not run for the new features; that would be the extended tier's opt-in rust-analyzer test. Behaviour was checked against the fake server.
- Completion always uses insert mode; replace mode is not offered.
- Sticky scroll headers are plain text, without syntax colours.
- Suppressions are settings, not inline comments; inline comments come from the server's quick fixes.
- Performance was not measured for 012 (advisory). New work is bounded per visible range or per revision, and runs after a rest.

## 013 — Supporting files, shared schemas and EditorConfig

**Result:** done. The shared core detects, parses, checks and navigates configuration, documentation, lockfiles, Git files and EditorConfig. No language server, toolchain or AI is needed. Schemas come from one registry with provenance, and nothing is downloaded without a native confirmation. Design: [ADR 0043](../adr/0043-supporting-files-in-the-core.md) (proposed); [Supporting files](../architecture/supporting-files.md).

**Commits:**
- `ec46675`, `adcddae`: detection and highlighting
- `db0be14`: structured model
- `2565220`, `4caa686`, `b546b6f`, `aee90f7`: schemas
- `e4b31b9`, `31db36c`: Markdown and preview
- `ab6b4b6`: CI lockfile fix
- `1bf6181`: line formats and lockfiles
- `9382e4a`: Git files, EditorConfig, JSON formatting, YAML anchors
- `2cd8b9c`: schema quick fixes, project associations
- this commit: contracts, docs, ADR

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Detection by name, glob, extension, convention, override, bounded content; unknown = plain text | `formats.rs`; `[files.associations]`; first 1,024 bytes | core `supporting_files_are_detected_by_name_convention_override_and_content` |
| Lazy parsing and highlighting independent of schemas, toolchains, AI | Worker `StructuredService` posts at poll; tree-sitter grammars; no server needed | core `structured_files_get_diagnostics_outline_and_folds_without_a_server` (no server, AI off) |
| Diagnostics incl. duplicate keys; stale results rejected | Analysis per revision; problems cleared when fixed | same test ("nothing stale survives"); `json_syntax_errors_and_duplicates_are_located` |
| Completion, values, enums, hover, required properties | Schema caret contexts; required first | `schemas_validate_complete_describe_and_download_only_when_asked`; `github_actions_completion_offers_job_keys_and_values` |
| Outline, folding, breadcrumbs, indentation, brackets | From the analysis (breadcrumbs use the outline); EditorConfig indentation; CodeMirror brackets | core tests above; `editorconfig_is_applied_to_typing_formatting_and_saving` |
| Format, references, reviewable fixes | JSON/JSONC formatter; YAML anchor references; schema value quick fixes reviewed as code actions | `yaml_anchors_navigate_and_json_formats_in_the_core`; `schema_values_get_reviewable_quick_fixes` |
| YAML: sequences, maps, scalars, block scalars, anchors/aliases/tags, multi-document, version; no construction; bounded aliases and depth | `yaml.rs` on saphyr events; one node per alias | `yaml_structure_types_anchors_and_documents`; `yaml_errors_duplicates_and_alias_bombs_are_bounded` |
| TOML: tables, array tables, dotted keys, inline, types, dates, conflicts; types kept | `toml.rs` on `toml_edit` spans | `toml_types_tables_and_conflicts` |
| Strict JSON vs JSONC | Comments and trailing commas only in JSONC | `strict_json_and_jsonc_differ_on_comments_and_trailing_commas` |
| Markdown: structure, fenced code injection, links/images, outline, anchors, path completion, broken links, lint, safe preview with source sync, front matter by schema | `markdown.rs`, `syntax.rs` injections, `render_preview`, Markdown Preview view | `markdown_links_outline_front_matter_and_preview_without_a_server`; `markdown_highlights_embedded_code_inline_runs_and_front_matter`; bridge `markdown_preview_is_inert_and_links_open_inside_the_workspace`; Vitest `markdownPreview.test.ts` |
| No active HTML or script, no silent remote fetch | Escaped HTML, raw HTML as code, image placeholders, `data-href` links, page CSP | same tests (script/HTML fixtures) |
| Lockfiles by actual format; generated warning; structure, version, source; navigation hook; no regeneration; bounded | `lockfile.rs` (10 formats), `locked_package_at`, status-bar badge, first-edit warning | `lockfiles_and_line_formats_without_a_server` (one fixture per dialect); Vitest `languageStatus.test.ts` |
| Git files: highlighting, suggestions, explain and navigate matches with the shared matcher, no false invalid or redundant; attributes docs; `.gitmodules` navigation | `lines.rs`, `linefiles.rs` | `git_files_explain_document_and_complete`; `nested_ignore_patterns_agree_with_git` (real `git ls-files`) |
| EditorConfig hierarchy and precedence; indent style/size, tab width, EOL, final newline, trailing whitespace; unsupported reported | `editorconfig.rs`; applied on typing, formatting and save | `editorconfig::tests`; core `editorconfig_is_applied_to_typing_formatting_and_saving`; typing vectors (tabs); Vitest |
| Schema registry: exact, glob, project, user, local, document reference; provenance; bundled, offline cache; explicit refresh and override | `ide-schemas` `Associations` + `ProjectAssociations` (`.sorite/schemas.toml`); status-bar schema badge; *Download Schema* | `document_reference_user_bundled_and_content_in_order`; `project_schema_associations_rank_below_the_users_and_follow_edits` |
| Initial verified schemas; recognised .NET/C++/Rust files; nothing invented | 19 upstream schemas with source, licence and SHA-256; files without a schema get syntax features only | `every_bundled_schema_parses_and_is_recorded`; `repository_files_validate_cleanly` (this repository's workflows, manifests, tsconfig, package.json) |
| JSON Schema validation for YAML and TOML; syntax vs schema errors | `schema.rs`; code `schema` vs `syntax` | `broken_files_get_real_problems`; core schema test |
| Explicit download permission; no upload; HTTPS, destination and path checks; bounded refs, cycles, size, depth, time, problems, cache; cancel | `fetch.rs` policy and limits; native confirmation in `schema_download`; validation bounds | `destination_policy`; `downloads_follow_references_and_redirects_within_bounds`; `oversized_non_json_and_redirects_to_refused_places_fail`; `recursive_references_and_huge_inputs_are_bounded`; core test with an authorised local HTTP fixture |
| Upstream schema and grammar redistribution verified | Licences recorded; notices in Supporting files; `cargo deny` | docs table; `cargo deny` in CI |
| No unrelated language server activation | The core serves these files itself; no server is started for them | core tests run without any server configured |

**Contracts.** `sorite.files.format`, `sorite.files.embeddedRegions` and `sorite.files.schema` are now implemented.

### Commands run (Linux x86_64 VM)

| Command | Result |
|---|---|
| `cargo clippy --workspace --all-targets -D warnings`; session-host and `src-tauri` clippy | clean |
| `cargo test --workspace` (at `9382e4a`); `cargo test -p ide-core -p ide-schemas` (at `2cd8b9c`) | all pass |
| `cargo test -p ide-core --test supporting_files` | 12 pass |
| session-host `cargo test`; `src-tauri` `cargo test` (Xvfb) | all pass |
| `npx tsc --noEmit`, `npx vitest run` | pass; 1,411 tests |
| `docs` `npm run build` | success (existing CSS minimizer warning only) |

### Limitations

- YAML and TOML are not reformatted; there is no lossless formatter for them yet. JSON and JSONC are.
- Quick fixes cover schema value replacements only. Missing required properties are completed, not inserted by a fix.
- The CodeMirror indentation facets are not reconfigured per document. The core's typing, conveniences and formatting follow EditorConfig.
- Errors in the project association file are reported when it is read from disk, not while it is being edited.
- Dependency navigation from lockfiles and manifests is completed in task 028. Schema cache accounting is task 030.
- Performance was not measured for 013 (advisory). All analysis is bounded and runs on a worker after edits.

## 013A — Shared toolchain model, discovery and launch environment

**Result:** done. One language-independent service finds SDKs, compilers, runtimes, language servers, debug adapters and supporting tools. It works for a desktop launch, starts nothing for ecosystems the workspace does not use, and never runs a workspace binary without execution permission. Design: [ADR 0059](../adr/0059-shared-toolchain-discovery.md) (proposed); [Toolchain management](../architecture/toolchains.md#discovery-as-built).

**Commits:**
- `1045520`: `ide-toolchains` crate
- `60f625a`: ecosystem probe data, core service, settings
- `2ff9939`: bridge
- `fdb006e`: package-manager command folders, workspace and project override files
- this commit: measurement example, docs, ADR

**Decisions:**
- `ide-toolchains` depends on `ide-process`, `serde`, `toml`, `regex` and `log`, and on no language crate (amendment (b)).
- Probe files live with their ecosystems in `ide-languages` and `ide-vcs` until 013D moves them.
- The login-shell import is off by default.
- Folder override files need execution permission.
- Project overrides rank first for the whole snapshot. Per-project choice is 013B.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Typed model: kinds, installation, origin | `model.rs` (`ToolKind`, `Installation`, `Origin`, `Health`, `Diagnostic`, `Snapshot`) | `ide-toolchains` unit tests; `precedence_ordering_is_total_and_stable` |
| Declarative probes per ecosystem: OS, package-manager, version-manager and vendor locations | `probe.rs` format 1; 8 probe files; shared package-manager folders in `discover.rs` | `probe_sets_are_data_and_are_checked`; `version_managers_are_found_with_path_reduced_to_system_folders`; `vendor_locators_use_the_registry_and_fixed_programs` (fake registry, `java_home`-style locator); `package_manager_folders_are_searched_when_path_misses_them` (Linuxbrew, `/usr/bin`, Scoop shims, WinGet links); `ide-languages` `desktop_launch_still_finds_rustup_pyenv_nvm_and_user_dotnet` |
| Overrides per user, workspace and project, validated, shown with source | Settings `[[toolchains.override]]`; `.sorite/toolchains.toml` (`overrides.rs`); `Origin::Override(scope)` | `overrides_win_are_validated_and_shown_with_their_source`; `overrides::tests`; core `user_overrides_and_the_login_shell_path_are_used`, `folder_override_files_apply_only_where_programs_may_run` |
| Several versions and architectures listed; no silent pick | `Snapshot::choice` returns `Ambiguous`; architectures from headers | `several_versions_are_listed_and_equal_ones_are_not_picked_silently`; `arch::tests`; `broken_wrong_architecture_and_dangling_tools_are_diagnosed` |
| Launch environment; opt-in, cached, time-limited shell import shown in diagnostics | `launch.rs`; core `ShellImport` state; `toolchain_list.shellImport` | `launch_kind_from_the_environment`; `slow_large_failing_and_interactive_shells_are_bounded`; `the_system_shell_gives_its_environment`; core `the_login_shell_is_not_run_unless_turned_on` |
| Versions from metadata first; `--version` only outside the workspace, supervised and bounded | Version rules file → path → command; `may_run`; `SupervisedRunner` | `versions_are_read_from_metadata_first_and_workspace_binaries_are_not_run`; `launchers_are_never_run_and_commands_are_bounded`; core `discovery_is_lazy_and_starts_with_the_projects_ecosystem` (workspace Python not run until trusted) |
| Rediscovery on request and on version-file or override-file changes, never on a timer | `toolchains_rediscover`; `toolchains_paths_changed` from the watcher; `.sorite` folders watched while discovery is on | core `a_version_file_change_rediscovers`; `folder_override_files_apply_only_where_programs_may_run` |
| One diagnostic shape with searched locations | `Diagnostic::message` (tool, reason, at most 12 places) | `diagnostics_name_the_tool_reason_and_places` |
| Worker, generations, cancellation, immutable snapshots | Core worker thread; generation check; `cancel` flag | `cancellation_stops_between_tools`; core tests |
| `find_on_path` kept as lowest-precedence probe | `Origin::Path` last | precedence test |
| Bridge: read-only listing, one change event, contract digest | `toolchain_list`, `toolchain_rediscover`, `toolchainsChanged`, capability `toolchains`; contract regenerated | `src-tauri` `the_listing_activates_discovery_and_follows_snapshots`; contract test |
| Lazy per ecosystem; nothing for unused ecosystems | Activation by projects, VCS or listing | core laziness test (only `python` active); bridge test (no event before the listing) |
| Bounds with overload behaviour | `Limits`; `truncated` flag; wire caps of 2,000 installations and 500 diagnostics | `discover.rs` limits; bridge truncation flag |
| Secrets: environment values never logged or sent to the page | `Host` `Debug` prints only a count; the wire carries the shell path, entry and variable counts only | `hosts_hide_values_and_split_their_path` |
| No edits to `PATH`, profiles or registry; no network | Read-only discovery; registry reads through `reg query` | code inspection; no network code in the crate |
| Snap and Flatpak tools reported as possibly confined | `Health::Confined` | `broken_wrong_architecture_and_dangling_tools_are_diagnosed` |
| No provider behaviour change | Providers untouched | `cargo test --workspace` passes |

### Measurements (advisory)

`cargo run --release -p ide-languages --example toolchain_discovery`: all 7 language probe sets on Linux x86_64, a 4-vCPU VM. "Empty" is a synthetic home with no system folders. "Provisioned" adds 3 rustup toolchains, 5 pyenv Pythons, 3 nvm Nodes, 3 .NET SDKs and 2 SDKMAN JDKs. "This machine" is the real VM, with commands allowed. The fifth run of five is shown.

| Machine | Wall time | Processes started | Folders read | Files read | Installations | Missing |
|---|---|---|---|---|---|---|
| Empty | 0.7 ms | 0 | 0 | 0 | 0 | 31 |
| Provisioned | 1.0 ms | 0 | 9 | 4 | 31 | 20 |
| This machine | 336 ms | 16 | 109 | 14 | 28 | 9 |

The synthetic machines keep the VM's own system folders out (`Host::system_root`). On a real machine, the time goes to the 16 version commands for system tools whose version no file states (system `python3`, `node`, `java`, `clang`…). They run on the worker only. An unused ecosystem starts no process (core laziness test).

### Commands run (Linux x86_64 VM, rustc 1.97.0)

| Command | Result |
|---|---|
| `cargo test -p ide-toolchains` | 13 + 2 integration tests and 12 unit tests pass |
| `cargo test -p ide-languages --test toolchain_probes`; `cargo test -p ide-core --test tool_discovery` | 2 and 5 pass |
| `cargo test -p ide-core --test watch --test files --test vcs --test supporting_files` | pass |
| `src-tauri` `cargo test --test toolchains --test capabilities --test owner --test ipc_fuzz`; `--lib` (contract) | pass |
| clippy `-D warnings` (workspace crates touched, session-host, `src-tauri`); `cargo check --target x86_64-pc-windows-gnu` with `-D warnings` | clean |
| `npx tsc --noEmit`; `npx vitest run` | pass; 1,413 tests |
| `docs` `npm run build` | success (existing CSS minimizer warning only) |

### Limitations and unverified behaviour

- Providers, tasks and Git still use their own `PATH` lookups. Migration is 013D. Requirement files and per-project resolution are 013B.
- Discovery ran on Linux only. The macOS and Windows probes (Homebrew prefixes, `xcode-select`, `java_home`, registry, `vswhere`, Scoop, Chocolatey, WinGet) are covered by synthetic trees, a fake registry and a fake locator. The extended CI runs the same tests on macOS and Windows runners. No physical macOS or Windows machine was used.
- The manual check (a desktop launch on each OS lists the same tools as a terminal) is pending physical hardware. The Linux equivalent is automated with `PATH` reduced to a system folder.
- The login-shell import is Unix only. On Windows, desktop and terminal launches share the user's `PATH`.
- The snapshot is not persisted between sessions (optional in the task).
- The page has no toolchain view yet; 013D adds it.

## 013B — Project requirement detection and version resolution

**Result:** done. Each project's version files are read statically into generic constraints and resolved against the installed snapshot by a pure function, which always gives an explanation. IDE-side services are resolved separately, and their installation reaches only their own process. Design: [ADR 0060](../adr/0060-requirement-roles-and-resolution.md) (proposed); [Resolution as built](../architecture/toolchains.md#resolution-as-built).

**Commits:**
- `f977347`: constraints, resolution, service environment
- `7fffdab`: readers
- `2578e63`: core
- `b03b824`: bridge
- `cbff28d`: target architecture
- this commit: docs, ADR

**Decisions:**
- Readers live in `ide-languages` `provider/requirements.rs` until 013D splits them per ecosystem.
- `ide-toolchains` stays format-free.
- Per-tool choices extend the existing user-local `toolchains.toml` (format 1, new `tool` table, backward compatible).
- The page chooses by candidate index and the executable it saw, never by sending a path.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Two roles, resolved independently | `Role::{Project, Service}`; `Ide::resolve_service` ignores project choices | core `a_service_runtime_is_resolved_apart_from_the_projects_sdk` |
| Version files read statically (Rust, .NET incl. `rollForward`, `allowPrerelease`, `paths`; target frameworks; Python incl. `.venv` and conda; Node incl. `engines`, `packageManager`; Java incl. `.sdkmanrc`, Maven and Gradle; `.tool-versions`, `mise.toml`; CMake presets) | `provider/requirements.rs` | `every_recognised_file_gives_its_constraint_and_explanation` (27 rows: constraint text, source file, line) |
| Constraint model: exact, range, channel, roll-forward; per-ecosystem rules as data and small functions | `Constraint`, `Comparator`, `RollForward` with `band`; `semver_range`, `pep440`, `maven_range` | `roll_forward_follows_the_documented_policies`; `prefixes_ranges_and_exact_versions_pick_the_newest_that_fits`; `ranges_parse_like_their_ecosystems` |
| Property tests for matching and roll-forward | Seeded generator (no new dependency) | `matching_properties_hold_for_random_versions` (500 cases) |
| Result: choice or none with reason and nearest; always explained | `Resolution { outcome, explanation, nearest, problems }` | `prefixes_ranges…` (nearest), `unresolved_and_broken_installations_are_explained` |
| Per-project choice saved in user state; a file can never name a path to run | `Ide::select_project_tool` (only discovered installations); `paths` and `path` refused; CMake paths reduced to names | core `choices_are_saved_per_project_and_only_discovered_tools_can_be_chosen`; `malformed_and_refused_files_are_problems_not_guesses`; bridge `requirements_and_choices_through_the_host` (stale index refused) |
| Compatibility checks reported as diagnostics | Override or choice that does not fit; architecture against `PlatformTarget` or `RuntimeIdentifier`; secondary requirements checked against the deciding one | `overrides_and_selections_win_but_mismatches_are_reported`; `a_tool_for_another_architecture_than_the_target_is_reported`; `a_declared_target_architecture_is_kept`; bridge test (choice outside `global.json` reported) |
| Shared installations | Resolution picks from the one snapshot; compatible projects get the same installation | `nested_nvmrc_files_resolve_per_project` (one nvm tree, two projects) |
| Pure resolution, no tool run | `resolve` takes data only | all resolution tests run without processes; `toolchain_probes` asserts `spawned == 0` |
| Service runtime only in the service's environment | `service_environment` from probe `environment` data | `services_get_their_own_environment`; core test (`DOTNET_ROOT` for the .NET 10 runtime, project SDK unchanged) |
| Re-read on watcher events, invalidated by generation | `requirements_paths_changed`; generation check in `requirements_tick` | core `editing_a_version_file_is_picked_up_and_conflicts_are_reported` |
| One query for providers | `Ide::project_toolchains`, `Ide::resolve_service` | core tests; providers switch in 013D |
| Bounded, untrusted input | 256 KiB per file, 16 ancestor levels inside the workspace folder, 64 requirements and 256 projects per run, 20 candidates on the wire; parsers' nesting limits | oversized and 10,000-deep inputs in `malformed_…`; `version_files_are_found_upwards_within_the_workspace_folder_only` |
| Lazy | Nothing is read until `project_toolchains` is first asked | core tests (reading starts on the first request) |
| .NET 8 project beside a .NET 10 service | Fixture with SDKs 8.0.404 and 10.0.100, runtimes 8.0.11 and 10.0.1 | core test above (Linux); CI runs it on macOS and Windows in the extended tier, except that this core test is Unix-only because its fixture uses shell scripts |
| Monorepo with nested `.nvmrc` | | `version_files_are_found_upwards…`, `nested_nvmrc_files_resolve_per_project` |
| Existing Rust, .NET and Python fixtures unchanged | Providers untouched | `cargo test -p ide-languages` passes |

### Commands run (Linux x86_64 VM, rustc 1.97.0)

| Command | Result |
|---|---|
| `cargo test -p ide-toolchains` | 20 unit, 13 + 2 integration pass |
| `cargo test -p ide-languages --lib requirements`; `--test toolchain_probes` | 7 and 3 pass |
| `cargo test -p ide-core --test project_requirements --test tool_discovery --test toolchains` | pass, twice |
| `src-tauri` `cargo test --test toolchains --test capabilities --test ipc_fuzz`, contract | pass |
| clippy `-D warnings` on the changed crates, session-host, `src-tauri` | clean |
| `npx tsc --noEmit`; `npx vitest run` | pass; 1,413 tests |
| `docs` `npm run build` | success (existing CSS minimizer warning only) |

### Limitations and unverified behaviour

- Providers, tasks and language servers do not consume the resolution yet (013D). Today they keep their own reading of `global.json` and interpreters.
- The following stay unresolved, by design: Node `lts` aliases (they need the 013C release catalogue), conditional or computed target frameworks, Gradle versions computed by the build, CMake toolchain files, and pyenv names that are not versions.
- The service-versus-project core fixture runs on Unix only, because its synthetic `dotnet` is a shell script. The pure resolution tests run on every OS in CI. No physical macOS or Windows machine was used.
- Resolution cost was not measured separately. It is a pure computation over at most 64 requirements and the bounded snapshot, done on request on the owner thread.

## 013C — Sorite-managed tool installations with verified acquisition

**Result:** done. Sorite can download, verify, install, repair and remove user-local tools from a catalogue it ships. Each download is confirmed natively (naming the host), or covered by consent the user remembered for that source. Installed tools are found by discovery with the `managed` origin. Design: [ADR 0061](../adr/0061-managed-tool-installations.md) (proposed); [Installation as built](../architecture/toolchains.md#installation-as-built).

**Commits:**
- `012dda9`: installer core: catalogue, fetch, verification, unpacker, journal, locks, managed discovery
- `c5fad6e`: Windows fixes to the 013A discovery tests (found by extended CI 48341925294)
- `5e0bdd5`: session jobs, consent, bridge, native confirmation, Toolchains view
- this commit: real-install test, CI steps, docs, ADR

**Decisions:**
- Every source is off by default (`[toolchains] sources`). Turning one on by default needs the owner.
- The catalogue is compiled in. Refreshing it over the network waits for a catalogue signing key, which depends on release signing (gated).
- No catalogued vendor signs its archives in a scheme Sorite verifies. The pinned SHA-256 is the anchor, plus Node's `SHASUMS256.txt` checked at install time and the .NET SHA-512 from `releases.json`. The plan dialog says so.
- The bundle class exists, but nothing is bundled (Phase 5 018).
- Guided tools (Python, rustup, MSVC) show the vendor page. The page cannot open external links, so the URL is shown as text.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Catalogue: tool, versions, platforms, URL, SHA-256, signature scheme, licence, class | `install/catalogue.rs`, `catalogue.toml` (Node 26.15.0, .NET SDK 10.0.405, three guided tools, Java discover-only) | `the_bundled_catalogue_is_reviewed_and_pinned`; `catalogues_with_foreign_hosts_or_bad_hashes_are_rejected` |
| Licence review per entry, dated | `licence_review` required by the parser; reviews of 2026-12-09 | same tests; [table](../architecture/toolchains.md#installation-as-built) |
| Plan shown in a native confirmation | `Ide::toolchain_plan`; `src-tauri` `toolchain_install` dialog with host, URL, size, licence, destination, verification | bridge `managed_installs_need_the_native_confirmation` |
| Content-addressed cache with resume | `fetch::download` (`<sha256>.part`, `Range`) | `a_truncated_transfer_resumes` (requests from 0, then 100) |
| Checksum and signature (vendor list) verification, no override | `verify_file`, `cross_check` | `checksum_mismatch_deletes_the_download`; `vendor_checksum_list_must_agree` |
| Staging, atomic rename, manifest with provenance | `install()`, `Manifest` | `installs_verifies_and_records_provenance` |
| Update, repair, removal (refused while in use), rediscovery | repair = re-verify and replace; `Ide::toolchain_remove` checks live language services; jobs end with rediscovery | `an_interrupted_repair_rolls_back_to_the_old_installation`; `removal_is_refused_while_in_use_and_survives_a_crash`; core `approved_downloads_install_managed_tools_that_discovery_finds` |
| Progress, cancellation at every stage | stage and byte progress, at most 10 updates a second; cancel checked in the lock wait, transfer, hashing and unpacking | `a_stall_stops_and_cancel_is_prompt` (cancel in under 3 s) |
| Crash recovery from a journal | `Journal` stages; `recover()` | `crashes_at_every_stage_recover_without_a_healthy_half_install` (4 stages) |
| Offline | connection failures reported as `offline`; installed tools untouched | `offline_reports_clearly_and_installed_tools_keep_working` |
| Lazy | nothing is read or fetched until the view or a command asks; recovery runs on first use | core tests |
| Guided tools: no automated acceptance | `class = "guided"` with a vendor page; plan refused | `disabled_sources_and_guided_tools_are_never_downloaded` |
| Behind a trait; local HTTP fixture; synthetic catalogue | `Fetcher` trait; `UreqFetcher::with_loopback_origin` (tests) | all installer tests |
| One lock per tool-version across windows | OS file lock (`File::try_lock`) | `two_windows_installing_the_same_tool_install_it_once` (one download) |
| Bounded, traversal-safe unpacker for 021 | `install/unpack.rs` | `hostile_archives_are_refused` (traversal, absolute, drive, links out, write through link, hard link, device, bomb, oversized, too many, duplicate); `set_id_bits_are_never_created`; `zip_archives_unpack_and_hostile_ones_are_refused` |
| HTTPS only, host allowlist, no off-host redirects, no credentials | catalogue check; `open()` re-checks each redirect | `redirects_stay_on_the_source_host` |
| Two concurrent transfers at most | global slots | `at_most_two_transfers_run_at_once` |
| Consent names the host, remembered per source, revocable | `<config>/toolchain-consent.toml`; `toolchain_manage` `forgetSource` | core test (survives restart, then revoked) |
| No writes outside data and cache folders | layout under `<config>` | `installs_verifies…`; core test checks the temp root |
| Interrupted install never healthy | manifest written before the rename; discovery requires it | `discovery_finds_completed_managed_installs_only` |
| One real install per downloadable class, then found | `real_installs_from_the_bundled_catalogue` (`--ignored`, extended tier on Linux and macOS) | passed here (see measurements) |

### Measurements (Linux x86_64 VM, this container's network, one run each; advisory)

| Tool | Download | Install time | Unpacked |
|---|---|---|---|
| Node.js 26.15.0 linux-x64 | 63.9 MB | 4.6 s | 227.2 MB, 4,744 files |
| .NET SDK 10.0.405 linux-x64 | 243.2 MB | 15.6 s | 645.0 MB, 4,907 files |

Install time includes download, both hashes, unpacking with per-file hashing, and the rename. It is dominated by the network.

### Commands run (Linux x86_64 VM, rustc 1.97.0)

| Command | Result |
|---|---|
| `cargo test -p ide-toolchains` | 41 unit, 13 + 2 integration pass |
| `cargo test -p ide-core --test managed_toolchains` (plus `-- --ignored`) | 2 pass; real installs pass |
| `cargo test -p ide-languages --test toolchain_probes`; `--lib toolchain` | pass |
| `src-tauri` `cargo test --test toolchains`, contract | pass |
| `cargo check -p ide-toolchains -p ide-languages --tests --target x86_64-pc-windows-gnu` with `-D warnings` | clean |
| clippy `-D warnings` on the changed crates, session-host, `src-tauri`; `cargo deny check licenses bans sources` | clean |
| `npx tsc --noEmit`; `npx vitest run` | pass; 1,417 tests |
| `docs` `npm run build` | success (existing CSS minimizer warning only) |

### Limitations and unverified behaviour

- No manual install, repair or remove on physical machines. macOS gets the real-install step in extended CI. On Windows only the unit tests run, because the core tests use shell-script fixtures. Quarantine attributes, Mark-of-the-Web and antivirus delays were not exercised. Sorite's own downloads get neither attribute, and renames are retried on Windows.
- Vendor signatures (GPG, Authenticode) are not verified. There is no network catalogue refresh.
- Removal checks only running language services. Tasks and debug sessions started from a managed tool are not counted, except on Windows, where the move fails.
- Symbolic links in zip archives are refused on Windows. No catalogued Windows archive has any.
- The Toolchains view was checked by unit tests and type checks only, not in the running app.

## 013D — Development-environment settings and migration of existing providers

**Result:** done (limits listed). The language code is split into ecosystem crates ([ADR 0042](../adr/0042-ecosystem-language-crates.md), proposed; acceptance at 013E), and Rust, .NET, Python, Git, the debug adapters and the language servers' own runtimes now get their tools only from the shared toolchain service. One Development Environment view shows each project's requirements, their resolution and the fixes; missing tools also appear in Problems and as notices. Design: [toolchains, consumers as built](../architecture/toolchains.md#consumers-as-built-013d); user guide: [language setup](../guides/setup-and-capabilities.md).

**Commits:**
- `ff82184`: `ide-language-api` extracted (contract, models, `ServerConfig`), with a `cargo metadata` dependency test
- `3b5fca1`: `ide-lang-rust`, `ide-lang-dotnet`, `ide-lang-python` (moved unchanged); features `rust`, `dotnet`, `python` in `ide-languages`; CI builds each ecosystem alone
- `f596fbf`: contract methods `manifest_files`, `client_lens_commands`, `debugs_single_files` replace hard-coded lists in the core and both frontends
- `28e02bb`: requirement readers into the ecosystem crates
- `ebce88e`: ecosystem variable prefixes leave `ide-process` (`ServerConfig.inherit_env`)
- `1f19a8e`: providers, tasks, language servers and Git resolve tools through the service (`ResolvedTools`, `TaskEnvironment`, `find_git`)
- `1bdbc13`: language-server runtimes (`ServerConfig.runtimes`): Node for Pyright, the .NET runtime for csharp-ls
- `6166d7b`: guard test against `PATH` lookups
- `83e4e5e`: migration of interpreter choices saved before the service
- `1c983b9`: Development Environment view, overrides, task environment preview, Problems and notices
- `818403f`: egui plain list
- `248c39c`: failed or crashed services restart when a newer snapshot changes their launch
- `812e469`: `ide-structured` decision; B-9 script
- this commit: measurements, docs, ledger

**Decisions:**
- **No `ide-structured`, `ide-lsp` or `ide-syntax` crate.** `ide-schemas` depends on `ide-languages` with no ecosystem feature instead, which takes every `ide-lang-*` crate out of its tree (142 → 133 packages). No ecosystem crate needs the LSP client or syntax internals.
- **Overrides set from the view are kept in the user's `toolchains.toml`** (`[[override]]`), next to the per-project choices, so the IDE never rewrites the hand-edited `settings.toml`. Both are user scope; `settings.toml` entries come first. The page never sends a path: `toolchain_override` opens the native file picker in `src-tauri`.
- **"Old settings that name executables"** turned out to be one thing: the per-project Python interpreter of Phase 2 (`[[project]]` in `toolchains.toml`); `settings.toml` never named executables. It migrates to the service's per-project `python` selection once discovery lists the interpreter (`LanguageProvider::selection_tool`, a default method, so the contract version is unchanged). An environment discovery does not list stays the provider-validated choice.
- **A server with runtimes gets the launch environment's `PATH`**, never the IDE process's own, also when its runtime is missing. It then fails visibly instead of finding a runtime the service did not choose.
- **Two `PATH` exceptions remain**, named in `crates/ide-toolchains/tests/path_lookups.rs`: the WebKit sandbox preflight (before any IDE state exists) and a task's own command, looked up on the `PATH` the service built for that task.

### Requirement coverage

| Requirement | Implementation | Evidence |
|---|---|---|
| Unified view: per project and ecosystem, required tools, resolution, origin, version, architecture, health, explanation; select, override, install, repair, remove, rediscover | `src/workbench/Toolchains.tsx` (`ProjectSection`, `RequirementRow`, found-on-machine by ecosystem, overrides, installed by Sorite); bridge `toolchain_requirements`, `toolchain_select`, `toolchain_override`, `toolchain_environment`, `toolchain_install`/`remove`; cap `developmentEnvironment` | Vitest `tests/toolchains.test.ts` (render with labelled select and buttons, keyboard-reachable native controls); `src-tauri` `requirements_and_choices_through_the_host` |
| Missing or incompatible tools as notices and in Problems, same text and actions | `toolProblems`/`requirementStatus` in `toolchainsModel.ts`; `App.tsx` notice with actions; `ProblemsView` tool section | Vitest `shows tool problems in the Problems view with their actions`, `states each requirement with the text notices and Problems share` |
| Rust, .NET, Python, Git resolved only through the service | `ResolvedTools` in `ToolchainRequest`/`DebugConfig`; `resolved_tools.rs`; `find_git` over the Git probes | provider tests `toolchains_come_only_from_the_resolved_tools`; real suites with reduced `PATH` (below) |
| Language servers' own runtimes | `ServerConfig.runtimes`; `Ide::server_runtime_environment` (service requirement, `PATH` and `DOTNET_ROOT` for the server only) | `server_runtimes_are_resolved_by_the_toolchain_service`; `python_real` with `PATH=/usr/bin:/bin` |
| Tasks, run and debug get an explicit, previewable environment | `Ide::task_environment`; task launch uses it; page preview | `requirements_and_choices_through_the_host` (preview); `rust_real` `missing_cargo_and_untrusted_folders_never_run` |
| Old executable settings migrated | `migrate_toolchain_selections` | `an_interpreter_chosen_before_the_service_migrates_to_a_tool_choice` |
| egui: shared-core behaviour, plain list | Settings → Development Environment (`dev_environment_lines`) | `apps/desktop` builds and its 25 tests pass; not exercised in a window |
| Provider-private `PATH` searches deleted; grep test | `find_on_path` only in `ide-toolchains`; `ALLOWED_PREFIXES` = `LC_` only | `tools_are_found_only_through_the_toolchain_service`, `every_exception_still_exists` |
| One data-driven view, no per-language panels | the view renders whatever the core reports | code review; Vitest |
| Bridge commands typed and bounded; install and removal confirmed natively | `ToolchainOverrideArgs`, `ToolchainEnvironmentArgs` (deny unknown fields, tool ≤ 64 bytes, lists bounded: 200 overrides, 32 tool folders); stale session refused before the picker opens | `ipc_fuzz` (every command, hostile payloads); contract digest test |
| Rust-only workspace performs no other discovery | discovery activates only the projects' ecosystems; quick discovery and runtime resolution cover only the ecosystems asked for | `discovery_is_lazy_and_starts_with_the_projects_ecosystem` |
| Missing tool → install from local fixture → healthy → service starts without restart | `retry_failed_services` after each snapshot | `installing_a_missing_runtime_starts_the_language_service` (loopback catalogue fixture, server that needs `node`) |
| Overrides inside a workspace folder need its execution permission; stored user-locally | `set_tool_override` checks `authorize_in`; discovery checks again | `overrides_from_the_view_are_validated_saved_and_used` |
| Ecosystem crate split, dependency rules, features | see commits | `crates/ide-language-api/tests/dependencies.rs`; CI per-feature clippy and tests |

### Measurements (Linux x86_64 VM, 4 vCPU, rustc 1.97.0; advisory, one run each)

B-9 build times, same script and machine class as the PF-001 baseline (`tools/perf/build_times.sh`; dev profile; clean build into an empty target folder, then a one-line edit in each named file):

| Workspace | Clean (PF-001 → 013D) | Edit `ide-text` | Edit `ide-core` | Edit language code (PF-001: `ide-languages`; now `ide-lang-rust`) |
|---|---|---|---|---|
| root | 391.5 s → 377.0 s | 5.69 → 5.52 s | 5.76 → 5.90 s | 5.54 → 5.74 s |
| `src-tauri` | 446.9 s → 425.4 s | 6.73 → 5.66 s | 6.52 → 7.01 s | 6.16 → 5.88 s |
| `session-host` | 61.4 s → 67.4 s (a first run right after a VM restart took 114.5 s; repeated clean only) | 3.92 → 3.48 s | 3.91 → 3.83 s | 3.85 → 4.06 s |

Target folders after a clean dev build: root 5.4 GiB, `src-tauri` 5.8 GiB. `ide-schemas` now depends on `ide-languages` without default features (no language servers or ecosystem crates), which takes its build from 142 to 133 packages. Edits in an ecosystem crate rebuild that crate, `ide-languages` and their dependants; they are no faster than an edit in `ide-languages` was, as ADR 0042 expected (no build-time gain is claimed).

Release build, `scripts/compare.py` (5 runs, 10 sustained, medians) against the PF-001 baseline build on the same VM:

| Workload | PF-001 | 013D |
|---|---|---|
| startup, empty folder: ready / PSS | 461.4 ms / 249,435 KiB | 379.1 ms / 249,414 KiB |
| startup with `small.rs`: ready / PSS | 523.4 ms / 269,646 KiB | 440.0 ms / 270,492 KiB |
| open 1 MB single line | 522.3 ms | 405.5 ms |
| open 10 MB | 658.0 ms | 579.2 ms |
| open 1 MB | 528.1 ms | 449.8 ms |
| idle PSS with `small.rs` | 269,345 KiB | 268,208 KiB |
| idle CPU | 0.26 s / 10 s | 0.17 s / 10 s |

Typing to next frame p95 stayed at 19–20 ms. The startup gains are VM variance between days rather than 013D work (013D adds a quick discovery of the opened file's ecosystem and nothing on the empty-folder path); the point is that nothing regressed.

`scripts/workloads.py --workloads language` (fake server, 3 runs): open to first diagnostics 107–119 ms, edit to diagnostics median 36–42 ms (p95 48–63 ms), event to shown p95 42–45 ms; the idle server stops after the profile's 5 s. On the first attempt every run timed out with no server: the workload put its fake `rust-analyzer` first on `PATH`, and the service now ranks rustup's `rust-analyzer` component above `PATH` (013A precedence), so the real server started and, with no Cargo project, published nothing. This is the intended order, not a defect, but it is a visible change from 2.5/Phase 3 before 013D, which used the first `rust-analyzer` on `PATH`: the workload now sets the fake server as an explicit `[[toolchains.override]]` (only for builds that read `[toolchains]`), and the toolchain architecture page and troubleshooting guide say how to choose a server on `PATH`.

### Commands run (Linux x86_64 VM, rustc 1.97.0)

| Command | Result |
|---|---|
| `cargo test --workspace` | 889 pass, 25 ignored |
| `cargo clippy --workspace --all-targets`, session-host and `src-tauri` clippy, `apps/desktop` clippy | clean |
| `src-tauri` `cargo test` | 91 pass |
| `apps/desktop` `cargo test` | 25 pass |
| real suites with `PATH=/usr/bin:/bin`: `rust_real`, `debug_real` (lldb-dap) | pass |
| `python_real` with `PATH=/usr/bin:/bin` and Node found through nvm (`NVM_DIR`) | pass |
| `npx tsc --noEmit`; `npx vitest run` | pass; 1,422 tests |
| `docs` `npm run build` | success (only the existing CSS minimiser warning) |

### Limitations and unverified behaviour

- `dotnet_real` and the C# and Python debug suites need tools this machine does not have (no .NET SDK; debugpy cannot be installed here). They run in the extended CI tier; the .NET 8 project with the .NET 10 server is verified there, not locally.
- The view was checked with unit tests, static rendering and type checks, and the bridge with host-level tests; no scripted run of the real app clicked through missing tool → install → service start. The same flow is covered end to end in the core (`installing_a_missing_runtime_starts_the_language_service`).
- A desktop-launched build running the Rust fixture without terminal environment was not exercised on physical machines; CI runners start the app from a shell.
- The egui list was not looked at in a window.
- A project pinned to an older Rust toolchain gets `rust-analyzer` from the newest toolchain that has the component: the server is resolved by tool id, and project requirements name `rustc`/`cargo`, not the server.
- Virtual environments outside the probes (Poetry, pipenv) are not listed by discovery, so their saved choices are not migrated; they keep working as provider-validated choices.

## 013E — Language compatibility matrices and toolchain checkpoint

**Result:** done; **stopped for the owner's checkpoint review.** The compatibility matrices are generated from one data file per language, and every implemented or verified cell names evidence that CI resolves. The review of 013A to 013D found four defects. Each is fixed with a regression test. Two more defects came from the 013D extended CI run, and those are fixed too. The decisions for the owner are listed at the end of this section.

### Commits

- `5315cff`: `dotnet_real` expects the run itself to fail when the task's own `PATH` lacks `dotnet` (found by extended CI 48419483249).
- `56a3883`: the matrix data, schema and checker; the CI check; the generated page.
- `93999f5`: the unpacker refuses chains of symbolic links that leave the folder (acquisition review).
- `9d02029`: an exact version picks the one tied installation named for it (real-app check).
- `43789e3`: the egui stale-answer test holds the answer open until the edit (flaky on a fast macOS runner, 48419483249).
- `4e2f69b`: system folders and `PATH` form one precedence tier in launch-`PATH` order (48419483249: Python debugging and tests used `/usr/bin/python3` instead of the interpreter first on `PATH`).
- this commit: ledger, ADR status list, measurement data [`phase-3-checkpoint-013e.json`](./data/phase-3-checkpoint-013e.json), task file removed.

### Compatibility matrices

- **Data.** `docs/docs/roadmap/data/languages/<id>.json` holds one file per language: Rust, C# and .NET, Python, Java, JavaScript and TypeScript, C and C++. `schema.json` describes the files.
- **Dimensions.** There are thirteen: syntax, language versions, SDK and compiler versions, targets and runtimes, project and build systems, semantics, refactoring and inspections, debugging and testing, profiling and coverage, package management, framework intelligence, OS and architecture limits, and toolchain discovery with provisioning class.
- **Statuses.** Each cell is verified, implemented, partial, unsupported or planned.
- **Checker.** `tools/docs/language_matrix.py --check` uses the standard library only. It runs in the CI plan job on **every push**, so a renamed test cannot leave a cell pointing at nothing. It rejects:
  - a verified or implemented cell with no evidence;
  - a verified cell with no platforms;
  - a planned cell with no package;
  - an unknown field, dimension or status;
  - evidence that does not resolve: `test:<file>::<fn>` must name a function in the file, and `doc:<file>#<anchor>` must name a heading, using Docusaurus slugs;
  - a page that differs from the data.

  `--write` regenerates the page. Seven unit tests feed it bad data (`tools/docs/test_language_matrix.py`). `tools/docs/` changes select the docs build.
- **Rows.** Rust, .NET and Python are filled from evidence:
  - 18 cells are verified or implemented, each with a test or ledger link;
  - real-tool evidence is Linux x86_64 only;
  - .NET and the Python and .NET debuggers are CI-runner only.

  Java, JavaScript and TypeScript, and C and C++ are planned with their package ids. Their toolchain cells are implemented from the 013A and 013B tests, and TypeScript highlighting is partial.
- The old hand-written table's extra rows (build and run tasks, predictive debugging) are folded into the debugging and testing dimension. The depth notes stay hand-written.

### Checkpoint review of 013A to 013D

**Security of acquisition (013C).** The controls were re-read against the code (`ide-toolchains/src/install`):

- HTTPS only, with a host allowlist and redirects re-checked on the same host;
- no credentials or cookies, and at most two transfers;
- pinned SHA-256 plus the vendor's checksum list, with no override;
- a journal, staging and an atomic rename;
- a bounded, traversal-safe unpacker;
- consent per source, off by default;
- native confirmation in the host.

**Finding, fixed (`93999f5`).** Each symbolic link's target was checked lexically on its own. A chain could still leave the folder: `a -> .` then `a/l -> ..`, or `x/l1 -> ..` then `x/l2 -> l1/../..`. Exploiting it needs an archive whose pinned hash Sorite accepts, so the risk for today's catalogue was low. It matters for 021, which will use the same unpacker on untrusted archives. A link may now neither sit below another link nor resolve through one. This is checked before any link is made, and the test fails without the fix.

Residual risks, unchanged from 013C:

- vendor signatures (GPG, Authenticode) are not verified;
- there is no signed network catalogue;
- removal counts only running language services;
- quarantine, Mark-of-the-Web and antivirus behaviour are unverified.

**Cross-platform results.** All extended CI runs on the 013A to 013E work:

| Run | Commit | Outcome | Follow-up |
|---|---|---|---|
| 48341925294 | `03a7e9a` (013A) | Windows discovery tests failed | `c5fad6e` |
| 48356939531 | `c6a86c1` (013C) | settings schema, Windows fixtures, debug-artefact discovery | `5c05155` |
| 48367345423 | `5c05155` | green except macOS WebView (runner never assigned, cancelled) | — |
| 48382063589 | `1a05682` (PF-002) | green | — |
| 48419483249 | `6b97975` (013D) | Linux, Windows, WebView on all three OS and docs green. Failed: .NET SDK 10 and 11 (`dotnet_real` expectation), macOS egui (a flaky AI test), real toolchains (debugpy, pytest and the Python acceptance used `/usr/bin/python3`) | `5315cff`, `43789e3`, `4e2f69b` |
| 48425807500 | `4e2f69b` | green: real toolchains (debugpy, pytest and the Python acceptance now pass), .NET SDK 10 and 11, Linux, macOS Rust, WebView Linux and Windows, docs, licences. Failed: Windows Rust (the new PATH-order test wrote a Windows temp folder into a `:` PATH). macOS WebView cancelled (runner never assigned, as in 48367345423) | `a353dbd`; the close-out commit gets a new extended run |
| 48429412124 | `ac92833` (013E close-out) | all green, the four dev builds included | — |

No result comes from a physical machine. macOS and Windows run the fixture suites and the WebView candidate on CI runners. Real tools run on Linux CI runners and the development VM.

**Defects found by the review and the real-app check**, each with a regression test:

1. **A pinned Rust toolchain was reported as ambiguous** (`9d02029`). With `rust-toolchain.toml` at `1.97.0`, rustup's `1.97.0-…` and `stable-…` toolchains were both 1.97.0, equal in rank, so nothing was picked and a notice asked the user to choose. An exact version now picks the one tied installation whose folder is named for it. Two installations both named for it remain a real choice.
2. **System folders beat the interpreter the user put first on `PATH`** (`4e2f69b`). 013A ranked system locations above `PATH`, so on CI `setup-python`'s interpreter, which holds pytest and debugpy, lost to `/usr/bin/python3`. Before 013D the first one on `PATH` was used. System folders and `PATH` are now one tier, in launch-`PATH` order, as in a terminal. System folders missing from a desktop launch's `PATH` come after it. Version managers, package managers and managed installs still come first; that is why rustup's `rust-analyzer` component wins over a different one on `PATH`, which is the documented 013D behaviour, and an override changes it. ADR 0059 and the toolchain architecture page are amended.
3. **The unpacker gap**, under security above.
4. **Two tests made wrong by 013D's design or by timing** (`5315cff`, `43789e3`). No product change.

**Manual setup (VM, recorded honestly).** The release build of `4e2f69b` was run on the development VM under Xvfb, with a Cargo project pinned to `rust-toolchain.toml` 1.97.0. The Development Environment view was opened through the command palette.

- **Existing environment** (the VM's HOME with rustup and nvm, the usual `PATH`): `rustc` resolved to rustup's 1.97.0 toolchain, explained as "the exact version", and rust-analyzer was running. Before `9d02029` the same setup showed the ambiguity notice. That is how defect 1 was found.
- **Clean user environment** (an empty HOME, `PATH=/usr/bin:/bin`): the view reported "rustc exactly 1.97.0 was not found … no rustc is installed", with Override and Open Development Environment offered as a notice. rust-analyzer showed *failed*, and nothing ran.

This is not a clean machine. The VM's system packages (git, clang, gcc, CMake, Java, Node 22) stay visible under system locations. The empty HOME only removes the user-level managers. One small display issue is open for the owner: the project heading reads `rust ·` with an empty name for a single-crate project.

### ADR 0042 review (ecosystem crates)

- **Dependency boundaries.** `crates/ide-language-api/tests/dependencies.rs` passes. It reads `cargo metadata` and holds these rules:
  - no `ide-lang-*` crate depends on another, on `ide-languages`, `ide-core` or UI code;
  - `ide-language-api` and `ide-toolchains` depend on no provider crate.
- **Kept for compatibility.** `ide-languages` re-exports `ide_language_api::{provider::*, snapshot, task, predict, Capability…}` and `ide_lang_python::pep440` (in `provider/requirements.rs`), so `ide-core`, the session host and the egui app compile unchanged. These can go once callers import from `ide-language-api` directly. That is mechanical, but it touches every consumer, so it is better done together with PF-006.
- **Compatibility.** These are unchanged: provider ids (`axiom.rust/…`), manifests, settings and the provider contract version. Both frontends pass their suites: egui 25, `src-tauri` 91, Vitest 1,422.
- **CI selection.** It follows the crate graph. `tools/ci/selection.py` plans these package sets for a push:
  - changing `crates/ide-lang-rust/src/providers.rs`: `ide-lang-rust`, `ide-languages`, `ide-schemas`, `ide-core`, `axiom-desktop`, `axiom-perf`. The .NET and Python crates are not selected.
  - changing `ide-lang-dotnet`: the same set with `ide-lang-dotnet` in place of `ide-lang-rust`.
  - changing `ide-language-api`: all three ecosystem crates are added.

  This was planned locally with the repository's own selector. No CI push touched a single ecosystem crate alone.
- **Build time.** These are the B-9 figures in the 013D section. Clean builds: root 391.5 s to 377.0 s, `src-tauri` 446.9 s to 425.4 s. One-line edits stay within ±1 s, and the language edit is 5.54 s in `ide-languages` against 5.74 s in `ide-lang-rust`. No build-time gain is claimed (ADR 0042 expected none).
- **Binary size and runtime.** The release `sorite-web` before the split (`1a05682`, the last commit before 013D) was compared with the 013D build, A/B on the same VM. Both were stripped and run through `scripts/compare.py --runs 5 --sustained 10`:

| Measure | Before split (`1a05682`) | 013D (`6b97975`) |
|---|---|---|
| Stripped binary | 43,506,368 bytes | 43,928,736 bytes (+0.4 MB, includes 013D's features) |
| Startup, empty folder: ready / PSS | 377.0 ms / 249,522 KiB | 380.4 ms / 254,767 KiB |
| Startup with `small.rs` | 535.9 ms / 270,788 KiB | 496.9 ms / 271,100 KiB |
| Open 1 MB single line / 10 MB / 1 MB | 467.9 / 662.6 / 476.5 ms | 433.3 / 596.5 / 495.8 ms |
| Idle PSS with `small.rs` | 269,656 KiB | 268,377 KiB |
| Idle CPU | 0.19 s / 10 s | 0.21 s / 10 s |
| Typing to next frame p95, 900 KB file | 24 ms | 19 ms |

No regression beyond run-to-run variance. The empty-folder PSS difference (+5 MiB) is within the spread seen for the same binary (249,414 KiB in the 013D runs). As ADR 0042 expected, the split brings no runtime gain.

- **Outcomes for `ide-structured`, `ide-lsp`, `ide-syntax`.** None was extracted (013D step 4). `ide-schemas` dropped the ecosystem crates by using `ide-languages` without default features (142 to 133 packages). No consumer needs the LSP client or the syntax internals alone. The recommendation is to keep it that way until a consumer does.

### Phase 3A Stage A review

- **PF-001** gave the baseline that the 013D and 013E comparisons use, and the ledger.
- **PF-002** gave `ide-contracts`, adopted by `ide-vcs` and the cancel tokens.
- **PF-003** gave the [written runtime evaluation](./extension-runtime-evaluation.md). It selects nothing. It proposes four additions to the ADR 0051 shape rules for the owner: declared size limits, no host callbacks or handles, explicit bounded streams, and typed errors.

All three are complete with their ledger sections in [Phase 3A validation](./phase-3a-validation.md).

### Decisions for the owner

1. **ADRs 0055, 0056, 0057: formal acceptance.** Their direction was approved on 2026-12-10. Nothing in 013A to 013E contradicts them. If the PF-003 shape-rule additions are accepted, they amend ADR 0051 rather than 0055.
2. **ADR 0042: Accepted?** It is implemented as written, with no infrastructure crate extracted.
3. **The precedence change in `4e2f69b`** amends approved 013A behaviour: system folders and `PATH` now follow `PATH` order. It is reversible, and it restores the pre-013D terminal behaviour for those two origins.
4. **Open from 013C:** whether download sources stay off by default, and who maintains the catalogue.
5. **The status of every proposed ADR**, below.

| ADRs | Current status | Suggested |
|---|---|---|
| 0001, 0003, 0004, 0006, 0009 | Proposed (implemented in the MVP) | Accept |
| 0002 | Proposed; role amended by 0029 | Accept as amended by 0029 |
| 0005 | Proposed (format 1 implemented; runtime proposed) | Accept the declarative part; mark the runtime part superseded by 0055 |
| 0007, 0011 | Proposed; 0011 refines 0007 | Accept both |
| 0008, 0010, 0012 to 0026 | Proposed (implemented in Phase 2, some amended) | Accept with their amendments |
| 0030 to 0041, 0043 | Proposed (implemented in Phase 3, 002 to 013) | Accept |
| 0042 | Proposed (endorsed) | Accept (decision 2) |
| 0055, 0056, 0057 | Proposed (direction approved) | Decision 1 |
| 0059, 0060, 0061 | Proposed (implemented in 013A to 013C) | Accept, 0059 with the `4e2f69b` amendment; 0061 with the open source and catalogue decisions |

This is a suggestion for the owner's pass. No status was changed.

### Owner decisions (2026-12-10)

The owner approved the 013E checkpoint and Phase 3A Stage A:

1. ADR 0042, ADRs 0055 to 0057, and every other proposed ADR above are accepted as suggested, with their existing amendments. 0005 is accepted for its declarative part; its runtime part is superseded by 0055. Statuses are updated in each record and in the [ADR index](../adr/index.md).
2. The corrected precedence of `4e2f69b` is approved (recorded in ADR 0059).
3. Managed download sources stay opt-in, and the tool catalogue is maintained and reviewed in this repository (recorded in ADR 0061).
4. The PF-003 contract rules are approved: explicit size limits, no host callbacks or handles across the boundary, bounded streams and typed errors (recorded in ADR 0051).
5. Outstanding toolchain limitations are tracked in the [backlog](./backlog.md): removing a tool that an active task or debug session uses, vendor signature verification, and validation on physical platforms.
6. Phase 3A Stage B (PF-004 to PF-010 with PF-006A) is approved to start now, and the native frontend migration runs as a coordinated parallel track that respects the ownership rules (ADR 0044, ADR 0054).

No executable extension runtime, remote transport, external AI protocol or SDK licence is selected by these decisions. Work continues with PF-004 and stops at the Stage B checkpoint after PF-010.

### Commands run (Linux x86_64 VM, rustc 1.97.0)

| Command | Result |
|---|---|
| `python3 tools/docs/language_matrix.py --check`; `python3 -m unittest discover -s tools/docs`; `-s tools/ci` | ok (6 languages, 78 cells); 7 and the selection tests pass |
| `cargo test -p ide-toolchains` | 42 unit, 14 + 2 + 2 integration pass |
| `cargo test -p ide-core` `--test` `tool_discovery`, `toolchains`, `project_requirements`, `managed_toolchains`, `languages`, `tasks` | pass |
| `cargo test -p ide-languages --test toolchain_probes`; `-p ide-language-api --test dependencies` | pass |
| `rust_real`, `python_real` with `PATH=/usr/bin:/bin` | pass |
| `apps/desktop` `ai_edit_proposals…` | pass |
| clippy `-D warnings` `ide-toolchains`; `cargo fmt --check` | clean |
| `docs` `npm run build` | success (existing CSS minimiser warning only) |

### Limitations and unverified behaviour

- Nothing was run on physical machines. macOS and Windows evidence is CI-runner only, and real tools are Linux only.
- The matrices record what the tests show. A cell is only as current as its data file, and every later language package must update its file in the same commit (the queue rule).
- The .NET and Python debugging cells rest on CI-runner evidence alone.
- The PATH-order change was checked with synthetic discovery tests and the real suites locally. CI run 48425807500 on `4e2f69b` confirmed it against the jobs that had failed. The Windows test fix `a353dbd` is checked by the extended run on the close-out commit, which was started when this section was written.

## 014 — Java bundled vertical slice

**Result:** done (limits listed). Java is the first ecosystem written directly in its own crate, `ide-lang-java` ([ADR 0042](../adr/0042-ecosystem-language-crates.md)), behind the default-on feature `java`. Maven reactors, Gradle builds and loose sources are discovered statically; JDKs come from the shared toolchain service; Maven, Gradle and `javac` tasks report problems and JUnit results; Eclipse JDT LS gives the language features across modules. There is no Java debugger yet (019): JVM launch and attach plans exist as data. Design and set-up: [languages, Java](../architecture/languages.md#java).

**Commit:** this commit (`phase3(014)`).

### What was built

- **Crate.** `crates/ide-lang-java`: `providers.rs` (projects, JDK selection, JDT LS settings), `model.rs` (`pom.xml`, Gradle settings and build scripts, Java sources read as text), `tasks.rs` (tasks and the output parser), `jvm.rs` (launch and attach plans), `requirements.rs` and `probes.toml`. The Java requirement readers and probe file moved here from `ide-languages`; `.tool-versions` and mise stay shared there. It depends only on `ide-language-api`, `ide-toolchains` and parsing crates; `crates/ide-language-api/tests/dependencies.rs` still passes.
- **Grammar.** `tree-sitter-java` 0.23.5 (MIT) stays in `ide-languages` (`GrammarId::Java`), because the shared syntax service highlights Java before a provider is active. The bundled manifest is `extensions/java-language/extension.toml`.
- **Discovery.** One project per build: the top `pom.xml` and its modules (Maven 3 `<modules>`, Maven 4 `<subprojects>`); a Gradle settings script and its `include`s, or a lone build script; loose sources outside any build. Targets: modules (with release and module references), main classes (from sources walked on disk, bounded to 4,000 files; Spring Boot marked from the parent, starters, plugin or `@SpringBootApplication`), Gradle `application` main classes, and test sources. Profiles, property-valued releases and script-set project folders are reported as unresolved.
- **JDK.** Selection tool `java`; a JDK folder or its `bin/java` is accepted, a runtime without `javac` refused. A selected JDK that disappears is reported missing with guidance.
- **Tasks.** Maven `compile`, `test` (also per module), `package`, `exec:java`, `spring-boot:run`; Gradle `build`, `test` (also per project), `run`, `bootRun`; loose sources with `javac -d <temp>` and the source launcher. Wrappers (`mvnw`, `gradlew`) are preferred. Task ids name only discovered modules and classes; anything else is refused. The parser reads Maven and javac problems (with javac's `symbol:`/`location:` lines and caret column), uncaught exceptions mapped to the first project frame, missing or too-old JDK guidance, and fresh `TEST-*.xml` reports (DTDs refused, at most 256 files of 16 MiB, Gradle's `name()` normalised).
- **JDT LS.** Settings give the project's selected JDK as the default runtime and Gradle's Java home, so the server's own JVM never sets the project's JDK or language level.

### Shared changes (generic, recorded here)

- `LanguageProvider::task_home_variables` (default empty): Java declares `("JAVA_HOME", "java")`; the core sets it from the tool the project resolved (`TaskEnvironment.homes`, links resolved), unless the task sets it. Maven and Gradle then use the JDK Sorite shows, not a global `JAVA_HOME`.
- `ServerConfig.runtimes` entries may carry a minimum version (`java>=25`), resolved as a service requirement.
- `{data}` in server arguments becomes `<config>/server-data/<server>/<folder>-<hash>`: JDT LS keeps its index outside the workspace, and two folders with the same name never share one.
- No new commands or settings: Java tasks are provider tasks and use the existing registry, settings and invalidations (`Tasks`, `Projects`).

### Decisions and findings

- **JDT LS 1.64.0 needs Java 25.** Its launcher still checks for 21, but its OSGi bundles require JavaSE 25 (its log: `Require-Capability: osgi.ee ... version=25`), and with Java 21 it exits before initialising. The runtime requirement is `java>=25`; without one the server gets the launch `PATH` and reports what it lacks.
- **Running one module of a Maven reactor.** `exec:java` with `-am` runs on every module (the aggregator first, which fails), so the run task uses `-pl <module>` only, which resolves sibling modules from the local repository. When they are missing, the task says to run `mvn install` once. Spring Boot's `spring-boot:run` has the same limit.
- **Source trees are walked on disk.** The workspace snapshot stops at depth 4, above Java package folders. The walk skips build output, hidden folders and nested builds.

### Provider, version and licence records

| Component | Version tested | Licence | Bundled | Catalogue (013C) |
|---|---|---|---|---|
| `tree-sitter-java` | 0.23.5 | MIT | yes (crate) | — |
| Eclipse JDT LS | 1.64.0 | EPL-2.0 | no, user installs | deferred: `jdtls` |
| JDK (OpenJDK, Temurin) | 21, 25 | GPL-2.0 with Classpath Exception | no | deferred: `temurin-jdk` (no distribution chosen) |
| Maven, Gradle | 3.9.11, 8.14.3 | Apache-2.0 | no | deferred: `maven`, `gradle` |
| Java debug adapter (`com.microsoft.java.debug`) | — | EPL-1.0 | no | deferred to 019: `java-debug` |

Catalogue entries need the 013C licence review and the owner's maintainer decision; none was added.

### Requirement coverage

| Requirement | Evidence |
|---|---|
| Maven multi-module, Gradle multi-project, standalone | `ide-lang-java` `a_maven_reactor_is_one_project_with_its_modules_mains_and_tests`, `a_gradle_build_follows_its_settings_and_application_plugin`, `loose_sources_outside_any_build_are_a_standalone_project`; real: `java_real` (below) |
| JDK discovery and selection through the shared service; requirement readers | probes and readers in the crate; `a_jdk_is_accepted_by_its_java_or_its_folder_and_a_jre_is_refused`; `ide-languages` requirement tests (Java cases); `maven_ranges_bound_both_ends` |
| Server JDK is a service requirement, project JDK unchanged | `jdtls_compiles_the_project_with_its_own_jdk_not_the_servers`, `jdtls_needs_java_25_and_keeps_its_index_outside_the_workspace`, core `a_server_runtime_may_carry_a_minimum_version` |
| Build, run, test with structured results | `java_real` `a_maven_reactor_builds_tests_and_reports_problems`, `a_gradle_build_runs_its_application_and_reports_test_failures`; parser unit tests |
| Missing JDK, trust, cancel | `java_real` `a_jre_is_refused_and_a_vanished_jdk_is_reported_missing`, `loose_sources_run_with_the_projects_jdk_cancel_and_need_trust` (also checks `JAVA_HOME`) |
| Multi-module completion and definition; hover, diagnostics, references, format, rename | `java_real` `jdt_ls_understands_the_reactor_across_modules` |
| JVM launch and attach plans (no debugger claimed) | `jvm.rs` unit tests; `ide-lang-java` `tests/jvm_real.rs` (a debug launch listens on loopback and prints its port) |
| Spring Boot recognition and run task | discovery and task unit tests; not run against a real Spring Boot application (below) |
| Highlighting | `ide-languages` `highlights_java` |
| Test tiers and selection | `tools/ci/test-tiers.toml` (`java_real`, `jvm_real` opt-in), `test_selection.py`, CI feature loop builds `ide-languages` with `java` alone |

### Commands run (Linux x86_64 VM; OpenJDK 21 and 25, Maven 3.9.11, Gradle 8.14.3, JDT LS 1.64.0)

- `cargo test -p ide-lang-java`: 29 pass. `cargo test -p ide-languages -p ide-language-api`: pass. `cargo test -p ide-languages --no-default-features --features java --lib`: 76 pass.
- `cargo test -p ide-core`: 419 pass, 0 fail, 29 ignored (opt-in).
- `cargo test -p ide-core --test java_real -- --ignored --test-threads=1`: 6 pass (the JDT LS test about 10 s once the server's index is warm; first run several minutes).
- `cargo test -p ide-lang-java --test jvm_real -- --ignored`: 1 pass.
- `cargo clippy --workspace --all-targets -- -D warnings`; `ide-languages` with no ecosystem and with `java` alone: clean. `python3 -m unittest discover -s tools/ci`: 29 pass. `tools/docs/language_matrix.py --check`: pass.

### Limitations

- Real tools checked on Linux only; CI runs the real suite on Ubuntu (Temurin 17 and 25, Gradle 9.2.0, JDT LS 1.64.0 pinned by checksum). Gradle 8.x fails on JDK 25 (`Unsupported class file major version 69`), so CI moved from 8.14.3 to 9.2.0 after the first extended run; the Gradle test also passes locally with 9.2.0. Sorite gives the build the project's JDK as `JAVA_HOME`, so a Gradle older than that JDK fails with Gradle's own message.
- Spring Boot applications are recognised and get `spring-boot:run`/`bootRun` tasks, but no real Spring Boot application was run (it needs the Spring Boot artefacts from Maven Central).
- Running one Maven reactor module needs its siblings installed; Gradle runs only main classes the build names.
- No Java debugger (019), bytecode viewer (023), coverage or packages (027 to 029).
- JDT LS needs Python 3 for its launcher; a JDT LS older than 1.64 runs on 21 but still gets a Java 25 preferred.
- Generated sources are left to JDT LS; Sorite does not mark them as generated.

## 015 — JavaScript and TypeScript bundled vertical slice

**Result:** done (limits listed). JavaScript and TypeScript live in their own crate, `ide-lang-javascript` ([ADR 0042](../adr/0042-ecosystem-language-crates.md)), behind the default-on feature `javascript`, and became the bundled extension `axiom.javascript` (they were built-in languages without providers). npm, pnpm and Yarn workspaces are discovered statically; Node.js comes from the shared toolchain service; scripts, install, TypeScript builds and checks, Vitest and Jest report problems and test results; typescript-language-server gives the language features across packages. There is no JavaScript debugger yet (019): Node and browser launch plans and source maps exist. Design and set-up: [languages, JavaScript and TypeScript](../architecture/languages.md#javascript-and-typescript).

**Commit:** `phase3(015)`.

### What was built

- **Crate.** `crates/ide-lang-javascript`: `providers.rs` (projects, Node selection, the language server), `model.rs` (`package.json`, `pnpm-workspace.yaml`, `tsconfig.json`/`jsconfig.json` with comments and trailing commas, workspace globs, package-manager decision), `tasks.rs` (tasks and the output parser), `sourcemap.rs` (revision 3 maps, file or inline, bounded), `debug.rs` (Node and browser launch plans, loopback checks, development-server addresses), `requirements.rs` (moved from `ide-languages` with `semver_range`) and `probes.toml` (moved; typescript-language-server locations added). Dependencies: `ide-language-api`, `ide-toolchains`, `serde_json`, `roxmltree`, `regex`; the dependency-rule test still passes.
- **Grammars** stay in `ide-languages` (the syntax service highlights before activation; Markdown fences use them). The JavaScript query's catch-all `(identifier) @variable` now moves to the end, as for C#, Python and Java: function names in JavaScript, TypeScript and TSX were highlighted as variables before.
- **Languages.** `typescript`, `typescriptreact` and `javascript` are contributed by `extensions/javascript-language/extension.toml` instead of being built in, so they can be turned off like the other ecosystems.
- **Discovery.** A workspace (`workspaces` in `package.json`, or `pnpm-workspace.yaml`; `*`, `**` and `!` patterns) is one project with its member packages; other packages are projects of their own; loose files outside any package form a project per folder. Targets: packages (frameworks, test runners, the TypeScript in use and the package manager), `main` entries, development-server scripts and test targets. Workspace dependencies and `tsconfig` references become references; a `tsconfig` that extends a package, a reference outside the project or a broken manifest is reported as unresolved. `node_modules` is never scanned.
- **Node.js.** Selection tool `node`; a `node` program or a Node folder is accepted. A selected Node that disappears is reported missing.
- **Tasks.** `install` and every script through the workspace's package manager (`packageManager`, else lock file, else npm); `tsc -b` at the root and `tsc --noEmit` per package with the project's TypeScript only; Vitest with a JUnit report and Jest with a JSON report (temporary files, read and removed); `node` runs of entries and loose files (`--enable-source-maps`; TypeScript through the project's `tsx` or Node's type stripping). Task ids name only discovered packages, scripts and files. The parser reads `tsc` (plain and pretty), ESLint's default format, uncaught errors (first project frame, mapped through source maps), and notes a development server's loopback address.
- **Server.** `typescript-language-server --stdio`, with Node as a service requirement resolved apart from the project's Node. It uses the workspace's TypeScript when installed (its own resolution); the package target shows which TypeScript applies.

### Shared changes

- `LanguageRegistry::with_builtins` no longer registers JavaScript and TypeScript; `ide-core`'s `session` test turns TypeScript's server off where it uses TypeScript as a language without a service.
- No new commands, settings or invalidations: tasks, projects and toolchains use the existing registries (`Tasks`, `Projects`).

### Decisions and findings

- **The project's TypeScript, never a global one,** for builds and checks: a project pins its compiler. When it is declared but not installed, tasks say to run the install; nothing is installed by Sorite itself.
- **pnpm fetches the version `packageManager` names.** The real fixture pins the installed pnpm's version so a test never downloads another pnpm.
- **The root `tsconfig.json` of a solution** usually has `"files": []`; it gets `tsc -b`, not a separate `--noEmit` check.

### Provider, version and licence records

| Component | Version tested | Licence | Bundled | Catalogue (013C) |
|---|---|---|---|---|
| `tree-sitter-javascript`, `tree-sitter-typescript` | 0.25.0, 0.23.2 (unchanged) | MIT | yes (crates, already present) | — |
| typescript-language-server | 5.3.0 | Apache-2.0 | no, user installs | deferred: `typescript-language-server` |
| TypeScript | 5.9.3 | Apache-2.0 | no (the project's) | — |
| Node.js | 22 | MIT | no | Node.js 26.15.0 (013C) |
| pnpm, Vitest, Jest | 10, 3.2.4, 30.2.0 | MIT | no | — |
| js-debug (DAP adapter) | — | MIT | no | deferred to 019 |

### Requirement coverage

| Requirement | Evidence |
|---|---|
| JS/JSX/TS/TSX, package.json, tsconfig/jsconfig references, monorepo workspaces | `ide-lang-javascript` `a_pnpm_workspace_is_one_project_with_its_packages_and_references`, `npm_and_yarn_workspaces_exclude_and_leave_others_alone`, `loose_sources_and_broken_manifests_are_reported_not_guessed`; `ide-languages` `highlights_javascript_jsx_and_tsx` |
| Node selection, package managers, requirement readers | `node_is_selected_validated_and_reported_missing`, `package_manager_field_then_lock_files`, `ranges_parse_like_npm`, `ide-languages` requirement table (Node rows) |
| Scripts, development servers, build/run/test, structured outputs | `workspace_tasks_use_its_package_manager_and_installed_tools`, `tsc_and_eslint_problems`, `test_reports_become_results_and_are_removed`, `a_development_server_address_is_noted_once`; real: `a_pnpm_workspace_installs_builds_checks_tests_and_runs` |
| npm/pnpm/Yarn invocation fixtures | `workspace_tasks_use_its_package_manager_and_installed_tools`, `npm_without_lock_and_typescript_files_with_and_without_tsx`, `npm_and_yarn_workspaces_exclude_and_leave_others_alone` |
| Missing runtime and trust | `missing_tools_are_explained_and_never_installed`, `declared_but_missing_typescript_is_explained`; real `untrusted_folders_refuse_tasks_and_a_vanished_node_is_reported_missing` |
| Completion and cross-project navigation | real `the_typescript_server_understands_the_workspace_across_packages` (diagnostics, completion, hover, definition into the library's source through its declaration map) |
| Source-map launch plan, Node launch/attach, browser workflow | `sourcemap.rs` tests (a real `tsc` map), `uncaught_errors_point_at_the_source_through_source_maps`, `debug.rs` tests; real run maps a compiled library's error to its TypeScript line |
| React/Angular/Vue recognition | discovery tests (frameworks from dependencies); no framework engines |
| Ids cannot smuggle commands | `ids_cannot_name_anything_discovery_did_not_find` |
| Test tiers and selection | `tools/ci/test-tiers.toml` (`javascript_real` opt-in), `test_selection.py`, CI feature loop builds `ide-languages` with `javascript` alone |

### Commands run (Linux x86_64 VM; Node.js 22.23, pnpm 10.0.0, TypeScript 5.9.3, Vitest 3.2.4, Jest 30.2.0, typescript-language-server 5.3.0)

- `cargo test -p ide-lang-javascript`: 28 pass. `cargo test -p ide-languages -p ide-language-api`: pass (ide-languages lib 97). `cargo test -p ide-languages --no-default-features --features javascript --lib`: 77 pass.
- `cargo test -p ide-core --no-fail-fast`: 422 pass, 0 fail, 29 ignored (opt-in).
- `cargo test -p ide-core --test javascript_real -- --ignored --test-threads=1`: 3 pass in 19 s (installs from the npm registry).
- `cargo clippy --workspace --all-targets -- -D warnings`; `ide-languages` with no ecosystem and with `javascript` alone: clean. `python3 -m unittest discover -s tools/ci`: 29 pass; `selection.py check-tiers`: pass. `tools/docs/language_matrix.py --check`: pass. Docs build: pass.

### Limitations

- Real tools checked on Linux only; CI runs the real suite on Ubuntu with pnpm 10.34.10 and typescript-language-server 5.3.0.
- No JavaScript debugger (019): launch plans and source maps only. Browser debugging is a plan (temporary profile, loopback port), never run here.
- Frameworks are recognised from dependencies; development servers run as scripts. No Angular, Vue or React language features beyond what the TypeScript server gives (P4-021).
- Yarn Plug'n'Play, Bun and Deno projects are not recognised as such.
- Rename and code actions come from the server and are not exercised by the real tests.
- Running a TypeScript file without `tsx` needs Node 22.6 or newer (type stripping).

## Fix — extended CI after 015

Extended run 48663683909 (on `phase3(015)`) failed in two jobs; both are fixed in `phase3(fix)` after `phase3(016)`.

- **Windows unit tests (`ide-lang-javascript`).** Four task tests compared paths built with `/` against paths the code builds with the platform separator, and one used `/w` as an absolute ESLint path, which Windows does not treat as absolute. The tests now build expected paths with `Path::join` and use `C:\w` on Windows; the code was right. The new C and C++ tests got the same treatment before their first Windows run.
- **Real toolchains (`java_real`, Gradle).** Gradle 8.14.3 cannot run on JDK 25 (`Unsupported class file major version 69`), which CI installs last and Sorite gives the build as `JAVA_HOME`. CI now installs Gradle 9.2.0; the test passes locally with it.

## 016 — C and C++ bundled vertical slice

**Result:** done (limits listed). C and C++ live in their own crate, `ide-lang-cpp` ([ADR 0042](../adr/0042-ecosystem-language-crates.md)), behind the default-on feature `cpp`, as the bundled extension `axiom.cpp`. CMake, Meson, Make, compile-database and loose-source projects are discovered without running anything; the exact model (targets, artifacts, include folders, defines) comes from CMake's File API and Meson's introspection once a configure wrote them. Compilers come from the shared toolchain service; configure, build, test and run tasks report compiler problems, sanitizer reports and test results; clangd gives the language features; lldb-dap (GDB 14+ as fallback) debugs what a build reported. Design and set-up: [languages, C and C++](../architecture/languages.md#c-and-c).

**Commit:** `phase3(016)`.

### What was built

- **Crate.** `crates/ide-lang-cpp`: `model.rs` (a CMake listfile reader with quoted and bracket arguments and comments, literal `add_subdirectory`, targets, tests and test frameworks; `CMakePresets.json`/`CMakeUserPresets.json`; the File API codemodel reply; Meson build files and `meson-info/intro-targets.json`; explicit Makefile targets; `compile_commands.json` summaries), `providers.rs` (projects, compiler selection, clangd), `tasks.rs` (tasks and the output parser), `debug.rs` (lldb-dap and GDB launch plans), `requirements.rs` (the `CMakePresets.json` reader, moved from `ide-languages`) and `probes.toml` (moved; meson, make and clang-tidy added). Dependencies: `ide-language-api`, `ide-toolchains`, `serde_json`, `roxmltree`, `regex`; the dependency-rule test still passes.
- **Grammars.** `tree-sitter-c` 0.24.2 and `tree-sitter-cpp` 0.23.4 in `ide-languages` (the syntax service highlights before activation and Markdown fences use them); the C++ query extends the C query, catch-all identifiers last.
- **Languages.** `c` (`.c`) and `cpp` (`.cpp`, `.cc`, `.cxx`, `.c++`, `.h`, `.hpp`, `.hh`, `.hxx`, `.ipp`, `.ixx`, `.cppm`) from `extensions/cpp-language/extension.toml`, sharing every provider. `.h` is C++.
- **Discovery.** Build folders (with `CMakeCache.txt` or `meson-info`), `_deps`, `CMakeFiles` and `.cache` are never projects. A Makefile counts only with C or C++ sources beside or below it. Names built from variables, targets inside `if()`, dependencies resolved by CMake, and computed Meson names are reported as unresolved.
- **Compilers.** GCC, Clang, MSVC in the platform's default order, or the project's selection (validated by name: `gcc*`, `g++*`, `clang*`, `cc`, `c++`, `cl`). A selection goes to CMake as `CMAKE_C_COMPILER`/`CMAKE_CXX_COMPILER` (`gcc-13` gives `g++-13`) and to Meson as `CC`/`CXX`.
- **Tasks.** CMake configure (writes the File API query, exports the compile database), build, per-target build, CTest (`--output-junit` to a temporary file) and run per configuration (Debug `build/`, Release `build-release/`, ASan `build-asan/`), and per preset; Meson set up, compile, test (its own JUnit log, read only when written by this run) and run; each Makefile target; loose sources compiled (with or without sanitizers) to the temporary folder and run. A build that is not configured says which configure to run. The parser reads GCC/Clang and MSVC problems, `make` directory changes, AddressSanitizer, LeakSanitizer, ThreadSanitizer and UndefinedBehaviorSanitizer reports, and GoogleTest output for direct runs; build artifacts come from the codemodel or introspection files.
- **Server.** `clangd --background-index --clang-tidy --log=error`.

### Shared changes

- **Language-server root.** A document's server is rooted at the deepest project of its language *or of a language with the same project provider*, so `.c` and `.cpp` files of one project share one clangd (`Ide::service_root`). JavaScript files in a TypeScript project now share that project's server too.
- **Discovery after a restore.** A provider task with action `Restore` that exits successfully (a CMake configure, `meson setup`, an install) makes discovery run again: what it wrote usually sits in a build folder the watcher does not watch. `TaskState` records it in its own `poll`; the root rediscovers (`start_queued_tasks_if_any`) and marks `Tasks`.
- No new commands or settings. `TaskState` gained two fields (no `Ide` field).

### Decisions and findings

- **No fabricated build model.** Before a configure, only what the files say literally; after it, only what CMake or Meson wrote. Executables to run or debug are never guessed from file names.
- **Build folders are fixed per configuration** so clangd finds `build/compile_commands.json` without settings.
- **GCC reports a missing `;` on the next line**, Clang on the same line; the real test uses an undeclared identifier, which both report on its line.
- **GDB's DAP needs GDB 14**; older GDBs are reported, not used.

### Provider, version and licence records

| Component | Version tested | Licence | Bundled | Catalogue (013C) |
|---|---|---|---|---|
| `tree-sitter-c`, `tree-sitter-cpp` | 0.24.2, 0.23.4 | MIT | yes (crates) | — |
| clangd | 18.1.3 | Apache-2.0 WITH LLVM-exception | no, user installs | not offered |
| GCC, Clang, MSVC | 13.3, 18.1.3, — | GPL-3.0 with exceptions, Apache-2.0 WITH LLVM-exception, proprietary | no, discover only | not offered (vendor compilers) |
| CMake, Ninja, Meson, Make | 3.28.3, 1.11, 1.3.2, 4.3 | BSD-3-Clause, Apache-2.0, Apache-2.0, GPL-3.0 | no | not offered |
| GoogleTest | 1.14.0 | BSD-3-Clause | no (the project's) | — |
| lldb-dap, GDB | 18, 15.1 | Apache-2.0 WITH LLVM-exception, GPL-3.0 | no, discover only | not offered |

### Requirement coverage

| Requirement | Evidence |
|---|---|
| Standalone, CMake/presets, Meson, explicit Make, compile_commands.json | `model.rs` tests (`cmake_projects_follow_literal_subdirectories`, `presets_list_visible_presets_with_their_architecture`, `meson_files_name_their_literal_targets`, `makefiles_offer_only_explicit_targets`, `compile_databases_summarise_compilers_and_standards`); `providers/tests.rs` `meson_make_database_and_loose_projects`; real `a_cmake_project_configures_builds_tests_and_runs`, `meson_and_make_projects_build_test_and_run` |
| Headers and generated sources, flags/includes/defines | compile database summary (generated sources counted), codemodel include and define counts (`codemodel_replies_give_exact_artifacts`); clangd resolves the header through the compile database (real) |
| Debug/Release/custom, architecture | `cmake_tasks_need_a_configure_and_ask_for_the_codemodel` (ASan configuration, compiler selection), presets with architecture |
| GCC/Clang/MSVC toolchains | `compilers_are_chosen_from_resolved_tools_only`, `the_cxx_driver_sits_beside_the_c_compiler`; MSVC output in `gcc_clang_and_msvc_problems_are_read` |
| No fabricated build model | `cmake_projects_are_read_statically_until_configured`, `a_codemodel_replaces_the_static_reading`, `conditional_targets_say_so` |
| clangd, real semantics, cross-file completion and navigation | real `clangd_reads_the_compile_database_across_files` (diagnostics, completion of the other file's declaration, hover with the header comment, definition into the C source; C and C++ files share one server root) |
| clang-format/clang-tidy reviewable fixes, include management | clangd formatting, `--clang-tidy` code actions and header insertion through the shared code-action review; not exercised by the real tests |
| Configure/build/run, GoogleTest/CTest, structured compiler errors | real CMake test (JUnit results with the failure line, a compile error at its line); `googletest_output_becomes_results_for_direct_runs`, `ctest_junit_reports_are_read_and_removed` |
| GDB/LLDB adapter plans | `lldb_dap_is_preferred_and_gdb_needs_dap_support`, `a_program_that_was_not_built_is_refused`; real `debug_real` `lldb_dap_debugs_a_cmake_built_cpp_program` (breakpoint, local, step, end) |
| ASan/UBSan/TSan diagnostics | `sanitizer_reports_point_at_the_first_frame_in_the_project`; real `sanitizer_reports_point_at_the_source_line` (heap overflow and signed overflow at their lines) |
| Missing toolchain and trust | real `untrusted_folders_refuse_tasks_and_a_missing_compiler_is_reported` |
| Test tiers and selection | `tools/ci/test-tiers.toml` (`cpp_real` opt-in), `test_selection.py`, CI feature loop builds `ide-languages` with `cpp` alone; real-toolchains job installs CMake, Ninja, Meson, GoogleTest and clangd 18 |

### Commands run (Linux x86_64 VM; GCC 13.3, Clang 18.1.3, CMake 3.28.3, Ninja, Meson 1.3.2, GoogleTest 1.14.0, clangd 18.1.3, lldb-dap 18, GDB 15.1)

- `cargo test -p ide-lang-cpp`: 27 pass. `cargo test -p ide-languages --lib`: 98 pass; `--no-default-features --features cpp --lib`: 78 pass.
- `cargo test -p ide-core --no-fail-fast`: 422 pass, 0 fail, 38 ignored (opt-in).
- `cargo test -p ide-core --test cpp_real -- --ignored --test-threads=1`: 5 pass in about 10 s. `debug_real` `lldb_dap_debugs_a_cmake_built_cpp_program`: pass. `javascript_real` (3) and `rust_real` (5) re-run after the shared changes: pass.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`; `ide-languages` with no ecosystem and with `cpp` alone: clean. `cargo fmt --all -- --check`: clean. session-host `cargo check --locked`: pass. `python3 -m unittest discover -s tools/ci`: 29 pass; `selection.py check-tiers`: pass. `tools/docs/language_matrix.py --check`: pass. Docs build: pass.

### Limitations

- Real tools checked on Linux only. MSVC (vswhere, `cl` output), Xcode command line tools and Windows/macOS paths are unit-tested only; no physical Windows or macOS run.
- MSVC with Ninja needs a Developer Command Prompt environment Sorite does not create; CMake's Visual Studio generator finds MSVC itself.
- The GDB launch plan is unit-tested; only lldb-dap was run.
- Make targets report no artifacts (only Make knows what they build). Catch2 and doctest are recognised in CMake files; only GoogleTest was run.
- clang-format, clang-tidy fixes and rename are not exercised by the real tests.
- Conan and vcpkg (028/029), native register and assembly views (024) and prediction are later or not offered.

## 017 — Rust, .NET and Python integration improvements

**Result:** done (limits listed). The three existing slices gain what their ecosystem crates could still read or run on request: Cargo features, examples and package facts; a trusted, versioned MSBuild evaluation for projects static reading cannot resolve, and Microsoft.Testing.Platform test projects; Poetry, conda and `UV_PROJECT_ENVIRONMENT` environments and Python package facts. Discovery still runs nothing. Shared capabilities that later packages own (assembly and IR 024, bytecode 025, coverage 027, packages 028/029, compiled-artifact navigation 021/022) are named as theirs below, not claimed here. Design: [languages](../architecture/languages.md#rust), [.NET](../architecture/languages.md#c-and-net), [Python](../architecture/languages.md#python).

**Commits:** `phase3(017)` (.NET, Rust and Python slices, then this close-out).

### What was built

- **Rust (`ide-lang-rust`).** Each package gets a package target whose facts are its edition (from `[workspace.package]` when inherited; an inherited value the workspace does not set is unresolved), `rust-version`, build script (`build.rs` or `package.build`, off with `build = false`) and features: declared ones plus the implicit feature of each optional dependency no feature names as `dep:`, with defaults marked (at most 64). New tasks: `check --all-features` and `--no-default-features` for the workspace when a package has features, each feature checked alone, and `cargo run --example` per example. Task ids are now checked against the discovered packages, targets and features, and a name that starts with `-` is refused, so an id can never become a Cargo option (before, `cargo_args` accepted any package or binary name).
- **.NET (`ide-lang-dotnet`).** *Evaluation:* a project with conditional, computed or `Directory.Build.props`-affected properties offers `evaluate:<project>` (action Restore), which runs `dotnet msbuild <project> -nologo -getProperty:… -getResultOutputFile:<project dir>/obj/sorite-evaluation-v1.json` for `TargetFramework`, `TargetFrameworks`, `OutputType`, `AssemblyName`, `IsTestProject`, `IsTestingPlatformApplication` and `TargetPath`; `obj` is created first because MSBuild does not create it. A successful run rediscovers (the 016 restore rule), and discovery uses the result while it is newer than the project file, clearing the notes it answers; an older result is named ("evaluate again"). The file name is the protocol version (P4-008 generalises it). *Testing Platform:* MSTest.Sdk, xunit.v3, TUnit and runner-enabled projects are recognised; their test task is `dotnet run --project <file> [--framework f] -- --report-trx|--report-xunit-trx --results-directory <temp>` (no TRX switch for TUnit without the TrxReport extension). With `global.json` `"test": {"runner": "Microsoft.Testing.Platform"}`, `dotnet test --project|--solution` is used, TRX only when every test project writes it with `--report-trx`. In VSTest mode a whole-folder test task that includes such a project fails before running, naming the projects and the `global.json` opt-in. *TRX:* results named by method only (MSTest) get their class from the test definitions; stack-trace locations skip Source Link paths (`/_/src/…`) that do not exist on this machine.
- **Python (`ide-lang-python`).** New `environments.rs`: the project's Poetry environments, found by the name Poetry 2 computes (PEP 503 name, sanitised, 42 characters; first 8 characters of the URL-safe base64 SHA-256 of `normcase(realpath(folder))`; `-py*`) in `POETRY_VIRTUALENVS_PATH` or the platform cache; the conda environment `environment.yml` names, matched against the interpreters the toolchain service already found; `UV_PROJECT_ENVIRONMENT`. They are candidates after in-project environments and before the rest; nothing is selected or run. The package target lists version, build backend, lock files (uv, Poetry, PDM, Pipenv, `pylock.toml`) and up to 32 dependencies, also from Poetry 1 `[tool.poetry]`. New dependency: `sha2` (already in the workspace).

### Decisions and findings

- **`cargo metadata` is not justified.** The static model covers what the IDE shows and runs; `cargo metadata` would run Cargo (reading `.cargo/config.toml`, resolving dependencies unless `--no-deps`) at discovery. rust-analyzer runs it in trusted folders, which is what dependency and standard-library navigation already uses.
- **Workspace-wide `--no-default-features` is not per package.** Cargo unifies features: a member that depends on another with default features turns them back on, so the per-feature checks (`-p <pkg>`) are what shows a feature that does not build alone. The real test asserts both.
- **`dotnet test` refuses Microsoft.Testing.Platform projects from .NET 10** ("Testing with VSTest target is no longer supported…", observed with SDK 10.0.115 and MSTest.Sdk 4.0.2), hence running them as programs.
- **MSBuild's `-getResultOutputFile` does not create its folder** (MSB1025 with `DirectoryNotFoundException`), hence `obj` is created before the task.
- **Poetry 2 normalises the project name** (`My.App_x` gives `my-app-x-…`); the hash was checked against Poetry 2.4.3 (`poetry env use`, `env info --path`).
- **C# provider evaluated, not replaced.** csharp-ls 0.28 (MIT, Roslyn) still serves the solution on .NET 10; 0.29 needs .NET 11 (WSL fix section). Microsoft's Roslyn language server is now on nuget.org as per-platform packages (`roslyn-language-server.linux-x64` and others, prerelease 5.12.0-1.26426.8 when checked, [nuget.org](https://www.nuget.org/packages/roslyn-language-server.linux-x64)). It was not run here; replacing a working csharp-ls with a prerelease would be gratuitous, so it is recorded as the candidate to evaluate when it has a stable release (a manifest-level server choice, no code change in the crate).

### Requirement coverage

| Requirement | Evidence |
|---|---|
| Rust richer Cargo discovery, targets, features | `package_facts_features_and_their_tasks`, `members_group_packages_and_targets_follow_cargo_conventions`; real `features_examples_and_package_facts_from_the_manifest` (facts, example run, all/none/per-feature checks, a feature that fails alone at its line) |
| Explicit trusted `cargo metadata` where justified | Decided not justified (above; languages page) |
| Dependency and source navigation | rust-analyzer (`rust_analyzer_serves_the_cargo_workspace_with_one_server` covers definition in the workspace); into dependencies not exercised by a real test |
| Build target hooks; coverage hooks; assembly, LLVM IR, MIR | Per-target build/run/test/example tasks; coverage is 027, assembly/IR/MIR is 024 |
| .NET solution/project selection, trusted MSBuild model, conditional/computed properties | `an_evaluation_newer_than_the_project_resolves_conditions`; real `evaluation_resolves_conditions_and_testing_platform_tests_report_results` (conditional `TargetFramework` from `Directory.Build.props` evaluated, project becomes an executable with `run`, evaluate task withdrawn) |
| SDK/framework/`global.json` | 013B/013D (unchanged); `global.json` test runner read by `testing_platform_tests_run_as_programs` |
| VSTest and representative Microsoft.Testing.Platform | `testing_platform_projects_are_recognised`, `testing_platform_tests_run_as_programs`, `trx_results_named_by_method_get_their_class`; real MSTest.Sdk run (pass and fail with the failing line) and the existing xunit VSTest run |
| NuGet | `restore` task (existing); package views and operations are 028/029 |
| Source Link/PDB navigation where available | Not available without 021/022 (compiled artifacts and decompiler); Source Link paths are now skipped rather than reported as locations |
| Evaluate the C# provider without gratuitous replacement | Decision above |
| Python venv/uv/conda/pyenv/Poetry discovery | `poetry_environments_are_found_by_their_computed_name`, `conda_names_come_from_environment_yml`; real `a_poetry_environment_outside_the_project_is_offered_and_used`; pyenv/uv/conda installs through the toolchain service (013A–013D) |
| Project/package metadata | `package_metadata_and_lock_files_are_facts`; real Poetry test checks the facts |
| unittest/pytest | Existing real `the_chosen_interpreter_runs_the_package_and_its_tests` (re-run) |
| Coverage, version-aware bytecode | 027 and 025 |
| No automatic env creation, installation or evaluation | Evaluation only as a task the person starts in a trusted folder; candidates are never selected; the real tests create environments themselves as explicit setup |
| Missing tools clear | Existing `missing_cargo_and_untrusted_folders_never_run`, `sdk_mismatch_missing_sdk_and_untrusted_folders_never_run`, `a_missing_runner_and_untrusted_folders_get_guidance_and_never_run` (re-run) |

### Commands run (Linux x86_64 VM; Rust 1.97.0, .NET SDK 10.0.115, MSTest.Sdk 4.0.2, Python 3.13, Poetry 2.4.3, pytest 9.1.1, Pyright 1.1.414)

- `cargo test -p ide-lang-rust`: 15 pass. `-p ide-lang-dotnet`: 23 pass. `-p ide-lang-python`: 19 pass. `-p ide-languages`: 98 + 22 + 5 + 3 pass (one expectation updated: a Rust project now lists its package target first).
- `cargo test -p ide-core`, every target run on its own (disk): lib 117 pass; all 49 integration targets pass, opt-in real tests ignored.
- Real: `rust_real` 6 pass (incl. rust-analyzer); `dotnet_real` 7 pass (`csharp_ls_serves_the_solution` not re-run); `python_real` 4 pass (incl. Pyright).
- session-host `cargo test --locked`: 9 pass. Clippy `-D warnings` on the three crates and the changed real-test targets: clean. `cargo fmt`: clean. `tools/docs/language_matrix.py --check`: pass. Docs build: pass.

### Limitations

- Real tools checked on Linux only; Poetry's macOS and Windows cache folders and Windows path normalisation are from Poetry's documented behaviour, unit-tested only on Linux.
- Pipenv and PDM environments outside the project, Poetry's `virtualenvs.path` set only in its `config.toml`, and conda `envs_dirs` from `.condarc` are not read.
- A Rust edition or `rust-version` newer than the selected toolchain is shown, not reported as a mismatch.
- The MSBuild evaluation is per project and asks for seven properties; item lists (references, compile items) and per-configuration values wait for P4-008.
- TUnit and xunit.v3 runs are unit-tested only; only MSTest.Sdk was run.

## 018 — Persistent run/debug profiles and global execution toolbar

**Result:** done in the core (limits listed); the dialog and toolbar wait for the native workbench, as the unified-UI amendment says. People can save named run and debug configurations (shared in the folder, private per workspace, secrets on their own machine), preview exactly what will run, Run or Debug the selected one, Stop or Rerun the session, and start compounds such as an API and its frontend with explicit readiness. Everything runs through the existing task runner and debugger. Design: [Run configurations](../architecture/run-configurations.md), [ADR 0063](../adr/0063-run-configurations.md) (accepted with amendments 2026-12-11; proposed as 0062).

**Commits:** `46aab1c` (model, files, validation), `2e7c0cc` (subsystem: editing, selection, secrets, watching), `08d595f` (sessions: preview, Run, Debug, Stop, Rerun, compounds), `76fed8c` (commands, status item, provider-backed tests), `0e61d30` (real .NET + TypeScript compound test), then this close-out.

### What was built

- **Model (`ide-core/src/runconfig.rs`).** Kinds launch, attach, build, test, benchmark, profile, custom, compound and `provider:<task>`; every field the task lists (description, folder, project, target, toolchain requirement, build configuration, arguments, folder, environment with `secret = "<name>"` references, steps before, adapter, launch profile, console, browser, process, per-platform overrides, components). Versioned shared format (`version = 1`), per-entry errors, read-only newer or broken files, duplicate and reference checks (missing, nested compounds, loops), bounds on every list and value.
- **Subsystem (`run_configs.rs`).** Loads `.sorite/run.toml` per folder, private `run-configurations.toml` and owner-only `run-secrets.toml`; private entries override shared ones by id. Create, edit, rename (references follow), duplicate, delete, reorder, favourite, default, select and import; shared writes refuse read-only files, links and open documents with unsaved changes. The watcher reloads on edits on disk. Marks `Invalidation::RunConfigurations` (contract 1.3). Suggestions come from discovered targets and tasks (`sorite.execution.suggestions` is now Implemented).
- **Sessions (`run_sessions.rs`).** Preview with the resolved toolchain installation and masked secrets; the same validation again at the run boundary (trust, secrets, toolchains, limits, at most one debugged component). Run uses provider or custom tasks; Debug builds a target then debugs the reported artifact, or debugs a source program. Compounds start by `after` order and readiness (started, exited, output, delay); a failure cancels what waits for it; Stop ends only what the session owns; Rerun starts a new session.
- **Commands and presentation.** `run.run` (Ctrl+F5), `run.debug`, `run.stop`, `run.rerun` (Ctrl+Shift+F5), `run.selectConfiguration`, `run.editConfigurations`; status item `sorite.status.run`. Built-in commands that need a trusted folder are access class `Command`; agents cannot run them.
- **Tasks.** Secret values are masked in kept output and parsed lines (at first from 4 bytes; every length since the ADR 0063 follow-up below); the lasting-task limit rose from 2 to 4.

### Unified UI

The run and debug configuration dialog (U15) and the toolbar controls (U5) are built natively on the unified shell after UI-008 and NF-018, from the core API above (list, issues, preview, sessions, commands). Nothing ecosystem-specific is in the core: per-type fields come from providers' targets and tasks. The WebView workbench was not extended; its palette lists the new commands, and egui reports the two frontend commands as not handled by the core.

### Requirement coverage

| Requirement | Evidence |
|---|---|
| Named types, all fields, platform overrides | `runconfig` unit tests (`a_shared_file_parses_and_round_trips`, `bad_entries_are_reported_and_the_rest_load`) |
| CRUD, duplicate, rename, delete, reorder, favourite, default, import | `shared_edits_rename_duplicate_and_delete_keep_references`, `an_edit_on_disk_is_picked_up_and_imports_rename_clashes`, `shared_and_private_configurations_combine_and_persist_across_sessions` |
| Private vs shared with precedence; persist and restart | `private_entries_override_shared_ones_and_order_is_the_persons`, `shared_and_private_configurations_combine_and_persist_across_sessions` |
| Malformed settings, newer versions, links | `damaged_and_newer_files_are_reported_and_never_overwritten`, `a_newer_format_is_read_only_and_bad_toml_loads_nothing`, `a_link_is_neither_read_nor_written` |
| No secrets in shared files; secret redaction | `secrets_never_reach_the_shared_file_and_are_masked_in_debug_output`, `a_configuration_runs_through_the_task_lifecycle_with_its_secret_masked_in_the_preview`, `environment_overrides_apply_and_secrets_stay_out_of_debug_and_snapshots`; real compound test checks the API's output |
| Validation at edit and execution boundary; invalid/untrusted refusal | `invalid_configurations_are_refused_at_the_edit_boundary`, `untrusted_folders_and_unresolvable_toolchains_refuse_before_anything_starts`, `compounds_need_existing_acyclic_non_compound_components`, `toolchain_references_and_paths` |
| Provider suggestions without evaluation; cross-language switching | `suggestions_come_from_discovery_and_run_through_the_providers_tasks` (two synthetic providers) |
| Distinct Run vs Debug; build then debug | `debugging_a_target_builds_first_then_debugs_what_the_build_reported`, `a_source_program_is_debugged_with_its_arguments_and_attach_waits_for_the_debugger` |
| Stop and rerun the correct session; compound ordering, readiness, cancel | `a_compound_starts_in_order_waits_for_readiness_and_stops_only_its_own_runs`, `steps_before_run_in_order_and_a_failing_step_stops_the_start` |
| Partial failure visible | `a_failing_component_shows_partial_failure_and_cancels_what_waits_for_it` |
| .NET API + TypeScript frontend compound with failure and cancel | Real `run_configs_real`: `a_dotnet_api_and_a_typescript_frontend_run_as_one_compound_and_stop_together`, `a_failing_dotnet_api_leaves_the_frontend_unstarted_and_says_why` |
| Toolbar and command parity | `toolbar_commands_match_the_methods_and_agents_cannot_run_them`; fixtures `commands.txt`, `access-classes.txt`, `presentation.txt` |
| Toolchain as a requirement, preview shows the installation (amendment 2026-12-09) | `toolchain_references_and_paths`, `untrusted_folders_and_unresolvable_toolchains_refuse_before_anything_starts` |
| Platform foundations (amendment 2026-12-10) | Subsystem in `ide-fields.txt`, writer in `writers.txt`, invalidation marks, registered commands and status item, synthetic second provider in tests |
| Persistent selection; multiple variants of the same target | `two_variants_of_one_target_keep_their_own_arguments` (the id is the identity, not the target) |

### Commands run (Linux x86_64 VM; Rust 1.97.0, .NET SDK 10.0.115, Node.js 22.23.5)

- `cargo test -p ide-core`, per target (disk): lib 130 pass; `run_configs` 12, `run_configs_providers` 4, `tasks` 12, `commands` 6, `access` 11, `presentation` 8, `notifications` 5, `subsystems` 4, `proposals` 10, `foundations` 1, `files` 16, `debugger` 4, `ai_tools` 6, `output` 4, `resources` 10, `contracts` 6 pass.
- Real: `cargo test -p ide-core --test run_configs_real -- --ignored --test-threads=1`: 2 pass. Added to the real-toolchains CI job (Node.js 22 now pinned there).
- `cargo test -p ide-extensions`: pass. session-host lib: 9 pass. Clippy `-D warnings` (ide-core, axiom-desktop, session-host): clean. `cargo fmt`: clean. `tools/ci/selection.py check-tiers`: pass. Docs build: pass.

### Limitations

- Attach, and more than one debug session at a time, wait for 019; attach is refused with a clear message.
- Debug adapters do not receive the configuration's environment variables yet (019, amendment 2).
- Import reads only Sorite's format; no other editor's launch files.
- Secrets are kept in a private file, not the operating system's credential store (036). The Windows access list needs `unsafe` Win32 calls in `ide-private-file`, an owner-approved exception that 036 removes.
- Windows access-list tests run only in Windows CI (no Windows machine or Wine here); this container checks that the crate compiles and passes Clippy for `x86_64-pc-windows-gnu`.
- No dialog or toolbar yet in any frontend (native work after UI-008); real tools checked on Linux only.

### Owner decisions 2026-12-11 (ADR 0063)

The owner approved ADR 0062 (renumbered 0063: the native frontend queue's UI-001 took 0062 on its branch) with seven amendments; the table in the ADR names each one's owner.

| # | Amendment | Owner | Evidence or plan |
|---|---|---|---|
| 1 | Secrets private on every OS; never logged, previewed or shared; no minimum masking length; credential store planned | 018 follow-up; 036; P4-041 | `the_secrets_file_is_private_and_is_made_private_again_when_it_was_not` (Unix), `short_secrets_and_secrets_cut_by_the_line_limit_are_masked`, `masking_tests` (lib); `ide-private-file` `owner_only` (9 on every OS, plus 4 Unix and 6 Windows: one entry for the user shown by `icacls`, every widening by `icacls` seen and repaired, folder grants for Everyone not inherited, rename and move keep the list); the core test is no longer Unix-only. Amendments in 036 and P4-041 |
| 2 | Run and Debug consistent; unsupported options reported | 019 | Amendment in 019 |
| 3 | Custom commands in their own folder | 018 follow-up | `a_custom_command_runs_in_its_own_folder_of_a_multi_root_workspace` (shared file in the second folder, and a private configuration naming it by label) |
| 4 | Bounded readiness, cancellation, cycles, clear failures | 018 follow-up | `a_component_that_never_becomes_ready_fails_after_its_timeout_and_is_stopped`; cycles `compounds_need_existing_acyclic_non_compound_components` |
| 5 | Four-task limit provisional | P4H-010 | Amendment in P4H-010 |
| 6 | Importers and richer fields stay possible | Constraint | ADR 0063 |
| 7 | Native UI only | Native frontend queue | Unchanged plan (UI-008, NF-018) |

**Variation on 018: Windows access list (owner decision 2026-12-11).** 018 as first delivered refused to store secrets outside the user profile on Windows, because an explicit access list needs `unsafe` Win32 calls and the workspace forbids `unsafe`. The owner then approved `unsafe` for this as a temporary exception, to be tested thoroughly and replaced by the credential store in 036. New crate `ide-private-file` (`restrict_to_owner`, `is_owner_only`): Unix mode `0600`; Windows a protected access list with one full-access entry for the current user (`SetEntriesInAclW`, `SetNamedSecurityInfoW` with `PROTECTED_DACL_SECURITY_INFORMATION`; checked with `GetNamedSecurityInfoW`, `SE_DACL_PROTECTED`, one ACE, `EqualSid`). `unsafe` is denied in the crate except its Windows module; every block has a safety comment (`clippy::undocumented_unsafe_blocks` denied); no workspace dependencies; dependency `windows-sys` 0.61 (already in the lock through other crates). The profile check is gone: the core makes the temporary file private before writing it, and checks the file on every load. 036 removes the secrets file, the crate and the exception.

**CI fixes in the same change:** the WebView task test expected a secret in kept output; it now checks that the program receives the value (`received`) and that the output masks it. ide-process `outbound` test server reads the request body before answering (`ed814e3`; Windows reset the connection, os error 10054, in extended run 48729425111).

## P0 fix — Windows console windows and background launch storms

**Result:** fixed in the shared process layer, version control and toolchain discovery. Rowan reported many Windows Terminal windows (`git status`, `reg.exe query`, `node --version`, `vswhere`) when opening a workspace and during normal use, with `0x800700E8`.

### Root cause

- **Windows.** `ide-process` set no creation flags on Windows (`prepare()` was empty). The released application is a GUI-subsystem program with no console, so Windows gave every console child a new, visible console window. With Windows Terminal as the default terminal each window is a terminal window that takes focus; a child that had already exited gives `0x800700E8`. Debug builds have a console, which hid the defect from development and CI.
- **Loop.** Focus returning to the window refreshed every Git status (three Git runs each: filter list, status, filter check). Those runs opened windows, focus left and came back, and the cycle repeated.
- **Amplifiers.** Focus and watcher events postponed the pending read each time, so a steady stream could also starve refreshes. A read that kept failing or kept finding its configuration changed was retried on every event, with no back-off. Each toolchain rediscovery (one per newly activated ecosystem, and one per version file change) ran every `--version` and registry query again.

### Changes (`762d6e9`, `de699a9`, this commit)

- **Launch policy.** Every supervised child starts with `CREATE_NO_WINDOW` (safe `CommandExt::creation_flags`, no new dependency, no `unsafe`). Job objects, environment filtering, capture and cancellation are unchanged. The audit found no background launch outside `ide-process`: Git, toolchain probes, registry queries, language servers, debug adapters, tasks and the login-shell import all use it. The terminal uses a pseudo console (`portable-pty`), and debug targets use `internalConsole` through their adapters, so both keep their behaviour. The Linux sandbox's `bwrap` launch is Linux-only.
- **Version control.** Focus refreshes run at most once every 5 seconds; focus changes in between fold into one refresh. A due read is never pushed back. There is one read in flight per repository and two repositories at once (as before). Failed reads back off from 2 seconds, doubling to 5 minutes. Stale reads retry at most 4 times. A refresh by hand retries at once. `Ide::vcs_counters` reports reads, folded requests, retries, held-back reads and give-ups.
- **Toolchains.** `CachingRunner` reuses what a program printed while its file is unchanged, and reuses failures for 5 minutes. A rediscovery on request and a finished installation clear it (`Ide::toolchains_refresh`).
- **Diagnostics.** `ide_process::launch_stats()` counts launches, launch failures, failed exits, running and peak processes, in total and per owner. Failures are logged with executable file name, owner, elapsed time, exit status, reason and OS error code, at most 20 a minute; arguments are never logged. Failures in the IDE itself appear where they did before: a repository's failed status, toolchain diagnostics, server state.

### Measured process launches

`cargo run -p ide-core --example process_counts` runs on a real Git workspace with Python, JavaScript and Rust projects, under `strace -f -e trace=execve` (Linux x86_64 VM, one run each; before = `ac92833`, after = this fix). The `feedback` phase models the Windows loop: a focus event every time version control reports a change, for 10 seconds.

| Phase | Before | After |
|---|---|---|
| Open (discovery, first status) | 29 | 17 |
| Focus every 100 ms for 3 s | 3 | 3 |
| Feedback loop, 10 s | 78 (Git) | 9 (Git: three reads, one per 5 s) |
| Files written every 50 ms for 3 s | 0 | 0 |
| Three internal rediscoveries | 66 | 0 |

:::note[What these numbers do and do not show]

Linux shows no console windows, so the feedback phase is a model of the Windows loop, not a recording of it. Before the fix, the steady stream of writes and focus events postponed reads, which is why the edits row is 0 in both columns. That starvation is fixed: reads now run on schedule during a stream. No Windows hardware was available to count windows or launches directly.

:::

### Tests

- `ide-process` `tests/console.rs` runs supervised programs from `ide-gui-parent`, a GUI-subsystem helper. The helper has no console, as in the released application, and does not use the test runner's. On Windows the child and the child's own child report `GetConsoleWindow() == 0`, read through PowerShell so no `unsafe` code is needed. Without the flag, a console child of a GUI parent gets a window. Git (`git --version`) and registry (`reg.exe query`) output are captured from that parent. On every platform the tests also cover a missing program (reported, counted) and cancellation of a tree.
- `ide-core` `tests/vcs.rs`: a 2-second focus and change storm keeps one read in flight per repository and stays within a bounded number of reads. A failing repository is read about four times in 2 seconds instead of on every event, and a refresh by hand reads at once.
- `ide-core` `tests/tool_discovery.rs`: three rediscoveries start no program again. A changed program runs again. A refresh runs every probe.
- `ide-toolchains` unit tests: cache keys, program changes, invalidation and failure cooldown.

### Commands run (Linux x86_64 VM, rustc 1.97.0)

- `cargo test -p ide-process` (with `--test console`), `cargo test -p ide-toolchains --lib`, `cargo test -p ide-core --test vcs --test tool_discovery --test toolchains --test managed_toolchains`: pass.
- `cargo clippy -p ide-process -p ide-toolchains -p ide-core --all-targets -- -D warnings`: clean. `cargo clippy -p ide-process --all-targets --target x86_64-pc-windows-gnu -- -D warnings` and `RUSTFLAGS="-D warnings" cargo check -p ide-toolchains -p ide-core --tests --target x86_64-pc-windows-gnu`: clean.
- CI: extended run 48451071126 on `de699a9`: everything green except the new registry test on Windows (it read the key line, not the value). Fixed in `6a28272`; extended run 48457619424 and push run 48457621008 on `6a28272`: all green, including `children_of_a_gui_parent_have_no_console_window` on `windows-latest` and the four dev builds (Windows artefact `sorite-web-experimental-x86_64-pc-windows-msvc`).

### Limitations and unverified behaviour

- Not verified on physical Windows: an Explorer launch with Windows Terminal set as the default terminal, then with Console Host. The regression test checks the condition that decides both, a child without a console window, but it cannot change the default-terminal setting on a hosted runner. A manual check list is in [process supervision](../architecture/process-supervision.md#why-no-console-windows).
- A registry change made outside Sorite (a new Python) is seen after a rediscovery on request or a restart, not by automatic rediscovery.
- Counters are in the API and the logs; the workbench does not show them (WebView feature freeze).

## WSL fix — .NET, C# server and WebView under WSL2/WSLg

**Result:** three causes confirmed and fixed, two hypotheses open. Rowan ran Sorite natively in Ubuntu 26.04 under WSL2/WSLg against a large .NET monorepo with several solutions. The shell's `/usr/bin/dotnet` has SDK 10.0.111 in `/usr/lib/dotnet/sdk`, but Sorite reported SDK 10.0.400. Nested projects reported missing SDKs, the C# language server failed to start, build and run tasks failed (the same workspace works in another IDE), and startup printed Mesa, EGL, ZINK, DRM permission and GTK popup warnings.

Reproduction here: Ubuntu's `dotnet-sdk-10.0` package (10.0.115, `/usr/lib/dotnet`, `/usr/bin/dotnet` symlink), csharp-ls from `dotnet tool`, and a fixture monorepo with a root `global.json` (10.0.100, `latestFeature`), `Directory.Build.props`, a root `.slnx` with two projects, a nested service with its own `global.json` and `.slnx`, a tool project, and a `legacy/` folder pinned to 10.0.400 (`latestPatch`). No WSL machine was available; the Linux behaviour is the same code path.

### Confirmed root causes (reproduced, then fixed)

1. **SDKs from another .NET root were chosen.** Discovery lists every .NET root it finds (`/usr/lib/dotnet`, `~/.dotnet`, `DOTNET_ROOT`…). Resolution picked the best SDK across all of them, but `dotnet` only ever uses the SDKs beside itself. With `~/.dotnet/sdk/10.0.400` present and `~/.dotnet/dotnet` not on `PATH`, Sorite chose 10.0.400 while the terminal used 10.0.115. Fix (`4836360`): an SDK or runtime counts only if it belongs to the host a terminal would run (first on the task `PATH`, symlinks followed); others are listed as a problem naming both hosts.
2. **Static `global.json` reading was the authority, not the host.** Nested pins, roll-forward, and a `global.json` above the workspace folder were judged by Sorite's own reading. Fix (`4836360`): in trusted folders the running host answers `dotnet --version` per project folder (bounded, cached by host stamp and the `global.json` chain to the file-system root). Its answer confirms or replaces the choice; when it refuses, its own text is shown ("Requested SDK version: 10.0.400, global.json file: …"), which is what a nested project with an unmet pin now reports.
3. **The C# server failed silently and was restarted.** csharp-ls 0.29.0 targets only .NET 11 (`tools/net11.0`): on a .NET 10 machine `dotnet tool install -g csharp-ls` fails ("Settings file 'DotnetToolSettings.xml' was not found"), and a copy that is present exits with code 150 ("You must install or update .NET … version '11.0.0'"). Sorite restarted it three times and showed one stderr line. Fix (`4836360`): a server that exits before initialisation finishes fails once, not restarted, with up to 8 stderr lines. csharp-ls 0.26 to 0.28 target .NET 10.
4. **WSLg's GPU was treated as no GPU.** WSLg exposes the GPU as `/dev/dxg` (Mesa d3d12), not `/dev/dri/renderD*`, so `--renderer auto` chose software compositing. Fix (`bf82665`): `/dev/dxg` counts as a GPU, and the after-paint check accepts a web process holding it. A one-line diagnostic names the outcome, the device, locked render nodes (with the `render` group fix) and the display kind, including WSL.

### Hypotheses (not confirmed)

- **Where 10.0.400 came from on Rowan's machine:** a stray `~/.dotnet` (cause 1) or a nested `global.json` pin (cause 2). Both are fixed; which one applies needs `dotnet --info`, the `global.json` files, `$DOTNET_ROOT` and `ls ~/.dotnet/sdk` from that machine.
- **Build and run failures:** with the right host they pass here (`builds_use_the_dotnet_that_runs_in_a_terminal`). Two possible remaining causes: the wrong SDK (cause 1 or 2), or the task environment dropping variables whose names look secret (`*_TOKEN`, `*_PASSWORD`…), such as private NuGet feed credentials: `NuGetPackageSourceCredentials_<feed>` (contains `CREDENTIAL`) and `NUGET_AUTH_TOKEN` are both left out of task processes, while a terminal passes them on. A restore against an authenticated feed would then fail in Sorite and work in a terminal or another IDE. The build test also passed without the host fix, because the `dotnet` folder comes first on the task `PATH`; it guards the behaviour rather than reproducing a failure.
- **Mesa, EGL and ZINK lines:** reproduced under a headless Wayland compositor (Weston) with no GPU, with software compositing on; they come from Mesa probing drivers in WebKit's processes. On WSLg they are expected while Mesa falls back to d3d12. The DRM permission warning means render nodes exist but the user cannot open them; the diagnostic now says so.
- **`Tried to map a popup with a non-top most parent`:** Sorite opens no GTK popups (HTML menus; native dialogs parented to the main window). The popups are WebKit's (`<select>` lists, its own context menu, tooltips); GTK 3 on Wayland prints this when one opens while another popup is open, and does not show it. Not reproduced: the headless compositor has no pointer input.

### Tests

- `ide-toolchains` `requirements/tests.rs` `sdks_count_only_for_the_host_that_runs` (Unix): a `/usr/bin/dotnet` symlink host with 10.0.115 and a stray root with 10.0.400; 10.0.115 is chosen and the stray SDK is reported.
- `ide-core` `tests/dotnet_real.rs` (ignored, run by the CI .NET jobs): `nested_global_json_is_resolved_by_the_dotnet_that_runs` (fails with the host rule removed; checked) and `builds_use_the_dotnet_that_runs_in_a_terminal`.
- `ide-languages` `tests/lsp_lifecycle.rs` `a_server_exiting_before_it_starts_fails_once_with_its_reason`.
- `src-tauri` `renderer` unit tests `wsl_gpu_device_counts_as_a_gpu` and a WSLg scan case.

### Commands run (Linux x86_64 VM)

- `cargo test -p ide-toolchains`, `cargo test -p ide-languages --lib --test lsp_lifecycle`, `cargo test -p ide-core --test project_requirements --test toolchains --test tool_discovery --test managed_toolchains --test languages`: pass.
- `dotnet_real` with `--ignored --test-threads=1` against Ubuntu's SDK 10.0.115: 7 pass.
- `cargo test --lib renderer` in `src-tauri`: 7 pass. `cargo clippy --all-targets -- -D warnings` clean in the touched crates and `src-tauri`.
- `sorite-web` started under Weston (headless, `GDK_BACKEND=wayland`): diagnostic line and Mesa warnings as described above.

### Limitations

- Not run on WSL2/WSLg or on a real GPU under Wayland.
- csharp-ls 0.29 needs .NET 11. On .NET 10 install 0.28: `dotnet tool install -g csharp-ls --version 0.28.0`. Sorite does not provision csharp-ls itself yet (catalogue maintainer is an open owner decision).
- Secret-looking variables are still left out of task environments by design; if private feeds need them, they must be set in the task or profile.
- The GTK popup warning comes from GTK and WebKit; Sorite cannot change it without replacing WebKit's own popups.

## 019 — Advanced shared debugger

**Result:** done in the core (limits and deferrals listed); the debugger view waits for the native workbench, as the unified-UI amendment says. The shared debugger now has breakpoint conditions, hit counts, logpoints, function, data and exception breakpoints kept per workspace; several sessions at once with attach; Run and Debug taking the same options; threads, async stacks, an explicit console and adapter-served sources; registers, read-only memory, disassembly and instruction steps; and adapters that are loopback servers or are started by a language server, with their child sessions. Java and Node.js/TypeScript debugging are new. The owner accepted the checkpoint on 2026-12-11 with amendments (below): server adapters are now checked to listen on loopback only, child sessions cannot widen their parent's scope, and attach follows a cross-platform policy. java-debug 0.53.1, the latest release, listens on every interface and is therefore refused until a release with its token protocol. Design: [Debugging](../architecture/debugging.md), [ADR 0066](../adr/0066-debug-adapter-transports-and-child-sessions.md) (accepted with amendments).

**Commits:** `5b250c2` (Run/Debug parity, several sessions, attach), `f0de72b` and `1da5a88` (console masking), `26223ed` (breakpoints), `ed977cd` (threads, console, sources), `a037dcd` (native inspection), `17a3845` (server adapters, child sessions), `36f4840` (Java), `6232132` (Node.js and TypeScript), then the close-out `6d834fe` and the owner's amendments (this change). Also in this period: `6f35b83` (018 Windows access list exception), `0ab581d` (NF-R10) and the native frontend's `run.stop` key (NF-R11, in `26223ed`).

### What was built

- **Contracts.** Provider contract 3.1: `DebugConfig` carries the configuration's environment (secrets resolved at start, masked in the console) and working folder; a provider passes them or refuses. Contract 3.2: `LaunchPlan.transport` is `Stdio`, `Server` or `LanguageServer` (commands to resolve arguments and to start the adapter). Older providers keep stdio and get options they cannot take refused.
- **`ide-debug`.** Breakpoint options and kinds (`breakpoints.rs`; an unsupported option is never sent, the breakpoint says why), thread selection and frame hints, console evaluation (`repl`), loaded sources and `source` requests, native views (`native.rs`: memory, disassembly, own base64 decoder, no new dependency), transports (`connection.rs`: stdio, server with a loopback port read from at most 200 lines, connect, deferred) and child requests.
- **Core.** `BreakpointStore` subsystem (`<config>/breakpoints.toml` per workspace; a damaged or newer file is read-only). The debugger subsystem keeps up to four live sessions with focus, parents and children; stopping one never ends another. Language-server adapters are prepared step by step from `poll` with a 300 s deadline, holding the server (`hold`/`release` on the server manager) for the session's life. Every change marks `Invalidation::Debug`.
- **Providers.** `sorite.java/debug` (java-debug inside JDT LS: `vscode.java.resolveClasspath`, `vscode.java.startDebugSession`) and `sorite.javascript/debug` (js-debug's `dapDebugServer.js` on an ephemeral loopback port, `pwa-node`, the project's Node, type stripping for TypeScript). Both find adapters the person installed; neither downloads.
- **Commands.** `debug.stopAll`, `debug.stepInstruction` and `debug.removeAllBreakpoints`, with core handlers (access class `Command`).
- **Fakes.** The fake DAP adapter gained breakpoint semantics, `--threads`, `--native`, `--overread`, `--server`, `--child`, `--echo-launch` and `attach`; the fake language server gained `workspace/executeCommand` (`fake.echo`, `fake.startServer`).

### Unified UI

The debugger view is built once, natively, in the Debugger workspace of the bottom dock after UI-008 and NF-018, from the core API above (sessions, threads, console, sources, memory, disassembly, breakpoints). Gutter, inline values, toolbar and dock read the same state; new capabilities are sections of that workspace. The WebView workbench was not extended; its palette lists the new commands.

### Requirement coverage

| Requirement | Evidence |
|---|---|
| Conditional, hit-count, function, data breakpoints, logpoints, exception filters; persistent | `breakpoints` (9 tests, e.g. `conditions_hit_counts_and_logpoints_decide_when_to_stop`, `data_breakpoints_watch_a_value_of_the_session_and_say_when_they_cannot`, `breakpoints_options_and_filters_are_kept_per_workspace`, `a_damaged_or_newer_breakpoints_file_is_reported_and_never_overwritten`) |
| Capability negotiation, no fake support | `a_debugger_without_these_kinds_never_gets_a_plain_breakpoint_instead`, `a_debugger_written_before_contract_3_1_refuses_variables_and_says_so` |
| Launch and attach; attach scope | `attach_joins_a_running_process_and_detaching_leaves_it_running`, `attach_settings_a_process_cannot_take_are_refused_before_anything_starts`, `debugging_needs_trust_and_attach_never_joins_this_process_or_process_0` |
| Run and Debug parity (ADR 0063 amendment 2) | `run_and_debug_pass_the_same_arguments_variables_and_folder_with_secrets_masked` |
| Concurrent sessions, compound debug, no cross-session termination, compound cleanup | `a_compound_debugs_two_components_at_once_and_stop_ends_only_its_own_sessions`, `more_live_sessions_than_the_limit_are_refused_and_ended_ones_make_room` |
| Threads, async stacks, console, loaded sources, source navigation | `another_thread_can_be_inspected_and_async_boundaries_are_not_frames`, `console_expressions_are_explicit_and_late_answers_lose_their_children`, `loaded_sources_follow_events_and_sources_are_bounded`, `threads_console_and_sources_of_the_focused_session` |
| Explicit evaluation separate from prediction | Console and watch results are never in `debug_snapshot`; `the_ai_snapshot_is_labelled_observed_and_goes_stale_on_resume_and_stop` |
| Registers, bounded read-only memory and read errors, disassembly/mixed view | `registers_memory_and_disassembly_are_read_only_bounded_and_of_one_stop` (an over-long answer is refused), `memory_disassembly_and_instruction_steps_of_native_code` |
| Late events after resume and stop | `duplicate_and_late_answers_are_ignored_and_slow_ones_time_out`, `console_expressions_are_explicit_and_late_answers_lose_their_children` |
| Server adapters, child sessions, language-server adapters | `an_adapter_server_is_reached_on_loopback_and_child_sessions_join_it`, `a_refused_child_is_reported_and_a_silent_server_fails_the_session`, `a_deferred_session_waits_for_its_port_and_gets_its_arguments_first`, `an_adapter_servers_child_session_is_debugged_and_stopped_with_its_parent`, `a_language_server_starts_the_adapter_and_resolves_launch_arguments_first`; unit `only_a_loopback_port_is_taken_from_what_a_server_prints` |
| Real sessions (five ecosystems; Java refusal only) | Rust `lldb_dap_stops_inspects_steps_and_ends`, C++ `lldb_dap_debugs_a_cmake_built_cpp_program`, Python `debugpy_stops_inspects_steps_and_ends` (run here and in CI); C# `netcoredbg_stops_inspects_steps_and_ends` (CI 48757703553: pass); Node.js `node_debug_stops_in_a_child_session_and_passes_arguments_through_js_debug` (CI only: not run in 48757703553 because the adapter download step before it hit HTTP 429; see below); Java `java_debug_stops_inspects_and_passes_arguments_through_jdt_ls` checks only that 0.53.1 is refused (run here: pass). No real Java debug session has run: no java-debug release with the token handshake exists (newest is 0.53.1). Real Java debugging and stepped Java prediction are an approved deferral to P4-026 (owner decision D2, 2026-12-16) |
| Platform foundations (amendment 2026-12-10) | Debug providers register through the provider registry (synthetic second registrants: the fake providers in `run_configs_providers`, `debug_inspection`, `debugger`, including a contract 3.0 one); `BreakpointStore` subsystem in `ide-fields.txt`; `Debug` invalidation; commands with handlers and access classes in `commands.txt`, `access-classes.txt`; AI cannot control the debugger (agents get the snapshot only) |
| Loopback-only listeners, endpoint tokens (amendment 2) | `an_adapter_listening_beyond_loopback_is_refused_and_tokens_are_sent_first`, unit `listeners_are_read_from_the_kernel_tables`, `a_loopback_listener_is_private_and_a_wildcard_one_is_exposed`; core `a_language_server_starts_the_adapter_and_resolves_launch_arguments_first` (token from `{host, port, authToken}`, a non-loopback host refused); real Java 0.53.1 refused |
| Child sessions in scope; malformed and unauthorised children; parent termination; trust revocation (amendment 2) | `child_sessions_only_join_targets_the_adapter_started` (allow-list and a real exchange), core `a_child_that_names_its_own_target_is_refused_and_nothing_starts`, `an_adapter_servers_child_session_is_debugged_and_stopped_with_its_parent` (parent stop and trust revocation end children) |
| Attach policy (amendment 3) | lib `attach` tests (`linux_ownership_privileges_and_start_time`, `windows_owner_from_tasklist` on Windows, `an_own_process_is_read_and_a_reused_number_is_noticed`, `this_process_and_process_0_are_never_attached`); core `attach_joins_a_running_process_and_detaching_leaves_it_running` (picker target, reused number refused, detach leaves the process running) |

### Commands run (Linux x86_64 VM; Rust 1.97.0, LLVM 18 lldb-dap, GDB 15, Python 3 with debugpy, Java 25 with JDT LS 1.64 and java-debug 0.53.1, Node.js 22)

- `cargo test -p ide-debug`: unit 11 and `sessions` 14 pass. `cargo test -p ide-core` per target (disk): `breakpoints` 9, `debugger` 4, `debug_inspection` 4, `run_configs_providers` 10, `run_configs` 15, `prediction` 5, `commands` 6, `access` 11, `languages` 8, `semantics` 18, `declared_adapters`, `output` pass. `ide-languages` `lsp_lifecycle` 4, `lsp_semantic` 22, `declared_lsp` 5 and the `javascript` feature tests 101 pass. `ide-lang-java` 32, `ide-lang-javascript` 31 and the other language crates pass.
- Real: `debug_real -- --ignored` without netcoredbg: lldb-dap Rust, C++ and predictions, and debugpy, 5 pass (run without the shared `CARGO_TARGET_DIR`: with it the fixture's build lands outside the project and source evidence stays unknown). `java_real java_debug_…`: pass in 11.8 s.
- Not run here: netcoredbg (not installed) and js-debug (running the downloaded adapter was not permitted in this environment). Both run in the real-toolchains CI job; CI installs js-debug-dap 1.105.0 and java-debug 0.53.1 with pinned SHA-256 checksums.
- Clippy `-D warnings` on the workspace, `cargo fmt`, Windows (`x86_64-pc-windows-gnu`) checks of ide-core, ide-debug, ide-lang-java, ide-lang-javascript and ide-languages tests, `tools/ci/selection.py check-tiers`, `tools/docs/language_matrix.py --write`: clean.
- Extended CI 48742070590 on `6f35b83` (018 exception): green.
- Extended CI 48757703553 on the close-out `6d834fe`: real C# (netcoredbg) debugging passed; Rust, C++, Python and the .NET + TypeScript compound passed. Failures, all fixed in this change: `breakpoints.rs` missing from the writers list (`writers.txt`, PF-008), the extension schema lacking NF-R10's `icon`, a Windows-only race in `run_and_debug_pass_the_same_arguments_variables_and_folder_with_secrets_masked` (the folder was removed while the adapter still ran in it), and Maven Central answering the java-debug download with HTTP 429, which skipped the js-debug install and failed the Java and Node.js debug tests (adapter downloads are now cached and retried). Maven and Gradle tests in `java_real` also met 429s. The rerun is recorded below.
- Amendments: `ide-debug` unit 13 and `sessions` 16, `ide-core` lib `attach` 3, `debug_inspection` 5, `debugger` 4, `run_configs_providers` 10, `run_configs` 15, `breakpoints` 9, `proposals` 10, `ide-schemas` pass; `java_real java_debug_…` against the real 0.53.1: pass (refused as expected). Clippy on the workspace, Windows checks of ide-debug, ide-core and ide-lang-java: clean.
- Extended CI 48763075208 on the amendments `294210a`: real Node.js debugging through js-debug 1.105.0 in a child session passed, real C# (netcoredbg) passed again, real Java confirmed the 0.53.1 refusal, and lldb-dap, debugpy, Rust, C++, Python, Windows and Linux passed. One failure, on macOS only: `an_adapter_server_is_reached_on_loopback_and_child_sessions_join_it` timed out waiting for a note from the fake adapter. The likely cause: two connections of the fake server appended to its record file at once, and each line took two writes, so lines could splice. The fake now writes each line in one call (fixed with NF-R12); the next extended run confirms it.

### Limits and deferrals

- **Hot reload and hot swap: approved P2 deferral** to P4-026, as optional, capability-negotiated provider features (.NET Hot Reload, JVM HotSwap, JavaScript live editing); unsupported runtimes say so.
- **Java debugging is refused with java-debug 0.53.1** (it listens on every interface). The token protocol of later releases is implemented and tested with the fake adapter, not yet with a release (P4-026).
- Java and Node.js attach, browser debugging and Python module launch: provisional limits, assigned to P4-026.
- The attach policy and loopback check on Windows and macOS are checked in CI only; hardware verification, and whether ending an attached native adapter on Windows can end its debuggee, are in P4-026 and P4-041.
- Child sessions are joined only on server adapters; a stdio adapter's `startDebugging` is refused.
- At most four live sessions (`MAX_LIVE_SESSIONS`), provisional; reviewed in P4H-010 with task concurrency, language services and resource governance.
- Real Java and Node.js debugging checked on Linux only (CI runs real toolchains on Linux).
- No debugger view in any frontend yet beyond the earlier WebView and egui panels (native work after NF-018).

### Owner decisions 2026-12-11 (ADR 0066)

The owner approved the checkpoint subject to green extended CI, accepted ADR 0066 and asked for:

| # | Amendment | Where | Status |
|---|---|---|---|
| 1 | Accept the transports, lifecycles, negotiation, child sessions and core ownership; keep providers; no extra debugger protocols in the core | ADR 0066 | Accepted |
| 2 | Loopback-only listening checked; endpoint trust documented (loopback is not authentication); children never widen scope; child launch and attach reviewed; bounds, cancellation, cleanup; `runInTerminal` refused; regression tests | This change | Done (tests above). Found: java-debug 0.53.1 listens on every interface, so Java debugging is refused until a newer release |
| 3 | Cross-platform attach policy: ownership, elevated processes, process id reuse, explicit intent; detaching never ends the process | This change (`ide_core::attach`) | Done; Windows and macOS in CI only |
| 4 | Hot reload and hot swap deferred to P2, as optional negotiated provider features | P4-026 | Approved, recorded |
| 5 | Java and Node.js attach, browser debugging, Python module launch kept on the roadmap | P4-026 | Recorded |
| 6 | Four live sessions provisional | P4H-010 | Recorded |
| 7 | Real C# and Node.js results in extended CI; platform verification kept; native Debugger workspace at the agreed point; observed, evaluated and predicted values distinct; no implicit AI control | This ledger, P4-026, P4-041, NF | C# passed in 48757703553 and 48763075208; Node.js passed in 48763075208 |

## NF-R12 — Multi-caret typing in the core

The native frontend's request NF-R12 (backlog: core typing rules for several carets), done after the 019 approval.

- `ide_text::Document::execute_each_with` runs an editing command at every selection with the single-caret rules, as one transaction and one undo step; `SelectionSet::normalized` merges ranges that share text. `Ide::edit` uses it; `Ide::set_selections` is new, and `move_caret` moves every caret. Design: [text architecture](../architecture/text.md#edits-undo-and-dirty-state).
- The single-caret path is unchanged: `execute_with` and `execute_each_with` share one planner, and the committed single-caret `typing-vectors.json` still matches.
- `typing_vectors.rs` checks the core against the WebView editor's 1,650 multi-caret cases (`typing-vectors-multicaret.json`, generated from CodeMirror and `conveniences.ts` on the native frontend branch, never rewritten by the core). 1,548 match exactly. The other 102 are the two deliberate differences in [known limitations](./limitations.md#editing); for the per-caret ones the core's text must also equal running the single-caret command at each caret in turn.
- Tests: `ide-text` lib 51 (6 new), `ide-core` `replica` 23 (1 new), `semantics` 18, `session` 26, `history` 4, `search` 7, `transactions` 12, `commands` 6, lib 135; `typing_vectors` 2.

## Unsafe policy (UP-001 to UP-003)

ADR 0064's first packages, run after the 019 approval and NF-R12. The policy documents came from the planning branch (merge `0739726`).

- **UP-003 (E-01).** `ide-private-file` works on open files only: `create_new`, `open_existing` (no links), `restrict(&File)` (sets the protected list with `SetSecurityInfo`, then reads it back through the same handle with `GetSecurityInfo` and fails if it is not owner-only), `is_owner_only(&File)`. `SetNamedSecurityInfoW`/`GetNamedSecurityInfoW` are gone. Unix uses `fchmod` and opens with `O_NOFOLLOW | O_NONBLOCK`. On Windows the temporary secrets file shares only deletion while it is written. `fsio::replace_private_file` creates the temporary file through `create_new`; `make_private` opens once and checks and fixes through that handle. Every block holds one operation; the `sys` module has a `# Safety` section.
- **UP-002.** Policy lints (`unsafe_code` forbid, `unsafe_op_in_unsafe_fn`, five Clippy unsafe lints at deny) in every workspace: root, src-tauri, session-host, both hosts, the native-frontend experiments and webview-lab, and `tools/perf` now inherits them. `unsafe-exceptions.toml` mirrors the register. `tools/ci/unsafe_check.py` (18 seeded tests) checks lint tables, sources (string literals too in macro crates), operations in registered modules, patches, lint-lowering config, and register consistency. `tools/ci/unsafe_lint_cases.py` seeds five ways unsafe can hide. `CI result` now fails when a selected job or platform leg is skipped, cancelled or missing (`tools/ci/ci_result.py`, 7 tests). Clippy runs on Windows and macOS for every Rust change. Added `.github/CODEOWNERS`.
- **Findings.**
  - rustc does not apply `unsafe_code` to code that another crate's `macro_rules!` or proc-macro expands to. The boundary check is the control there: it scans first-party macro crates, including strings. A local macro, a build-script `include!` and `#[cfg(windows)]` code are refused by the lint.
  - The first Windows Clippy pass found two Windows-only defects that CI had never linted, both fixed: a loop that never looped in the toolchain unpacker, and an oversized enum variant in `resources.rs`.
- **Independent review.** A separate review session that did not write the code read every `unsafe` block of `ide-private-file` and its callers. It found all 18 blocks sound and the module within E-01's operations. It raised three should-fix points, all dealt with in this change:
  - Cloud-synced files carry a reparse point and were refused; only links are refused now.
  - A folder failed with the wrong error; folders now open with backup semantics and are refused as `InvalidInput`, and the tests assert the kind.
  - The comments overstated what sharing keeps out; this is now a recorded residual risk in the register.
  - Notes kept open: a file owned by another user is not checked for its owner; Unix opens read-only, so a `0200` file reports an error.
- **UP-001.** The policy wording is now in the coding standards, dependencies, components, ADR 0001 (note), ADR 0063 (pointer to E-01), ADRs 0010 and 0012, process supervision, the hardening page, AGENTS.md, and the rust-engineering, security and code-review skills. Amendments went to 036 (Windows secrets to Credential Manager, E-01 retires, no silent weaker fallback, Unix-only file fallback) and P4H-006 (UP-008).
- **Checks.**
  - `tools/ci` tests: 62 pass. `unsafe_check.py` passes on the repository. The seeded cases pass locally on Linux (`cfg-windows` runs on the Windows runner).
  - `ide-private-file` Linux tests: 18 pass. `ide-core` `run_configs`: 15 pass.
  - Clippy with `-D warnings`: clean for the root workspace, src-tauri and session-host on Linux, and for the Windows-specific crates on `x86_64-pc-windows-gnu`.
  - Not run here: the Windows tests of `ide-private-file` (CI only), macOS Clippy, and the native-frontend experiments, which no CI job builds.
- **Extended CI 48771190662** (`030066d`): the boundary check, `CI result` wiring, Windows Clippy and .NET jobs passed. Two `ide-private-file` tests failed, both fixed in the NF-R13 follow-up:
  - On Linux and macOS runners (not root), a `0200` or `0000` file could not be opened read-only. `open_existing` now opens a `0200` file for writing (no truncation; `fchmod` needs ownership only). A `0000` file opens only for the superuser; for anyone else it is `PermissionDenied`, never reported as shared. Rechecked here as an unprivileged user.
  - On Windows, a handle with `WRITE_DAC` but without `READ_CONTROL` could still read the list back (owner rights), so `restrict` succeeded. The test now checks the invariant (the list is set, and success never comes without it) instead of an error Windows does not give. The read-back failure path has no Windows test.
  - **Extended CI 48776717365** (`12bf656`): on that runner the same `WRITE_DAC`-only handle left the list unchanged, so the outcome differs between Windows runners. The test now states only the invariant that matters: `restrict` never succeeds unless the file reads back owner-only; a refusal is allowed and logged. The settings schema test failure of 48775164039 (`[appearance]` missing from `sorite-settings.json`) was fixed in `12bf656`; Linux and macOS Rust passed.
  - The same run's real-toolchain job failed once in `lldb_dap_debugs_a_cmake_built_cpp_program` (passed in 48763075208 and 48767365131): the program ran and exited 0, then lldb-dap's output stopped partway through a message while it tore down, and the session reported a failure. A stream cut off after the program exited or a stop was asked for now ends the session normally; before that it still fails with the reason. Fake adapter flags `--truncate-at-exit` and `--truncate-after-init` cover both sides (`tests/sessions.rs`; the first fails without the fix).
  - macOS WebView's cleanup check saw three system WebKit services still running 10 s after exit; the two previous runs passed and nothing in the WebView changed, so this is treated as timing until it repeats.
- **Owner action.** Done on 2026-12-11: the owner made `CI result` (from GitHub Actions) a required check of the `Main` ruleset; checked read-only through the API the same day. The steps stay on the [register page](../development/unsafe-exceptions.md#owner-action-require-the-check).

## NF-R13 — Appearance core

ADR 0065's first step (the plan calls it NF-R11; that number was taken by the `run.stop` key), done by the Phase 3 queue owner before NF-023. Data only: no SVG, no manifest format 5, no third-party packs (P4-035).

- **Contract.** `ide_contracts::appearance`: key registry version 1 (every closed key of the specification, open families as identifiers), `parse_key` (closed, forward and open keys; `safety.*` reserved), `Classification` (fixed size, at most 6 semantic keys in registry priority, 4 project keys, 4 modifiers), `ClassifyRule`, `Slot`, `Glyph` (the UI-002 set), inline `Badge`, `AssetRef`, `Tint`, `IconRef`. `Invalidation::Appearance { slot }` (invalidation version 1.4).
- **Producers.** Language modules declare `classify` rules (format 4, additive; bundled Rust, C/C++, C#, Java, JavaScript/TypeScript and Python modules now do). Git answers `linguist-generated` from `.gitattributes` and `info/attributes` through the shared exclusion service, checked against `git check-attr`. `Ide::classify_path` combines language, rules, attributes and exclusions; symbol, completion and target kinds, project keys and modifiers come through `Facts`.
- **Resolver and packs.** `ide_core::appearance`: the subsystem `Appearance` (new `Ide` field with its reason) owns `[appearance]` settings, the append-only interner (at most 8,192 ids), the rule matcher, and the built-in packs as data in the mapping schema (`builtin/appearance/*.toml`) plus the language modules' badges. `resolve` walks tiers 1 to 8 over the person's overrides, then the built-in pack; overlays and high contrast as specified; lookups use stack buffers and borrowed keys. A pack that is not installed keeps the choice, uses the built-in pack and is reported.
- **Settings.** `[appearance]`: one pack per icon slot, `color_theme` (the old top-level `theme` is read and moved on the next save), `icon_size`, `high_contrast`, `[appearance.overrides]`. `Ide::set_appearance`, `restore_appearance_defaults`; `set_theme` marks `Appearance { ColorTheme }`.
- **Look.** The built-in file pack maps no roles, so today's icons are unchanged: badges by language, generic file and folder glyphs. `tests/fixtures/appearance-resolve.txt` records what the resolver returns for a corpus of 56 paths.
- **Tests.** `ide-contracts` lib 18 (7 new), `ide-extensions` manifest (1 new), `ide-vcs` git 8 (1 new), `ide-core` appearance 7 (new) and lib 138 (3 new), `subsystems` 4, `session` 26, `languages` 8, `extensions` 4. Clippy clean on Linux and, for `ide-core` and `ide-vcs`, on `x86_64-pc-windows-gnu`.
- **Not done here, by design.** Third-party packs, `selected` and `extends` layers (the walk must then interleave layers per tier), colour theme and typography contributions, contrast validation and asset caches are P4-035; project, framework and build-system identifiers are bound once P4-007 and P4-020 to P4-022 register them. "No allocation per lookup" holds by construction and is not measured: a counting allocator needs `unsafe`, which the policy forbids in tests too.

## NF-R14 and NF-R15 — Server refreshes and editor menu

Requests from the native frontend thread after NF-014.

- **NF-R14 (defect, both frontends).** A server that is still indexing (rust-analyzer) answers inlay hints, code lenses and semantic tokens with nothing, then sends `workspace/{inlayHint,codeLens,semanticTokens}/refresh`. The client acknowledged and dropped those requests, and the core kept the empty answers for the revision, so nothing appeared until the next edit. The client now reports each refresh (`RefreshKind`, `ManagerEvent::Refresh`); the core drops what it holds or has in flight of that kind for the server's documents, counts it (`Ide::semantic_refreshes(id)`, for frontends that remember what they asked) and marks `Semantics { doc }`. `workspace/diagnostic/refresh` needs nothing: diagnostics are pushed. Regression test: `semantics::server_refresh_requests_drop_held_results_so_they_are_asked_again`, with the fake server's new `--indexing` mode.
- **NF-R15.** Ten more language commands appear in the editor context menu (outgoing calls, supertypes, subtypes, refactor, extract, move, organise imports, remove unused imports, fix all, format selection); `commands.txt` updated.
- **Tests.** `ide-core` `semantics` 19 (1 new), `commands` 6; `ide-languages` lib 102 (1 new).
- **NF-R16.** Servers send `workspace/*/refresh` only to clients that declare `refreshSupport` (rust-analyzer included), so NF-R14 did nothing with real servers. The client now declares it for inlay hints, code lenses and semantic tokens; `lsp_lifecycle.rs` checks the recorded `initialize`. The native frontend thread checked it against rust-analyzer 1.97: the refresh counter moves about 1 s after opening, and every hint arrives.
- **Lens commands.** rust-analyzer drops its implementations and references lenses unless the client lists `rust-analyzer.showReferences` under `experimental.commands.commands`, and drops Run and Debug lenses unless it lists `rust-analyzer.runSingle` and `rust-analyzer.debugSingle` (checked in its source, `config.rs` `client_commands` and `to_proto.rs` `code_lens`). `ServerConfig.client_commands` now carries the lens commands the editor carries out for that server, filled from the provider (`client_lens_commands`), and `initialize` announces them. Only `showReferences` is announced for Rust. Run and Debug lenses stay off: carrying them out means mapping rust-analyzer's runnable onto run configurations and trust, which needs its own package. `semantics.rs` checks the announced list.
- **Extended CI 48782407025** (`462ea44`): macOS failed `lost_and_failed_replies_are_reported_and_not_replayed` (passed on every earlier run). A lost reply still means the save was written, so the file watcher follows up with a read through the target. FSEvents delivered that later than the test's wait, and the read took the fault meant for the next open, which then succeeded. The test is split into two with separate fixtures, so each fault meets only its own request; both assertions are unchanged.
  - WebView Linux failed `chat_previews_exactly_sends_by_id_streams_and_cancels` once ("4 AI requests are already running"): the AI request limit is process-wide by design, and the five tests in `src-tauri/tests/ai.rs` ran requests in parallel in one process. They now take turns through a lock held by each test session; the limit and the assertions are unchanged.

## Final acceptance

Record per-language and supporting-file capability matrix, native platform results, functional/build/security checks, approved distribution decisions, advisory performance assessment relative to Phase 2.5H, and independent review. No hard performance gates.

Package 039 keeps this record in the [Phase 3 acceptance trace](./phase-3-acceptance.md).

## IntelliJ keymap (EM-010 keymaps brought forward)

Owner request (2026-12-11): an IntelliJ keymap now, to test with familiar keys. The keymap part of EM-010, done early by the Phase 3 queue owner; themes and icon packs as bundled packs stay in EM-010.

- **Manifest.** `contributes.keymaps` (id, label, description, bindings: command id to chord, at most 512) in manifest format 4, not format 5 as EM-010 proposed: additive and data only, like `languages.classify`. Validation bounds ids and chords; the schema `sorite-extension.json` describes it. Test: `keymaps_are_bounded_data_in_format_4`.
- **Core.** `Keymap::build_layered`: defaults, then frontend and extension defaults, then the base keymap (replaces listed commands' chords, takes its chords from other commands, empty unbinds), then `[keybindings]`. Setting `keymap` (`publisher.extension/id`, schema updated). `Ide::keymaps`, `selected_keymap`, `active_keymap`, `set_keymap` (marks `Registry{Commands}`). The registry keeps the enabled extensions' keymaps; a disabled keymap extension falls back to the defaults and keeps the selection. No new `Ide` field.
- **Bundled `sorite.keymap-intellij`.** About 60 bindings from the JetBrains default keymap for Windows and Linux, including frontend commands (line operations, folding, tool windows). Tests in `ide-core/tests/commands.rs`: chords replace defaults, the person's keys win, a frontend command registered later picks the base up, persisted and read back, disable and re-enable, and every binding parses, names a known or frontend command and shares no chord.
- **Limitations.** One chord per command; no two-stroke chords or double Shift (Search Everywhere keeps no key in this keymap); on macOS `Ctrl` is Command, so this is not the JetBrains macOS keymap. The native Settings picker belongs to the native frontend thread.

## NF-R17 — Terminal colours and attributes

Native frontend request for NF-016. `ide_terminal::ScreenSnapshot` gains `styles`: per visible row, the runs whose style is not the default (`StyleRun { bytes, cols, style: CellStyle { fg, bg, bold, dim, italic, underline, inverse } }`, `TermColor::{Default, Indexed, Rgb}`). The rows' text is now built in the same locked pass and equals `vt100::Screen::rows` (checked in the test); `bytes` index the row text, `cols` count cells, so wide characters and background fills line up. A styled blank region past the text (an erased line in a colour) has cells and no bytes. At most one run per column. vt100 0.18 does not report the cursor shape (DECSCUSR), so there is no `cursor_shape`. Test: `styled_rows_match_vt100_text_and_carry_colours_and_attributes` (SGR 31/1, 4/7, 256-colour, truecolour, a CJK wide character, an erased line). The WebView session host ignores the field.
- **Extended CI 48789324884** (`41b0c5a`): everything passed except one real-toolchain test, `java_debug_stops_inspects_and_passes_arguments_through_jdt_ls` (passed in 48782407025 and 48786373583): JDT LS did not answer a `workspace/executeCommand` within the 10 s request timeout on a cold workspace, so the debug start failed before the loopback check. Server commands can wait for a project import, so they now have their own timeout, `ResourcePolicy::command_timeout` (60 s, never shorter than the request timeout); other requests keep 10 s, and the scheduled wakeup follows each request's own deadline. Test: `server_commands_wait_longer_than_other_requests` (the fake server's `--delay` now covers commands).
- **Extended CI 48794614805** (`856852a`): green. Rust on Linux, macOS and Windows, the real toolchains (Java, Node, C#, lldb-dap, debugpy), the WebView candidates on three platforms, the .NET jobs, docs, licences, the unsafe boundary check and `CI result` all passed. This covers NF-R13 to NF-R17, the IntelliJ keymap and the fixes above.


## 020 — Predictive debugging across six ecosystems

**Result:** done in the core and the language crates; the native prediction view waits for the Debugger workspace after NF-018, as the unified-UI amendment says. Java, JavaScript/TypeScript and C/C++ now predict alongside Rust, C# and Python, each with its own conservative interpreter, and each is checked against what the real runtime does. Design: [Predictive debugging](../architecture/prediction.md).

**Commits:** `118ef11` (Java), `aab3c9c` and `4fffa2c` (JavaScript and TypeScript), `67bc7a0` (C and C++), then the close-out (this change).

### What was built

- **`sorite.java/predict`** (`ide-lang-java/src/predict.rs`). `byte`, `short`, `int`, `long`, `boolean`, `null`. Java's integer arithmetic is fully defined, so overflow wraps, `MIN / -1` is `MIN`, shift distances are masked, casts and compound assignment narrow, `int` constants narrow when they fit, and `/ 0` or `% 0` proves `ArithmeticException`. A no-argument `String` instance method on a `null` local proves `NullPointerException` (arguments are evaluated before the null check, so only no-argument calls are claimed; a static method called through `null` does not throw, so only known instance methods are listed).
- **`sorite.javascript/predict`** (`ide-lang-javascript/src/predict.rs`, JavaScript, TypeScript and TSX grammars by file extension). A `number` is held only while it is an integer a double represents exactly (new `IntType::Number`, magnitude at most 2^53); a fraction, `-0`, `Infinity`, `NaN` or a result past 2^53 stops the prediction. Bitwise operators and shifts use ToInt32/ToUint32 and are exact. Strict equality, loose equality only between one type or with `null`; any coercion stops it. `&&`, `||`, `??` and logical assignment return an operand. `let`/`const` have block scopes and a temporal dead zone; assigning a name declared `const` anywhere in the function is not predicted. Reading a property of a `null` local proves `TypeError` with V8's message. Generators, class static blocks and `with` are not plain code.
- **`sorite.cpp/predict`** (`ide-lang-cpp/src/predict.rs`, C grammar for `.c`, C++ otherwise). The integer promotions and usual arithmetic conversions decide every operation (`-1 < 1u` is false). Unsigned arithmetic wraps. Signed overflow, division by zero, `MIN / -1`, bad shift counts, shifting negative values, reading an uninitialised local, converting an out-of-range value to a signed type and falling off the end of a non-void function stop with "undefined behaviour" or "implementation-defined". Nothing proves a crash, so C and C++ never predict a failure. `long` and `size_t` take this computer's sizes (shown as an assumption). Macros defined in the file, `static` and `volatile` locals, pointers and references stop it.
- **Shared.** `IntType::Number` in `ide-language-api`. Manifests bind the three providers. The core is unchanged: scheduling, source matching, validity and cancellation (task 017 of Phase 2) apply as they are.
- **Inspection.** java-debug calls `toString()` and js-debug may run getters to show values, so their debug providers keep `locals_without_side_effects: false` and prediction waits for the person to open **Locals**; lldb-dap and GDB list locals at once.

### Tests

| Requirement | Evidence |
|---|---|
| Truth tables per language | `ide-lang-java` 10, `ide-lang-javascript` 8, `ide-lang-cpp` 6 unit tests (overflow, division, shifts, literals, conversions, scopes, `null`, unsupported syntax, debugger value validation) |
| Predictions match the real runtime | `predict_real` (opt-in, real-toolchains CI job): 34 Java functions on a real JVM, 27 JavaScript functions on Node.js (including the `TypeError` message), 22 C++ functions and a C one compiled with `-fsanitize=undefined -fno-sanitize-recover=all`: every predicted value or exception matches |
| Stepped execution follows the prediction | `debug_real lldb_dap_cpp_predictions_match_the_run` (a call is unknown; assignment, branch and return predicted, then the real steps follow; the division by zero is predicted unknown and never run). `javascript_real js_debug_predictions_match_the_run` (the same through js-debug, then the predicted `TypeError` is observed). Existing Rust, Python and C# stepped tests now share the helper with an optional failure |
| No state change, stale, frame and resume invalidation | Unchanged core tests `prediction.rs` (5) and the stepped tests (same stop, suspend generation and values after predicting; hidden on resume and at the end) |
| AI disabled | `prediction_follows_the_stop_and_asks_the_debugger_nothing` now asserts that no AI is configured |

Local runs: `ide-lang-java`, `ide-lang-javascript`, `ide-lang-cpp`, `ide-language-api` tests pass; `predict_real` in all three crates passes here (JDK 21, Node 22, GCC with UBSan); `debug_real` `lldb_dap_cpp_predictions_match_the_run` and `lldb_dap_predictions_match_the_run` pass (lldb-dap 18); `ide-core` `prediction`, `extensions`, `languages` pass; clippy `-D warnings` on the workspace and `cargo fmt` clean. Not run here: js-debug (the downloaded adapter may not run in this environment), so `js_debug_predictions_match_the_run` runs in CI only.

### Limits

- **Java is not compared step by step.** java-debug 0.53.1 is refused (it listens on every interface, 019 amendments), so Java predictions are checked against a real JVM instead. The stepped comparison comes with a java-debug release that has the loopback fix (P4-026).
- Build flags are not read: C and C++ `-fwrapv` and `-ftrapv`, Rust `overflow-checks` and C# `CheckForOverflowUnderflow` leave overflow unknown. C++20's defined shifts of negative values are still treated as unknown.
- JavaScript in browsers (`pwa-chrome`) is not read yet: browser debugging is provisional (P4-026).
- Integers, booleans and `null` only: strings, floats, objects, collections and `char` stay opaque in every language.
- **Extended CI** 48802829871 on `6354081`: Rust on Linux, macOS and Windows green, and the real-toolchain prediction tests passed. Two failures were fixed in `7dfbb92`: `js_debug_predictions_match_the_run` waited for a scope named "Locals" while js-debug calls it "Local: classify" (a test defect; the predictor was right), and the WebView jobs failed because the desktop-web lock files lacked the new grammar crates.
- **Unified UI:** the prediction section of the native Debugger workspace and the inline editor notes come with the Debugger workspace after NF-018 (U8, U14); observed, predicted and AI-hypothesis values stay distinct through tokens. The WebView keeps its existing display and is not extended.

## 021 — Shared compiled artifact inspection and virtual documents

**Result:** done in the core with the archive inspector as the first provider; the native viewer comes with the native workbench after NF-018, as the unified-UI amendment says. Design: [Artifact inspection](../architecture/artifact-inspection.md).

**Commits:** `247a38f` (the `ide-artifacts` crate), `7dfbb92` (formatting), `1d278bc` (the core subsystem), then the close-out (this change).

### What was built

- **`ide-artifacts`.** Contract `sorite.artifact.provider` 1.0 (`sniff`, `inspect`, `document`; access class `Query(Content)`), a registry admitted through `ProviderHeader::admit`, `Limits` and `Budget` (cancel and deadline), result validation (`Inspection::check`, `VirtualDocument::check`), a bounded ZIP reader (entry count read from the end record before parsing, per-entry, ratio and total expansion limits, safe member paths, nesting limit), the archive inspector (JAR/WAR manifest, NuGet nuspec, wheel METADATA, VSIX, plain ZIP; class to bundled source mapping), search and compare.
- **The `artifacts` subsystem** (`ide-core/src/artifacts.rs`, ADR 0054). It reads the file inside its folder without following links, runs at most two jobs on worker threads with cancel tokens and deadlines, catches provider panics, caches inspections by provider and content, marks artifacts stale from metadata, refuses document text from other bytes, resolves source mappings inside the open folders, and closes artifacts when access or folders change. `Invalidation::Artifacts` (vocabulary 1.5). Inspections are reported in the notification service and cancel through it (`Operation::Artifact`).
- **Entry points.** Commands `artifact.inspect` (Explorer context menu), `artifact.compare` (frontend) and `artifact.cancel` (native handler). AI context source `sorite.context.artifact` (`ContextRequest::Artifact`), behind the sharing permission and labelled with the document's provenance.

### Tests

| Requirement | Evidence |
|---|---|
| Malformed binary and archive | `ide-artifacts` `archive.rs`: damaged archives, 2,000 random corruptions without a panic; core `damaged_unknown_oversized_and_outside_files_are_refused` |
| Zip traversal and bombs | `archive.rs` traversal, ratio bomb, entry-count bomb (refused before the directory is read), nesting limit; core: a 1000:1 member is listed and never expanded, `..` and paths outside the folders refused, a link inside the folder not followed |
| Oversized output and cancellation | `archive.rs` cancel and oversized cases; core `a_panicking_or_flooding_provider_fails_alone` (flooded result and an oversized document refused), `slow_inspections_are_cancelled_and_overruns_time_out` (cancel through the notification; a provider that ignores its budget is abandoned at the deadline) |
| Read-only virtual documents, stale invalidation | `a_jar_is_inspected_read_only_with_documents_search_and_navigation` (file bytes and mtime unchanged), `a_changed_artifact_becomes_stale_and_shows_no_text_from_other_bytes`, `the_same_bytes_are_inspected_once` |
| Mapped and unmapped navigation | `mapped_and_unmapped_lines_navigate_through_the_workspace` (source under `src/main/java`, another document, missing source, unmapped line), symbol mapping in the JAR test |
| Provider failure, second registrant | synthetic provider registered as `acme.tools/synthetic` through `Ide::register_artifact_provider`; panics and out-of-bounds results fail alone; duplicate id refused; `registry.rs` contract version and origin refusals |
| AI hook and access | `ai_context_needs_sharing_and_labels_decompiled_text`, `restricting_the_folder_closes_its_artifacts`; access and command fixtures updated |

Local runs: `ide-artifacts` (12), `ide-core` `artifacts` (10), `access`, `capabilities`, `commands`, `subsystems`, `notifications`, `ai`, `prediction`, `ide-ai` and `ide-contracts` tests pass; clippy `-D warnings` on the workspace and `cargo fmt` clean; `selection.py check-tiers` passes; the documentation build passes.

### Limits

- The vertical slice is the archive inspector. Class files, IL and native code are listed, not decoded; 022 adds the .NET IL viewer and decompiler through the same contract. Native machine-code decompilation is excluded.
- A provider that never checks its budget keeps its thread until it returns; only compiled-in inspectors exist, and no executable extension runtime is approved.
- Staleness is noticed from size and modification time once a second; a rewrite with both unchanged is caught when a document is next opened.
- Compiling or evaluating project code is not part of inspection, so no trust prompt exists yet; an inspector that needs to run a tool must come with supervision and consent.
- **Unified UI:** viewers open as read-only tabs in the editor workspace (U8) with the shared read-only indicator, progress in the notification service and commands from the Explorer context menu and Search Everywhere. The native view is built after NF-018; the WebView workbench is not extended.

**Extended CI** [48808864403](https://github.com/rowan-smith/sorite/actions/runs/48808864403) on `54edde8` failed in **Plan**, before any build. The selection test `test_transitive_dependants` did not yet list the new crate `ide-artifacts` among the dependants of `ide-contracts`. The test was updated in the 022 commit, which also adds an `ide-artifacts` dependants case. The extended run on 022 covers 021.

## 022 — .NET IL viewer and C# decompiler

**Result:** done in the core and the .NET module, through the 021 artifact contract. The native viewer comes with the native workbench after NF-018. Design: [Artifact inspection, .NET assemblies](../architecture/artifact-inspection.md#net-assemblies).

### What was built

- **Contract additions** (`sorite.artifact.provider` 1.0, additive): companion files (`ArtifactProvider::companions`, `ArtifactInput.companions`), documents made by an external tool (`DocumentEntry.tool`, `ToolRequest`, `ToolArg`), source anchors (`Inspection.anchors`, bounded like mappings) and `Budget::remaining`.
- **`ide-lang-dotnet::assembly`**: a safe, bounded ECMA-335 reader (PE/CLI headers, metadata streams and tables, portable PDB tables, coded indexes, signatures, method bodies with exception clauses, CIL opcodes), the portable PDB reader (separate or embedded; matched by the CodeView id) and the `AssemblyProvider`. It provides the metadata tree, symbols, IL per type with offsets, resolved tokens, locals and exception regions, IL-to-source mappings, source anchors and a decompiled C# document entry. Registered as `sorite.csharp/assembly` through `ide_languages::provider::bundled_artifact_providers`.
- **Core** (`artifacts.rs`): companions read beside the artifact under the same rules, and counted in its content identity; external tool documents (`WorkspaceExecution` trust, resolution through the toolchain service, a private temporary copy, `ide_process::Supervisor` with bounded output, a 30 s deadline and kill on cancel); recorded source paths matched by their trailing parts; `Ide::artifact_lines_for_source` (source to IL) and `Ide::find_artifact_symbol` (go to a definition in a compiled dependency). A document that was refused no longer stays in the loading state.
- **Toolchains:** tool kind `decompiler`; the .NET probes know `ilspycmd` (`~/.dotnet/tools`, `PATH`).
- **Tool evaluation:** Sorite's own reader instead of `dotscope` (which includes emulation and deobfuscation that an IDE does not need, and is harder to bound). ILSpy's `ilspycmd` (MIT) for C#, optional and installed by the person; not bundled or downloaded. No decompiler is implemented in Sorite, and no assembly is loaded or run.

### Tests

| Requirement | Evidence |
|---|---|
| Representative fixture with methods, exceptions, metadata and PDB | `ide-lang-dotnet/tests/fixtures/assembly`: `Lib.cs` built with the .NET 10 SDK (deterministic, `PathMap`), portable and embedded PDB variants; `assembly.rs` `metadata_tree_symbols_and_references`, the IL test (opcodes, operands, offsets, tokens, signatures, locals, try/catch/finally) |
| Real IL and navigation | `assembly.rs` IL-to-source and source-to-IL tests; core `a_dotnet_assembly_reads_its_pdb_and_navigates_both_ways` (the `.pdb` read as a companion, IL `add` to `Lib.cs:14` in the workspace, back from line 14, nearest-line fallback, a same-named file elsewhere not matched, `find_artifact_symbol` to the IL document) |
| Decompile a dependency | `dotnet_real` `ilspycmd_decompiles_an_inspected_assembly` (opt-in, real-toolchains job installs `ilspycmd` 11.2.0.10050): untrusted folder refused, decompiled `Calculator` with only that type, provenance decompiled, the file unchanged. Passed locally with ilspycmd 11.2.0.10050 on .NET 10.0.15 |
| No execution | the reader never loads the assembly; the tool runs only on a copy in a trusted folder; `a_tool_document_needs_trust_and_the_tool` |
| Malformed assembly and cancellation | `assembly.rs` 1,500 random byte changes and truncations of the DLL and PDB without a panic, cancellation through the budget; the 021 core cancel and deadline tests apply unchanged |
| Missing symbols and tool | missing PDB (IL unmapped with the reason), PDB of another build refused (`assembly.rs` and core `a_dotnet_assembly_without_or_with_a_foreign_pdb_still_shows_il`); a missing tool shows its install hint and the resolver's reason (`a_tool_document_needs_trust_and_the_tool`, and the real test fails with that message when `ilspycmd` is absent) |

Local runs: `ide-lang-dotnet` (`assembly` 7, unit tests), `ide-artifacts`, `ide-toolchains`, `ide-languages`, and `ide-core` `artifacts` (13), `capabilities`, `commands`, `subsystems`, `access`, `tool_discovery`, `toolchains`, `managed_toolchains`, `project_requirements` and `session` all pass. Clippy `-D warnings` on the workspace and `cargo fmt` are clean, `selection.py check-tiers` and the `tools/ci` tests pass, and the documentation build passes.

### Limits

- Only portable PDBs are read. Windows PDBs are not used, with a warning. Assemblies with uncompressed metadata (`#-`, edit and continue) are refused.
- Decompiled C# has no line mappings (ilspycmd does not report them), needs a trusted folder, and needs `ilspycmd` installed.
- A rewritten `.pdb` alone does not mark the artifact stale; inspecting it again reads it.
- Search in decompiled and IL documents is the shared `artifact_document_search`.
- **Unified UI:** IL and C# open as read-only tabs in the editor workspace (U8) with the shared read-only indicator and the provenance label. The entry points are the registered `artifact.inspect` command (Explorer context menu, Search Everywhere) and go-to-definition. Decompiling reports progress in the notification service and can be cancelled. The native view is built after NF-018; the WebView workbench is not extended.

**Extended CI** [48813612808](https://github.com/rowan-smith/sorite/actions/runs/48813612808) on `1121b51`: Plan, the unsafe boundary check, licences and the documentation build passed (021's Plan failure is fixed). Two defects failed jobs, both fixed in the 023 commit. Rust on Linux and Windows failed `writers_are_enumerated_and_agents_only_propose`, because `artifacts.rs` now writes the tool's private temporary copy. It was reviewed and listed in `writers.txt` (the workspace file is never written). The .NET SDK 10 and 11 jobs failed `ilspycmd_decompiles_an_inspected_assembly`, because they run `dotnet_real` but only the real-toolchains job installed `ilspycmd`. Every job that runs `dotnet_real` now installs it (ilspycmd is a self-contained executable, so it needs no matching runtime). The remaining jobs are recorded with the 023 run.

## 023 — Java bytecode viewer and Java decompiler

**Result:** done in the core and the Java module, through the 021 artifact contract and the 022 external-tool path. The native viewer comes with the native workbench after NF-018. Design: [Artifact inspection, Java classes and JARs](../architecture/artifact-inspection.md#java-classes-and-jars).

### What was built

- **`ide-lang-java::bytecode`**: a bounded class file reader (constant pool with long/double slots and modified UTF-8, header, fields, methods, `Code`, `LineNumberTable`, `LocalVariableTable`, `SourceFile`, `Signature`, `Exceptions`, `ConstantValue`), every JVM opcode with operand decoding (switches, `wide`, branch targets checked against the method), descriptors as Java types, and the `ClassProvider` (`sorite.java/bytecode`) for `.class`, `.jar` and `.war`. For JARs it builds on the archive inspector, so members, the manifest and bundled sources stay.
- **Navigation:** bytecode lines map to the source recorded at build time (package and `SourceFile`), or to the source member the JAR carries. Source anchors map back. `find_artifact_symbol` (022) finds classes and methods for go-to-definition.
- **Decompiled Java** through Vineflower 1.12.0 (Apache-2.0), found as a `vineflower` command by the toolchain service (tool kind `decompiler`, Java probes), run with `--only=<class>` on the host's private copy, in trusted folders only. The bytecode view never needs it.
- **Core:** the bundled language modules' inspectors are asked before the generic archive inspector, so JARs reach the Java one. Tool processes also inherit `JAVA_` variables.
- **Tool evaluation:** Vineflower for currency with Java versions and its licence. CFR (MIT) has had no release since 2021, Procyon (Apache-2.0) is rarely updated, and JD-Core is GPL. Sorite has its own class reader, since no Rust crate offers a bounded one and the format is small.

### Tests

| Requirement | Evidence |
|---|---|
| Real compiled JAR with multiple classes, exceptions and debug data | `ide-lang-java/tests/fixtures/bytecode`: `Cart.java` (try/catch/finally, switch, nested interface and class, `long` constant) and `Main.java` (lambda) built with JDK 25 `javac -g --release 17`; `bytecode.rs` `a_jar_lists_classes_members_and_documents`, `bytecode_shows_pool_constants_offsets_locals_and_exception_tables` |
| Instructions correct | `bytecode_real` `instructions_match_javap`: every instruction `javap -c -p` lists for the four classes appears at the same offset (passed locally with JDK 25.0.5; CI real-toolchains job) |
| Inspect, decompile and navigate a dependency | core `a_jar_navigates_bytecode_to_source_and_back` (`idiv` to `Cart.java:20` under `src/main/java`, back from line 20, `Cart.safeDivide` to its method header, decompiled Java refused while untrusted); `bytecode.rs` `lines_map_to_the_recorded_source_or_the_bundled_one`; `java_real` `vineflower_decompiles_a_class_of_an_inspected_jar` (CI only: running the downloaded Vineflower here was refused by the session's safety classifier, as js-debug was) |
| Missing source mapping | `Cart-nodebug.class` (`-g:none`): unmapped with the reason, no anchors (`bytecode.rs`, core `a_class_without_debug_data_is_unmapped_with_the_reason`); without the tool, the install hint and the resolver's reason (checked locally: the real test fails with that message when `vineflower` is absent) |
| Malformed class and oversized JAR | `damaged_classes_never_panic_and_cancellation_stops_work` (1,500 corruptions and truncations), `an_oversized_jar_is_refused_before_reading`; header-only classes in a JAR stay listed with a warning (core JAR test) |
| Cancellation | the same test: a cancelled budget and an expired deadline stop inspection; the core cancel, deadline and kill-on-cancel paths of 021 and 022 apply |

Local runs: `ide-lang-java` (all non-ignored tests, `bytecode` 7, `bytecode_real` 1), `ide-languages`, `ide-toolchains`, and `ide-core` `artifacts` (15), `proposals`, `tool_discovery`, `toolchains`, `capabilities` and `subsystems` all pass. Clippy `-D warnings` and `cargo fmt` are clean, the `tools/ci` tests and `check-tiers` pass, and the documentation build passes.

### Limits

- Decompiled Java has no line mappings, and needs a trusted folder and a `vineflower` command. `--only` matches by prefix, so a sibling class whose name starts the same is printed too.
- Generic signatures are shown for the class, not applied to member types. Classes of nested archives stay listed, not decoded. `.ear` and `.aar` are left to the archive inspector.
- **Unified UI:** bytecode and Java open as read-only tabs in the editor workspace (U8) with the shared read-only indicator and the provenance label. The entry points are the registered `artifact.inspect` command (Explorer context menu, Search Everywhere) and go-to-definition. Decompiling reports progress through the notification service and can be cancelled. The native view is built after NF-018; the WebView workbench is not extended.

**Extended CI 48816131246 (on 2b8887d):** Plan, Rust on Linux and Windows, both .NET SDK jobs (with `ilspycmd`), licences, the unsafe boundary check and the WebView on Linux and Windows passed. The real-toolchains job could not test Java or Node.js: the new adapter cache key missed, Maven Central answered the java-debug download with HTTP 429, and the failed step skipped the js-debug and Vineflower installs after it. Maven also answered the Java slices' own builds with 429. Fixed in 025: the adapter cache restores earlier keys and is saved on its own, and each adapter installs even when another download fails. The documentation job hit its 15-minute limit (the build takes 15 s locally; it passed on the next run), and the macOS WebView job never got a runner. The run ended cancelled before its last steps.

## 024 — Rust and C/C++ assembly, disassembly and IR

**Result:** done in the core and a new crate, `ide-artifacts-native`, through the 021 artifact contract. The native viewer comes with the native workbench after NF-018. Design: [Artifact inspection, native binaries](../architecture/artifact-inspection.md#native-binaries) and [compiler listings](../architecture/artifact-inspection.md#compiler-listings).

### What was built

- **`ide-artifacts-native`**: the built-in native inspector (`sorite.artifacts/native`) for ELF, PE/COFF and Mach-O executables, libraries and objects, and static libraries. It lists metadata, sections and functions (demangled Rust and C++ names; whole sections when stripped), and builds one assembly document per function: x86 and x86-64 (`iced-x86`, Intel syntax) and AArch64 (`yaxpeax-arm`), other architectures as `.byte` lines. DWARF line tables map instructions to source lines in linked images, with source anchors back.
- **Contract additions** (`sorite.artifact.provider` 1.0, additive): `Inspection.ranges` (address ranges and the document that shows them) and `VirtualDocument.addresses` (line and address pairs), both checked against the limits.
- **Debugger integration point:** `Ide::artifact_address(id, address)` gives the document and line of an instruction address, so a debugger's current instruction can be shown in the artifact view.
- **Compiler listings:** `Ide::generate_listing` compiles a Rust, C or C++ file with `rustc`, `clang` or `gcc` to assembly, LLVM IR or MIR, debug or release, as an explicit request that needs `WorkspaceExecution` trust. The compiler writes only to its standard output, from a private working folder, under the subsystem's deadline (60 s), output limit and cancel token. `Ide::compare_listings` compares two listings by function. `Ide::listing_kinds` says what a file can produce, and refreshing a listing compiles it again. New command `artifact.showListing` (editor context menu, trusted).
- **.NET sniff fix:** the .NET inspector now needs a CLI header, so native PE files reach the native inspector.
- **Dependencies** (all MIT or Apache-2.0 except `yaxpeax-*`, 0BSD; default features off): `object`, `gimli`, `addr2line`, `iced-x86`, `yaxpeax-arch`, `yaxpeax-arm`, `rustc-demangle`, `cpp_demangle`. Recorded in [dependencies](../development/dependencies.md).

### Tests

| Requirement | Evidence |
|---|---|
| Real Rust/C/C++ debug and release artifacts | `ide-artifacts-native/tests/fixtures`: `shapes.cpp` built by clang 18 as freestanding static executables (x86-64 debug and release, AArch64 debug, stripped release, RISC-V object), and `lib.rs` built by rustc as COFF and Mach-O objects; `native.rs` (8 tests) |
| Source mappings and symbols | `native.rs` x86-64 debug test (`imul` of `area` maps to `shapes.cpp:11`, anchors back); core `a_native_executable_navigates_assembly_source_and_debugger_addresses` (through the workspace, symbol search, `artifact_address`) |
| Instructions correct | `native_real` `x86_64_instructions_match_llvm_objdump`, `aarch64_instructions_match_llvm_objdump`: every instruction inside the functions shown has the same address and mnemonic as `llvm-objdump` (passed locally with LLVM 18; CI real-toolchains job) |
| Assembly and IR listings, comparisons | core `a_rust_listing_compiles_with_trust_and_maps_to_its_source` (refused untrusted; assembly maps line 9 both ways; debug against release differ; MIR; stale after an edit, compiled again on refresh; nothing written beside the source); `a_failing_compile_shows_the_compiler_error`; `native_real` `compiler_listings_name_functions_and_map_lines` (clang and GCC assembly, clang LLVM IR, `-O0` against `-O2`); listing parser unit tests |
| Stripped, malformed, unsupported architecture | `native.rs`: stripped release lists sections with the note; RISC-V shows `.byte` lines with the reason; damaged and truncated inputs never panic |
| Cancel and no execution | `native.rs` cancelled and expired budgets stop inspection; listings use the 021 cancel and deadline paths and the supervised process of 022; inspected files are never run, and listings run only the resolved compiler |

Local runs: `ide-artifacts-native` (unit 7, `native` 8, `native_real` 3 with `--ignored`), `ide-artifacts`, `ide-lang-dotnet` `assembly`, and `ide-core` `artifacts` (18), `commands`, `access`, `capabilities` and `subsystems` pass. Clippy `-D warnings` and `cargo fmt` are clean, the `tools/ci` tests and `check-tiers` pass, and the documentation build passes.

### Limits

- Native: DWARF only (MSVC PDB lines are not read); compressed debug sections are refused with a warning; relocatable objects have no line mappings; only x86, x86-64 and AArch64 are disassembled; machine code is never decompiled. The load bias for `artifact_address` comes from the debugger, and the native Debugger workspace does not show the artifact view yet.
- Listings: a Rust file is compiled alone, not with its Cargo package and dependencies. When several compilers fit equally, the person must select one. Only Rust, C and C++.
- **Unified UI:** assembly and listings open as read-only tabs in the editor workspace (U8) with the shared read-only indicator and the provenance label. The entry points are the registered `artifact.inspect` and `artifact.showListing` commands. Compiling reports progress through the notification service and can be cancelled. The native view is built after NF-018; the WebView workbench is not extended.

## 025 — Python bytecode and generated JavaScript viewers

**Result:** done in the core, the Python and JavaScript modules and the artifact contract. The native viewers come with the native workbench after NF-018. Design: [Artifact inspection, Python bytecode](../architecture/artifact-inspection.md#python-bytecode) and [generated JavaScript](../architecture/artifact-inspection.md#generated-javascript-and-source-maps).

### What was built

- **Listing providers** (`ide_artifacts::ListingProvider`, additive to contract 1.0; proposed [ADR 0075](../adr/0075-listing-providers.md)): a provider names the listings a file can have, plans the tool run and reads its output; the host resolves the tool, checks `WorkspaceExecution` trust, reads up to 4 named context files, runs it supervised and keeps the result as an artifact. The 024 Rust/C/C++ logic moved out of the core into `ide-artifacts-native` (`sorite.artifacts/compiler`), so the core has no language knowledge. Language modules contribute providers through `ide_languages::provider::bundled_listing_providers`.
- **Python bytecode** (`sorite.python/bytecode`): the selected interpreter runs a fixed script with `-I -S -B` that compiles the source (`compile()` only) or reads a same-version `.pyc` (`marshal` only) and lists every code object with `dis`: metadata, offsets, operations, resolved arguments, jump targets and source lines. Other `.pyc` versions and Python older than 3.8 are refused with the reason.
- **Generated JavaScript** (`sorite.javascript/generated`): generated text mapped to the original lines, embedded sources mapped back to generated lines, source anchors, map metadata, and warnings for malformed or unsupported maps. The host now resolves a recorded relative path from the artifact's folder first (a map's `../src/cart.ts`).
- **024 follow-up:** assembly from MSVC targets maps lines through CodeView `.cv_file`/`.cv_loc` directives (extended CI 48821409317 on Windows found the Rust listing test unmapped).
- **CI:** the real-toolchains job runs `bytecode_real` (Python) and `generated_real` (tsc 5.9.3). The debug adapter cache is restored and saved separately and each adapter installs on its own (see 023).
- **Flaky test:** `declared_lsp` `a_replaced_program_is_not_restarted_after_a_crash` (reported from the native frontend's CI run) gets a 3 s restart backoff and 30 s waits (043283d).

### Tests

| Requirement | Evidence |
|---|---|
| Real Python fixture with an import sentinel never executed | core `python_bytecode_is_listed_without_importing_or_running_the_module` (refused untrusted; Python 3.13 here; symbols, version, line 9 both ways; no `SENTINEL`, no `__pycache__`); `bytecode_real` `source_and_pyc_list_the_same_code_and_nothing_runs` (source and `.pyc` give the same listing) |
| Code metadata and navigation | `ide-lang-python` unit tests (records to code objects, jump targets, mappings, isolated plan); the core test above |
| Unsupported Python version | core `a_pyc_of_another_python_version_is_refused_with_the_reason` (a Python 2.7 `.pyc`); the script refuses Python older than 3.8 |
| Real TypeScript transpile and source map with navigation | fixtures from TypeScript 7.0.2 (`out/` external map, `out-inline/` inline map with sources); `generated.rs` (line 20 of `cart.ts` both ways, embedded source to generated and back); core `generated_javascript_navigates_to_its_typescript_and_back` (through the workspace from `../src/cart.ts`); `generated_real` `every_mapped_typescript_line_round_trips` (tsc run by the test; passed locally with TypeScript 7.0.2) |
| Malformed and oversized maps | `generated.rs` `malformed_oversized_and_missing_maps_are_reported_not_fatal` (truncated JSON, bad VLQ, version 2, indexed map, remote URL, more segments than the limit) |
| Cancellation | `generated.rs` `only_text_javascript_is_taken_and_cancellation_stops_it`; listings use the subsystem's cancel, deadline and kill paths (024) |

Local runs: `ide-lang-python`, `ide-lang-javascript`, `ide-languages`, `ide-artifacts`, `ide-artifacts-native` (with `native_real`), `ide-contracts`, `ide-language-api`, and `ide-core` lib, `artifacts` (21), `subsystems`, `commands`, `access`, `capabilities`, `tool_discovery` and `toolchains` pass; `bytecode_real` and `generated_real` pass with `--ignored`. Clippy `-D warnings` and `cargo fmt` are clean, the `tools/ci` tests and `check-tiers` pass, and the documentation build passes.

### Limits

- Python: a `.pyc` needs an interpreter of its own version; `marshal` is not hardened against crafted input, so a damaged `.pyc` can crash the (supervised) interpreter. Code objects are never executed.
- JavaScript: only inline maps and `<name>.map` beside the file are read; indexed maps are not supported; generated lines without a segment are not mapped (nothing is inferred). TypeScript is not transpiled on demand: the inspector reads a build's output.
- No engine-internal bytecode (V8 Ignition), as the package allows.
- Tools run as services get a `PATH` holding only their own folder (`ide_toolchains::requirements::service_environment`), plus the variables their probes keep. A wrapper script, such as a `vineflower` script that runs Java, must find its runtime through a kept variable (`JAVA_HOME`), not `PATH`.
### Extended CI

- **48821409317 (on 024, ba78b5b):** Windows found the Rust listing test unmapped (MSVC assembly uses CodeView directives); fixed in 025. Cancelled for the 025 run.
- **48824505819 (on 025, 7b175e2):** Linux, .NET, documentation, licences and the unsafe check passed. In the real-toolchains job, `native_real`, `bytecode_real` (Python), `generated_real` (tsc 5.9.3), the Java slices (Maven answered this time) and the .NET decompiler passed. Three failures, each fixed:
  - Windows: `generated.rs` compared the TypeScript fixture after a CRLF checkout with the LF source the map embeds. The fixtures are now kept byte-exact (`.gitattributes`, 0a1a73e).
  - Vineflower: the CI wrapper ran `java` from `PATH`, which tools do not get (see Limits). It now uses `JAVA_HOME` (6a3c9eb).
  - The WebView memory cycle check on Linux reported 140 MiB of web process growth (limit 80; 0.9 MiB on the 023 run). No web code had changed, and the next run passed on the same code, so this is recorded as runner variance, not dismissed: watch it on later runs.
- **48832252239 (on 6a3c9eb):** everything passed except two jobs. The real-toolchains job, including Vineflower, passed, as did the WebView on all three systems and Rust on macOS. The documentation job stopped at its 15-minute limit on a slow `ubuntu-slim` runner (the site's server bundle took 3 minutes, against 7 seconds locally); the limit is now 30 minutes. Windows failed `background::tests::the_persons_scans_run_before_queued_background_scans`: a worker woken with both queues filled let `select!` choose at random, so a background scan could run before the person's. The worker now looks at the queues again in priority order after waking. This was a real ordering defect (invariant I-10), not only a test race.
- **48837840783 (on 66ad62a):** every job that ran passed, including the documentation job, Windows (with the ordering fix) and the real-toolchains job. The macOS WebView job never got a runner: it showed no steps and was cancelled after 15 minutes in the queue, as in 023, so it says nothing about the code. The macOS WebView passed on 6a3c9eb (48832252239).

- **Unified UI:** listings and generated files open as read-only tabs in the editor workspace (U8) with the shared read-only indicator and the provenance label. The entry points are the registered `artifact.inspect` and `artifact.showListing` commands, contributed through the language modules' providers. Making a listing reports progress through the notification service and can be cancelled. The native views are built after NF-018; the WebView workbench is not extended.

### Owner decisions 2026-12-12 (025 checkpoint, ADR 0075)

The owner approved the Phase 3 025 checkpoint and the progression, and accepted [ADR 0075](../adr/0075-listing-providers.md) with clarifications. The full text is in the ADR's "Owner decision".

- **Verification exception:** the macOS WebView job of extended run 48837840783 never got a runner and was cancelled. It is a recorded verification exception for this intermediate checkpoint. It is **not** marked as passed, and the required CI checks are unchanged. It is re-run when a runner is available, and the result is recorded here.
- **Limitations stay as documented,** including the Java debugger security restriction (java-debug 0.53.1 binds all interfaces, so Java debugging is refused), the unsupported artifact formats and the deferred native artifact views.
- **Native integration:** the advanced debugger (019), predictive debugging (020) and the artifact viewers (021 to 025) are integrated natively after NF-018, by the native frontend queue.
- **Next:** extension management Stage A (EM-001 to EM-006, with EM-004A and EM-005A to EM-005C) in the approved order, by this queue's owner, with evidence in the [extension management ledger](./extension-management-validation.md). Stop at EM-006 for owner review before Phase 3 026.

## 026 — Shared test discovery and explorer

**Result:** done in the core and the six language modules. The native Tests view, gutter icons and Run-tool results come with the native workbench, as the unified-UI amendment says. Design: [Test explorer](../architecture/testing.md); proposed [ADR 0079](../adr/0079-test-providers.md).

**Commits:** `cc85329` (contract, subsystem, Cargo), `ac51f5f` (.NET), `ffea2f9` (Python), `996bc33` (Java), `487c135` (JavaScript), `2c6909c` (C and C++), `82dfc9a` (commands, view, fast tests), then the close-out (this change).

### What was built

- **Contract** (`ide-language-api` 3.3, module `testing`): the tests role and its four methods (`test_files`, `discover_tests`, `resolve_tests`, `debug_tests`), test items, references, selections and requests, three debug forms, bounds, and a shared `code_only` lexer that blanks comments and strings for static discovery. `TestOutcome::Errored`, and durations and details on `TestResult`. `ParsedItem::Discovered` carries listed tests.
- **Subsystem** (`ide-core/src/test_explorer.rs`): trees per project, a static-discovery worker, rescans of edited files from the editor's text, results with history, stale marking, runs as tasks, debug through the debugger (after a build where needed), gutter marks, filters, and `Invalidation::Tests` (vocabulary 1.8). Several results for one id merge to the worst; skipped results for unselected tests are ignored; covered tests without a result become unknown.
- **Providers:** Cargo (libtest, ids `<crate>::<path>`), .NET (VSTest and Microsoft.Testing.Platform; xUnit, xunit.v3, NUnit, MSTest; ids `<csproj>::<full name>`), pytest and unittest, Maven Surefire and Gradle (JUnit 4 and Jupiter; ids `<module>::<class>.<method>`), Jest and Vitest (one Jest-format JSON report for both), CTest with GoogleTest, Catch2 and `add_test`. Each reuses its module's task parser and report readers.
- **Commands** `test.runAll`, `test.rerunFailed`, `test.discover`, `test.cancel`, `test.runAtCursor`, `test.debugAtCursor` (native handlers; the running ones need a trusted folder). The Tests view is registered as `tests` in the primary side bar, offered when a frontend reports the `tests` capability.
- **CI:** the real-toolchains job runs `tests_real` (Catch2 added to its packages; the Gradle part asks for JDK 17).

### Tests

| Requirement | Evidence |
|---|---|
| Real tests per ecosystem: pass, fail, skip | `tests_real` slices `rust_tests_through_cargo`, `dotnet_tests_through_vstest_and_the_testing_platform`, `python_tests_through_pytest_and_unittest`, `java_tests_through_maven_surefire` (and Gradle), `javascript_tests_through_jest_and_vitest`, `cpp_tests_through_ctest`. Each runs everything and checks each test's own outcome and a failure's message and line |
| Discover, run single | each slice: static discovery untrusted, listing (or its refusal with nothing lost), one test run with the others unchanged, a suite run |
| Debug representative | Rust through lldb-dap after the build; Python through debugpy; .NET Testing Platform through netcoredbg and Jest through js-debug where installed (the real-toolchains job installs both); refusals for VSTest, Java and C/C++ checked |
| Cancel and failed rerun | each slice cancels a slow test (run cancelled, test unknown) and reruns failures; `test_explorer` `a_cancelled_run_leaves_its_tests_unknown` |
| Stale source | each slice edits a test file and checks stale marking; `editing_marks_results_stale_and_rescans_the_file` (rescan from the editor's text) |
| Nested root | nested crate (Rust), modules (Java, Gradle `app`), nested folder test (`test_explorer`) |
| Trust refusal | each slice and `static_discovery_marks_and_filters_need_no_trust_and_runs_do` (runs, listings and commands refused untrusted) |
| Bounded history | `results_take_the_worst_ignore_filtered_skips_and_never_guess` (10 entries kept after 12 runs; runs at most 32) |
| Second registrant | `tests/test_explorer.rs` uses two synthetic providers (`test.spec/p`, `test.spek/p`); `the_commands_run_all_projects_and_the_test_at_the_cursor` |

Local runs: `tests_real` with `--ignored`, all six slices together, passed (66 s) with Rust 1.97.0, .NET SDK 10.0.115, Python 3.13.18 with pytest 9.1.1 and debugpy 1.8.22, Maven 3.9.11 and Gradle 8.14.3 on JDK 21, Node.js 22 with Jest 30.2.0 and Vitest 3.2.4, CMake 3.28.3 with GoogleTest 1.14.0 and Catch2 3.4.0. `test_explorer` (6), the language modules' unit tests, `ide-core` lib, `commands`, `access`, `presentation`, `capabilities` and `subsystems` pass. Clippy `-D warnings` and `cargo fmt` are clean, the session host checks, the `tools/ci` tests and `check-tiers` pass, and the documentation build passes. Not run here: .NET test debugging (netcoredbg is not installed) and JavaScript test debugging (js-debug may not be run here); both run in CI.

### Limits

- Listings are refused where the tool cannot list the ids its results carry: .NET (display names), Java (Maven and Gradle list only by running), JavaScript and unittest (listing would import the modules as a run does). Static discovery covers them.
- Debugging is refused for VSTest projects, Java (the build tool starts the test JVM; the java-debug restriction of 019 also applies) and C/C++ (CTest starts the processes).
- C and C++ runs need the Debug CMake folder configured and built; CTest does not build.
- An NUnit parametrised case selected on its own reports no result, so it ends unknown.
- **Finding (existing behaviour, not changed here):** a project's requirement files, such as `.java-version`, are read only once project toolchains are first asked for (`Ide::project_toolchains`). Before that, tasks and test runs get the newest installed JDK as `JAVA_HOME`. The Gradle slice asks for toolchains first. Reading requirements at project discovery is proposed for a later package.
- **Unified UI:** the Tests view is a registered left tool window, offered only when a project has a tests provider. Results and output go to the bottom dock, with test runs as sessions in the Run tool, and outcomes are reported through the notification service. Run and debug icons go in the editor gutter from `test_marks` (U6, U14), and the commands are in the palette and editor context menu. The native view is built by the native frontend queue on the shared tree component; the WebView workbench is not extended.

### Extended CI {#026-ci}

Run [48913178670](https://github.com/rowan-smith/Sorite/actions/runs/48913178670)
on 0bc5904 (extended tier, no dev builds):

| Job | Result |
| --- | --- |
| Rust (Linux, macOS, Windows) | passed |
| Real toolchains, including all six `tests_real` slices (62.5 s) | passed |
| .NET SDK 10.0 and 11.0 | passed |
| Documentation, licences and advisories, unsafe boundary | passed |
| WebView candidate (Linux, macOS, Windows) | failed |

The WebView failure was ours: the frozen WebView's presentation test
lists every registered view and did not yet know the new `tests` view.
6ff29ef adds it (the WebView only lists the view; it gains no test UI).
macOS also failed
`typing_triggers_completion_signature_help_and_hover_answers` once: the
fake language server was not ready within 20 s. That test does not
touch the test explorer, and it passed on Linux and Windows in the same
run, so it is recorded as a runner timing failure to watch, not as
fixed. The confirming run is the extension modularisation's extended
run, recorded in
[its ledger section](extension-management-validation.md#modularisation).

## 027 — Coverage and opt-in continuous testing

**Result:** done in the core and the six language modules. Coverage marks in the editor gutter, the summary in the Tests tool window and the continuous-testing status item are drawn by the native workbench, as the unified-UI amendment says (U8, U17); the WebView workbench is not extended. Design: [Test explorer: coverage](../architecture/testing.md#coverage); proposed [ADR 0083](../adr/0083-coverage-and-continuous-testing.md).

**Commits:** `baa53ae` (contract 3.4, `ide-coverage`, coverage subsystem, providers), `7faafc2` (continuous testing, commands, status item), `53caa35` (real tests and CI step), then the close-out (this change).

### What was built

- **Contract** (`ide-language-api` 3.4): `TestRequest::Coverage` and `TestRequest::CoverageReport`, `LanguageProvider::coverage` returning `CoverageSetup` (files to write first, report paths, an optional report step, and what coverage needs). Bounded: 4 files of 64 KiB, 16 report paths.
- **Reports** (new crate `ide-coverage`, dependency `roxmltree`, already used by the workspace): LCOV, Cobertura and JaCoCo into one model of lines, branches and functions. No I/O. Bounded size, file, record and function counts; XML internal subsets refused, external DTDs never fetched.
- **Subsystem** (`ide-core/src/coverage.rs`, `Ide` field `coverage`, `Invalidation::Coverage`, vocabulary 1.9): coverage runs through the test explorer's tasks (trust, supervision, cancellation), an optional report step, reports read on a worker, path matching inside the open folders (exact, then a unique suffix, never a guess), per-file summaries, line marks (covered, partial, uncovered), stale marking (edited, unsaved, or changed on disk after the run), comparison, import, and 4 kept results.
- **Providers:** Rust `cargo llvm-cov` (LCOV); .NET coverlet through VSTest (Cobertura; Microsoft.Testing.Platform refused); Python coverage.py run, then `coverage lcov`; Java JaCoCo 0.8.16 through Maven goals or a Gradle init script; Jest and Vitest `lcovonly`; C and C++ gcovr after CTest (Cobertura).
- **Continuous testing** (in the test explorer): setting `[tests] continuous`, off by default; saves and file events, 1.5 s quiet, changed test files' suites or all tests, one run at a time, cancel and restart on a newer change, session pause, trust required, status item `sorite.status.tests` only while on.
- **Commands:** `test.runWithCoverage` (trusted), `test.importCoverage`, `test.compareCoverage`, `test.clearCoverage`, `test.toggleContinuous`, `test.pauseContinuous`, with handlers and access classes.
- **CI:** the real-toolchains job installs cargo-llvm-cov 0.9.4, `llvm-tools`, coverage 7.18.0 and gcovr 8.9, and runs `coverage_real` with `COVERAGE_REAL_REQUIRED`, so a missing tool fails instead of skipping.

### Tests

| Requirement | Evidence |
|---|---|
| Real coverage, six ecosystems, known hit and miss | `coverage_real`: `rust_coverage_through_cargo_llvm_cov`, `dotnet_coverage_through_coverlet`, `python_coverage_through_coverage_py`, `java_coverage_through_jacoco` (Maven) and `java_coverage_through_jacoco_in_gradle`, `javascript_coverage_through_jest`, `cpp_coverage_through_gcovr`. Each checks the called function's line covered, the other's uncovered, totals between 0 and 100 % |
| Stale revisions | each real slice edits the file and checks it is stale; `coverage` `a_coverage_run_reports_tests_and_marks_lines` (edited) and `a_file_changed_outside_the_editor_or_unsaved_is_stale` |
| Malformed and large reports | `ide-coverage` `malformed_and_unrecognised_reports_say_why`, `large_reports_are_bounded`, `entity_definitions_are_refused`; `coverage` `imports_read_standard_reports_and_refuse_bad_ones` |
| Formats, merging, comparison | `lcov_lines_branches_and_functions`, `records_of_one_file_from_several_binaries_merge`, `cobertura_with_an_external_document_type`, `jacoco_lines_branches_and_overloads`; `two_results_compare_line_by_line` |
| Report step, cancel, bounds, refusals | `a_report_step_runs_after_the_tests_and_reads_the_folder`, `a_cancelled_run_reads_nothing`, `only_the_newest_results_are_kept`, `runs_need_trust_and_a_willing_provider`, `no_report_says_what_coverage_needs` |
| No background run without opt-in | `test_explorer` `continuous_testing_is_off_until_turned_on` |
| Debounce, selection, cancel, pause | `continuous_testing_runs_the_changed_test_file_or_everything`, `a_newer_change_cancels_the_continuous_run_and_pausing_stops_it` |
| Trust | `continuous_testing_needs_trust`, `runs_need_trust_and_a_willing_provider` |
| Second registrant | the synthetic providers of `tests_support` (`test.spec/p`, `test.spek/p`) implement coverage |

Local runs: `coverage_real` with `--ignored` and `COVERAGE_REAL_REQUIRED=1`, all seven slices together, passed (27 s) with Rust 1.97.0 and cargo-llvm-cov 0.9.4, .NET SDK 10.0.115 with coverlet.collector 6.0.4, Python 3.13.18 with pytest 9.1.1 and coverage 7.18.0, Maven 3.9.11 and Gradle 8.14.3 on JDK 21 with JaCoCo 0.8.16, Node.js 22 with Jest 30.2.0, and CMake 3.28.3 with g++ 13.3 and gcovr 8.9. `tests_real` (all six slices) passes. `coverage` (9, five runs in a row), `test_explorer` (10, three runs in a row), `ide-coverage` (7), the language modules' tests, `ide-core` lib, `commands`, `access`, `presentation`, `capabilities` and `subsystems` pass. Clippy `-D warnings` and `cargo fmt` are clean, and the `tools/ci` tests pass.

:::note
Locally, `tests_real`'s Rust slice fails when `CARGO_TARGET_DIR` is exported to the shell that runs it, because the fixture's own `cargo test` then shares the workspace's build folder. It passes without it, with or without the changes here. CI does not set the variable.
:::

### Fixes found on the way

- **Static test discovery depth (026).** Discovery listed test sources with the project scan's depth of 4 folders, so tests under real Java packages (`src/test/java/com/acme/...`) or in Gradle modules were found only by runs. It now lists 12 levels, with the same 20,000-entry bound. Regression: the `test_explorer` fixture has a test six levels down.
- **Gradle coverage.** The init script applied JaCoCo to the Gradle object, which Gradle refuses; it now applies through each project.
- **Unsaved files.** A result read in the subsystem's own poll skipped the check for unsaved documents, so a file with unsaved edits could show fresh coverage. Results are now taken only in the coverage tick, which checks them first.

### Limits

- .NET projects on Microsoft.Testing.Platform are refused for coverage with a reason; coverage runs through VSTest and coverlet only.
- C and C++ coverage needs a build configured with `--coverage`; the run says so when gcovr finds no data.
- JaCoCo counts instructions, so its line and branch figures are kept but marked as not exact.
- Rust function names in LCOV are mangled symbols.
- Imported reports show only files that match the open folders.
- Continuous testing is P2 and experimental. Deleted files do not start a run. Pause lasts for the session only.
- **Unified UI:** coverage gutter and line decorations through theme tokens, the summary in the Tests tool window and the status item are for the native workbench; the core gives `coverage_marks`, `coverage_files`, `compare_coverage` and `continuous_tests`.

### Extended CI {#027-ci}

Run [49340801485](https://github.com/rowan-smith/Sorite/actions/runs/49340801485) on `dd734ae`: real toolchains (with `coverage_real`), .NET SDK 10.0 and 11.0, licences and advisories, the unsafe boundary check, the documentation build and the WebView candidate on Linux, macOS and Windows passed. The three Rust jobs failed on one test only, `proposals::writers_are_enumerated_and_agents_only_propose`: the list of modules that write to disk lacked `coverage.rs`, which writes coverage files the providers ask for. Fixed in `9402ff8` (the list names it, with the reason); the next extended run, on the 028 close-out, covers it. Dev builds were skipped because the run failed.

## 028 — Dependency discovery, manifest/lockfile navigation and graphs

**Result:** done in the core and the six language modules, for all eleven ecosystems. The Dependencies tool window (right side, U11) and the Dependencies nodes in the project tool window (U7) are drawn by the native workbench, as the unified-UI amendment says; the WebView workbench is not extended. Design: [Dependency graphs](../architecture/dependencies.md); proposed [ADR 0085](../adr/0085-dependency-graphs.md).

**Commits:** `6136b00` (contract 3.5, subsystem, analysis, navigation, commands, view), `660556b` (Cargo, real-test harness and CI step), `f0467fb` (npm, pnpm, Yarn), `748a692` (uv, Poetry, requirements files), `7c88750` (CI installs uv, Conan and Yarn 1), `2b3503b` (NuGet), `63554bd` (Maven, Gradle), `b6c60c0` (Conan, vcpkg), then the close-out (this change: package details and inspection, docs, ADR).

### What was built

- **Contract** (`ide_language_api::dependencies`, contract 3.5): files and roles, key-path and byte-range locations, packages with origins, edges with requested constraint, kind and location, `missing` requirements with reasons, `indirect` edges, notes, and `Facts` (declared, locked, resolved). A builder keeps the bounds: 64 files of 32 MiB, 50,000 packages, 500,000 edges, 10,000 missing, 64 MiB of tool output.
- **Subsystem** (`ide-core/src/dependencies.rs`, `Ide` field `dependencies`, `Invalidation::Dependencies`, vocabulary 1.10): lazy reads on a worker, re-reads on watcher events, stale on edits, trusted supervised resolution (300 s, cancellable, output file in a host folder), analysis (depth, duplicates, cycles, paths), locations to editor ranges with the core's JSON, TOML, YAML and XML readers, counterpart navigation, and `dependency_versions` as the manifest completion hook.
- **Package details:** `PackageInfo` (description, licence, homepage, repository, documentation, file location) as files and tools state them; `Ide::dependency_package` and `Ide::inspect_dependency` (artifact inspection inside the open folders, folders to the frontend, caches outside refused). Filled by Cargo, npm, pnpm, Python, NuGet, Maven, Conan and vcpkg.
- **Commands:** `dependencies.refresh`, `dependencies.resolve` (trusted), `dependencies.cancel`, `dependencies.goToCounterpart` (editor context), with handlers and access classes. View `dependencies` registered on the right.
- **Providers**, chosen by each language's `dependencies` manifest key:

| Ecosystem | Static | Resolved |
|---|---|---|
| Cargo | `Cargo.toml` workspaces, `Cargo.lock` | `cargo metadata --locked` |
| npm, pnpm, Yarn 1, Yarn Berry | `package.json` workspaces, `pnpm-workspace.yaml`, each lockfile | `npm ls`, `pnpm list`, `yarn list`, `yarn info` |
| uv, Poetry, pip | PEP 621 and 735, `tool.uv`, `tool.poetry`, `requirements*.txt`, `uv.lock`, `poetry.lock` | the selected interpreter's `importlib.metadata` |
| NuGet | `.csproj`, central versions, `packages.lock.json` | `dotnet list package --include-transitive --format json` |
| Maven | poms with modules, parents, properties, `dependencyManagement`, scopes | `dependency:tree` JSON (plugin 3.8.1) |
| Gradle | scripts as text, `libs.versions.toml`, `gradle.lockfile` | `gradle dependencies` in every included project |
| Conan | `conanfile.txt`, `conanfile.py` as text, `conan.lock` | `conan graph info --format=json` |
| vcpkg | `vcpkg.json` (host tools, features, overrides) | `vcpkg depend-info --format=json` |

- **Dependency:** `saphyr-parser` for pnpm's YAML lockfiles (the workspace's YAML reader, already used for supporting files); `toml` in the Java module for the Gradle version catalog (already a workspace dependency).
- **CI:** the real-toolchains job installs uv 0.11.32, Conan 2.32.0 and Yarn 1.22.22, detects a Conan profile, uses the runner's vcpkg, and runs `dependencies_real` with `DEPENDENCIES_REAL_REQUIRED`, so a missing tool fails instead of skipping.

### Tests

| Requirement | Evidence |
|---|---|
| Fixtures for each ecosystem | language-module `dependencies` tests: Rust 5, JavaScript 7, Python 6, .NET 4, Java 5, C and C++ 6. npm, pnpm, Yarn 1, uv, Poetry, NuGet, Gradle and Conan lockfiles were written by the real tools; Yarn Berry's is handwritten |
| Conflicting versions, cycles | `ide-core` `dependencies` `graphs_are_read_only_when_asked_and_say_what_their_facts_are` (two versions of one package, a cycle nothing reaches); unit tests `depth_duplicates_and_cycles`, `paths_go_through_each_direct_dependent` |
| Lockfile navigation, completion hook | `manifests_and_lockfiles_navigate_to_each_other`, `key_paths_find_their_ranges`; `dependency_versions` in the first test |
| Huge and invalid graphs | `a_long_chain_and_a_large_cycle_stay_bounded`, `invalid_and_refused_graphs_fail_with_a_reason`; `a_huge_lockfile_is_bounded` (Rust, JavaScript, Python); each module's invalid-file test |
| No network on open | the first test: nothing read on open, reading needs no trust and starts no process; `file_changes_read_again_and_edits_mark_stale` |
| Actual graph when authorised | `resolving_needs_trust_runs_the_tool_and_goes_stale_without_rerunning`, `a_resolution_can_be_cancelled_and_a_failed_one_says_what_it_needs`, and the real slices below |
| Second registrant | the core tests register two synthetic languages (`test.depa/p`, `test.depb/p`) through the same manifest key |
| Commands | `the_commands_read_every_project`; command and access-class fixtures |
| Source, docs and artifact inspection | `package_details_say_where_the_files_are_and_inspect_them` (archive inspected, folder handed over, cache outside refused, missing files not offered); real slices check the files Cargo, Python, NuGet and Maven state, and that a Maven JAR in `~/.m2` is refused for inspection |

`dependencies_real` (opt-in): `cargo_metadata_resolves_what_the_lockfile_pins`, `npm_ls_lists_what_the_lockfile_pins`, `pnpm_list_lists_what_the_lockfile_pins`, `yarn_list_lists_what_the_lockfile_pins`, `a_uv_environment_holds_what_uv_lock_pins`, `a_poetry_environment_holds_what_poetry_lock_pins`, `dotnet_list_reports_what_the_lockfiles_pin`, `maven_resolves_what_the_poms_declare`, `gradle_resolves_what_its_lockfiles_pin`, `conan_graph_info_resolves_what_conan_lock_pins`, `vcpkg_depend_info_resolves_what_vcpkg_json_declares`. Each reads the static graph, resolves with the tool, compares, and checks that resolving changed no project file.

Local runs: `dependencies_real` with `--ignored`, all slices together, passed (13 s) with Rust 1.97.0, npm 10.9.9, pnpm 10.28.0, Yarn 1.22.22, uv 0.11.32, Poetry 2.4.3, .NET SDK 10.0.115, Maven 3.9.11 and Gradle 8.14.3 on JDK 21, and Conan 2.32.0. The vcpkg slice **was not run locally** (it skipped: vcpkg is not installed here, and running a bootstrapped copy was not permitted in this environment); its output format was checked by hand against vcpkg 2026-11-30, and the slice runs in CI, where `DEPENDENCIES_REAL_REQUIRED` makes a missing vcpkg fail. `ide-core` `dependencies` (8), the language modules' `dependencies` tests, `ide-core` lib, `commands`, `access`, `capabilities` and `languages` pass. Clippy `-D warnings` and `cargo fmt` are clean, and the `tools/ci` tests pass.

### Fixes found on the way

- **Gradle's `dependencies` is a help task.** Named alone it reports the root project only, so resolution names every included project (`:app:dependencies`); the real slice found it.

### Limits

- Gradle scripts and `conanfile.py` are read as text; dependencies they compute appear only after resolving, and conditional requirements are listed as if always required. The graph says so.
- `conan.lock` and `gradle.lockfile` list packages without edges: undeclared packages hang off the project as indirect edges.
- vcpkg has no lockfile, so its static graph holds constraints only. Features not asked for are not resolved.
- `dotnet list package` needs a restore first and never restores. Python resolution reports the selected environment, which can differ from the lockfile until synced.
- A package archive outside the open folders (a JAR in `~/.m2`) is not inspected; ADR 0085 asks the owner whether package caches may be read. Yarn and Gradle state no package details or files; Conan states files only once a binary is in its cache.
- Providers from extensions wait for an approved extension runtime (P4-036).
- **Unified UI:** the tool window, project-tree nodes and editor actions are for the native workbench; the core gives `dependency_projects`, `request_dependencies`, `dependency_graph`, `declared_dependency_graph`, `resolve_dependencies`, `cancel_dependency_resolution`, `clear_resolved_dependencies`, `dependency_paths`, `dependency_locations`, `dependency_at`, `dependency_counterparts`, `go_to_dependency_counterpart`, `dependency_versions`, `dependency_package` and `inspect_dependency`.

### Extended CI {#028-ci}

Run [49358985162](https://github.com/rowan-smith/Sorite/actions/runs/49358985162) on `1d4760d` (extended, with dev builds; the earlier run 49358101632 was cancelled after the path-lookup fix):

- **Passed:** Plan, Rust (Linux), real toolchains (including `dependencies_real` with vcpkg), .NET SDK 10 and 11, WebView candidate on Linux, Windows and macOS, documentation build, licences and advisories, unsafe boundary.
- **Failed:** Rust (Windows): the Conan test `without_a_lock_conanfile_txt_declares_and_a_stale_lock_misses` edited `conanfile.txt` with a pattern that ended in `\n`, which a Windows checkout (CRLF) does not have, so the requirement was never added. The test now edits without the line ending and asserts the edit happened (`5df1c1b`); the reader itself handles CRLF.
- **Not run:** Rust (macOS) was cancelled before any step ran; the dev builds were skipped because the run had failed. Both are re-run with 029's extended CI.

**Found by 029:** since the .NET 10 SDK, `dotnet list package` restores before listing unless given `--no-restore`, so the NuGet resolution ran a restore (MSBuild) despite this page saying listing never restores. It now passes `--no-restore` (`695d3ee`); the provider test and the real slice pass with it. This needs the .NET 10 SDK or newer for resolving.

## 029 — Package management, version browsing and vulnerability information

**Result:** done in the core and the six language modules, for every ecosystem the package names, with the capabilities each tool has; the ones it lacks are refused with the reason. The actions on the Dependencies nodes and in the dependency tool window (U7), and the review of changes in the editor workspace, are drawn by the native workbench, as the unified-UI amendment says; the WebView workbench is not extended. Design: [Package operations](../architecture/package-operations.md); [ADR 0086](../adr/0086-package-operations.md), accepted with amendments on 2026-12-15 ([below](#029-amendments)).

**Commits:** `2791663` (contract 3.6 and core), `695fa18` (Cargo), `bd58723` (npm, pnpm, Yarn; real slices and CI step), `aba2eec` (uv, Poetry, requirements files), `695d3ee` (NuGet; `--no-restore` for listing), `9ba0296` (Maven, Gradle), `6de628e` (Conan, vcpkg), `e5064b0` (commands), `7eae3b2` (notifications), then the close-out (this change: docs, ADR, ledger).

### What was built

- **Contract** (`ide_language_api::packages`, contract 3.6, additive): `PackageRequest` (search, versions, outdated, audit, add, update, remove, restore), `PackagePlan` (commands, whole-file edits, network, hooks, preview, output file, what it needs, notes) with its bounds check, and answers (`FoundPackage`, versions, `OutdatedPackage`, `AuditReport` of `Advisory` with severity, affected and fixed versions, link). Provider methods `plan_package` and `read_package_output`, unsupported by default.
- **Core** (`ide-core/src/package_ops.rs`, state in the dependencies subsystem): plans kept for review; runs need trust, network consent and code consent as the plan says; changes run in a bounded copy (20,000 files, 512 MiB, no build output, installed packages, version control or symbolic links) and come back as an `EditProposal` with fingerprints (new and deleted files as file operations); queries and restores in place; supervised commands (10 minutes, 16 MiB output, secrets out of the environment, programs found through the task service's path); redacted, bounded output; one change per project at a time; trust revocation cancels; `Invalidation::Dependencies`; progress, outcome and cancel through the notification service.
- **Commands:** `packages.outdated`, `packages.audit`, `packages.restore` (plan per project), `packages.cancel`, and frontend `packages.search`, `packages.add`, `packages.update`, `packages.remove`, with handlers and access classes.
- **Providers:** see the table on the design page. Highlights: Cargo with a CVSS 3.1 base-score computation for RustSec severities; npm, pnpm and Yarn 2+ change only `package.json` and the lockfile with scripts off; uv with `--no-sync` and `uv audit`; requirements files edited as text, audited by pip-audit, restored only into the project's own environment; NuGet with `--no-restore`; Maven and Gradle build files edited as text in their own layout and dialect; Conan `conanfile.txt` edits, `conan search` and `conan graph outdated`; vcpkg `add port` and text removals.
- **CI:** the real-toolchains job installs cargo-audit 0.23.0 and pip-audit 2.10.1 and runs `packages_real` with `PACKAGES_REAL_REQUIRED`.

### Tests

| Requirement | Evidence |
|---|---|
| Controlled fixtures, second registrant | `ide-core` `packages` (9) with the synthetic `test.pkgx/p` provider and `ide-fake-proc` scripts: no network or registry |
| Permission denial | `planning_runs_nothing_and_running_needs_trust_and_consent` (untrusted, no network consent) |
| Hook sentinel | `code_runs_only_with_consent_and_a_run_can_be_cancelled` (synthetic); `npm_changes_never_run_scripts_and_a_restore_needs_consent` (a real `postinstall` writes a sentinel: not on add, refused without code consent, written by the consented restore) |
| Preview, manifest change | `a_change_runs_in_a_copy_and_comes_back_for_review`, `a_file_changed_after_the_preview_is_not_overwritten`; every real slice checks the proposal's files and that the project is unchanged |
| Failed mutation | `a_failed_change_leaves_the_project_alone`; real Cargo and npm adds of packages that do not exist |
| Cancel | synthetic slow step, from the API, the command and the notification |
| Audit unavailable vs finding | `queries_answer_and_an_audit_that_cannot_run_is_not_clean`; real: npm (no lockfile) and NuGet (before a restore) are unavailable, Cargo with a broken manifest failed; RustSec, npm, pnpm, Yarn 1, uv, pip-audit and NuGet report real advisories (outcomes as amended [below](#029-amendments)) |
| Notifications, commands | `runs_report_through_notifications_and_cancel_from_them`, `commands_plan_for_each_project_and_cancel_runs`; command and access-class fixtures |
| Per-ecosystem parsing and planning | unit tests in each module's `packages.rs` (Rust 4, JavaScript 6, Python 5, .NET 2, Java 4, C and C++ 3) over handwritten samples in each tool's shape |

`packages_real` (opt-in, public registries): Cargo changes and queries, Cargo audit, npm, pnpm, Yarn 1, uv, Poetry, requirements files with pip-audit, NuGet, Maven, Gradle, Conan, vcpkg. No personal credentials are used.

What the real slices run, so that discovery and edit tests are not read as package-manager coverage:

| Ecosystem | Package manager runs in the real slice | Covered only by discovery, text edits or unit tests |
|---|---|---|
| Maven | `mvn` for the outdated report (Versions plugin) and the restore (`dependency:resolve`) | adding, updating and removing (text edits of the pom, no Maven run); Dependency-Check audits (unit tests) |
| Gradle | **none**: the slice discovers the project and checks a text edit of the build script | every Gradle operation that would run Gradle; Dependency-Check audits (unit tests) |
| Yarn 2+ | **none anywhere**: not installed | all of it (unit tests over Yarn's documented output) |
| vcpkg | CI only (`vcpkg add port`, search, install) | |

Local runs: every `packages_real` slice passed except vcpkg, with cargo-audit 0.23.0, npm 10.9.9, pnpm 10.28.0, Yarn 1.22.22, uv 0.11.32, Poetry 2.4.3, pip-audit 2.10.1, .NET SDK 10.0.115, Maven 3.9.11, Gradle 8.14.3 and Conan 2.32.0. The vcpkg slice **was not run locally** (vcpkg cannot be run here); it runs in CI. Yarn 2+ was **not run anywhere**: its commands and output shapes follow Yarn's documentation and are covered by unit tests only. `ide-core` lib, `packages`, `dependencies`, `commands`, `access`, `capabilities`, `subsystems` and `notifications` pass; the session host builds; clippy and `cargo fmt` are clean.

### Limits

- **Missing capabilities, refused with reasons:** versions for Cargo and vcpkg; outdated for Yarn 2+, Gradle and vcpkg; audits for Poetry and vcpkg (Maven, Gradle and Conan audits came with the amendments); search for Python, Maven and Gradle; restore for Gradle; edits of `conanfile.py`; updates of vcpkg ports.
- **Previews that install or restore:** Yarn 1 installs into the copy with scripts off; `dotnet package update` restores in the copy and asks for code consent (approved by the owner, see below).
- **Text edits** do not update lockfiles (`gradle.lockfile`, `conan.lock`); the plan names the stale file.
- `uv audit` is a preview command in uv 0.11 and gives no severities; pip-audit audits only pinned lines; NuGet reports severity and link but no title or fixed version.
- **Unified UI:** the actions, dialogs and review are for the native workbench; the core gives `plan_package_operation`, `run_package_operation`, `package_plans`, `discard_package_plan`, `package_runs`, `cancel_package_operation` and the commands above.

### Owner amendments (2026-12-15) {#029-amendments}

Rowan approved ADR 0086 with six amendments. The first four are done here; 030 and the checkpoint follow.

**Commits:** `b2fd31a` (configured audits, four outcomes, contract 3.7), `f4f2b6a` (dependency change summaries, the not-a-sandbox wording), then this records change.

1. **Configured audits.** Conan audits with `conan audit scan` when a token is set up in Conan (`--severity-level 100.0` so a critical finding is listed, not raised); Maven with `org.owasp:dependency-check-maven:check` (`aggregate` for multi-module builds) when the root pom declares the plugin, asking for the JSON report on the command line into the host's folder; Gradle with `dependencyCheckAnalyze` (`dependencyCheckAggregate` with included projects) when the root script applies `org.owasp.dependencycheck` and already asks for a JSON report in the default folder. A pom or script that fixes other formats or another report folder is refused, not overridden. Nothing is installed; no build file is edited; no token is read or passed.
2. **Four outcomes.** Contract 3.7 adds `AuditReport::unchecked` (incomplete), `PackagePlan::unavailable` markers (tool output that means "not set up here") and `PackagePlan::project_output` (a report the tool writes in the project; one left by an earlier run is not read as this run's answer). The core adds `PackageRunState::Unavailable`, `AuditStatus` and `PackageRun::audit_status`, and a missing program is unavailable. Notifications say "Incomplete: ..." and "Unavailable: ..." as warnings. The blanket rewrite of every audit error to "unavailable" is gone: a broken manifest is now a failure. Runs keep their redacted commands, so a report's source and the command that produced it stay together.
3. **NuGet restore-based previews and dependency changes.** Every proposed change carries a `ChangeSummary`: the provider's graph of the project's dependency files and of the copy's, with packages added, removed and moved, direct or transitive, versions where a lockfile pins them, and the manifests and lockfiles touched. Its lines join the proposal's evidence.
4. **Not a sandbox.** Every change plan carries `COPY_IS_NOT_A_SANDBOX`, every proposal's explanation says it, and the design page has a warning.
5. **Contract version.** 029 documented contract 3.6 but left the version constant at 3.5; it is now 3.7.

| Requirement | Evidence |
|---|---|
| Four audit outcomes | `queries_answer_and_an_audit_that_cannot_run_is_not_clean` (successful, incomplete, failed, unavailable by a token marker and by a missing program; commands kept) |
| A stale report is not an answer | `an_answer_written_into_the_project_is_read_only_when_this_run_wrote_it` |
| Conan audit | unit test over the scan result as Conan's audit API documents it (finding, not-scanned package as unchecked, `conan_error` as failed); real slice: without a token the audit is **unavailable**, using Conan 2.32.0's own message |
| Dependency-Check | unit tests: declared only in a comment is not configured; multi-module uses `aggregate`; fixed HTML-only formats are refused; Gradle needs the plugin and a JSON format; the report's fields as its JSON template names them, with analysis exceptions as unchecked |
| Prerequisites named | real: npm without a lockfile, NuGet before a restore are **unavailable** with what to do |
| Dependency change summary | `a_change_runs_in_a_copy_and_comes_back_for_review` (direct and transitive, files, evidence lines); real: `cargo add ryu` (direct, locked version), `nuget_updates_without_a_version_restore_in_the_copy_and_show_resolved_changes` (`dotnet package update` with `packages.lock.json`: the plan declares code, the project is unchanged, Newtonsoft.Json 12.0.1 moves to a resolved newer version) |
| Wording | the same test checks the note on change plans and its absence on queries |

Local runs: all 14 `packages_real` slices passed except vcpkg (skipped, not installed here), with the tools listed above. `ide-core` `packages` (10), `commands`, `access`, `notifications`, `dependencies`, the language modules' tests, `ide-languages` provider tests and `ide-extensions` metadata pass; clippy `-D warnings` and `cargo fmt` are clean; the session host builds.

**Not verified with real tools:** a Conan scan with a token (needs a personal token; Sorite has none and asks for none), and any Dependency-Check run (needs the plugin and its NVD data; the first download can exceed the 10-minute command limit). Both parsers follow the tools' documented formats; they are recorded as unit-test coverage only.

### Extended CI {#029-ci}

Run [49369391445](https://github.com/rowan-smith/Sorite/actions/runs/49369391445) on `674d829` (the 029 close-out; it also covers the 028 Windows fix `5df1c1b`), extended tier with dev builds: **all green** after one re-run.

- **First attempt:** every job passed except "WebView candidate (macos-latest)", which was cancelled after about 15 minutes without ever getting a runner (no step ran). That failed the CI result job, so the dev builds were skipped. The owner asked for it to be investigated and re-run: the job's log has no steps, the same queueing failure as the 025 and NF runs recorded earlier, not a test failure.
- **Re-run (attempt 2) of the failed jobs:** the macOS WebView job got a runner and passed (01:11–01:36Z on 2026-12-15); the CI result passed; the dev builds ran.
- **Rust:** Linux, Windows and macOS passed. **Real toolchains** passed, including `dependencies_real` (11 slices) and `packages_real` (13 slices) with `DEPENDENCIES_REAL_REQUIRED` and `PACKAGES_REAL_REQUIRED` set, so a missing tool fails rather than skips.
- **vcpkg, actual results:** the runner's vcpkg (version 2026-10-29-139f2e53438b1529e178f6295bc563f4e0de734f, `VCPKG_ROOT` from `VCPKG_INSTALLATION_ROOT`) ran `vcpkg_depend_info_resolves_what_vcpkg_json_declares` (028) and `vcpkg_adds_ports_with_its_own_command` (029): both passed. These are the only runs of the vcpkg slices; they are not run locally.
- **Yarn 2+** is not installed on the runners either: still unit tests only.
- **Dev builds** (downloadable from the run until 2026-12-29): native and WebView for Linux x86_64, Windows x86_64, macOS x86_64 and macOS arm64 (`sorite-native-experimental-*`, `sorite-web-experimental-*`), plus the WebView third-party notices.

The amendments (`b2fd31a` on) are covered by the extended run at the 030 checkpoint.

## 030 — IDE resource monitor and service controls

**Result:** done in the core. Every process Sorite started is attributed to its owner with CPU, PSS, private memory and threads; work inside the Sorite process is reported from the registries' counters; controls go through the owners; nothing samples while the view is hidden. The Resources tool window is drawn by the native workbench (right side, hidden until opened); the WebView workbench is not extended. Design: [Resource monitor](../architecture/resource-monitor.md); [ADR 0087](../adr/0087-resource-monitor.md) (accepted with amendments; see [Checkpoint amendments](#030-amendments)).

**Commits:** this change (`phase3(030)`).

### What was built

- **Sampling** (`ide-core/src/metrics.rs`): `sample_tree` reads the tree below a process from `/proc` (parent, start time, CPU ticks, threads, RSS, PSS, private memory), at most 512 processes; `thread_cpu_ticks` measures the sampler itself. Other platforms return "unavailable".
- **Subsystem** (`ide-core/src/resource_monitor.rs`): a sampler thread that exists only while sampling; requests carry the owners' process roots, collected on the owner thread from the language services' statuses, the supervisors' live lists (tasks, debug adapters, dependency and package commands, version control, artifact tools, requirement checks, toolchain probes) and the terminals' shells. Attribution to the nearest claimed ancestor, unclaimed children as "Other processes", PSS and private sums, RSS only for one process, CPU from tick differences keyed by pid and start time. In-process rows from capability and command counters per origin, version-control counters, AI token usage, running toolchain jobs and process launch counts. Disk use of the managed toolchains and download cache every 15 samples.
- **Controls:** `Ide::resource_action` with `RestartLanguageService`, `UnloadLanguageService`, `CancelTask`, `StopDebugSession`, `CloseTerminal`, `CancelPackageOperation`; each re-checked with its owner. Package commands now carry their run id as the supervisor operation so their row can be cancelled.
- **Wiring:** `Invalidation::Resources` (vocabulary 1.12); view `resources` in the presentation registry (right, secondary side bar); setting `resources.sample_when_hidden` (schema, catalogue under Performance, off by default); a crashed or failed language service's notification targets the Resources view.

**Unified UI.** The core gives the native Resources tool window its data, actions and refresh signal; the window itself, hidden by default and opened from the View menu or from a service notification, is built in the native workbench by the native frontend thread, on the shared shell, tokens and components, with the registry's view id. Nothing is added to the status bar. (At the checkpoint the fallback app's status-bar memory label still sampled on its own timer; amendment 2 moved it onto the monitor.)

### Tests

| Requirement | Evidence |
|---|---|
| Synthetic owned-tree accounting | unit tests `whole_trees_count_with_their_owner`, `an_owner_with_several_roots_is_one_row` (nested children, unclaimed children, owner with two roots) |
| Shared memory, unknowns | `whole_trees_count_with_their_owner` (rows' PSS add up to the total; no RSS sum), `a_missing_measure_is_unavailable_not_zero` |
| CPU, reused pids | `cpu_is_the_tick_difference_and_a_reused_pid_starts_again` |
| Actual owned trees | `owned_trees_are_attributed_and_controls_reach_only_their_owner` (a real task with a child and grandchild, a real terminal shell, every process in exactly one row) |
| Restart and unload the right service | `language_services_restart_and_unload_through_their_owner` (fake language server: restart gives a new process and ends the old; unload stops it; a second unload is refused) |
| No unrelated kill | the same tests: cancelling the task ends its tree while the terminal's shell and the test process live; stale task and debug-session actions are refused |
| Hidden panel takes no samples | `a_hidden_monitor_takes_no_samples` (no sampler thread while hidden, none started; hiding stops it and no sample follows; sampling while hidden only by the setting) |
| Trouble notification | the language-service test crashes the fake server and finds the notification with the Resources view as its target |
| Disk use | `disk_use_sums_files_is_zero_before_anything_is_stored_and_says_when_unreadable` (a store not created yet is 0, an unreadable one unavailable) |

`ide-core` `resource_monitor` (3), lib (`resource_monitor` 5, `metrics` 2), `presentation` (fixture updated for the new view), `subsystems`, `settings_catalogue`, `contracts`, `packages`, `dependencies`, `tasks` and `notifications` pass; clippy `-D warnings` and `cargo fmt` are clean; the session host builds; `tools/ci` unit tests pass.

### Monitor overhead (advisory) {#030-overhead}

Measured with `monitor_overhead` (ignored test, release build) on a 4-vCPU Xeon @ 2.10 GHz VM, kernel 6.18: a session with 3 terminals and a running task, polled at 60 turns a second, 30 s hidden then 30 s shown; then 50 samples back to back.

| Processes in the tree | CPU used, 30 s hidden | CPU used, 30 s shown | One sample (median / p95 / max) | PSS hidden → shown |
|---|---|---|---|---|
| 6 | 100 ms | 130 ms | 0.66 / 1.08 / 2.69 ms | 20,473 → 20,549 KiB |
| 106 (100 extra `sleep` children) | 90–100 ms | 200–210 ms | 4.3 / 5.4–6.8 / 5.9–9.7 ms | 20,432–20,526 → 20,831–20,890 KiB |

So showing the monitor costs about 0.1 % of one CPU with a small tree and about 0.3–0.4 % with a hundred processes (2 s interval), and 0.1–0.4 MiB. CPU is read in 10 ms ticks, so the small-tree figure is at the edge of resolution. The hidden figures are the polling loop alone: no sampler thread ran (`resource_samplers_started` stayed 0). Two runs at 106 processes, one at 6; no claims beyond these.

### Limits

- **Per-process figures.** At the checkpoint, Linux only; see [Checkpoint amendments](#030-amendments) for Windows (job objects) and macOS (E-06, approved in principle).
- A process that detaches from Sorite's tree (Gradle, MSBuild or Kotlin build daemons) is not seen on Linux and macOS; see [detached daemons](../adr/0087-resource-monitor.md#detached-daemons).
- In-process work (extensions, indexing, AI client, version-control status) has counters, not its own CPU or memory.
- AI: token counts of the last chat answer only; no per-agent usage, cost only with configured prices.
- Version control, dependency reads, artifact tools, requirement checks and toolchain probes have no actions (short and cancelled by their owners).
- An unloaded language service starts again when a document needs it (for example when the workspace's projects are read again).
- Screenshots of the native tool window come from the native frontend thread.

### Extended CI {#030-ci}

The checkpoint run covers everything since 029: the ADR 0086 amendments (`b2fd31a` on), NF-R21, 030, NF-R22 and the fixes below.

- **Run [49446708882](https://github.com/rowan-smith/Sorite/actions/runs/49446708882) on `66011d9`** found two real problems and was then cancelled:
  - Rust on Windows and macOS did not build `resource_monitor`'s tests: helpers used only by the Linux-only tests were dead code there (`-D warnings`).
  - WebView (all three OSes) `the_page_reads_the_core_list`: the core now lists the `resources` view. Looking at it showed that the WebView page would have offered empty Resources, Tests and Dependencies entries, because it offered every built-in view it did not know. The page now offers no Resources view (it is drawn natively only), and offers a built-in view that needs a frontend capability only when it reports that capability.
  - Fixed in `86fa6ab`, which also states in the test file that the tree tests are Linux-only.
- **Run [49452022325](https://github.com/rowan-smith/Sorite/actions/runs/49452022325) on `86fa6ab`**, extended tier with dev builds:
  - **Attempt 1:** every job passed except real toolchains. There, Maven Central answered `429 Too Many Requests` to the runner: the java-debug and Vineflower downloads failed, and with them the Java slices of `java_real`, `tests_real`, `dependencies_real`, `packages_real` and `coverage_real`, while the step with the opt-in language-server tests was skipped. Every non-Java slice passed. No code was involved.
  - **Attempt 2 (re-run of the failed jobs):** real toolchains **passed** (03:54–04:25Z), every step including the skipped one; Maven still throttled some requests, which its retries absorbed. The CI result passed and the dev builds ran.
- **Rust** Linux, Windows and macOS, **WebView** Linux, Windows and macOS, .NET SDK 10 and 11 opt-in tests, licences and advisories, the unsafe boundary check and the documentation build passed.
- **Dev builds** (downloadable from run 49452022325 until 2026-12-29): native and WebView for Linux x86_64, Windows x86_64, macOS x86_64 and macOS arm64. The native Resources window is on the native frontend branch: its dev builds are in run [49449166630](https://github.com/rowan-smith/Sorite/actions/runs/49449166630) on `213a966` (all eight passed).
- Not in this run: `145acb3` (NF-R23, bracketed paste) and `fa31ea7` (NF-R24, CRLF merge resolve) came after it; their push CI covers them.

### Checkpoint amendments {#030-amendments}

The owner approved 030 and ADR 0087 on 2026-12-15 (04:51Z) with five amendments, and E-06 in principle (04:59Z). Status of each:

| Amendment | Done | Evidence |
|---|---|---|
| 1. Windows and macOS per-process figures, honest semantics | Windows through job objects (no new unsafe); macOS and the remaining Windows figures in `ide-sys` as E-06, approved in principle, not used by product builds | `fc4c2aa`, `80f3898`; comparison in [ADR 0087](../adr/0087-resource-monitor.md#cross-platform-figures) |
| 2. One sampler | `Ide::resource_summary` reads the monitor's totals and never samples; the fallback app's status bar dropped its 2 s timer. The native workbench has no status-bar memory label (removed in NF-011); its perf modes take one-shot measurements for benchmarks only | `e3f319f` |
| 3. Detached daemons | Observed on Linux and documented; job membership attributes them on Windows; heuristics, subreapers and control groups rejected | [ADR 0087](../adr/0087-resource-monitor.md#detached-daemons) |
| 4. Validation | Tests below; overhead from CI on each platform (pending the run) | below |
| 5. Continue to 031 | after this | — |

**Memory semantics.** `MemoryMeasure` names each platform's measures (Linux PSS, private, RSS; Windows private commit, working set; macOS footprint, RSS); a sample lists them and frontends draw those columns. Only PSS, private and private commit sum; a row or total missing a measure for any process shows it as unavailable. On Windows a tree whose other processes' memory is not read therefore shows no memory sum rather than its first process's figure.

**Tests added.**

| Requirement | Evidence |
|---|---|
| Windows accounting | `job_trees_are_attributed_with_windows_measures` (Windows CI: a real task's job, CPU per tree, Windows measures only, no PSS anywhere, no partial totals, terminals reported unmeasured, the row goes when the task ends); unit `job_trees_count_cpu_once_and_never_sum_partial_memory` |
| PID reuse | unit `a_reused_root_pid_is_a_new_tree_and_the_bound_holds` (tree serial); `cpu_is_the_tick_difference_and_a_reused_pid_starts_again` (Linux start time); E-06 tests read a reaped child's pid as ended or as a new process |
| Process exit | Windows job test; Linux owned-tree test; E-06 `a_child_is_read_through_its_handle_and_reported_ended` (an ended process reads as ended through its handle) |
| Inaccessible metrics | E-06 tests read launchd and the System process as refused or read, never misreported; `a_missing_measure_is_unavailable_not_zero` |
| Incomplete samples | the Windows tests (members without memory); `samples_from_jobs` bound and nested-job deduplication |
| No double counting | the measures test (RSS, working set and footprint never sum); the Linux test's rows' PSS equal the total |
| Hidden means no sampling | `a_hidden_monitor_takes_no_samples` now also checks `resource_summary` is empty while hidden and present only by the opt-in |
| macOS and Windows E-06 calls | `crates/ide-sys/tests/process_metrics.rs` (own process with only that platform's measures, child listing and its bound, reaped child, refused process, 2,000 open/read cycles without leaked handles, four threads) |

**Overhead.** `sample_cost_is_reported_on_every_platform` prints the cost of 30 back-to-back samples (task tree and terminal open) on every CI platform; E-06's tests print the cost per call. Local Linux VM (4 vCPU Xeon 2.10 GHz, debug build): 4 processes, median 1.16 ms, p95 1.90 ms, max 2.60 ms. CI results, extended run [49474824042](https://github.com/rowan-smith/Sorite/actions/runs/49474824042) on `5bf25f9` (GitHub-hosted virtual runners, debug builds; advisory):

| Platform | E-06 tests | Cost per call (median / p95 / max) | CPU accuracy (800 ms single-thread spin) | Monitor sample (median / p95 / max) |
|---|---|---|---|---|
| macOS 15, Apple silicon (aarch64) | 6 of 6 passed | `read`: 2.7 / 3.4 / 23.4 µs | 799.2 ms read (ratio 0.999); idle 300 ms added 0.0 ms | 0.00 / 0.01 / 0.05 ms: no processes read (E-06 not enabled in product builds) |
| Windows Server, x64 | 7 of 7 passed (handle count steady over 2,000 open and read cycles) | `open` + `read`: 3.6 / 4.1 / 25.6 µs | 750.0 ms read (ratio 0.938); idle 300 ms added 0.0 ms | 0.07 / 0.11 / 0.19 ms: 4 processes through job objects, 2 rows |

The owner checked the same run independently (2026-12-15, 07:07Z) and found the same figures. The CPU figures confirm the Mach timebase conversion on Apple silicon: a wrong unit would read about 40 times too high.

Other results of that run, all fixed in the next commit: the WebView and session-host lockfiles lacked `ide-profiling` (refreshed offline, nothing else changed); the extension manifest schema did not know the `profiling` provider role; and on Windows `targets::a_lost_reply_is_reported_and_not_replayed` timed out because a folder listing started by attaching the target was still in flight when the test armed its one lost reply, so the listing took the fault and the save succeeded. The product behaved correctly (the listing's failure was reported; nothing was replayed); the fixture now waits for three quiet rounds before a test injects a fault.

**After the follow-up review** (`35b0f58`: Windows exit by a zero-timeout wait, macOS `errno` around the child listing). Extended run [49504550793](https://github.com/rowan-smith/Sorite/actions/runs/49504550793), Rust jobs passed on both platforms (Windows 620 tests, macOS 628, none failed; advisory figures):

| Platform | New tests | Cost per call (median / p95 / max) | CPU accuracy (800 ms spin) |
|---|---|---|---|
| macOS 15, Apple silicon | `errno_is_cleared_before_the_call_and_read_straight_after`, `a_process_ended_while_being_sampled_reads_as_ended`, `cpu_time_matches_a_controlled_workload` passed | `read`: 3.2 / 4.5 / 83.1 µs | 786.3 ms (ratio 0.983); idle 300 ms added 0.0 ms |
| Windows Server, x64 | `a_process_that_exited_with_code_259_reads_as_ended`, `a_process_ended_while_being_sampled_reads_as_ended`, `cpu_time_matches_a_controlled_workload` passed | `open` + `read`: 2.8 / 3.2 / 2,375.1 µs | 671.9 ms (ratio 0.840); idle 300 ms added 0.0 ms |

The Windows CPU figure is lower than the previous run's 750 ms. Windows charges CPU time in scheduler ticks (about 15.6 ms) and a shared virtual runner may deschedule the spinning thread, so a lower ratio there is expected; the reading is never above the work done. The one slow Windows call (2.4 ms) is a single outlier of 1,000.

**Pending.** E-06 independent soundness review and the owner's final approval; then the monitor uses it for macOS and for Windows' own CPU and members' memory. Physical hardware (Windows, Apple silicon, Intel Mac) has not been measured; CI runners are virtual machines.

## 031 — Shared profiling, flame graphs and benchmark infrastructure

**Result:** done in the core with one real profiler, Node's V8 sampler, and readers for the common capture and benchmark formats. The Profiler view and flame-graph tabs are drawn by the native workbench; the WebView workbench is not extended. Design: [Profiling](../architecture/profiling.md); [ADR 0088](../adr/0088-profiling.md), accepted by the owner on 2026-12-15.

**Commits:** `af2f258` (ide-profiling), `0a195e3` (contract, adapter, subsystem), this close-out.

### What was built

- **`ide-profiling`**: folded stacks, Chrome `.cpuprofile` (cycle and dangling-child checks, time weights) and speedscope (sampled and evented) into one call tree; hotspots, flame layout, comparison by share; Google Benchmark, pytest-benchmark and Criterion results with metadata, compared only under equal conditions. All bounded.
- **Contract 3.8**: `ProviderRole::Profiling`, `profile(project, request) -> ProfilePlan`; manifest role `profiling`; contract `sorite.language.profiling`. JavaScript plans `node --cpu-prof`.
- **Subsystem** `ProfilingState`: profile run configurations as supervised tasks into private temporary folders, reading off the owner thread, import, export (copy, never replaces), compare, stop, cancel, delete, source navigation only inside open folders, benchmark import and runs; `Invalidation::Profiling` (vocabulary 1.13); notifications for progress and outcome.
- **Commands**: `profiling.profileSelected` (trusted), `profiling.stop`; `importProfile`, `exportProfile`, `compareProfiles`, `importBenchmark`, `compareBenchmarks` are drawn by a frontend (file pickers).
- **View**: `profiler`, bottom dock.

### Tests

| Requirement | Evidence |
|---|---|
| Synthetic known weights, call tree, flame graph | `ide-profiling` `captures` (11 tests); core `a_synthetic_profiler_runs_supervised_and_its_capture_has_the_known_weights` (synthetic provider through a real supervised process) |
| Malformed and huge captures | `malformed_huge_and_truncated_captures_are_refused_with_a_reason` (cycle, truncated JSON, 128 MiB + 1 sparse file refused from its size) |
| Real minimal adapter | `profiling_real` `a_node_script_is_profiled_and_its_hot_function_opens_in_the_workspace` (Node 22 locally; CI real-toolchains step) |
| Cancel and cleanup | `profiling_needs_trust_and_a_cancelled_profile_leaves_nothing`; `profiling_real` stop and cancel test (stopped Node run reports why, folders deleted) |
| Source navigation, invalid symbols | `an_imported_capture_is_read_off_the_owner_thread_and_navigates_only_into_the_workspace` (unknown frames, outside folders, missing files, folded stacks without files) |
| Benchmark metadata | `benchmark_runs_compare_only_under_the_same_conditions` (build type, workload) |
| Second registrant, refused plan | `a_second_profiler_that_writes_outside_its_folder_is_refused_before_running` |
| Bounds | `profiles_are_bounded_and_the_oldest_finished_one_goes` |

Local results (Linux VM): `cargo test -p ide-profiling` 11 passed; `-p ide-core --test profiling` 9 passed; `--test profiling_real -- --ignored` 2 passed; contract, command, presentation and access fixture tests pass; clippy clean on Linux and `x86_64-pc-windows-gnu`.

**CI.** Extended run with development builds [49486411838](https://github.com/rowan-smith/Sorite/actions/runs/49486411838) on `fbb615a`: passed (22 jobs passed, 1 skipped by design), including the real Node profiling step and all eight application builds (native and WebView for Linux x64, Windows x64, macOS x64 and Apple silicon), downloadable from the run. The owner confirmed the result on 2026-12-15. The run before it, 49474824042, failed on stale WebView lockfiles, the manifest schema and a Windows test-fixture race, all fixed in `fbb615a` (see [030 amendments](#030-amendments)).

**Unified UI.** The core gives the native workbench the profiles, benchmark runs, commands, view id and refresh signal. Profiling sessions belong in the bottom dock and flame graphs and comparisons in editor-workspace tabs, built on the shared table, tree and notification components by the native frontend thread. Profile is a run-configuration type, not a fixed toolbar button.

**Limitations.** One real profiler (Node); others refuse with a reason. Node writes no capture when stopped. No attach; memory, allocation, GC and contention profiles are P2. Profiles last for the session only.


## 032 — .NET and JVM profiling

**Result:** done for CPU profiles. Java programs are profiled with Java Flight Recorder and .NET programs with `dotnet-trace`. Each captures, reads into the shared model, and opens its hot methods at their source lines. Memory, allocation, GC, thread and counter profiles are not built (P2); no view claims them. Design: [Profiling](../architecture/profiling.md); contract 3.9 is an addendum to [ADR 0088](../adr/0088-profiling.md#addendum-conversion-and-frame-locations-phase-3-032-and-033-accepted-2026-12-15), proposed.

**Commits:** `57dd6b4` (Flight Recorder reader, every speedscope thread), `b53fcb5` (contract 3.9), `08c0e80` (Java), `1775385` (.NET), this close-out.

### Evaluation

| Option | Chosen | Why |
|---|---|---|
| Java Flight Recorder + `jfr print --json` | yes | Built into every JDK 11+; samples carry line numbers; the JDK converts its own binary format |
| async-profiler | no | A native agent the person must download per platform; not needed for CPU samples |
| `dotnet-trace collect --format speedscope` | yes | Microsoft's cross-platform EventPipe tracer (MIT); writes speedscope, which Sorite already reads |
| `dotnet-counters` | no (P2) | Runtime counters, not CPU stacks |
| Reading `.nettrace` or `.jfr` in Sorite | no | Two large binary formats that the ecosystems' own tools already export |

### What was built

- **Contract 3.9**: `ProfilePlan::convert` (a supervised conversion step with a `{capture}` placeholder, output bounded at 128 MiB) and `LanguageProvider::locate_profile_frames` (sources for frames without a file; the core keeps only absolute paths inside the project; at most 4,096 frames, on the reader thread). `CaptureFormat::JfrJson`.
- **`ide-profiling`**: a reader for `jfr print --json` execution samples (truncated stacks counted as incomplete); speedscope files now read every thread, each under a frame named after it.
- **Java** (`sorite.java/tasks`): a `.java` file, a `.jar` or a built main class runs with `-XX:StartFlightRecording=…,settings=profile`; `jfr print --json --events jdk.ExecutionSample` converts. Frames are located from package and top-level class in the project's source roots. An unbuilt class is refused with "build the project first".
- **.NET** (`sorite.csharp/dotnet`): the target `.dll`, or the project's newest `bin/` output, runs under `dotnet-trace collect --format speedscope -- dotnet <dll>`. Frames are located through the assembly's portable PDB (embedded, or beside the `.dll`) at the method's first line, using the extension's own metadata reader. Overloads of the same arity are not told apart, so they get no file.
- **Core**: the reader thread runs the conversion, reads, and asks the provider to locate frames; cancelling a profile also cancels its conversion. The reader now wakes the owner thread when it finishes; before, the result waited for the next turn.
- **CI**: real-toolchains installs `dotnet-trace` 10.0.750501; the profiling step runs the Node, Java and .NET slices with `PROFILING_REAL_REQUIRED`.

### Tests

| Requirement | Evidence |
|---|---|
| Known hot method, captured and navigated (Java) | `profiling_real` `a_java_program_is_recorded_converted_and_its_hot_method_opens_at_its_line`: `Hot.spin` holds over half the self time and opens in `Hot.java` inside `spin` |
| Known hot method, captured and navigated (.NET) | `profiling_real` `a_dotnet_program_is_traced_and_its_hot_method_opens_through_its_pdb`: `Hot.Busy.Spin` holds over half the time and opens in `Program.cs` at its first line through the PDB |
| Cancel and delete capture | `an_unbuilt_java_class_is_refused_and_a_cancelled_recording_leaves_nothing`, `a_cancelled_dotnet_trace_leaves_nothing`; both hot-method tests delete the profile and check its folder is gone |
| Unavailable runtime or tool | core `a_capture_is_converted_by_its_providers_tool_and_frames_are_located_only_in_the_project` (a failing converter, a missing converter, a missing profiler, each with its reason); an unbuilt class or assembly refused before anything runs (provider unit tests) |
| Located frames stay in the project | the same core test (outside the project, relative and `..` paths dropped); Java unit test (runtime classes, lambdas, nested classes); .NET unit test (unknown modules and path-like module names) |
| Sensitive capture sharing denied | unchanged from 031: captures stay in owner-only folders, export never replaces a file (`an_export_is_a_copy_the_person_asked_for_and_never_replaces_a_file`) |
| Formats | `ide-profiling` `captures` (13 tests, including Flight Recorder samples with lines and truncation, and every speedscope thread) |

Local runs (Linux VM): `profiling_real` 6 of 6 passed twice (Node 22, OpenJDK 25.0.5.1, .NET SDK 10.0.115 with dotnet-trace 10.0.750501); `profiling` 10 of 10; `ide-profiling` 13 of 13; Java and .NET extension unit tests passed; workspace clippy with `-D warnings` clean. CI: [032 to 035](#032-035-ci).

**Unified UI.** No new view. Java and .NET profiles appear in the same Profiler view, flame-graph tabs and source navigation that the native workbench built for 031; the profiler's name and the located frames come from the core.

**Limitations.**

- CPU only. Allocation, GC, thread and counter profiles are P2.
- dotnet-trace attributes time to pseudo-frames (`CPU_TIME`, `UNMANAGED_CODE_TIME`, `BLOCKED_TIME`), shown as written. A hot .NET method's time is its total; `CPU_TIME` heads the self-time list.
- All three profilers write their capture when the program ends by itself; a stopped run usually has no capture and says so.
- `dotnet-trace` is a tool the person installs; without it the profile fails, naming how to install it. Java needs `jfr` (JDK 11+) on the PATH.
- .NET overloads with the same number of parameters are not located. Java frames take the recording's line, so a method whose line is missing opens at the file's top.
- Physical hardware and Windows/macOS runs of the real slices have not been made; CI runs them on Linux.

## 033 — Rust, C/C++, Python and JS/TS profiling

**Result:** done for CPU profiles. Python is profiled with py-spy, TypeScript runs under Node's profiler through type stripping, and Rust, C and C++ are profiled with Linux perf. Each opens its hot function at its source line. Memory, heap and thread profiles were assessed and are not built (P2). Design: [Profiling](../architecture/profiling.md); contract 3.10 extends the proposed [ADR 0088 addendum](../adr/0088-profiling.md#addendum-conversion-and-frame-locations-phase-3-032-and-033-accepted-2026-12-15).

**Commits:** `10e6b84` (Python), `560aa0b` (TypeScript), `831ffef` (perf for Rust and C/C++, contract 3.10), this close-out.

### Evaluation

| Ecosystem | Chosen | Not chosen, and why |
|---|---|---|
| Python | py-spy (MIT): samples from outside, no code change, speedscope with file and line | cProfile: deterministic and slow, and its output has caller pairs, not whole stacks |
| JS/TS | Node `--cpu-prof`, TypeScript through `--experimental-strip-types`, which keeps positions | Compiling with `tsc` or running through `tsx` first: an extra build, or a child process the profiler does not follow |
| Rust, C, C++ | Linux perf with DWARF unwinding; `perf script` prints source lines | samply (macOS and Linux): its saved format needs separate symbolication; Instruments and ETW need platform work or administrator rights; frame-pointer unwinding loses frames in default builds |

### What was built

- **Python** (`sorite.python/tasks`): `py-spy record --format speedscope --rate 250 -- <interpreter> <script>` with the project's interpreter and environment.
- **TypeScript** (`sorite.javascript/tasks`): `.ts`, `.mts` and `.cts` targets run with `--experimental-strip-types`; frames open at the `.ts` line.
- **Contract 3.10**: `CaptureFormat::PerfScript` and the shared, data-only `perf_plan`: `perf record --event cpu-clock --freq 499 --call-graph dwarf,16384 --max-size 256M`, converted by `perf script --fields comm,tid,ip,sym,srcline --full-source-path`. Refused off Linux, and when `kernel.perf_event_paranoid` is above 2, with the reason.
- **`ide-profiling`**: a `perf script` reader (inlined frames, unknown symbols, `??:0` lines); Rust's mangled names are demangled with `rustc-demangle`, already in the tree.
- **Rust** (`sorite.rust/cargo`) and **C/C++** (`sorite.cpp/tasks`): the built binary (a path, a Cargo binary in `target/debug` or `target/release`, or an executable in a usual build folder); an unbuilt one is refused with "build it first".
- **CI**: real-toolchains installs py-spy 0.4.1 and perf for the runner's kernel, and sets `kernel.perf_event_paranoid=2` on the runner (Ubuntu's default 4 forbids unprivileged sampling). Sorite itself never changes that setting.

### Tests

| Requirement | Evidence |
|---|---|
| Four real hot-function fixtures | `profiling_real`: `a_python_script_is_sampled_by_py_spy_and_its_hot_function_opens_at_its_line`, `a_typescript_file_is_profiled_without_compiling_and_opens_at_its_line`, `a_rust_binary_is_sampled_by_perf_and_its_hot_function_opens_at_its_line`, `a_c_program_is_sampled_by_perf_and_its_hot_function_opens_at_its_line`. Each checks that the hot function holds over half the samples and opens in the fixture's file inside the function |
| Permissions and unsupported tooling | `perf_plan` refuses off Linux and above `perf_event_paranoid` 2 (provider unit tests accept only those reasons); unbuilt Rust and C targets refused (the Rust real slice checks it before building); a missing profiler or converter fails with what is needed (core synthetic test from 032); py-spy's macOS root requirement is documented and never worked around |
| Cancellation and cleanup | `a_cancelled_py_spy_profile_leaves_nothing`, `a_cancelled_perf_recording_leaves_nothing` (run ends, private folder deleted); the hot-function slices delete their profiles and check the folder is gone |
| Formats | `ide-profiling` `captures` 14 tests, including `perf_script_samples_read_with_sources_inlining_and_rust_names`; perf reader unit test (offsets, symbol versions, Rust v0 and legacy names) |

Local runs (Linux VM, `perf_event_paranoid` 2): `profiling_real` 12 of 12 passed (Node 22.23, TypeScript, OpenJDK 25, .NET 10 with dotnet-trace, py-spy 0.4.1, perf 6.8 on a 6.18 kernel, CMake with GCC); unit tests of the six language crates and `ide-profiling` passed; workspace clippy with `-D warnings` clean. CI: [032 to 035](#032-035-ci).

### P2 capabilities, assessed

| Capability | Available in the ecosystem | State in Sorite |
|---|---|---|
| Allocations and heap | Node `--heap-prof` (sampling heap profile), Python `memray`, Flight Recorder allocation events, `heaptrack` and `perf mem` for native code | Not built; the Profiler shows CPU profiles only |
| Heap retention | Node and Java heap snapshots, .NET `dotnet-gcdump` | Not built |
| Threads | py-spy `--threads`, perf per-thread samples (`tid`), speedscope per-thread profiles | Threads appear as separate root frames where the capture has them (speedscope); no thread or contention view |
| Native memory diagnostics | `heaptrack`, Valgrind `massif` | Not built |

**Unified UI.** No new view. The new profiles appear in the same Profiler view, flame-graph tabs and source navigation that the native workbench built for 031; profiler names (`py-spy`, `perf`) come from the core.

**Limitations.**

- CPU only (see P2 above).
- Native profiling is Linux-only; on macOS and Windows it is refused with the reason. py-spy needs root on macOS, so Python profiles fail there with its message.
- Native source lines need debug information (`-g`, Cargo's default debug profile, or `debug = "line-tables-only"` in release). Without it, frames have names but no file.
- DWARF unwinding writes about 8 MB of `perf.data` per second at 499 Hz; recording stops at 256 MiB, which is about 30 seconds.
- On Ubuntu, `/usr/bin/perf` refuses to run when the installed `linux-tools` package does not match the running kernel; the profile then fails with perf's message.
- Physical hardware and Windows/macOS runs of the real slices have not been made; CI runs them on Linux.

## 034 — HTTP development client and documentation viewer

**Result:** done. Requests written in `.http` files are sent one at a time, only when asked, through the one outbound client with a same-origin redirect rule; private environment values are secrets and are masked in everything kept or shown. The documentation viewer renders project pages, symbol hovers, dependency information and explicitly fetched web pages through the shared safe Markdown preview. Design: [HTTP client and documentation viewer](../architecture/http-client-documentation.md); decision: [ADR 0089](../adr/0089-http-client-documentation.md) (proposed).

**Commits:** `1c073be` (`ide-http` crate and outbound client methods), this close-out (core subsystems, commands, views, docs).

### What was built

- **`ide-http`** (UI-free): `.http`/`.rest` parser (separators, `@name`, `@no-redirect`, `@timeout`, file variables, URL continuation lines; response handlers recognised and never run; file includes refuse to send); environment provider contract `sorite.http.environments` 1.0 with registry and the built-in env-files provider; resolution that refuses undefined variables, loops, relative URLs, header line breaks and a `Host` header naming another host; a redactor; sending with same-origin redirects (at most 5), an 8 MiB body bound and cancellation at any point; body views (formatted JSON, text, binary note; HTML as text).
- **Outbound client**: purposes `HttpClient` and `Documentation`, methods PUT, PATCH, DELETE, HEAD and OPTIONS, response headers (bounded). Policy unchanged.
- **Core**: `HttpClientState` (`Ide::http_requests`, `http_environments`, `select_http_environment`, `http_request_preview`, `send_http_request`, `cancel_http_request`, `http_history`, `http_exchange`, `http_response_view`, `http_exchange_text`, `export_http_exchange`, `clear_http_history`, `register_http_environment_provider`) and `DocumentationState` (`documentation_pages`, `documentation_page`, `documentation_link`, `symbol_documentation`, `dependency_documentation`, `fetch_documentation`, `documentation_fetches`, `cancel_documentation_fetch`). Invalidations `HttpClient` and `Documentation` (vocabulary 1.14). Views `http` and `documentation` (right dock). Commands `http.sendRequest`, `http.cancelRequests`, `http.clearHistory` (native), `http.selectEnvironment`, `http.copyAsCurl`, `http.exportExchange`, `documentation.showSymbol`, `documentation.fetchPage` (frontend).

### Tests

| Requirement | Evidence |
|---|---|
| Local fixture GET, POST, error, redirect, large, stall | `ide-http` `send`: `get_shows_status_headers_json_and_masks_credentials_everywhere`, `post_error_and_large_bodies` (8 MiB bound, truncated), `redirects_follow_only_the_same_origin` (same-origin 302 and 303→GET followed; other origin shown, the credential never reaches it; `@no-redirect`; loop stopped after 5), `a_stalled_body_is_cancelled_at_once_or_times_out` |
| Cancellation | stalled body cancelled within 5 s; cancelled before start sends nothing; core `a_stalled_request_is_cancelled_and_history_is_bounded_and_cleared` through `http.cancelRequests` |
| Credential redaction | echoed secrets masked in body, headers (`Set-Cookie`), URL, request as sent, history, preview, `curl`, exchange text and export (core `opening_never_sends_and_the_command_sends_the_request_at_the_caret_with_secrets_masked`); errors masked (`the_policy_refuses_plain_http_to_other_hosts_and_unreachable_ports_fail`); `Debug` of variables and requests masks |
| No execution on open | the same core test: opening and listing send nothing (server hit count 0); handlers never run (parser unit test) |
| Trust | `untrusted_folders_send_without_private_values` |
| Provider contract, second registrant | `ide-http` `environments` (synthetic second provider merged below the first, duplicate and newer-contract registrations refused, secrets need `include_private`); core `a_second_provider_registers_through_the_contract` |
| Documentation navigation and preview | `documentation_pages_render_safely_and_links_stay_inside_the_folder` (page list, titles, links to pages, files, anchors and web) and `package_documentation_shows_what_the_graph_knows_and_a_local_readme_safely` |
| Unsafe active content refused | only preview elements and `data-*`/`title`/`class`/`id` attributes in rendered pages; `javascript:`, `data:`, `file:` and folder-leaving links refused; HTTP and non-https fetches refused; fetched HTML reduced to text without scripts, styles, frames or SVG (unit test) |
| Registries | presentation, commands and access-class fixtures; `ide-fields` allow-list |

Local runs (Linux VM): `ide-http` 14 tests, the new core tests and the registry suites passed; workspace clippy with `-D warnings` clean. CI: [032 to 035](#032-035-ci).

**Unified UI.** The core gives the native workbench the request list of an `.http` document (for "Send" lenses at each request line), environments, previews, history, response views, documentation pages and link targets, eight commands, two view ids and two refresh signals. Requests are documents in the editor with the response beside or below; the `http` tool window lists history and environments; the documentation viewer is a right tool window or preview tab. These are built natively by the native frontend thread; the WebView workbench is not extended.

**Limitations.**

- Plain `http://` to a non-loopback host is refused by the outbound policy (for example a server on the local network).
- No scripts, response handlers, file includes, chaining from earlier responses, GraphQL or WebSocket. Not API management.
- History is in memory for the session only.
- Dependency documentation reads only a README beside the package's files; documentation sites need an explicit fetch, and fetched HTML is shown as text.
- The native views are not built yet (native frontend thread).

## 035 — Welcome, recent projects, context menus and desktop maturity {#035}

**Result:** core done; checkpoint (stop for independent review). Recent projects shared by every window, a startup policy, new projects from file-only templates, clone into a picked folder, context menus and status bar actions from the command registry, and settings export and import without secrets. Design: [Welcome, projects and context menus](../architecture/welcome-and-projects.md); decision: [ADR 0090](../adr/0090-welcome-recent-projects-templates.md) (proposed).

**Commits:** `462868c` recent projects, `3427c2c` startup policy, `ca12998` project templates, `f138b57` clone into a picked folder, `4040ec9` context menus, `cd0e9b6` settings export and import, `3bdba27` clickable status items, this close-out. Follow-ups found on the way: `acec968` (034: cancelling a stalled HTTP request returned only after 20 s on Windows, which does not wake a blocked read when the socket is shut down; `send` now returns at once and the leftover connection thread counts towards the four in flight), `7867e11` (033: an empty perf capture reports perf's own last line; the documentation CI job moved off `ubuntu-slim`, whose jobs stop at 15 minutes), and the 026 fix below.

### What was built

- **Recent projects** (`ide_core::recent_projects`, subsystem `recent`): canonical ids, name, label, pin, languages, opened time, tabs; availability (available, missing, unusable); alias merge; bounded to 50 keeping pins; search; remove, clear (keeps pins), relocate (tabs move); lock-protected re-read/merge/write; versioned file, migration from `workbench.toml`, newer format read-only, damaged file set aside. Opening a folder or workspace file remembers it. `Invalidation::RecentProjects` (vocabulary 1.15).
- **Startup**: setting `startup.mode` (schema, catalogue) and `Ide::startup_plan`.
- **Templates**: contract `sorite.project.templates` 1.0 in `ide-language-api` (provider trait, registry, `check_name`, `check_scaffold`, `StaticTemplates`); built-ins in the generic, Rust, Python and JavaScript crates; core subsystem `scaffolds` with `project_templates`, `register_project_template_provider`, `create_project`.
- **Clone**: `Ide::vcs_new_project_offers` and the picked-folder rule in planning and running VCS operations.
- **Commands and menus**: 40 commands (clipboard, Explorer, tabs, projects, recent-project entries, settings export and import, status bar actions); `CommandMeta.group`, `MENU_GROUPS`, `MenuLocation::RecentProjectContext`, `CommandRegistry::context_menu`, `Ide::context_menu`; `recent.clear` native.
- **Settings transfer**: `Ide::export_settings`, `export_settings_to` (new file only), `import_settings`.
- **Status bar**: built-in items run commands when clicked; new items indent, encoding (shown only), line endings, activity, AI; `Ide::set_document_line_ending`.

### Tests

| Requirement | Evidence |
|---|---|
| Restart, missing, moved, pinned, dedup, clear | `recent_projects`: `opened_projects_survive_a_restart_newest_first_with_pins_and_labels`, `a_missing_project_is_reported_and_can_be_relocated_with_its_tabs`, `one_folder_reached_two_ways_is_one_entry` (`..`, trailing separator, symbolic link), `clearing_and_removing_change_only_the_list_and_keep_pins`, `the_list_is_bounded_and_keeps_pinned_entries` |
| Two-window write conflict, migration | `two_windows_merge_their_changes` (stale view merged, a held lock refused politely, then released), `the_old_list_is_migrated_once_and_damage_or_newer_formats_are_handled` |
| No services on welcome | `listing_on_the_welcome_page_starts_no_services`, `startup_follows_the_setting_and_an_explicit_folder_always_wins` (nothing spawned) |
| Create authorisation | `project_templates`: bundled templates make a project, run nothing, leave no staging folder; existing folder, bad names, unknown templates refused; synthetic second registrant admitted; duplicate and newer contract refused; an escaping scaffold writes nothing; `ide-language-api` path rules for every platform |
| Clone authorisation | `vcs_ops::a_project_is_cloned_into_a_picked_folder_with_nothing_open_and_nothing_else_runs_there` (not before picking; only folder-creating operations; `git.init` refused; an agent refused; existing folder refused; the clone opens and is remembered) |
| Context action equivalence | `commands::context_menus_list_grouped_commands_with_the_palettes_availability_and_run_the_same_way` (every menu, grouped in order, the palette's availability, one dispatch path, a restricted folder's terminal unavailable and refused) |
| Status bar | `commands::status_items_click_through_registered_commands_and_line_endings_change_on_save` |
| Settings without secrets | `settings_transfer` (a URL with a password left out and listed; export written only to a new file; round trip into another profile; read-only, unknown and invalid keys skipped; bounded) |
| Registries | commands, access-class, presentation, writers and `ide-fields` fixtures regenerated and reviewed |

**026 fix (stream order).** Extended CI 49532867590 failed `tests_real::rust_tests_through_cargo` (the library's results stayed unknown). Reproduced locally in about 4 runs in 10, also as a listing that missed the library's tests. Cause: Cargo names each test binary on stderr (`Running unittests src/lib.rs (…)`) before its results on stdout, and two pipes read on two threads arrive in either order. Fix: contract 3.11 `OutputParser::merged_output`; the host then gives the tool one pipe for both streams (`ide_process::ErrorMode::Merged`, `ProcessHandle::take_merged`) and the Cargo test parser asks for it. After the fix: 0 failures in 30 runs; `ide-process` `merged_output_keeps_the_order_the_child_wrote` (200 alternating lines in order; a merged stream without piped stdout is refused); all `tests_real` and `coverage_real` slices pass locally.

Local runs (Linux VM): every new test passes; `ide-core` commands, access, presentation, proposals, subsystems, vcs, vcs_ops, settings, foundations, contracts and extensions suites pass; `ide-extensions` and `ide-language-api` pass; clippy with `-D warnings` clean. Before 035, the full local run of `ide-core` (83 targets), `ide-http` and `ide-process` passed 727 tests with 0 failures (101 ignored are opt-in real-toolchain tests). On the 035 head (`90356c8`) the same full local run passed 744 tests in 86 targets with 0 failures.

### Owner decision (2026-12-15) {#035-decision}

Approved with amendments; continue to 036. ADR 0088's addenda (contracts 3.9 and 3.10) accepted; ADR 0089 accepted, with reviews of encoded secret variants and aggregate history memory before final acceptance; ADR 0090 accepted with amendments (tool-based templates approved with consent, preview, supervision and no network; an active recent-projects writer never loses its lock; layout last-writer-wins recorded as a limitation; native screens coordinated with the native frontend thread). Linux `perf` CI becomes capability-aware: a probe records a minimal software event; when the kernel refuses, the real slices report the environment as unavailable with the exact reason, every other profiling test stays mandatory, and a capable Linux runner must pass them before final acceptance. E-06 stays approved in principle until the final independent soundness review is recorded; it is not enabled in product builds. Core APIs do not make the native UI requirements complete. The amendment work is recorded in [035 amendments](#035-amendments).

### 035 amendments {#035-amendments}

- **Recent-projects lock (`78fc3b1`).** The lock file holds a token (process, time, counter); a window removes the lock only while it still holds that token, and checks it before saving. Stale-lock recovery renames the stale lock aside, re-checks content and age there, and puts back a lock moved by mistake with `hard_link` (which never replaces a file), so an active writer cannot lose its lock to another window. Tests `lock_tests` (2) and `recent_projects` (9).
- **Capability-aware perf (`2c7dfec`).** `profiling_real` probes `perf record --event cpu-clock -- sleep 0.05`; when it fails the perf slices print `perf: environment unavailable: <reason>` and write it to `SORITE_UNAVAILABLE_REPORT`, which the CI step shows as a warning and in the job summary. `PERF_CAPABLE_REQUIRED=1` (for a capable runner) turns that into a failure. Checked locally with real perf (pass), a refusing fake perf (unavailable, reported) and the fake with the requirement (fails). Extended run 49601409485 showed the hosted runner records a minimal event but refuses the provider's own recording (`--freq 499 --call-graph dwarf,16384`), so the probe now checks both steps and names the one refused; a probe that passes both means the real tests must pass. Parser, provider, permission, cancellation and unsupported-environment tests are unchanged and mandatory. Open: a capable Linux runner for the required real path before final acceptance.
- **Tool templates (`aa5447c`).** Contract `sorite.project.templates` 1.1 (`TemplateKind::Tool`, `GeneratorPlan`, structured arguments, bounds); providers `cargo-new` (Rust: `--vcs none --offline`, `CARGO_NET_OFFLINE`) and `dotnet-new` (.NET: `--no-restore --no-update-check`, telemetry off). `Ide::preview_project_generator` shows command, folder and destination; `run_project_generator(&preview)` is the consent, re-derived and compared. Runs through the supervised tool runner in a staging folder (120 s, 16 KiB output, cancel), checks the result (2,000 entries, 64 MiB, no links) and renames it in only if the destination is still free. No trust is granted and no service starts. `Invalidation::ProjectGenerators` (1.16). Tests `project_templates` (6, and the real `dotnet new` test, which CI runs with `TEMPLATES_REAL_REQUIRED`).
- **ADR 0089 reviews (`70dcd15`, `772f26d`).** Masking covers encoded forms of secrets of 6 characters or more (percent-encoding in both cases and form `+`, JSON escapes, Base64 and URL-safe Base64 at all three alignments), at most 16 forms per secret; the history keeps at most 48 MiB in total besides its count limits.
- **CI split (`cd25006`).** The real-toolchain job runs as 11 legs (from the native frontend thread), with the perf report step and the generator step.

### CI for 032 to 035 {#032-035-ci}

Extended runs on this branch from 032 on. Earlier runs on `c53f180`, `706647b` and `133b892` were superseded (cancelled by the next dispatch) after their failures had been read and fixed: the WebView lockfiles and Windows path tests (`c53f180`), and the Windows HTTP cancel (`acec968`).

| Run | Commit | Result |
|---|---|---|
| [49532867590](https://github.com/rowan-smith/sorite/actions/runs/49532867590) | `ccafb87` | Rust on Linux, macOS and Windows, the three WebView candidates, documentation, .NET 10 and 11, unsafe boundary and licences passed. Real toolchains failed: Maven Central answered 429 (Java, Maven, Gradle, JaCoCo, and the java-debug and Vineflower downloads); perf could not open any events; and `tests_real::rust_tests_through_cargo` failed (the stream-order bug fixed in `a3ba1ca`, above). |
| [49547401376](https://github.com/rowan-smith/sorite/actions/runs/49547401376) | `3898084` | Rust on Linux, macOS and Windows, WebView Linux and Windows, documentation, .NET 10 and 11, unsafe boundary and licences passed. Real toolchains: everything passed (every Java, Maven, Gradle, package, dependency, coverage, test, debugger and profiling slice, including Java and .NET profiling and py-spy) except the two perf slices. The macOS WebView job got no runner (GitHub macOS capacity) and was re-run: passed. |

**perf on the hosted runner.** On the runner's kernel (`7.0.0-1018-aws`, perf 7.0.14, `perf_event_paranoid` set to 2) perf exits with "Failure to open any events for recording", even for the `cpu-clock` software event. The two perf slices pass locally (perf 6.8, paranoid 2). Sorite reports this case as a failed capture with perf's own reason. The CI check is left as it is; whether to keep, move or mark these slices is an owner decision.

**Unified UI.** The welcome page is the empty-workspace state of the editor workspace (with the mark and "Intelligence by design"); recent projects appear in the application menu and the project selector; context menus use the shared context-menu component and `Ide::context_menu`; status items use the presentation registry. The native frontend builds these; the WebView workbench is not extended (it skips the recent-projects menu location).

**Not in this package (native frontend, or later):**

- The native welcome page, project selector, recent-projects menu, context menus and status bar actions (native frontend thread; core API ready).
- Terminal ANSI styles, selection and links, IME, screen reader, DPI and keyboard evidence are native frontend work and its PV verification protocols.
- Window placement, panel sizes and rails stay in `workbench.toml` with last-writer-wins between windows.
- Document encodings are shown, not converted. (Tool-based templates were approved and built in the [035 amendments](#035-amendments).)

## 036: AI expansion and credentials {#036}

**Result:** done; accepted by the owner on 2026-12-16 with ADRs 0091 and 0092 (accepted with amendments). See the [owner decision](#036-decision) for what stays open.

### Credential store {#036-credentials}

- One core service, `credentials` ([ADR 0091](../adr/0091-credential-store.md), proposed; [design](../architecture/credentials.md)): Windows Credential Manager, the macOS Keychain and the Secret Service through `keyring-core` 1 and its store crates in the new crate `ide-credentials` (no `unsafe`). A worker thread does every store call with a 20 s deadline per change; refusals and timeouts undo the change and say why; late answers are ignored. Nothing starts until a secret is needed.
- Unix without a store: the private `0600` file, shown in `Ide::credential_status`. Windows without Credential Manager: saving is refused with the reason, no fallback.
- Run configuration secrets moved to the service (`run/<name>`); `run-secrets.toml` is migrated once and deleted when every value is stored.
- **E-01 retired:** `crates/ide-private-file` deleted; register and `unsafe-exceptions.toml` say Retired.
- Tests: `credentials` unit tests (5: stalled store and deadline, late answer, refusal undone, profiles apart, unavailable refusal and no values printed, Unix fallback private and links refused); `run_configs` (15, including migration); `run_configs_providers` (10); `foundations` (no thread until needed); `ide-credentials` `system_store` (real store; Windows and macOS required, Linux without a Secret Service reports environment unavailable, as here: no session bus).

### Credential review amendments {#036-credentials-review}

- Late operations ([ADR 0091](../adr/0091-credential-store.md) amendments 1 and 3): a late answer makes the worker read what the store holds and the cache adopts it unless a newer change to that account is waiting; a timed-out change not yet started is skipped; migration resumes without overwriting newer values. Bounds: waiting plus timed-out changes 64; cache at most 512 × 2,048 bytes per profile.
- Store states (amendment 2): `ide-credentials` tells a missing Secret Service (`Unavailable`) from a locked or refused one (`Denied`) and a failing bus (`Failed`); only a missing store, for a profile that never used one, falls back to the `0600` file. `CredentialBackend::Inaccessible` is new in the status. Windows stays fail-closed.
- Tests: `credentials` unit tests (13; the 9 new ones are listed in the ADR), `ide-credentials` classification unit test, `system_store` checked locally without a session bus and under `dbus-run-session` with no provider (both reported environment unavailable); `run_configs` 15, `ai_credentials` 2 unchanged and passing. Windows (`x86_64-pc-windows-gnu`) clippy clean.

### AI keys and model picker {#036-ai-keys}

- `SecretSource::Store` in `ide-ai`; `api_key_store = true` on a provider (or the short form) keeps its key in the credential service under `ai/<provider>`. `Ide::set_ai_key`, `Ide::ai_key_names`; the AI registry reads keys through a view of `ai/…` values only. Changing or removing a key rebuilds the clients.
- `Ide::ai_models` and `Ide::set_ai_route`: configured models only, the registry's checks before saving, no fallback.
- Tests `ai_credentials` (2, loopback fixture): no key means nothing is sent and the reason names the store; the stored key reaches the `Authorization` header; a changed key is used by the next request; no file in the configuration folder and no status carries the key; a removed key stops requests; the picker refuses unconfigured models, unknown purposes and an agent route to a model without tools, and its routes survive a restart.

### Context sources {#036-context}

- New registered context sources (vocabulary of `ContextRequest`): `sorite.context.vcs_changes` (now real: status through the provider-neutral interfaces, provider, repository, revision, provider labels), `vcs_history` (an opened view, no email), `tests`, `coverage`, `profile`. Each reads state the core holds, is bounded, and shares a path only through the one outbound path policy.
- Tests: `ai_context_sources` (3, real Git: provenance, `.env` and an excluded folder counted not named, no email, closed view and sharing off refused; coverage and profile from imported reports); `test_explorer` `test_results_are_shared_as_context_with_their_run`; `ai` (unavailable reasons for every new source; Review Changes now explains that version control is not active instead of "not supported").

### More context sources (review) {#036-context-review}

- Five more registered sources ([AI platform](../architecture/platform/ai-platform.md)): `sorite.context.vcs_annotation` (the gutter's annotation of an open file as line ranges with revision, time, author and subject, no email; only for the document revision it was made for), `sorite.context.locations` (the definitions or references list the person opened, with lines; files not shared are counted), `sorite.context.symbol_documentation` (the language server's hover answer, at the document's revision), `sorite.context.project_documentation` (a Markdown page of the open folders read like an attached file, or the list of pages), `sorite.context.dependencies` (a project's manifests and lockfiles by role, packages with version, origin kind, depth and requirement, unmatched dependencies, duplicates, cycles and provider notes; local-folder and Git origins are named by kind only). Inspections already reach the AI through the problems source (inspection levels apply there).
- Each reads what the core already holds (no server request, process or fetch), is bounded (200 annotation ranges, 100 locations, 8 KiB of documentation, 200 pages, 200 packages, 30 findings each) and goes through `share_path`.
- Tests: `ai_context_sources::annotation_and_documentation_context_share_only_what_may_be_shared` (real Git; secret and excluded files refused), `semantics::references_and_symbol_documentation_are_shared_as_context_within_the_policy` (fake language server; an excluded file is counted, not named), `dependencies::dependency_context_carries_the_graph_files_and_findings`, `ai` (unavailable reasons for the new sources), `capabilities` (21 sources), `access-classes.txt` (+5).

### AI budgets (review) {#036-budgets}

- `[ai.budgets]` with seven settings in the settings catalogue (category AI assistance; the only AI keys catalogued, sharing decisions stay out): context tokens and pieces per request, tokens, tool calls, minutes and cost per agent run, and tokens per session ([AI](../architecture/ai.md#budgets)).
- Enforced by the host: the context budget in every prepared request; agent limits capped for built-in and external agents (never raised); the session limit in `AiService::dispatch`, which every model request passes, counting reported usage or an estimate. Writing a budget before AI is set up creates `[ai]` switched off. Resetting a key of an optional section now uses the schema's default.
- Tests: `ai_budgets` (3: a limit set through the catalogue refuses the next request with nothing sent, and resetting it lets requests through, with actual usage counted; budgets only lower limits and are clamped; a budget written before AI is set up keeps AI off), `settings_catalogue` (only `ai.budgets.*` AI keys, 7). The native budgets page is the settings dialog's AI assistance category, built from the catalogue (coordinated with the native frontend thread).


### Cross-language reviewed edits (review) {#036-cross-language}

- Before: with several roots open, files in any root but the primary were left out of AI requests ("outside the workspace") and plans could only name files in the primary root, so a change across a server root and a client root could not be proposed.
- `WorkspaceScope.roots` lists every root with its label when several are open; shared files are named `label/path` after the deepest root holding them, and the never-shared check runs on the path inside the root. `Ide::proposal_from_plan` resolves a leading label to that root and checks the file against that root's own sharing decision, the shared revision and the common transaction preflight ([AI](../architecture/ai.md#cross-language-edits-across-roots)).
- No second refactoring engine and no language semantics: the plan is applied by the existing multi-file proposal, review and transaction code.
- Tests `ai_cross_language`: one plan edits a Rust root and a TypeScript root through one reviewed transaction and one undo; each root decides for its own files (refused request, revoked sharing refuses the whole plan, `..` cannot cross roots); a change on disk in either root before or during the review stops the whole change; a root labelled `build` is shared while a `build` folder inside a root is not.

### Further gaps found reconciling the specification (review) {#036-more}

The reconciliation below found gaps beyond the three reported at the first checkpoint. Closed in this round:

- **Shared ignore rules.** AI sharing now asks the shared ignore service (every version-control provider's rules; tracked files are not ignored), after the built-in never-shared list and `[ai] exclude`. `[ai] include_ignored` is the explicit grant for ignored files and can never override the built-in list, `exclude` or a folder's sharing decision. Test `ai_privacy::files_ignored_by_version_control_are_shared_only_by_explicit_grant` (real Git, wire bytes checked).
- **Persisted inline opt-in.** Saved per folder and exact route and endpoint (`ai-inline.toml`, private, at most 64), restored only while the folder allows sharing; Stop Inline Suggestions forgets every saved opt-in. Test `ai_inline_opt_in`.
- **Package and vulnerability explanation; artifact explanation.** The dependency context now carries the project's latest audit (outcome, source, advisories by severity with fixed versions, packages not checked; an incomplete audit is labelled so). New registered workflows and core commands `ai.explainDependencies` and `ai.explainArtifact` (read-only; AI off is reported first). Tests `packages::queries_answer_and_an_audit_that_cannot_run_is_not_clean` (context for a complete and an incomplete audit), `ide-ai` `workflows`, `ai::with_ai_turned_off_everything_else_works_the_same`, `commands` and `access-classes` fixtures.
- **VCS context from the synthetic provider.** `vcs::ai_changes_context_covers_git_and_the_synthetic_provider`: one mixed workspace, each repository with its own provider, revision and labels (Git's staged label only on Git's files).
- **Symbol links.** `Ide::ai_answer_links` decides links for every frontend: shareable files in any root (by label), and backticked names matching the current outline (no server request). Test `ai_links`. Workspace-wide symbol links (asking language servers) are not built; recorded below.
- **Reviewed configuration and version-control file edits.** `ai_cross_language::config_and_vcs_files_are_edited_only_through_the_review`: a plan changing `Cargo.toml` and `.gitignore` is applied to buffers through the review; nothing is saved, staged or committed.

### Specification reconciliation {#036-reconciliation}

Every requirement of the 036 specification ([roadmap](./phase-3.md#036--ai-context-tools-and-workflow-expansion) and the task file's amendments), with its evidence.

| Requirement | Status | Evidence |
|---|---|---|
| VCS status/diff/history/annotation through provider-neutral interfaces, provenance, Git-only context through Git capabilities | Done | [#036-context](#036-context), [#036-workflows](#036-workflows), [#036-context-review](#036-context-review); `vcs::ai_changes_context_covers_git_and_the_synthetic_provider` |
| Project/dependency graph | Done | `Projects` source (009); `Dependencies` source ([#036-context-review](#036-context-review)) |
| Definitions/references | Done | `Locations` source; `semantics::references_and_symbol_documentation_are_shared_as_context_within_the_policy` |
| Inspections | Done | Problems source with inspection levels (`Diagnostics`); Explain Diagnostics |
| Test/coverage | Done | `TestResults`, `Coverage` sources; Explain Coverage, Explain Test Failure |
| Profiler summary | Done | `Profile` source; Explain Profile (measured shares, hypotheses labelled) |
| Artifact/disassembly | Done | `Artifact` source (021); Explain Artifact ([#036-more](#036-more)) |
| Docs | Done | `SymbolDocumentation`, `ProjectDocumentation` sources |
| Schema/validation/manifest/lock structure | Done | Schema validation problems through the problems source; manifests and lockfiles by role in the `Dependencies` source |
| Multi-root context with provenance/revision/owner | Done | [#036-cross-language](#036-cross-language): files named by root label, each root's own decision |
| Shared ignore rules; ignored/sensitive excluded by default; explicit ignored-file grant never overrides non-grantable restrictions | Done | [#036-more](#036-more) |
| Generate commit message, review changes, explain merge/conflict | Done | [#036-workflows](#036-workflows) |
| Reviewed fixes; diagnostic/schema/package/vulnerability/coverage/profile/artifact/prediction explanation | Done | Suggest Fix, Explain Diagnostics (schema problems included), Explain Dependencies and Vulnerabilities, Explain Coverage, Explain Profile, Explain Artifact, Explain Prediction |
| Evidence-based optimisation | Done (basic) | Explain Profile asks for suggestions citing measured shares; no automatic optimisation |
| Cross-language reviewed edits | Done (basic) | [#036-cross-language](#036-cross-language); semantic cross-language refactoring is Phase 4 |
| Hypothesis vs measured/observed/proven | Done | Workflow instructions (profile, coverage, dependencies, artifact, debugger: Observed vs Predicted) |
| Typed provider-contributed read tools via validated registry | Done | [#036-workflows](#036-workflows), [#036-f2-review](#036-f2-review) (schema subset) |
| Existing permissions and review transactions; no automatic commit/push/rebase/install/publish/security changes/arbitrary shell | Done | `ai_tools` (proposals wait for review; only configured tasks), `ide-ai` `agent` (unknown tools refused), `ai_cross_language` (nothing staged or committed) |
| Model/provider picker | Done | [#036-ai-keys](#036-ai-keys) |
| Secure OS credential store, Windows fail-closed, E-01 retired | Done | [#036-credentials](#036-credentials), [#036-credentials-review](#036-credentials-review) |
| Persisted explicit inline opt-in | Done | [#036-more](#036-more) |
| Configurable budgets (host-enforced, native settings) | Done | [#036-budgets](#036-budgets); native AI Assistance page built from the catalogue (native frontend branch) |
| Symbol links | Done (basic) | `ai_links`; workspace-wide symbol links through language servers not built |
| History, usage, routing | Done | Conversation history (009/010), usage and cost as reported (`ide-ai` `adapters`, `agent::actual_usage_and_cost_are_counted_and_the_cost_cap_stops_the_run`), routes ([#036-ai-keys](#036-ai-keys)) |
| Network cancellation, no implicit fallback | Done | `ai::revoking_sharing_cancels_a_running_request`, `ide-ai` `adapters::anthropic_cancel_timeout_and_redirects`; registry has no fallback route |
| Gemini evaluated, no mandatory implementation | Done | [AI](../architecture/ai.md#gemini) |
| AI disabled: everything else works | Done | `ai::with_ai_turned_off_everything_else_works_the_same` |
| F-2: adapters off the owner thread, bounded, cancellable; stall/flood/late/typing tests | Done | [#036-f2](#036-f2), [#036-f2-review](#036-f2-review) |
| Each new AI path has a bypass test; agent identity kept; no debugger control | Done | `access-classes.txt` lines for every new command and source; `ai_interop` caller tests |
| Native UI: AI tool window and AI Assistance settings page | In progress (native frontend thread) | Budgets page and credential states done there; new workflows appear as registered commands; answer links available as `Ide::ai_answer_links` |

**Still open, recorded rather than assumed:**

- **Linux perf on a capable runner.** The hosted runner refuses the provider's recording; the CI result is "environment unavailable" with the exact reason. Real native profiling must still pass on a capable Linux runner before final acceptance.
- **Production external AI adapters** need a separately approved out-of-process host ([ADR 0092](../adr/0092-ai-adapter-isolation-and-workflows.md)); none exists, and none is used.
- **Workspace-wide symbol links** (resolving names through language servers) and **semantic cross-language refactoring**: Phase 4.
- **E-06** independent soundness review ([package](../development/e06-review-package.md)); unrelated to AI.

### Adapter isolation (F-2) {#036-f2}

- `ide_ai::isolation`: every registered external agent and tool source runs on its own thread behind bounded queues; the owner never waits on an adapter ([design](../architecture/platform/ai-platform.md)). Run-epoch tagging drops late agent requests; results for cancelled calls are dropped; backpressure at the source; idle adapters are not polled. `AiSession::shutdown` releases every adapter.
- Regression tests (`ai_interop`, 12): a hung agent does not hold up 200 keystrokes (each edit plus poll under a generous 1 s bound, not a performance gate) and its run ends by the wall-clock limit; a hung agent is cancelled at once; a hung tool source is refused with "not responding" once its queue is full and a cancelled call answers at once; a flooding agent is held to the queue bound and at most 16 requests a turn; nothing is taken after cancellation; a late tool result after cancellation is dropped. `ide-ai` unit tests (4): late requests of a cancelled run dropped, flooding throttled at the source, idle agent never asked, tool source polled only for open calls. `foundations` now checks that after registration no adapter method runs on the owner thread at all, and that closing the AI session leaves no adapter thread behind.


### Adapter bounds and schema subset (review) {#036-f2-review}

- [ADR 0092](../adr/0092-ai-adapter-isolation-and-workflows.md) amendments: threads are documented as not a sandbox and production external adapters need a separately approved out-of-process host; every size is bounded on the adapter's thread before anything is queued (table in the ADR; worst case under 50 MiB for all allowed adapters); the JSON Schema subset is explicit and a schema using anything else is refused.
- Tests: `ide-ai` `isolation` (7: oversized tool calls and proposals refused to the agent and never queued, messages cut; waiting requests bounded in bytes and delivered in order; tool list, results and open calls bounded) and `interop` (unsupported constraints refused at every depth, every supported one enforced at every depth). `ai_interop::a_stalled_tool_source_is_refused_not_waited_for` now meets the open-call bound (16) before the command queue (64).

### Workflows, diffs and tool schemas {#036-workflows}

- Changes context (`sorite.context.vcs_changes`) now carries the changed lines of open shared files against each one's provider base (what the gutter shows), bounded at 600 lines; files that are not open are listed by status only.
- New registered workflows and core commands: Generate Commit Message, Explain Merge Conflict, Explain Coverage, Explain Profile (`ai.generateCommitMessage`, `ai.explainConflict`, `ai.explainCoverage`, `ai.explainProfile`; 4 lines each in `commands.txt` and `access-classes.txt`). None proposes edits, calls tools or touches version control; Explain Profile asks for measured shares and labels the rest as hypotheses. `CommandSite.profile` is the most recent profile read.
- External tool schemas are checked (`ide_ai::interop::check_schema`: object type, 16 KiB, depth 12, local references only, no remote identifiers), and arguments are checked against them before sending (`check_args`).
- AI off: `ai::with_ai_turned_off_everything_else_works_the_same` runs every non-AI command with AI off and on and compares the outcomes (all equal), edits and saves, and checks that the new AI commands refuse with "turned off" and start nothing.
- Tests: `ai_context_sources` (4: diff lines of an open file; secret and excluded files never diffed; the commit message preview carries the diff and provider, and nothing is committed); `ide-ai` `workflows` (new: the four entries are read-only and say what they need) and an `interop` unit test (hostile schemas, argument checks); `ai_interop` (typed tool arguments refused before the source; hostile schemas not offered). The `commands` snapshot now writes the configuration folder as `<tmp>` (reasons may name it).
- Fixed from extended CI 49610647204: on Windows, `project_templates` compared a `\\?\` canonical path with the core's (the test now uses `ide_core::workspace::canonicalize`).

### ADR and CI {#036-ci}

- [ADR 0092](../adr/0092-ai-adapter-isolation-and-workflows.md) (proposed): adapter isolation, checked tool schemas, core-run workflows, bounded diffs in the changes context. Next free ADR: 0093 (now used by the host proposal; 0094 by hosted Git; next free 0095).
- Extended CI [49610647204](https://github.com/rowan-smith/Sorite/actions/runs/49610647204) on `2de9f747`: every job green on Linux, macOS and Windows, including WebView candidates and all 11 real-toolchain slices, except Rust (windows-latest): `project_templates::cargo_new_runs_only_with_consent_to_the_command_shown` compared a `\\?\` path (fixed in `ab66dbb6`). The profiling slice reported, as designed: "perf: environment unavailable: the kernel refused the provider's recording (`perf record --event cpu-clock --freq 499 --call-graph dwarf,16384 --max-size 256M`); a minimal software event works". A capable Linux runner for the real perf tests is still open before final acceptance.
- Extended CI [49617882348](https://github.com/rowan-smith/Sorite/actions/runs/49617882348) on `ab66dbb6` stopped at `cargo fmt --check` (fixed in `8e91fe81`). [49626568124](https://github.com/rowan-smith/Sorite/actions/runs/49626568124) on `7a6f173a` found a new `PATH` lookup in `reveal_in_os` (the `path_lookups` lint; fixed in `7e0ae705` by looking only in system folders) and one `cpp_real` timeout waiting for Meson project discovery (passes locally 9 of 9 runs, including 8 runs under 4-way parallel load; it passed on the next run).
- Extended CI [49634224948](https://github.com/rowan-smith/Sorite/actions/runs/49634224948) on `7e0ae705`: Rust on Linux, macOS and Windows, the WebView candidates on all three, and the real-toolchain slices core, cpp, debug-acceptance, fuzz, java, javascript, profiling (perf reported as environment unavailable, as above) and python all passed. Three slices failed for outside reasons: tests-coverage and dependencies-packages (Maven Central answered `429` for every retry, so the Maven/Gradle tests could not resolve dependencies), and webview-acceptance (`apt-get update` failed because `packages.microsoft.com` answered `403 ... no longer signed`, so the WebKitGTK headers were never installed). Only the failed jobs were re-run: attempt 2 passed all three, so the run is green.

### CI after the 036 review {#036-review-ci}

- Extended [49658124770](https://github.com/rowan-smith/Sorite/actions/runs/49658124770) on `1e168342`: Rust on Linux and Windows, the three WebView candidates, the documentation build, the unsafe boundary check and ten real-toolchain slices passed. Two jobs did not: tests-coverage (Maven Central `429` for the JaCoCo plugin; outside) and Rust on macOS (cancelled with no steps, a runner loss; outside). Superseded by the run below.
- Extended [49663231857](https://github.com/rowan-smith/Sorite/actions/runs/49663231857) on `e5cc815f`: one real failure on all three platforms, `search_scope::consumers_share_the_ignore_service_with_their_own_policies`, which still expected a file ignored by version control to be shared with AI. The 036 rule ([#036-more](#036-more)) refuses it unless `[ai] include_ignored` names it, so the test now expects the refusal (`473c2c44`). Everything else passed, including all 11 real-toolchain slices.
- Extended [49671778867](https://github.com/rowan-smith/Sorite/actions/runs/49671778867) on `473c2c44`: **green** (`CI result` passed). Rust on Linux, macOS and Windows, the WebView candidates on all three, documentation, licences, the unsafe boundary check, both .NET legs and all 11 real-toolchain slices passed on the first attempt (profiling reported Linux perf as environment unavailable, as designed). The macOS WebView job needed two re-runs of that job alone: first it never got a runner (cancelled with no steps, outside), then `ipc_fuzz::every_command_answers_malformed_and_hostile_payloads` timed out once waiting 20 s for one request. The same code passed that test on macOS in 49663231857 and on Linux and Windows in this run, and it passed on the second re-run. Recorded as a flaky timeout to watch, not a pass of the first attempt.

### Core APIs for the native frontend (NF-R26) {#036-nf-r26}

- `Ide::import_settings_from(path)`: reads a file the person picked with the `MAX_IMPORT_BYTES` bound (a regular file, UTF-8 only), then `import_settings`.
- `Ide::reveal_in_os(path)`: shows an item in the system file manager. On macOS it runs `/usr/bin/open -R`. On Windows it runs `%SystemRoot%\explorer.exe /select,` with no console window. On Linux it calls the `org.freedesktop.FileManager1.ShowItems` bus method through `dbus-send` (looked up only in `/usr/bin`, `/bin` and `/usr/local/bin`, never through `PATH`), so the file manager starts by bus activation and not as Sorite's child; without `dbus-send` it falls back to `xdg-open` on the folder. The opener runs supervised, with no shell and a 10 s deadline; at most 4 run at once. The desktop session variables it needs are passed explicitly, and nothing in the item is opened or run.
- `Ide::open_terminal_at(folder, rows, cols)`: a terminal whose working folder is a folder inside an open root. It needs that root's execution trust (a shell can reach the whole root), and the terminal belongs to the root. A folder outside every root is refused.
- Tests: `settings_transfer::settings_import_from_a_file_is_bounded`, `recent_projects::reveal_refuses_a_missing_path` (the opener itself needs a desktop session; it is not run in CI), and `multi_root` (a subfolder terminal under a restricted nested folder is refused; one in a granted root belongs to that root; a folder outside every root is refused).

### E-06 corrections before final approval {#e06-corrections}

Asked for in the owner's 036 decision; E-06 stays approved in principle and is in no product build. Details: [E-06 review package, Corrections](../development/e06-review-package.md#corrections-2026-12-16) and the [register](../development/unsafe-exceptions.md#e-06-read-only-process-accounting-ide-sys).

- **Package and code reconciled.** Removed claims the code never met (a null-buffer probe, a changed-parent check, a reported size for every call, an exit-code buffer on Windows, every CI tier); the zombie behaviour is now stated from the xnu source (`PROC_PIDTBSDINFO` with `arg` 0 never looks up zombies).
- **macOS child listing.** Split into `list_children` (the call inside `with_errno`) and `child_count` (the decision). New unit test `a_failed_child_listing_is_an_error_and_an_empty_one_is_empty`: a real kernel refusal (`ENOMEM` for a buffer smaller than one pid) is `Failed(ENOMEM)`, a fresh childless child is `Ok(0)`, both after a stale `errno` was left. New test `an_ended_child_not_yet_reaped_reads_as_ended` (zombie).
- **Windows handles.** New `handle_count_is_stable_in_an_isolated_process`: a process of its own, 16,000 calls over four paths including real `OpenProcess` failures; counts printed. Figures from extended run 49700886506: baseline 95 handles and 95 after every round ([037 CI](#037-ci)).
- **Integration requirements kept mandatory:** identity checks after opening (Windows job membership, macOS start time).
- No operation added; `unsafe_check.py` passes; `ide-sys` clippy is clean for macOS, Windows and Linux targets (cross-checked locally); the macOS and Windows tests run in extended CI.

**Extended CI [49689703705](https://github.com/rowan-smith/Sorite/actions/runs/49689703705) on `9337cfc4`:** every test job passed on Linux, macOS and Windows. macOS: `a_failed_child_listing_is_an_error_and_an_empty_one_is_empty` and `an_ended_child_not_yet_reaped_reads_as_ended` passed; reads median 3.2 µs (p95 4.1 µs); controlled CPU 768.1 of 800 ms. Windows: `handle_count_is_stable_in_an_isolated_process` passed (its bounds: at most 16 handles above the baseline after each 4,000-call round, at most 4 growth from the first to the last round); open-and-read median 2.6 µs; controlled CPU 640.6 of 800 ms. The handle figures themselves were not printed: the advisory step kept only lines starting with `{`, and with tests running in parallel the figure followed another test's name on the same line. The step now matches the figure anywhere on the line (this change); the figures are recorded from the next extended run. One failure, infrastructure: Real toolchains (java), Maven Central answered 429 to the Gradle test's JUnit download.

### Owner decision (2026-12-16) {#036-decision}

Final approval of the completed 036 package. [ADR 0091](../adr/0091-credential-store.md) and [ADR 0092](../adr/0092-ai-adapter-isolation-and-workflows.md) are accepted, including their amendments. The remaining semantic context, configurable budgets, reviewed cross-language edits and the specification reconciliation are accepted. The task file `next-impl/phase-3/036-ai-expansion.md` is deleted with this record. Continue to 037.

Outstanding requirements carried forward (none of them is removed):

- **Linux perf on a capable runner** stays mandatory before final Phase 3 acceptance (039). Hosted runners refuse the provider's recording, which the capability-aware slices report as environment unavailable ([035 amendments](#035-amendments)).
- **Workspace-wide symbol resolution** (AI answer symbol links that resolve beyond open documents and the current index) moves to [P4-011](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-4/011-solution-wide-navigation.md) and [P4-033](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-4/033-repository-aware-ai-context.md); **advanced semantic cross-language refactoring** moves to [P4-014](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-4/014-refactoring-operations.md) and [P4-015](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-4/015-cross-language-relationships.md). Each package carries an amendment of 2026-12-16. 036 keeps only basic cross-language edits through multi-file reviewed proposals.
- **Out-of-process AI adapter host:** a separate architecture proposal, [ADR 0093](../adr/0093-out-of-process-ai-adapter-host.md) (proposed). Nothing is implemented and no external agent protocol is selected without approval; production adapters stay unavailable until then (ADR 0092 amendment 1).
- **macOS IPC fuzz timeout:** `ipc_fuzz::every_command_answers_malformed_and_hostile_payloads` timed out once (20 s for one request) on macOS in extended run 49671778867 and passed on the re-run ([#036-review-ci](#036-review-ci)). The re-run is not proof that it cannot recur. Recorded for investigation as backlog item P2-8 (owner: this queue; destination P4H-014 if it is not resolved in Phase 3).
- **E-06** stays approved in principle. Before its final approval: correct discrepancies between the [review package](../development/e06-review-package.md) and the implementation, strengthen the macOS child-enumeration error tests (failure versus a genuine empty list), strengthen the Windows handle-leak evidence, and keep process identity and job-membership checks as mandatory integration requirements. The independent soundness review is separate, and there is no product integration before explicit approval.

### Native integration evidence {#036-native}

Built by the native frontend thread on `claude/project-thread-i1tcbp` from the core APIs above (the core APIs alone do not make a native requirement complete):

| Requirement | Native commit |
|---|---|
| Credential store named in the run configuration editor | `a11ce5fe` |
| A locked or unanswering secret store (`CredentialBackend::Inaccessible`) shown as such | `8d324e59` |
| AI workflows open the native change preview | `3fd200fa` |
| AI budgets on the AI Assistance settings page, from the settings catalogue, with session spend | `7cb3ff3b` |
| AI answer links from `Ide::ai_answer_links`; `ai.explainDependencies` and `ai.explainArtifact` listed | `011c12bc` |
| Context menus and status items from the core command registry (AI status item included) | `e6706d00` |

The native branch merged this branch up to `473c2c44` (`2dc36130`). Its extended run [49674944051](https://github.com/rowan-smith/Sorite/actions/runs/49674944051) on `2dc36130` passed every test job on Linux, macOS and Windows, all 11 real-toolchain legs and the development builds of both frontends.

## 037: Hosted Git integration and outstanding P2 requirements {#037}

**Result:** done; accepted by the owner on 2026-12-16 with ADR 0094 (accepted with decisions) and every proposed deferral approved ([owner decision](#037-decision)). GitHub pull requests and GitLab merge requests are read and commented on through a hosting layer above the Git provider; the P2 audit is below with one P2 item implemented and the rest deferred with the owner's approval. The task file is deleted with the owner's decision. Design: [Hosted Git services](../architecture/hosted-git.md); decision: [ADR 0094](../adr/0094-hosted-git-services.md) (accepted with decisions).

**Commits:** `3d37f49d` (contract crate `ide-hosting`, GitHub and GitLab providers with hand-written fixtures), `48481a06` (core `hosting` subsystem, settings, commands, view, invalidation), `062c3a22` (V8 heap profiles, comment notifications), then this close-out.

### What was built {#037-built}

| Requirement | Where | Tests |
|---|---|---|
| Separate layer above the Git provider; registered providers | `ide-hosting` contract `sorite.vcs.hosting` 1.0 and registry; GitHub and GitLab in `extensions/version-control/{github,gitlab}`; remotes through the Git provider's `git.remote-urls` choices | `ide-hosting` unit tests (8: remotes, patches, paging, registry); core `a_second_provider_registers_through_the_contract` (synthetic provider; newer contract and duplicates refused) |
| Pull and merge request browsing; changed files and reviewable diffs | `Query::ChangeRequests`, `ChangeRequest`, `Files` (patches parsed into hunks with line numbers, cut at 20,000 lines); `hosting_compare_locally` opens the existing diff when both revisions are local | `github` (5) and `gitlab` (4) fixture tests; core `files_comments_and_checks_are_read_and_bounded`, `a_changed_file_is_compared_locally_without_fetching` |
| Review comments and status checks where supported | GitHub issue and review comments, check runs; GitLab notes (system notes skipped) and commit statuses; GitLab has no separate review-comment list (refused as unsupported) | as above |
| Explicitly authorised operations only; no implicit remote change | Comments only: prepared preview (method, URL, body), exact match, single use, signed in; no push, merge, close, approve or delete exists | core `a_comment_is_sent_only_as_described_and_confirmed_once`, `remotes_are_matched_locally_and_nothing_is_sent_until_asked`, `turned_off_nothing_is_detected_or_read` |
| Shared credential storage and outbound policy | Tokens in the credential store as `hosting/<host>`; every request through `ide-process` outbound (`Purpose::Hosting`); no redirects; 4 MiB answers; providers cannot set credential headers; instances `https` (loopback `http`) on one origin; errors redacted | core `reads_are_anonymous_until_signed_in_and_the_token_is_never_shown`, `only_known_instances_are_contacted_and_tokens_need_one` |
| Registered commands, views, invalidations, settings | View `changerequests`; commands `vcs.findHostedRepositories`, `vcs.showChangeRequests`, `vcs.signInToHost`, `vcs.signOutOfHost`, `vcs.commentOnChangeRequest`; `Invalidation::Hosting` (1.18); `hosting.enabled`, `hosting.instance`; outcomes through the notification service | `commands`, `presentation`, `access`, `subsystems`, `settings_catalogue` fixtures regenerated |
| Local API fixtures, no personal credentials | Hand-written JSON fixtures in each provider crate; core tests run a loopback server; the token is a made-up string; tests use the in-memory credential store | all of the above |
| Native integration in the version-control tool window | Pull/Merge Requests section of the native Version Control window on `claude/project-thread-i1tcbp` (`b496fc5`): detection, repository picker, sign in and out, filter, paged list, details, files with per-line comments, checks, comments, Compare Locally, a Send dialog showing the prepared method, URL and body (Cancel focused); the five commands and the view are in the native inventory (316 done) | native `change_requests_tests.rs` against a loopback server with the GitLab fixtures |

**Bounds:** 100 items per page, 20 pages, 64 KiB per comment, 4 reads in flight, 32 reads and 16 outcomes kept, 8 previews, 16 configured instances, 64 repositories.

**Limitations:** sign-in by pasted token only (ADR 0094 D1); GitLab "closed" excludes merged (D3); GitHub legacy commit statuses not read (D4); results last for the session; reads made before the credential store has loaded are refused with a reason (the native view opens the store and retries).

### P2 coverage matrix {#037-p2}

Every P2 requirement of the Phase 3 specification, and where it stands:

| Package | P2 requirement | State | Evidence or proposal |
|---|---|---|---|
| 019 | Native registers, bounded read-only memory, disassembly and mixed view | Done | [019](#019--advanced-shared-debugger), `registers_memory_and_disassembly_are_read_only_bounded_and_of_one_stop` |
| 019 | Hot reload and hot swap | Deferred, **owner approved 2026-12-11** | P4-026 ([019 decisions](#019--advanced-shared-debugger)) |
| 019 | Runtime exceptions and async stacks where supported | Done | exception breakpoints and async frames in 019 |
| 027 | Opt-in continuous testing (file events, debounce, selection, bounded scheduling, cancel; off by default) | Done (experimental) | [027](#027--coverage-and-opt-in-continuous-testing), `continuous_tests` |
| 031 | Runtime, heap and allocation profiles | **Partly done (037):** V8 sampling heap profiles (Node `--heap-prof`, DevTools allocation sampling) import into the Profiler with byte weights and are never compared with CPU profiles | `ide-profiling` `a_heap_profile_has_byte_weights_and_is_not_compared_with_cpu`, `malformed_and_empty_heap_profiles_are_refused` |
| 031 | GC, thread contention, counters | Proposed deferral | see below |
| 032 | .NET and JVM allocation, heap, GC, thread, counters | Proposed deferral | see below |
| 033 | Allocations, heap retention, native memory, threads | Partly done: Node heap profiles (above); threads as separate roots in speedscope captures ([033](#033--rust-cc-python-and-jsts-profiling)) | rest proposed for deferral |
| 035 | Optional minimap and customisable toolbar | Proposed deferral | see below |
| 037 | Hosted Git (this package) | Done in the core | [above](#037-built) |
| 038 | Distribution P2 options | In 038 | not started (stop at 037) |

### Deferrals (owner approved 2026-12-16) {#037-deferrals}

In priority order. None is removed; each destination package carries an amendment with requirements, dependencies and acceptance criteria.

| # | Item | Why not now | Depends on | Destination |
|---|---|---|---|---|
| 1 | Starting a profile that records allocations (Node `--heap-prof`, Python `memray`) from a run configuration | Needs a profile kind in run configurations and the profiling contract (a new contract minor) and its native editor | Run configuration editor (NF), profiling contract | P4-025 |
| 2 | JVM allocation and GC from Flight Recorder (`jdk.ObjectAllocationSample`, GC pauses) | The capture already records them, but reading them needs the same profile-kind choice and a GC timeline view | item 1 | P4-025 |
| 3 | .NET allocations, GC and counters (`dotnet-trace` GC providers, `dotnet-counters`, `dotnet-gcdump`) | New tools to supervise and new views | item 1; a counters view | P4-025 |
| 4 | Heap retention and snapshots (V8 heap snapshots, Java `hprof`, `.gcdump`) | Needs a retained-object graph viewer, large bounded parsers | P4-025 Memory Inspector | P4-025 |
| 5 | Native memory diagnostics (`heaptrack`, Valgrind `massif`) | Linux-only tools, separate formats | item 1 | P4-025 |
| 6 | Thread and contention views (JFR monitor events, per-thread samples) | Needs a timeline view in the native Profiler | P4-025 | P4-025 |
| 7 | Minimap (optional) | Native editor rendering and decoration budget; no hidden work allowed | ADR 0073 decorations, native editor | P4-023 |
| 8 | Customisable toolbar (optional) | Needs a toolbar contribution and layout persistence model | Unified UI toolbar | P4-023 |
| — | Hot reload and hot swap | Already approved (2026-12-11) | — | P4-026 |
| — | Hosted Git: OAuth sign-in, review submission, resolving threads | Owner decisions D1 and D2 of ADR 0094 | ADR 0094 | P4-032 (code evolution and history) or a new package |

### CI {#037-ci}

Local (Linux): `ide-hosting`, `ide-hosting-github`, `ide-hosting-gitlab`, `ide-profiling`, `ide-contracts`, `ide-process`, `ide-schemas` tests passed; `ide-core` tests `hosting` (8), `commands`, `presentation`, `access`, `subsystems`, `contracts`, `settings_catalogue`, `foundations`, `session`, `vcs_ops`, `settings_transfer` and the library tests passed; `ide-extensions` `source_layout` passed; workspace clippy with `-D warnings` clean; `cargo fmt` clean; `tools/ci` tests and the unsafe boundary check passed. Extended CI is recorded below once run.

**Extended [49696490218](https://github.com/rowan-smith/Sorite/actions/runs/49696490218) on `8588af63`:** every other job passed on Linux, macOS and Windows, including all real-toolchain legs. Three real failures, fixed in the next change:

- **WebView page list (3 OSes):** `src-tauri` `the_page_reads_the_core_list` still expected the views without `changerequests`. The list now has it (native only; the page never places it).
- **Windows, `hosting` `files_comments_and_checks_are_read_and_bounded`:** a cancelled read of a stalled answer stayed Loading for over 20 s, because a blocked socket read on Windows outlives the cancel until its timeout. `cancel_hosting_fetch` now settles the read as Cancelled at once after stopping the connection; the thread's late answer goes to a closed channel, and the outbound timeouts bound it (2 minutes at most).
- **E-06 Windows handle figures still not printed:** the isolated helper's own harness put the figure after "test name ... " on the same line, and the parent test kept only lines starting with `{`. The parent now takes the figure from wherever it starts. Windows open-and-read median 2.8 µs, controlled CPU 640.6 of 800 ms.

**Extended [49700886506](https://github.com/rowan-smith/Sorite/actions/runs/49700886506) on `cffec9d7`:** every job passed on Linux, macOS and Windows, including the WebView candidates, the Windows `hosting` tests and all real-toolchain legs. E-06 Windows handle figures: baseline 95 handles, 95 after each of four 4,000-call rounds (no growth); open-and-read median 2.9 µs.

### E-06 final approval (wrapper) {#e06-final-approval}

Owner decision of 2026-12-16 (Phase 3 037 final approval, item 3). The independent source review of the exact implementation in the [final review package](../development/e06-review-package.md) inspected all 18 `unsafe` blocks, the private `unsafe fn`, the safe public interface and the lint boundaries, and found no blocking memory-soundness issue. The corrected platform tests and the isolated Windows handle evidence ([#e06-corrections](#e06-corrections); 95 handles before and after 16,000 calls) are accepted. E-06 is **approved** under [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md), restricted to its modules and exact operation allowlist: no wider exception, no `unsafe` elsewhere, no further process access rights.

Recorded in: the [register](../development/unsafe-exceptions.md#e-06-read-only-process-accounting-ide-sys) and `unsafe-exceptions.toml` (status `approved`), the review package status, and the `ide-sys` crate documentation. `tools/ci/unsafe_check.py` now blocks dependants of an approved-in-principle entry only once that entry's code exists, so E-02 (approved in principle, not written) no longer blocks `ide-sys`; test `test_an_entry_without_code_does_not_block_its_crate`.

Integration into the resource monitor is validated separately, under the owner's conditions: [E-06 integration validation](#e06-integration). Physical-hardware performance evidence remains outstanding.

### E-06 integration validation (resource monitor) {#e06-integration}

Recorded separately from the [wrapper approval](#e06-final-approval). `ide-core` now depends on `ide-sys`; no `unsafe` outside its two modules, no new access rights. Each owner condition and its evidence:

| Condition | Implementation | Evidence |
|---|---|---|
| Windows job membership revalidated after opening | `windows_details` opens each member, re-queries the job, keeps only members the job still lists for the same tree serial (`confirmed_members`) | unit `only_members_the_job_still_lists_after_opening_are_read`; Windows `job_trees_are_attributed_with_windows_measures` |
| macOS identity and start time across listing and sampling | `walk_tree` counts a child only if its parent is the lister and it started no earlier; the reader checks start time before and after | unit `a_walk_counts_only_children_that_are_still_ours`; macOS `child_trees_are_attributed_with_macos_measures` |
| No unrelated processes | Only job members (Windows) or Sorite's descendants (macOS); everything else reported as changed | as above |
| Bounded sampling, none while hidden | Walk and opens bounded by the process limit; existing visibility rule | unit `a_walk_is_bounded_and_an_unreadable_root_reads_nothing`; `a_hidden_monitor_takes_no_samples` |
| Platform metric names, incomplete results | `MemoryMeasure::for_platform` (Windows private commit/working set, macOS footprint/RSS); unread or changed processes listed as limitations | platform tests assert measures and absence of PSS |
| No double CPU counting | Job CPU on the tree row only; member samples get memory only (`apply_member_memory`) | unit `member_memory_is_added_and_job_cpu_is_counted_once` |
| No raw handles or pointers | `Process` is an owned wrapper; core sees `ProcessUsage` and `Memory` values | `unsafe_check.py` boundary check |
| Regression tests on every platform | Linux unchanged tests, Windows and macOS integration tests above | Extended [49765747541](https://github.com/rowan-smith/Sorite/actions/runs/49765747541) on `2f4e19b2`: Rust jobs passed on Linux, Windows and macOS (E-06 unit and integration tests, `targets` fault tests, local-history comparison, startup) |

**CI finding, fixed:** extended [49750218933](https://github.com/rowan-smith/Sorite/actions/runs/49750218933) on Windows showed a total private commit although a terminal was unmeasured: once every job member was read, the sum covered every sample but not the terminal, which has no sample. Totals (memory and CPU) are now withheld whenever processes are missing from the samples: unmeasured terminals or unlisted trees on Windows, unreadable processes or child lists on macOS, or a walk cut at the process limit on any platform. The Windows test `job_trees_are_attributed_with_windows_measures` asserts it. The same run's macOS jobs were cancelled with the run, so macOS evidence comes from the next run.

Removed limitations: Sorite's own CPU on Windows, and the memory of a tree's other processes on Windows. Terminals on Windows remain unmeasured (their shells are not in a job). Physical-hardware performance evidence remains outstanding.

### Follow-ups requested by the native frontend thread (2026-12-16) {#037-followups}

- **Local history in the comparison tab (NF-028 audit):** `DiffSide::LocalCopy(id)` names a local history copy as a side of the ordinary comparison. It is checked on the owner thread to be a copy of the compared file (another file's copy is refused), read on the pool with the history reader's bounds, labelled "Copy from &lt;label&gt;", needs no repository and offers no actions. The WebView wire side `localCopy { id }` maps it; the generated contract was regenerated. Test `history::a_copy_is_compared_with_the_editor_and_the_disk`.
- **Windows `targets` failure (run 49744105375 on `i1tcbp`):** `a_lost_reply_is_reported_and_not_replayed` timed out. The fault was not aimed at an operation, and a folder listing still in flight on the slow runner took it ("listing a folder failed: the connection was lost"). The test target can now aim a fault at a reply kind (`drop_replies_of` / `fail_replies_of` with `ReplyKind`), and both fault tests aim at the save and the open. The race was in the test, not the product: a lost listing reply is reported the same way. Recorded as intermittent until it has passed on Windows CI.

### Owner decision (2026-12-16) {#037-decision}

The owner accepted the completed 037 package, the native integration and the extended CI evidence.

- **P2 deferrals approved:** allocation profiling, JVM and .NET GC, runtime counters, heap retention, native memory diagnostics, thread and contention profiling to [P4-025](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-4/025-profiling-maturity.md); optional minimap and customisable toolbar to [P4-023](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-4/023-advanced-editor-capabilities.md); hot reload and hot swap stay in [P4-026](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-4/026-debugging-maturity.md). Each package has a dated amendment with requirements, dependencies and acceptance criteria.
- **[ADR 0094](../adr/0094-hosted-git-services.md) accepted with decisions:** D1 personal access tokens for Phase 3, OAuth in Phase 4 after a separate authentication design; D2 review submission, approve, request changes and thread resolution in Phase 4 through single-use previews bound to repository, account, change request and revision (merge, close and push separately governed); D3 provider-neutral filters Open, Merged, Closed without merge, All; D4 legacy GitHub commit statuses and check runs, no polling. The follow-up is an amendment of [P4-032](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-yyz7ay/next-impl/phase-4/032-code-evolution-context.md).
- **E-06** received its final approval in the same decision (see [E-06 final approval](#e06-final-approval)).
- Next: 038 (distribution and first launch), stopping at its checkpoint before 039. Real Linux perf on a capable runner remains mandatory for final acceptance.

## 038: Distribution, branded splash and first launch {#038}

Started 2026-12-16 after the owner's 037 approval: "Prioritise Sorite branding, splash screen, development packaging, installation and launch reliability, third-party notices and reproducible build metadata." Nothing is published, tagged or signed, and the default frontend is unchanged. Decision record: [ADR 0097](../adr/0097-distribution-and-first-launch.md) (accepted with decisions).

### Built {#038-built}

| Requirement | Implementation | Evidence |
|---|---|---|
| Build identity (version, channel, commit, unsigned) | `ide_core::startup::build_info()`; CI builds with `SORITE_COMMIT` | `startup::build_identity_is_fixed_and_honest` |
| Splash: real stages, disable option, CLI precedence, skip when ready, no delay | `splash_decision` (CLI > `startup.splash` > on), `StartupTracker` (`current`, `splash_due` after 250 ms, never once interactive) | `the_command_line_wins_over_the_setting_over_the_default`, `stages_are_reported_as_they_run_and_the_splash_is_skipped_when_ready` |
| First visible frame and usable interaction measured separately | `StartupReport.first_visible_frame` / `usable` | same test; frontend figures pending |
| First launch: setup, toolchain guidance, config migration; choices are real settings | `Ide::first_launch` / `finish_first_launch`, `first_launch_detect_toolchains` (shared toolchain service, no downloads), catalogued keys | `first_launch_is_offered_once_with_real_settings_and_the_migration` |
| Branding: settings folder `sorite` | `ConfigPaths::discover`, one-time copy from `axiom` (staged, permissions kept, locks/caches/links skipped, old folder untouched) | `the_old_folder_is_copied_once_and_left_as_it_was` |
| Development packaging with architecture labels and SHA-256 | Both frontends' archives through `tools/packaging/devarchive.py`; `.sha256` beside each; CI `verify-dir` before upload | `tools/ci/test_devarchive.py` (4); local: two packagings of one binary gave the same SHA-256 (`.tar.gz` and `.zip`) |
| Install and launch reliability: identify what was unpacked | `sorite-web --version` (`-V`) prints product, version, channel, commit, platform and "unsigned" before any window, engine check or session; CI checks it on each dev-build target that can run | `args_tests::version_is_printed_without_starting_anything`; dev-build "Version check" step |
| Reproducible build metadata | `BUILD-INFO.json` `reproducibility` (commit time, toolchain file, rustc, cargo, RUSTFLAGS, lockfile digests); no packaging time | `verify` refuses an archive without lockfile digests |
| Third-party notices and redistribution | Notices of crates, npm packages and the 20 bundled schemas; native notices now drop first-party crates and fail outside `deny.toml` | `test_every_bundled_schema_is_in_the_notices` |
| Install, uninstall, limitations, release notes, packaging plan | [Installing a development build](../getting-started/installing.md), [Packaging and reproducible builds](../development/packaging.md) (draft notes for 0.1.0-alpha.1), [Startup and first launch](../architecture/startup-and-first-launch.md) | docs build |

**Native frontend (branch `i1tcbp`, ledger [NF-038](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-i1tcbp/docs/docs/roadmap/native-frontend-validation.md#nf-038)):** `2f9d728` `--version` (exits before any window, session or settings write); `f5feef3` splash with `--splash`/`--no-splash` and `--perf-startup` figures, drawn only when `splash_due` and work still runs after the first frame (reopened tabs), since the first frame is already the workbench; `744cef6` first launch, a dialog shown once the workbench is interactive (never in unattended runs) using the settings dialog's own fields, Done/Skip recorded, Escape records nothing, toolchains only on request, migration note. Screenshot `/mnt/project-files/unified-ui/038-first-launch-dark.png` (real app, Xvfb). `--perf-startup`, Linux Xvfb software rendering, 3 runs each: release first visible frame 92 to 105 ms, equal to usable; debug 117 to 129 ms (one cold-cache debug run 678 ms); splash not shown. VM figures, advisory; physical hardware still needed.

**Unified UI.** Splash and first launch are built once, natively, on the shared tokens with the Sorite mark and "Intelligence by design" (U3), by the native frontend thread on the core API above; first-launch choices are ordinary catalogued settings shown later in the settings dialog. The WebView workbench is not extended.

### CI {#038-ci}

Extended [49765747541](https://github.com/rowan-smith/Sorite/actions/runs/49765747541) on `2f4e19b2` (first attempt): Rust on Linux, Windows and macOS, the WebView candidates on all three, docs and every other real-toolchain leg passed. Two legs failed on external downloads, recorded as infrastructure failures, not passes: java (Maven plugin resolution from Maven Central) and cpp (HTTP 429 on a tool download). On re-run the cpp leg passed and the java leg failed again on Maven Central HTTP 429 (`Could not GET … junit-jupiter-5.11.4.pom … 429 Too Many Requests`): infrastructure, not a pass. Because the CI result stayed red, the dev builds (archive verification in CI and the WebView `--version` check) did not run; archive packaging and verification were checked locally only (two packagings of one binary gave the same SHA-256, `verify-dir` passed for both scripts). Earlier runs found two real defects, fixed before this one: a partial Windows memory total ([#e06-integration](#e06-integration)) and a stale macOS test expectation (`2f4e19b2`). The native frontend's run `49769656209` found a third, in a test: `capabilities::a_flood_from_a_background_caller_is_limited_and_the_person_is_not` timed out on macOS because three tests share the synthetic slow tool's release flag and one reset it while another waited; those tests now run one at a time. The run before (`49758662339`) was cancelled after another thread's schema failure (fixed in `402bd462`).

### Owner decisions needed {#038-decisions}

Version `0.1.0-alpha.1`; channels; native binary name `sorite`; installers, signing, notarisation, publishing and tags (ADR 0029); bundled tools (none proposed); opt-in update notifications and crash reporting (P2). See [ADR 0097](../adr/0097-distribution-and-first-launch.md#open-decisions).

### Not verified {#038-limitations}

- Binary reproducibility across independent builds (needs path remapping and a second builder; P4H-012).
- Packaging smoke on physical machines of each OS; CI runners only.
- Real Linux `perf` on a capable runner and physical-hardware performance remain mandatory for Phase 3 final acceptance.

### Owner decision (2026-12-16) {#038-decision}

The owner accepted the 038 implementation checkpoint and ADR 0097 with the decisions recorded in [ADR 0097](../adr/0097-distribution-and-first-launch.md#open-decisions), and approved closing 038 with a documented intermediate verification exception and proceeding into 039.

- **Verification exception:** the Maven Central HTTP 429 failure of the java leg is an intermediate infrastructure exception, **not a passed test**. Outstanding: re-run the java leg with the existing pinned dependencies and unchanged assertions; a successful extended run on the reconciled checkpoint revision; verification of all eight development archives (checksums, build metadata, notices, version and launch smoke tests).
- **Reproducibility:** archive reproducibility is verified locally (same SHA-256 from two packagings of one binary). Binary reproducibility across independent builds is **not** verified.
- **Carried into the 039 acceptance trace:** successful extended CI, development archive verification, physical-hardware performance, real Linux perf on a capable machine, cross-platform integration and correctness, security and resource lifecycle verification, and an independent requirements-to-evidence reconciliation. Phase 3 is not declared finally accepted while mandatory verification remains outstanding.
- Phase 4 scope unchanged. Stop after 039 for independent owner review: no Phase 4, no production frontend switch, no merge into main, no release.

## 039: Independent final acceptance {#039}

**State: done. **Phase 3 accepted by the owner on 2026-12-18.** Final engineering acceptance revision `29b47db9`, supported by the extended verification of `6890acc9` (run [50169233574](https://github.com/rowan-smith/Sorite/actions/runs/50169233574)), the [independent review](./phase-3-independent-review.md#final-sequence) and the corrective run [50190652552](https://github.com/rowan-smith/Sorite/actions/runs/50190652552). 039 closed; Phase 3 complete.**

- **CI:** extended run [49787961323](https://github.com/rowan-smith/Sorite/actions/runs/49787961323) on `2bbe6e47` passed completely. This includes the java leg that hit HTTP 429 at 038, run with the same pinned dependencies and assertions, and all eight dev builds. The 038 intermediate exception is resolved by this run.
- **New test:** `acceptance_real.rs`, one mixed multi-root workspace with the real tools (`tests-coverage` slice).
- **Matrices:** 16 stale language cells were corrected with evidence; a supporting-format matrix was added.
- **Perf on Linux:** the three perf tests pass on the development VM with `PERF_CAPABLE_REQUIRED=1`. Whether a VM satisfies the requirement is the owner's decision.
- **P2-8:** not reproduced; the test now names a command that gets no answer. Moved to P4H-014 by the owner, still unresolved.
- **Advisory comparison with 2.5H:** the WebView build starts 16–30% slower and uses about 24 MiB more in its main process on the VM; typing is unchanged.
- **Owner decision (2026-12-16, 13:06Z):** the report is accepted as the queue's completed acceptance submission, not as final Phase 3 acceptance. The VM counts as a capable Linux machine for functional perf verification only. P2-8 moves to P4H-014. An independent review thread performs the reconciliation. The regressions are recorded in P4H-001, P4H-004, P4H-007 and P4H-012. 039 stays open. See [Owner decisions](./phase-3-acceptance.md#decision).
- **Run 49798933166:** failed only on a fixture defect in `acceptance_real.rs` (no Git identity on the runner for a commit made through Sorite). The repository-local identity was fixed, and CI now sets `ACCEPTANCE_REAL_REQUIRED=1` ([details](./phase-3-acceptance.md#identity-fix)).
- **Run 49806670212** (`81b72e97`): every test job passed, `acceptance_real` included with all checks required. Only the Documentation build failed, on a language-extensions page (raw `<engine>` in MDX). A final extended run follows that thread's fix.
- **Run 49815167811** (`a2573ab5`, final reviewed revision): all 24 jobs passed on three platforms, including the Java leg, the Documentation build and `acceptance_real` with every check required. This is the green extended evidence Rowan asked for after the fixture fix. 039 stays open until independent reconciliation and the outstanding mandatory verification are complete.
- **Independent review corrections (owner decision 2026-12-16).** The review report was accepted with its findings; final acceptance not granted. Core corrections: `tests_real` required switch and the silent-skip audit (debug-adapter and Gradle legs were skipped in CI; now installed and required), ADR 0054 check over all 23 subsystems with listed allowances (P4-040 register SI-1 to SI-7), Java debugging claims corrected and the real session deferred to P4-026 (D2), Linux Secret Service leg against a real gnome-keyring. Details: [acceptance trace, review corrections](./phase-3-acceptance.md#review-decisions).
- **Reconciled acceptance revision `18d34f33`** (core plus the native frontend through i1tcbp `2afd884`). Runs: 49867035341 on `460bad61` (fixed: stale PATH-lookup exception, apt index), 49878130822 on `ec1374c8` (a real native defect, the comment dialog closing on a change-request re-read, fixed by the native thread), and 49898027119 on `18d34f33`: all 34 test and check jobs passed after the infrastructure failures of attempt 1 (Docker Hub 401, Maven Central 429, no macOS runner) were rerun unchanged. Dev archives: [acceptance trace](./phase-3-acceptance.md#archives).
- **Owner decision 2026-12-17:** mandatory owner-run and hardware checks deferred (not waived) to the end of Phase 5; native workbench becomes the default frontend, WebView as the browser and cloud version (switch recorded by the native queue). Outstanding table updated: [acceptance trace](./phase-3-acceptance.md#hardware-deferral).
- **Core follow-ups reported by the native thread (not changed before the final run):** `run_task_action_for` takes the first task of a kind, so Build picks the CMake ASan preset (refused until configured) and Test picks npm's plain `test` script instead of a structured test task. Eclipse JDT LS 1.64.0 on JDK 21 prints the JVM's incubator-module warning to stdout before the first LSP header, so the server is read as malformed (JDK 25, as in CI, works). Both go to the P4 toolchain and task packages for a fix.
- **Real tools on macOS and Windows (review MV-3):** run 50016253779 on `f01edb13` failed on test and job setup only; fixed in `56aa82d5` (tests and CI only). Run 50027591970 on `56aa82d5` passed on both systems on attempt 2 (attempt 1: no macOS runner; one Windows csharp-ls start timeout, recorded as intermittent). [Details](./phase-3-acceptance.md#mv-3). Closed, then reopened by the owner the same day: partial verification only.
- **Final sequence (owner decision 2026-12-17, 18:08Z):** MV-3 verified on CI (Windows C/C++ environment and predictions, LLVM 22.1.8 for Rust debugging); hard rename to Sorite; product documentation with 45 real screenshots and generated reference pages; history rewrite to the owner's identity; acceptance revision `6890acc9`, run 50169233574 green with all eight archives verified; independent review without blocker, corrections in `29b47db9` (run 50190652552 green).
- **Owner final acceptance (2026-12-18):** Phase 3 accepted with `29b47db9` as the final engineering acceptance revision; 039 closed; every carried requirement and deferral preserved ([Phase 4 handoff](./phase-4-handoff.md)).
