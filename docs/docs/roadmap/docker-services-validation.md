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

Extended run [51773359012](https://github.com/rowan-smith/Sorite/actions/runs/51773359012) on `83d2a4ae`, state when DS-003 was pushed: Rust passed on Linux and failed on macOS in one test; Windows Rust and three macOS WebView jobs had not finished.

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
| Revocation | `removing_the_connection_ends_its_streams_and_forgets_their_text`. Withdrawing a grant is DS-004 and must use the same path |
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
