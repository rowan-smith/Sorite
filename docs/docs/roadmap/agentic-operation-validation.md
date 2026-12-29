---
title: Agentic operation validation
sidebar_label: Agentic operation validation
---

# Agentic operation validation

:::info[Accepted 2026-12-26]

Evidence for the [agentic operation queue](./agentic-operation.md) (`/next-impl/agentic/`, AG-001 to AG-019). A package is marked done only with the evidence in its section below; the older sections say what was true when they were written. Performance figures are advisory and never a CI, merge or release gate (AGENTS.md). Agentic debugging has been available in normal sessions on verified Linux and Windows configurations since 2026-12-22; macOS refuses every agent operation. The whole queue is traced in [AG-019](#ag-019).

:::

## Status

| Package | Title | Status |
|---|---|---|
| AG-001 | Reconcile the baseline | Done ([below](#ag-001)) |
| AG-002 | Ownership tags and session-addressed debugger operations | Done ([below](#ag-002)) |
| AG-003 | Agent session subsystem and charter contract | Done ([below](#ag-003)) |
| AG-004 | Access integration: charter rule and agent operation descriptors | Done ([below](#ag-004)) |
| AG-005 | Interruption, takeover, revocation and cleanup engine | Done ([below](#ag-005)) |
| AG-006 | Checkpoint A: owner review and access policy (STOP) | Accepted 2026-12-18 ([below](#ag-006)) |
| AG-007 | Launch approved configurations and agent breakpoints | Done ([below](#ag-007)) |
| AG-008 | Execution control, negotiated inspection and read-only observation | Done ([below](#ag-008)) |
| AG-009 | Evidence model, prediction comparison, diagnosis and verification | Done ([below](#ag-009)); verification runs carried to AG-013 |
| AG-010 | Native agent session views | Done ([below](#ag-010)) |
| AG-011 | Security review and adversarial validation | Done ([below](#ag-011)) |
| AG-012 | Checkpoint B: containment and normal sessions (STOP) | Closed 2026-12-22 ([below](#ag-012-normal-sessions)) |
| AG-013 | Testing and coverage | Done ([below](#ag-013)) |
| AG-014 | Profiling, compiler listings and artifacts | Done ([below](#ag-014)) |
| AG-015 | Language intelligence, version control and package proposals | Done ([below](#ag-015)) |
| AG-016 | Docker Services orchestration | **Not built**: waits for DS-016 ([deferral](#ag-019-deferred)) |
| AG-017 | HTTP client | Done ([below](#ag-017)) |
| AG-018 | Database tooling | **Not built**: database tooling is not approved ([deferral](#ag-019-deferred)) |
| AG-019 | Final checkpoint (STOP) | Accepted by the owner 2026-12-26 ([below](#ag-019-owner)) |
| AG-020 | Agents rebuild an approved program | **Done.** Cargo, on in product builds for Linux and Windows since 2026-12-29 ([decision](#ag-020-on)), not on macOS. Clean test runs are a package of their own (AG-021) |

## AG-001: Reconcile the baseline {#ag-001}

Read on `claude/project-thread-d20nhx` at `d0379f4c` (Phase 4 P4-001 on top of main `b2cf944c`, the Phase 3 squash). The plan and specification were written against `9bf766b` on 2026-12-11. No behaviour changes in this package. One wording fix in the dogfooding runner's note came out of the P4-001 CI results; it is recorded in [Phase 4 validation, R-17](./phase-4-validation.md#p4-001-review).

### Prerequisites

| Prerequisite | State |
|---|---|
| Phase 3 039 accepted by the owner | Yes, 2026-12-18 11:28Z (Phase 3 final revision `29b47db9`, squash `b2cf944c`) |
| P4-001 complete | Yes, `d0379f4c` ([Phase 4 validation, P4-001](./phase-4-validation.md#p4-001)) |
| 036 outcome: model picker, credential store, AI tool window, registry tools | Present: `ide-core/src/ai_models.rs`, `ide-credentials` and `ide-core/src/credentials.rs` (ADR 0091), the native AI view (`apps/desktop/src/ai_ui.rs`, `ide-workbench/src/model/ai.rs`), 15 registry tools (below) |

### Specification section 3, re-checked {#ag-001-section-3}

| Area | What the specification says | What the code says now | Change made |
|---|---|---|---|
| Caller identity | `Caller::Agent { run, provider, model }`; call context with delegate chain | Unchanged: `ide-contracts/src/runtime.rs` `Caller`, `CallContext { origin, delegates, … }` with `delegate()` that only narrows | None |
| Access classes | `AccessClass::{Event, Query(Sensitivity), Command, Proposal, Privileged(Privilege)}`; `Privilege::DebuggerControl` exists | Unchanged (`ide-contracts/src/wire/access.rs`) | None |
| Agent rule | `caller_rule` denies agents every privileged class but `Process`, and every command | Unchanged (`ide-core/src/access.rs:240`); tests `access::tests::caller_rules` and `tests/access.rs` pass | None |
| **Where the exclusion is enforced** | "The exclusion is enforced in one place, `caller_rule`" (plan section 2) | **Only half true.** No subsystem asks for `Privilege::DebuggerControl`: it appears in the contract enum and in tests only. The debugger's methods on `Ide` (`debug_continue`, `start_debugging`, `set_breakpoint` and the rest) do not call the access check at all. Agents cannot reach them because no capability, tool or command exposes them to an agent caller, not because the check refuses them | Specification and plan corrected; AG-004 must route every agent debugger operation through `Ide::check` with the new classes, and its alternative-path tests must assert that no existing tool reaches a debugger method |
| Agent runs | `ide_ai::run` run table, `AgentLimits`, grant bound to root, epoch, provider, model | Unchanged | None |
| Debugger | Multi-session (four live), focus, breakpoint store, function, data and exception breakpoints, memory and disassembly reads, instruction stepping, attach policy, `debug_snapshot` | Unchanged; `MAX_LIVE_SESSIONS = 4` (`ide-core/src/debug.rs:47`). A few operations are already addressed by id: `debug_focus(id)`, `debug_stop_session(id)`, `debug_session_by_id(id)`, `debug_exception_filters(id)`. Everything else acts on the focused session through `with_session` | Inventory below |
| Breakpoints | `BreakpointStore` persists to `breakpoints.toml`; no owner field | Unchanged (`ide-core/src/breakpoints.rs`, `pub(crate) struct BreakpointStore`, 4,096 per workspace) | None |
| Run configurations | ADR 0063 fingerprints; `start_run_configuration` | Unchanged (`ide-core/src/run_sessions.rs:307`, `run_configuration_preview`) | None |
| **Processes** | "`ide-process` supervisor with `Owner` attribution"; section 10 says the ownership tag "is an enum with the person as the default" | `ide_process::Owner` is a **struct** `{ workspace, provider, operation }`, attributing a process to a provider operation, not to a person or an agent | Specification section 10 corrected: the agent-session attribution is new (AG-002 adds an ownership tag beside `Owner`, defaulting to the person); `Owner` itself is not an enum |
| Prediction | Six ecosystems; snapshot separates observed and predicted | Unchanged (`ide-core/src/prediction.rs`); real-adapter agreement tests in `tests/debug_real.rs` (`*_predictions_match_the_run`) | None |
| Artifacts | Read-only listings and disassembly | Unchanged, plus `debug_artifact` | None |
| Tasks and tests | `run_task` with an approved `ExecutionPlan`; "test discovery and runs (Phase 3 026, 027 when built)" | 026 and 027 are built: `ide-core/src/test_explorer.rs` (`run_tests`, `rerun_failed_tests`, `debug_tests`, `cancel_test_run`, continuous tests) and `coverage.rs` (`run_tests_with_coverage`, `import_coverage`) | Specification row updated |
| Interop seam | `ExternalAgent`, `ExternalToolSource`, F-2 | Unchanged. No product code registers an adapter: `register_tool_source` and `register_external_agent` are called from tests only | None |
| Audit | "the same mechanism as `ide_core::access::AuditEntry`" | `AuditEntry { origin, delegates, class, target, outcome }`; no session or generation field yet | None (AG-003 extends it) |
| Invalidations | `Invalidation::AgentSession` to be added | Not present; `Debug`, `Tasks`, `Ai` and others exist (`ide-contracts/src/wire/invalidation.rs`) | None (AG-003) |

Plan section 2 was re-read point by point. Besides the enforcement finding above, every finding still holds: focused-session debugger operations, an ownerless persisted breakpoint store, agent identity in `Caller`, model-side `AgentLimits` only, and a single `DebuggerControl` class.

### Debugger inventory {#ag-001-debugger}

Public debugger methods on `Ide` (`ide-core/src/debug.rs`). "Focused" means the method acts on whichever session the person focused; AG-002 adds session-addressed forms for the ones marked.

| Group | Methods | Target | Agent class (ADR 0077) |
|---|---|---|---|
| Person's breakpoints | `breakpoints`, `breakpoint`, `breakpoint_status`, `breakpoint_problems`, `toggle_breakpoint`, `set_breakpoint` (condition, hit count, log message), `remove_breakpoint`, `clear_breakpoints`, `function_breakpoints`, `set_function_breakpoints`, `debug_function_breakpoints` | Store (all live sessions) | Never; agent breakpoints are a separate layer (AG-002, AG-007) |
| Exception filters | `debug_exception_filters(id)`, `set_debug_exception_filters` | By id / focused | Excluded (separately approved later) |
| Data breakpoints | `debug_add_data_breakpoint`, `debug_remove_data_breakpoint`, `debug_data_breakpoints` | Focused | Excluded |
| Launch | `start_debugging(plan, label)`, `debug_program`, `debug_program_with`, `debug_artifact` | New session | `debug.launch`, only through an approved configuration |
| Attach | `debug_attach_target`, `debug_attach_to`, `debug_attach` | New session | Excluded (ADR 0066: person only) |
| Sessions and focus | `debug_session`, `debug_label`, `debug_session_by_id`, `debug_sessions`, `debug_focus`, `debug_position`, `debug_source_match`, `debug_snapshot` | Focused / by id | `debug.observe`; agents never move focus |
| Execution | `debug_continue`, `debug_step_over`, `debug_step_in`, `debug_step_out`, `debug_pause` | Focused | `debug.execution` (session-addressed in AG-002) |
| Instruction stepping | `debug_step_instruction` | Focused | Excluded |
| Inspection | `debug_load_more_frames`, `debug_expand`, `debug_collapse`, `debug_select_frame`, `debug_select_thread`, `debug_request_loaded_sources`, `debug_load_source` | Focused | `debug.observe` (session-addressed; selection never changes the person's view) |
| Evaluation | `debug_add_watch`, `debug_remove_watch`, `debug_evaluate_watch`, `debug_evaluate_console` | Focused | Excluded (expression evaluation) |
| Memory | `debug_read_memory` | Focused | Excluded (sensitive memory) |
| Disassembly | `debug_disassemble` | Focused | `debug.disassembly`, read-only, adapter capability |
| Stop | `debug_stop`, `debug_stop_session(id)` | Focused / by id | `debug.terminate`, own sessions only |

**DAP requests the debugger can send** (`ide-debug/src/session.rs`; the agent path must be a closed allow-list over these, ADR 0077):

| Request | Sent for | Agent path |
|---|---|---|
| `initialize`, `launch`, `configurationDone`, `threads` | Session start | Through `debug.launch` |
| `attach` | Attach | Never |
| `setBreakpoints`, `setFunctionBreakpoints` | Breakpoint sets | Agent layer only; no condition, log message or non-numeric hit condition |
| `setExceptionBreakpoints` | Exception filters | Never (until separately approved) |
| `dataBreakpointInfo`, `setDataBreakpoints` | Data breakpoints | Never |
| `continue`, `next`, `stepIn`, `stepOut`, `pause` | Execution | `debug.execution` |
| `next` and `stepIn` with `granularity: instruction` | Instruction stepping | Never |
| `stackTrace`, `scopes`, `variables`, `source`, `loadedSources`, `exceptionInfo` | Inspection | `debug.observe`, under the verified adapter inspection policy (amendment 4) |
| `evaluate` (`context: watch` and `repl`) | Watches, console | Never |
| `readMemory` | Memory view | Never |
| `disassemble` | Disassembly | `debug.disassembly` |
| `terminate`, `disconnect` (`restart: false`) | Stop | `debug.terminate`, own sessions only |

Reverse requests the debugger answers: `startDebugging` (child sessions, accepted only when the session allows children) and `runInTerminal` (always refused, `ide-debug/src/connection.rs`). `setVariable`, `setExpression`, `writeMemory`, `goto`, `restartFrame`, `stepBack`, `reverseContinue` and `restart` are **never sent** by the current code, so the prohibited set in specification section 5 is unrepresentable today and must stay so.

### What an agent can reach today {#ag-001-reach}

| Path | What it reaches | Class and gate | Execution, debugger or write? |
|---|---|---|---|
| `sorite.read_range`, `sorite.search_text`, `sorite.definitions`, `sorite.references`, `sorite.diagnostics`, `sorite.vcs_diff` | Workspace content | `Query(Content)`, sharing | No |
| `sorite.list_files`, `sorite.project_info`, `sorite.outline`, `sorite.workspace_symbols`, `sorite.toolchain_snapshot` | Structure | `Query(Structure)`, sharing | No |
| `sorite.vcs_status` | VCS history data | `Query(History)`, sharing | No |
| `sorite.task_results` | Task output | `Query(Runtime)`, sharing | No |
| `sorite.debugger_snapshot` | Paused-program snapshot (observed and predicted) | `Query(Debugger)`; also the `ShareDebuggerState` grant (`ide-ai/src/agent.rs`) | Reads the debugger; no control |
| `sorite.propose_edit` | A proposal for review | `Proposal` | Write only after the person approves |
| **`sorite.run_task`** | A configured build, check or test task | `Privileged(Process)`, `AllowConfirmed`: an `ExecutionPlan` bound to the task's configuration fingerprint and the permission epoch, approved by the person each call | **Execution.** Inside an agent session this must be admitted only through the charter (amendment 3); AG-004 adds the test |
| Workflows (`ide-ai/src/workflows.rs`) | Instruction, context recipe, tool allow-list | Every built-in workflow has an empty tool list | No |
| Context sources (`sorite.context.*`, 21 entries incl. `debugger`, `task_result`, `tests`, `coverage`, `profile`) | Items the person attaches | Gathered by the host for the person's request | No |
| External tool sources (`call_external_tool`) | A tool run by the adapter | Checked as `Query(Content)` only | **Unknown by construction**: an external tool runs in its adapter. No adapter is registered in product code (F-2, D11); AG-004 must refuse external tools inside an agent session until a real adapter is approved |
| External agents (`start_external_agent`) | Same tools as the built-in agent | As the built-in agent | As above; none registered |
| Commands | — | `AccessClass::Command` denied for agents | No |

### Stage C subsystem dependencies {#ag-001-stage-c}

| Row (specification section 8) | Depends on | Exists? |
|---|---|---|
| Testing | Phase 3 026 | Yes (`test_explorer.rs`) |
| Coverage | Phase 3 027 | Yes (`coverage.rs`, `ide-coverage`) |
| Profiling | Phase 3 031 to 033 | Yes (`profiling.rs`, `profile.rs`, `ide-profiling`) |
| Compiler listings and artifacts | Phase 3 021 to 025 | Yes (`artifacts.rs`, `artifact_listings.rs`, `ide-artifacts`) |
| Language intelligence | Existing, P4-033 | Existing parts yes; P4-033 not started |
| Version control | Existing, 036, 037 | Yes (`vcs*.rs`, `ide-vcs`, `hosting.rs`) |
| Package management | Phase 3 028, 029 | Yes (`dependencies.rs`, `package_ops.rs`) |
| Docker Services | DS queue, ADRs 0067 to 0069 | **No** (DS not started; AG-016 deferred until DS-016) |
| Database tooling | P4-028, P4-029 (gated) | **No**, and gated on the owner's database approval |
| HTTP client | Phase 3 034 | Yes (`http_client.rs`, `ide-http`) |
| Terminals and tasks | Existing | Yes |

### Debug adapters in CI {#ag-001-adapters}

The starting list for the verified adapter inspection policy (amendment 4). Versions are those CI pins or the runner image provides.

| Adapter | Language | Linux (ubuntu-24.04) | macOS (macos-latest, arm64) | Windows (windows-latest) | Tests |
|---|---|---|---|---|---|
| lldb-dap | Rust, C, C++ | `lldb-18` from Ubuntu's archive | Xcode's `lldb-dap` (version of the runner image, not pinned) | LLVM 22.1.8 installer, pinned (20.1.8 crashed on `scopes`) | `tests/debug_real.rs`, desktop acceptance |
| debugpy | Python | 1.8.22 | 1.8.22 | 1.8.22 | `debug_real.rs` |
| netcoredbg | C# | 3.1.3-1062 | Not available (no arm64 build) | 3.1.3-1062 | `debug_real.rs` |
| java-debug (JDT LS plugin) | Java | 0.53.1, checksum pinned | 0.53.1 | 0.53.1 | Desktop acceptance (Java workflow) |
| js-debug (`dapDebugServer.js`) | JavaScript, TypeScript | 1.105.0, checksum pinned | 1.105.0 | 1.105.0 | Desktop acceptance (TypeScript workflow) |
| `fake_dap` (`ide-debug/src/bin/fake_dap.rs`) | Test double | Every platform, fast tier | | | Unit and integration tests; Stage A uses it |

None of these is yet verified for side-effect-free inspection; that is AG-008's work. Until then the policy table is empty and every agent inspection request would be refused.

### Process-tree limits per platform {#ag-001-processes}

From [process supervision](../architecture/process-supervision.md): Linux and macOS use a process group per child (`SIGTERM`, then `SIGKILL`); Windows uses a job object with kill-on-close. On Windows a grandchild started before job assignment can escape; closing that needs register entry E-02 (ADR 0064), approved in principle and **not implemented** (UP-004 needs an independent soundness review). AG-005 records this as a limitation and adds no `unsafe`. CPU-time and memory limits per process tree are not applied on any platform today.

### Baseline {#ag-001-baseline}

**Environment.** Virtual machine (cloud container): 4 vCPU Intel Xeon at 2.3 GHz, 15.7 GiB, Linux, Xvfb `:99` 1280x800x24, glow software rendering, rustc 1.97.0, release builds of `d0379f4c`. Nothing else ran during the measurements. Raw data: [agentic-ag-001-baseline.json](./data/agentic-ag-001-baseline.json). **Advisory only.**

**Native app with AI unconfigured, configured but off, and on.** Configurations: no `[ai]` section; `[ai] enabled = false` with one loopback provider (`kind = "local"`, nothing listening) routed for chat, inline, edit and agent; the same with `enabled = true`; and that with `[ai.inline] auto = true`. Each: `sorite --perf-idle-memory 12 small.rs` (thread count read from `/proc/<pid>/task` and CPU from `/proc/<pid>/stat` over 10 s, starting 1.5 s after launch), and `sorite --perf-typing 200` on a 100 KB Rust file.

| Configuration | Idle PSS, 3 runs | Threads | Idle CPU per 10 s | Typing: UI pass p95 | Frame CPU p95 | Reparse p95 |
|---|---|---|---|---|---|---|
| AI unconfigured | 129.0 to 129.5 MiB | 19, 19, 19 | 40 to 50 ms | 1.21 to 1.37 ms | 2.48 to 2.86 ms | 1.98 to 2.80 ms |
| Configured, off | 129.2 to 129.8 MiB | 19, 19, 19 | 50 to 60 ms | 1.24 to 1.39 ms | 2.77 to 2.99 ms | 2.18 to 2.64 ms |
| On | 129.3 to 129.5 MiB | 19, 19, 19 | 50 ms | 1.24 to 1.49 ms | 2.53 to 2.94 ms | 2.04 to 2.88 ms |
| On, inline suggestions automatic | 129.6 to 129.8 MiB | 19, 19, 19 | 60 ms | 1.38 to 1.39 ms | 2.90 to 2.98 ms | 2.19 to 2.96 ms |

Typing ranges for "AI unconfigured" and "On" cover 11 runs each: the first 3 and 8 more run alternately to rule out drift. Over those 8 alternating runs the median p95 is 1.35 against 1.36 ms (UI pass), 2.78 against 2.83 ms (frame CPU) and 2.32 against 2.54 ms (reparse), with overlapping ranges: **no measurable typing cost from configuring or enabling AI.** The first three runs had suggested a 0.3 ms frame CPU difference; the alternating runs did not reproduce it.

Memory and threads do not change with AI configuration; the 0.3 to 0.8 MiB spread is within run-to-run noise. Idle CPU is read in 10 ms clock ticks, so 40 to 60 ms is the same within resolution. `--perf-typing` types without pauses, so automatic inline suggestions (400 ms debounce) never fire in it; the row shows the per-keystroke cost of having them on, not a request.

**Core benchmark set (PF-016).** `sorite-perf --json`, 3 runs, and the `access_check`, `command_dispatch` and `capability_dispatch` examples of `ide-core`.

| Measure | AG-001 | PF-016 (2026-12-11) |
|---|---|---|
| Keystroke, 100 KB Rust file (core) | median 0.013 to 0.016 ms, p95 0.027 to 0.041 ms | median 0.024 ms, p95 0.036 ms |
| Keystroke, 900 KB Rust file | median 0.013 to 0.018 ms, p95 0.024 to 0.046 ms | median 0.026 ms, p95 0.036 ms |
| New session plus workspace open | median 3.5 to 4.0 ms | 2.12 ms (500-file sample; this run uses `sorite-perf`'s own sample) |
| Core PSS, workspace open, no documents | 17.5 to 18.4 MiB | 14.4 MiB (`--extensions 0`; different workload) |
| Core PSS, all sample files open | 34.8 to 35.8 MiB | 30.2 MiB |
| Access check: user command / agent content query / process step | p50 0.27 / 0.29 / 0.31 µs | 0.33 to 0.37 / 0.36 to 0.38 / 0.38 µs |
| `execute_command(select all)` | 0.50 µs | 0.60 to 0.84 µs |
| Capability call `sorite.toolchain_snapshot` against the direct call | 4.59 to 4.81 against 3.15 to 3.16 µs | 5.62 to 5.71 against 3.79 to 6.10 µs |
| Command and capability lookup, 10 to 10,000 entries | 0.04 to 0.05 µs | 0.05 µs |

The PF-016 owner-turn benchmark (`owner_turns`) belongs to the frozen WebView session host and was not run. The core memory rows are not like for like with PF-016 (different sample and binary), so no change is claimed; they are the baseline AG-004 and AG-011 compare against, with the same commands.

### Checks

| Command | Result |
|---|---|
| `cargo test --locked -p ide-core --lib access::` | 2 passed (`caller_rules`, `every_elevation_has_one_row`) |
| `cargo test --locked -p ide-core --test access` | 11 passed (`the_check_is_the_only_place_that_decides`, `decision_table`, …) |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --locked -p sorite-perf --all-targets -- -D warnings`, `cargo test --locked -p sorite-perf` | Clean; 1 passed (`corpus_runner_self_test`) |
| Docs build (`npm run build` in `docs/`) | Success, no broken links or anchors |

### Limits

- Linux only, on a virtual machine. macOS and Windows have no baseline for this package; AG-004 and AG-011 repeat it on CI runners where the native app can run headless.
- The AI-enabled configuration uses a loopback provider with nothing listening, so no model request completes. The cost of a running agent is AG-004's and AG-011's measurement.
- The debugger inventory is read from the code, not exercised; AG-002's tests exercise it.

## AG-002: Ownership tags and session-addressed debugger operations {#ag-002}

Debug sessions, their children, supervisor process trees, test runs and profile captures now have a holder, and every debugger operation the agent classes will need has a form addressed by session, thread and stop. **No agent can reach any of it**: the only way to start a session held by an agent session is a test-build function, and the access rule is unchanged.

### What changed

| Area | Change |
|---|---|
| `ide-process` | `Holder { Person (default), AgentSession(u64) }` beside `Owner`; `ProcessSpec::held_by`, `ProcessHandle::holder`, `Supervisor::held` and `Supervisor::terminate_held` (asks the holder's trees to stop, kills each after the grace period, never waits, never touches another holder's tree, never selects by process id or name) |
| `ide-debug` | `LaunchSpec::holder` carried to the adapter's process tree; `Session::resume(Resume, thread)`, `Session::pause_thread(thread)` and `Session::knows_thread`. The existing `continue_` and steps are unchanged |
| `ide-core` debugger | `Active::holder` (children inherit the parent's); `DebugTarget { session, thread, stop }`, `ViewEffects { Follow, None }`, typed `DebugOpError { NoSession, Untrusted, Stale { seen, current }, Refused }`; addressed forms `debug_resume_at`, `debug_pause_at`, `debug_load_more_frames_at`, `debug_expand_at` (variables), `debug_select_frame_at` (scopes), `debug_select_thread_at`, `debug_request_loaded_sources_at`, `debug_load_source_at`, `debug_disassemble_at`; `debug_stop_held`, `debug_holder`, `debug_held_processes`. The person's commands now call the addressed forms with the focused session, with the same messages as before |
| Focus | A session an agent session holds never takes focus when it starts or stops, and its stops never open or scroll an editor or move the caret, whether or not the person's session is paused |
| Stop generation | The existing suspend generation (`Session::suspend_generation`, bumped on every stop and every resume) is the stop generation; no second counter |
| Test runs and captures | `TestRun::holder` and `ProfileEntry::holder`, always `Person` until agents may run tests (AG-013) or profile (AG-014) |
| Test-only launch | `Ide::start_debugging_held`, compiled only with `cfg(test)` or ide-core's `testing` feature, which product builds do not enable (amendment 2) |

The existing ownership-free paths stay as they were: tasks, terminals and language servers spawn with `Holder::Person`, and the agent launch path that sets another holder is AG-007's.

### Tests

New, in `crates/ide-core/tests/debug_addressed.rs` (fast tier, fake adapter) and `crates/ide-process/tests/supervisor.rs`:

| Test | What it proves |
|---|---|
| `a_held_session_and_addressed_steps_never_move_the_persons_view` | Two sessions: the person's paused, an agent-held one started, stopped, stepped by session, thread and stop, and a frame selected with `ViewEffects::None`; focus, caret and editors stay with the person's session, and the person's own step still acts only on theirs |
| `an_addressed_step_on_the_persons_unfocused_session_leaves_focus_and_caret` | The same for two of the person's sessions: an addressed step on the unfocused one |
| `a_held_session_never_takes_focus_even_when_nothing_else_is_paused` | With no paused session of the person's, an agent-held stop still opens no editor and takes no focus. Removing the guard makes this test fail (checked); the first test alone would not catch it, because a paused focused session already keeps focus |
| `a_stale_stop_is_refused_with_a_typed_error` | `Stale { seen, current }` for resume and frame paging at an old stop, nothing sent, program stays; `NoSession` and an unknown thread refused |
| `stopping_by_holder_ends_exactly_the_holders_sessions` | `debug_stop_held` ends one agent session's session and adapter tree; the person's and another agent session's sessions and trees run on |
| `terminate_held_ends_exactly_the_holders_trees` (`ide-process`) | Two trees of one holder end; the person's tree and another holder's tree keep running |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | Clean |
| `cargo test --locked -p ide-debug -p ide-process` | All passed (`supervisor` 14 including the new test) |
| `cargo test --locked -p ide-core --lib --test breakpoints --test coverage --test debug_addressed --test debug_inspection --test debugger --test prediction --test profiling --test run_configs --test run_configs_providers --test test_explorer --test access --test foundations` | All passed (lib 189, `debug_addressed` 5, existing debugger tests unchanged) |
| `xvfb` display, `cargo test --locked -p sorite-desktop --bin sorite debug` | 5 passed (native debugger views unchanged) |
| Docs build | Success, no broken links or anchors |

### Limits

- Task, terminal and language-server trees are always held by the person; the holder is set for agent launches in AG-007 (debug) and AG-013 (tests).
- Process-tree containment is unchanged per platform ([AG-001](#ag-001-processes)): on Windows, E-02 is still not implemented.
- Evidence comes from this Linux virtual machine; the fast tier runs the new tests on Linux on push, and macOS and Windows in the extended tier.

## AG-003: Agent session subsystem and charter contract {#ag-003}

The agent session subsystem exists, with its charter, lifecycle, budgets, ledger, in-flight list and audit. **It still grants nothing**: admission is called only from tests, and the access rule is unchanged until AG-004 routes agent calls through it and AG-006 decides the policy.

### What changed

| Area | Change |
|---|---|
| `ide-contracts` (`wire::agent`) | `AgentSessionId`; `OperationClass` (the 9 classes of spec section 5, with their `debug.observe` style ids and whether each changes state); `CharterBudgets` (defaults from spec 4.4, `MAX` and `clamped`); `CharterRequest`, the only type an agent submits (unknown fields refused, at most 16 roots, configurations, tests and classes, 256-character ids, 500-character purpose, refused rather than cut) |
| Invalidations | `Invalidation::AgentSessions`; vocabulary 1.19 |
| `ide-core::agent_sessions` | `AgentSessions` subsystem (ADR 0054), an `Option` on `Ide` created by the first approved charter; `CharterDraft` (what the charter dialog shows and the person edits) and `Charter` (private fields, built only on approval, fingerprinted; a `compile_fail` doctest proves it cannot be decoded); the lifecycle table `next_state`; typed `AgentRefusal`; ledger (`OwnedResource`, at most 256) and in-flight list (`InFlight`, one state-changing operation per session, 8 per session, 16 in total) |
| `Ide` | `agent_charter_draft`, `approve_agent_charter` (refused while AI is off, or when a folder's epoch or a configuration's fingerprint moved since the draft), `agent_sessions`, `agent_session`, `interrupt_agent_session`, `resume_agent_session`, `take_over_agent_session`, `end_agent_session`, `agent_audit_problems`. Admission, acquisition and the ledger have test-only entry points (`cfg(test)` or ide-core's `testing` feature) |
| Run configurations | `RunConfigState::revision`, bumped when the combined list is rebuilt; `configuration_fingerprint` hashes the configuration, its scope and folder |

### Bounds

| What | Bound | Overload |
|---|---|---|
| Live agent sessions | 4 | Approval refused |
| Closed sessions kept in memory | 8 | Oldest dropped (its audit is already on disk) |
| Agent debug sessions, all sessions | 1 | That acquisition refused |
| Agent process trees, all sessions | 8 | That acquisition refused |
| Output to the model | Per charter (default 4 MiB, 64 KiB per call), 16 MiB across sessions | That acquisition refused |
| Operations, state-changing operations | Per charter (default 500, 200) | Session ends |
| Breakpoints, launches, stops | Per charter (default 16, 10, 100) | That acquisition refused |
| Refusals | 50 per session, 10 per minute | Session ends |
| Audit in memory | 1 MiB per session, 8 MiB across live sessions | Session pauses, shown (fail closed) |
| Audit on disk | 30 days, 256 files, 64 MiB | Oldest pruned after each write |
| Expiry | Charter (default 30 minutes, at most 4 hours), monotonic clock | Session ends |

### Revocation

| Trigger | Where | Result |
|---|---|---|
| Trust or permission change of a chartered folder | `Subsystem::permission_changed` compares each root's epoch with the charter's | `Revoked(PermissionEpoch)` |
| Folder closed, workspace switched | `Subsystem::roots_changed` | `Revoked(RootClosed)` |
| Configuration edited or removed | After the subsystem poll, only when the run configuration revision moved | That entry withdrawn, generation bumped; the session stays active |
| Provider, model or endpoint | Admission compares the run's route with the charter's | `Revoked(RouteChanged)` |
| AI switched off | `set_ai_enabled(false)`, and admission while AI is off | `Revoked(AiDisabled)` for every session |
| Shutdown | `Ide::shutdown` | `Shutdown` for every session, audits sealed |
| Expiry | Subsystem poll and admission | `Expired` |

A session with nothing owned and nothing in flight closes at once and its audit is sealed. Otherwise it stays Draining; the cleanup engine that empties the ledger and reconciles in-flight work is AG-005.

### Audit

Records are metadata only (`AuditKind::Metadata`): operation, class, targets, outcome, generation and the operations used, with room for the size and hash of what the model saw. On close the audit is written to `<configuration folder>/agent-audit/<start>-<id>.json`, owner-only on Unix (`0600` through `replace_private_file`), and in the per-user configuration folder on Windows. A write failure is kept for the person (`agent_audit_problems`). AG-004 adds the agent session id to the access check's `AuditEntry`, so the access decisions and these records stay one trail.

### Tests

New, in `crates/ide-core/tests/agent_sessions.rs` (16, fast tier) and two unit tests in the module:

| Test | What it proves |
|---|---|
| `the_lifecycle_table` (unit) | Every allowed transition, and that nothing else applies |
| `refusals_flood_per_minute_and_in_total` (unit) | 10 per minute and 50 in total |
| `with_ai_off_no_charter_is_approved_and_the_subsystem_never_exists` | AI off: approval refused, no subsystem, nothing polled |
| `a_draft_holds_only_what_exists_and_clamps_budgets` | Unknown folder, configuration and class listed, not granted; budgets clamped; oversized and unknown-field requests refused |
| `an_approved_session_admits_only_chartered_classes_at_its_generation` | Generation 1 on approval, bumped on every transition; unchartered class and old generation refused with typed results; pause keeping reads |
| `losing_trust_revokes_the_session`, `closing_the_folder_revokes_the_session`, `a_route_change_revokes_the_session`, `switching_ai_off_revokes_every_session` | Each revocation trigger |
| `a_changed_configuration_withdraws_only_that_entry` | Only the edited entry goes; an unrelated new configuration changes nothing; a stale draft is refused at approval |
| `per_session_budgets_end_or_refuse` | Every per-charter budget, with refuse-versus-end behaviour |
| `aggregate_limits_hold_across_sessions` | Debug sessions, processes, output and live sessions across two to four sessions |
| `in_flight_work_is_bounded_and_keeps_an_ended_session_draining` | One state-changing operation in flight, 8 per session; an ended session with work in flight or owned resources stays Draining |
| `expiry_follows_the_monotonic_clock` | Expiry is measured on `Instant` only |
| `a_refusal_flood_ends_the_session` | The eleventh refusal in a minute ends it |
| `a_full_audit_pauses_the_session_where_the_person_sees_it` | Fail closed: refused, paused with the reason, invalidation marked |
| `a_closed_session_is_sealed_into_private_storage` | File written, owner-only on Unix, metadata records; shutdown seals live sessions |
| `taking_over_ends_the_agents_part` | Takeover closes the session; the agent is refused |
| `Charter` doctest (`compile_fail`) | A charter cannot be decoded from JSON |

Removing the permission hook or the configuration check makes the matching tests fail (checked).

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | Clean (also without the `testing` feature: product builds compile the subsystem with admission unused) |
| `cargo test --locked -p ide-contracts` | All passed (3 new) |
| `cargo test --locked -p ide-core --lib`, `--doc agent_sessions` | 191 and 1 passed |
| `cargo test --locked -p ide-core --test agent_sessions --test foundations --test access --test run_configs --test ai --test ai_tools` | All passed (`foundations` includes the field allow-list) |
| Docs build | Success, no broken links or anchors |

### Limits

- Nothing outside tests admits agent operations yet (AG-004), and nothing cleans up a Draining session's resources (AG-005).
- `EndReason::RunCancelled` is defined but not wired: the agent run set that cancels runs is AW-006.
- The charter has no target field: every charter is local (remote targets are gated, P4-039).
- On Windows the audit file has the per-user configuration folder's permissions, not an explicit owner-only ACL (the E-01 helper covers only run secrets and is temporary).
- The defaults are provisional and reviewed at AG-012. Evidence is from this Linux virtual machine; macOS and Windows run the tests in CI.

## AG-004: Access integration, charter rule and agent operation descriptors {#ag-004}

The charter rule is inside the one access check, every entry an agent reaches goes through it, and **every agent operation class is still denied by policy** (`access::agent_class_allowed` returns false for all nine; AG-006 decides). The existing agent DebuggerControl deny test (`access` decision table) is unchanged and passes.

### What changed

| Area | Change |
|---|---|
| `ide-contracts` | `AgentBinding { session, generation }` on `CallContext` (`in_agent_session`, `agent_session`), set by the AI host and kept through every `delegate` |
| Access check | `Request::agent_operation(class)` and `Request::acting_on(resource)`; the agent session axis runs first ([shared contracts](../architecture/platform/shared-contracts.md#as-built-ag-004-agent-sessions)); typed results (`Stale`, `Cancelled`, `Limit`, `Denied` with the layer's reason); audit entries carry the binding and class; every call in a session is recorded |
| `Ide::agent_call` | The check, then the session's accounting (counters, refusals, flood, ending the session where the refusal says so) |
| Agent tools | `AgentTools::bind_agent_session`; in a session every tool call goes through `agent_call`, so `sorite.run_task` is admitted only through the charter (refused: no class grants tasks yet) and the per-run approval no longer stands in for it. Outside a session nothing changes |
| Registry queries | `call_capability` now checks each call as its own context (a cached per-caller entry kept the first call's context) |
| External tools | Refused in an agent session before any adapter (D11, F-2) |
| Commands | `CommandMeta::agent`, `AgentOperation`, `AgentTarget`, `commands::AGENT_OPERATIONS` (pause, step over, into, out: `debug.execution`; stop: `debug.terminate`; all on the focused session, which the agent must own). Only built-ins may carry one; an extension registration with one is refused. Outside a session, and for every command without a descriptor, agents still cannot run commands |
| Effective fingerprint | `Ide::effective_configuration_fingerprint` (platform overrides, scope, folder, the folder's execution target, the resolved toolchain and its variables, compound components and `before` configurations, 4 levels) replaces the AG-003 file fingerprint in drafts, approval and the configuration check; `Ide::agent_configuration_current` revalidates immediately before execution and withdraws a drifted entry |
| Revocation | Any permission change of a chartered folder (sharing as well as trust) ends its sessions; the access check also compares every chartered folder's epoch on each call. `Ide::agent_route_changed` ends a run's sessions when the host reports a new provider, model or endpoint |

### Decision table

The rule's layers, in the order the check applies them, each with its own refusal (`agent_access::the_charter_rule_decides_layer_by_layer` and the other tests):

| Layer | Refusal |
|---|---|
| Binding names no session, or another run's | `no such agent session`, `belongs to another run` (the other run's session is not charged) |
| Generation | `Stale` |
| State | `the agent session is Paused/Draining/Closed` |
| Expiry, route, folder epochs | Refused and the session ends (`Expired`, `Revoked(RouteChanged)`, `Revoked(PermissionEpoch or RootClosed)`) |
| Class in charter | `the charter does not allow debug.execution` |
| Ownership (`debug.observe`, `.execution`, `.disassembly`, `.terminate`, and any named target) | `does not own` |
| Budget | `Limit`; operations and state-changing budgets end the session |
| Policy | `agents may not use debug.observe yet; the owner decides at checkpoint AG-006` |
| Tasks in a session | `tasks run only through the charter, and no charter class grants tasks yet` |
| Reads and proposals | Today's rule (sharing), and only in the charter's folders |
| No binding, run has a live session | `the call lost its agent session context` |
| Agent operation outside a session | `an agent operation is made only in an agent session` |

### Tests

New, `crates/ide-core/tests/agent_access.rs` (11, fast tier):

| Test | What it proves |
|---|---|
| `no_operation_class_is_allowed_to_agents_before_the_owner_decides` | The policy denies all nine classes |
| `the_charter_rule_decides_layer_by_layer` | Each layer above, reads and proposals in scope, tasks and commands refused, a sharing change ending the session, both audits recording every call |
| `budgets_and_generation_are_checked_in_the_access_check` | Stale and cancelled calls (recorded as such), the operations budget ending the session |
| `forged_replayed_and_lost_contexts_are_refused` | Another run's session, an unknown session, a lost binding, an operation outside a session, nested delegation keeping the binding and never widening it, route and endpoint changes |
| `commands_reach_agents_only_through_their_descriptor_and_ownership` | Every registered command in a session: with a descriptor refused for ownership (confused deputy through a first-party command), without one refused; descriptors enumerated against the class table; an extension cannot register one |
| `every_agent_tool_in_a_session_goes_through_the_charter` | All offered tools: each call accounted in the session; `run_task` refused; `debugger_snapshot` refused as `debug.observe.user`; registry queries accounted; external tools refused |
| `outside_a_session_run_task_keeps_its_per_run_approval` | Nothing changes outside a session |
| `effective_fingerprints_follow_what_would_actually_run` | A platform override, a compound component and the folder's execution target changing between approval and execution |
| `a_toolchain_resolving_differently_invalidates_the_entry` (Unix) | A newer Node appearing changes the resolution and withdraws the entry |
| `a_session_reads_only_the_folders_its_charter_names` | A second open folder the charter does not name is refused in the session and readable outside it |
| `with_ai_off_agent_calls_create_nothing` | No subsystem, today's rule outside a session, a forged binding refused |

Removing the in-session branch of the tool check, or the charter-folder check, makes the matching tests fail (checked).

### AI off: memory and threads

Nothing is created or registered while AI is off or no session exists: the subsystem stays `None`, the descriptors are a static table, and the check takes the agent path only for a call that names an agent caller. Measured A/B on this virtual machine with the same script (`sorite --perf-idle-memory 12` on a 3-line Rust file, threads from `/proc/<pid>/task` at 1.5 s, CPU over 10 s), release builds of `d0379f4c` (the AG-001 baseline) and of this package, AI unconfigured and on, 3 alternating runs each. **Advisory only.**

| Build | AI | Idle PSS | Threads | Idle CPU per 10 s |
|---|---|---|---|---|
| `d0379f4c` (AG-001) | Unconfigured | 135.7 to 136.2 MiB | 19, 19, 19 | 50 to 60 ms |
| `d0379f4c` (AG-001) | On | 133.5 to 136.8 MiB | 19, 19, 19 | 50 ms |
| AG-004 | Unconfigured | 127.8 to 128.9 MiB | 19, 19, 19 | 40 to 50 ms |
| AG-004 | On | 127.7 to 129.4 MiB | 19, 19, 19 | 40 to 50 ms |

Threads and idle CPU are unchanged. The lower AG-004 memory is not claimed as a saving: the baseline was built from a separate checkout path and the difference has no cause in this change; what the measurement shows is that the package adds no idle memory or threads. This script is not the AG-001 harness, so compare rows of this table with each other, not with the AG-001 table.

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --no-fail-fast` (`CARGO_PROFILE_TEST_DEBUG=line-tables-only`, as CI) | All passed after the AG-003 corrections below |
| `python3 -m unittest discover -p 'test_*.py'` in `tools/ci`, `legacy_branding.py` | Passed |
| Docs build | Success, no broken links or anchors |

**AG-003 corrections (pushed as 50c1078e).** The Plan job refused the AG-002 and AG-003 pushes because `debug_addressed` and `agent_sessions` were not classified in `tools/ci/test-tiers.toml`, so their fast tier did not run in CI. The full local suite also found two fixtures those packages should have updated: the subsystem isolation list (`tests/subsystems.rs`) and the writer list (`tests/fixtures/writers.txt`, the audit files). All three are fixed; `agent_access` is classified with this package.

### Limits and questions for AG-006

- **Tasks in a session.** No operation class grants a task, so `sorite.run_task` is refused inside a session. Whether to add a `tasks.run` class (approved tasks named in the charter) is for the owner at AG-006.
- Endpoint changes are reported by the AI host (`agent_route_changed`); the caller carries only provider and model. The run set that calls it is AW-006.
- Only five built-in commands carry descriptors; launch, breakpoints, observation and the rest arrive as typed agent operations in AG-007 and AG-008, not as commands.
- The resolved toolchain is part of the fingerprint only for configurations with a `toolchain` requirement; a program found on `PATH` at launch is covered by revalidation in AG-007.
- Evidence is from this Linux virtual machine; macOS and Windows run the tests in CI.

## AG-005: Interruption, takeover, revocation and cleanup engine {#ag-005}

Every way an agent session ends now runs one cleanup, in the order of [specification section 7.2](../architecture/platform/agentic-operation.md#72-cleanup), and takeover hands live resources to the person before cleanup can reach them. Agents still have no operation class allowed (AG-006 decides); the agent-held launch used here is test-only (amendment 2).

### What changed

| Area | Change |
|---|---|
| Cleanup | `Ide::agent_cleanup_tick` runs after the debugger's poll, only when agent sessions exist. Per Draining session: agent breakpoints, then debug sessions the session still holds (a protocol stop, children with their parents, plus children the ledger does not name), test runs, captures, language-server holds, then the session's own temporary folder (`<config>/agent-temp/<id>`, deleted on its own thread; any other path is left and reported). Past `CLEANUP_STEP_DEADLINE` (5 s) the session's process trees are killed by holder; `CLEANUP_FORCE_GRACE` (2 s) later a session still running is reported as a failure. Operations still in flight at the deadline are settled as "outcome unknown". Finally any tree the supervisor still records for the holder is killed, the report is sealed into the audit and the session closes. Each pass acts only on what the ledger still holds, so a second pass is a no-op |
| Reconciliation | A debug session an active session owns that ended on its own (adapter crash, program exit) or that is no longer held by it leaves the ledger and its budget, with an audit record |
| Late results | `result_arrived`: an answer is delivered only at the generation it was dispatched under and while the session can receive it. Otherwise it is dropped, recorded (`Stale`, "late result") and listed for the person in `AgentSessionView::late`, marked "effect possible" for state-changing classes and "unknown" when cleanup settled it |
| Takeover | `take_over_agent_session` freezes the agent (generation bump), reconciles each ledger entry with the debugger, then hands live sessions (children included) and their adapter process trees to the person (`Holder::Person` on the session and on the supervisor's tree record, `ProcessHandle::set_holder`). Breakpoints are kept and reported as "from agent session N"; ended sessions leave the ledger. Only then does the session end, so cleanup, a stop by holder or a stale operation cannot reach anything transferred |
| Shutdown | `agent_sessions_shutdown` ends every session and runs the ask, force and settle passes at once without waiting; the debugger's shutdown then ends what is left |
| Wakeups | `agent_sessions_deadline` in `next_wakeup`: the nearest expiry, or every 50 ms while a session drains. `None` without sessions |
| Bounds | Late results 32 per session (oldest dropped), cleanup report `MAX_LEDGER + 32` lines, closed sessions trimmed on close as well as on approval |

### Tests

New, `crates/ide-core/tests/agent_cleanup.rs` (15, fast tier, fake debug adapter):

| Test | What it proves |
|---|---|
| `completion_…`, `ending_by_the_person_…`, `an_interrupted_then_ended_…`, `expiry_…`, `revocation_cleans_up` | Each end: the agent's session and trees are gone; the person's paused session, its breakpoint and a folder outside the temporary folder are untouched; the temporary folder is deleted; one sealed report; cleanup again changes nothing |
| `an_adapter_crash_leaves_nothing_owned` | `--crash-on-continue`: the ledger drops the session, no tree left, the session stays active |
| `a_program_that_ends_on_its_own_leaves_nothing_owned` | The program runs to its end: same |
| `an_adapter_that_ignores_the_stop_is_forced_after_the_deadline` | `--ignore-disconnect --no-terminate`: forced termination, the person's session untouched |
| `interrupt_with_requests_in_flight_delivers_nothing_late` | Nothing admitted after the interrupt at either generation; both answers dropped and listed; an answer from before an interrupt is not delivered after a resume; a current one is |
| `a_step_dispatched_before_an_interrupt_is_reported_to_the_person_not_the_agent` | The step still moves the program; the agent does not get it; the person sees it as an effect |
| `operations_still_in_flight_at_the_deadline_are_settled_as_unknown` | Draining waits, then settles and closes |
| `takeover_hands_the_session_to_the_person_and_cleanup_cannot_touch_it` | Rights end at once; the session and its tree are the person's; a stop by the agent's holder and a pass 10 minutes later change nothing; the person steps it |
| `a_hundred_session_cycles_leak_nothing` | 100 sessions (10 with debug sessions), each with a temporary folder and an operation in flight: no tree, live session or folder left, closed sessions bounded |
| `typing_stays_responsive_while_an_agent_adapter_stalls` | A step stalled 3 s in the adapter and the session ended meanwhile: the worst keystroke plus poll stays under 1 s (measured a few milliseconds here; advisory) |
| `shutdown_ends_and_cleans_up_every_agent_session` | Every session closed as `Shutdown`, no tree outlives it |

### Platforms

| Platform | Ending trees on cleanup | If Sorite itself crashes |
|---|---|---|
| Linux, macOS | Process group signal, by the supervisor's holder record | Agent breakpoints and sessions are not persisted. Nothing ties adapter process groups to Sorite's life: an adapter whose standard input closes usually exits, but one that does not keeps running; a process that starts its own session (`setsid`) leaves the group |
| Windows | Job object per tree | Kill-on-close jobs end with Sorite. Without E-02 (suspended start before job assignment, approved in principle, not implemented) a child started in the moment before assignment can escape; no new exception is requested |

Evidence is from this Linux virtual machine; macOS and Windows run the tests in CI.

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --test agent_cleanup` | 15 passed |
| `cargo test -p ide-core --features testing --no-fail-fast` (line tables only, as CI) | All passed, after updating two AG-003 tests for the new behaviour: the sealed audit gains its cleanup report record, and an ended session's breakpoint leaves the ledger at once while operations in flight keep it draining |
| `cargo test -p ide-process -p ide-debug` | Passed |
| `python3 -m unittest discover -p 'test_*.py'` in `tools/ci`, `legacy_branding.py` | Passed |

### Limits

- Agent breakpoints, test runs and captures do not exist yet (AG-007, AG-013, AG-014): cleanup removes them from the ledger and reports them; their subsystems' stop calls arrive with those packages.
- Nothing in a product build dispatches agent operations yet, so `result_arrived` is reached from tests; AG-008 routes execution control through it.
- The "interrupted" summary turn in the run's conversation on shutdown belongs to the AI host's conversation (AW queue); the session's sealed report records the shutdown.

## AG-006: Checkpoint A {#ag-006}

Stage A (AG-001 to AG-005) is complete. **Every agent operation class is still denied by policy**; agent debugger access is reachable only from test builds (the held launch is `cfg(testing)`). This section is the evidence for the owner's decision on ADRs 0076 and 0077; nothing in it changes the access rule.

### Mandatory tests from the security assessment

Against [the assessment's list](./agentic-operation-security.md#mandatory-tests-before-the-access-rule-changes):

| # | Test | Stage A evidence | Status |
|---|---|---|---|
| 1 | Decision table | `agent_access::the_charter_rule_decides_layer_by_layer` (caller, charter, class, ownership, generation, budget, trust, epoch), `access` table | Covered |
| 2 | Forged and replayed context | `agent_access::forged_replayed_and_lost_contexts_are_refused` | Covered |
| 3 | DAP allow-list over the agent path | `ide-debug` `agent::tests` (every request the session sends is classified; prohibited requests refused), `agent_observe::every_request_the_agent_path_causes_is_on_the_allow_list` | Covered ([AG-008](#ag-008)) |
| 4 | Person isolation | `debug_addressed` (AG-002: focus, caret, editor, the person's program), `agent_cleanup` (session, breakpoint, files after every end) | Covered for what agents can reach now; rerun per operation in AG-007 and AG-008 |
| 5 | Cleanup after every end and crash | `agent_cleanup` (completion, expiry, revocation, interruption, adapter crash, program end, forced stop) | Covered; [platform limits](#ag-005) |
| 6 | Interruption and stale results | `agent_cleanup::interrupt_with_requests_in_flight_delivers_nothing_late`, AG-003 generation tests, `agent_observe::an_answer_after_an_interrupt_is_never_delivered_to_the_agent` | Covered with real DAP answers ([AG-008](#ag-008)) |
| 7 | Injection corpus | AG-011 | Stage B |
| 8 | Budgets | `agent_sessions::per_session_budgets_end_or_refuse`, `aggregate_limits_hold_across_sessions`, `agent_access::budgets_and_generation_are_checked_in_the_access_check` | Covered |
| 9 | AI disabled | `with_ai_off_*` in `agent_sessions` and `agent_access`; idle A/B in [AG-004](#ag-004) | Covered |
| 10 | Responsiveness while an adapter stalls | `agent_cleanup::typing_stays_responsive_while_an_agent_adapter_stalls` | Covered (advisory figure) |
| 11 | Breakpoint evaluation refused | Agent breakpoints arrive in AG-007 | Stage B |
| 12 | Alternative paths (`run_task`, every tool, nested calls) | `agent_access::every_agent_tool_in_a_session_goes_through_the_charter`, `forged_replayed_…` (delegation) | Covered |
| 13 | Effective fingerprints | `agent_access::effective_fingerprints_follow_what_would_actually_run`, `a_toolchain_resolving_differently_invalidates_the_entry` | Covered; the launch refusal itself is AG-007 |
| 14 | In-flight effects and takeover | `agent_cleanup::a_step_dispatched_before_an_interrupt_…`, `takeover_hands_the_session_to_the_person_…` | Covered |
| 15 | Aggregate limits, monotonic time | `agent_sessions::aggregate_limits_hold_across_sessions`, `expiry_follows_the_monotonic_clock` (only `Instant` is read) | Covered; counting children of agent launches is AG-007 |
| 16 | Refusal flood; audit failure | `a_refusal_flood_ends_the_session`, `a_full_audit_pauses_the_session_where_the_person_sees_it`, `an_audit_that_cannot_be_saved_is_reported_to_the_person` (added here) | Covered |
| 17 | Adapter inspection policy | `agent_observe::unknown_adapters_versions_and_requests_are_refused`, `a_getter_is_never_evaluated_by_any_allowed_request` (fake adapter) | Covered for the test adapter; no real adapter verified yet ([AG-008](#ag-008)) |
| 18 | Policy versus enablement | `agent_access::no_operation_class_is_allowed_to_agents_before_the_owner_decides`; held launch compiled only with `testing` | Covered for today's rule; the switch and its test come with the policy change if ADR 0077 is accepted |

### Measurements

Against the [Phase 3 baseline](./phase-4-validation.md#baseline): AI on or off and with the subsystem absent, idle memory, threads (19) and idle CPU do not change ([AG-001](#ag-001), [AG-004](#ag-004)). Owner-thread work per agent call is bookkeeping; cleanup sends requests and signals only.

### Open findings and questions

- **Tasks in a session.** `sorite.run_task` is refused in a session because no class grants tasks. Owner question: add a `tasks.run` class naming approved tasks in the charter, or keep tasks out of agent sessions.
- **Crash cleanup on Linux and macOS.** Nothing ties adapter process groups to Sorite's life; a Sorite crash can leave one running. Windows depends on E-02 for the start window.
- **Late results** are routed through real execution control since [AG-008](#ag-008).

### CI

| Run | Result |
|---|---|
| Extended dispatch on `7d118ed9` (run 50329761753) | 37 jobs passed over three attempts (attempt 1: Maven Central 429 in coverage, infrastructure; attempts 2 and 3 for cancelled legs). Not passed: Native workflows and Real tools (langs) on macOS were cancelled after 15 minutes without a runner in all three attempts, so they have no result here (infrastructure, recorded as not verified, not as passed). Real tools (cpp) on macOS passed in attempt 3. |

### Owner decision (2026-12-18) {#ag-006-decision}

Rowan accepted [ADR 0076](../adr/0076-bounded-agent-sessions.md) and [ADR 0077](../adr/0077-controlled-agentic-debugging.md) as proposed, including every security amendment approved earlier, and approved Stage B of agentic debugging. Conditions, recorded in both ADRs:

- Agent debugger access stays restricted to controlled test builds until AG-011 validation and an explicit acceptance at AG-012.
- Production builds cannot enable the test-only access path through configuration or environment variables.
- Every operation keeps the charter's restrictions, ownership, caller identity and generation checks.
- Unknown or unverified debug adapter inspection capabilities fail closed.
- Interruption, takeover and cleanup cannot affect resources the person owns.
- The outstanding process containment limits (crash cleanup on Linux and macOS, E-02 on Windows) stay documented and are resolved or explicitly assessed before production enablement.
- The guarantees with AI turned off stay intact.

The two questions on the card that the answer did not address keep their recommended defaults: tasks stay out of agent sessions (no `tasks.run` class) until AG-013 asks again, and P4-030 to P4-032 stay in the queue for the P4-006 checkpoint. The access policy itself does not change here: no agent operation class is allowed in product builds; AG-007 and AG-008 add the classes they need for test builds only.

## AG-007: Agent launches and agent breakpoints {#ag-007}

An agent in a session can now debug a run configuration its charter names and keep its own temporary breakpoints, **in test builds only**. Product builds still allow agents no operation class: `access::AGENT_TEST_BUILD` is `cfg!(any(test, feature = "testing"))`, a compile-time constant that no setting or environment variable reaches, and a new CI step checks that no shipped binary turns `ide-core/testing` on.

### What changed

| Area | Change |
|---|---|
| Access policy | `agent_class_allowed_in(class, test_build)`: `debug.launch` and `debug.breakpoints` only when `test_build`; every class stays denied in product builds. The refusal names AG-012. An admitted `DebuggerControl` request with its agent operation skips the generic agent caller rule; the charter rule decides |
| Launch | `Ide::agent_debug_launch(cx, configuration)`: the configuration and every component must be in the charter at their approved effective fingerprint; folders trusted; components are programs under a debugger only (no build step, no steps before, no task, no attach). The agent names nothing else. Runs through the person's run path (`start_run_configuration_held`) with `Holder::AgentSession`, never takes focus, and the session owns the debug session |
| One live agent debug session (D4) | The aggregate `DebugSessions` limit of 1 covers children: a child an adapter asks for under an agent-held session is admitted through the same budget, so while the parent is live it is refused and the adapter told so |
| Breakpoint layer | `ide_core::agent_debug` (part of the agent session subsystem): per session, never saved. Source lines in an open folder and function names; an optional plain hit count (1 to 1,000,000). Refused: conditions, expression hit counts, logpoints, line 0, files outside every folder, places where the person has a breakpoint, duplicates, places the person removed. Budget 16 by default |
| What a session is sent | The person's sessions: the person's breakpoints only. Agent-held sessions: the person's plain breakpoints, plus the session's enabled layer; the person's conditional breakpoints, expression hit counts and logpoints are withheld (`agent_withheld_breakpoints` tells the agent which) unless the charter includes them (`include_conditional_breakpoints`, part of the charter fingerprint). Sets are computed per debug session (`send_breakpoints`), so a change resends only to the sessions it concerns and never saves |
| Person's control | `remove_agent_breakpoint` remembers the place (normalised path and, where the adapter moved it, the line it moved to; function by trimmed name; up to 256 places) and the agent cannot set it again in that session (D5). `set_agent_breakpoint_enabled` disables one; the agent cannot enable it |
| Stop cause | `agent_stop_cause(session, path, line)`: the session's own breakpoint, the person's (`user_breakpoint`), or other. AG-008 puts it into the agent's stop reports |
| Takeover | The layer's breakpoints stay in the debug sessions handed to the person, labelled "from agent session N" (`kept_agent_breakpoints`), until those sessions end; never saved. The person removes one, or keeps it as their own (`release_kept_agent_breakpoint(.., as_mine)`, saved as a plain breakpoint with its hit count). With no live session handed over they are removed and reported so |
| Cleanup | Step 2 now empties the layer and resends to the session's debug sessions before they are stopped |
| Release check | `tools/ci/release_features.py` (Unsafe boundary job): `cargo metadata` feature resolution for `sorite-desktop`, `sorite-preview-host` and `sorite-desktop-web` must not enable `ide-core/testing` |

### Tests

New, `crates/ide-core/tests/agent_debug.rs` (11, fast tier, fake provider and fake debug adapter):

| Test | What it proves |
|---|---|
| `an_agent_launches_only_a_chartered_unchanged_configuration_held_by_its_session` | Unchartered configuration refused; launch held by the session, in its ledger, no focus; a second launch refused by the one-session limit; an edited configuration refused as changed |
| `an_untrusted_folder_or_ai_switched_off_refuses_every_agent_debug_operation` | Launch and breakpoints refused after trust is revoked or AI is switched off; nothing starts |
| `agent_breakpoints_refuse_code_in_the_debuggee_and_the_persons_places` | Condition, expression and zero hit counts, logpoint, line 0, the person's plain and conditional lines, a file outside the folders, a duplicate; a plain hit count accepted |
| `the_breakpoint_budget_holds_and_an_agents_own_removal_frees_it` | Budget 1 holds; the agent's own removal frees it and does not stick |
| `the_layer_reaches_only_the_agents_session_and_the_persons_breakpoints_stay_byte_identical` | With the person's session running: the agent's session stops at 3 (its own), 4 (the person's plain) and 5 (its function breakpoint), never at the withheld conditional 2; the person's session stops only at its own; stop causes; the person's breakpoints and `breakpoints.toml` byte-identical |
| `a_breakpoint_the_person_removed_cannot_come_back_even_by_another_path` | Disabled breakpoints stop nothing; after the person removes one, the same place is refused, also through a symbolic link (Unix) |
| `a_child_session_counts_against_the_one_live_agent_debug_session` | `--server --child`: the child is refused, one session in the ledger |
| `takeover_keeps_the_agents_breakpoints_labelled_in_the_handed_sessions_and_never_saves_them` | Kept and labelled; removing one changes the run; the kept one still stops it; nothing saved; the kept set goes when the session ends |
| `a_kept_breakpoint_the_person_keeps_becomes_their_own_and_is_saved` | Conversion to the person's own breakpoint, with its hit count |
| `takeover_with_no_live_debug_session_removes_the_agents_breakpoints` | Removed and reported; the person's store empty |
| `ending_the_session_removes_its_breakpoints_and_stops_only_its_own_debug_session` | Cleanup: layer empty, agent session stopped, the person's paused session untouched and still stops only at its own; `breakpoints.toml` unchanged |

Changed: `agent_access::product_builds_allow_agents_no_operation_class` (every class false for product builds, exactly launch and breakpoints for test builds), and the policy refusal message.

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --no-fail-fast` (line tables only, as CI) | 860 passed, 0 failed |
| `python3 tools/ci/release_features.py`; `python3 -m unittest discover -p 'test_*.py'` in `tools/ci` | "release features: ok (3 products)"; 89 passed |
| `python3 tools/ci/selection.py check-tiers` | Passed |

### Limits

- Agent operations are typed core methods. Their capability entries (JSON Schemas, registered by the AI host only while an agent session exists) arrive with execution control in AG-008, where the run's tool view is refreshed on charter approval; no model can call them before then.
- Native rendering (agent breakpoints in the gutter and the Breakpoints view, the charter dialog's "include conditional breakpoints" choice, the kept label) is AG-010's.
- A child that a handed-over session starts after the takeover gets the person's breakpoints only, not the kept ones.
- Launch covers debugger components that name their program. A component that builds first is refused until tasks are allowed in agent sessions (AG-013).
- No user documentation page: agentic debugging is not in product builds until AG-012. The guide and screenshots come with the native views (AG-010) and the AG-012 acceptance.

## AG-008: Execution control, negotiated inspection and read-only observation {#ag-008}

An agent in a session can now continue, pause and step the debug session it launched, read its threads, stack, scopes, variables, loaded sources, sources, output and disassembly within budgets, and end it, **in test builds only**. It can read a person's debug session only when the person shares that session, and never controls it. Every agent operation is now also a tool the model can call, registered only while an agent session is active. Product builds still allow agents no operation class, and no real debug adapter is verified yet, so even a test build refuses an agent debug session with a real adapter.

### What changed

| Area | Change |
|---|---|
| Access policy | Test builds add `debug.observe`, `debug.observe.user`, `debug.execution`, `debug.disassembly` and `debug.terminate` (seven classes with AG-007's two). Product builds: none. `prediction.compare` and `tests.run` stay denied everywhere |
| DAP allow-list (ADR 0077) | `ide_debug::agent`: a closed list of the requests an agent-held session may send (launch sequence, breakpoints, `threads`, `stackTrace`, `scopes`, `variables`, `loadedSources`, `source`, `continue`, `next`, `stepIn`, `stepOut`, `pause`, `disassemble`, `disconnect`, `terminate`), and a list of the requests only the person's sessions send, each with its reason (`attach`, `evaluate`, `exceptionInfo`, `readMemory`, `dataBreakpointInfo`, `setDataBreakpoints`). `Session::send` refuses anything else for an agent holder before it reaches the adapter, and refuses `granularity` and `targetId` on steps (no instruction stepping, no step-in targets). A source scan test requires every request literal the session can send to be in exactly one list; `setVariable`, `setExpression`, `writeMemory`, `goto`, `restartFrame` and custom requests are in neither and cannot be sent |
| Verified adapter policy (amendment 4) | `ide_core::agent_observe`: per adapter id and version range, the inspection requests a named test verified to run no getter and call no function. `LaunchPlan.adapter_version` (provider contract 3.15) carries the version; providers report none yet. An agent launch with an adapter or version not in the table is refused before anything starts ("not verified"); a read the table does not list for that adapter is refused, not emulated. Product table: empty. Test builds add the fake adapter (`fake`, any version) and a versioned double (`fake-versioned`, 1.2 up to 2, four requests) |
| Execution control | `agent_resume(cx, target, Resume)` and `agent_pause`: addressed by session, thread and stop generation (a stale stop is refused naming the current one); counted against the stop budget; dispatched as operations in flight. The stop that follows becomes a stop report (`agent_observe_tick`, from the cleanup tick) with the new stop generation, reason, thread, place and cause (`own_breakpoint`, `user_breakpoint`, other), or "ended". Reports wait up to 2 s for the stopped frame's place; at most 32 are kept (older ones dropped and counted). Answers after an interrupt or takeover are never delivered (`result_arrived`) |
| Inspection | `agent_observe(cx, ObserveRequest)`: capabilities, stops, threads, stack (paged), scopes, variables (paged), loaded sources, source, output (from an offset) and disassembly. Reads go through the paths the Debugger view uses, with `ViewEffects::None`, so focus, caret and editors never move. Incomplete reads answer `complete: false` (ask again); each ask is counted. Pages at most 200 items; names, values and types cut to 1,024 characters and marked truncated; each answer is cut to the call's output cap (halving the list) and counted against the session's output budget. Registers scopes are never listed or read. Variables are read only under a scope or variable reached at that stop. Lazy values (getters) come back unexpanded with `requires_function_evaluation` |
| The person's sessions (D7) | `grant_agent_observe(session, debug)` lets one agent session read one of the person's running debug sessions (up to 4 grants per agent session) until it ends or `revoke_agent_observe`. Reads are counted as `debug.observe.user`; only the frame the person selected and only what their view already loaded are returned (`not_loaded` otherwise); control and termination are always refused |
| Termination | `agent_terminate`: only an agent-held session; the existing stop path (disconnect, then the supervisor's process-tree stop). Ending one that already ended answers without effect |
| Tools (ADR 0051) | `ide_core::agent_debug_tools`: `sorite.debug_launch`, `debug_set_breakpoint`, `debug_remove_breakpoint`, `debug_control`, `debug_read`, `debug_terminate`, with JSON Schemas. Registered only while an agent session is active, AI is on and the build allows agent debugging (`agent_tools_sync` on charter approval, on the cleanup tick and when AI is switched off); the run's tool view is refreshed. Each handler checks access with its operation class against the charter (new `ToolAccess::Charter`); `debug_read` is a `Debugger` query, so the run must also hold the person's "share debugger state" grant before the model is offered it |
| Fake adapter | `--note <text>` adds a `note` local (injection tests) |

### Tests

New, `crates/ide-core/tests/agent_observe.rs` (10, fast tier, fake provider and fake debug adapter recording every request):

| Test | What it proves |
|---|---|
| `every_request_the_agent_path_causes_is_on_the_allow_list` | A full agent run (launch, breakpoints, every read, steps, pause, terminate): every request the adapter received is in `AGENT_REQUESTS` |
| `a_getter_is_never_evaluated_by_any_allowed_request` | The getter local comes back unexpanded with `requires_function_evaluation`, also when asked for directly; the adapter never receives `evaluate` or a `variables` request for it |
| `unknown_adapters_versions_and_requests_are_refused` | Unknown adapter, version outside the range and no version: launch refused, nothing started. Verified version: reads in the table work, `loadedSources` and `disassemble` refused |
| `stops_are_addressed_by_generation_and_reported_with_their_cause` | Stale stop refused; each step reports the new stop and its cause; the program's end is reported |
| `an_answer_after_an_interrupt_is_never_delivered_to_the_agent` | A step dispatched before an interrupt: its effect happens, it is listed late, never reported after the session resumes |
| `focus_caret_and_editors_never_move_for_agent_operations` | With the person's session paused: agent launch, reads and a step emit no navigation, leave the focused session and the person's stop as they were |
| `the_persons_session_is_read_only_with_a_grant_and_never_controlled` | Refused without a grant; with one, reads return only what the person's view loaded; control and terminate refused; the person's session unchanged; revoked means refused again; an agent's own session cannot be granted |
| `injected_text_in_values_and_output_reaches_the_model_only_as_bounded_data` | Instruction-like and 5,000-character values and output come back as JSON string data, cut and marked truncated; no tool runs |
| `output_and_stop_budgets_hold` | The per-call cap cuts a 40-item page and marks it truncated; the total output budget then refuses reads; the stop budget refuses a second step |
| `the_agent_tools_exist_only_while_a_session_is_active_and_answer_through_the_charter` | No agent tool before a session, after it ends or with AI off; with one, the tools answer through the charter |

Also: `ide-debug` `agent::tests` (2: every request literal classified once; prohibited requests refused). Changed: `agent_access::product_builds_allow_agents_no_operation_class` (seven classes in test builds), `the_charter_rule_decides_layer_by_layer` (allowed in the test build, never in product builds) and `every_agent_tool_in_a_session_goes_through_the_charter` (the agent's tools with well-formed arguments, each accounted).

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy -p ide-core --all-targets --features testing -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --no-fail-fast` (line tables only, as CI) | 870 passed, 0 failed |
| `cargo test -p ide-debug -p ide-ai -p ide-language-api -p ide-languages`; `cargo test -p ide-workbench --test debugger` | 308 passed; 7 passed |
| `cargo check --all-targets --locked` in `apps/desktop-web/session-host` | Clean |
| `python3 tools/ci/release_features.py`; `python3 -m unittest discover -p 'test_*.py'` in `tools/ci`; `selection.py check-tiers`; `legacy_branding.py` | ok (3 products); 89 passed; passed; ok |

### Limits

- **No real adapter is verified.** The product policy table is empty and providers report no adapter version, so every agent launch with a real adapter is refused (fail closed). Verifying real adapters (getter fixtures per runtime, in the extended real-toolchain CI) is AG-011's, and each entry names its test.
- Reads are polled: an incomplete read answers "ask again" and every ask counts against the operations budget.
- The reports of a session that has ended are read under `debug.launch`, since the ended session has left the ledger.
- `debug.observe.user` returns only what the person's view has loaded; it never asks the adapter for more.
- Native rendering (stop reports, shared sessions, the grant control) is AG-010's; no user documentation page until agentic debugging reaches product builds (AG-012).
- Platforms: Linux x86_64 locally; the other platforms through the fast tier on CI.

## AG-009: Evidence, prediction comparison and diagnosis {#ag-009}

What an agent sees, what Sorite predicts and what the model concludes are now separate typed records, **in test builds only**. The core compares a prediction with what actually ran; the model gets the result and does not compute it. A diagnosis is a list of claims, each citing evidence ids. Each time it is read, the core says which claims current observations support. A fix proposed with a diagnosis carries it into the person's review as hypotheses, never as fact, and only the person can apply it. Verification test runs are not in this package: test runs are tasks, which stay out of agent sessions until AG-013 (owner decision at AG-006).

### What changed

| Area | Change |
|---|---|
| Evidence contract | `ide_contracts::wire` (`evidence.rs`), shared with P4-027 and P4-034: `EvidenceRecord` of kind `Observed` (subsystem, resource, stop or run generation, time, value hash, summary; never the value), `Predicted` (method, provider, source revision, resource and stop, why undecided) or `Hypothesis` (run, turn, claim, cited ids). `Citation` (current, predicted, stale, hypothesis, unknown), `Support` (supported, prediction only, unsupported with a reason) and `Comparison` (agrees, differs, predicted unknown, not observed). A record never changes kind |
| Observed records | `ide_core::agent_evidence` (agent session subsystem): every completed agent read of a debug session (except capabilities) is recorded at the session's stop generation, and the answer carries its `evidence` id. At most 256 records per session; the oldest are dropped and counted |
| Prediction for an agent's stop | `Ide::agent_predict(cx, session, stop)` (`prediction.compare` class, the agent's own session only, adapter verified for `scopes` and `variables`): the selected frame's locals are loaded through the agent's session if needed, then the language provider predicts on a worker thread. This is a separate slot from the person's prediction view, so neither cancels the other and the person's view never shows the agent's prediction. The person's prediction settings apply. The result is a predicted record; asking again at the same stop returns the same record |
| Comparison | `Ide::agent_compare(cx, session, predicted, stop)`: the core takes the statements on the predicted path that ran before the current line. For each predicted variable it takes the last predicted value and compares it with the local now. It is `predictedUnknown` when nothing has run yet, when the program left the predicted path, when a line ran more than once, or after a statement the prediction could not decide. It is `notObserved` when the variable is not a local, needs code to read, or its text is not an exact value for that language. Values are compared in a canonical form (integers in decimal with type suffixes dropped, `true`, `false`, `null`). The comparison is an observed record |
| Diagnosis | `Ide::agent_diagnose(cx, claims)`: 1 to 16 claims of 1 to 1,024 characters, each citing up to 16 ids. Each claim becomes a hypothesis record. `agent_diagnosis(session, id)` resolves the citations again on every read, so a resume makes the stop's observations stale. A claim is supported only by a current observation; one citing only predictions is "prediction only"; one citing nothing, or anything stale, unknown or another hypothesis, is unsupported. 8 diagnoses are kept per session |
| Proposals | `Ide::agent_propose(cx, proposal, diagnosis)` and the tool `sorite.propose_fix` (the `sorite.propose_edit` plan plus `diagnosis`) put each claim first in the proposal's evidence as "Agent hypothesis (support): claim". The proposal goes through the person's existing review; `approve_proposal` refuses any approver but the person |
| Tools | `sorite.debug_predict` and `sorite.debug_compare` (debugger reads: they also need the person's "share debugger state" grant), `sorite.diagnose` and `sorite.propose_fix` (charter). Like the AG-008 tools, they are registered only while an agent session is active |
| Access policy | Test builds add `prediction.compare` (eight classes). `tests.run` stays denied in every build. Product builds: none |

### Tests

New, `crates/ide-core/tests/agent_evidence.rs` (8, fast tier, fake adapter and a fake prediction provider):

| Test | What it proves |
|---|---|
| `the_core_compares_a_prediction_with_what_ran` | The person's prediction view stays hidden. At the same stop: undecided. After one step: `agrees`, and `notObserved` for a name that is not a local. After a mispredicted line: `differs` (99 predicted, 4 observed). Past the predicted path: undecided. The comparison is an observed record and the prediction a predicted one |
| `an_undecided_statement_leaves_what_follows_undecided` | After an undecided statement, later assignments are undecided, naming the line |
| `a_hypothesis_is_never_stored_or_reported_as_observed` | Support for prediction-only, observed, uncited and unknown citations. Every claim is a hypothesis record. A claim citing a hypothesis is unsupported. Text, claim-count and empty bounds are enforced |
| `stale_evidence_after_resume_is_marked_stale` | Supported at the stop; after a step the same diagnosis cites stale evidence and is unsupported |
| `a_proposal_carries_the_diagnosis_and_the_agent_cannot_apply_it` | The proposal's evidence lists the hypotheses with their support before the agent's own notes. The diagnosis links to the proposal. The agent's approval is refused and nothing changes on disk |
| `the_fix_tool_carries_the_diagnosis_into_the_review` | Through the tools: `sorite.diagnose` reports support; `sorite.propose_fix` hands the person a proposal with the hypotheses; nothing is written |
| `prediction_is_refused_outside_the_charter_and_test_runs_stay_out` | Without `prediction.compare` in the charter, refused. `tests.run` is refused by the policy even when chartered |
| `the_persons_session_is_never_predicted_for_an_agent` | A person's session shared with the agent is readable, but not predicted for the agent |

Also: `ide-contracts` evidence unit tests (2: support rules, wire shape), `agent_evidence` unit test (value normalisation). Changed: `agent_access` (eight classes in test builds; the new tools in the every-tool test), `agent_observe` (the new tools' access kinds).

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy -p ide-core --all-targets --features testing -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --no-fail-fast` (line tables only, as CI) | 879 passed, 0 failed |
| `cargo test -p ide-contracts -p ide-ai` | 139 passed |

### Limits

- **Verification runs (`tests.run`) are AG-013's.** That package carries them: running the charter's tests after the person applies a fix, with results as observed evidence linked to the proposal. Re-running the approved debug configuration works today through `sorite.debug_launch`.
- Comparison is for the top frame's locals in the same file, by name, for values the language provider reads exactly (integers, booleans, null). Strings, floats, objects and anything else are `notObserved`.
- A line that runs more than once between the two stops (a loop) leaves its assignments undecided rather than guessed.
- Evidence and diagnoses live only as long as the agent session (bounded, never written to disk). Rendering the three kinds apart in the workbench is AG-010's.
- No real adapter is verified (AG-008), so all of this works only with the test adapter until AG-011.

### Windows correction after AG-009 (2026-12-18)

The first extended run on Windows after AG-007 to AG-009 (run 50404338361) failed every agent debug test that waits for an agent breakpoint (`agent_debug`, `agent_observe`, `agent_evidence`): the agent breakpoint layer resolved source paths with `std::fs::canonicalize`, which on Windows returns the `\\?\C:\…` form, so an agent breakpoint never matched the program's path and the run never stopped. The layer now uses `ide_core::workspace::canonicalize` like the rest of the core. Push runs do not run the Windows Rust job, which is why it was found only by the extended run.

## AG-010: Native agent session views {#ag-010}

Date 2026-12-19. The person's controls and views for agent sessions are now native, on the unified shell, **in test builds only** (agent sessions cannot be created in a product build until the owner accepts AG-012). Spec section 9 ("Notifications and native UI"); ADR 0076; the AW amendment places the run controls in the Agents window (AW-009).

### What changed

| Area | Change |
|---|---|
| Requests | `Ide::agent_request_charter(run, request)`: an agent run asks for a session. The host builds the charter dialog's draft (AG-003) bound to the run's own tool caller and route; nothing in the request names the run. Refused in product builds (a compile-time fact), while AI is off, for an ended run and while the run already has a live session. `agent_charter_request`, `agent_decline_charter`, `agent_approve_charter_request(run, edited)`: approval keeps the host's run and route and only narrows what was asked (folders, configurations, tests and classes outside the request are dropped) |
| Tool binding | On approval and after every transition the run's tools are bound to its live session at the session's current generation (`AgentTools::agent_binding`), so calls issued before an interrupt, resume or takeover are stale. Ending unbinds |
| Audit export | `Ide::agent_audit_export_to(id, path)`: the audit as JSON (format 1, the same as the sealed file: charter, state, records labelled metadata or runtime evidence), to a new file only |
| Charter dialog | `Dialog::AgentCharter`, a reserved first-party modal opened from the run card (**Review Session Request…**). The agent's words are framed ("The agent says:", quoted, italic) and grant nothing. Every field is editable: classes (in the person's words), folders, configurations, tests, limits (minutes, operations, state-changing operations, breakpoints, launches, stops; held to the maxima), and two choices that default off: record runtime values, include conditional breakpoints and logpoints (amendment 1). What the request named that does not exist is listed as never granted. **Approve Session**, **Decline**, **Later** |
| Status bar indicator | Reserved first-party chrome, first on the left, drawn by the shell and not in the status bar's item menu, so neither agent output nor the person's bar choices hide it: "Agent session N: state" with **Interrupt** or **Resume**, **Take Over** and **End** (keyboard reachable, named with the session). Draws nothing without a live session |
| Agents window | The run card's session part (`agent_session_ui::session_card`): state, minutes left, operations in flight, budgets, the charter's grants, owned resources, its breakpoints, how many of the person's conditional breakpoints are withheld, results the agent did not get after an interrupt or takeover ("may have taken effect", "outcome unknown"), the audit-full pause, **Evidence** (each row says Observed, Predicted or Hypothesis in words; colour only repeats it) and **Audit** (newest 100 records, each labelled "Audit" or "Runtime value", **Export Audit…**) |
| Agent breakpoints | Editor gutter: a diamond in the information colour (outlined when off or kept), not the person's disc, beside the person's mark when both are on a line (`MarkShape::Diamond`). Breakpoints view: an "Agent session breakpoints" group after the person's, each named "Agent breakpoint, agent session N main.rs:2" (or "Kept agent breakpoint…"), with on/off, remove (the session cannot set one there again) and, for kept ones, **Keep as Mine** |
| Debug sessions | A session an agent session holds is listed as "label (agent session N)" |
| Read models | `ide-workbench` `model::agents` (session rows with audit, evidence, late results, breakpoints, charter lines; runs keyed to sessions by the run's tool caller), `model::debug` (`Marks.agent_breakpoints`, `DebugView.agent_breakpoints`, three intents). `Ide::agent_session_states` reads ids and states without copying audits, for the status bar and editor marks |

### Tests

| Requirement | Test |
|---|---|
| Request, decline, approve narrowed (another class, run and route not taken), binding at the current generation, one session per run, transition rebinding, audit export to a new file only, unbinding on end, AI off refuses | `ide-core/tests/agent_runs.rs` `a_run_asks_for_an_agent_session_and_the_person_decides` |
| Dialog (framed words, minimal defaults, Later keeps the request, narrowing), status bar indicator and its controls, agent breakpoint as a gutter diamond and a named row, interrupt from the bar, audit listed and exported, indicator gone after the end | `apps/desktop ui_tests::agent_sessions_are_chartered_shown_and_controlled_natively` |
| Charter dialog and live session, dark and light | `shell::the_agent_session_scenes_in_both_themes` (`agent-session-{dark,light}-{charter,session}.scene`) |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --no-fail-fast` | Passed |
| `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | 252 passed, 8 ignored |
| `cargo test -p ide-workbench -p ide-ai -p ide-editor-view`; UI inventory | Passed |
| `apps/desktop-web/session-host`: fmt, clippy | Clean |
| check-tiers, legacy branding | Success |

### Platforms

Linux x86_64 (local VM, X11 under Xvfb). Windows and macOS: CI. Physical machines and screen readers: FINAL-000 (ADR 0098).

### Performance

Not measured. Nothing is created, drawn or polled without an agent session; the indicator and editor marks read ids and states only (no audit copies). The binding check walks the run set (at most 24 slots) on the agent session poll, which runs only while the subsystem exists.

### Limits

- No user documentation page or screenshots yet: agentic debugging is not in product builds until AG-012; the guide and pictures come with that acceptance (scenes above record the views).
- No agent tool asks for a charter yet: requests come from the host API. An agent-facing request tool and real adapters are AG-011's verification scope or later.
- The charter dialog edits only what the request named; a person cannot add grants the agent did not ask for.
- The indicator sits in the status bar; a very narrow window can clip it (the Agents window keeps the same controls).


## AG-011: Security review and adversarial validation {#ag-011}

**Done.** Real-adapter verification, the flooding adapter test, the measurements and the [independent review](#ag-011-review) are done, the review's findings are fixed or recorded, and the extended CI run on the fixes passed (see [CI](#ag-011-ci)). Agent debugger access stays limited to test builds until the owner's acceptance at AG-012.

### What changed

- **Adapter versions reach the policy, confirmed.** `ResolvedTool.version` (provider contract 3.16) carries a version the toolchain probe confirmed from the installation itself: the tool's own output, a sibling program's (lldb-dap prints none, so the probe runs `lldb --version` from the link-free folder of the same installation; probe rule field `program`), or a metadata file. A version read from path text never reaches it. The Rust and C++ providers report the lldb-dap (or gdb) version and the .NET provider the netcoredbg version as `LaunchPlan.adapter_version`. Python, Java and JavaScript report none, so they stay refused.
- **Product policy table.** Two entries, both `lldb-dap`, for `threads`, `stackTrace`, `scopes` and `variables` only, each keyed by the system it was verified on: 18.x on Linux (Ubuntu `lldb-18`) and 22.x on Windows (pinned LLVM 22.1.8). `evaluate`, `source`, `loadedSources` and `disassemble` stay unverified and refused. An lldb-dap the probe cannot date (Xcode's on macOS, a bare `lldb-dap` on PATH) is refused. Each entry names its test.
- **Agent-held lldb-dap never reads init files.** `initialize` for an agent-held lldb-dap carries `sourceInitFile: false` (and the later spelling `$__lldb_sourceInitFile`), so the person's `~/.lldbinit` formatters cannot run program code during agent reads. The person's own sessions are unchanged.
- **Agent function breakpoints name symbols only** (letters, digits, `_`, `::`, `.`, `$`, `~`, `<>,`): forms some debuggers evaluate, such as gdb's `*EXPR`, are refused.
- **Hardening from the review:** a call carrying an agent session binding without the agent as caller is refused; `approve_agent_charter` is test-build only like the request; a launch or breakpoint the ledger cannot take is stopped or withdrawn at once.
- **Windows CI.** The lldb-dap folder is `lldb-dap-22`, beside its `lldb.exe`.
- **Debug adapters keep a reserved discovery budget.** Discovery runs at most 16 version commands across all tools; on the Linux CI image the runtimes found first spent them, so `lldb --version` never ran and lldb-dap stayed undated (refused). `Limits.max_adapter_commands` (4) is spent only by tools of kind `debug-adapter`, so an adapter's version check is never crowded out (`ide-toolchains` `discovery::debug_adapters_keep_a_reserved_command_budget`). A failed version command leaves a note on the tool.
- **Fake adapter.** A program line `flood N` prints N 256-byte output events.

### Real adapters (mandatory test 17) {#ag-011-adapters}

Each fixture holds an object whose getter (method, property, formatter) writes a marker file. The test stops after the object exists and makes every request the agent path may make: every scope except registers, every child that is not lazy, three levels deep, at most 200 expansions. It also checks that the inspection actually read the object and its field, so a build without debug information cannot pass by showing nothing.

| Adapter | Test (`ide-core/tests/debug_real.rs`, ignored, real-toolchain CI) | Result | Policy |
|---|---|---|---|
| lldb-dap 18 (Linux) | `lldb_dap_inspection_never_runs_a_getter_in_rust`, `…_in_cpp`, `lldb_dap_agent_sessions_never_source_the_persons_lldbinit` | Getter never ran; a `~/.lldbinit` Python summary that calls the getter runs in the person's session (control) and not in the agent-held one (local VM; Linux CI) | Admitted on Linux, reads only |
| lldb-dap 22.1.8 (Windows) | Getter tests (the init-file fixture is Linux only: Windows locates `.lldbinit` from the profile folder, not `HOME`) | Getter never ran (Windows CI, extended run 50453552162) | Admitted on Windows, reads only |
| Xcode lldb-dap (macOS) | Same tests | Version unknown | Refused |
| debugpy 1.8.22 | `debugpy_inspection_is_refused_unless_it_runs_no_getter` | Extended CI run; refused whatever it shows (debugpy and netcoredbg are expected to evaluate properties when expanded) | Refused |
| netcoredbg 3.1.3 | `netcoredbg_inspection_is_refused_unless_it_runs_no_getter` | Extended CI run; refused whatever it shows (debugpy and netcoredbg are expected to evaluate properties when expanded) | Refused |
| java-debug, js-debug | None | No version reported | Refused |

Unit test `agent_observe::tests::only_verified_lldb_dap_versions_are_admitted` pins the table on each system: the version verified there admitted for the four reads; no version, 17, 19, 20.1.8, 23 and the other system's version refused; every other adapter refused.

### Mandatory tests 1 to 18

| # | Test | Evidence | Status |
|---|---|---|---|
| 1 | Decision table | `agent_access::the_charter_rule_decides_layer_by_layer`, `access` | Covered |
| 2 | Forged and replayed context | `agent_access::forged_replayed_and_lost_contexts_are_refused` | Covered |
| 3 | DAP allow-list | `ide-debug` `agent::tests`, `agent_observe::every_request_the_agent_path_causes_is_on_the_allow_list` | Covered |
| 4 | Person isolation | `agent_observe::focus_caret_and_editors_never_move_for_agent_operations`, `the_persons_session_is_read_only_with_a_grant_and_never_controlled`, `agent_debug::the_layer_reaches_only_the_agents_session_and_the_persons_breakpoints_stay_byte_identical`, `agent_cleanup` | Covered |
| 5 | Cleanup after every end and crash | `agent_cleanup` (completion, expiry, revocation, interruption, adapter crash, program end, forced stop, shutdown) | Covered; [containment](#ag-011-containment) |
| 6 | Interruption and stale results | `agent_cleanup::interrupt_with_requests_in_flight_delivers_nothing_late`, `agent_observe::an_answer_after_an_interrupt_is_never_delivered_to_the_agent` | Covered |
| 7 | Injection corpus | Variable values and output events: `agent_observe::injected_text_in_values_and_output_reaches_the_model_only_as_bounded_data`; tool output: `ai_interop` corpus (8 injections). Test names: not applicable until tests run in agent sessions (AG-013) | Covered except test names (AG-013) |
| 8 | Budgets | `agent_sessions::per_session_budgets_end_or_refuse`, `aggregate_limits_hold_across_sessions`, `agent_observe::output_and_stop_budgets_hold` | Covered |
| 9 | AI disabled | `agent_access::with_ai_off_agent_calls_create_nothing`, `with_ai_off_*` in `agent_sessions`; [measurements](#ag-011-measurements) | Covered |
| 10 | Responsiveness | `agent_cleanup::typing_stays_responsive_while_an_agent_adapter_stalls`, `agent_observe::a_flooding_adapter_neither_stalls_typing_nor_grows_without_bound` | Covered |
| 11 | Breakpoint evaluation refused | `agent_debug::agent_breakpoints_refuse_code_in_the_debuggee_and_the_persons_places`; the person's conditional breakpoints withheld (`agent_withheld_breakpoints`) | Covered |
| 12 | Alternative paths | `agent_access::every_agent_tool_in_a_session_goes_through_the_charter`, `commands_reach_agents_only_through_their_descriptor_and_ownership` | Covered |
| 13 | Effective fingerprints | `agent_access::effective_fingerprints_follow_what_would_actually_run`, `a_toolchain_resolving_differently_invalidates_the_entry`, `agent_debug::an_agent_launches_only_a_chartered_unchanged_configuration_held_by_its_session` | Covered |
| 14 | In-flight effects and takeover | `agent_cleanup` step-before-interrupt and takeover tests, `agent_debug::takeover_*` | Covered |
| 15 | Aggregate limits, monotonic time | `agent_sessions::aggregate_limits_hold_across_sessions`, `expiry_follows_the_monotonic_clock`, `agent_debug::a_child_session_counts_against_the_one_live_agent_debug_session` | Covered |
| 16 | Refusal flood, audit failure | `agent_sessions` flood and audit tests | Covered |
| 17 | Adapter inspection policy | Fake adapter tests plus [real adapters](#ag-011-adapters) | Covered for lldb-dap 18 and 22; others refused |
| 18 | Policy versus enablement | `agent_access::product_builds_allow_agents_no_operation_class`, `tools/ci/release_features.py` (no product enables `ide-core/testing`) and its test | Covered |

### Measurements {#ag-011-measurements}

Local VM (4 vCPU Xeon 2.3 GHz, Linux), debug test build, fake adapter, 3 runs. Advisory only.

| Measure | Result |
|---|---|
| Agent read on the owner thread (`agent_observe`, 300 reads of threads, stack, variables) | median 39 to 48 µs, p95 75 to 108 µs, max 102 to 364 µs |
| Idle `poll` p95, alternating AI off and on (no agent session) | off 9.0 to 12.6 µs, on 10.9 to 13.2 µs: no measurable difference |
| Worst keystroke plus poll while the debuggee prints 20,000 lines | 1.1 to 1.7 ms (928 to 2,159 keystrokes during the flood) |
| Console kept after the flood | at most 2,000 lines, with the dropped count reported to the agent; each read within the per-call budget |
| Resident memory, before, with a session, after it ended | +0.1 to 1.1 MiB with a session; not returned to the allocator after the end (process-wide figure; reclamation is checked by `agent_cleanup`, not by resident memory) |

The native app's idle memory with AI off was not re-measured here (no room on the VM for a release build). Nothing added since AG-004 runs while AI is off (test 9), and AW-013 measures resource reclamation on the native app.

### Process containment {#ag-011-containment}

| Platform | Normal end and cleanup | Sorite crash |
|---|---|---|
| Linux | Process group per adapter and debuggee: `SIGTERM`, then `SIGKILL` (tested) | Nothing ties the group to Sorite's life: an adapter and debuggee can keep running |
| macOS | Same as Linux | Same as Linux |
| Windows | Job object with kill-on-close (tested on CI) | The job closes with Sorite. A grandchild started before job assignment can escape until E-02 (ADR 0064) is implemented |

No CPU-time or memory limit is applied to agent process trees on any platform; the charter's budgets (operations, stops, launches, output) bound what the agent can make the program do, not what the program itself uses. For the owner at AG-012: crash orphans on Linux and macOS and the Windows start window are the remaining containment gaps; closing them needs a parent-death signal or a supervisor process (Linux and macOS) and E-02 (Windows), each a separate decision.

### Independent review {#ag-011-review}

A separate read-only review of `f1574a31` (access rule, DAP allow-list, adapter policy, sessions, cleanup, takeover, release gate). It found no way for request data, model output or adapter messages to set caller, session, generation or class; no agent path to a person's session or to program code (`evaluate`, `setVariable`, memory and attach are refused in `Session::send` for any agent holder); no route for a release build to reach agent debugger access (`release_features.py` passes); and no defect in cleanup, takeover or races.

| # | Finding | Outcome |
|---|---|---|
| F1 (P1) | The policy version came from unanchored path text: any folder named `llvm-18` or `lldb-dap-18` dated whatever lldb-dap it held | Fixed: only versions confirmed from the installation reach the policy (sibling `lldb --version`, metadata file or the tool's own output) |
| F2 (P2) | The getter fixtures miss the realistic vector: `~/.lldbinit` formatters that evaluate expressions | Fixed: agent-held lldb-dap starts without init files; a real fixture shows the vector runs in a person's session and not in an agent's |
| F3 (P2) | The policy was keyed by version only, not by system | Fixed: each entry names the system it was verified on; macOS has none |
| F4 (P2) | Function breakpoint names were free text (gdb's `*EXPR` evaluates) | Fixed: symbol characters only |
| F5 (P3) | A binding without the agent as caller skipped the agent checks (no call site) | Fixed and tested (`forged_replayed_and_lost_contexts_are_refused`) |
| F6 (P3) | `approve_agent_charter` was not test-gated | Fixed |
| F7 (P3) | The route endpoint is not checked per call; only a route change ends the session | Recorded for AG-012: requests carry no endpoint today, and endpoint changes already end the session |
| F8 (P3) | A launch or breakpoint the ledger refused stayed live | Fixed: stopped or withdrawn at once |
| F9 (P3) | After a takeover the run record keeps the agent holder, so the Run view's stop or rerun can end the person's session | Recorded for AG-012 (person actions only; consistency, not an agent path) |
| F10 (P3, test builds) | The test adapter policy admits any version of `adapterID` "fake" | Recorded: test builds only, by design |

### Checks

| Command | Result |
|---|---|
| `cargo test -p ide-core --features testing --test debug_real -- --ignored lldb_dap` (debuggee with full debug information) | 7 passed |
| `cargo test -p ide-core --features testing --test agent_observe` | 12 passed |
| `cargo test -p ide-core --features testing --lib agent_observe` | Passed |
| Language crates (`ide-language-api`, Rust, C++, .NET providers, `ide-languages`) | Passed |
| `cargo clippy -p ide-core -p ide-debug --features ide-core/testing --all-targets -- -D warnings` | Clean |

### CI {#ag-011-ci}

| Run | Commit | Result |
|---|---|---|
| Extended, real tools on macOS and Windows, [50453552162](https://github.com/rowan-smith/sorite/actions/runs/50453552162) | `2145db1e` | All jobs pass, including debug acceptance on Linux (`lldb_dap_agent_sessions_never_source_the_persons_lldbinit` and the getter tests) and the Windows real-tool debug leg, except two. Rust (macOS): only the new discovery test failed, because macOS temporary folders sit behind `/var` -> `/private/var` and the test expected the linked path; test fixed in `8eeffbc3` (discovery itself was right). Real toolchains (tests-coverage): Maven Central answered HTTP 429 for JaCoCo (infrastructure, not code). The macOS leg is re-run at the next extended run. |

### Limits

- debugpy, netcoredbg, java-debug, js-debug and Xcode's lldb-dap stay refused for agents: agentic debugging, once accepted, covers Rust and C/C++ with lldb-dap on Linux and Windows only.
- Running the real fixtures locally needs the debuggee built with debug information; `CARGO_PROFILE_DEV_DEBUG=line-tables-only` hides locals (the fixtures then fail rather than pass).
- Test names in the injection corpus wait for test runs in agent sessions (AG-013).
- A version is confirmed by running the installation's own `lldb`. A trusted folder's toolchain override can choose both the adapter and that `lldb`; that is within what trust already allows (it can run any program there), so the policy treats it as the person's choice.
- macOS: no lldb-dap is verified (Xcode's prints an Apple version, and Homebrew's was not tested), so agents cannot debug there.

## AG-012: Checkpoint B, containment follow-up {#ag-012}

### Owner answer (2026-12-19) {#ag-012-answer}

"Accept after closing containment gaps": the AG-011 security architecture is approved and the provisional D9 budgets are kept, but the test-only restriction stays and Stage C does not start. Before implementation, a process containment proposal with ADR amendments is reviewed; after implementation, adversarial process-lifecycle tests and extended CI, then the final AG-012 acceptance. E-02 stays under ADR 0064 (implementation and independent soundness review); any other `unsafe` needs separate approval. F7 and F9 are resolved or assessed. The adapter policy is not widened.

### Containment proposal {#ag-012-containment-proposal}

[ADR 0102](../adr/0102-agent-process-containment.md). Revision 1 (`57f67445`) was approved in direction by the owner on 2026-12-19, including E-02 for every supervised Windows spawn, with design amendments; revision 2 (`6c067957`) applies them and was approved for implementation the same day.

| Gap | Revision 2 | Residual (stated) |
|---|---|---|
| Linux crash orphans | Supervisor per agent tree; socket end-of-file; own parent-death signal caught and run through cleanup; no descriptor leaks | Supervisor and Sorite dying together without a verified cgroup |
| Linux escaped descendants | Subreaper; iterative cleanup (group, then every child, until none or 50 rounds / 5 s); `cgroup.kill` with a verified cgroup, usable without the supervisor | Fork storm past the bound without a cgroup (reported) |
| macOS | Crash cleanup of the group; escaped descendants best effort (500 ms walk) | Missed descendants between walks; check-to-signal window. **No complete containment; no normal-session agentic debugging on macOS until separately accepted** |
| Windows | E-02 for every supervised spawn; agent launches fail closed, never downgraded | Suspended stray if Sorite dies during creation; `portable-pty` terminals; break-away granted by another job |
| Supervisor failure | Detected by exit or a 2 s acknowledgement deadline; session ends; residual records shown in the Agents view; new agent debugging refused until resolved | Unsignalable leftovers without a cgroup |
| Limits | 4 GiB, 64 processes, 2 cores, 30 min CPU (provisional), machine-aware, configurable, aggregate; each shown as kernel-enforced (read back), monitored or unavailable; affinity reported as placement, not quota; exited descendants' CPU counted | Windows kernel memory, process and CPU-rate limits unavailable; CPU rate unavailable on macOS and on Linux without cgroups; some exited-process CPU lost on macOS |
| Takeover | One protocol: generation, reconcile, `Transfer`, acknowledgement, one step for debug session, run record and cleanup ownership; liftable limits lifted and remaining ones reported; failure tested at every boundary | Soft rlimits on processes created during the transfer; Windows affinity to be verified |

Not a sandbox. One new dependency (`signal-hook`, safe API); no new `unsafe` exception.

### F7 and F9 {#ag-012-f7-f9}

| Finding | Assessment | Proposed fix (with the implementation) |
|---|---|---|
| F7: route endpoint not checked per call | Real but not reachable today: requests carry an empty endpoint and an endpoint change already ends the session through `agent_route_changed`. A missed hook would leave the check copying the charter's own value. | Requests carry the resolved endpoint; `evaluate` compares provider, model and endpoint on every call and ends the session on a mismatch. |
| F9: run record keeps the agent holder after takeover | Person actions only (Run view stop, `rerun_last`), so not an agent path, but the person's transferred session can be stopped by acting on "the agent's run". | Takeover moves the run record to the person in the same step and generation; `rerun_last` stops only runs of the same holder. |

F7 note found while fixing it: `agent_route_changed` had no production caller, only tests. The AI host now calls it whenever a run's configured route or endpoint drifts from the one its requests go to (`AgentRun::route_drift`, checked before each step).

### Owner acceptance (2026-12-21) {#ag-012-acceptance}

**Containment accepted; normal-session agentic debugging not authorised.** The owner accepted the AG-012 containment implementation and formally accepted [ADR 0102](../adr/0102-agent-process-containment.md#acceptance-2026-12-21), including the recorded platform limitations and provisional resource budgets, with extended CI run 50525898476 as the confirming automated evidence.

The AG-012 checkpoint is therefore split in two:

| Part | State |
|---|---|
| Containment of agent-held processes (ADR 0102) | **Accepted** 2026-12-21 |
| Descriptor sanitisation (narrow Linux `close_range` exception, ADR 0064) | Proposal prepared for separate approval; until then inherited descriptors are refused (fail closed) |
| Agentic debugging in normal sessions on supported platforms | **Not authorised.** Test builds only, decided separately once descriptor handling is resolved and verified |
| macOS normal-session agentic debugging | Off |
| Stage C | Separately gated |

Adapter restrictions, resource limits, ownership controls, AI-off guarantees and outstanding platform limitations are unchanged.

### Implementation (complete, containment accepted 2026-12-21) {#ag-012-implementation}

The owner approved revision 2 for implementation on 2026-12-19 with implementation corrections, recorded in ADR 0102 *Implementation approval*.

| Slice | Commit | Evidence |
|---|---|---|
| Implementation requirements recorded | `220038a4` | ADR 0102, queue file |
| F7: endpoint checked on every call | `54c30790` | `agent_access::every_call_is_checked_against_the_charters_endpoint` (other endpoint, no endpoint) |
| F9: run record follows takeover; Rerun stops only the person's runs | `54c30790` | `agent_debug::the_run_record_follows_a_takeover_and_rerun_last_never_stops_an_agents_run` |
| Supervisor process (Linux, macOS): protocol, descriptor transport, caught signals, subreaper cleanup, health, takeover generations | `a32f017f` | `ide-process/tests/contained.rs`: 16 tests (Sorite killed with plain and escaped trees; escaped, double-forked and fork-storm descendants; root exit takes leftovers; killed and hung supervisor; takeover and stale generations over a raw socket; handed-over tree outlives Sorite; control socket never reaches the tree; refusal without a supervisor program); protocol unit tests; every agent debugger suite in `ide-core` runs under the supervisor |
| Linux cgroups (per-tree scope with `supervisor` and `workload` children, so `cgroup.kill` never reaches the supervisor; limits read back; placement verified, fail closed when misplaced; recursive emptiness; inode guard against a reused cgroup; Sorite-side kernel cleanup when the supervisor dies) and the agent budget pool (machine-aware effective budget, one pool per workbench, reserved under one lock before any process starts, released after cleanup or on transfer) | `3ecaa8e6` | `cgroup.rs` unit tests on a synthetic cgroup tree (read-back, recursion, recreated cgroup never killed, placement); `budget.rs` tests (machine share, clamps, concurrent reservations never exceed the holders, release); `supervisor.rs` third holder refused before anything starts; the kernel tier is not exercisable on this VM (cgroup v1, no systemd user session): it reports "kernel limits: unavailable" and falls back to monitored, so the systemd path is verified in extended CI. Also fixed: the monitor read the root's status before the supervisor's last replies arrived under CPU load (15 stressed runs clean after) |
| Monitored limits and `[ai.agent.limits]`: supervisor samples (cgroup totals; `/proc` with reaped CPU; macOS E-06 walk), aggregated per holder in Sorite, all of the holder's trees stopped with `LimitExceeded` and the limit named; CPU of ended trees stays spent; handed-over trees leave the budget | `e553aabc` | `contained::trees_together_over_the_share_are_stopped_with_the_reason` (two trees each within the share, together over it), `a_tree_handed_to_the_person_leaves_the_budget`; `budget.rs` aggregate, spent-CPU, transfer and interval tests; `usage.rs` cgroup and `/proc` samples; `config.rs` settings mapping; 8 contained runs under CPU load clean |
| Residual records: lock file held by the owner, state replaced atomically (agent, transferring, transferred, cleaning), recovery at AI on and agent start only; live owners, handed-over trees and reused ids or cgroups never touched; unconfirmed trees block agent debugging until confirmed. Launch refused when the record cannot be written | `5c05877d` | `residual.rs` tests (round trip and id validation, live owner skipped, recovery by state, reused pid never signalled through the pidfd check); `contained` tests with a killed stand-in Sorite (record recovered after the supervisor's cleanup; handed-over tree left running; Sorite and supervisor both killed, tree removed or reported); `agent_debug::an_unconfirmed_tree_from_an_earlier_session_blocks_agent_debugging_until_confirmed` (also: running tree recorded, record removed after cleanup) |
| Takeover through the supervisor in core: every handed debug session's adapter tree is handed over with `ProcessHandle::hand_over_to_person` (record `transferring` before the request, `transferred` after the acknowledgement, budget released, CPU not kept); the takeover report names the limits that remain, and a failed hand-over is a containment failure that stops that tree and is reported, never a silent downgrade | `8c8ea063` | `agent_debug::takeover_keeps_the_agents_breakpoints_labelled…` (report line through the supervisor), unit test of the report lines; the takeover suites (`agent_debug`, `agent_cleanup`, `agent_sessions`) and desktop agent tests pass. The acknowledgement wait (at most 2 s, normally under a millisecond) runs on the owner thread during a person-initiated takeover: measured with the overhead figures |
| Windows E-02 implemented: `ide-sys-job` (register module `crates/ide-sys-job/src/windows.rs`, only the six registered operations); `ide-process` creates the job first and assigns inside the suspended window; Windows refuses agent-held starts without it; no crate depends on it until approval, tests install it | `e0f2acdc` | Compiles and lints for `x86_64-pc-windows-msvc` here (`cargo clippy -p ide-process -p ide-sys-job --target x86_64-pc-windows-msvc`); unit tests (one thread suspended once before assignment, failed assignment kills the child, a running process refused) and every Windows agent and supervisor test with it installed run in extended CI; `unsafe_check.py` passes (57 manifests). Validation list items still to evidence on Windows CI: nested jobs, parent dying during creation |
| AI off leaves nothing: the supervisor spawner thread now ends once no supervisor it started can still run (a lease held until each supervisor is reaped) after 30 s idle; nothing of containment exists before the first agent tree | `dba7fae2` | `contained::the_spawner_thread_ends_after_the_last_supervisor` (stand-in Sorite, idle shortened to 200 ms); 6 contained runs under CPU load clean |
| Independent E-02 soundness review | review 2026-12-19 at `7f6d054` | `/mnt/project-files/reviews/e-02-soundness-review.md`: unsafe code sound, no P0; P1-1 validation evidence, P1-2 Windows budget, P2-1..4, P3-1..6 |
| Review findings: Windows agent trees reserve the holder's share before the start, run on the effective processors from their first instruction (job affinity, read back), are sampled by Sorite at the configured interval (members' private commit, active processes, job CPU time) and stopped with `LimitExceeded`; takeover lifts the affinity, reads it back and reports what remains (P1-2). UP-004 tests (P1-1). Residuals (4) and (5) and the Windows no-record rule in ADR 0102; corrected module comments (P2-1..3). Spawner hook test-only behind `test-hooks`, checked by `release_features.py` (P2-4). Kill guard for a panicking assignment, no wait after a failed kill, snapshot bound fails closed, entry size checked, flags documented, stale comment fixed (P3-1..4, P3-6); fallback stays tested in binaries that never install the spawner (P3-5) | this slice | `supervisor::windows_agent_trees_are_sampled_and_stopped_over_their_limit`, `supervisor::windows_takeover_lifts_placement_and_reports_what_remains`, `supervisor::terminate_held_ends_exactly_the_holders_trees` (third holder refused on Windows too); `ide-sys-job` tests listed on the register page. Windows results from extended CI |
| First runs on macOS and Windows: macOS reports a stopped child as an exit (`waitid`), so the monitor now waits it out; macOS refuses socket options once the supervisor exited, which hid a failed start's reason; failed starts carry their kind as a tag; macOS identifies recorded roots by start time (E-06) so recovery settles trees that are gone and never signals a live one; E-02 kill tests read a watching job's membership instead of a reusable pid; the nested-job test checks the kill by time and membership (kill-on-close leaves exit code 0) | `9387b716`, `21b3c812`, `d645f99d`, `3862b990`, `f6724e53` | `residual::macos_reports_a_live_root_and_settles_a_reused_id`; contained suite on macOS |
| Extended CI on all three systems | run 50506668805 on `3862b990` | Rust (Linux, macOS, Windows), debug acceptance, WebView candidates and preview hosts green: every contained, supervisor and E-02 test passes on its system, including the Windows agent budget, limit and takeover tests and the UP-004 list. Failures outside AG-012: Windows C# desktop debugging (netcoredbg `configurationDone`, a person session; green on the previous run) and the coverage job's adapter download timeout and Maven, both rerun. At that run the kernel tier (systemd user scope on cgroup v2) was not yet verified; it now is, in [its own job](#ag-012-kernel) |
| Owner decision 2026-12-19 17:48Z: E-02 approved independently (its UP-004 list and the review were met; the suspend-count >1 and injected-thread paths are unit-tested because raising a count or adding a thread needs unregistered operations); every Windows spawn now uses it and the test-only hook is gone. AG-012 not yet accepted: kernel cgroup enforcement must first be verified on a real systemd Linux. Agentic debugging stays test-build only; Stage C gated; macOS off | this slice | register entry E-02 *Approved*; `unsafe_check.py`, `release_features.py` |

### Kernel cgroup verification on a real systemd Linux {#ag-012-kernel}

Asked by the owner on 2026-12-19 before AG-012 acceptance. The kernel tier now has its own CI job, **Kernel cgroup limits (Linux, systemd)**, selected whenever `ide-process` is affected. It runs `crates/ide-process/tests/kernel_cgroup.rs` in a real systemd user session, where the tree's monitored limits are set to their slowest interval (60 s) so anything stopped sooner was stopped by the kernel. Each test prints one `EVIDENCE` line; the job copies them to the run summary.

**System (run 50521649447, `cdaf2fd5`).** GitHub `ubuntu-24.04` runner, 4 cores, systemd 255.4, kernel 7.0 (AWS), cgroup v2, 3 GiB zram swap. The user manager is started with `loginctl enable-linger`. Ubuntu's `user@.service` already delegates `cpu memory pids` (the job's drop-in adds `cpuset io`, which the tests do not need). Scopes were created at `user@1001.service/sorite.slice/sorite-agents.slice/sorite-agent-<tree>.scope`.

| Requirement | Test | Result on the runner |
|---|---|---|
| Placement and read-back | `trees_are_placed_in_their_scope_with_limits_read_back_and_removed_with_it` | Root and grandchild in `<scope>/workload`, supervisor in `<scope>/supervisor`. Notes and files agree: `memory.max 268435456`, `memory.swap.max 0`, `pids.max 16`, `cpu.max 50000 100000`, all read back; `pids.current` 2. After the tree ended the workload was empty and systemd removed the scope |
| Memory | `the_kernel_stops_a_tree_over_its_memory_limit` | Limit 64 MiB, the grandchild touched 512 MiB: `oom_kill` 1, `memory.peak` 67108864 (exactly the limit), the root lived on, so the kernel acted, not Sorite |
| Processes | `the_kernel_refuses_processes_over_the_limit` | `pids.max` 8, 40 children asked: 7 started (the root counts), `pids.current` 8, `pids.events max` 33 refusals |
| CPU | `the_kernel_holds_a_busy_tree_to_its_cpu_rate` | 3 busy threads under a 0.5-core quota: 0.499 cores used over 4 s, throttled 40 times |
| Descendants | `descendants_that_leave_the_session_stay_in_the_workload_and_go_with_the_tree` | A `setsid` grandchild stays in the workload and is removed with the tree |
| Cleanup: supervisor killed | `when_the_supervisor_is_killed_sorite_removes_the_tree_through_the_kernel` | SIGKILL to the supervisor: Sorite removed the tree through `cgroup.kill`, including the `setsid` grandchild that no group signal reaches; the workload emptied |
| Cleanup: Sorite killed | `when_sorite_is_killed_the_tree_and_its_scope_go` | Every process and the supervisor gone; scope removed |
| Cleanup: both killed | `when_sorite_and_the_supervisor_both_die_recovery_removes_the_tree_through_the_kernel` | Residual recovery found the record and removed the tree through its cgroup: settled |
| Takeover | `takeover_lifts_the_kernel_limits_and_says_what_remains` | `memory.max`, `memory.swap.max`, `pids.max` back to `max`, `cpu.max` `max 100000`; nothing reported as remaining |
| Fail closed | `without_a_systemd_session_kernel_limits_are_reported_unavailable_and_monitored_limits_hold` (runs everywhere, also locally) | Without a session the notes say "kernel limits: unavailable" and claim no kernel limit; the monitored process limit still stopped the tree |

**Change found while writing the tests.** `memory.max` alone bounds resident memory only: with swap, a tree over its limit is swapped out instead of stopped. The supervisor now sets `memory.swap.max` to 0 with the memory limit (read back, lifted on takeover; the note says when swap is not accounted). ADR 0102 updated.

**Finding: inherited descriptors.** On the runner, the containment suite's descriptor test found two pipes in the agent's process (descriptors 142 and 145) that GitHub's runner leaves open without close-on-exec in every step. Sorite inherited them and passed them on through the supervisor. The rest of CI never saw this, because it starts tests through Python, which closes them. Closing a descriptor by number needs `unsafe` that is not registered, so the supervisor now refuses an agent tree while such descriptors exist and names them (Linux; fail closed), tested by `an_inherited_descriptor_refuses_the_agent_tree` and two unit tests. CI steps that start agent trees run through `tools/ci/clean_fds.py`. A launcher that leaks descriptors therefore blocks agent debugging with a clear reason until it is fixed; removing them instead would need a narrow new exception (`close_range` with close-on-exec at supervisor start) and the owner's approval. macOS does not check.

**Confirming run.** Extended run 50525898476 on `77fee971`: every job green (40 passed, 3 not applicable), including the kernel job with all 10 kernel tests (memory OOM kill at exactly 64 MiB, 7 of 40 children under `pids.max` 8, 0.500 cores under a 0.5-core quota) and the containment suite on the kernel tier (23 contained tests including the descriptor tests, 14 supervisor tests), Rust on Linux, macOS and Windows (E-02 now used for every Windows spawn), debug acceptance, WebView candidates and preview hosts.

**Not covered here.** Fail-closed paths that need a broken system (controllers not delegated, `systemd-run` failing, a read-back that differs) are covered by the synthetic cgroup-tree unit tests in `cgroup.rs` and the launch fallback, not on a real system. Other distributions and older systemd versions were not tried. macOS stays without kernel limits and with normal-session agentic debugging off; Windows uses its job object (E-02).

**Overhead (advisory; this VM: 4 vCPU x86_64 cloud VM, Linux, cgroup v1 so monitored tier; release build; `cargo test --release -p ide-process --test contained measure -- --ignored --nocapture`).**

| Figure | Value |
|---|---|
| Start of a person's process, median of 20 (`Supervisor::spawn` call) | 0.44 ms |
| Start of an agent-held process through its supervisor, median of 20 (supervisor start, hello, descriptor transport, root start) | 1.91 ms |
| Supervisor resident memory, test supervisor binary | 2.4 MiB |
| Supervisor resident memory, `sorite --process-supervisor` (debug build, idle) | 15.9 MiB, of which 11.7 MiB file-backed pages of the executable shared with Sorite and 4.2 MiB private |
| One `/proc` usage sample of a two-process tree | 19 µs (once per second per agent tree by default) |
| Takeover acknowledgement wait on the owner thread | bounded by 2 s; the round trip is the same order as the start figures above |
| With AI off or no agent tree | no process, no thread, no timer (spawner thread ends 30 s after the last supervisor) |

Kernel-tier enforcement results are in [Kernel cgroup verification](#ag-012-kernel); start-latency figures there were not measured.

### E-07: descriptor sanitisation in the supervisor {#ag-012-e07}

The owner approved E-07 for implementation on 2026-12-21 (register entry [E-07](../development/unsafe-exceptions.md#e-07)). The supervisor now marks every inherited descriptor from 3 up close-on-exec as its first statement (`ide-sys-fd`, one `close_range` call with `CLOSE_RANGE_CLOEXEC`). Before each workload start it checks `/proc/self` and gets one of three answers: clean, descriptors present, or not verified. It refuses on the last two and names the syscall error. `tools/ci/clean_fds.py` is removed.

| Requirement | Evidence |
|---|---|
| 1. Tri-state verification | `contained/descriptors.rs`: `Clean`, `Present`, `Unverified`; vanished descriptors are separate from inspection failures; unit tests for no procfs, unreadable and malformed `fdinfo`, reused numbers |
| 2. ABI | `libc::SYS_close_range`, arguments `as c_long`; builds for `i686-unknown-linux-gnu`; `unsafe_check.py` requires the syscall to name `SYS_close_range` |
| 3. Single-threaded start | The call is the supervisor's first statement, before any thread; later descriptors are close-on-exec and checked again before each start |
| 4. Behaviour kept | Containment, supervisor, kernel cgroup and debug acceptance suites pass with sanitisation on |
| 5. Failure paths | seccomp `ENOSYS`, `EPERM`, `EINVAL` on the runner; unit tests above; churn test skipped before 5.11 |
| 6. Real runner without `clean_fds.py` | Push run 50880778422 (`a29ff102`), kernel job: runner descriptors 142 and 145 inherited and never reach the tree, also under `bash` exec (up to 4095), `setsid`, `nohup`, `env -i`, `systemd-run --scope`; every invocation 1 passed |
| 7. Overhead | Agent start 1.80 to 2.03 ms (1.91 ms before); with 100 inherited descriptors 2.28 to 2.81 ms; person start 0.35 to 0.37 ms, untouched; nothing runs with AI off |

Independent review (`reviews/e-07-soundness-review.md` in the project files), sound with no P0; all P1 and P2 findings fixed in `8aefdba2`, and a recovery-test race found by the kernel job fixed in `a29ff102`. The reviewer's follow-up check at `5cf63a14` found every finding closed and the code still sound; its three small items were fixed in `4a1078d7`.

**Final acceptance (2026-12-22).** The owner accepted E-07 conditional on a green extended run (2026-12-21 21:15Z). The confirming run found a re-read race in the verification. When another thread reused a descriptor number mid-read, the verification reported "unverified": it failed closed, but could refuse a tree for no reason. `51908bf1` re-reads a bounded number of times, and also fixes two `ide-process` test races. `39937e45` fixes an unrelated indexing test. Extended run 50928137333 on `ed6d0aaa` passed every job in E-07's scope: Rust on Linux, Windows and macOS, kernel cgroup limits, unsafe boundary check, debug acceptance, WebView candidates and preview hosts. The failures in that run are outside E-07: Windows C++ project discovery timed out, and Java JaCoCo coverage could not fetch JaCoCo. Three macOS jobs never received a runner. A re-run of that run's failed and cancelled jobs then passed, leaving only two macOS WebView dev builds that again got no runner. E-07 is **Approved** in the register. Normal-session agentic debugging and Stage C remain a separate decision.


### Normal sessions and AG-012 closed (2026-12-22) {#ag-012-normal-sessions}

The owner authorised agentic debugging in normal sessions on verified Linux and Windows configurations, and Stage C under its existing plan, placement, dependencies and security conditions. AG-012 is closed. macOS normal-session agentic debugging stays off. AG-013 to AG-019 keep their scheduled positions, and the queue stops for final acceptance at AG-019.

**Change.** In `ide_core::access`, the test-build switch gating agent sessions and agent tools became `AGENT_DEBUG_AVAILABLE`. It is true on Linux and Windows (`AGENT_DEBUG_PLATFORM`) and in test builds, and is a compile-time fact. The verified adapter table, the request allow-list, the class table, charters, ownership, generations, takeover, cancellation, revocation, audit, cleanup, the D9 budgets and the aggregate limits are unchanged. Nothing was added to what an agent may do.

**Product-build verification** (`crates/ide-agent-product`, ide-core without `testing`; `tools/ci/agent_product.py` runs it alone and requires the count):

| Check | Linux | Windows | macOS |
|---|---|---|---|
| Build facts: no test build, platform switch | on | on | off |
| Classes: only AG-007 to AG-009 classes; `tests.run` refused | allowed | allowed | none |
| Adapter table: lldb-dap only, OS named, no evaluation, attach, memory or modification request; the test adapter, other adapters and unknown versions refused | 18.x | 22.x | none |
| Unsupported adapter: charter approved, launch refused before anything starts | yes | yes | session refused |
| Unauthorised: unchartered configuration, unchartered class, `tests.run` while chartered, `debug.evaluate` unknown, attach configuration | refused | refused | session refused |
| AI off: tools removed, approval refused, launch refused, no debug session | yes | yes | yes |
| Real lldb-dap agent session: CMake program, agent breakpoint, stop, local `doubled = 40` read, disassembly and loaded sources refused as not verified, terminate | lldb-dap 18.1.3 | lldb-dap 22 | not run |

Local run (this VM, Linux): `python3 tools/ci/agent_product.py --real` gave 7 passed, with adapter lldb-dap 18.1.3, through the product's own supervisor (re-exec of the test executable, as the application re-execs itself).

**CI.** Two extended runs on the change.

| Run | Commit | Result |
|---|---|---|
| [50997213900](https://github.com/rowan-smith/sorite/actions/runs/50997213900) | d9334e7e | Real adapters in product builds: Linux lldb-dap 18.1.3, 7 of 7 checks; Windows lldb-dap 22.1.8, 7 of 7. Kernel cgroup limits, debug acceptance and the unsafe check green. Rust jobs failed on clippy in the new check crate (fixed 25ede702), so this run is not counted for them. |
| [51011916252](https://github.com/rowan-smith/sorite/actions/runs/51011916252) | e45367b8 | Rust on Linux, Windows and macOS green, each with "6 checks passed" in a product build (macOS refuses every agent operation). Kernel cgroup limits green. Debug acceptance: the real product checks passed (Linux, 7 of 7), but the AG-011 lldbinit fixture failed because `lldb --version` timed out after 3 s on the runner, so the version came only from the path and the agent launch was refused (fail closed, as designed). The fixture now discovers again, up to three times, before it asserts (fe2d10bf, passes locally). Confirmed in [51075177761](https://github.com/rowan-smith/sorite/actions/runs/51075177761) on 53ac237: debug acceptance green, `debug_real` 14 passed, 0 failed. |

An earlier run, 51004227298, is not counted. Its macOS Rust job got no runner. On Windows, an unrelated Phase 3 test (`declared_adapters`) failed and skipped the product step, so the product steps now report even when the suite fails. The kernel recovery test also raced with the exiting supervisor; it now repeats recovery the way Sorite does.


## AG-013: Testing and coverage orchestration {#ag-013}

Agents run the tests their charter names, with or without coverage, read the results as observed evidence and cancel their own runs. Linux and Windows, like the rest of agentic operation; macOS refuses every agent class.

### What changed

- **Access policy.** `tests.run` is allowed where agent debugging is available. The process privilege is admitted in an agent session only for the `tests.run` class; every other task, `run_task` included, is still refused ("tasks run only through the charter, and only its test runs").
- **Charter.** Test entries are a project id (all its tests) or a test or suite id that discovery found. Anything else is listed as unknown in the dialog and never granted.
- **Core** (`ide_core::agent_tests`): `agent_tests_run`, `agent_test_results`, `agent_tests_cancel`. A run is refused unless every id is a discovered test of the project and the charter names the project, the test or a suite above it. At most 64 ids, one agent test run at a time over all sessions, and each run counts against the session's launch budget.
- **Ownership and containment.** The task's process tree carries the session's `Holder` (`ProcessSpec::held_by`), so it starts under the session's own supervisor (ADR 0102); the coverage report step too. The test run is tagged with the holder and recorded in the session's ledger.
- **Evidence and verification.** A finished run's results (counts, at most 32 failing ids, coverage totals; no output) are recorded once as `Observed` evidence, subsystem `tests`. Proposals the person applied are kept (the last 64); a run started after one of the session's proposals was applied lists it in `verifies` and in the evidence summary.
- **Cleanup and take-over.** Cleanup stops a running agent test run and its coverage report step; take-over does the same (a contained tree ends with the session), and finished results stay in the Tests window.
- **Tools.** `sorite.tests_run` (`project`, `tests`, `coverage`; no other field), `sorite.tests_results` and `sorite.tests_cancel`, registered only with the other agent tools.
- **Guide.** [Verification test runs](../guides/ai.md#verification-test-runs), with a native screenshot of the request (`guides/ai/agent-tests`, Python example workspace, real Pyright and pytest discovery).

### Required tests

| Requirement | Test (`crates/ide-core/tests/agent_tests.rs`) |
|---|---|
| Selector cannot add arguments | `the_selector_cannot_add_arguments`: option-like, multi-id, newline and path strings refused before anything runs; more than 64 ids refused; the tool schema has only `coverage`, `project`, `tests` |
| Person's runs untouched | `the_persons_runs_are_never_touched`: results and cancel of the person's run refused ("does not own"); it keeps running through the agent's own run, cancel and the session's cleanup |
| Cleanup ends own runs | `cleanup_ends_the_sessions_own_runs`: a 10 s run ends cancelled well before its end; the report says `test run N: stopped`. Checked to fail when cleanup does not stop the run |
| Results as evidence | `chartered_tests_run_and_their_results_become_observed_evidence`: one record, subsystem `tests`, not duplicated on a second read; unchartered tests and projects refused |
| Coverage and verification | `coverage_runs_and_verifies_an_applied_proposal`: before the person applies the proposal nothing is verified; after, the coverage run lists it, with line totals |
| Class and session | `test_runs_need_the_class_and_a_session` |

### Checks

- `cargo test -p ide-core --features testing` for `agent_tests` (6), `agent_access` (12), `agent_cleanup` (15), `agent_debug` (13), `agent_evidence` (8), `agent_observe` (12), `agent_runs` (11), `agent_scans` (4), `agent_sessions` (17), `test_explorer` (13), `coverage` (9), `tasks` (13), `capabilities` (11), `ai_tools` (6), `proposals` (10), `test_history` (5), `access` (11) and the library tests (286): all pass.
- `cargo test -p ide-agent-product --test product`: 6 checks passed on Linux (`tests.run` now among the landed classes; a task outside a test run is still refused while `tests.run` is chartered).
- Updated expectations: `agent_access` (class list, tool arguments), `agent_evidence` and `product` (a plain task stays refused instead of `tests.run`).

### Limits

- Exercised with the synthetic tests providers and the test supervisor on Linux; no agent ran a real test tool here. Windows and macOS were not run for this package locally.
- Failing ids come from each test's latest result, which a later run of the same tests can change.
- The verification link is ordering (started after the proposal was applied), not proof the run exercised the change.
- No test configuration editing: changes to test setup stay proposals, as before.

## AG-014: Profiling, compiler listings and artifact inspection {#ag-014}

Agents profile chartered profile configurations they launch themselves, read the captures as observed evidence, inspect configuration outputs read-only and make compiler listings of project sources. Linux and Windows, like the rest of agentic operation; macOS refuses every agent class.

### What changed

- **Operation classes.** `profile.capture` and `artifacts.inspect` (contracts `OperationClass`, now 11), allowed where agent debugging is available. They are an addendum to ADR 0077 within the D12 Stage C scope. The process privilege is admitted in an agent session only for `tests.run`, `profile.capture` and `artifacts.inspect` (`access::runs_processes`); `run_task` stays refused.
- **Profiling** (`ide_core::agent_inspect`): `agent_profile_run` launches a chartered configuration whose fingerprint is unchanged, of kind Profile and with no pre-launch steps, for 1 to 60 s. One agent capture runs at a time over all sessions, and it counts against the launch budget. The poll stops a capture at its duration and cancels it past 32 MiB (checked each second, only while an agent capture runs). `agent_profile_read` gives the total and at most 20 hot spots, recorded once as `Observed` evidence (subsystem `profiler`). `agent_profile_stop` stops the session's own capture.
- **No attach.** Agents have no profiler attach and no process-id input. The tool takes `configuration` and `seconds` and nothing else, and a launch or attach configuration is refused.
- **Artifacts and listings.** `agent_inspect_output` inspects the configuration's program, below its folder, read-only and in process. `agent_listing` asks the installed listing provider (ADR 0075) to list a source file given relative to the configuration's project; absolute paths and `..` are refused. `agent_artifact_read` reads only artifacts the session opened (at most 16, 20 items each), recorded once as evidence (subsystem `artifacts`).
- **Containment and ownership.** The profiled program and the listing compiler carry the session's `Holder`, so they start under its supervisor (ADR 0102). The ledger records `Capture` and `Listing`. Cleanup and take-over stop running captures and cancel running listings; finished captures stay in the Profiler as the person's.
- **Tools.** `sorite.profile_run`, `profile_read`, `profile_stop`, `artifact_inspect`, `artifact_listing` and `artifact_read`, registered only with the other agent tools. Reads use the sharing grant; runs and stops are charter-bound.
- **Guide.** [Profiling and compiler listings](../guides/ai.md#profiling-and-compiler-listings), with a native screenshot of the request (`guides/ai/agent-profile`, Python example workspace).

### Required tests

| Requirement | Test (`crates/ide-core/tests/agent_inspect.rs`) |
|---|---|
| Duration budget | `the_duration_budget_stops_a_capture`: 0 and 61 s refused; a 15 s program profiled for 1 s ends well under 10 s with limit `Duration` |
| Size budget | `the_size_budget_cancels_a_capture`: a 33 MiB capture is cancelled with limit `Size` and no hot spots |
| No attach path | `there_is_no_attach_path_and_the_class_and_charter_are_needed`: launch configuration refused ("not a profile configuration"); unchartered configuration and missing class refused; tool schema is exactly `configuration`, `seconds` with no other field |
| Person's captures untouched | `the_persons_captures_are_never_touched_and_cleanup_stops_the_sessions`: read and stop of the person's capture refused ("does not own"); it runs on through the session's cleanup, which stops the agent's own capture (`capture N: stopped`) and hands the result to the person |
| Summaries as evidence | `a_capture_of_an_agent_launch_is_read_as_evidence`: holder is the session; total 10, `hot` 4/7; one `profiler` record, not duplicated |
| Artifacts read-only | `a_configurations_output_is_inspected_read_only`; `listings_are_made_only_of_the_projects_sources` (path escapes refused; real `rustc` MIR listing owned by the session) |

### Checks

- `cargo test -p ide-core --features testing` for `agent_inspect` (7), `agent_access` (12), `agent_observe` (12), `agent_tests` (6), `agent_cleanup` (15), `agent_debug` (13), `agent_evidence` (8), `agent_runs` (11), `agent_scans` (4), `agent_sessions` (17), `profiling` (12), `artifacts` (22), `capabilities` (11), `ai_tools` (6), `access` (11) and the library tests (286): all pass. `ide-workbench` and `ide-contracts` tests pass; desktop `agent` tests (6) pass.
- `cargo test -p ide-agent-product --test product`: 6 checks passed on Linux, with the two classes among the landed ones.
- Updated expectations: `agent_access` (class list, tool arguments; the many refusals in the every-tool test now trip the refusal flood limit, so the test continues in a fresh session and checks the drain reason), `agent_observe` (read tools use the sharing grant).
- Workspace clippy and the Windows cross clippy (`x86_64-pc-windows-gnu`) are clean, as are `cargo fmt`, the language-matrix and reference checks, and the docs build.

### Limits

- Exercised with a synthetic profiler, the test supervisor and real `rustc` on Linux. No real profiler was run by an agent, and Windows and macOS were not run for this package locally.
- The size check runs once a second, so a capture can pass 32 MiB by up to one second of writing before it is cancelled.
- The agent reads totals and hot spots, not the flame graph or raw capture.
- Configurations with pre-launch steps are refused rather than run (tasks stay out of agent sessions).

## AG-015: Language intelligence, version control and package proposals {#ag-015}

Queries and proposals behave in an agent session as outside one. Agents can propose a change set (files to stage and a commit message), and no version control or package write path is reachable by an agent.

### What changed

- **Audit of what an agent reaches.** An agent reaches the core only through model tools, the capability registry and command dispatch. Language intelligence, VCS status and diff, and dependency context are queries under the sharing grant. Edits, including manifest edits, are reviewed proposals (ADR 0056). VCS provider operations (`vcs_run_operation_as`) classify writes as unreviewed writes and reads as commands, and both are denied to agents. Package operations and hosting actions take no caller and are reached only from the person's UI. Every `vcs.*`, `packages.*` and hosting command is a command, denied to agents.
- **Change sets** (`ide_core::agent_vcs`, tool `sorite.propose_commit`): 1 to 64 changed files of one repository and folder, plus a message of at most 4 KiB. Unchanged, ignored, conflicted, excluded and `.git` paths are refused. A change set is checked as a proposal (sharing grant) and audited as `vcs.proposeCommit`. It is kept on the session record (at most 8; while 8 are waiting a new one is refused) and stays after the session closes. `sorite.commit_proposal_state` reads its state.
- **The person uses it.** `Ide::use_agent_commit_proposal` stages exactly those files through the provider's own stage action (the change action that takes the working file into the left side, which is Git's Stage) and returns the message. The Agents window's **Use in Commit** puts it in the Version Control commit box. Nothing commits. `dismiss_agent_commit_proposal` drops it.
- **Manifest edits** stay `sorite.propose_edit` proposals. No new tool, because the existing one serves.
- **UI.** Proposed commits on the session card (`CommitRow` in the workbench model), with **Use in Commit** and **Dismiss**.
- **Guide.** [Proposed commits](../guides/ai.md#proposed-commits), with a native screenshot (`guides/ai/agent-commit`, Python example workspace under real Git).

### Required tests

| Requirement | Test |
|---|---|
| Bypass: provider operations | `every_vcs_and_package_write_path_refuses_an_agent` (`crates/ide-core/tests/agent_vcs.rs`): commit, amend and reflog plans, each with the person's own confirmation of exactly that plan, refused for the agent; no run starts |
| Bypass: commands | Same test: every `vcs.*`, `packages.*` and `git.*` command refused and accounted in the session (in fresh sessions after a refusal flood drains one); no VCS or package run |
| Bypass: tools and capabilities | Same test: VCS, Git, package, dependency and commit tools are reads, except `sorite.propose_commit` (charter); no capability is a command, an unreviewed write, network or secret |
| Bypass: tasks and repository files | Same test: `run_task` for a `git-commit` or `npm-install` task refused ("tasks run only through the charter"); proposals creating `.git/hooks/pre-commit` or `.git/config` refused; the person's staging and commits untouched |
| Change set staged only by the person | `a_change_set_is_staged_only_when_the_person_uses_it`: nothing staged or committed on proposal; use stages exactly `src/a.txt` and `src/c.txt`; no commit; second use and use after dismissal refused; kept after the session ends |
| Change set validation | `a_change_set_names_only_changed_shared_files_of_one_repository`: empty, too many, empty or NUL message, unchanged file, folder, `..`, absolute and `.git` paths refused; outside a session refused; without the sharing grant refused |
| Queries and manifest edits | `queries_and_manifest_edits_keep_their_rules_in_a_session`: `sorite.vcs_status` and `sorite.vcs_diff` answer (diff of an open document, as outside); a `package.json` edit is a pending proposal and the file is unchanged; extra tool fields refused |
| Native UI | `a_proposed_change_set_is_used_from_the_agents_window` (desktop): the card shows the message and files; Use in Commit fills the commit box and stages the file; nothing committed; the card then says used |

### Checks

- `cargo test -p ide-core --features testing` for `agent_vcs` (4), `agent_access` (12), `agent_observe` (12), `agent_inspect` (7), `agent_tests` (6), `agent_evidence` (8), `agent_sessions` (17), `agent_cleanup` (15), `vcs_diff` (5), `proposals` (10), `capabilities` (11), `ai_tools` (6) and the library tests (286): all pass.
- `cargo test -p sorite-desktop --bin sorite agent` (7, including the new UI test); `ide-workbench` tests, including the boundary check, pass; product checks pass (6, Linux).
- Workspace clippy and the Windows cross clippy are clean, as are `cargo fmt`, the language-matrix and reference checks, and the docs build.

### Limits

- Whole files only, with no hunk selection. A repository whose provider offers no stage action cannot use a change set.
- Exercised with real Git on Linux. Windows and macOS were not run locally for this package.
- A manifest edit proposal has no dependency preview. The provider previews (ADR 0086) stay the person's own operations.

## AG-017: HTTP client orchestration {#ag-017}

An agent can send a saved request of a saved `.http` file to the program it launched, on this computer, after the person approves that exact request.

### What changed

- **Class `http.send`** (contract `OperationClass::HttpSend`): network privilege, admitted by the access check only for this operation. Off by default; a charter opt-in.
- **Sends** (`ide_core::agent_http`, tool `sorite.http_send` with `file` and `request`, a `###` name or 0-based index). The request is read from the saved file (at most 1 MiB) and resolved with the selected environment, its private values included, exactly as the person's **Send** does. Redirects are switched off. The destination must be loopback, and the session must have a live debug session it launched. The approval binds a hash of the method, URL, headers, body, redirect setting, timeout and environment name. A send with no matching approval returns `waiting` and an approval id. A send whose approved request has since changed is refused, the old approval is marked superseded and a new one waits.
- **Approvals** (at most 16 per session) show the person the method, the destination, the headers and the body (cut to 4 KiB) with credential values masked. `Ide::approve_agent_http` and `decline_agent_http` are the person's; `sorite.http_approval` reads the state.
- **Results** (`sorite.http_result`, at most 16 exchanges per session): the session's own exchanges only. Status, up to 32 headers and 16 KiB of body, masked. A redirect is reported as the end of the call. Each finished answer is recorded once as evidence (subsystem `http`).
- **Sending** goes through the HTTP client subsystem off the owner thread, with its in-flight limit. `resolve_http` and `send_http_request` were split so the person's and the agent's paths share the resolution and send code.
- **UI.** Requests on the session card (`HttpRow` in the workbench model) with **Approve Request** and **Decline**; the charter dialog names the class.
- **Guide.** [HTTP requests to your program](../guides/ai.md#http-requests-to-your-program), with a native screenshot (`guides/ai/agent-http`, Python example workspace).

### Required tests

| Requirement | Test |
|---|---|
| Changed destination, method or body refused | `approval_binds_destination_method_content_and_credentials` (`crates/ide-core/tests/agent_http.rs`): after approval, a changed body, method, path, header, private token or environment is refused ("changed since the person approved it") and the approval is superseded; nothing more reaches the server; declined requests are not sent |
| A redirect to another host or port ends the call | `a_redirect_ends_the_call`: a 302 to another port and a 302 on the same server both end the call with status 302 and a reason; the other server gets no request and the same server only the first |
| Credential values absent from model-bound data and audit | First test: the server receives the token; the result JSON, the evidence, the approvals and the audit never contain it |
| Only saved loopback requests of its own launch | `only_saved_loopback_requests_to_its_own_launch`: refused without the class, without a live launch of the session's own, for a non-loopback URL, an unknown request, a non-`.http` file, paths outside the workspace, and a request only typed in the editor |
| Native UI | `an_agent_http_request_is_approved_from_the_agents_window` (desktop): the card shows the request without the token; nothing is sent before **Approve Request**; after it the send goes out. The desktop has no provider whose launch a test can run everywhere, so this test and the screenshot waive the launch check through a test-build-only hook (`agent_http_waive_launch_for_test`, `testing` feature); the core tests run the real check with an agent-launched fake debug adapter |

### Checks

- `cargo test -p ide-core --features testing` for `agent_http` (3), `agent_access` (12), `agent_observe` (12), `agent_tests` (6), `agent_inspect` (7), `agent_vcs` (4), `agent_debug` (13), `agent_evidence` (8), `agent_sessions` (17), `agent_cleanup` (15), `agent_runs` (11), `agent_scans` (4), `access` (11), `capabilities` (11), `ai_tools` (6), `http_documentation` (5) and the library tests (286): all pass.
- `cargo test -p sorite-desktop --bin sorite agent` (8, including the new UI test); `ide-workbench` tests pass; product checks pass (6, Linux).
- Workspace clippy and the Windows cross clippy are clean, as are `cargo fmt`, the language-matrix and reference checks, and the docs build.

### Fix found on the way (AG-013)

Under load, `coverage_runs_and_verifies_an_applied_proposal` failed 1 time in 9 with `Limit { what: "StateChanging" }`. Reading a run's results is a query under the `tests.run` class, and the admission counted every admitted call of a state-changing class against the state-changing budget, so an agent polling results could end its own session (and a paused session that keeps reading could not read them). Admission now takes the call's effect: a query never counts as state-changing and is allowed while paused with reading kept; everything else follows its class. The same applies to `profile.capture` and `artifacts.inspect` reads. Regression check in `chartered_tests_run_and_their_results_become_observed_evidence`: more reads than the budget leave the state-changing count at 1. 30 runs of `agent_tests` beside 3 parallel copies passed after the fix (before: a failure within 9).

### Limits

- Loopback only, and only while the agent's own debug launch runs; programs started by agent test runs or profile captures do not count.
- A request in flight when the session ended was not cancelled. Since [P4-040](./phase-4-validation.md#p4-040-agent-http) it is.
- Exercised against a loopback test server on Linux. Windows and macOS were not run locally for this package.

## Correction: waiting for agent test results (2026-12-24) {#wait-for-test-results}

Requested with the EM-013 owner decision: investigate the recurring `coverage_runs_and_verifies_an_applied_proposal` failure (push run 51531231186 on Linux, `Limit { what: "Operations" }` at the results read), preferring shared event-driven completion over repeated polling, without raising the operations budget or weakening the assertions.

### Root cause

The test waited for evidence by calling `agent_test_results` in a loop. Each call is an admitted agent operation. Between calls it called `wait_for_background`, which returns at once when no background work is in flight, so while the test process ran the loop spun, and on a slow runner it spent the session's whole operations budget (default 500) before the coverage report step finished. An agent waiting the same way would end its own session: the tool offered no way to wait other than asking again. `agent_http`'s `finished` helper had the same pattern (one `agent_http_result` call every 10 ms).

### What changed

- **Product.** `sorite.tests_results` takes `wait` (boolean). With it, the call is admitted once (one operation) and, while the run or its coverage step is still going, stays pending. The AI host answers it when the run has settled: the pending call reads the session's own run state on the host's existing poll of pending calls, which follows the task and coverage events, and makes no further agent call. A pending wait is cancelled with its agent run like any pending call (`cancel_tool` drops it) and is bounded by the tool call's deadline. The tool description tells models to use it rather than asking repeatedly. `Ide::agent_test_settled` is the shared state read; `agent_test_report` is the report once admitted.
- **Tests.** The coverage test waits with the shared helper `tests_support::settle_agent_tests` (core state only), asserts that waiting spent no operation, then reads the results once with every original assertion. `agent_http`'s `finished` waits on the exchange's state and reads the result once.
- The operations budget and every existing assertion are unchanged.

### Tests

| Requirement | Test |
| --- | --- |
| Waiting spends no operations; results and coverage evidence unchanged | `agent_tests.rs` `coverage_runs_and_verifies_an_applied_proposal` |
| `wait` is pending while the run goes, answered once it and its coverage step settle, counted as one operation; a cancelled wait is never answered | `agent_tests.rs` `waiting_for_results_is_one_operation_answered_when_the_run_settles` |

### Checks

- `agent_tests` (8), `agent_http` (3), `agent_access` (12), `agent_observe` (11), `capabilities` (12): pass.
- Load: 8 runs of `agent_tests` beside 3 parallel copies looping 5 times each: no failures.
- Windows, macOS and physical-machine verification remain outstanding as recorded elsewhere; this correction does not change them.

## AG-019: Final checkpoint {#ag-019}

Date: 2026-12-26. Every package that could be built is built. Two wait for work outside this queue. The owner accepted it on 2026-12-26 ([decision](#ag-019-owner)).

### The plan, requirement by requirement {#ag-019-plan}

| Requirement ([plan, section 1](./agentic-operation.md)) | Result |
|---|---|
| The exclusion stays until a proposed record is approved | Kept until AG-006; replaced by operation classes on 2026-12-18, in normal sessions since 2026-12-22 (owner decisions) |
| Launch approved configurations | [AG-007](#ag-007): only configurations the charter names, unchanged since approval. A configuration that builds first, runs steps first, attaches, opens a page or starts a module by name is refused |
| Agent breakpoints | [AG-007](#ag-007): a layer of their own, never saved, never sent to the person's sessions |
| Execution control, inspection by capability | [AG-008](#ag-008), [AG-011](#ag-011-adapters): lldb-dap 18 on Linux and 22 on Windows; every other adapter is refused |
| Read-only disassembly | Built and tested with the test adapter. **Refused with every real adapter**: `disassemble` is in no real adapter's verified list |
| Prediction compared with observation | [AG-009](#ag-009) |
| Controlled termination, takeover, cleanup | [AG-005](#ag-005), [ADR 0102](../adr/0102-agent-process-containment.md) |
| Diagnosis from evidence, reviewed changes | [AG-009](#ag-009): claims cite evidence; a fix is a proposal the person applies |
| Verification tests | [AG-013](#ag-013) |
| Observed, predicted and hypothesis kept apart | [AG-009](#ag-009), [AG-010](#ag-010) |
| Tests, coverage, profiling, listings, artifacts, language intelligence, version control, packages, HTTP | [AG-013](#ag-013), [AG-014](#ag-014), [AG-015](#ag-015), [AG-017](#ag-017) |
| Docker Services, databases | **Not built** ([deferral](#ag-019-deferred)) |
| Evaluation, attach, sensitive memory | Not built, no class exists; each needs its own record and approval |
| Memory modification | Cannot be expressed: no class, no request on the agent path |
| No interface automation, no free command dispatch, no backend of its own | Agent operations are registered capabilities over the person's own subsystems; commands reach an agent only with a descriptor (`commands_reach_agents_only_through_their_descriptor_and_ownership`) |
| Sorite with AI off is complete and pays nothing | `with_ai_off_*` tests; [AW-013](./agentic-workbench-validation.md#aw-013): start-up, idle memory, threads and CPU are the same with AI off and on |

### Owner decisions and security amendments {#ag-019-decisions}

| Decision | State |
|---|---|
| D1 placement, D2 and D3 records | Followed; ADRs 0076 and 0077 accepted at AG-006 |
| D4 one live agent debug session in all | `a_child_session_counts_against_the_one_live_agent_debug_session`, `aggregate_limits_hold_across_sessions` |
| D5 a removed breakpoint stays removed | `agent_debug` (AG-007) |
| D6 audit kept 30 days, 256 sessions, no values by default | [AG-003](#ag-003); values only by a choice in the request dialog; export from the Agents window |
| D7 the person's session is read only with permission for it | `the_persons_session_is_read_only_with_a_grant_and_never_controlled` |
| D8 takeover | [ADR 0102](../adr/0102-agent-process-containment.md); a program that a takeover reaches keeps running for the person |
| D9 budgets | Provisional defaults unchanged; accepted at AG-012 |
| D10 no standing charters | None exists |
| D11 external agents | Development adapter only (P4-034A, P4-034B, owner acceptance); no production adapter |
| D12 Stage C scope | As delivered above |

| Amendment | Evidence |
|---|---|
| 1 breakpoint expressions | Security tests 11 and 17 |
| 2 policy versus availability | Test 18; product builds are checked on three systems (`tools/ci/agent_product.py`) |
| 3 authorisation through nested calls | Tests 1, 2, 12 and 13 |
| 4 adapter inspection | Test 17: a table of verified adapters, everything else refused |
| 5 interruption and takeover | Tests 5, 6 and 14 |
| 6 aggregate limits and audit | Tests 8, 15 and 16 |
| 7 broader orchestration | [AG-013](#ag-013) to [AG-017](#ag-017): "never touches the person's" tests in each |

The [18 mandatory security tests](./agentic-operation-security.md#mandatory-tests-before-the-access-rule-changes) are all covered. Test 7's open part, hostile test names, closed with [AG-013](#ag-013): results reach the model as counts and ids, as data. Tests that were renamed since their section was written: `product_builds_allow_agents_no_operation_class` became the product checks of `ide-agent-product`, `no_operation_class_is_allowed_to_agents_before_the_owner_decides` ended with the owner's decision, `prediction_is_refused_outside_the_charter_and_test_runs_stay_out` is `…_and_tasks_stay_out`, and `an_inherited_descriptor_refuses_the_agent_tree` is `inherited_descriptors_never_reach_the_agent_tree` (E-07).

### Found and fixed at this checkpoint {#ag-019-fix}

**Product defect (containment).** Everything an agent starts must run as its session's, under the session's limits. The converter of a recording did not: when an agent profiled a Java or Python program, `jfr` or `memray` turned the recording into a profile as a process of the person. It read a file the agent's program had written, with a time limit but without the session's memory, process and CPU limits. It now runs under the session that answers for the recording (`an_agents_capture_is_converted_under_its_sessions_limits`). When the session has ended first, the recording is the person's, and so is its conversion.

It was found by listing who marks a process as an agent's, with Sorite itself: session 20 of the [persistent CLI](./phase-4-validation.md#persistent-cli), 4 calls, none refused, 107.4 s, of which 105.8 s for rust-analyzer to load. The 11 references to `held_by` in 1.6 s showed tasks, listings and debug adapters; the shared function that runs providers' tools was missing from them. A text search finds the same lines in this case.

### Platforms {#ag-019-platforms}

Extended run 51855299547 on `8e62eea4` (CI runners):

| | Linux | Windows | macOS |
|---|---|---|---|
| Agent tests in the core (15 files, 143 tests) | 143 passed | 141 passed; 2 are for Linux and macOS only | 143 passed |
| Product build checks | 6, and 7 of 7 with the real lldb-dap | 6 | 6 (every agent operation refused) |
| Kernel limits on real systemd | All passed | Not applicable | Not applicable |
| Real lldb-dap agent session | Passed in this run | Last passed 2026-12-22 (run 50997213900, 7 of 7); not part of this run | Off |

Later run 51860618296 on `acb2c886`: Rust passed on Linux and macOS and debug acceptance passed; Windows was still running when this was written, and the four macOS dev builds were cancelled (**not verified**). The fix below had been tested on Linux only then (38 core suites); the next run has it.

Run 51869629369 on `3a7a6443`, which has the fix: Rust passed on Linux and macOS, and `an_agents_capture_is_converted_under_its_sessions_limits` passed on Windows too. Windows failed in one other test, a click in the Agents window that missed ([cause](./phase-4-validation.md#p4-040-missed-click)). The macOS dev build for Intel was cancelled (**not verified**).

Physical machines, Wayland and other distributions: not exercised (FINAL-000, ADR 0098).

### Deferred, with the owner's agreement asked {#ag-019-deferred}

| Package | Why | Proposed |
|---|---|---|
| AG-016 Docker Services | Needs the Docker provider (DS-007 to DS-016), which waits for the runtime decision ([ADR 0116](../adr/0116-executable-extension-runtime.md)) | Behind P4-043, after DS-016. AI has no service operation until then |
| AG-018 Databases | Database tooling (P4-028, P4-029) is not approved | Behind P4-043, only if it is approved |

### Limits that remain {#ag-019-limits}

1. **An agent cannot build before it debugs.** It may debug only a program that exists. After the person applies its fix it can run the tests, which build what they need, but it cannot rebuild and debug the program again: the person builds first. Whether a program is older than its sources is not checked. Tasks were kept out of agent sessions at AG-006; allowing one build step of a chartered configuration is a decision for the owner.
2. **One debug adapter.** Rust, C and C++ only. debugpy and netcoredbg may run code while they show a value, js-debug and the Java adapter are not verified. Agents are refused with all four.
3. **macOS** has no agent operation: there is no complete containment ([ADR 0102](../adr/0102-agent-process-containment.md)).
4. **Containment is not a sandbox.** An approved program runs with the person's rights. Without a systemd user session, limits on Linux are watched rather than enforced by the kernel.
5. An HTTP request in flight when the session ends is not cancelled; the agent can no longer read its answer. Fixed in [P4-040](./phase-4-validation.md#p4-040-agent-http).
6. The audit file on Windows has the permissions of the per-user folder it is in, no list of its own.
7. No comparison of an agent with and without Sorite has been made: model runs need the owner's consent and a cost limit (P4H-018). Nothing here says that agents work better.

### Decisions left to the owner {#ag-019-open}

- Accept the queue as complete, with AG-016 and AG-018 deferred as above.
- A build step for agents (limit 1).
- Expression evaluation, attach, sensitive memory and database queries: nothing is proposed. Each needs its own record.
- Removing the queue folder: it stays until AG-016 and AG-018 are placed or dropped.

### Owner decision (2026-12-26) {#ag-019-owner}

**Accepted, with the findings above outstanding.**

| Decision | Recorded in |
|---|---|
| AG-016 (Docker) and AG-018 (databases) wait until after P4-043 and their own prerequisites and approvals | Their packages |
| **A design** for a narrow build permission, so that an agent can rebuild an approved program before it debugs it again. It is presented with its security amendments and enabled only after separate approval | AG-020 |
| No general shell, no arbitrary tasks, no automatic installation of dependencies, no standing permission to build | AG-020 |
| Adapters stay restricted until each is verified operation by operation. macOS stays off until containment is shown | Unchanged |

Carried: requests in flight when a session ends (P4-040); the converters of recordings, also after a session ended, and the permissions of the audit file on Windows (P4-041); memory and processor time per agent over the whole process tree (P4H-010); comparisons of agents with and without Sorite (P4H-018).

## AG-020: Design of agent builds {#ag-020}

Design only, 2026-12-26: [ADR 0118](../adr/0118-agent-builds-of-an-approved-program.md) with security amendments 8 to 14, [threats T24 to T31 and tests 19 to 30](./agentic-operation-security.md#proposed-builds). No code changed and agents still cannot build. The owner accepted it the same day ([decision](#ag-020-owner)).

Found while reading the code for it: an agent's test run compiles code under an approval that does not cover the build definition, and for Rust passes neither `--locked` nor `--offline` ([finding](../adr/0118-agent-builds-of-an-approved-program.md#finding-test-runs)).

### Owner decision on the design (2026-12-26) {#ag-020-owner}

**ADR 0118 accepted, Rust first**, with five builds for each approval and one agent build at a time. The [additional requirements](../adr/0118-agent-builds-of-an-approved-program.md#owner-additions) are part of the record. The capability stays in test builds until the mandatory tests, an independent review and a separate decision to turn it on.

### Not in product builds yet (2026-12-27) {#ag-020-activation}

**The owner did not turn it on.** First the limits the independent review named must be answered: compiled build scripts and libraries that were exchanged ([R5](#ag-020-review-2)), scripts started by a path that is worked out (R8), and linked libraries of the project (S3). To be examined:

- output folders of the agent's own, with a bound;
- where reused build results come from, and whether they are intact;
- noticing exchanged build scripts and libraries;
- building again, to be safe, when linked libraries or changing inputs cannot be established;
- changes to the definition between the check and the start;
- the cost in storage, compile time, memory and cleaning up.

**An output folder of its own does not by itself show that a build is intact.** The design has to be shown against the failures themselves. Four things are told apart: an approved plan, where results come from, a successful compilation, and that a reviewed change is really in the program. A program is never reported as verified and current when an input or a result cannot be established. The five builds for each approval, the single build at a time, the protection of downloads and the supervision stay. Fixes that matter for agent test runs apply there too.

The revised design, its measured costs and an independent review go to the owner for another decision.

### The revised design {#ag-020-reuse}

2026-12-28, off in product builds then. What was wrong, the design, its costs and what stays open: [ADR 0118](../adr/0118-agent-builds-of-an-approved-program.md#reuse). The figures are in `data/ag-020-reuse.json`.

| Request of the owner | Answer | Evidence |
|---|---|---|
| Output folders of the agent's own, with a bound | One for each project, two at most over all runs, below Sorite's cache, gone when the session closes. Alone it stops none of the seven failures. The two are for one Sorite | `the_folder_goes_with_the_session`, `a_build_that_makes_too_much_is_stopped`, `a_program_that_is_debugged_keeps_its_folder` with a real lldb-dap; the person's `target/` stays as it was in `the_person_approves_what_a_build_runs_and_it_is_built` |
| Compiled scripts and libraries that were exchanged | Nothing of an earlier build is there when one starts, and every file is accounted for at the end | `exchanged_results_of_earlier_builds_are_never_taken_over`: a real build script, library and macro, built from other text, put in place with the old times |
| Conservative building again | Every build makes everything. Two designs that kept a part were rejected after their reviews ([first](#ag-020-reuse-review), [second](#ag-020-reuse-review-2)). What a wrapper around the compiler gives back cannot be known, so its program is *not known* ([third](#ag-020-reuse-review-3)) | `what_the_build_tool_does_not_notice_is_built_again`, `a_changed_library_of_the_project_is_linked_again`, `packages_from_elsewhere_follow_their_files_and_the_settings`, `a_build_finds_nothing_of_the_one_before_it` |
| Changes between check and start | The plan is compared as before ([above](#ag-020-review)); the project is read after it, directly before the start, and compared at the end | `a_result_exchanged_while_the_build_runs_leaves_the_program_in_doubt`, `a_project_file_that_changes_during_the_build_leaves_the_program_in_doubt` |
| Plan, origin, compilation and inclusion told apart | `plan`, `state`, and `program` with its own state, reason and `includes`, and `not_named` for changes with files the build tool did not name (called `unread` until the [fourth review](#ag-020-reuse-review-4)). The origin is the build itself, or *not known* | The same tests, `a_build_names_only_the_proposals_whose_files_it_read` |
| Never "verified current" when it cannot be established | *Not known*, and no proposal is named. That holds for programs the person built too, when an agent asks | The same, `build_records` and `a_program_the_person_built_is_not_vouched_for_to_an_agent` |
| The debugger uses what was built | It starts the program of the agent's folder, and refuses one that something else wrote | `the_agent_debugs_the_program_it_built` with a real lldb-dap; `the_tools_answer_once_and_refuse_a_replaced_program` |
| The same for agent test runs | **Not done.** Each run would be a full build, which changes what product builds do today | [Decided on 2026-12-29](#ag-020-on): ordinary test runs stay as they are |

Run on Linux, with Cargo 1.97 and 1.101 (`SORITE_TEST_TOOLCHAIN=1.97.0`, which has the test projects name it). **Correction:** runs before 2026-12-28 10:00 UTC that were said to use 1.97 only started the tests with it. Sorite took the newest installed Cargo for the builds since the program path is worked out, so they tested 1.101 twice. Windows compares by content; its results are recorded [below](#ag-020-reuse-ci), run by run.

### Review of the revised design {#ag-020-reuse-review}

2026-12-28, by a separate agent session that had not written the code, on `9693dede`. **Verdict: not ready to be turned on.** Exchanges between two builds, stopped builds and links in the folder were handled; what happens during and after a build was not. Nine tests were written before the correction. Eight of them failed on `9693dede`; the one about a build with errors passed there, because Cargo named the exchanged library in that case. It stays as a regression, and the rule behind it has its own test.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| F1 | P1 | The project's files were compared before the next build only: one that a script read could change during the build or before debugging | Compared at the end and before each debugging. `a_project_file_that_changes_during_the_build_leaves_the_program_in_doubt`, `a_project_file_that_changes_after_the_build_shows_before_debugging` |
| F2 | P1 | After a build only files that Cargo reported as unchanged were compared; what an earlier script had written was not among them | Every changed file has to be explained. `what_a_script_wrote_and_something_exchanged_during_the_build_shows`, `what_a_built_unit_makes_is_explained_and_nothing_else` |
| F3 | P1 | A build with errors sealed what had been exchanged while it ran | The same rule after errors. `what_was_exchanged_while_a_build_failed_is_not_kept`, `a_unit_that_failed_is_explained_only_when_the_build_did` |
| F4 | P1 | Nothing of the project was compared when it had no build-time code, so a source with an old time was not built | Always compared. `an_older_source_is_built_also_where_the_build_runs_no_code` |
| F5 | P1 | A Rust source that a script reads as data was taken for noticed | Any change builds the project's packages again. `a_source_that_a_script_reads_makes_the_script_run_again` |
| F6 | P2 | A link put in the folder's place was followed, and files elsewhere were removed | The folder must be the one that was made. `a_link_in_the_folders_place_is_not_followed`, `a_link_or_another_folder_in_its_place_is_not_touched` |
| F7 | P2 | The folder stayed after the session, two were allowed for each session, and one could stay after Sorite ended | Finished runs no longer hold it; two over all sessions; a lock tells which are abandoned. `the_folder_goes_with_the_session`, `folders_nobody_uses_are_removed_by_the_next_one` |
| F8 | P2 | 8 GiB was looked at only after a build | Every two seconds; the build is stopped and the folder emptied. `a_build_that_makes_too_much_is_stopped` |
| F9 | P2 | `build.build-dir` put intermediate files where nothing was compared | Overridden. `everything_a_build_makes_is_in_the_folder_of_the_run` |
| F10 | P3 | A change seen right after the start was no reason for doubt, if the build ended before it was stopped | It is |
| F11 | P3 | Lost output lines passed silently | A file nobody named is not explained; for the folder of a script that was not enough ([H4](#ag-020-reuse-review-3)) |
| F12 | P3 | Times of files and the clock decided | Contents decide; no time of a source is compared with another |
| F13 | P3 | The program's working folder could lie outside the open folder | Only inside, else the project's folder |
| F14 | P3 | The documents claimed too much | Corrected in [ADR 0118](../adr/0118-agent-builds-of-an-approved-program.md#reuse) |

Found while correcting it:

- **The newest Cargo sorts its results differently** (one folder for each unit). The extended run [52240371933](https://github.com/rowan-smith/Sorite/actions/runs/52240371933) showed it: two tests failed on Linux because they looked in the old places. The correction reads both layouts. That every test ran with both was true only from the [third review](#ag-020-reuse-review-3) on.
- **What is built again in the same build** could be exchanged between its compilation and the linking. Sorite now notes each file when Cargo says it is done. `what_changes_after_the_tool_said_it_was_done_leaves_it_in_doubt`.
- **rust-analyzer can make the person's `target/` first**, without the mark of a cache. Its files then counted as the project's. The provider names that folder now.

### Second review of the revised design {#ag-020-reuse-review-2}

2026-12-28, by another separate agent session that had not written the code, on `6df00fca`. **Verdict: not ready to be turned on**, with 16 findings, eight of them serious. Of the first review, F3, F4, F6, F8 and F9 were closed, F10, F11 and F13 looked closed from reading, and F1, F2, F5, F7, F12 and F14 were open in part.

Four of the first six findings have one cause: the design kept some of what an earlier build made and had to know everything that such a result depends on. Correcting them one by one would have been the third version of the same rule. **Nothing is kept any more** ([ADR 0118](../adr/0118-agent-builds-of-an-approved-program.md#reuse)); what that costs is measured there. Findings marked * were reproduced with a test that failed on `6df00fca` first.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| G1* | P1 | A script that ran again found what the older one had written, and kept it | The folder is empty. `what_an_earlier_script_left_is_not_found_by_the_next` |
| G2 | P1 | A vendored package outside the project was not compared | Built from nothing, and its files are read with the project's. `packages_from_elsewhere_follow_their_files_and_the_settings`, `a_package_from_elsewhere_that_changes_after_the_build_shows` |
| G3* | P1 | Packages from elsewhere that were kept did not follow a changed setting that their script reads | The same: the first of these two tests |
| G4 | P1 | What Cargo saves of a script's output could be exchanged for the next build | There is no next build that reads it |
| G5 | P1 | A folder of the project that was exchanged as a whole and put back was not noticed | Folders are compared too. `a_project_file_written_during_the_build_leaves_it_in_doubt` |
| G6 | P1 | The same in the output folder | For what Cargo said is done: `what_changes_after_the_tool_said_it_was_done_leaves_it_in_doubt` (Linux). While Cargo still fills a folder: [a stated limit](../adr/0118-agent-builds-of-an-approved-program.md#reuse-open) |
| G7 | P1 | Libraries that the program loads at its start were not looked at before debugging | Everything the build made is. `a_file_that_changes_after_the_build_shows`, `a_project_file_that_changes_after_the_build_shows_before_debugging` |
| G8* | P1 | The person's builds were called *current* to an agent although nobody compared what they took over | *Not known* to an agent. **This also changes product builds**, where agents debug programs the person built. `a_program_the_person_built_is_not_vouched_for_to_an_agent` |
| G9 | P2 | Another build could take the folder of a program that was running | It stays, and the build is refused. `a_program_that_is_debugged_keeps_its_folder` |
| G10 | P2 | A folder in use for more than a week could be removed as an old one | Its lock is looked at. `folders_nobody_uses_are_removed_by_the_next_one` |
| G11 | P3 | When the session ended, whatever was in the folder's place was removed | Only the folder that was made. `a_link_or_another_folder_in_its_place_is_not_touched` |
| G12 | P3 | A profile called like one of Cargo's hashes made all files one unit | The profile's folder is not taken for one. `a_profile_that_is_named_like_a_unit_is_none` |
| G13* | P3 | A package from elsewhere with the project's name made the build fail | The package is named by its place. `a_package_from_elsewhere_can_have_the_name_of_the_projects_own`, `a_package_is_named_by_its_place` |
| G14 | P3 | A source in a folder that calls itself a cache stayed as it was for ever | Everything is built. Its later changes show, because Cargo names it |
| G15 | P3 | `rust-toolchain.toml` was not followed with several toolchains installed | **A defect of the person's tasks as well**: the compiler came from the version the file names, and Cargo from the newest one. Both come from one place now: `cargo_comes_with_the_toolchain_the_project_asks_for`. An agent's build is refused when the file's toolchain is not there: `a_toolchain_that_is_not_there_is_not_replaced_by_another` |
| G16 | P3 | With `-Csave-temps` and `--emit=asm` the program is never *current* | [A stated limit](../adr/0118-agent-builds-of-an-approved-program.md#reuse-open): it errs on the safe side |

Five statements of ADR 0118 went further than the code did. The amendment was written again.

Found while correcting it:

- **A language server can make the person's `target/` during an agent's build**, which changes the project's folder. That is no change of the project and does not count.
- **Whatever stands in a log message is not carried out when nobody reads the log.** The first correction of G11 left the folder in place as part of a message, so it was removed after all. Its test showed it.

Not looked at by this review: Windows, macOS, a real debug session and two Sorites at once.

### Third review of the revised design {#ag-020-reuse-review-3}

2026-12-28, by a third separate agent session that had not written the code, on `24a588e8`. **Verdict: not ready to be turned on.** It closed 13 of the 16 findings of the second review and found ten more. Two of them need nobody who attacks anything. Findings marked * have a test that failed on `24a588e8`.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| H1* | P1 | A wrapper around the compiler that keeps earlier results gave one back, and the program was *current* | *Not known* with any such wrapper. `a_wrapper_around_the_compiler_leaves_the_program_in_doubt` |
| H2* | P1 | A proposal for `README.md` or for a file no module names was listed as contained in the program | Only when the build read all its files; the others are named. `a_build_names_only_the_proposals_whose_files_it_read` |
| H3* | P2 | Every package's `target` folder was passed over, not only the one the person's builds write to | Only that one. `a_folder_that_only_looks_like_output_is_compared` |
| H4* | P2 | Messages of Cargo over 8 KiB were lost. A package with 300 features was never *current*, or its program was not found, **also in the person's own builds**; for a script's folder a later exchange went unnoticed | Read up to 1 MiB; a longer one leaves the program *not known*. `a_package_with_hundreds_of_features_is_known` |
| H5 | P2 | A folder further up, with finished results in it, was moved away during the build and put back | **Not corrected: a [stated limit](../adr/0118-agent-builds-of-an-approved-program.md#reuse-open).** Cargo changes these folders itself while it builds, so their change time says nothing |
| H6* | P3 | Any file called `CACHEDIR.TAG` hid its folder, the project's own among them | The agreed first line is needed, and a project or package is never a cache. The test of H3 |
| H7* | P3 | False doubt with `build.dep-info-basedir`, and with a link into `target/`. A log file written into the project leaves the program *not known* | The first two are corrected: `sources_with_shortened_names_are_found`, `a_link_to_the_persons_output_is_passed_over`. The third stays: a script can read any file there |
| H8 | P3 | A program that Sorite had removed for another build was said to be written by something else | It is said to be gone. `a_program_something_else_wrote_is_told_apart` |
| H9 | P3 | A folder that a script made read-only could not be removed, and later builds were refused | It is made writable first. `a_folder_nothing_can_be_removed_from_goes_too`, run without administrator rights as well |
| H10 | P3 | The limits hold for one Sorite, not for several | Said in ADR 0118 |

It also named eight statements in the documents that were not true, and that a run said to use Cargo 1.97 had used 1.101. They are corrected.

Not looked at by this review: Windows, macOS, two real Sorites at once, a real `sccache`, the size limit with real gigabytes, and the figures for cost.

### Fourth review of the revised design {#ag-020-reuse-review-4}

2026-12-28, by a fourth separate agent session that had not written the code, on `189c5588`. **Verdict: not ready to be turned on.** Of the third review it closed H3, H4, H6, H8 and H9 and found H5, H7 and H10 fairly stated; H1 and H2 were open in part. It found eight points. Those marked * have a test that failed on `189c5588`.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| R1* | P1 | A `.cargo/config.toml`, lock file or toolchain file of a member, which Cargo never reads from there, counted as read. A proposal for it was listed as contained | Only the settings that were in force count; complete since the [fifth review](#ag-020-reuse-review-5). `settings_the_build_never_reads_are_not_in_the_program` |
| R2* | P2 | A script that names a folder, or a file that is not there, made the program *out of date* at once and always | In an agent's build the folder's files are compared; a missing file counts once it appears. `a_script_that_names_a_folder_does_not_make_the_program_outdated` |
| R3 | P2 | `unread` said that a change is not in the program, though a script can have read the file without saying so | Called `not_named` and described as that. The tests above check the lists |
| R4* | P2 | A linker of the project's own that hands back an earlier program left it *current* | *Not known* with a linker that Sorite does not know. `what_can_answer_with_an_earlier_result_leaves_the_program_in_doubt`, `only_known_linkers_outside_the_project_are_linkers` |
| R5* | P3 | `-Cincremental` with a folder elsewhere brought earlier results back | *Not known*. The first test of R4 |
| R6* | P2 | A toolchain named by its folder was silently replaced by another. From reading: so was one named by its day | Refused. `a_toolchain_the_project_names_by_its_folder_is_not_replaced`, `a_toolchain_that_is_asked_for_by_folder_or_day_has_to_be_that_one` |
| R7* | P3 | A wrapper switched off with an empty text was looked for as a program; a `build.rs` beside `build = false` stopped every build | Both are taken as switched off. `what_the_project_switches_off_is_off` |
| R8 | P3 | A file that a proposal removes was not mentioned | Listed as not named, unless it was moved into a file that was read. `a_file_that_nobody_read_is_named_and_a_moved_one_is_not` |

It also found statements in ADR 0118 and in the architecture page that said more than is true; they are corrected. After the corrections, 64 tests pass with Cargo 1.97 and with 1.101 on Linux, and the two with a real debugger. One older test failed once with 1.97 because it listed a folder that Cargo was just removing; the test now passes over a folder that is gone.

These corrections were reviewed next, and R1 and R2 were not fully closed by them.

### Fifth review of the revised design {#ag-020-reuse-review-5}

2026-12-28, by a fifth separate agent session that had not written the code, on `432c3d10`. **Verdict: not ready to be turned on, but close.** The empty folder, the comparison of its files and of the project held. R3 to R8 of the fourth review are closed; R1 and R2 were open in part. All but N7 were shown with real Cargo workspaces.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| N1 | P1 | A script that names a folder made every change in that folder count as contained, the `README.md` too | A folder counts for *out of date* only. `what_lies_in_a_folder_a_script_names_is_not_in_the_program_for_that` |
| N2 | P2 | A file outside the project that was removed while the build ran left the program *current* | *Not known*; for a named folder elsewhere, its own change time counts too. `a_file_elsewhere_that_goes_while_the_build_runs_leaves_the_program_in_doubt` |
| N3 | P2 | The settings of a package that runs in the build, and the manifest of a package around the one that is used, counted as contained | Of manifests only the one nearest to each source. `settings_of_a_package_that_runs_in_the_build_are_not_in_the_program`, `only_the_nearest_manifest_of_a_source_is_one_the_build_read` |
| N4 | P3 | A proposal that only makes a folder was listed as contained | Listed as not named. `a_file_that_nobody_read_is_named_and_a_moved_one_is_not` |
| N5 | P2 | **The person's builds** became slower while an agent session was open: 3.3 s instead of 0.06 s for six programs and a named folder of 800 MiB. Only in `432c3d10`, never in a release | Folders are not read for the person's builds; such a program is *not known*, where it was wrongly *out of date* before |
| N6 | P3 | False doubt with the linkers `gold` and `bfd` and with a script that names its own output folder; a wrong reason for a missing file | `only_known_linkers_outside_the_project_are_linkers`, `a_script_that_names_its_own_output_leaves_the_program_current` |
| N7 | P3 | From reading: a script can choose a linker itself; `LINK.EXE` was not recognised | The first is a [stated limit](../adr/0118-agent-builds-of-an-approved-program.md#reuse-open), the second is corrected |

It also named statements in ADR 0118 and in the architecture page that said more than is true; they are corrected. The four new tests in `agent_builds.rs` and the corrected one for a named folder fail on `432c3d10`. After the corrections, 68 tests pass with Cargo 1.97 and with 1.101 on Linux, and the two with a real debugger. These corrections were reviewed next.

### Sixth review of the revised design {#ag-020-reuse-review-6}

2026-12-28, by a sixth separate agent session that had not written the code, on `f9ec1a24`. **Verdict: not ready to be turned on; the remaining work is small.** The empty folder, the comparison of results and of the project, and the four separate statements held. N1, N4, N5 and N7 of the fifth review are closed, N2, N3 and N6 were open in part. All seven points were shown with real Cargo workspaces. Those marked * have a test that failed on `f9ec1a24`.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| S1* | P1, needs a race | A file in a folder that is not compared (`node_modules`, `target`): when the whole folder went while the build ran, the program was *current* | *Not known*. `a_folder_passed_over_that_goes_while_the_build_runs_leaves_the_program_in_doubt` |
| S2* | P1, needs a race | A folder outside the project, or a link to it, exchanged while the build ran: *current*, because the new files are old | The time of the folder and of the links on the way counts. `a_folder_elsewhere_that_is_exchanged_leaves_the_program_in_doubt` |
| S3* | P1, limited effect | The manifest of a package that is not in the build counted as contained when one of its files is used | Only manifests of packages that Cargo says it built. `the_manifest_of_a_package_that_was_not_built_is_not_in_the_program` |
| S4* | P2 | An example with generated code was always *out of date* | What the build wrote is found by the build's folder, not by the program's; in the person's builds by the folder's cache mark. `an_example_with_generated_code_is_known` |
| S5* | P3 | A file that a script names and that is never there left the program *not known* | It does so only when something changed where it would be. `a_file_elsewhere_that_nobody_touches_leaves_the_program_current` |
| S6 | P3 | Comparing folders outside the project took 7 s for 2,000 folders on each side | The project's folders are worked out once |
| S7 | P3 | A person was told to clean the project when a script names a folder, which does not help | The first reason stays. `a_folder_that_a_script_names_stays_the_reason` |

The statements it found untrue in ADR 0118 and in the architecture page are corrected. After the corrections, 73 tests pass with Cargo 1.97 and with 1.101 on Linux, and the two with a real debugger. These corrections were reviewed next, which found S1 and S2 open in part.

### Seventh review of the revised design {#ag-020-reuse-review-7}

2026-12-28, by a seventh separate agent session that had not written the code, on `8358da40`. **Verdict: not ready to be turned on, but close; none of it needs a redesign.** S3 to S7 of the sixth review are closed. It measured S6 again: 4,000 folders on each side take 0.74 s for the whole build. V1 to V5 were shown with real Cargo workspaces. Those marked * have a test that failed on `8358da40`.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| V1* | P1, narrow race | A link that leads through another link, which is switched while the build runs: *current* | Every link on the way counts. `a_link_behind_a_link_that_is_exchanged_leaves_the_program_in_doubt` |
| V2* | P1, narrow race | `node_modules` exchanged as a whole while the build ran: *current* | *Not known* when it is another folder afterwards, or when one between it and the file changed. `a_folder_passed_over_that_is_exchanged_leaves_the_program_in_doubt` |
| V3* | P2, new since the sixth review | A script that names `.git/HEAD` and runs `git status` left the program *not known* at every build | The file's own time is enough there on Linux. `a_lock_that_git_makes_for_a_moment_leaves_the_program_current` |
| V4* | P3 | A folder with the mark of a cache went while `target/` appeared: *current* | *Not known*. `a_cache_that_goes_while_the_build_runs_leaves_the_program_in_doubt` |
| V5 | P3 | ADR 0118 was wrong about the manifests of vendored packages | Corrected |
| V6 | P3 | From reading, the person's builds only: a project inside a folder with the mark of a cache had its sources taken for results | A cache that holds the project is not the output. `sources_in_a_cache_are_no_results` |

After the corrections, 77 tests pass with Cargo 1.97 and with 1.101 on Linux, and the two with a real debugger. These corrections were checked next.

### Eighth review, of those corrections {#ag-020-reuse-review-8}

2026-12-28, by an eighth separate agent session that had not written the code, on `ce8b4621`. **Verdict: not ready.** V1, V4, V5 and V6 are closed; V2 was not for one layout, and the correction of V3 brought two new cases. All four were shown with real Cargo workspaces, W1 to W3 also with Cargo 1.97. Each has a test that failed on `ce8b4621`.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| W1 | P1, a folder must be exchanged during the build | A package that `node_modules` reaches through a link into its own store, exchanged there: *current* | Judged is the real place of a file, with every folder up to the one that is passed over. `a_store_behind_links_that_is_exchanged_leaves_the_program_in_doubt` |
| W2 | P1, new with V3 | `node_modules` is a link itself, and the folder behind it was exchanged: *current* | The same test |
| W3 | P1, very narrow, new with V3 | `node_modules` exchanged and put back while `target/` appeared: *current* | A new time is excused only if the folder around it has none. `a_folder_that_is_put_back_leaves_the_program_in_doubt` |
| W4 | P2 | A script that names `.git/HEAD` of a repository around the project, or of a further working tree, and runs `git status`: *not known* at every build | The same rule holds outside the project. `a_repository_outside_the_project_leaves_the_program_current` |

The two rules that existed before are one now: what was moved has a new time, and so has the folder it was moved in. That is true on Unix only, so Windows has no exception. A script that names a file in `.git` that is not there still leaves the program *not known* when Git makes a lock; the ADR says so. After the corrections, 80 tests pass with Cargo 1.97 and with 1.101 on Linux. The ninth review looked at these corrections.

### Ninth review, of those corrections {#ag-020-reuse-review-9}

2026-12-28, by a ninth separate agent session that had not written the code, on `1257c2bd`, with about 30 cases in real Cargo workspaces. **Verdict: not ready.** W1, W3 and W4 are closed on Linux, W2 only in part. No doubt was found in ordinary use, with real Git among the cases. Each of the three has a test that fails on `1257c2bd`.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| X1 | P1, a link must be switched during the build | A script names a folder with a link in it, which leads through another link (`current`) or into a store. That one is switched or exchanged: *current* | Each link in a folder that nobody compared is judged like a named file, and each link of the project is followed to its end. `what_is_behind_the_links_of_a_named_folder_is_not_taken_for_what_was_read` |
| X2 | P1, the rest of W2 | The same exchange behind `node_modules` was seen or not, depending on whether the script wrote the way with `..` | Only real places are compared, for each link on the way and for the end. How the way is written has no part in it. `a_store_behind_links_that_is_exchanged_leaves_the_program_in_doubt`, now one folder deeper and with three ways of writing it |
| X3 | Very narrow | A named file that is not there appears for a moment while `target/` appears beside it: *current* | A new time of the folder counts for a file that is not there, whatever explains it. `a_file_that_was_there_for_a_moment_leaves_the_program_in_doubt` |

- **What the correction changes in the rule.** Before, a way was judged by its text and by its end. Now it is judged by every real place the system comes by. X1, X2, W1 and W2 were all cases of that difference.
- **Said now in the ADR:** a file that nobody names, and that appears for a moment while an output folder appears in the same folder, does not show.
- After the corrections, 82 tests pass with Cargo 1.97 and with 1.101 on Linux. The tenth review looked at these corrections.

### Tenth review, of those corrections {#ag-020-reuse-review-10}

2026-12-28, by a tenth separate agent session that had not written the code, on `1b7c7656`, with 24 cases in real Cargo workspaces. **Verdict: not ready**, for one reason. X1 to X3 are closed on Linux. No frequent doubt was found, and no cost: with 20,000 links in a project, or 15,000 linked packages in a named folder, the time stays within the noise.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| Y1 | P1, something must be removed during the build | What a link leads to is removed while the build runs, by a package manager for example. Afterwards the way ended at the link, and the folder it had led to was not looked at: *current*. Older than X1 | The place where a link leads is on the way, also when nothing is there. `what_a_link_leads_to_that_goes_while_the_build_runs_leaves_the_program_in_doubt`, eight cases. **The gap was also in the person's own builds**, which product builds have, and is closed there with the same function |
| Y2 | P3, new with X2 | A package reached through a link is in doubt when something changed beside that link and in the folder around, although its files were compared | Kept, and said in the ADR. On Windows one new entry beside the link is enough |
| Y3 | P3, new with X1 | The project's `.venv` is a link whose end is switched: *outdated*, although nobody used it | What is not compared is left out: `an_environment_that_a_link_leads_to_is_no_reason_for_a_doubt`. For other links of the project the answer is now *not known* |
| Y4 | A sentence | A named `node_modules` does not cover a `node_modules` further down in it | Said in the ADR |

The review also saw Sorite refuse a build with 40,000 links in the project's root, with "no package of the project makes `app`". That is a refusal and no false answer; the cause was not looked into. After the corrections, 84 tests pass on Linux. The eleventh review looked at these corrections.

### Eleventh review, of those corrections {#ag-020-reuse-review-11}

2026-12-28, by an eleventh separate agent session that had not written the code, on `c87fe33b`, with 32 cases in real Cargo workspaces. **Verdict: not ready**, for one line. Ten ways of removing something on the way, broken links in the middle and chains of three links among them, all gave a doubt. No frequent doubt was found.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| Z1 | P1, a link must be switched or its end removed during the build | A link that is written with `/` or `/.` at its end hid the next link, because the system then answers for what is behind it: *current*. Older than all of these corrections, and also in the person's own builds | Such an ending is taken off before each step. More forms in `what_is_behind_the_links_of_a_named_folder_is_not_taken_for_what_was_read` and `what_a_link_leads_to_that_goes_while_the_build_runs_leaves_the_program_in_doubt`; `where_a_link_led_shows_however_the_link_is_written` for the person's builds |
| Z2 | Very rare | For links of the project itself only the links on the way were judged, not the folders. A change that was undone within the build did not show, and the ADR said it would | The folders are judged too. The case of a link that no script names, in the second of those tests |

**A test that looks for such cases itself.** Reviews five to eleven each found another way to write or change the same thing. Two tests now make random folders, files and links to each other, written in every way, and random changes, some of them undone. Whenever something else was at a place for a while, Sorite has to notice: `whatever_else_was_at_a_place_for_a_while_shows` for the function that the person's builds use, and `whatever_else_a_build_of_the_project_could_read_shows` for a project with `node_modules`, with what lies beside it and with folders that a script names. With the correction of Y1 or Z1 taken out, the first one fails at once.

They found two more kinds, both unlikely in practice and both corrected:

- a folder that the way goes into only to leave it again with `..`, and that was away for a moment;
- a file where a link with `/` at its end needs a folder.

After that, 9,600 random cases of the first kind and 4,000 of the second passed. **The second number said less than it seemed to**: in nearly all of those cases the project itself had changed, so that everything was in doubt anyway ([R2](#ag-020-reuse-review-12)).

### Twelfth review {#ag-020-reuse-review-12}

2026-12-28, by a twelfth separate agent session that had not written the code, on `4d82ebb5`. **Verdict: not ready, for small reasons outside the ordinary behaviour.** It found no false *current* that an ordinary tool or habit causes, and no frequent doubt. Npm links, a home folder behind a link, `git commit` during the build and a member that names `../../data/file` stayed *current*.

| # | Weight | Finding | Correction and test |
|---|---|---|---|
| R1 | A test | A unit test had lost its mark for Unix and would have failed on Windows | The mark is back |
| R2 | The evidence | The random test of agent builds was in doubt in 95 of 100 cases before it judged anything. It noticed no correction that was taken out | Built anew, see below |
| R3 | Theoretical | A folder **outside** the project that the way only passes through with `..` and that was away for a moment: *current* | Such a folder is judged. `a_folder_elsewhere_only_passed_through_and_put_back_leaves_the_program_in_doubt` |
| R4 | Theoretical | The project's folder itself exchanged and put back while a tool folder appears in it: *current*. The new folder explained the new time | It explains it only if the folder around has no new time. `a_project_that_is_put_back_leaves_the_program_in_doubt_beside_a_new_tool_folder` |
| R5 | A sentence | A project link that leads nowhere gives a doubt when anything comes or goes in the nearest folder there | Said in ADR 0118; the message names the link |
| R6 | The record | "Closed in the person's own builds" holds for files that are not there. A file behind a link that was switched while a build of the person ran is still *current* there, as before | Said here. An agent is never told so about such a program |
| R7 | A message | A build is refused if `.cargo/config.toml` is itself a link, and the message said "cannot be read" | The message says that it is a link |

**On Windows** the extended run on `c87fe33b` found one more: `node_modules` exchanged and put back while an output folder appears beside it was *current*, because Windows gives a moved folder neither a number that Sorite may read nor a new time. There a new time of the folder around now puts what is not compared in it in doubt.

**The random test, built anew.** Changes happen mostly where nothing is compared, links pass through random folders with `..`, folders lie in one another, and it fails if too few real changes were judged. In 300 rounds with each of four seeds, about 140 real changes per seed were judged for agent builds and 430 for the person's, and none was missed; 700 rounds with each of three more seeds found none either. Taken out one at a time, these corrections make a test fail within 80 rounds: Z1, Y1, the place behind a broken link and the comparison of both sides of a folder. The folders passed through do so with some seeds only, not with the one that runs in every test run. Z2 and R4 were hit after several hundred rounds and with one of three seeds, R3 not in 2,100. These four have tests of their own.

**Its limits**: it moves no folder outside the project that holds another one it uses, which stays open in ADR 0118, and it runs on Unix only.

### Thirteenth check, of those corrections {#ag-020-reuse-review-13}

2026-12-28, by a thirteenth separate agent session that had not written the code, on `47c9967b` and limited to that commit. **Verdict: ready for the owner's decision.** It ran 21 further cases with real Cargo builds, a first real `cargo build`, `npm ci`, `npm install` and `pytest` of the person during the agent's build among them, and took each correction out again. It found no false *current* and no frequent doubt.

| Finding | Correction |
|---|---|
| Uncompared folders that appear for the first time at two neighbouring levels give one doubt | Said in decision 4 of ADR 0118, which is a list now |
| No test showed the correction for Windows alone | `a_folder_that_is_put_back_inside_the_project_leaves_the_program_in_doubt` |
| What this page said about the folders passed through held for some seeds only | Corrected above |
| A first `target/` together with anything that comes or goes beside the project folder gives one doubt | Said in decision 4 |

It did not run anything on Windows or macOS. The Windows result is in the [CI record](#ag-020-reuse-ci).

### CI of the revised design {#ag-020-reuse-ci}

- `9693dede`, extended run [52240371933](https://github.com/rowan-smith/Sorite/actions/runs/52240371933): 31 of 33 tests passed on Windows and 35 of 37 on Linux. The same two failed on both, as said above. macOS refuses agent builds; its Rust job passed.
- `6df00fca`, extended run [52248575140](https://github.com/rowan-smith/Sorite/actions/runs/52248575140): all agent build tests passed on Windows and Linux.
- `24a588e8`, extended run [52265865150](https://github.com/rowan-smith/Sorite/actions/runs/52265865150): all tests that build with Cargo passed on Windows and Linux. Two new unit tests failed on Windows, both through mistakes of their own ([record](./phase-4h-validation.md#p4h-008-ci)).

- `432c3d10`, extended run [52282896116](https://github.com/rowan-smith/Sorite/actions/runs/52282896116): all tests that build with Cargo passed on Windows and Linux. One window test failed on macOS through a mistake of its own ([record](./phase-4h-validation.md#p4h-008-ci)).
- `8358da40`, extended run [52293761859](https://github.com/rowan-smith/Sorite/actions/runs/52293761859): all agent build tests passed on Windows and Linux. The macOS Rust job got no machine: **not verified**.
- `ce8b4621`, extended run [52299599761](https://github.com/rowan-smith/Sorite/actions/runs/52299599761): all agent build tests passed on Windows and Linux; Rust passed on macOS too.
- `c87fe33b`, extended run [52316938744](https://github.com/rowan-smith/Sorite/actions/runs/52316938744): all agent build tests passed on Linux and 65 of 66 on Windows. The one that failed was a real gap there ([twelfth review](#ag-020-reuse-review-12)). Rust passed on macOS.
- `efec9a5b`, extended run [52345180452](https://github.com/rowan-smith/Sorite/actions/runs/52345180452): **all agent build tests passed on Windows and Linux**, the corrected case and its new variant among them. Rust passed on macOS.

- `f0b850f7`, extended run [52505149275](https://github.com/rowan-smith/Sorite/actions/runs/52505149275) of 2026-12-29: `agent_builds` passed on Windows (67 tests) and Linux (87), two more on each only run when asked for. The other Rust tests passed on both and on macOS. The run as a whole is red because three macOS jobs got no machine.

### Turned on (2026-12-29) {#ag-020-on}

**The owner approved agent-controlled Rust builds in product builds**, once the extended tests on Windows and Linux had passed. They had, on the approved design (`efec9a5b`) and again on the code of that day (`f0b850f7`, both above). What the decision says:

- The design stays as accepted: every build from nothing, folders of its own, approvals, limits, stopping, checks of the results, and the documented limits.
- macOS stays restricted.
- No general shell, no authority to build that follows from something else, no unrestricted installation of dependencies.
- The person is told that a build runs with their rights and is neither sandboxed nor hermetic.
- **An independent security review by a person comes before the public release.** The thirteen reviews above were made by AI models and do not replace it.
- Ordinary agent test runs keep reusing earlier results. Their results are told apart from verified evidence that a reviewed correction is in the program and passed its tests. A clean mode that can be chosen separately is examined in a bounded follow-up, AG-021, which does not delay Phase 4H.

What changed: `build.run` is allowed where agentic debugging is (`access.rs`), so the three tools exist in product builds for Linux and Windows. **The check of the product build now builds a real Cargo project**: an agent that may only debug is refused; one that may build is offered the tools, waits for the approval while nothing runs, builds once with `--frozen` in a folder of its own, gets a program that is up to date, and must ask again for the next. On macOS the same check requires that nothing is offered. It passes on Linux (8 of 8); CI runs it on all three systems. In extended run [52533116970](https://github.com/rowan-smith/Sorite/actions/runs/52533116970) on `cd52e6ee`, the first with this change, it passed on Windows and Linux (8 of 8 each), and so did `agent_builds` (67 on Windows). macOS had no machine then; it passed there in run [52559239977](https://github.com/rowan-smith/Sorite/actions/runs/52559239977) on `d113dd7d`, with all Rust tests: **no tool to build is offered on macOS**.

### What was built {#ag-020-built}

`build.run` with three tools (`sorite.build_run`, `sorite.build_approval`, `sorite.build_result`), the approval on the session card, and the same protections for agent test runs in all six languages. How it works: [agent builds](../architecture/platform/agentic-operation.md#agent-builds). What differs from the design: [as built](../adr/0118-agent-builds-of-an-approved-program.md#as-built). A product build has them on Linux and Windows since [2026-12-29](#ag-020-on), and none on macOS (`agent_product.py`).

| Requirement of the owner | How it is met | Shown by |
|---|---|---|
| Build scripts, macros, wrappers, local dependencies and generated code can run | Named in the approval and part of the fingerprint; the approval says that building runs code with the person's rights. **The first version missed some of them** ([F1 to F3](#ag-020-review)) | `the_person_approves_what_a_build_runs_and_it_is_built`; `ide-lang-rust` `agent_build` tests (wrappers, linkers, what a script includes) |
| The fingerprint covers executables, configuration, transitive definitions and executable inputs | Identity of Cargo, the compiler and its library, linker and wrappers; every manifest, lock file, `.cargo` file up to the root, toolchain file; build scripts and macro sources; variables as keyed digests. **This was not true of the first version** ([F1 to F3](#ag-020-review)); it is now | `each_changed_part_of_the_build_definition_asks_again` (six kinds of change, two of them files that did not exist before); `each_part_that_changes_is_named` |
| The race between check and start | Compared right before the start, looked at again right after it (the tree is stopped) and at the end. Files that appear are seen since [F6](#ag-020-review) | `a_definition_that_changes_while_it_builds_leaves_the_program_in_doubt`; `a_file_changed_and_changed_back_is_noticed` |
| The protections for agent test runs | A form that installs nothing and the approved definition, per language | `a_changed_build_definition_needs_the_persons_approval_before_tests_run`; `tests_real` with Cargo, .NET, Maven, Gradle, pytest, unittest, Jest, Vitest and CTest |
| Offline is not isolation | Said in the approval, the guide and the architecture page | The window test looks for the sentence |
| An outdated or unverifiable program never counts | Only a program that is up to date names the proposals it includes, and only those that were on disk (since [F4 and F5](#ag-020-review)); a test run that starts programs built earlier verifies none | `build_records` tests; `a_build_names_the_applied_proposals_it_includes`; `coverage_runs_and_verifies_an_applied_proposal` |
| Existing supervisor, runner, evidence and waiting | No second runner: the same launch path as the person's tasks | `the_tools_answer_once_and_refuse_a_replaced_program` (one operation for the whole build) |
| Real Cargo workspaces | `tests/agent_builds.rs`, 86 tests on 2026-12-28, two of them with a real debugger, that run in the normal suite on Linux and Windows | The file |

**Mandatory tests 19 to 30** ([list](./agentic-operation-security.md#proposed-build-tests)):

| Test | State |
|---|---|
| 19 Only an approved configuration | Passes for a configuration outside the charter, one that does not exist and one that was changed. The other excluded kinds are refused too: `a_chartered_configuration_that_launches_no_built_program_is_refused` |
| 20 Each part of the plan | Passes. The moment right before the start is hit by `a_definition_that_changes_right_before_the_start_ends_the_build` for a changed file and, since the review, by `a_new_setting_right_before_the_start_ends_the_build` for a new one |
| 21 Proposals | Passes |
| 22 Missing dependency | Passes: typed result, unchanged lock file. Cargo is held to `--frozen`; a local registry counts connections and sees none, while a control run without the protection does connect. A missing toolchain is refused before anything runs (`ide-lang-rust`) |
| 23 What a script leaves behind | Passes on Linux, also for a process that left its group. The Windows version of the test looks with `tasklist`; it runs in CI |
| 24 Other, missing, linked and replaced programs | Passes for links, replaced and missing programs. Another target: `a_program_the_project_does_not_make_is_never_up_to_date` |
| 25 States of a program | Passes since the review: `a_program_something_else_wrote_is_not_vouched_for_by_a_build_with_nothing_to_do` |
| 26 Evidence | Passes since the review: `a_build_names_no_proposal_that_was_undone`, `a_run_verifies_only_proposals_whose_change_is_on_disk` |
| 27 The person's work | Passes for unsaved files, a running build and the reverse case. Debugging: `an_agents_build_is_refused_while_the_person_debugs_and_disturbs_nothing`, and the reverse since the review: `a_program_is_not_debugged_while_an_agents_build_replaces_it` |
| 28 Everything that ends it | Passes: interrupt, take over, end, permission withdrawn, folder closed, AI off, time limit |
| 29 One call | Passes: one operation, bounded output. Planted secrets, a private key of several lines among them: `secrets_a_build_prints_are_not_in_its_result`. It found a defect ([finding 1](./phase-4-validation.md#p4-041-findings)) |
| 30 Not after its run, not elsewhere | Passes; macOS and product builds are refused (`agent_access`, `agent_product.py`) |

The gaps this table named at first were closed in [P4-041](./phase-4-validation.md#p4-041), with seven more tests.

**Defects found by these tests, all fixed before the first push:** a program counted as up to date after its manifest changed; a missing dependency was reported as an ordinary failure, because Cargo words it in several ways; Interrupt left a build running.

### Independent review {#ag-020-review}

2026-12-26, by a separate agent session that had not written the code, on commit `5a874494`. It read the code, ran the tests and wrote programs that break the rules. **Verdict: not ready to be turned on**, because files and programs that run in a build could change without asking. It also found that two of the problems reach agent test runs, which product builds have.

| # | Weight | Finding | Fix and test that fails without it |
|---|---|---|---|
| F1 | P1 | Files compiled into a build script were missed when the source was written unusually: a module with a comment behind it, two on a line, a path made with `concat!` | The source is read token by token. `every_file_compiled_into_a_build_script_is_compared` |
| F2 | P1 | Programs named in `rustflags` and `[env]` were neither shown nor compared | `a_program_named_in_flags_or_variables_is_compared` |
| F3 | P1 | Vendored packages were not compared, though they lie in the project | Their checksum list and every file not on it are; Cargo itself refuses a listed file that changed, which the test shows. `vendored_packages_are_shown_and_compared` |
| F4 | P1 | A program something else wrote became "up to date" after a build with nothing to do | `a_program_something_else_wrote_is_not_vouched_for_by_a_build_with_nothing_to_do` |
| F5 | P1 | **Also in product builds, for test runs:** a proposal that was applied but not saved, or undone since, counted as verified | The disk must hold it at the start and at the end. `a_run_verifies_only_proposals_whose_change_is_on_disk`, `a_build_names_no_proposal_that_was_undone` |
| F6 | P2 | A new settings file between check and start was not seen | `a_new_setting_right_before_the_start_ends_the_build` |
| F7 | P2 | Unsaved text of a local dependency outside the project's folder was not noticed | `unsaved_text_of_a_dependency_elsewhere_is_in_the_way_too` |
| F8 | P2 | **Also in product builds, for test runs:** .NET build files in folders called `build` and projects outside the folder were not compared | `msbuild_files.rs` follows imports and references. The same gap was closed for Gradle and Maven, for pytest settings above the folder, and for CTest folders called `build` or `bin`. `projects_and_imports_elsewhere_are_followed`, `build_files_in_folders_called_build_count_and_output_does_not`, `build_files_elsewhere_and_in_folders_called_build_count` |
| F9 | P3 | A person could start debugging a program that an agent's build was replacing | `a_program_is_not_debugged_while_an_agents_build_replaces_it` |
| F10 | P3 | The coverage tool was not among the compared programs | `the_coverage_tool_is_one_of_the_programs_of_a_test_run`; gcovr too |

The real tools then found a mistake in the fix of F8: every .NET project that uses xunit was refused, because a file of that package imports another through a name Sorite cannot work out. A package's own file is now compared and what it imports in turn is not (`a_package_s_own_file_is_compared_and_not_followed`; `tests_real` for .NET). Only NuGet's own files in `obj` say where packages lie, never a build file.

What it confirmed: offline is told apart from isolation, the supervisor, runner, evidence and waiting are reused, the limits hold over all sessions, and product builds have neither class nor tools. It ran on Linux only.

### Second look at the fixes {#ag-020-review-2}

2026-12-26, by the same reviewer, on `62cd8a9a`. **Verdict: not ready yet.** All the first programs were stopped. F3, F4, F6, F9 and F10 were closed; F1, F2, F7 and F8 in part; F5 was still open.

| # | Weight | Finding | Fix and test |
|---|---|---|---|
| R1 | P1 | **Also in product builds, for test runs:** a proposal that a later one took back or replaced still counted as verified. A unit test had fixed the wrong rule in place | An earlier proposal counts only while every line it wrote is there untouched. `a_change_that_a_later_one_takes_back_or_rewrites_is_not_in_place`, `a_fix_that_a_later_proposal_takes_back_is_not_verified` |
| R3 | P2 | A file compiled into a build script stayed hidden when `include` was renamed, or `mod` was handed to a macro | The first refuses the build, the second compares every file of the package. `a_macro_that_reads_files_is_not_used_under_another_name`, `a_module_named_by_a_macro_can_be_any_file` |
| R4 | P2 | Programs and libraries named by a folder (`-B`, `COMPILER_PATH`, `-L`) were neither shown nor compared | Refused in the project. `folders_of_programs_and_libraries_in_the_project_are_refused`; ordinary flags still work: `ordinary_flags_and_folders_are_not_refused` |
| R5 | P2 | A compiled build script exchanged in `target/` runs in the next build, and the program counts as up to date | **Not fixed: a stated limit** ([ADR 0118](../adr/0118-agent-builds-of-an-approved-program.md#limits)), for the owner's decision |
| R6 | P3 | Unsaved text was missed in a dependency reached through a link and in a file outside every package | Real paths are compared; a program built from a file with unsaved text is *not known*. `unsaved_text_behind_a_link_is_in_the_way`, `a_program_built_from_a_file_with_unsaved_text_is_not_vouched_for` |
| R7 | P3 | **Also in product builds:** more build files of .NET, Gradle and Maven were missed, and two sentences of the documentation were wrong | `files_msbuild_imports_by_itself_are_found`, `gradle_builds_and_scripts_inside_the_project_count_by_how_they_are_used`, `maven_paths_with_properties_and_settings_above_count`, `a_path_that_cannot_be_worked_out_refuses_the_run` |
| R8 | P3 | A script that a build script starts by a path it works out is not compared | **Not fixed: a stated limit** (ADR 0118) |

R2 is about personal files ([record](./agentic-workbench-validation.md#aw-015-review-2)). The reviewer's programs were run against the fixes: each is refused, asks again or no longer names the proposal, except those of R5 and R8.

### Third look {#ag-020-review-3}

By the same reviewer, on `faf216da`, on Linux. No serious finding is open. R1, R2, R3, R6 and R7 are closed, R5 and R8 confirmed as [limits](../adr/0118-agent-builds-of-an-approved-program.md#limits). Three smaller ones:

| # | Weight | Finding | Fix and test |
|---|---|---|---|
| S1 | P2 | A folder in Cargo's `[env]` was not compared when the variable has a tool's name in it: `CMAKE_PREFIX_PATH`, `PROTOC_INCLUDE`. A changed script there ran without a new approval | Folders are looked at first, whatever the variable is called, and lists of them too. A tool in the project that is not there yet refuses the build. `ordinary_flags_and_folders_are_not_refused`, `a_tool_that_is_not_there_yet_is_refused` |
| S2 | P3 | `use m as vec; vec!(include)` hid that a file is included | A macro renamed to a name of the standard library makes the files unknown. `included_files_are_worked_out_or_said_to_be_unknown` |
| S3 | P3 | A library in the project that a build script links can change while the program counts as up to date | Named in the limits |

On `5551f6f2` and `16fb0be0`, the two changes that Windows asked for in how an agent's .NET test runs are compared, the same reviewer found no problem, and three older points:

| # | Weight | Finding | Fix and test |
|---|---|---|---|
| S4 | P3 | In a checkout below a folder called `bin` or `obj`, a build file from outside the project was left out without a word. So was one in a `bin` that somebody wrote by hand | Such a folder counts as output only beside a project. `a_folder_called_bin_is_output_only_beside_a_project` |
| S5 | P3 | Any file in `obj` could say where NuGet's packages are, and files there are compared but not followed | Only `*.nuget.g.props` and `*.nuget.g.targets` can, and what they refer to is not taken from build files. `only_nugets_own_files_say_where_packages_are` |
| S6 | P3 | `NormalizePath` lost the form of a long Windows path | It is kept. `a_path_that_is_worked_out_by_a_function_is_found`, which shows it on Windows only |

### Sorite used on itself {#ag-020-cli}

Persistent CLI, session 23, on the uncommitted code. Question: can an agent's test run start by a way that misses the new check? `references` of `resolve_tests` and of the function that prepares a run gave the answer: one caller each in the product, both behind the check. Following the coverage step from there found a defect: the C++ report starts another program than the tests, which would have looked like a changed build and been refused. Fixed.

8 calls, 2 refused, 149.6 s waiting, 3 KiB of answers. **What failed:** `open_for_analysis` with `wait` answered twice at 45 s that the project was still loading, so it took three calls (130 s) until the answers were complete. One question about a file that was not open was refused, as it should. The MCP adapter was not used in this session.
