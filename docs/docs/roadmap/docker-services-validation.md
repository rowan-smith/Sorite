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
