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
| 003 | Shared filesystem monitoring, exclusions and incremental search | Pending |
| 004 | Local history and extended document transactions | Pending |
| 005 | Versioned capability, schema and command contracts | Pending |
| 006 | Git repository discovery, status and ignore integration | Pending |
| 007 | Git diffs, editor decorations and granular staging | Pending |
| 008 | Git repository and branch operations | Pending |
| 009 | Git tree viewer, commit history and blame | Pending |
| 010 | Submodules, worktrees and three-way merge | Pending |
| 011 | Desktop shell, shared commands, editor groups and docking | Pending |
| 012 | Advanced semantic intelligence, refactoring and inspections | Pending |
| 013 | Supporting files, shared schemas and EditorConfig | Pending |
| 014 | Java bundled vertical slice | Pending |
| 015 | JavaScript and TypeScript bundled vertical slice | Pending |
| 016 | C and C++ bundled vertical slice | Pending |
| 017 | Rust, .NET and Python integration improvements | Pending |
| 018 | Persistent run/debug profiles and global execution toolbar | Pending |
| 019 | Advanced shared debugger | Pending |
| 020 | Predictive debugging across six ecosystems | Pending |
| 021 | Shared compiled artifact inspection and virtual documents | Pending |
| 022 | .NET IL viewer and C# decompiler | Pending |
| 023 | Java bytecode viewer and Java decompiler | Pending |
| 024 | Rust and C/C++ assembly, disassembly and IR | Pending |
| 025 | Python bytecode and generated JavaScript viewers | Pending |
| 026 | Shared test discovery and explorer | Pending |
| 027 | Coverage and opt-in continuous testing | Pending |
| 028 | Dependency discovery, manifest/lockfile navigation and graphs | Pending |
| 029 | Package management, version browsing and vulnerability information | Pending |
| 030 | IDE resource monitor and service controls | Pending |
| 031 | Shared profiling, flame graphs and benchmark infrastructure | Pending |
| 032 | .NET and JVM profiling | Pending |
| 033 | Rust, C/C++, Python and JS/TS profiling | Pending |
| 034 | HTTP development client and documentation viewer | Pending |
| 035 | Welcome, recent projects, context menus and desktop maturity | Pending |
| 036 | AI context, tools and workflow expansion | Pending |
| 037 | Hosted Git integration and outstanding advanced features | Pending |
| 038 | Distribution, branded splash and first launch | Pending |
| 039 | Independent final acceptance and advisory performance assessment | Pending |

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

## Final acceptance

Record per-language and supporting-file capability matrix, native platform results, functional/build/security checks, approved distribution decisions, advisory performance assessment relative to Phase 2.5H, and independent review. No hard performance gates.
