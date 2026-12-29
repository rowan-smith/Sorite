---
title: "Docker services: validation"
sidebar_label: "Docker services: evidence"
---

# Docker services: validation ledger

Evidence for the queue `next-impl/docker-services/` (DS-001 to DS-023). Plan and requirement ids: [Docker services extension](./docker-services.md). Contracts: [Services](../architecture/platform/services.md), ADRs 0067, 0068 and 0069.

## Environments {#environments}

| Name | What it is | Used for |
|---|---|---|
| Linux VM | Virtual machine, 4 CPUs, 15 GiB, Linux 6.18, Xvfb with software rendering, Rust 1.97.0 | Local tests, measurements |
| CI Linux, Windows, macOS | GitHub-hosted runners | Extended runs |

No physical machine has been used. A Docker command-line client (29.9.3) is installed on the Linux VM; whether an engine can run there is checked when DS-007 needs one.

## DS-001: the plan against the repository {#ds-001}

Checked on 2026-12-25 at `48fa6332`. The plan was written against `294210a` on 2026-12-11. No product code changed in this package.

**Placement.** The owner has not approved database tooling: P4-028 and P4-029 stay gated. Stage A therefore runs after P4-035 and before P4-036, as decided in D2. P4-028 will build on it if it is approved later.

**Prerequisites.** P4-035 is done: extensions contribute views, tabs and status items, and are installed and removed as packages. NF-022 is done: trees, lists, tables and plain text of extensions are drawn natively.

### Gap table, checked again

| Area | Now | Still missing |
|---|---|---|
| Executable extension logic | Unchanged: no runtime (P4-036 not started) | The interim rule of ADR 0069 applies |
| Presentation contracts | Trees, lists, tables and text are drawn natively (`crates/ide-workbench/src/model/declarative.rs`). Activities, badges and tab types were added | Forms and Markdown are not drawn. A page still holds the whole tree: no loading of one node, no status of a node, no filter, toolbar, selection, details, streams or metrics. `REFRESH_KINDS` is still a closed list (13 kinds) |
| Manifest views | **Closed** by P4-035: `[[contributes.views]]`, `tabs`, `status_items` | `[[contributes.services]]` (DS-002; P4-035 left it to this queue) |
| Native Services window | Shell, tool windows and notification centre exist; contributed views are drawn | The window itself |
| Connections | Unchanged: `ExecutionTarget::{Local, Named}`, only `Local` in products | Identity, stored configuration, states and grants of a connection |
| Permissions | `Privilege` is still `Process, Network, UnreviewedWrite, DebuggerControl, Secret`. New since the plan: per-session charters for agents (ADR 0076), which are the only grants narrower than a folder | Classes for services, and grants per connection |
| Credentials | **Closed** by Phase 3 036: `crates/ide-credentials`, `ide-core/src/credentials.rs` (ADR 0091) | Nothing for Stage A. DS-012 reuses it |
| Process launching | As before. In addition every process has a named owner (`OwnedProcess`, ADR 0087), and the extension that caused it | A Docker probe (DS-007) |
| Logs and streams | Unchanged limits: 2,000 lines and 512 KiB a channel, 64 channels | Streams a provider owns, which pause and end with their view |
| Metrics | `ide-core/src/resource_monitor.rs` has one sampler for Sorite's process tree, which stops when nobody looks | A series that a provider supplies |
| Terminals | Unchanged: the person's shell in a trusted folder | A terminal whose program comes from a provider |
| Run configurations | `RunKind::Provider` exists for **language** providers. New: templates in a manifest (`[[contributes.run_templates]]`) and framework runs, both of which end in a known kind | A kind from a provider of services; waiting for an outside resource |
| Debugging, port forwarding | Unchanged | DS-018 |
| Compose, Dockerfile | Unchanged: the Compose schema is bundled; no Dockerfile grammar | DS-011, DS-014 |
| Remote, web, cloud | Unchanged; P4-039 is not started | DS-019, DS-020 |

### New since the plan

| Subject | Consequence |
|---|---|
| The disable contract of ADR 0072 is built (EM-008): a plan names what stops, new work is refused, late results are dropped | The Services subsystem has to take part: its operations, streams and caches belong to the provider's extension. DS-002 onwards |
| Scoped enablement (EM-012) and extension diagnostics (EM-014) | A provider can be off in one workspace; its failures belong in the same diagnostics |
| Agents exist (AG and AW queues) | Every service operation must stay refused for agents until AG-016. DS-004 tests it |
| Two test registers list every command, tool and context source with its class (`tests/fixtures/access-classes.txt`) and every module that writes files (`writers.txt`) | New service operations appear there and are reviewed |
| Watching folders follows what is shown | A Services view asks and listens only while it is shown |
| Phase 4E plans Kubernetes on the same foundations (P4E-018) | A second real consumer. The contracts stay free of Docker terms, as ADR 0067 requires |

### Amendments applied when the plan was approved

The ADR index, the master order and the amendments in P4-028, P4-036, P4-038, P4-039, P4-041 and P4-043 are present and match the owner's decision. P4-035 has been completed and its file removed; its ledger records that `[[contributes.services]]` waits for this queue. DS-007 names that contribution as its own if Stage A ran before P4-035. It did not, so DS-002 delivers it, as its package says. No drift needed a correction.

### Baseline {#ds-001-baseline}

Optimised build of `48fa6332` on the Linux VM, an empty profile, a two-file Cargo project with one file open, the window 1280 by 800. The memory is the proportional share (PSS) of the whole process tree.

| Measurement | Runs | Result |
|---|---|---|
| Usable after start | 5, after one to warm up | Median 111.3 ms (107.7 to 114.4) |
| Memory when usable | the same 5 | Median 168.2 MiB (162.8 to 168.9) |
| Memory after 10 s idle | 3 | 167.5, 167.6 and 168.0 MiB |
| Processes after 10 s idle | 3 | 1, Sorite itself |

Commands: `sorite --perf-startup src/main.rs` and `sorite --perf-idle-memory 10 src/main.rs`, with `SORITE_CONFIG_DIR` pointing at an empty folder. DS-021 repeats them on the same kind of machine, with a build of this commit beside its own, because figures from different days differ by about 20 MiB.

### Limits

The gap table comes from reading the code and its tests, not from running a Docker workflow. The baseline is from a virtual machine and says nothing about Windows or macOS.

## DS-002: resources, actions, details and the window {#ds-002}

