---
title: Phase 2 hardening
---

# Phase 2 hardening

:::note[Corrective pass before Phase 3]

A targeted source review of merged Phase 2 (`9cc2c89`) proposed twelve hardening tasks. Each entry below separates **confirmed** defects from **hypotheses** that did not reproduce and **accepted limitations**, and records the commands actually run. Findings came from static review, not reproduced exploits.

:::

| Task | Scope | Status |
|---|---|---|
| 001 | Workspace-safe file access | Done |
| 002 | Save publication and rollback integrity | Done (Windows residual documented) |
| 003 | Save, recovery and multi-window consistency | Done (live cross-window revocation documented as a limitation) |
| 004 | Workspace trust and nested projects | Done |
| 005 | AI context privacy and approval binding | Done |
| 006 | Bounded, cancellable agent and search work | Done (chat preparation still reads on the UI thread) |
| 007 | Process and terminal ownership | Done (macOS session sweep and Windows run in CI only) |
| 008 | Transactions and semantic revision correctness | Done |
| 009 | UI responsiveness and resource budgets | Done (several bounded UI-thread paths remain, listed) |
| 011 | Repository, CI and documentation hygiene | Done |

## Environment

Linux x86_64 container (4 CPUs), Rust 1.97.0, running as root (permission-denied cases cannot be exercised). macOS and Windows are covered by CI only.

## 001 — Workspace-safe file access

**Findings.**

- *Confirmed (check/use gap).* AI attachments canonicalised a path, then reopened it by path; agent listing and search, and Find in Files, enumerated entries and later opened them by path. A parent folder swapped for a link between the check and the open would have been followed. Not demonstrated as an exploit; closed by construction.
- *Confirmed.* Agent listing collected each whole folder and sorted it before checking its limit, and counted only entries, not depth; the deadline was checked only between files.
- *Confirmed.* AI edit plans read closed files with an unbounded `read_to_string`; debugger source hashing and prediction read by path without the no-link reader.

