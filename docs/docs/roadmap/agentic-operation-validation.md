---
title: Agentic operation validation
sidebar_label: Agentic operation validation
---

# Agentic operation validation

:::info[In progress]

Evidence for the [agentic operation queue](./agentic-operation.md) (`/next-impl/agentic/`, AG-001 to AG-019), which runs in Phase 4 after P4-001 ([Phase 4 validation](./phase-4-validation.md)). A package is marked done only with the evidence in its section below. Performance figures are advisory and never a CI, merge or release gate (AGENTS.md). **The AI debugger-control exclusion stays in force until the AG-006 access-policy decision**, and agentic debugging reaches normal sessions only after AG-011 validation and the owner's acceptance at AG-012.

:::

## Status

| Package | Title | Status |
|---|---|---|
| AG-001 | Reconcile the baseline | Done ([below](#ag-001)) |
| AG-002 | Ownership tags and session-addressed debugger operations | Done ([below](#ag-002)) |
| AG-003 | Agent session subsystem and charter contract | Next |
| AG-004 | Access integration: charter rule and agent operation descriptors | Not started |
| AG-005 | Interruption, takeover, revocation and cleanup engine | Not started |
| AG-006 | Checkpoint A: owner review and access policy (STOP) | Not started |
| AG-007 to AG-019 | Stage B, Stage C and the final checkpoint | Not started; placement in [the plan](./agentic-operation.md#placement-in-the-programme) |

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