Done on 2026-12-25 on Linux. The shapes and behaviour are in [Services and service connections](../architecture/platform/services.md#as-built); this section has the evidence.

![The Services window in the light theme: a connection named Build farm with four workers, one chosen, and its details beside the tree.](/img/docs/architecture/services/services-light.png)

### What changed

| Where | What |
|---|---|
| `crates/ide-contracts` | `wire/service.rs` (shapes, bounds, cleaning), `services.rs` (the provider trait), `Invalidation::Services` (1.23) |
| `crates/ide-core` | `services/` (subsystem, workers, a test service), `tests/services.rs`; notifications, disabling and waking of extensions know service operations |
| `crates/ide-extensions` | `[[contributes.services]]` in manifest format 6 |
| `crates/ide-workbench` | `model/services.rs`: rows, selection, filter, questions, text-only Markdown |
| `apps/desktop` | `services_ui.rs`, five tests with a scene in each theme. The shared grid now lines its cells up with the headings |

### Decisions

- **`[[contributes.services]]` is delivered here**, not in DS-007, because P4-035 came first.
- **Only reading is possible.** A connection may inspect; Operate, Destroy and Execute are refused until DS-004 brings grants. Tests lift this with a hook that product builds do not have.
- **Connections live in memory** until DS-004 stores them, and nothing in the window adds one yet.
- **Threads start on demand**, at most 32, and end after 10 s without work.
- **AI is not offered any of it.** No tool, context source or command was added.

### Requirements

| Id | State | Evidence |
|---|---|---|
| R2 | Part | Kinds are manifest data; a declared service without code says so (`an_empty_window_says_which_services_cannot_be_reached`). The Docker package is DS-007 |
| R3 | Part | Tree, status, badges, toolbar, menu, filter, selection and details (`services_tests.rs`). Streams and measurements: [DS-003](#ds-003) |
| R10 | Part | Confirmation in Sorite's words with Cancel focused; a stale question does nothing; sensitive values masked in the core; replies bounded and cleaned |
| R11 | Part | A page for each opened group, reads only while shown, every bound tested |
| R4, R5 | Open | DS-004 and later |

No product name appears in the contracts, core, workbench or desktop sources: `no_shared_layer_names_a_product` checks it.

### Measurements {#ds-002-measurements}

Optimised build, headless window (kittest) on the Linux VM with 4 cores. A group of 100,000 resources was opened and read to the limit of 20,000 for one connection. Advisory; no gate.

| Measurement | Result |
|---|---|
| Reading 20,000 resources in 40 pages | 0.28 s |
| Frame, nothing changing (495 frames) | median 0.59 ms, 95% within 0.80 ms, longest 4.8 ms |
| Frame, 1,000 resources changing a second (488 frames) | median 0.60 ms, 95% within 14.9 ms, longest 29.5 ms |

Changes are taken in four times a second. Such a frame builds all 20,000 rows again, and at this rate the change set overflows, so the open group is read again as well. That can miss one 60 Hz frame, in a case far beyond an ordinary service. Which of the two parts costs more was not measured. DS-021 repeats this with real services. Command: `cargo test --release -p sorite-desktop --features dev-agent-bridge --bin sorite -- frame_time --ignored --nocapture`.

### Sorite used for this work

Session 11 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent, on a copy of the unfinished change. CLI figures: 11 calls, 1 refused (a file that was not opened first), 174.6 s waiting, of which 172.7 s for rust-analyzer to load beside an optimised build. Later answers took 0.04 to 0.5 s.

The question was which new functions and fields the window did not use yet. References showed that `service_kinds` had only a test as its caller, so the window never said why a declared service could not be reached. That led to reading the other declared data, and to actions placed beside a row, which nothing drew. Both are fixed and tested. A text search would have found the same; no gain is claimed.

### CI {#ds-002-ci}

Extended run [51773359012](https://github.com/rowan-smith/Sorite/actions/runs/51773359012) on `83d2a4ae`, final state: Rust passed on Linux and Windows and failed on macOS in one test. Every other job that ran passed, macOS builds included.

- **macOS, `other_versions_are_refused_and_the_server_goes_on`: harness race.** The test counted the messages the test server had written down before that server had read the last one. The product had sent it. The test now sends one more request and waits until the server has written that down; messages are recorded in order, so all earlier ones are there too. No time limit changed.

### Checks

Linux: 797 core tests in the library and 61 test files, the contracts, extensions, workbench, schemas, AI and editor view crates, desktop 308 with the bridge and 304 without, CI's own commands, Clippy for Linux and Windows, docs build. The whole core suite was left to the extended run.

### Limits

- No real service has used the contract.
- Windows and macOS: compiled by Clippy for Windows here; tests run in CI.
- Not verified: a real screen reader, and hardware rendering (ADR 0098).

## DS-003: streams and measurements {#ds-003}

Done on 2026-12-25 on Linux. Behaviour and bounds are in [Streams and metrics](../architecture/platform/services.md#streams).

![Two charts of a worker in the light theme, processor and memory, each with a sentence that gives the value now and the range.](/img/docs/architecture/services/measurements-light.png)

### What changed

| Where | What |
|---|---|
| `crates/ide-contracts` | Contract 1.1: declared streams and metrics, `stream` and `sample` on the provider trait, `LineSink` and `SampleSink` with their bounds; `Invalidation::ServiceSamples` (1.24) |
| `crates/ide-core` | `services/streams.rs`; output channels of kind `Service`, with the service's own times; `tests/service_streams.rs` (11 tests) |
| `crates/ide-extensions` | `streams` and `metrics` in `[[contributes.services]]` |
| `crates/ide-workbench` | `model/service_log.rs`: reading, pausing, searching and copying a log, units, chart sentences; tabs in `model/services.rs` |
| `apps/desktop` | `service_streams_ui.rs`, a shared `components::chart`, two window tests |

### Decisions

- **32 streams overall, not the 64 of the plan.** The core has 64 output channels for everything; services may use half.
- **The provider is not held up.** The sink drops the oldest lines instead. A call that blocks its caller could not be cancelled in time.
- **Lines that were dropped keep their numbers.** That is how a reader learns of the gap, so no extra line is written into the log.
- **Showing a stopped log again reads it from the start**, instead of joining two texts with an unknown gap between them.
- **A measurement does not rebuild the tree.** It has an invalidation of its own.
- **AI gets nothing.** No tool or context source reads streams or samples.

### Requirements

| Requirement | Evidence |
|---|---|
| Hidden views run no sampler | `measuring_runs_only_while_a_chart_is_shown` counts zero calls, and none after hiding; `charts_say_what_they_show_and_measure_only_while_shown` in the window |
| A flood stays within 512 KiB | `a_flood_keeps_the_newest_lines_within_the_limits_and_says_what_went` (200,000 lines), `dropped_lines_are_counted_where_they_are_missing` |
| Slow reader | The same flood test writes everything before the first read |
| Viewer closes mid-stream | `a_stream_nobody_looks_at_stops_after_a_moment_and_starts_over`, `a_log_follows_pauses_searches_and_stops_with_the_window` |
| Cancellation | `a_stream_that_does_not_stop_is_not_mistaken_for_the_next_one` |
| Revocation | `removing_the_connection_ends_its_streams_and_forgets_their_text`. Withdrawing a permission uses the same path ([DS-004](#ds-004)) |
| Redaction before storage | `a_stream_is_an_output_channel_with_the_times_the_service_gave`, unit test of the cleaner |

R3 and R11 of the plan are met for the generic window; the Docker parts stay open.

### Measurements {#ds-003-measurements}

**Unoptimised** test build, headless window (kittest) on the Linux VM with 4 cores, 8 seconds each. Advisory; no gate. An optimised build was not measured, because these figures already leave room in a frame.

| Measurement | Result |
|---|---|
| Frame with a quiet log (498 frames) | median 2.4 ms, 95% within 2.7 ms, longest 3.2 ms |
| Frame while 50,000 lines a second are written (400,450 lines, 498 frames) | median 2.5 ms, 95% within 7.4 ms, longest 10.9 ms |
| Kept at the end | 2,000 lines, 142,000 bytes |

Command: `cargo test -p sorite-desktop --features dev-agent-bridge --bin sorite -- frame_time_with_a_flooded --ignored --nocapture`.

### Found while testing

- With egui 0.38, a scroll position beyond the end that the area knew from the frame before springs back. A log that followed its newest line therefore lost it whenever a line came. The log now moves to the known end and reaches the new line one frame later. The window test covers it.

### Sorite used for this work

Session 12 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent, on the unfinished change: 12 calls, 1 refused because it ran past 10 s while rust-analyzer was still loading. Loading took 86 s over two waits; references then took 0.25 to 6.5 s.

The question was again which new functions nothing uses. `service_streams` had only a test as its caller. So a pinned log could go on with nothing on screen that said so, and the person had to find its resource again to stop it. The window now lists pinned logs above the tree with **Stop Reading**, and a test covers it. A text search would have found this too; no gain is claimed.

### Checks {#ds-003-checks}

Linux: 814 core tests in the library and 63 test files, 786 tests of the contracts, extensions, workbench, schemas, AI and editor view crates, desktop 310 with the bridge and 306 without, CI's own commands, Clippy for Linux and Windows, docs build. The whole core suite is left to the extended run.

### Limits

- No real service has written a stream or a sample.
- Lines are not wrapped, and are shown in the interface font. A long one is reached by scrolling sideways.
- Text cannot be selected inside a line; **Copy Line** and **Copy All** are there instead.
- Not verified: a real screen reader, hardware rendering, and Windows and macOS until the next CI run.

### CI {#ds-003-ci}

Extended run [51777872890](https://github.com/rowan-smith/Sorite/actions/runs/51777872890) on `39527165`, final state: every job that ran passed, the Rust tests on Linux, Windows and macOS included. Not verified, because the jobs were cancelled before they got a machine: the preview host on macOS, and the WebView and native development builds for both macOS architectures.

## DS-004: connections and what they may be used for {#ds-004}

Done on 2026-12-25 on Linux. Behaviour is in [Connections](../architecture/platform/services.md#connections) and [What a person allows](../architecture/platform/services.md#access).

![The question before a service is used, in the light theme: where it leads, which computer reaches it, and four classes to choose from. Cancel has the focus.](/img/docs/architecture/services/allow-light.png)

### What changed

| Where | What |
|---|---|
| `crates/ide-contracts` | Contract 1.2: typed fields and `remote` for each way to reach a service, `endpoint`, `needs`, secrets that end with the call; `Privilege::Service` |
| `crates/ide-core` | `services/connections.rs` (file, permission, endpoint, suggestions), `access::service_use`, `file_lock.rs` (moved out of the recent projects list, which shares it), a view of `services/` secrets; `tests/service_connections.rs` (19 tests) |
| `crates/ide-extensions` | `fields`, `remote`, `may_need` and `access_note` in `[[contributes.services]]` |
| `crates/ide-workbench` | `model/service_connections.rs`: the form, the words of the question, a connection's page |
| `apps/desktop` | `service_connections_ui.rs`, two window tests, five new pictures |

### Decisions

- **Only looking is ticked** when a person is asked, whatever the service declares. It is part of every permission.
- **Finding out where a connection leads needs no permission**, because the question has to name it. The contract tells providers not to contact the service for it.
- **A provider that cannot say where a connection leads gets Look at most.** There would be nothing to compare later.
- **The endpoint is not compared for each read**, only when the connection is made and before operations. ADR 0068 asks for it before privileged operations.
- **The host-power statement comes from the extension** (`access_note`) and is quoted as such, since the shared layers name no product. The Docker package has to supply it (DS-007).
- **Secrets are not in the shared file.** The file has their names, the credential store the values.
- **AI**: the rule admits Inspect at most, and nothing offers it.

### Requirements

| Requirement | Evidence |
|---|---|
| Nothing runs without a permission | `no_action_runs_without_every_class_it_needs` takes every declared action against all 16 combinations of classes, extra needs included; `nothing_is_reached_before_the_person_allows_it` |
| Changed endpoint | `a_connection_that_leads_elsewhere_is_asked_about_again`, `a_question_is_about_the_place_it_named`, `changing_how_it_is_reached_asks_again_unless_it_leads_to_the_same_place` |
| Withdrawn while in use | `taking_it_back_ends_everything_in_the_same_turn` (log, measurements, operation, question, cached data), `a_narrower_permission_stops_what_it_no_longer_covers`, `a_permission_that_ended_does_not_come_back_from_the_file` |
| Another installation or target | `another_installation_of_the_extension_does_not_inherit_the_permission`, `a_connection_follows_the_computer_it_is_reached_from` (`TestTarget`) |
| Effects beyond the declaration | `an_action_that_does_more_than_usual_is_asked_about_with_what_it_does` |
| Hostile values | `values_are_checked_and_other_computers_wait`, `a_provider_that_cannot_say_where_it_leads_is_only_read` |
| Secrets | `secrets_go_to_one_call_and_nowhere_else`: not in the file, the debug text or a kept handle |
| Storage | `connections_and_permissions_are_kept_for_the_person` (two windows), `a_file_that_cannot_be_read_is_never_overwritten` |
| Workspace suggestions | `a_workspace_can_only_suggest` |
| Retry | `a_failed_connection_is_tried_again_more_and_more_slowly` |
| Connection manager | `a_service_is_added_allowed_changed_and_removed_in_the_window`, `hiding_the_window_takes_the_question_back` |

R4 is met for local connections, and R10 for the generic part.

### Found while testing

- **A withdrawn permission could come back.** If it could not be saved, the next change of the file by another window restored it. The window now keeps it withdrawn and saves again. Removing a connection had the same gap: it now stays in the list, without its permission, until the file can be changed.
- `stopping_an_operation_says_what_that_achieved_and_promises_nothing_more` became unreliable with the new checks: **harness race**. It cancelled when the worker had started, and now that can be before the service has the operation; Sorite then says, correctly, that nothing was done. The test waits until the service has it.

### Sorite used for this work

Session 13 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent, on the finished change: 18 calls, 1 refused ("content modified", while rust-analyzer was still loading). Four waits of up to 45 s, 180 s in all, ran beside other checks. References then took 0.2 to 7.2 s.

The question was whether anything reaches a provider without passing the permission check. References of nine of the ten provider methods gave calls from three kinds of places only: the functions a worker runs for a checked call, the thread bodies behind the other check, and a hook of test builds. References of the stored permission gave every place that sets it. This confirmed the design and changed nothing. A text search covered the refused method (`needs`) and repeated the two answers that were marked incomplete; it found the same calls.

### Checks {#ds-004-checks}

Linux: 834 core tests in the library and 64 test files, 788 tests of the contracts, extensions, workbench, schemas, AI and editor view crates, desktop 312 with the bridge and 308 without, CI's own commands, Clippy for Linux and Windows, docs build. One rule test failed first, because the new file that writes to disk was not in the reviewed list; it was reviewed, added, and that test run again. The whole core suite is left to the extended run.

### Limits

- No real service has used this. The strength of the endpoint check depends on the provider's answer.
- A window that only reads does not notice at once that another window took the permission back; it does before its next operation, and when Services is shown again.
- An operation that reached the service may finish there after the permission ended.
- The list of files that write to disk (`writers.txt`) does not scan modules in folders, `services/connections.rs` among them. It is noted there by hand.
- Not verified: a real screen reader, the operating systems' credential stores with a service, and Windows and macOS until the next CI run.

### CI {#ds-004-ci}

Push run [51782558259](https://github.com/rowan-smith/Sorite/actions/runs/51782558259) on `95ac2627` failed in one window test on Linux, `duplicate_and_move_to_show_the_steps_before_running`. **Product defect**, older than this queue: after a file operation the core dropped every listing of the project tree before it read them again, so the tree was empty for a moment and open folders were read anew. The test met that moment when the file watcher had already shown the copy. Now what was read stays until the new listing is there. `the_tree_never_goes_empty_while_it_is_read_again` checks it at each step, and fails with the old code.

## DS-005: programs, terminals and run configurations {#ds-005}

Done on 2026-12-25 on Linux. Behaviour is in [programs](../architecture/platform/services.md#programs), [terminals](../architecture/platform/services.md#terminals), [run configurations](../architecture/run-configurations.md#services) and the [guide](../guides/tasks.md#services).

![The configuration editor in the light theme: a worker in a test service, its fields, and what Run starts with a sentence to agree to.](/img/docs/guides/tasks/service-configuration-light.png)

### What changed

| Where | What |
|---|---|
| `crates/ide-contracts` | Contract 1.3: a declared program with commands, `terminal` actions, run types with fields; `CallProgram`; the provider methods `terminal`, `plan_run`, `created_by`, `clean_up`; `tests/service_program.rs` (5 tests) |
| `crates/ide-core` | `services/exec.rs` (the one way to run a program), `services/runs.rs`, a service task and a service terminal in the existing runner and terminal list, `RunKind::Service`, the rule `healthy`; `tests/service_runs.rs` (13 tests) |
| `crates/ide-process`, `crates/ide-terminal` | A clean environment for a terminal |
| `crates/ide-extensions` | `program` and `run_types` in `[[contributes.services]]` |
| `crates/ide-workbench` | `model/service_runs.rs`: what the form offers |
| `apps/desktop` | The form, the agreement, showing the new terminal; two window tests, three new pictures |

### Decisions

- **The extension declares commands, not only a program.** A provider that could pass any arguments could turn a permitted read into a removal. Each command has its classes, and options that name another address are refused.
- **The task runner runs what a configuration starts.** The provider only plans. No second runner, and limits, masking and output are the same as for every program.
- **What a run created is found by a random mark, not by name.** A name can be used by something that was there before.
- **An action in a configuration cannot be one that asks.** Nobody is there to answer in the middle of a compound, and an agreement in advance would be a standing permission to remove things.
- **"More than usual" is agreed to in the preview**, in the provider's exact words, and forgotten when Sorite ends.
- **Agents are refused** for the type and for steps before of this type.
- **A terminal in a service belongs to no folder.** Closing the folder leaves it; ending the permission closes it.
- **Files named in such a terminal are not opened**, because a file here with the same path is another one.

### Requirements

| Requirement | Evidence |
|---|---|
| Provider names a declared operation; address, program and environment are the host's | `a_provider_runs_only_what_it_declares_and_only_where_the_person_allowed`, `the_allowed_place_comes_first_whatever_it_looks_like`, `an_argument_cannot_name_another_place`, `variables_that_redirect_a_program_are_refused_in_any_case` |
| Effect check | `a_command_needs_every_class_it_declares` |
| Ends with its call | `a_program_ends_with_its_call_and_its_output_is_bounded` |
| Terminal: arguments, title, revocation | `a_terminal_runs_the_declared_command_and_says_where_it_is`, `a_terminal_ends_when_its_permission_does` (the process is gone, not only the tab), `a_terminal_cannot_be_another_command_than_an_interactive_one` |
| Run types checked at edit and run time | `a_configuration_is_checked_against_what_its_service_declares`, `fields_are_checked_by_what_they_hold`, `nothing_starts_without_permission_or_trust` |
| Preview with secrets masked, agreement | `the_preview_shows_the_command_and_what_the_person_must_agree_to` |
| A failed step before cancels dependants | `a_step_in_a_service_that_fails_stops_what_depends_on_it` |
| Acceptance: a compound starts, reports readiness and stops only what it owns | `a_compound_waits_until_its_service_is_well_and_stops_only_what_it_created` |
| Waiting until resources are well | `an_action_can_wait_until_what_it_was_for_is_well` |
| What may be left is said | `what_could_not_be_removed_is_said`, `a_run_ends_when_its_permission_does_and_says_what_may_be_left` |
| Agents | `an_agent_starts_nothing_in_a_service` |
| In the window | `a_terminal_in_a_service_opens_in_the_terminal_window_and_ends_with_its_permission`, `something_in_a_service_is_set_up_in_the_run_configuration_editor` |

R7 is met for the generic part, and R10 (security) for programs, terminals and runs. Nothing here names a product.

### Found while testing

- **The rule that keeps subsystems apart did not look at the two new files**, because its list of files is kept by hand. They are listed now, and three uses of another subsystem's types moved into the code that may use them. One identifier is allowed, with a reason.
- Two of the new tests looked for the clean-up in the moment between the end of the program and the start of the clean-up: **harness race** in the new tests, not in the product. They wait for the clean-up itself.

### Sorite used for this work {#ds-005-sorite}

Session 14 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent: 15 calls, 3 refused (two files had not been opened, one ran past its 10 s limit). rust-analyzer was ready after three waits, 125 s in all, beside other work. Four references answered in 0.1 to 3.8 s.

The question was whether any path starts a service's program without the check of the declared command. References of the function that builds the command line gave its four callers. References of the program's path gave the only three places that hand it to a process: the provider's interface, the task and the terminal. References of the task type and of the terminal function gave one place that makes each, both after the check. This confirmed the design and changed nothing. The refused call, about who runs programs through the contract, was not repeated.

### Checks {#ds-005-checks}

Linux, with the project tree fix included: 1,014 core tests in the library and 94 test files, 794 tests of the contracts, extensions, workbench, schemas, AI and editor view crates, desktop 314 with the bridge and 310 without, CI's own commands, Clippy for Linux and Windows, docs build. Two of the 794 failed first: they list every type of the form and every action of the test service, and both lists are longer now. One of them showed the sentence "takes 1 to 1 at once", which reads "is for one at a time" now. After that change only the affected tests and Clippy for the two crates ran again. The whole core suite is left to the extended run.

### Limits

- The test service's program is a stand-in. No real service has run anything.
- The address is passed as text. What proves the identity of a remote service, such as a certificate, comes with remote connections (P4-039).
- If Sorite itself ends while something runs in a service, what it created is not removed afterwards. It carries a mark that starts with `sorite-`.
- When the person takes the permission back, Sorite may no longer remove what a run created either. A notification says so.
- An option that a program accepts in shortened form has to be listed in that form too.
- Not verified: a real screen reader. Windows and macOS: see [CI](#ds-005-ci).

### CI {#ds-005-ci}

Extended run [51788909698](https://github.com/rowan-smith/Sorite/actions/runs/51788909698) on `dec17106`. The Rust jobs passed on Linux and macOS. The jobs that had not ended when this was written are listed in the result of [DS-006](#ds-006-ci).

Windows passed as well. Not verified on macOS: the native build for Intel Macs and the preview host, whose jobs were cancelled without a runner.

One job failed, `Real toolchains (dependencies-packages)`: the four tests that make Maven or Gradle download from Maven Central, two of `dependencies_real` and two of `packages_real`. npm, .NET, Python and C++ passed in the same job. The job passed two hours earlier on `39527165`, and nothing that starts these tools changed since. On the Linux VM, Maven with an empty repository of its own downloads and resolves the same project. The other jobs that use Maven keep its downloads between runs, and passed. **Unresolved, probably Maven Central refusing the runners**: the log does not hold the reason. Sorite said "no message", because Maven writes its errors to standard output and only the error output was read. That is a defect of its own and is corrected, so that the next failure names its cause.

## DS-006: checkpoint A, the Services foundations {#ds-006}

Done on 2026-12-25. This is the review of DS-002 to DS-005 before any Docker code is written. It adds no feature.

### Result

Stage A does what the plan asked of it, with a test service. The review found one gap in security, which is closed, and two shapes the contract lacks for later consumers, which are written into the packages that need them. Nothing in the shared crates names a product.

### Contract review

| Question | Answer |
|---|---|
| Does a shared crate name a product? | No. The test `no_shared_layer_names_a_product` reads the contracts, core, workbench and desktop sources, comments included |
| Would a database fit? | Mostly. Connections, permission classes, secrets, trees, details, logs and runs carry over. A driver compiled into Sorite fits, because the declared program is optional |
| What does it lack? | **An action takes no input**: a statement, a new name. **A stream carries lines only**, not a table of results. Both are added with their first consumer: DS-012 or DS-013 for the first, P4-028 for the second |
| Could another runtime serve the provider? | Yes. Every call carries data, a deadline, a cancellation and typed errors; the program and the secrets are asked for through the call, never handed over |
| Is it ready for P4-036 to measure? | Yes: the contract at 1.3 and the test service, with streams, cancellation, bounded output and a broken-provider mode. A reduced Docker provider can only follow after DS-007 |

### Security review {#ds-006-security}

Against ADR 0068 and the owner's amendments of 2026-12-11:

| Amendment | State |
|---|---|
| Classes follow effects | Held. An action declares its classes and what it may need as well; the provider's answer for the actual request counts only within that; each command of the program has its own classes. Destroy and Execute always ask |
| The effective address is checked | Held for what a test service can show: a changed address withdraws the permission, and the address asked about is compared again before the start. How a real engine's address is resolved is DS-007 |
| No redirection | **One gap, closed.** See below. The environment is clean, `PATH` holds only the program's own folder, and arguments naming another address are refused |
| Confirmations are bound | Held. The resources, their state, the address and the words are compared again after the answer; a difference asks again |
| Third parties never get the engine | Held. A manifest is data; only a provider compiled into Sorite answers for a service |
| AI has no execution access | Held. No tool offers a service, and an agent cannot start a configuration that uses one |
| Permissions add to the others | Held. A run that uses a folder needs that folder's trust as well |
| Taking back is immediate | Held. Calls, streams, terminals and runs end, and what was read is forgotten |
| Remote kinds stay closed | Held. They are declared and refused |

**The gap.** The program of a service was looked up like any other tool. A trusted folder can name its own tools in `.sorite/toolchains.toml`, and its folders can be on the launch `PATH`. Trusting a folder says that its code may run. It does not say that the folder may act with the permission of a connection, but a service would have run the program that folder named, with the allowed address. Now a program inside an open folder is passed over, by its own name or through a link, and so is one that a folder's file names. The person's own override counts as before. Test: `a_folder_never_supplies_the_program_of_a_service`.

It was not reachable in a build: no bundled extension declares a service yet.

**Left for DS-007**, and written there: the Docker CLI also reads configuration, plugins and the current context from the person's home, which a clean environment does not cover.

### Cancellation and limits

- **Cancelling** ends the local program, asked first and stopped after 5 s. Whether the service itself stopped is only said when it says so; otherwise the operation is listed as uncertain and read again. Nothing promises to undo.
- **Limits over all connections**, as approved and as in the code: 8 connected, 32 calls, 128 waiting, 32 streams, 256 series, 100,000 cached resources, 32 runs. Beyond them the least recently shown work goes first, then new work is refused.
- **Finding:** a call may run 4 programs, so 32 calls allow 128 at once in the worst case. The test service never gets near it. DS-010 measures what a real one does and proposes one limit for all if needed.

### Measurements {#ds-006-measurements}

Linux VM, optimised builds of `48fa6332` (before the services work) and `dec17106`, run in turns on an otherwise idle machine. Same commands, project and window size as the [baseline](#ds-001-baseline). Memory is PSS of the whole process tree.

| Measurement | Runs of each | Before | Now |
|---|---|---|---|
| Usable after start | 5, after one to warm up | Median 97.1 ms (96.4 to 97.8) | Median 97.5 ms (96.0 to 97.9) |
| Memory when usable | the same 5 | Median 160.5 MiB (160.0 to 160.7) | Median 161.2 MiB (159.0 to 161.5) |
| Memory after 10 s idle | 3 | 160.8, 161.2, 161.2 MiB | 162.4, 162.9, 163.0 MiB |
| Processes after 10 s idle | 3 | 1 | 1 |
| Program code and data (`size`) | | 87.9 MiB | 89.7 MiB |

Starting takes the same time. Idle memory grew by about 1.7 MiB with no service in use, and the program by 1.8 MiB. The difference is not only services: the project tree fix and everything else between the two commits is in it. Both builds are about 7 MiB and 14 ms below the figures of this morning, which again shows why only builds measured together are compared. The build of `dec17106` is without the correction above, which adds nothing at start.

Frame times with 20,000 resources and with a flooded stream are in [DS-002](#ds-002-measurements) and [DS-003](#ds-003-measurements).

### Sorite used for this work {#ds-006-sorite}

Session 15 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent: 11 calls, 2 refused (wrong field names, my mistake). rust-analyzer was ready after four waits, 136 s in all, beside an optimised build; nothing else took longer than 0.9 s.

The question was whether the gap exists anywhere else. References of the function that looks up a tool gave its three other callers. Reading each showed that they run in a folder and check that folder's trust first, so what the folder names is theirs to use. The gap itself was found by reading the code before the session, not with Sorite.

### Checks {#ds-006-checks}

Linux, with the correction: 1,014 core tests in the library and 94 test files, 794 tests of the smaller crates, desktop 314 with the bridge and 310 without, Clippy for Linux and Windows. After the better Maven message, the five unit tests of its module and the Maven and Gradle tests against the real tools.

### CI {#ds-006-ci}

On `dec17106`, see [DS-005](#ds-005-ci). The run on the checkpoint commit `6772b550` is [51792948407](https://github.com/rowan-smith/Sorite/actions/runs/51792948407). The four Maven Central tests failed there again; the corrected message showed only that the build failed, and now skips that line. The Rust jobs passed on Linux and macOS and failed on Windows in three tests; the WebView and preview host jobs passed on all three systems; both native macOS builds were cancelled, so they are not verified by it. Causes and changes: [Windows findings](phase-4-validation.md#p4-037-windows) and [Maven Central](phase-4-validation.md#p4-037-ci). All of it is on hosted runners; no physical machine was used.

### Owner decision (2026-12-26) {#ds-006-owner}

**Stage A is accepted with the open findings below.** DS-007 and the packages after it may proceed, with the provider compiled in. To be addressed on the way:

| Point | Where |
|---|---|
| Docker's own configuration, contexts, plugins and other ways to redirect the program | DS-007 |
| Which engine an address really is, and a permission bound to it | DS-007 |
| Credentials and environment kept apart | DS-007 |
| One limit for programs over all connections, before real work is enabled | DS-007 |
| Cancelling, uncertain outcomes, and putting things right after a crash or a withdrawn permission | DS-008, DS-009 |
| Actions with input, streams with tables | With their first real use; no contract ahead of it |
| A real Docker engine, with the security limits checked independently | DS-007 on, reported at DS-010 |

### Open findings

- No real service has been used. Everything above is shown with a test service and a stand-in program.
- An action without input, and streams without tables (above).
- 128 programs in the worst case (above).
- What a run created stays behind if Sorite itself ends, or when the permission ends first. The second is said in a notification.
- Not verified: a screen reader, and any physical machine.

The language matrices do not change: no language was touched.

## DS-007: the Docker extension and local connections {#ds-007}

Done on 2026-12-26 on Linux, with Docker Engine 29.9.3 (API 1.56), Compose 5.7.1 and Buildx 0.39.0. What people see is in the [Docker guide](../guides/docker.md); the shared rules are in [Services](../architecture/platform/services.md).

![The Services window in the light theme, connected to a Docker engine, whose details are shown.](/img/docs/guides/services/engine-light.png)

### What changed

| Where | What |
|---|---|
| `extensions/services/docker` | The extension `sorite.docker` and its provider `ide-svc-docker`: addresses (`place.rs`), versions (`version.rs`), where the Docker programs live (`toolchain.toml`), and a stand-in for the Docker CLI |
| `crates/ide-services` | New: which service providers this build contains, by feature. The core reads it and names no product |
| `crates/ide-contracts` | Services contract 1.4: a settings folder for the program, and local commands |
| `crates/ide-core` | `services/exec.rs`: settings folders and one limit for programs over all connections. Probes of a service run only while its extension is on |
| `crates/ide-workbench` | A run type in a service is offered only when a service declares one |
| CI | `docker_real` in the extended tier, against the engine of the Linux runner |

### Decisions

- **Compiled in**, as the owner decided. Extensions says that the code is part of Sorite. It is not described as containment anywhere.
- **One way for socket and pipe.** The plan had two. The system decides which one it is, so there is one choice with an optional address.
- **Docker 25 (API 1.44) or later**, for the program and the engine. Docker's current engines accept nothing older by default.
- **An empty settings folder for every command.** With the person's own, `docker info`, `docker build` and unknown commands start the plugins in `~/.docker/cli-plugins`, even with `--host` and a clean environment. This was measured with a planted plugin.
- **A context is read once more, outside that folder**, because contexts are only in the person's settings. `docker --context default context inspect` starts no plugin from there and does not depend on the current context.
- **Compose and Buildx are found by the toolchain service**, not by the CLI. Nothing uses them yet.
- **No `onCommand` activation**: the extension has no command yet.

### Points from the owner's decision at DS-006

| Point | State | Evidence |
|---|---|---|
| Configuration, contexts, plugins, redirecting the program | Done | `the_persons_own_docker_settings_change_nothing`: a session with a hostile home folder (planted `buildx`, `compose` and unknown plugins, a current context that leads to a trap) and `DOCKER_HOST`, `DOCKER_CONTEXT` and `DOCKER_CONFIG` set to it. No plugin ran and the trap was not contacted. The test first shows that the CLI alone starts the plugins |
| Which engine an address is, and a permission bound to it | Done for addresses | The real path of the socket is what the person allows. `a_real_engine_answers_and_its_change_of_place_is_noticed`: a link that leads elsewhere later is asked about again, and the other program is never spoken to. A socket of another user, or in a folder where everybody may replace it, is refused. Not covered: see the limits |
| Credentials and environment apart | Done | `nothing_runs_before_a_person_allows_it_and_then_only_as_declared` lists the arguments and the environment of every start: no `DOCKER_*`, `BUILDX_*`, `BUILDKIT_*` or `COMPOSE_*`. `HOME` and the proxy variables are passed, as to every program Sorite starts |
| One limit over all connections | Done | 12 that read, 8 that change, 48 that follow (`programs_beyond_the_limit_wait_and_following_is_refused`). Before: 128 in the worst case |
| Cancelling, uncertain outcomes, putting things right | Ending is done; the rest needs operations | `taking_it_back_and_turning_docker_off_stop_what_runs`. DS-008 and DS-009 |
| A real engine, limits checked independently | Done for what exists | `crates/ide-services/tests/docker_real.rs` looks from outside: at a planted plugin's trace and at another engine's socket |

### Requirements

| Id | State | Evidence |
|---|---|---|
| R2 (package, provider, no Docker in shared layers) | Done | `source_layout.rs`; `no_shared_layer_names_a_product` |
| Connections: socket, pipe, Docker Desktop, context | Done; only the first and the last with a real engine | `place.rs` tests, `a_context_is_followed_only_to_this_computer_and_a_change_is_noticed` |
| Too old, not allowed, not running, not Docker | Done | `version.rs` tests, `an_engine_that_cannot_be_used_says_why` |
| Off means nothing runs | Done | `taking_it_back_and_turning_docker_off_stop_what_runs`; measurements below |

### Measurements

Optimised build of this change on the Linux VM, as [at the baseline](#ds-001-baseline), five starts each after one to warm up, and three idle runs each, taken in turns.

| | Docker on | Docker off |
|---|---|---|
| Usable after start, median | 99.9 ms (99.0 to 101.1) | 98.2 ms (97.8 to 99.5) |
| Memory after 10 s idle, median | 171.6 MiB (170.9 to 172.4) | 171.1 MiB (170.7 to 171.3) |
| Processes | 1 | 1 |

On and off differ by 1.7 ms and 0.5 MiB, the second within the spread of single runs. The baseline of `48fa6332` was 111.3 ms and 167.6 MiB. Everything built since then is in between, so those differences are not Docker's.

### Found by the checks before the push

- **The manifest schema did not know `services`.** The editor would have marked every service an extension declares as a mistake, Docker's own included. DS-002 added the table to the host and not to `sorite-extension.json`. The schema now covers all of it, and one file with every part is read by the host's test and by the schema's (`a_service_with_every_part_is_accepted`, `services_validate_from_format_6_on`).
- **The Services tab is now there for everybody**, in the bottom panel beside Problems, because Sorite brings a service for the first time. It starts nothing. Turning the Docker extension off removes it.

### CI {#ds-007-ci}

Extended run 51882690152 on `98fddec8`: Rust passed on Linux and macOS. On Windows one test of this package failed, `taking_it_back_and_turning_docker_off_stop_what_runs`, a race in the test ([cause](./phase-4-validation.md#p4-040-ci)); fixed, it passed on Windows in run 51891251635. Two macOS app builds had no runner and are **not verified**.

### Used with Sorite itself {#ds-007-dogfooding}

Session 21 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent, on the finished change: 5 calls, none refused, 114 s, of which 105 s for rust-analyzer to load. The question was whether a program for a service can be started without the settings folder. References to the function that builds a command line gave its four callers (calls of a provider, terminals, runs, and the preview of a run) in 0.5 s, and those to the folder one place that uses it, in 8.4 s. So there is one way, and it holds the check.

### Limits

- **A different engine at the same address** is not noticed. `docker version` does not say which engine it is, and `docker info` does but loads plugins.
- **Contexts only from `~/.docker`**, not from another `DOCKER_CONFIG`.
- **Windows:** who owns a named pipe is not checked. That needs a system call Sorite does not have.
- **Not tried:** Docker Desktop, and any engine on macOS or Windows. There the stand-in is used.
- **Nothing is followed**: the window is refreshed by hand. No longer so since [DS-008](#ds-008).
- `docker context create` with a socket in a folder everybody may write to is refused by Sorite although Docker accepts it.


## DS-008: what an engine has, and following it {#ds-008}

Done on 2026-12-26 on Linux, with the same engine and tools as [DS-007](#ds-007). What people see is in the [Docker guide](../guides/docker.md#see-what-is-there).

![The Services window in the light theme with a Compose project open. One of its services is unhealthy; its container is selected and its details are shown.](/img/docs/guides/services/tree-light.png)

### What changed {#ds-008-changes}

| Where | What |
|---|---|
| `extensions/services/docker` | `tree.rs`: projects, containers, images, volumes and networks as rows, their details, filters and pages. `events.rs`: one `docker events` for each connection on screen |
| `crates/ide-core/src/services` | A list narrowed by a facet is read again when something in it changes. A change that comes while a list is being read is not lost. The settings folders of programs are removed when a session ends |
| `apps/desktop` | A choice beside the filter names what it narrows: "Containers: Unhealthy", not only "Unhealthy" |
| `tools/docs/services-demo.sh` | The Compose project of the screenshots, made without a registry |

### Decisions {#ds-008-decisions}

- **Compose projects come from the labels** Compose puts on its containers, which is how `docker compose ls` finds them. No plugin runs. A project without a container is therefore not listed.
- **The format names every field.** `--format json` would also print each container's command line and all labels, and both can hold secrets. They are never read.
- **`label:` in the filter goes to the engine**; other text is compared by Sorite with names, images, ids, projects and services.
- **An image is a name with its id.** A name can move to another image, and what a person is asked about later (DS-009) has to be the one they saw.
- **No time that grows.** A row says "Running", not "Up 3 minutes", which would be wrong a minute later. The details give Docker's own words of the moment they were read.
- **One list is kept while its pages are read.** The first version listed everything again for each page. The list goes when anything changes, after 30 s, and with its last page.

### Requirements {#ds-008-requirements}

| Requirement | State | Evidence |
|---|---|---|
| R5.1 to R5.4 in the tree, R3: groups, kinds and states | Done | `tree.rs` tests; stand-in tests in `crates/ide-services/tests/docker.rs`; the real engine in `docker_real.rs` |
| One watch for each connection on screen, mapped to changed rows | Done | `what_happens_outside_sorite_appears_in_the_tree` (create, start, rename, end, remove, with a real engine) |
| Restart with growing pauses; a reconnection reads everything again | Done | `a_restarted_engine_is_followed_again` (real engine). Tries after 0.5, 1, 2, 4 and 7.5 s, then the connection says that the engine stopped answering |
| Filters by text, state, unused and label | Done | Stand-in and real engine; the filter also finds a container on a page nobody read |
| 5,000 containers | Done | Measurements below |
| No polling, nothing while hidden | Done | The watch belongs to the window and ends 30 s after it is hidden (core, since DS-002); `the_pages_of_a_long_list_are_read_once` counts the programs |
| Output has bounds | Done | Lines and answers by the core's limits for programs; at most 256 changed rows at a time, more means reading again |

### Measurements {#ds-008-measurements}

On the Linux VM (4 cores), Docker Engine 29.9.3. The 5,000 containers were created, not started; optimised build.

| | First version | Now |
|---|---|---|
| First 500 of 5,000 containers | 2.89 s | 2.41 s |
| All 5,000 (ten pages) | 36.98 s | 4.79 s |
| Longest time the session was busy at once | 1.35 ms | 0.68 ms |

The engine alone needs more than 2 s to list 5,000 containers here, which is most of the first page. One run each, so the first and third row are not a claimed improvement; the second is ten lists against one. A change made with `docker` in a terminal was on screen after 18 to 195 ms.

### Found on the way {#ds-008-found}

- **A change could be lost** (core). When something changed after the engine had read its answer and before Sorite had it, the old state stayed on screen. `a_change_during_a_read_is_seen` fails without the fix.
- **A settings folder stayed behind** when a session ended while a watch was running. It is removed at the end of the session.
- **The screenshots showed two mistakes in words.** A service with an unhealthy container said "Running", in red: the difference was only a colour. And a chosen filter did not say what it filters.

### Used with Sorite itself {#ds-008-dogfooding}

Session 27 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent, on the finished change: 8 calls, none refused, 224 s, of which 222 s in five calls for rust-analyzer to load, twice as long as before because a full check ran beside it. The question was whether a resource's details can be overtaken by a change as lists could. The references to three fields (0.4 to 0.7 s each) gave every place to read. They cannot: an open detail is marked and read once more. Reading those places showed that remembered changes were kept after a disconnect, which did no harm and is removed. No saving of time or tokens is claimed.

### Limits {#ds-008-limits}

- **It only looks.** Start, stop, logs and terminals are DS-009; images, volumes and networks can be removed from DS-012 on.
- An image's use is what the engine counts; an engine that does not count shows only images without a name as unused.
- Environment variables, ports in detail, mounts and labels are not in the details yet: they need `docker inspect` and its hiding of secrets (DS-009).
- Docker Desktop, and any engine on macOS or Windows: not tried. There the stand-in is used.


## DS-009: containers: actions, details, logs and terminals {#ds-009}

Done on 2026-12-26 on Linux, with the same engine and tools as [DS-007](#ds-007). What people see is in the [Docker guide](../guides/docker.md#work-with-containers).

![The Services window in the light theme with the logs of a container. A line of its error output is red.](/img/docs/guides/services/logs-light.png)

### What changed {#ds-009-changes}

| Where | What |
|---|---|
| `extensions/services/docker` | `actions.rs`: nine actions and the choice of a shell. `inspect.rs`: details, what may be secret, rights outside the container. `logs.rs`: following, times and order. The manifest declares the actions, the stream and eleven more commands |
| `crates/ide-terminal`, `crates/ide-core/src/terminals.rs` | A terminal inside a service is told its size again for a few seconds ([why](#ds-009-found)) |
| `crates/ide-services/tests` | Seven tests with the stand-in, four with the real engine |
| `tools/docs/services-demo.sh` | Its containers write lines and have a shell |

The Services contract stays at 1.4: nothing had to be added to it.

### Decisions {#ds-009-decisions}

- **A container's kind follows its state** (running, paused, stopped), so only what fits is offered. The id stays the same.
- **What an action achieved is read, not assumed.** After the command Sorite lists the containers. "Stopped by force", "ended at once with exit code 3" and "1 of 2" come from there. A cancelled command, or an engine that no longer answers, is "outcome unknown".
- **Unusual rights need Run code and a question that names them**: privileged mode, folders of the computer, devices, added capabilities, shared namespaces, switched-off protections, Docker's own socket. They are looked up twice, before the question and just before the start. If they changed in between, nothing starts. A restart is treated like a start.
- **Removing never forces a running container** unless the person chose **Stop and Remove**. Volumes are never removed with it.
- **Every environment value is hidden**, whatever its name. Commands, labels and messages are hidden when their words suggest a secret.
- **A shell is found by starting it** without input, where it ends at once. There is no list of images.
- **`exec --privileged` is refused** by the manifest, besides the options that lead elsewhere.

### Requirements {#ds-009-requirements}

| Requirement | State | Evidence |
|---|---|---|
| Start, stop, restart, pause, resume, kill, remove | Done | `a_container_offers_what_fits_its_state_and_each_action_does_one_thing`; with the engine `a_container_is_operated_and_the_engine_agrees` |
| Report what happened; interrupted is uncertain and read again | Done | `an_action_reports_what_the_engine_shows_afterwards`, `an_interrupted_action_is_uncertain_and_read_again` |
| Unusual rights need Execute and an elevated question | Done | `starting_with_unusual_rights_needs_execute_and_is_asked_about`, `what_a_container_reaches_outside_itself_is_said`; a mounted folder with the engine |
| Details with hidden values | Done | `details_hide_what_may_be_secret_until_it_is_asked_for`, `values_that_can_be_secrets_are_hidden_and_never_printed` |
| Planted secrets not in logs, notifications or diagnostics | Done | `a_planted_secret_stays_in_the_details` (engine): not in operations, connections, notifications, output channels or files Sorite keeps |
| Logs: follow, tail, times | Done | `logs_are_followed_with_their_times_and_their_end_is_told`; `a_flood_of_logs_is_followed_and_bounded` (engine) |
| Terminal: shell by probing, size, exit | Done | `a_terminal_uses_the_best_shell_the_container_has`; `a_terminal_in_a_container_has_a_size_and_ends_with_its_shell` (engine) |

### Measurements {#ds-009-measurements}

One run each on the Linux VM (4 cores), debug build, Docker Engine 29.9.3. Each time runs from the request until the row was read again.

| What | Time |
|---|---|
| Pause, resume | 61 ms, 60 ms |
| Start, stop, restart | 152 ms, 109 ms, 223 ms |
| Kill, remove | 96 ms, 72 ms |
| Terminal until it is open | 171 ms |
| 300,000 log lines until the last was there | 1.04 s, session busy for at most 2.8 ms at once, 2,000 lines kept |

### Found on the way {#ds-009-found}

- **A terminal could keep the wrong size.** Docker's program reads the size when it connects and listens for changes 20 to 40 ms later. The window gives a terminal its size in just that time, so programs in the container could go on with 24 by 80. This showed with the real engine only. Sorite now tells the size again after 0.25, 1, 3 and 8 s. Only terminals inside services do this. `a_size_missed_while_connecting_is_told_again` covers it without Docker.
- **Lines of the two outputs were mixed.** They come through two pipes. Sorite holds lines for 50 ms and sorts them by Docker's times. A flood is not held.
- **A volume can be a folder of the computer under another name** (`--opt type=none --opt o=bind --opt device=/etc`). The first version did not ask about it before a start. Sorite now looks up how each volume was made; when Docker cannot say, the container does not start. Covered with the stand-in and with the engine.
- **Two buttons had the same picture** in the first screenshots: refresh and restart. Restart is in the context menu only.

### Used with Sorite itself {#ds-009-dogfooding}

Session 28 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent, on the change before it was finished: 6 calls, 1 refused, 92 s waiting, of which 90 s while rust-analyzer loaded. The question was which other places start a terminal that passes its size on. Before the server was ready one question was refused and one was answered "No references found", marked as incomplete; both were asked again. Then two answers in 0.7 and 0.4 s named all three places that start a terminal. The third starts run configurations: a container run interactively (DS-015) will need the same treatment. No saving of time or tokens is claimed.

### Limits {#ds-009-limits}

- **Not tried:** Docker Desktop, Windows containers, and any engine on macOS or Windows. There the stand-in is used. The shells `powershell.exe` and `cmd.exe` are looked for but were never started.
- **A secret with an ordinary name can show** in a command, a label or a log line. Logs get the host's general hiding only.
- `docker exec` leaves a program running in the container when its terminal is closed. Sorite does not look for it.
- Actions on a whole Compose project come with DS-011.

## DS-010: checkpoint B, managing containers {#ds-010}

Done on 2026-12-26. This is the review of DS-007 to DS-009 before Compose, images and volumes can be changed. It adds no feature. The review changed one part of the security, below.

### Result {#ds-010-result}

A person can connect to a Docker engine on their computer, see what it has, operate and inspect containers, read their logs and open a terminal. Nothing Docker-specific is in the shared crates, and the Services contract needed no change since DS-007. All of it was used with a real engine **on Linux only**. On Windows and macOS a stand-in for the Docker program is used, so there the engine is **not verified**.

### Security review {#ds-010-security}

The question was what gets past Sorite, tried with a real engine rather than read from the code.

**Found and closed: rights nobody was asked about.** Starting a container that reaches outside itself needs **Run code** and a question. The list of what counts was a list of known dangers, and it had gaps. These started without a question:

| Option | What it does | How it was missed |
|---|---|---|
| `systempaths=unconfined` | Opens the parts of `/proc` and `/sys` that Docker hides | Docker does not keep it as an option, only as two empty lists |
| `seccomp=<file>` | Its own rules for system calls, which may allow all | Only the word `unconfined` was looked for |
| `apparmor=<name>`, `label=type:…` | Another profile, for example the unrestricted `spc_t` | The same |
| `writable-cgroups=true` | May change the limits of processes | The same |
| `--network container:…`, also processes and shared memory | What the other container has, which may be the computer's own | Only `host` was looked for |

Now every choice about protection counts except those known to add some, so an option Docker adds later asks instead of passing. The share of another container is followed to its end. Tests: `every_choice_about_protection_counts_unless_it_adds_some`, `the_share_of_another_container_counts_as_its_own`, and `a_container_is_operated_and_the_engine_agrees` with real containers for each row except AppArmor, which this engine does not have. A [volume that is a folder in disguise](#ds-009-found) was found the same way, just before.

No downloadable build was made with these actions and without the fix.

**The points of the owner's decision at [DS-006](#ds-006-owner):**

| Point | State | Evidence |
|---|---|---|
| Configuration, contexts, plugins, redirecting | Held | [DS-007](#ds-007): a hostile home folder changes nothing. The commands added since refuse the same options, `exec` also `--privileged` |
| Which engine, and a permission bound to it | Held for addresses | A link that leads elsewhere is asked about again. Another engine at the same address is not noticed (below) |
| Credentials and environment apart | Held | Arguments and environment of every start are listed in a test. Planted secrets were in no message, channel or file |
| One limit for programs | Held | 12 that read, 8 that change, 48 that follow, over all connections |
| Cancelling, uncertain outcomes | Held | A cancelled action says "outcome unknown" and the engine is read again |
| Putting things right after a withdrawn permission | Held | New test `taking_the_permission_back_leaves_a_running_action_uncertain`: the program ends, the action is not called done or undone, nothing is repeated, and what became of it shows once looking is allowed again |
| Putting things right after a crash | Partly | Nothing about the engine is remembered, so a new start shows what is there. That an action was running when Sorite ended is not told |
| No contracts ahead of their use | Held | The contract is still 1.4 |

**The amendments to ADR 0068:** Destroy and Execute always ask; the question is bound to the resources, their state and the rights, which are looked up again just before the start; third parties and AI get no engine; remote kinds are refused. All as at [DS-006](#ds-006-security), now with a real service.

### Measurements {#ds-010-measurements}

Linux VM (4 cores), Docker Engine 29.9.3, optimised build of `bbe08105`. Start and idle: Docker on and off in turns, medians and ranges of five starts after one to warm up, and three idle runs.

| | Docker on, not connected | Docker off |
|---|---|---|
| Usable after start | 107.1 ms (104.9 to 108.3) | 106.2 ms (101.7 to 115.8) |
| Memory after 10 s idle | 167.8 MiB (167.6 to 170.7) | 170.0 MiB (169.1 to 170.2) |
| Processes | 1 | 1 |

The differences are smaller than the spread. No cost is measurable, and none is ruled out below that.

| With a connection | Time |
|---|---|
| **On screen while nothing happens**, 10 s | One waiting program (`docker events`), 29.5 MiB, less than 10 ms of processor time. No other program started (`an_idle_connection_is_one_program_that_waits`) |
| First list of 60 containers | 80 to 84 ms, session busy for at most 0.25 ms at once |
| 5,000 containers | [DS-008](#ds-008-measurements), not repeated |
| A change made in a terminal until it is on screen | 16 to 210 ms |
| Start, stop, restart, pause, remove | 151 to 170, 98 to 111, 224 to 298, 59 to 63, 67 to 96 ms |
| Terminal until it is open | 157 to 179 ms |
| 300,000 log lines | 0.83 to 0.93 s, session busy for at most 2.2 ms at once, 2,000 lines kept |

Ranges are of two or three runs. Most of each action's time is the engine and the Docker program itself.

### Sorite used for this work {#ds-010-dogfooding}

Session 29 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent, on the finished change: 8 calls, none refused, 109 s, of which 107 s while rust-analyzer loaded. The question was whether anything can start a container without the check of its rights. The references of three names (1.7, 0.3 and 0.2 s) gave every place: the provider's action has one caller, the call that leads there is made in one place, and it is checked again before it is carried out. So there is one way, and it asks. The gaps above were not found with Sorite but by trying options against the engine. No saving of time or tokens is claimed.

### CI {#ds-010-ci}

Extended run [51975747328](https://github.com/rowan-smith/Sorite/actions/runs/51975747328) with experimental builds is on `bbe08105`, which has all product code of this checkpoint; the commits after it change tests and documents. The Rust suites passed on Linux and macOS.

- **Real toolchains (profiling), Linux: failed, a product defect, fixed.** `a_running_java_program_is_recorded_with_whole_stacks_and_goes_on` looked up `Deep.main` in the hotspots and got the wrong one of two. Frames of Flight Recorder, `perf` and Massif carry the line that was running, so a function that ran at two lines was listed twice, although the guide promises time per function. One sample at `main`'s second line was enough. It was reproduced every time by giving that line more work. Now a function is one row and opens at its heaviest line; V8 profiles, whose line is where a function starts, still keep functions of the same name apart. The real test passes unchanged, also with the added work. Two tests read such captures: `a_function_that_ran_at_several_lines_is_one_hotspot` and `functions_of_the_same_name_in_a_v8_profile_stay_apart`.
- **Real tools (javascript), macOS: failed, unresolved.** `js_debug_stops_in_a_page_of_a_real_browser`: Chrome closed while js-debug was starting it. The test passed in five earlier runs on macOS ([51958099272](https://github.com/rowan-smith/Sorite/actions/runs/51958099272) is the latest) and nothing about starting a browser changed since. What Chrome said is not in the log, so no cause is claimed. **A small product defect made it harder to see, fixed:** Sorite showed `showUser: true`, a field of js-debug's error, instead of the error. js-debug's minified class names (`O [Error]: …`) were not recognised. The same ending was reproduced with a program that exits in place of the browser, and now reads "Unable to launch browser: …" (`a_stopped_adapters_error_is_named_not_its_last_line`). The slice is run again on macOS.
- **Rust, Windows: failed (1 of 4,001 tests), a product defect, fixed.** `changes_at_the_same_moment_are_all_kept`: "could not lock the settings: Access is denied". Windows refuses the name of a file that is just being deleted, and a window that saved its settings at the moment another released the lock gave up. It now waits, for as long as it waits for a lock that is held; the services and recent projects use the same lock. `a_lock_that_is_being_deleted_is_waited_for` builds that state on purpose. It is Windows only and has not run yet.
- **C++ tools and the preview host, macOS: cancelled, not verified.**

Extended run [51990998517](https://github.com/rowan-smith/Sorite/actions/runs/51990998517) on `82c3de19`:

- `a_lock_that_is_being_deleted_is_waited_for` passed on Windows. The browser test above passed on macOS.
- **Real toolchains (core), Linux: failed, the test's own fault, fixed.** `an_idle_connection_is_one_program_that_waits` saw a second program 0.8 s after it began. It counts programs in a process of its own, but the engine was shared: the tests beside it were making containers, which a connection rightly hears and reads. Tests that need the engine unchanged, or restart it, now have it alone, and this one first waits until the engine reports nothing for as long as a watch looks back. All 11 tests pass side by side on the Linux VM. The assertion is unchanged.
- **Real tools (javascript), Linux: failed; a product defect that gives this failure is fixed.** `js_debug_stops_in_a_page_of_a_real_browser` ended after 10.7 s with "Could not attach to main target". js-debug gives a browser 10 seconds to show its page, while Sorite allows a launch 60. A browser made to start 12 seconds late gives the same message every time; one 5 seconds late passes. Sorite now tells js-debug its own limit (`js_debug_waits_for_a_browser_that_starts_slowly`). That Chrome was slow on that machine is likely from the time it took, but the log does not show it. 60 runs of the unchanged test on the VM, and 3 with all processors busy, did not fail. The macOS failure above had another message and stays unresolved.
- **C++ tools and the preview host, macOS: cancelled again, not verified.**

Extended run [52004847510](https://github.com/rowan-smith/Sorite/actions/runs/52004847510) on `8166e2ba`, with both fixes: everything passed on Linux and Windows. All Docker tests against the real engine passed, the idle test side by side with the others, and so did both browser tests on Linux. All experimental builds, native and WebView, were made on the three systems. On macOS one test outside Docker failed ([the list](phase-4-validation.md#p4-040-ci)); JavaScript and C++ tools, the native workflows and the preview host were cancelled (**not verified** by this run).

Extended run [52012725041](https://github.com/rowan-smith/Sorite/actions/runs/52012725041) on `d5859340`: Rust passed on Linux, Windows and macOS (4,121 tests there), and so did the JavaScript and C++ tools and the native workflows on macOS. Rust and the C++ tools on macOS needed a second attempt, because the first got no machine. The macOS preview host got none in either attempt (**not verified** by this run).

### Open findings {#ds-010-open}

- **Engines on Windows and macOS, Docker Desktop and Windows containers** have not been tried. This needs a machine with them.
- **A different engine at the same address** is not noticed, because asking who it is would load plugins. The owner of a Windows named pipe is not checked, which needs one more system call.
- **Volumes of other drivers and other runtimes** are not judged: what they can reach is up to a plugin the person installed in the engine.
- **A secret with an ordinary name** can show in a command, a label or a log line.
- **An action that ran when Sorite crashed** is not mentioned afterwards. The list shows its result.
- A program started by a terminal can go on in the container after the terminal is closed.
- Not verified: a screen reader, and any physical machine.

### Owner decision (2026-12-27) {#ds-010-owner}

**Stage B is accepted** with the [open findings](#ds-010-open): foundations, inventory, the lifecycle of containers, details, logs and terminals. DS-011 to DS-015 go on; stop at DS-016. For all of them:

1. The Services contracts and their limits are used, not replaced.
2. An approval is bound to the effective engine, the project, the identities of the resources and the plan of the operation.
3. It is examined how an engine can be recognised beyond the address of its socket, before a sensitive operation can reach one that was exchanged.
4. Unknown volume drivers, runtimes and security settings are treated with caution.
5. Overrides, variables, profiles and the effective plan of a Compose project are resolved before it is approved.
6. Building an image and starting a Compose project count as running code.
7. Destroying something and running more than before need an explicit approval.
8. Cancelling, uncertain outcomes and reconciliation stay. **An operation whose outcome is unknown is never repeated by itself.**
9. Credentials of registries and build secrets stay out of logs, of what a model sees, and of stored records.

Verification against a real engine on Linux goes on. Docker Desktop and real engines on Windows and macOS stay outstanding. Remote Docker and Docker for agents keep their gates (DS-019, AG-016).

## DS-011: Compose projects and services {#ds-011}

Done on 2026-12-27 on Linux with Docker Engine 29.9.3 and Docker Compose 5.7.1. What people see is in the [Docker guide](../guides/docker.md#work-with-a-compose-project).

![The question before a Compose project is started, with the list of what it would create.](/img/docs/guides/services/compose-plan-light.png)

### What changed {#ds-011-changes}

| Where | What |
|---|---|
| `crates/ide-contracts` | Services contract 1.5: other programs, options, secret input, files of the workspace, fields of an action, the list of changes, the agreed plan, and which service answers. Everything is optional for a provider |
| `crates/ide-core/src/services` | `files.rs` finds declared files, keeps the person's choices and ends calls with the folder's permission. `connections.rs` compares the service. `mod.rs` binds the plan |
| `extensions/services/docker` | `compose.rs` (resolving, plans, carrying out), `reach.rs` (what a service can do outside itself), projects and services in the tree, joined logs |
| Window | The list of changes in the question, a form for fields, **File Settings…** and **Open File** |

No new dependency was downloaded: `sha2` was used elsewhere in the workspace. No unsafe code.

### Decisions {#ds-011-decisions}

- **Compose runs as a program of its own.** As a plugin it would be started by `docker`, which looks through plugin folders first.
- **A project is resolved once for each question.** What the person sees comes from that text, and exactly that text is carried out. Reading the files again would allow another result.
- **The plan is Compose's own** (`--dry-run`). Images that have to be built or fetched are taken out before it, because a dry run asks registries. `provider` and `models` are refused before it, because it would run programs.
- **`.env` is given while the file is resolved and not when the project runs.** Tried with real Compose: `COMPOSE_REMOVE_ORPHANS=true` in a project's `.env` made `up` delete a container nobody had mentioned. The agreed list would not have named it.
- **An unknown setting of a service is mentioned**, rather than taken for harmless. The list of known ones is written out.
- **Stopping and taking down need no file.** They are about the containers that are there, so they work when the file is gone or not trusted.
- **Which engine answers** is the id it keeps with its data. Alternatives were looked at: the start time changes with each restart, the name can be the same on two engines, and the process behind a socket cannot be seen without more rights.

### The owner's conditions {#ds-011-owner}

| Condition ([list](#ds-010-owner)) | How |
|---|---|
| 1. Shared contracts and limits | The new programs count towards the limits of all services. The core and the window name no product |
| 2. Approval bound to engine, project, resources and plan | The question holds the address, the engine's id, the resources and a hash over the resolved project, the images' ids, the containers it would touch and what each service can reach. Each is compared again: `a_plan_that_changed_while_it_was_read_is_not_carried_out`, and in the core `what_is_done_is_the_plan_the_person_agreed_to` |
| 3. An exchanged engine | `identity`; `another_service_at_the_same_address_is_asked_about_again`. The id was read from the real engine; two real engines were not exchanged |
| 4. Unknown drivers, runtimes, settings | Mentioned in the question, or refused when nothing can be found out about them |
| 5. Overrides, variables, profiles, effective plan | Compose resolves them before the question |
| 6. Building and starting run code | Both need **Run code** and always ask |
| 7. Destroying and wider rights | Replacing a container needs **Remove**; a question names each |
| 8. Never repeated | `an_interrupted_start_is_uncertain_and_never_repeated`, also when the folder loses its permission |
| 9. Credentials and secrets | The resolved text is never kept, shown or logged; details hide values. Sign-ins to registries are not used at all until DS-012 |

### Requirements {#ds-011-requirements}

| Requirement | State | Evidence |
|---|---|---|
| Files found by a bounded name check; resolved by Compose | Done | `files_of_the_workspace_come_and_go_with_its_permission`, `a_resolved_file_is_kept_until_something_it_read_changes` |
| Profiles, variables and other files chosen and stored privately | Done | the same, and `a_file_that_describes_a_resource_opens_and_has_settings` (window) |
| Up, stop, restart, rebuild, scale; actions on one container; joined logs | Done | `compose_gets_exactly_what_was_resolved_and_shown`; with the engine `a_compose_project_does_what_its_plan_said_and_leaves_nothing` |
| Containers matched by labels | Done | the tree tests of DS-008 and those above |
| Two services start, report that they are ready, stream logs and leave nothing (P4-038) | Done | `a_compose_project_does_what_its_plan_said_and_leaves_nothing` waits for a health check, reads both logs, scales, stops, and finds no container or network of it afterwards |
| Needs a trusted folder and the right permission | Done | `a_folder_that_is_not_trusted_shows_only_what_runs`, `a_start_that_replaces_nothing_needs_no_right_to_delete` |
| Working out a plan has no effect | Done | with the engine `a_plan_runs_builds_and_fetches_nothing`: a registry on this computer was never asked, no image was built |

### Measurements {#ds-011-measurements}

One run each on the Linux VM (4 cores), debug build, a project of two services whose images are there. The second waits until the first is healthy, which takes a second by itself.

| What | Time |
|---|---|
| Resolving the file and working out the plan, until the question | 0.20 s |
| Start both, until the containers were read again | 2.0 s |
| Scale one service from 1 to 2 | 1.5 s |
| Bring back a stopped container by the plan | 0.42 s |
| Stop two that ignore the request and are given 1 second | 1.3 s |
| Start them again | 0.48 s |
| Take down three containers and a network | 2.6 s |

### Found on the way {#ds-011-found}

- **A service added while the window was open found none of its files.** The screenshots showed it: the project never appeared. Sorite looked only when the window opened. It now looks when a service is added; `a_service_added_later_finds_its_files` failed before the fix.
- **A network stayed behind after Take Down.** Compose forgets a network that no service of the given project uses. The project made from the containers now names it. Only the real engine showed this.
- **Compose changes containers of another folder with the same project name.** The question says so when it happens.

### Used with Sorite itself {#ds-011-dogfooding}

Session 31 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent, on the change with the first defect above fixed: 6 calls, none refused, 116 s waiting, of which 115 s while rust-analyzer loaded. The question was whether every reason to look for files again now leads to a search. The references of `look_again` (0.5 s) named four places: a kind becoming available or not, the window opening, and a service added or removed. Those of `files_changed` (0.5 s) named the five places that read again what lists show. No further gap was found. A text search would have given the same places here. No saving of time or tokens is claimed.

### Limits {#ds-011-limits}

- **Not tried:** Docker Desktop, any engine on macOS or Windows, and other versions of Compose than the one named above, except where CI says so.
- **`docker info` starts the plugins installed for all users**, to ask for their names. There is no option against it. Plugins of the person's own folder are not started, because the settings folder is Sorite's.
- **A copied data folder has the same engine id.** Two engines on copies cannot be told apart by it.
- **An image from a private registry** has to be there already (DS-012).
- **Variables of the environment Sorite was started in do not count.** A missing one is mentioned.
- When two files in the open folders give the same project name, only the one found first has it.

### CI {#ds-011-ci}

Commit `33794712`.

| Run | Result |
|---|---|
| Push `52100447231` | The macOS preview host failed; see below |
| Extended `52100459142` | The tests with the real engine failed in one place, a defect of the product; see below. The tests of the Rust crates passed on Linux, Windows and macOS. The macOS preview host and the build for Macs with Intel got no machine and were cancelled: **not verified** |

- **A plan was wrong with Docker Compose 2.** The machine of CI has Compose 2.38.2, which writes its progress in another form than 5.7.1. Sorite then told for every container, network and volume that it "stays as it is", while they were about to be created. A container that would be replaced would not have been named either, and the right to remove would not have been asked for; the start itself then uses the command that replaces nothing. Both forms are now read. **A word of Compose that Sorite does not know is told as a possible replacement** and needs that right. The tests with the real engine pass with both versions on the Linux VM, and `a_plan_reads_the_same_whichever_compose_made_it` holds lines of both.
- **macOS preview host: not resolved.** A `WebContent` process of WebKit was still there 30 seconds after the host had ended. It passed in earlier runs. macOS starts such processes for other programs too, and the test could not tell whose this one was; it now names the responsible process when it fails. The limit was not changed.

## DS-012: Images, builds and registries {#ds-012}

Done on 2026-12-27 on Linux with Docker Engine 29.9.3, Docker Buildx 0.39.0 and Docker Compose 5.7.1. What people see is in the [Docker guide](../guides/docker.md#build-an-image).

![The question before an image is sent to a registry: where it goes, what it replaces there and who is signed in.](/img/docs/guides/services/push-light.png)

### What changed {#ds-012-changes}

| Where | What |
|---|---|
| `crates/ide-contracts` | Services contract 1.6: signing in elsewhere, a command with the person's own settings, patterns for names of files, actions that always say what they would do |
| `crates/ide-core/src/services` | `exec.rs` makes a settings folder for one call and gives a password only to the command that signs in. `connections.rs` keeps places and users, and passwords in the credential store |
| `extensions/services/docker` | `images.rs` (details, layers, another name, push, pull, remove), `build.rs` (Dockerfiles, plans, output), `registry.rs` (names, sign-ins). `compose.rs` names registries and signs in to them |
| Window | **Registries** on the page of a connection, with a form |
| CI | The job with the real engine starts a registry that asks for a password |

No new dependency and no unsafe code.

### Decisions {#ds-012-decisions}

- **Sorite keeps a sign-in for each connection** in the shared credential store. It reaches Docker only as the input of `docker login`. Docker offers no way to use a password without writing it down, so it writes into a folder that only the person can open and that is deleted with the call.
- **Docker's own sign-in is a choice for each push or pull.** It means that Docker reads the person's settings and may start a credential helper. The question says so. Sorite reads neither.
- **Buildx runs as a program of its own**, like Compose, with the engine's own builder. A builder the person selected elsewhere could be on another computer.
- **The Dockerfile's text is part of the plan and is what Buildx gets.** Only when the Dockerfile has a `.dockerignore` of its own does Buildx have to read the file itself. It is then compared once more just before. The other files of the folder are read when the build starts; the question says so.
- **`BUILDX_GIT_INFO=false`.** Tried: Buildx and Compose start `git` in the folder to note where it comes from, and `git` reads settings of the folder that can start programs. The test with the real engine plants such a setting.
- **Secrets, SSH, extra rights, other builders and other outputs are refused** in the declaration of the command. They can be added when someone needs them.
- **A name can move.** Each question about an image holds its id. If the name means another image just before the action, nothing is done.

### The owner's conditions {#ds-012-owner}

| Condition ([list](#ds-010-owner)) | How |
|---|---|
| 1. Shared contracts and limits | Signing in is part of the shared contract. Core and window name no product |
| 2. Approval bound to engine, resources and plan | Plans over image ids, names, registries, users, the text of the Dockerfile and its options: `a_name_that_moved_since_the_question_is_not_sent`, `a_dockerfile_is_built_as_it_was_shown` |
| 3. An exchanged engine | As in DS-011; nothing here goes around it |
| 6. Builds run code | **Build…** needs **Run code** and asks each time |
| 7. Destroying and wider rights | **Remove…** says whether a name or the image goes, and never forces |
| 8. Never repeated | `a_download_says_what_came_and_a_stopped_one_is_uncertain` |
| 9. Credentials and build secrets | `an_image_is_sent_as_the_person_who_signed_in_and_the_password_stays_unseen`; with the real engine every file the test made is searched for the password. Build output stays in memory. No context source or tool offers any of it to AI |

### Requirements {#ds-012-requirements}

| Requirement | State | Evidence |
|---|---|---|
| Details with layers and history | Done | `an_image_is_described_with_its_layers_and_its_variables_hidden` |
| Build with progress in a stream; cancelling stops it | Done | `a_dockerfile_is_built_as_it_was_shown`; the unit tests of `build.rs`. With the real engine a build that would take five minutes was stopped: the operation ended after 24 ms, the builder's program was gone, and the image's name stayed where it was |
| Pull and push name the registry before anything is sent | Done | the tests above |
| Registry connections in the platform store, given for one call | Done | `signing_in_is_for_one_call_with_a_folder_of_its_own` (core), the window test `a_person_signs_in_changes_it_and_signs_out_on_the_page_of_a_connection` |
| Build, tag, push and pull round trip with a private registry on Linux | Done | `an_image_is_built_sent_and_fetched_through_a_registry_with_a_sign_in`: also a refused push, a wrong password, and a Compose project whose image comes from there |

### Measurements {#ds-012-measurements}

One run each on the Linux VM (4 cores), debug build, an image of about 2 MB, a registry on the same computer.

| What | Time |
|---|---|
| Working out the plan of a build, until the question | 0.09 s |
| Build of one step, until the lists were read again | 0.34 s |
| Push with signing in | 0.29 s |
| Pull with signing in | 0.19 s |
| Start of a Compose project whose image is fetched first | 0.42 s |

### Used with Sorite itself {#ds-012-dogfooding}

Session 32 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent: 5 calls, none refused, 112 s waiting, of which 111 s while rust-analyzer loaded. The question was whether a program can get the folder of a sign-in in any other way than after signing in within the same call. The references of `folder_of_call` (0.2 s) named one use, and those of `signed_in` (1.0 s) four places, all inside one call. Reading that one use showed that the folder was made before the request was checked. An empty folder could not harm and went with the call; the check now comes first. No saving of time or tokens is claimed.

### Limits {#ds-012-limits}

- **Not tried:** Docker Hub, GitHub's registry and other real ones, Docker Desktop, any engine on macOS or Windows, builds for another platform, and Dockerfiles that name a reader of their own (`# syntax=`), which would come from the network.
- **`RUN` steps were only tried without a network**, because the VM's engine has none to give.
- **A private image that only a Dockerfile of a Compose project begins with** has to be there already. Compose does not say which these are. DS-014 reads Dockerfiles and can close this.
- **A sign-in stays in use for the rest of its call**, so a build can fetch from every registry its text names and the person is signed in to. The question lists them.
- **Images that a Dockerfile puts together from arguments** are mentioned without their names.

### CI {#ds-012-ci}

Commit `bc02f51d`.

| Run | Result |
|---|---|
| Push `52106630966` | **Failed** on Linux in one test, see below |
| Extended `52106644713` | **Failed**: on Linux, Windows and macOS in the same test, once more on Windows and once more on macOS, see below. The real tools of the core did not run. Cancelled and so **not verified**: the WebView candidate on macOS, and two of the macOS builds |

| Finding | Kind | What was done |
|---|---|---|
| `tools_are_found_only_through_the_toolchain_service`: `services/exec.rs` read `PATH` itself to leave the workspace's folders out of it | Defect against the repository's own rule, not in what it does | The value is made in `ide-process` (`child_path`), where a child's environment is made; the core only says which folders may stay. The local checks before a push now run the tests of `ide-process` and `ide-toolchains` too: they were not among them, which is why this reached CI |
| The step that starts the test registry ended with curl's error 56, so **no real engine test ran in this run** | Race in the harness: the port answers and closes before the registry is up, and curl repeated only refused connections | It repeats every error until the registry answers |
| Windows: `what_a_crash_left_of_a_signed_in_call_goes_later` could not make its folder look old | The test: Windows opens a folder only when it is asked to in a special way. The product was not at fault | The test opens it that way, so the clean-up is really checked there. Until a Windows run has passed it is not verified (DS-014) |
| macOS: `a_page_is_debugged_with_a_profile_that_is_deleted_afterwards` found the profile gone too early | Race in the harness: the pretended page ended by itself, and then its profile is rightly deleted | The pretended page stays open, as a browser does (DS-014) |
| `a_plan_runs_builds_and_fetches_nothing` still expected the wording from before DS-012 | The test was not updated with the text; no product defect | Updated. It was found here, not by CI, which never came to it |

## DS-013: Volumes and networks {#ds-013}

Done on 2026-12-27 on Linux with Docker Engine 29.9.3. What people see is in the [Docker guide](../guides/docker.md#work-with-volumes).

![The question before unused volumes are removed: each one by its name, and the project it belongs to.](/img/docs/guides/services/volumes-unused-light.png)

### What changed {#ds-013-changes}

| Where | What |
|---|---|
| `extensions/services/docker` | `stores.rs`: details with **Used by**, create, remove, remove unused, connect, disconnect. `work.rs`: runs one command that changes something and tells apart a refusal and an unknown outcome; images use it too |
| `extension.toml` | Nine actions and seven commands. Options of volumes and networks, and force, are refused in the declaration |

The shared contract, the core and the window did not have to change: what the forms and questions need was built for DS-011 and DS-012. No new dependency and no unsafe code.

### Decisions {#ds-013-decisions}

- **No `prune`.** It decides by itself, when it runs, what is unused. Sorite looks first, names each one, and removes exactly those by their names.
- **30 at once.** A question shows 32 lines and counts the rest, and what is removed must have been named. **Remove…** for several images allowed 50 until now, so some could have been counted and not named; it allows 30 now.
- **A stopped container counts as a user.** Docker's own list of unused networks leaves out networks of containers that do not run. Without its network such a container does not start again, so Sorite asks the containers too.
- **A volume with the same name is not the same volume.** The plan holds when it was created, its driver and its options. If it was made again since the question, nothing is removed.
- **Images without a name are listed again.** The test with the real engine found that Docker 29 leaves them out of `docker image ls`, so the list from DS-008 did not show them and there was nothing to clean up. Sorite now asks for them separately. `docker image ls --all` would also show the steps of old builds.
- **Creating a volume whose name exists is refused.** Docker reports success and gives back the old one, with its data.
- **No options for new volumes.** With them a volume can be a folder of the computer in disguise. An unknown driver counts as running code, and the question says that Sorite cannot tell what it does.
- **The values of options are hidden** until someone asks for them: a network share can hold a password there.

### The owner's conditions {#ds-013-owner}

| Condition ([list](#ds-010-owner)) | How |
|---|---|
| 1. Shared contracts and limits | Nothing about volumes or networks outside the provider |
| 2. Approval bound to engine, resources and plan | Plans over names, ids, creation times, drivers and options: `unused_volumes_go_by_their_names_and_never_by_prune` |
| 3. An exchanged engine | As in DS-011; nothing here goes around it |
| 4. Unknown drivers | Creating needs **Run code**; removing says that the driver decides: `a_volume_is_made_once_and_a_foreign_driver_is_asked_about` |
| 7. Destroying | Always asks, names each one, never forces, and says when one of several stayed |
| 8. Never repeated | `a_container_joins_and_leaves_a_network_and_the_person_reads_who_it_meets` stops one on its way: unknown, asked once |

### Requirements {#ds-013-requirements}

| Requirement | State | Evidence |
|---|---|---|
| Which containers use a volume or a network | Done | `what_a_container_uses_is_shown_and_cannot_be_removed` |
| Create with forms; remove and clean up after a list of what goes | Done | `a_network_is_made_as_it_was_described`, `unused_images_go_in_parts_that_a_question_can_name` and the tests above |
| Connect and disconnect under **Operate** | Done | the test above |
| A filter for what is not used | Done in DS-008 | `the_tree_is_narrowed_by_name_label_and_state` |
| All of it with a real engine on Linux | Done | `volumes_and_networks_are_made_joined_and_removed_by_their_names`. The questions about unused things are declined there: the engine can hold things of its owner. Their removal runs the same command as **Remove…**, which is carried out |

### Measurements {#ds-013-measurements}

One run on the Linux VM (4 cores), debug build.

| What | Time |
|---|---|
| Until the question before creating | 0.06 s |
| Until the question before connecting, or before cleaning up | 0.10 to 0.13 s |
| Creating, until the lists were read again | 0.11 s |
| Connecting or disconnecting a running container | 0.27 to 0.31 s |
| Removing | 0.24 to 0.30 s |

### Used with Sorite itself {#ds-013-dogfooding}

Session 33 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent: 4 calls, none refused, 108 s waiting, nearly all of it while rust-analyzer loaded. The question was what decides that an image is unused, because cleaning up now relies on it. The references of `is_unused` (0.3 s) named the badge in the list, the filter and the new clean-up, so all three agree. Whether Docker counts stopped containers there was then asked of the engine itself: it does. No saving of time or tokens is claimed.

### Limits {#ds-013-limits}

- **Not tried:** drivers other than `local` and `bridge`, Swarm, Docker Desktop, and any engine on macOS or Windows.
- **The name of a container to connect is typed.** Fields of actions have no list of resources to choose from.
- **Traffic between containers was not tried.** The test checks that the engine shows the container in the network; the VM's engine has no working `bridge` of its own.
- **An engine that does not count the users of images** says so. Then only images without a name are offered for cleaning up.

### CI {#ds-013-ci}

Two checks of the push before this one were wrong and are corrected here, see [the CI of DS-012](#ds-012-ci). Commit `71c4f89e`.

| Run | Result |
|---|---|
| Push `52111584800` | Everything passed on Linux except **Licences and advisories** |
| Extended `52111605186` | The same check failed. **Rust on Windows** failed in one test, `what_a_crash_left_of_a_signed_in_call_goes_later`: the known fault of the test itself, corrected in the next commit (`9b20118f`). Everything else that ran passed, with Rust on macOS and the real tools on Linux. **Cancelled, so not verified:** the WebView candidate on macOS and the native dev build for Intel Macs |

**The failed check** is a new notice, RUSTSEC-2026-0724, about `zbus` 5.19.0. This page first said that it was about memory; that was wrong. One message that the library does not know cuts a program off from D-Bus. It is corrected only in 6.9.0, and the accessibility libraries (`accesskit_unix`, `atspi`) still need version 5. Sorite's code did not change here. The owner accepted the notice on 2026-12-27 for 30 days, in development CI only: [what it means and when it goes](../development/dependencies.md#rustsec-2026-0724).

## DS-014: Dockerfiles and Compose files in the editor {#ds-014}

Done on 2026-12-27 on Linux. What people see is in [supporting files](../languages/supporting-files.md#dockerfiles) and the [Docker guide](../guides/docker.md#write).

![A Dockerfile with a deprecated instruction: Quick Fix offers to change it to a label.](/img/docs/guides/editor/image-recipe-light.png)

### What changed {#ds-014-changes}

| Where | What |
|---|---|
| `extensions/languages/container-files` | A new bundled extension, `sorite.container-files`: the analyser and highlighter for Dockerfiles, and as data the references of Compose files, eight templates and `docker-language-server` |
| `crates/ide-language-api` | Provider contract 3.48: an analyser can report names with their uses, and a fix for a diagnostic |
| `crates/ide-extensions`, `ide-schemas` | Manifest tables `references` and `templates`, and file names that end in `*` |
| `crates/ide-languages`, `ide-core` | Matching references on JSON, YAML and TOML; opening the file a value names; definitions and uses from an analyser |
| `declared_adapters.rs`, `extension_host.rs`, the Extensions page | A program that a **built-in** extension can use is asked for like any other: section **Optional Programs** |
| `extensions/services/docker` | A Compose build names the images its Dockerfiles begin with, and signs in for them |

No new dependency and no unsafe code. The shared crates do not know a product: another extension can use the same tables.

### Decisions {#ds-014-decisions}

- **No Tree-sitter grammar** (decision D7 foresaw one after a review). The checks and names need a reader that knows continued lines, `escape` and here-documents. It colours the text as well, so a grammar would have added C code for nothing new.
- **Compose is described with data, not with code.** What `depends_on` means is a line in the manifest.
- **Unknown names in Compose files are not marked.** Another file of the project can define them, and Sorite does not know which files belong together until a plan is made.
- **Built-in is not permission.** The language server is the person's program and does more than read, so it needs their yes. Before this, a built-in extension could not declare a program at all.
- **Sorite's names stay beside the server.** The real server says it offers definitions and answers with nothing for a Dockerfile, so Sorite goes on answering for the names it knows.
- **The checks use BuildKit's own names** where they mean the same.

### Review of `docker-language-server` {#ds-014-server}

Version 0.20.2, Apache-2.0, built from source and watched with `strace` on 2026-12-27.

| Question | Found |
|---|---|
| What does it start? | `docker buildx build --call=check` with the text of each open Dockerfile. This uses the person's own Docker settings and current engine, and an image that `# syntax=` names is fetched and run. It also runs `git` to read the address of the repository |
| Where does it go? | Registries and Docker Scout, about images that are named |
| Usage reports | On by default. Sorite starts it with `telemetry` set to `off` |
| Shipped or downloaded by Sorite? | Neither |

The prompt and the [guide](../guides/docker.md#language-server) say this.

### Found by the real programs {#ds-014-found}

- **A `$` in a Compose project was read wrongly.** Compose writes `$$` for one `$` in the resolved project, and Sorite's own reading took both. A build argument with a `$` could name a wrong base image in the question. Sorite now reads it as one; what Compose gets is unchanged.
- **A broken Compose file was reported as "out of date".** The plan now gives Compose's own reason.
- **The extension did not load at first**, because its manifest lacked the permission its program needs. The test with the real server showed it.

### The owner's conditions {#ds-014-owner}

| Condition ([list](#ds-010-owner)) | How |
|---|---|
| 1. Shared contracts and limits | An analyser under ADR 0095 with its limits; a declared adapter under PF-014 |
| 5. Effective plan before approval | The images that Dockerfiles begin with are in the plan now |
| 6. Building is running code | The server's own checks are named as such in its prompt |
| 9. Credentials | Sign-ins go to Compose as in DS-012: `a_build_in_a_project_names_and_signs_in_for_what_it_begins_with` looks for the password in what is recorded |

### Requirements {#ds-014-requirements}

R6 and R5.3 of the [plan](docker-services.md).

| Requirement | State | Evidence |
|---|---|---|
| Dockerfile language, highlighting, checks, completion, quick fixes | Done | `what_is_wrong_is_named_with_its_place_and_its_fix`, `what_may_be_right_is_not_reported`, `completion_offers_what_fits_there`, `colours_follow_the_parts_of_a_line` |
| Bounded with any text | Done | `any_text_is_read_within_its_bounds`, `a_large_file_is_read_in_time_and_cut_at_its_limit` |
| Without a server it still works | Done | `a_dockerfile_is_checked_and_navigated_without_a_server` |
| `docker-language-server` as an adapter the person installs | Done for Dockerfiles and Bake. **Not for Compose**: Sorite's schema and names already answer there | `the_real_server_joins_what_the_text_says` (needs the program; run here, not in CI), `a_built_in_extension_uses_a_program_only_after_the_person_asked_for_it` |
| Compose: `build`, `dockerfile`, services, networks and volumes | Done | `compose_names_and_files_lead_where_they_mean`, `compose_names_are_offered_where_they_fit` |
| Templates as data | Done | `templates_of_an_extension_come_after_the_persons_own` |
| Private base images of a Compose build (from DS-012) | Done | The test above, and on the real engine with a registry that asks for a password, with Compose 5.7.1 and 2.38.2 |

### Measurements {#ds-014-measurements}

A Dockerfile of 144 KB with 12,000 lines is analysed in 17 ms (Linux VM, 4 cores, debug build, one run). Nothing runs until a Dockerfile is open.

### Used with Sorite itself {#ds-014-dogfooding}

Session 34 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent: 4 calls, none refused, 107 s waiting, of which 106 s while rust-analyzer loaded. The question was for the next package: which ways lead to a terminal for a run configuration, because one that uses another program has to pass on the size of the window. The references of `open_run_terminal` (0.4 s) named one caller, in `tasks.rs`, so one place is enough. A text search gives the same here. No saving of time or tokens is claimed.

### Limits {#ds-014-limits}

- **A Dockerfile without problems can still fail.** Sorite does not look into images. Checking that needs the build, or the server.
- **Not followed:** paths that begin with `/`, paths with variables, and names defined in another Compose file.
- **`depends_on` offers the service itself** among the others.
- **Bake files** have no highlighting, and what the server answers for them was not checked.
- **Agents that ask where a name is defined** still need a language server.
- **Not tried:** the server on macOS or Windows, and Docker Desktop. The rest is tested on those systems by CI, see below.

### CI {#ds-014-ci}

Commit `9b20118f`.

| Run | Result |
|---|---|
| Push `52118270426` | Everything passed on Linux except **Licences and advisories**, the same notice as [before](#ds-013-ci). The preview host on macOS was cancelled (**not verified**) |
| Extended `52118382907` | On Linux Rust, the experimental builds and all real tools passed, with Docker's real engine tests. On Windows the experimental builds passed and **Rust failed: a product defect, corrected with [DS-016](#ds-016-ci)**. **Cancelled, so not verified:** Rust on macOS and three experimental builds for Macs |

## DS-015: Run configurations {#ds-015}

Done on 2026-12-27 on Linux. What people see is in the [Docker guide](../guides/docker.md#run-configurations), the contract in [services](../architecture/platform/services.md#runs).

![What a run of a Compose project would do, before the person agrees to it.](/img/docs/guides/services/run-compose-preview-dark.png)

### What changed {#ds-015-changes}

| Where | What |
|---|---|
| `crates/ide-contracts`, `ide-schemas` | Services contract 1.7: a run plan says what it does, its terms, what comes first, its input and which folder inside is which here; `begin_run`; `ends_options` for a command that starts another program |
| `crates/ide-core/src/services/runs.rs` | What comes first is one operation, asked for once. An agreement is for exact terms. The preview is asked for again when the person comes back to it |
| `crates/ide-core/src/problem_format.rs` | Two common ways to write problems, for commands of a person and in services |
| `extensions/services/docker/src/runs.rs`, `compose.rs`, `build.rs` | The run types `container`, `dockerfile` and `compose` |
| Run configuration editor | What a run does, and **Problems in its output** |

No new dependency, no new process boundary and no unsafe code.

### Decisions {#ds-015-decisions}

- **What Sorite made has its mark, and only that goes.** Containers and networks get the label `dev.sorite.run`, an image a name of its own.
- **A run never replaces anything.** When a container there would have to change, the run refuses and points to **Services**, where the question names what is lost.
- **A network that is there is never marked.** Compose replaces a network when a label of it changes, which would take it from containers that run (tried with both versions).
- **Asked again for what matters.** The terms cover the image names, what a container can reach, where a build begins and the whole resolved Compose project. The steps of a Dockerfile are not among them: they change all day. An image that has the same name but other content does not ask either; the preview names its id.
- **`up` first, then `logs`.** The state before the run and what it added can be told apart only when starting is an operation of its own.
- **Only this computer by default.** A port without an address is bound to `127.0.0.1`.
- **Not offered:** a command in a container that is already there, and a run with a terminal.

### Found by the real programs {#ds-015-found}

- **Compose before 5 can wait for ever in a dry run**, when a service waits for another one to complete. The plan of such a project ended with "timed out". This also concerned **Start** of [DS-011](#ds-011). The text for a dry run now has no such condition; what is carried out is unchanged. Compose's own hashes of the services are the same with and without it.
- **`./.config` as a mount became `config`**: too many dots were cut off. It never led out of the folder.
- **A service whose extension is off was still offered** for a new run configuration, and in the list of services.

### The owner's conditions {#ds-015-owner}

| Condition ([list](#ds-010-owner)) | How |
|---|---|
| 1. Shared contracts and limits | Run types and the task runner of DS-005; no second way to run a program |
| 2. What an approval is bound to | `an_agreement_is_for_exactly_what_it_stood_for`; it ends when the address, the engine or the configuration changes |
| 3. An exchanged engine | The id of the engine is asked for before each start, as for every action (DS-011) |
| 4. Unknown drivers and settings | A volume with a foreign driver, a mount and the host's network are named in the question |
| 5. The effective plan of a project | Resolved with its other files, variables and profiles, then a dry run |
| 6. Building and starting is running code | The run types need Execute, and the folder's trust |
| 7. Explicit approval | Every type asks before it starts for the first time |
| 8. Uncertain outcomes | `a_run_whose_download_was_interrupted_starts_nothing`, `what_comes_before_a_command_is_done_once_as_it_was_agreed_to` |
| 9. Credentials | Variables are only named in the command. The registry test looks for the password in everything Sorite wrote |

### Requirements {#ds-015-requirements}

R7 of the [plan](docker-services.md).

| Requirement | State | Evidence |
|---|---|---|
| **A compound of a Compose database and a local app starts in order and stops only what it owns** | Done | `a_compound_of_a_compose_database_and_a_program_stops_only_what_it_owns`, real engine, Compose 5.7.1 and 2.38.2 |
| **The preview is what runs** | Done | `a_command_runs_in_a_container_as_its_preview_said` compares every argument |
| A Dockerfile is built and run | Done | `a_dockerfile_is_built_and_run_and_nothing_of_it_stays` |
| A command in a container with its problems | Done | The same test: a path inside leads to the file here. `problems_are_found_in_the_output_of_a_command` |
| Before launch, with a readiness rule | Done | The compound above; DS-005 for actions |
| Stopping never touches what is not its own | Done | The compound above, and `two_runs_of_one_project_leave_each_other_alone` |
| A shared file holds no secret | Done | Secrets by name, as for every configuration. Build arguments are not secret, and the field says so |
| What leads elsewhere is refused | Done | `a_run_that_is_not_what_it_seems_is_refused`, 19 cases |
| An image of a private registry | Done | `an_image_is_built_sent_and_fetched_through_a_registry_with_a_sign_in` |

### Measurements {#ds-015-measurements}

Linux VM, 4 cores, Docker Engine 29.9.3, Compose 5.7.1, debug build, one run each. The images are small and were there.

| What | Time |
|---|---|
| A preview of a container or a Dockerfile | 0.08 to 0.09 s |
| A preview of a Compose project | 0.18 to 0.26 s |
| From Run to ready, one service | 0.5 s |
| From Run to healthy, a database whose check needs a second | 1.3 s |
| From Stop until all is removed | 0.5 to 1.2 s |

Nothing runs for a configuration nobody looks at or starts.

### Used with Sorite itself {#ds-015-dogfooding}

Session 35 of the [persistent CLI](./phase-4-validation.md#persistent-cli), by the development agent: 4 calls, none refused, 108 s waiting, of which 107 s while rust-analyzer loaded. The question came from a defect: who else reads the list of services without asking whether one is off? The references of `service_kinds` (0.9 s) named six places outside the tests and the screenshots. A second one had the same gap, the list of services in the editor, and is corrected. A text search finds the same places here. No saving of time or tokens is claimed.

### Limits {#ds-015-limits}

- **What a run leaves** when Sorite itself ends is not removed later. It can be found by its label.
- **Two runs of one project** share a network that the first one made. When the first ends, its network cannot be removed; that is said, and the second goes on.
- **A stopped container that a run started** runs on afterwards.
- **Variables of a container** can be read by everybody who may use the engine, while it exists.
- **Paths inside Windows containers** are not supported.
- **Not tried:** Docker Desktop, and real engines on macOS and Windows.

### CI {#ds-015-ci}

The runs of this commit are recorded with the checkpoint.

## DS-016: checkpoint C, Compose and development workflows {#ds-016}

Done on 2026-12-27. This is the review of DS-011 to DS-015. It adds no feature. **Docker work stops here until the owner has decided.**

### Result {#ds-016-result}

A person can start, scale and take down Compose projects, build and send images, sign in to registries, manage volumes and networks, write Dockerfiles and Compose files with checks and completion, and use all of it in run configurations. Everything that changes something shows its effect first. The shared crates name no product. The Services contract grew from 1.4 to 1.7, each time for something Docker needed and in general words.

All of it was used with a real engine **on Linux only**. On Windows and macOS a stand-in for the Docker program is used, so there the engine is **not verified**.

### Security review {#ds-016-security}

| Question | Finding | Evidence |
|---|---|---|
| Can a setting of a Compose project reach further than the question says? | Not found. Settings Sorite does not know are named, `provider` and `models` are refused, the Docker socket (`use_api_socket`), hooks, secrets and builds count | [DS-011](#ds-011-decisions); the table in `reach.rs` with a case for each |
| Can a shared run configuration start something by itself? | No. The folder has to be trusted, the connection allowed, and the exact terms agreed to on this computer | `nothing_starts_without_permission_or_trust`, `an_agreement_is_for_exactly_what_it_stood_for` |
| Can its variables or arguments redirect Docker, or run code here? | No. `PATH`, `HOME`, `LD_*`, `DYLD_*`, `DOCKER_*`, `COMPOSE_*`, `BUILDX_*` and proxies are refused. Arguments for a container stand after `--` | `variables_that_redirect_a_program_are_refused_in_any_case`, `a_command_that_starts_another_ends_its_options_first` |
| Can it mount what is outside the folder unseen? | No. `./` may not lead out, also not by a link. A full path is allowed and named in the question | `a_run_that_is_not_what_it_seems_is_refused` |
| Where does a password go? | Credential store, then the input of `docker login` in a folder that goes with the call | `an_image_is_built_sent_and_fetched_through_a_registry_with_a_sign_in` searches everything Sorite wrote |
| What if the engine is exchanged? | Its id is asked for before each plan, action, start and clean-up. A copied data folder has the same id | [DS-011](#ds-011-limits) |
| What if the outcome is unknown? | It is called uncertain, the engine is read again, nothing is repeated | A test in each package |
| Can AI use any of it? | No | Unchanged since [DS-006](#ds-006-security) |

### Remaining gaps {#ds-016-open}

- **Engines on Windows and macOS, Docker Desktop and Windows containers** have not been tried.
- **Docker Hub and other public registries** have not been tried, only a registry on the same computer that asks for a password.
- **Drivers other than `local` and `bridge`** are treated with caution but were not tried. Traffic between containers was not tried either: this engine has no network of its own.
- **What a run leaves when Sorite crashes** stays, with its label. Since [P4H-014](./phase-4h-validation.md#p4h-014-left) the next start offers to remove it.
- **While Docker signs in**, the password is in a file that only the person can open, until the call ends.
- **`docker info`** starts plugins that are installed for all users.
- **Not offered:** a run configuration in a container that is already there, one with a terminal, options for new volumes and networks, build secrets and SSH, builders other than the engine's own.
- **Not verified:** a screen reader, and any physical machine (FINAL-000).

### Measurements {#ds-016-measurements}

Linux VM (4 cores), Docker Engine 29.9.3, optimised build of `00f993b7`. Docker on and off in turns, medians and ranges of five starts after one to warm up, and three idle runs. A project without Compose files, no connection.

| | Docker on, not connected | Docker off |
|---|---|---|
| Usable after start | 107.6 ms (105.9 to 109.8) | 107.6 ms (105.2 to 109.8) |
| Memory after 10 s idle | 152.6 MiB (151.3 to 153.4) | 152.3 MiB (152.0 to 153.4) |
| Processes | 1 | 1 |

The differences are smaller than the spread. An idle connection is still one program that waits (`an_idle_connection_is_one_program_that_waits`). What people wait for is in [DS-011](#ds-011-measurements), [DS-012](#ds-012-measurements), [DS-013](#ds-013-measurements), [DS-014](#ds-014-measurements) and [DS-015](#ds-015-measurements).

### CI {#ds-016-ci}

**Rust on Windows failed for DS-014** (13 tests, one cause): Git writes text files there with other line ends (`\r\n`). The templates of the new extension for Dockerfiles and Compose files then held a character that a manifest may not have, and Sorite **turned the whole extension away on Windows**. A manifest written by hand on Windows would have met the same. Line ends in templates are now read as one kind.

Looking for the same elsewhere found an older defect: **a person's own template saved on Windows put its line ends into the document**, mixed with the others. It is corrected too. Both failed on Linux first: `bundled_languages_use_only_public_contribution_points` checks every bundled manifest with both kinds of line ends on every system, and `live_and_surround_templates_expand_with_tab_stops_and_undo_as_one_step` has settings as Windows saves them. With all 21 manifests changed to Windows line ends the suites that had failed pass on Linux. Windows itself is **not verified** until a run there has passed.

**A sign-in was not used while the credential store was still being opened.** Two tests failed now and then, one with the stand-in on `00f993b7` ([52125944467](https://github.com/rowan-smith/sorite/actions/runs/52125944467)) and one with the real engine on `d2f7ee80` ([52128912656](https://github.com/rowan-smith/sorite/actions/runs/52128912656)): Sorite said "You are signed in to … as ana" and then "the credential store has nothing for …". This was a defect of the product, not of the tests. The secrets reached the services only after the store had been read once, and the first sign-in of a session is what starts that. A keyring that asks the person before it opens would have shown it every time. What the person just typed now counts at once. A sign-in saved earlier has to wait for the store, and the message says so instead of "nothing". `a_sign_in_counts_before_the_credential_store_is_open` holds the store closed and failed with the same words before the correction.

**The extended run on `d2f7ee80`** ([52128912656](https://github.com/rowan-smith/sorite/actions/runs/52128912656)): 27 jobs passed, 7 were skipped. Rust on Linux passed, and 18 of 19 tests with the real engine (the other is the sign-in above). On Windows the line ends are now right: no test of the new extension fails there any more. Two other tests failed on Windows:

- **A problem in the output of a command in a container had a path with both kinds of separators** (`/home/me/app\src/a.c`). A defect of the product, small: Windows opens such a path, but it is not equal to the same file written otherwise. The path is now put together one name after the other.
- **The question about a run of a container was shorter than the test expected.** The paths there are longer, so the question went over its limit of 250 characters and said "It can do more on this computer than others, as said above", as it should. A wrong assumption of the test: it now looks for the full text where it always is, in what the run does, and accepts either question.

No machine was given to these, so they are **not verified**: Rust on macOS, the preview host on macOS and the three builds for Apple. On `00f993b7` the push run failed only by the sign-in and the licence check, and its extended run was stopped in favour of this one. The licence check was red by [the notice](#ds-013-ci), which the owner has accepted for a while since.

**The extended run on `0e96e189`** ([52139823682](https://github.com/rowan-smith/sorite/actions/runs/52139823682)): Rust passed on Linux and **on Windows**, and all real toolchains with the real engine. Rust on macOS had a machine this time and failed in one test, the container's run again: temporary folders have even longer names there, and the question then took a third wording, "The details of each say what", which is meant for Compose with several services. The question about one container now has two forms only, in full or "as said above", and `a_question_that_gets_too_long_says_that_there_is_more` checks both on every system. The licence check failed by the notice, which was accepted afterwards. The WebView candidate and the preview host on macOS had no machine: **not verified**.

**The extended run on `516653fd`** ([52149798147](https://github.com/rowan-smith/sorite/actions/runs/52149798147)), with the corrected question and the accepted notice: Rust passed on Linux and on Windows, and so did the licence check, all real toolchains with the real engine, and the preview host on all three systems. Rust and the WebView candidate on macOS got no machine at first. They ran at the third attempt and passed, so the whole run is green and the corrected question is verified on all three systems.

### Owner decision {#ds-016-owner}

**Accepted under conditions on 2026-12-27.** Before DS-017 and DS-018:

| Condition | State |
|---|---|
| A passing extended run of the Rust tests on Windows | **Met**: run [52139823682](https://github.com/rowan-smith/sorite/actions/runs/52139823682) on `0e96e189`, 384 suites, none failed |
| The path separators in diagnostics and the run of a container, looked into | Done: a small defect of the product and a wrong assumption of a test ([CI](#ds-016-ci)) |
| The registry sign-in with the real engine, resolved | **Met**: corrected in the product, and every real engine test passed in the same run |
| Regression tests kept, no assertion weakened and no time limit raised to pass | Held. The test of the container's run now looks for the full text where it always is, and still for a question that says there is more |

The open findings go on in these packages:

| Finding | Package |
|---|---|
| An engine is known by its address and the id it gives itself, and a program that takes its place can give the same | DS-019 for engines elsewhere, DS-021 for this computer |
| `docker info` starts plugins that are installed for all users | [P4H-013](./phase-4h-validation.md#p4h-013-docker): not from a folder everyone can write to |
| What a run leaves when Sorite crashes, and the password file of a sign-in that a crash interrupts | [P4H-014](./phase-4h-validation.md#p4h-014-left): done |
| Traffic between containers, drivers other than `local` and `bridge`, public registries | DS-021 |
| Engines on Windows and macOS, Docker Desktop | DS-021, and FINAL-000 for physical machines |

Phase 4H and the independent work on the extension runtime go on meanwhile. Remote engines and Docker for agents keep their own gates (DS-019, AG-016).

## DS-017: Resource statistics {#ds-017}

Done on 2026-12-28 on Linux. What people see is in the [Docker guide](../guides/docker.md#measurements).

![The Measurements tab of a Compose project: a table of its services and charts of the sums.](/img/docs/guides/services/measurements-dark.png)

### What changed {#ds-017-changes}

| Where | What |
|---|---|
| `extensions/services/docker/src/stats.rs`, `extension.toml` | Seven metrics for containers, Compose services and projects, from one `docker container stats` |
| `crates/ide-contracts`, `crates/ide-core/src/services/exec.rs` | Services contract 1.8: a provider can end one program without ending its call |
| `crates/ide-core/src/services/streams.rs` | What stays on screen keeps its samples when something is added; 128 series for a connection instead of 32 |
| `crates/ide-workbench`, `apps/desktop` | A table of what is directly under the chosen resource |
| `apps/desktop/src/components.rs` | Headings of a wide table stay in their room and move with the cells |

No new dependency, no new process boundary and no unsafe code. AI is given no measurements.

### Decisions {#ds-017-decisions}

- **Totals and no speeds for network and disk.** Docker writes them rounded to three digits (`1.23GB`). A speed worked out from that is 0 for a long time and then a jump that never happened.
- **A value nobody measured is left out.** Docker writes `--` for a container that is gone. The first processor value of a program is also left out when it is 0: Docker needs two readings and writes 0 before.
- **A stopped container counts as 0** in the sum of its project, and stays in the list: when it starts again, the same program goes on (tried). Another program is started only when a container was made or removed. Changes elsewhere in the engine cost at most one list a second.
- **Never without an id.** Without one, `docker container stats` measures everything. A project without containers starts no program.
- **At most 300 containers.** Their ids become arguments. Beyond that Sorite says so and does not show a sum of some.

### Found on the way {#ds-017-found}

**Headings of a wide table pushed the details over the tree beside them.** The first screenshot with a real project showed it. It concerned every table that is wider than its room, also in **Details**. The headings also stayed where they were when the cells were scrolled sideways. `a_wide_table_stays_in_its_room_and_its_headings_move_with_the_cells` checks both. The recorded scene of the Services window changed with it: its details now have the half of the window they were meant to have.

### Measurements {#ds-017-measurements}

Linux VM (4 cores), Docker Engine 29.9.3, development build, nothing else in the engine. Two containers, one of them busy, for 10 s; three runs of `a_busy_container_is_measured_only_while_it_is_shown`.

| | Shown | Hidden |
|---|---|---|
| Rounds of figures | 9, 9, 9 | none |
| Programs that measure | 1 | 0 |
| Processor time of that program | 20, 10, 20 ms | |
| Its memory | 20.8 to 20.9 MiB | |
| Processor time of the engine | 20, 10, 10 ms | 0, 10, 0 ms |
| From hiding to the end of the program | 0.8 to 1.2 ms | |

The system counts processor time in steps of 10 ms, so these are close to the smallest that can be seen. `containerd` and the kernel are not in them.

An idle connection without a view of measurements is as in [DS-008](#ds-008): one program that waits, 0 ms in 10 s (`an_idle_connection_is_one_program_that_waits`).

### Requirements {#ds-017-requirements}

| Requirement | Evidence |
|---|---|
| Only what is shown, one program for each connection (R5.1) | `containers_are_measured_only_while_they_are_shown` with a stand-in, `a_busy_container_is_measured_only_while_it_is_shown` with the real engine |
| Sampling stops within one interval of hiding | The same; about 1 ms |
| Charts and a table (R3) | `each_row_below_has_its_figures_in_a_table`, `charts_say_what_they_show_and_measure_only_while_shown`, the picture above |
| Sums of a service, and `--` | `a_round_is_told_once_a_second_with_the_sum_of_a_service` |
| Why nothing is measured | `what_cannot_be_measured_says_why` |

### CI {#ds-017-ci}

Extended run [52225063926](https://github.com/rowan-smith/sorite/actions/runs/52225063926) on `9185f26b`: the tests **did not compile on macOS**. `a_busy_container_is_measured_only_while_it_is_shown` counts programs through `/proc` and was not kept to Linux; Windows would have failed alike. Only the test was concerned. It is now compiled on Linux alone. The next run, [52226373831](https://github.com/rowan-smith/sorite/actions/runs/52226373831) on `7d750e7c`, stopped at a helper of the same test that macOS then did not use; Linux and all real toolchains passed in it. Since then the whole project is checked for macOS on the VM before a push, with a compiler that only pretends to translate the C code (`cargo clippy --target aarch64-apple-darwin`): it finds such mistakes in three minutes.

### Limits {#ds-017-limits}

- **Sorite's own CLI was not used** for this package, although the project asks for it about once a package.
- When the engine stops answering, the measuring ends with Docker's words and does not begin again by itself.
- Containers without a network were tried, so network totals other than 0 come from the stand-in only.
- **Not verified:** engines on Windows and macOS, Docker Desktop, Windows containers (which count differently), a screen reader, physical machines (DS-021, FINAL-000).