**Change.** One shared reader, `ide-core/src/workspace_fs.rs` (see [workspace-anchored reads](../architecture/security.md#workspace-anchored-reads)): lexical resolution under the root, every component opened relative to its parent handle on Unix (`openat`, `O_NOFOLLOW`), regular files only, at most the limit in bytes actually read, change-during-read refusal, and a traversal bounded by entries visited, depth and per-folder entries with per-entry cancellation. Used by AI file context, agent `read_range`/`list_files`/`search_text`, AI edit plans and Find in Files/quick open. Debugger hashing and prediction now use the existing bounded, no-link single-file reader. No `unsafe` and no new dependency.

**Behaviour change.** Links are no longer followed for shared or searched content even when they point inside the folder (previously an inside-pointing link was resolved and shared). Fail-closed and consistent with search, which already skipped links.

**Inventory (unchanged, local use only).** Provider discovery in `ide-languages` (manifests, SDK and virtual-environment probes) and toolchain detection read project files to configure local tools; they are not shared. Recovery, configuration and trust stores live in the user config directory (task 003). Answer links in the AI panel only check that a file exists.

**Tests.** `workspace_fs` unit tests use deterministic stage hooks: parent swapped for a link before each component, before and after the final open; final file swapped for a link or a FIFO after the check; growth past and within the limit after the size check; links and FIFOs; cancellation; traversal never entering a folder swapped for a link after listing; entry, depth and per-folder bounds on a 200-empty-folder tree and a 40-level empty chain. Integration tests add linked-parent and inside-pointing link refusals for attachments, agent read/list/search with a synthetic outside canary.

| Command | Result |
|---|---|
| `cargo test -p ide-core` | all pass (68 unit incl. 9 new; integration suites unchanged and passing) |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| `cargo test -p axiom-desktop` | 22 passed, 4 ignored (real-tool acceptance) |
| `npm run build` (docs) | success |

**Residual risks.** Outside Unix, parent folders are checked by path before the open and after the read; a swap undone in between is not detected (no safe handle-relative open in `std`, and the workspace forbids `unsafe`). A hard link inside the folder to an outside file is read like any file. Cancellation cannot interrupt a blocked kernel call.

## 002 — Save publication and rollback integrity

**Findings.**

- *Confirmed, reproduced.* On a conflict the Linux exchange path swapped back unconditionally, and the temporary file's drop deleted by name. A writer that replaced our just-published file before the rollback had its version moved to the temporary name and deleted. Reproduced deterministically with a hook (`third_version_written_during_rollback_is_never_deleted`); with the new protocol both other versions survive.
- *Confirmed.* Parent checks were path-based; temporary-file creation, exchange and removal all went through paths.
- *Confirmed (portable path).* `publish_rename` compared metadata only (on Windows: length and modification time), not content.
- *Reviewed, unchanged.* Owner/group preservation fails closed; new files are never clobbered. Directory `fsync` failures after publishing are logged only (the content is already in place).

**Change.** `fsio::save_checked` follows the protocol in [ADR 0010](../adr/0010-safe-document-persistence.md#publication-protocol-hardening-002): on Unix the parent folder is opened once and every create/link/exchange/remove is relative to it; the folder path is re-verified before publishing; exchange is used on Linux and macOS; files are only removed after an identity check, and our own copy only while it still holds our bytes; anything else is kept and its location reported as a save error (the document stays dirty). The portable path re-reads and compares content before renaming. The temporary suffix is now `.sorite-save` (transient; nothing reads it).

**Tests (new, deterministic stage hooks).** Third version during rollback; in-place write into our copy after rollback; normal rollback leaves only the other version; in-place write into the published file after the exchange is kept and detected; folder replaced by a link before publish writes nowhere and removes the temporary file; same size and timestamp, different content, is a conflict. Existing save, permission, link and no-clobber tests unchanged and passing.

| Command | Result |
|---|---|
| `cargo test -p ide-core --lib fsio` | 26 passed (6 new) |
| `cargo test -p ide-core` | all pass |
| `cargo clippy -p ide-core --all-targets --locked -- -D warnings` | clean |

**Not tested here.** Owner/permission failures (container runs as root); exchange-back failure; filesystems without exchange (portable path exercised only by review and by CI platforms without `renameat2`); macOS `RENAME_SWAP` and Windows run in CI only.

**Residual risks.** Windows and other non-exchange paths: a writer racing the final rename can still lose its change, and file identity is not compared (no stable file ID or handle-relative rename in safe stable Rust). Saves split hard links and do not copy ACLs or extended attributes. A kept conflict copy is a hidden file next to the target.

## 003 — Save, recovery and multi-window consistency

**Findings.**

- *Confirmed.* Recovery wrote text and metadata as two separate atomic files; a crash in between paired new text with old metadata.
- *Confirmed (race by construction).* Writes and removals of one key went to a multi-worker pool independently; a removal could finish before an earlier write, which then resurrected discarded text. A queue-overload removal ran synchronously while a write might still be running. Tracked revisions were marked at submission, so a failed write was never retried and only logged.
- *Confirmed.* Named-document keys were derived from workspace and path only, shared between instances: one window's discard deleted the other window's only copy, and a running window's copy was offered to another window as "recoverable".
- *Confirmed, reproduced.* Trust store last-writer-wins: instance B, still holding a grant in memory, re-granted a folder instance A had revoked when B saved an unrelated decision (`another_instances_revocation_is_never_undone`).
- *Confirmed.* A synchronous Save/Save As/Overwrite while a background save was running could publish out of order; renaming or deleting a file with a save in flight let the save recreate it at the old path.
- *Reviewed.* Reads of recovery files were unbounded and followed links; pruning had no byte bound.

**Change.** Single-record recovery format 2 with text length and hash (legacy format read and removed); per-record job serialisation with completion tracking (`queued`/`committed` revision, warning once, retry); per-instance ownership with `<session>.lock` liveness (OS lock released on exit or crash); byte-bounded store and own-session budget with a warning; bounded, no-link reads. Trust store grant/deny re-read and merge under `trust.lock`, never undoing a denial in effect, and refresh on folder open. Sync save paths return `SaveError::InProgress` and file operations `FileOpError::Saving` while a background save runs. `Ide::abandon_for_tests` simulates a crash (lock released as the OS would).

**Tests.** Discard right after a write, 20 rounds on 4 workers, never leaves a record; two instances keep separate copies, a running instance's copy is not offered, one's discard leaves the other's; failed write reported and retried; damaged record refused, legacy record recovered and removed; byte limit warns and keeps nothing new; save in flight refuses sync save, rename and delete, then rename succeeds; two trust stores never re-grant a revocation; an unsaved denial survives a later grant. Existing recovery tests adapted to one record per copy (a test-only change of file count, not of assertions about content).

| Command | Result |
|---|---|
| `cargo test -p ide-core --test files` | 14 passed (6 new) |
| `cargo test -p ide-core --lib trust` | 9 passed (2 new) |
| `cargo test -p ide-core`, `cargo test -p axiom-desktop` | all pass (desktop crash-recovery UI test updated to the record format) |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |

**Limitations.** Revocation in one window does not stop services already running in another window on the same folder until that window's next trust change or folder open (no file watcher; Phase 3 candidate). Settings and AI history remain last-writer-wins. Listing the store on folder open still runs on the UI thread, bounded by 4 096 entries and 64 KiB per record. Queued snapshots are rope clones sharing structure with the live document; at most one is in flight per document and they are not counted in the save-byte budget.

## 004 — Workspace trust and nested projects

**Findings.**

- *Confirmed, reproduced.* With a trusted parent open and an explicitly restricted child, every execution path (language-server attach, tasks, debugger, terminal) authorised against the root only. A task with `cwd = child`, a terminal at the root and a root-level language server all started. AI sharing likewise ignored a child's sharing denial for attachments, open documents, aggregate context and agent listing and search.
- *Confirmed.* A task configured through an alias (a link in a trusted sibling leading to the restricted child) resolves to the child only at launch.
- *Reviewed, already correct.* Revocation of the open root cancels services, tasks, debug sessions and agent tools through the permission epoch; stale approvals fail `is_authorized` after revoke/regrant or a workspace switch. Project discovery and toolchain probes read files only and start nothing.

**Change.** `TrustStore::scope_check` / `ScopeCheck` (`allows_path`, `allows_scope`) and `Ide::authorize_scope`, used where work starts or content is shared: language-server root and document folder; task project or folder when queued and resolved folder and program at launch (on the launch thread); debugger launch and adapter folders and program; terminal root; and a central `share_path` for every path-bearing AI context, aggregates, agent listing/search, locations and edit plans. Task result snapshots now carry their working folder for the sharing check. Semantics, consent model and limits are recorded in [ADR 0011](../adr/0011-trust-decisions-and-permission-epochs.md#scope-checks-hardening-004).

**Behaviour changes.** A trusted folder with a restricted subfolder no longer starts root-level servers, tasks or terminals (fail closed, with an explanatory message). Open documents outside the open folder are no longer shared with AI (they have no sharing decision).

**Tests.** New `crates/ide-core/tests/nested_trust.rs` (fast tier): parent grant/child deny (sibling allowed; child and root scopes refused; tasks refused before queueing; terminal refused; no language server spawned, with a control test proving the same setup does spawn one); alias of the child refused at launch; parent deny/child grant runs nothing from the parent but the child's grant applies when it is opened; child with sharing off never shared via attachment, open document, agent listing or search (synthetic canary).

| Command | Result |
|---|---|
| `cargo test -p ide-core --test nested_trust` | 5 passed |
| `cargo test -p ide-core`, `cargo test -p axiom-desktop` | all pass |
| `python3 tools/ci/selection.py check-tiers`, `pytest tools/ci/test_selection.py` | classified; 26 passed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |

**Limitations.** Revoking a nested folder's decision is only possible by opening it (the UI changes decisions for the open folder); the check applies from the next start. A tool started legitimately at an allowed scope may still read files outside it (no sandbox). Debug and launch folders outside the workspace are not scope-checked (they carry no decision).

## 005 — AI context privacy and approval binding

**Findings.**

- *Confirmed, reproduced.* Agent tool results (file reads, search hits, task output, debugger values) reached the model without redaction; only chat and inline context went through the redactor (`tool_output_is_redacted_before_the_model_sees_it` failed before the change).
- *Confirmed.* A `Prepared` request's public `request`, `body` and `operations` could be changed after its preview was built. Send checked the route, scope and sources, but not that the message list still matched the previewed body; the provider serializes `request`, so a changed message would have been sent unpreviewed.
- *Confirmed.* Built-in ignored folders were matched case-sensitively (`Target/`, `.GIT/` were shared), and there was no way for a user to exclude paths.
- *Confirmed.* The redactor missed typed declarations such as `const PASSWORD: &str = "…"` (found by the new wire test).
- *Reviewed, already correct.* Endpoint validation and redirects (`max_redirects(0)`, URL credentials refused, plain HTTP only on loopback), keys only in the provider header and redacted from `Debug`; no request or response bodies in logs or error messages; disabled AI, sharing revocation and provider change refuse a prepared request; retries resend the previewed bytes; history is redacted before it is stored; debugger snapshots are bound to the suspend generation and agent task approvals to configuration fingerprint and epoch.

**Change.** One outbound path policy in the core (`share_path` / `Ide::ai_exclusion`): nearest sharing decision, built-in list and new `[ai] exclude` patterns, checked by name before anything is opened, used by every AI context, agent tool and edit plan. Folder names compare case-insensitively. Agent tool output is bounded, redacted, then bounded again, and the audit records the count. `Prepared` carries a private seal (body, provider kind, endpoint, model, generation, scope, operations, files) checked in `send`, `send_granted` and `dispatch`, together with a re-serialization of the request against the previewed body. The redactor handles typed declarations.

**Tests.** New `crates/ide-core/tests/ai_privacy.rs` (fast tier) against a loopback HTTP fixture with the production client: the captured body equals the preview byte for byte and contains no synthetic secret from a selection or attached file, and no `Authorization` header is sent without a key; built-in, user-excluded (any case), build-folder and nested-restricted files never reach the wire; a changed body, message, operation list or model is refused with no connection; disabled AI, a provider change and revoked sharing send nothing. Agent tools honour exclusions for list, search and read. Unit tests for exclusion patterns, case-insensitive folders and typed-declaration redaction.

| Command | Result |
|---|---|
| `cargo test -p ide-core --test ai_privacy` | 4 passed (new) |
| `cargo test -p ide-core --test ai_tools` | 6 passed (1 new) |
| `cargo test -p ide-ai` | all pass (agent: 1 new; context unit: 3 new) |
| `cargo test -p ide-core`, `cargo test -p axiom-desktop` | all pass |
| `python3 tools/ci/selection.py check-tiers` | classified |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |

**Limitations.** Redaction is a heuristic and is documented as such. `.gitignore` is not read (version control is Phase 3); `Ide::ai_exclusion` is the integration point. Exclusions are global settings, not per folder. The seal protects against in-process changes to a prepared request; it is not a cryptographic signature. Hosted-provider smoke tests remain opt-in with the user's own credentials; CI contacts no hosted service.

## 006 — Bounded, cancellable agent and search work

**Findings.**

- *Confirmed.* Agent `list_files` and `search_text` ran synchronously inside `ToolHost::start_tool`, which the desktop calls from the agent's UI tick: a large or slow folder stalled the editor for up to the tool's 10–20 s deadline. The search walked first (collecting up to 5 000 paths) and only then read files; the time check came between files.
- *Confirmed, reproduced.* The shared walk opened every subfolder of a folder as soon as it was listed and kept those handles on its stack: 400 sibling folders meant 405 open handles at once (`pending_folders_hold_no_handles` failed with "405 open, baseline 5"). A wide tree could exhaust file descriptors.
- *Confirmed.* Find in Files, quick open and project discovery shared the two file-work workers with opens and saves, so two long scans could delay saving.
- *Confirmed.* Document context copied the whole document to take a window of lines, and an open document attached as a file was copied whole regardless of size.
- *Reviewed, already bounded.* Find in Files checks cancellation per entry and every 256 lines (matching or not), with entry, file, depth, per-file and match limits; there was no total-bytes bound (added).

**Change.** A dedicated one-worker **scan pool** in the background executor (`BackgroundLimits::scan_workers`) runs Find in Files, the quick-open listing, discovery and agent scans; opens and saves keep their own workers. Agent listing and search become `ScanJob`s: everything is captured up front (folder, explorer exclusions, the sharing `ScopeCheck`, `[ai] exclude`, rope snapshots of open documents), the worker streams name-ordered output during the walk (no collect-then-sort), and results come back through `poll_tool`, tagged with the permission epoch. Permission changes and folder switches cancel pending scans and report them as stale; `cancel_tool` drops them. The walk opens pending folders lazily from a shared parent handle. Limits: 50 000 entries, depth 32, 5 000 files, 256 KiB per file, 32 MiB per search, 200-character previews, item/output/time limits per tool. Find in Files gains a 512 MiB total-read limit. Document windows are copied from the rope range; an open document over 256 KiB is refused as an attachment, like a file on disk.

**Tests.** New `crates/ide-core/tests/agent_scans.rs` (fast tier): deep empty tree past the depth limit and a 200 KB single line (bounded preview and output); open documents searched as edited; with the scan worker held, an open, an edit and a save all complete well before it frees, and cancelling the pending search delivers nothing; revoking sharing or switching folders makes a pending scan stale and later results are discarded. Unit test for walk handles (Linux). Existing agent-tool tests now wait for the pending scan (harness change only; assertions unchanged).

| Command | Result |
|---|---|
| `cargo test -p ide-core --test agent_scans` | 4 passed (new) |
| `cargo test -p ide-core --lib workspace_fs` | 10 passed (1 new; fails before the change) |
| `cargo test --no-fail-fast -p ide-core -p ide-ai -p axiom-desktop` | all pass |
| `cargo clippy --workspace --all-targets -- -D warnings`, `selection.py check-tiers` | clean; classified |

**Advisory measurement** (`cargo run --release -p axiom-perf -- --iterations 10`, this container, generated sample workspace; not a gate): agent `list_files` median 1.0 ms, no-match `search_text` median 22.3 ms, process RSS 71 MiB afterwards.

**Limitations.** Chat context preparation and the agent's `read_range` still read their (one, ≤ 256 KiB) file on the UI thread through the anchored reader; a stalled network share can block that single read. Moving `AiHost` reads to the pool needs an asynchronous host interface and is left for review. A cancelled scan stuck in a kernel call holds the only scan worker until the call returns; later scans queue behind it (bounded by the shared in-flight cap). Symbol context still parses the whole document (bounded by the syntax size limit).

## 007 — Process and terminal ownership

**Findings.**

- *Confirmed, reproduced.* Closing a terminal sent `SIGHUP` to the shell's pid only (`portable-pty`'s killer), outside the supervisor. A background job that ignores the hang-up, and its child, outlived the terminal (`closing_removes_background_jobs_that_ignore_the_hangup` failed before the change), as did a `nohup` job after a plain `exit` (`a_normal_exit_removes_leftover_jobs`). A shell that trapped `SIGHUP` was not killed at all.
- *Confirmed, reproduced.* A terminal closed while its program was not reading input left its writer thread blocked forever: five stranded `terminal-write` threads after ten open/close rounds (`noisy_or_blocked_terminals_close_and_leave_no_threads`).
- *Confirmed.* A terminal whose start-up failed after the shell was spawned (reader, writer or thread creation) returned an error and left the shell running.
- *Confirmed (by inspection).* When `waitid` failed for a supervised root, the supervisor still killed the process group and kept accepting kills, so a reused group id could have been signalled.
- *Reviewed.* Windows: job assignment after spawn leaves a small escape window; a suspended start needs `unsafe` Win32 calls, which the repository forbids. Environment: tasks and adapters drop secret-named variables, servers get an allowlist, explicit overrides pass as given; terminals inherit everything (documented as the user's own surface). Process-memory accounting walks descendants of the IDE, which now include every terminal process until it is removed. Exit reports are produced once by the monitor; language-service and task results carry generations.

**Change.** `ide_process::session::SessionTree` and `Reaped`: own a session started by someone else, signal only while the leader is unreaped, and on the wait thread wait with `waitid(WNOWAIT)`, remove the rest of the session (Linux: `/proc` scan, pid re-checked with its start time after `pidfd_open`, signalled through the pidfd; other Unix: the leader's group; Windows: kill-on-close job), then reap. `Terminal` uses it: kill is one group signal on the caller's thread, the sweep runs on the wait thread, adoption failure fails closed, later start-up failures kill the shell, and input still pending after the session is gone is discarded from the slave device so the writer returns. Supervisor: no group signal after a failed `waitid`, and the blocking wait then runs without the state lock.

**Tests.** `crates/ide-terminal/tests/pty.rs` (Linux, real shell): background job and grandchild ignoring `SIGHUP` removed on close while an unrelated process survives; `nohup` leftover removed after a normal exit; noisy (`yes`) and input-blocked terminals, open/close ten times, end and leave no threads. All three fail on the previous code. Tests in that file now run one at a time.

| Command | Result |
|---|---|
| `cargo test -p ide-terminal -p ide-process` | all pass (3 new) |
| `cargo test -p ide-core`, `cargo test -p axiom-desktop` | all pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |

**Limitations.** macOS/BSD terminals: background jobs in other process groups that ignore the hang-up survive (no safe session enumeration without `/proc`). Windows terminal and session code is type-checked here (`cargo clippy --target x86_64-pc-windows-gnu -p ide-process -p ide-terminal --all-targets`, clean after fixing one Unix-only field) but not run; extended CI runs it. Daemons that start their own session, and Windows processes that break away from the job, escape. Tasks remain group-owned, not session-owned (`setsid` needs `unsafe` or an unstable API). No process is sandboxed.

## 008 — Transactions and semantic revision correctness

**Findings.**

- *Confirmed, reproduced.* A language-server edit to a closed file has no version or expected text. The review previewed it against the file on disk, and Apply re-read the file and applied the same offsets to whatever was there: a file rewritten by another program during the review, or opened and edited in the editor, was edited in the wrong place (`a_target_changed_after_review_is_refused`).
- *Confirmed.* No bound on files, edits or inserted text per proposal, or on closed-file bytes loaded to plan one.
- *Reviewed, already correct.* Overlaps, duplicate targets (also through links and canonical aliases), invalid and split-surrogate UTF-16 positions, outside paths and links, stale revisions with rebase only on expected text, partial acceptance re-running preflight, all-or-nothing in-memory apply, journal undo refusing after later edits, per-file save reporting. Semantic requests carry revision and caret tickets (`crates/ide-core/tests/semantics.rs`: late completion lists dropped after caret moves, tool locations stale after edits); server commands from completions and code actions are never run.

**Change.** `FilePreview::basis` and `Ide::apply_reviewed`, used by the desktop review dialog. Proposal limits (`MAX_PROPOSAL_FILES`, `_EDITS`, `_TEXT_BYTES`, `_LOADED_BYTES`) refuse oversize proposals before reading. ADR 0016 amended.

**Tests.** `crates/ide-core/tests/transactions.rs`: closed file changed on disk during review refused with nothing opened; opened-and-edited during review refused; a fresh, partially accepted review applies exactly what it showed; oversize edits or text refused with the document untouched; a split surrogate and a link alias each reject the whole proposal.

| Command | Result |
|---|---|
| `cargo test -p ide-core --test transactions` | 12 passed (3 new) |
| `cargo test -p ide-core`, `cargo test -p axiom-desktop` | all pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |

**Limitations.** Planning still reads closed targets on the UI thread (bounded by the limits); offloading needs an asynchronous review step. Proposals built without a review (inline suggestion accept, find-bar replace-all) use `apply_proposal`, which binds through revisions and expected text instead.

## 009 — UI responsiveness and resource budgets

**Findings.**

- *Confirmed.* `SymbolAt` (AI "Explain Symbol" and symbol attachments) copied the whole document and built a fresh parser and tree on the caller's thread for any document under the 1 MiB syntax limit.
- *Confirmed.* Background byte accounting covered saves only. Recovery writes held their text uncounted, and opens, reloads and change probes had no aggregate limit: up to 64 finished documents could wait in the result queue at once.
- *Confirmed, reproduced.* `axiom README.md` (a bare relative file name) logged "cannot open : no longer exists" and opened nothing: the project-root lookup took the parent of `README.md`, the empty path. Found while running the idle benchmark (`root_lookup_resolves_a_bare_relative_name` fails before the change).
- *Reviewed, already in place.* Stale results are dropped by ticket (open, reload, definition, diagnostics, workspace switch: `tests/async_core.rs`); the calling thread never waits on slow file work; keystroke reparse is incremental on the syntax worker with a per-keystroke budget; the idle window stops drawing after start-up; terminal snapshots, language-server inboxes and AI streams were bounded in Phase 2 and tasks 006–007.

**Change.** `BackgroundLimits::max_read_bytes` (512 MiB): opens and reloads reserve their read limit, probes the size they expect, until the result is taken; recovery writes now count against the save-byte budget; over-budget reads are refused with `Busy::ReadBytes` ("try again shortly"), with one oversize job allowed when nothing else holds the budget, as for saves. `Ide::background_bytes` exposes both totals. `SymbolAt` parses only documents up to 256 KiB; larger ones share the ten lines either side of the caret, read from the rope without copying the document. The project-root lookup resolves relative names against the current directory first.

**Not changed (decision).** `apps/desktop/src/app.rs` was not split: the review found no dependency or state boundary that a controller extraction would simplify without moving most of the state with it, and the spec forbids abstraction for its own sake.

**Tests.** `tests/async_core.rs::background_reads_and_writes_are_bounded_by_bytes`: with workers held, a second large open is refused, the budget is released once results are taken, and save plus recovery text is counted. `tests/ai.rs`: a 400 KB document's symbol context is the 21-line caret window. `ide-languages` provider test for the bare relative name.

| Command | Result |
|---|---|
| `cargo test -p ide-core --test async_core` | 9 passed (1 new) |
| `cargo test -p ide-core --test ai`, `cargo test -p ide-languages` | all pass |
| `cargo test -p ide-core`, `cargo test -p axiom-desktop` | all pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |

**Advisory benchmarks** (release build, this container, 4 vCPUs, Linux 6.18, Xvfb + llvmpipe; recorded in [Performance](../performance.md#hardening-spot-check-2026-12-06)): desktop first frame 463.5 ms on the first run and 89.5–114.3 ms warm (n = 5), UI built 58–80 ms; idle RSS 122–127 MiB with a file open and no repaints after start-up; `axiom-perf --iterations 30` agent listing 0.96 ms and no-match search 22.6 ms median, 900 KB open 2.3 ms (parse on the worker) and reparse 5.7 ms, fake server activation 3.7 ms. Core RSS rises once by about 48 MiB after the first agent scan and stays flat from 3 to 90 iterations (not a leak; allocator arena of the scan thread suspected, not verified). Binaries 131.5 MB (`axiom`) and 60.9 MB (`axiom-perf`) with debug info. No Phase 2 release baseline was re-run in this container, so the comparison with the [Phase 2 numbers](../performance.md) is across machines of the same kind. Input-to-render latency, PSS after language-server shutdown with real servers, and macOS/Windows were not measured here.

**Limitations.** Still on the UI thread, bounded: AI context preparation and `read_range` (one file, ≤ 256 KiB), transaction preview of closed targets (proposal limits, task 008), recovery listing on folder open (4 096 entries, 64 KiB each), `SymbolAt` parse up to 256 KiB. Moving them needs asynchronous host and review steps, a design change left for review. Undo history is bounded per document by count, not bytes.

## 011 — Repository, CI and documentation hygiene

**Findings.**

- *Confirmed.* Three Python bytecode files under `tools/ci/__pycache__/` were tracked, and running the selector tests rewrote them, leaving the tree dirty. No other build output is tracked (checked for `bin/`, `obj/`, `target/`, `node_modules/`, logs, `.env`). Secret-pattern matches in the tree are synthetic test inputs for the redactor.
- *Confirmed.* User-visible text still said "Axiom" (dialogs, notices, tool guidance, the label on predictions sent to an AI provider, the debug adapter's display name, most guides) while the window title, README and site say Sorite.
- *Confirmed, and a CI gap found here.* The selector's own unit test still expected the dependants of `ide-process` without `ide-terminal` (a dependency added in task 007), so the **Plan** job failed on the pushes of `fccd47d`, `a78d878` and `d57dadd`. CI result reported those runs as **failed**, not passing, so the policy held, but tests did not run on those pushes; the extended run below covers them.
- *Confirmed.* `limitations.md` still said the initial parse runs on the UI thread, which stopped being true in Phase 2 (syntax worker); `performance.md` said it was not re-measured.
- *Reviewed, as intended.* CI result treats cancelled and failed jobs as failures and skipped as not applicable; superseded runs are cancelled except on `main`; docs-only and `next-impl/` changes select only the docs build or nothing; no job measures performance.

**Change.** Bytecode untracked and ignored (`__pycache__/`, `*.py[cod]`, fixture `bin/` and `obj/`). User-facing text says Sorite; stored and wire identifiers (binary, config directory and `AXIOM_CONFIG_DIR`, extension, provider and AI tool ids, client ids) are unchanged and listed with the migration rule in [Names and identifiers](../development/naming.md). Selector test updated. Limitations and performance pages corrected (one bounded parse stays on the UI thread: AI symbol context up to 256 KiB). Terminal limitation narrowed to non-Linux Unix after task 007.

| Command | Result |
|---|---|
| `python3 -m unittest discover -s tools/ci`, `selection.py check-tiers` | pass (failed before the test fix) |
| `cargo test --workspace --no-fail-fast` | all pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `npm run build` (docs) | success, no broken links |
| `git status` after the above | clean apart from the change itself |

**Limitations.** Internal identifiers keep the old name by decision; renaming them needs the migration described on the naming page.

