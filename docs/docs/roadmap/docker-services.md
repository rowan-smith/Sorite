---
title: Docker services extension
---

# Docker services extension: gap assessment and plan

Status: **plan, decisions D1 to D9 and ADRs 0067 to 0069 approved by the owner on 2026-12-11 with amendments ([owner decision](#owner-decision-2026-12-11)). This approves the plan and the architectural direction only, and no package starts before its approved prerequisites are met.** Stage A started on 2026-12-25; the gap table below is the one of 2026-12-11, [checked again](./docker-services-validation.md#ds-001) at that point. Stage A was accepted by the owner on 2026-12-26 ([checkpoint A](./docker-services-validation.md#ds-006-owner)). Requested by the owner on 2026-12-11 ("Proposal: Docker Services Extension"), which asked for a repository-based gap assessment, the minimum reusable Services contracts, the ADRs and contracts that need owner approval, and the placement of Stages A to E.

Deliverables of this plan:

| Deliverable | Where |
|---|---|
| Gap assessment (this page) | [Gap assessment](#gap-assessment) |
| Minimum Services contracts | [Services and service connections](../architecture/platform/services.md) (proposed specification) |
| Records (accepted with amendments) | [ADR 0067](../adr/0067-services-contribution-contracts.md) Services contracts, [ADR 0068](../adr/0068-service-connections-and-privileged-service-permissions.md) connections and permission classes, [ADR 0069](../adr/0069-hosting-first-party-executable-providers.md) hosting of the Docker provider before a runtime exists |
| Queue | `next-impl/docker-services/` DS-001 to DS-023, worked inside Phase 4 ([placement](#placement-in-the-programme)); [evidence](./docker-services-validation.md) |
| Owner decisions | [Decisions needed](#decisions-approved-2026-12-11) |

:::info[The one fact that shapes the plan]
The proposal places Docker API integration, discovery, lifecycle and streaming in **Tier 2** (executable logic). Tier 2 has no runtime: ADR 0055 leaves the choice to P4-036 and the owner. A Docker extension that is a real extension package with executable logic therefore needs either a runtime decision or an explicit interim rule. ADR 0069 sets the interim rule, approved by the owner as interim hosting only, not containment.
:::

## Requirement map

Requirement ids use the proposal's section numbers so that review comments can cite them.

| Id | Proposal section | Summary |
|---|---|---|
| R2 | 2 | `sorite.docker`, first party, public contribution contracts only, lazy, no renderer dependency, no runtime bypass |
| R3 | 3 | Reusable Services tool window: trees, connections, icons and status, menus and toolbars, filter, inspection, streams, metrics, detail views; no Docker assumptions |
| R4 | 4 | Connections: Unix socket, named pipe, Docker Desktop, contexts, WSL, SSH, TLS; several at once; a connection is not assumed to share the workspace's target |
| R5.1 to R5.5 | 5 | Containers, images, Compose, volumes and networks, registries |
| R6 | 6 | Dockerfile and Compose intelligence through existing language and schema infrastructure |
| R7 | 7 | Run, task and debug integration; dev containers are a follow-up |
| R8 | 8 | Tier mapping (0 to 3), one package, Tier 3 avoided |
| R9 | 9 | Local, Remote, Web, Cloud with one contract; the browser never touches a socket |
| R10 | 10 | Security (eleven rules) |
| R11 | 11 | Performance (nine rules plus measurements) |
| R12 | 12 | Stages A to E |
| R13 | 13 | Coordination with P4-035, P4-036, P4-039 and the existing contracts |
| R14 | 14 | Acceptance criteria |
| R15 | 15 | Non-goals |

## Gap assessment

Assessed against `claude/project-thread-yyz7ay` at `294210a` (Phase 3 019 closed, Phase 3A complete) and the native frontend branch `claude/project-thread-i1tcbp` at `7ef1f72`. "Existing" means present in code with tests; file references are to that commit.

### Summary

```mermaid
flowchart LR
  subgraph have[Existing and reusable]
    E1[Manifest format 4, lifecycle, permissions, InstallId]
    E2[Presentation registry: views, status items, declarative tree pages]
    E3[Capabilities, commands, invalidations, access check]
    E4[Output channels, notifications, process supervision, redaction]
    E5[Toolchain service, tasks, run configurations, debugger, attach policy]
    E6[Compose JSON schema, YAML validation, Tier 1 adapters]
  end
  subgraph gap[Missing]
    G1[Executable extension logic: no runtime]
    G2[Services model: lazy trees, connections, details, streams, metrics]
    G3[Connection identity and privileged permission classes]
    G4[Provider-launched terminals, provider run-configuration types]
    G5[Manifest views, credential store, non-local targets]
    G6[Dockerfile grammar, Docker language server binding]
  end
  have --> plan[Stage A closes G2 to G4 generically]
  gap --> plan
```

### Detail

| Area | What exists | Gap for this proposal | Closed by |
|---|---|---|---|
| **Executable extension logic** (R2, R8 Tier 2) | Tiers in ADR 0055; format 4 rejects any `[runtime]` or entry point (`ide_extensions`); compiled-in providers bound by `[[contributes.capabilities]]` (the bundled language extensions and ADR 0042 ecosystem crates) | **No Tier 2 runtime.** The only way first-party logic runs today is a compiled-in provider, which cannot be installed or uninstalled as a package | ADR 0069 (interim hosting), P4-036 (runtime), DS-023 (move once a runtime is approved) |
| **Presentation contracts** (R3) | `ide_core::presentation` (PF-010): views with `Declarative { Tree, Table, List, Form, Text, Markdown }`, status items, activities, settings sections; `TreePage` pages with `next` cursor; bounds `MAX_ROWS` 500, `MAX_DEPTH` 8, `MAX_CELLS` 8, `MAX_ACTIONS` 4, 256 KiB; reserved ids | Only the tree kind is drawn, and only by the WebView. A page holds **the whole subtree**: no lazy expansion of one node, no stable node identity across refreshes, no incremental update (a refresh re-pulls the view), no per-node status, no filter input, no toolbar, no context menu beyond four row actions, no selection, no detail pane, no stream or metric kinds. `refresh_on` accepts only the closed `REFRESH_KINDS` list | ADR 0067, DS-002, DS-003; native drawing in the NF track |
| **Manifest views** (R2, R8 Tier 0) | `onView:` activation exists; views register only in process | `[[contributes.views]]` is still an unknown field (an error) in format 4 | P4-035 (planned), extended by DS-002 |
| **Native Services tool window** (R3) | Unified shell, tool windows, notification centre (UI-004 to UI-006); P4-038 amendment already reserves "a registered tool window for containers and services" | No generic declarative-view renderer in egui yet (NF-022 plans tree, list, table, form, status item, badge) | NF-022, then DS-002 adds the Services composition |
| **Connections** (R4) | `ExecutionTarget::{Local, Named}`, target states and epochs, the synthetic `TestTarget` (PF-006A); provider headers carry a target | No notion of a **connection** distinct from an execution target: no identity, stored configuration, state machine, per-connection grants or revocation | ADR 0068, DS-004 |
| **Permissions** (R10) | Manifest permissions with reasons, per-workspace native consent, epochs, `InstallId` and provenance (PF-013); `AccessClass` and `Privilege { Process, Network, UnreviewedWrite, DebuggerControl, Secret }` (`ide-contracts/src/wire/access.rs`) | Nothing separates **inspect, operate, destroy, execute** on a service; grants are per workspace root, not per connection; `process.launch:<tool>` for the `docker` program would grant unrestricted daemon access (root-equivalent with a rootful daemon) | ADR 0068, DS-004 |
| **Credentials** (R5.5, R10) | Owner-only `run-secrets.toml` (ADR 0063, crate `ide-private-file`); redaction and masking (PF-012) | The shared OS credential store is planned in Phase 3 036 and not built | Phase 3 036; DS-012 depends on it |
| **Process launching** (R10) | `ide-process` structured argv, no shell, supervision, Windows no-console fix; toolchain service resolves tools, never from the workspace | Docker CLI is not a known tool in `ide-toolchains` (no probe) | DS-007 (a probe as Tier 0 data) |
| **Logs and streams** (R3, R5.1) | Output channels (`ide_core::output`, PF-011): bounded per channel (2,000 lines, 512 KiB), at most 64 channels, pull by sequence, `Invalidation::Output` | Channels are core-owned; no provider-owned stream with backpressure, pause while hidden, or cancellation tied to the view | DS-003 (streams reuse the channel store) |
| **Metrics** (R3, R5.1) | `ide_core::metrics` measures Sorite's own process tree only | No metric series contract, no sampling that stops when hidden | DS-003, DS-017 |
| **Terminals** (R5.1) | `ide-terminal` PTY; `Ide::open_terminal_in(root)` runs **the user's shell in a trusted root** only | No terminal whose program comes from a provider (for example `docker exec -it`), authorised by a connection rather than a root | DS-005 |
| **Tasks and run configurations** (R7) | ADR 0063: every component is a task or a debug session; tasks come from language providers or custom commands; compounds with readiness; previews | No run-configuration **type** contributed by a non-language provider (Dockerfile, Compose service); no "before launch" dependency on an external resource | DS-005, DS-015 |
| **Debugging** (R7) | Multi-session debugger, loopback adapters and attach policy (ADR 0066) | Attach into a container needs path mapping and a forwarded port; the attach policy only covers local processes the person owns | DS-018 (needs an ADR 0066 amendment) |
| **Port forwarding** (R7) | Nothing | No forwarding primitive | DS-018 |
| **Compose semantics** (R5.3) | Compose JSON schema bundled and validated (`ide-schemas`, compose-spec, Apache-2.0) | No model of projects and services; must come from `docker compose config` (the proposal forbids a second interpreter) | DS-011 |
| **Dockerfile intelligence** (R6) | Tier 1 declared language servers (PF-014); schema completion and validation for YAML | No Dockerfile grammar or language; Docker's own `docker-language-server` (Apache-2.0; Dockerfile, Compose and Bake) is not bound | DS-014 |
| **Remote, Web, Cloud** (R9) | Contracts carry targets and relative paths; frontends never see absolute paths (ADR 0057); remote transport gated | Only `Local` exists; SSH, WSL and remote daemons need P4-039's decision; no web host exists | DS-019, DS-020 (contract proof only) |
| **Measurement** (R11) | Baseline harness and budgets (PF-001, performance budgets B-1 to B-5) | No Services or Docker scenarios | DS-001 (baseline), DS-021 |
| **Placement** (R13) | P4-038 plans "containers, development containers and multi-service execution" through a provider over the user's container CLI | Overlaps this proposal | Decision D6: P4-038 is re-scoped |

### What is deliberately not a gap

- **No new UI framework or WebView.** The Services window is declarative data drawn by first-party native components (ADR 0044, ADR 0055 decision 5). Tier 3 is not needed for any requirement in this proposal.
- **No Docker logic in the core.** Everything Docker-specific (API shapes, Compose, contexts, image layers) stays in the Docker package. The core gains only generic shapes that a second consumer (databases in P4-028, Kubernetes later, cloud resources) would also use.
- **No container runtime, orchestration or Kubernetes** (proposal section 15).

## Approach

1. **Contracts first, generically (Stage A).** Extend the presentation registry into a Services model (lazy resource trees, connections, details, streams, metrics) and add connection identity with service permission classes. Prove each shape with a synthetic provider in tests, as version control did with its synthetic provider.
2. **Docker as the first consumer (Stages B and C).** One package `sorite.docker`: a manifest with Tier 0 data and Tier 1 adapter declarations, plus one executable provider. Until a runtime is approved the provider is compiled in under the rules of ADR 0069.
3. **Engine access through the user's Docker CLI** (decision D3). The CLI already understands sockets, named pipes, Docker Desktop, contexts, SSH, TLS and credential helpers, and `docker compose` is the reference implementation of Compose. Every call uses a structured argument list and JSON output.
4. **Advanced and remote work after the remote decision (Stage D).** Remote connection kinds follow P4-039.
5. **Validation as its own stage (Stage E)**, then the move to the chosen runtime when the owner approves one (DS-023).

## Placement in the programme

The remaining roadmap keeps optional work late in Phase 4 so it cannot delay the critical path. This plan keeps that rule and attaches the stages to the packages they depend on.

```mermaid
flowchart LR
  A[Stage A: DS-001..006] --> P36[P4-036 runtime evaluation<br/>Services as a workload]
  P36 --> BC[Stages B and C: DS-007..016]
  BC --> P37[P4-037] --> P38[P4-038 re-scoped] --> P39[P4-039 remote decision]
  P39 --> DE[Stages D and E: DS-017..022] --> P40[P4-040 onward]
  R{{Owner approves a runtime}} -.-> DS23[DS-023 move to Tier 2]
```

Stage A sits after P4-035, or **before P4-028 when database tooling is approved**, so that databases build on the same foundations.


| Stage | Packages | Runs | Prerequisites | Checkpoint |
|---|---|---|---|---|
| A: foundations | DS-001 to DS-006 | **Immediately before P4-028 if the owner approves database tooling** (so databases build on Services and nothing is duplicated); otherwise after P4-035 and before P4-036 | NF-022 (declarative views drawn natively); manifest `[[contributes.services]]` waits for P4-035 and is delivered by DS-007 if Stage A runs first | DS-006 |
| B: management MVP | DS-007 to DS-010 | After P4-036 | Stage A approved; P4-035 | DS-010 |
| C: Compose and workflows | DS-011 to DS-016 | After DS-010 | Phase 3 036 shared credential store (DS-012); Phase 3 018 run configurations | DS-016 |
| D: advanced | DS-017 to DS-020 | After P4-039 | P4-039 decision for DS-019; P4-026 debugging maturity and an ADR 0066 amendment for DS-018 | (folded into DS-022) |
| E: validation | DS-021, DS-022 | Before P4-040 | Stages B to D (deferred packages listed) | DS-022 |
| Runtime move | DS-023 | When the owner approves a runtime | P4-036 decision | Its own review |

### The Docker work never blocks the critical path

Docker is optional Phase 4 work (P2). The owner required that it cannot indefinitely block the critical Phase 4 roadmap:

- While a DS checkpoint waits for the owner, Phase 4 packages that do not depend on the Docker work continue.
- A DS package whose prerequisite decision is still open when the queue reaches it (P4-039 for DS-019, a runtime for DS-023, the ADR 0066 amendment for DS-018) is deferred with a blocker note, and the queue continues. Deferred packages are listed at DS-022 and at P4-043.
- If Stages B to E are not finished when the rest of Phase 4 reaches P4-040, the remaining DS packages move behind P4-043 (with the owner's agreement at that checkpoint) rather than holding Phase 4H.
- Stage A runs before P4-028 only because databases would otherwise build a duplicate; if database tooling is not approved it does not move.

**Who works it.** The Phase 4 queue owner, who owns `ide-core` and the shared crates, works Stage A. Stages B to E change the Docker package and its crate; core changes they need go back to the queue owner. Native views follow the native frontend track's ownership rules.

**Interaction with running work.** Nothing in this plan changes Phase 3 or the native frontend queue. The approved amendments are applied to P4-028, P4-035, P4-036, P4-038, P4-039, P4-041 and P4-043 and to the master order in /next-impl/README.md.

**Alternative placement (not chosen).** Stage A could have run directly after Phase 3 039 as a parallel track. The owner approved the Phase 4 placement (D2).

## Decisions (approved 2026-12-11)

All nine were approved with the recommendation shown, subject to the amendments below.

| Id | Decision | Approved | Record |
|---|---|---|---|
| D1 | How the Docker provider runs before a Tier 2 runtime exists | **Interim compiled-in first-party provider** under the rules of ADR 0069, labelled as such, moved to the runtime by DS-023; also used as a P4-036 measurement workload | ADR 0069 |
| D2 | Where the work sits | **Phase 4, around P4-035 to P4-039**, as above | This page |
| D3 | How Sorite talks to the engine | **The user's Docker CLI** (structured arguments, JSON output, `docker events` for updates); a direct Engine API client only if Stage E measurements show the process cost matters, as a separate decision | Services spec |
| D4 | New permission classes and the connection model | Approve ADR 0068 (service connections, four service privileges, per-connection grants, revocation cancels) | ADR 0068 |
| D5 | Services presentation contracts | Approve ADR 0067 (minimum model, no Docker concepts) | ADR 0067 |
| D6 | Overlap with P4-038 | **Re-scope P4-038**: Docker and Compose management and multi-service run configurations move to this queue; P4-038 keeps development-container recognition and container execution targets as the follow-up the proposal names | P4-038 amendment |
| D7 | Dockerfile and Compose language support | Bind Docker's `docker-language-server` as a **Tier 1 adapter the user installs** (consistent with ADR 0055); add a Dockerfile grammar in the Docker crate after a licence and size review | DS-014 |
| D8 | Remote connection kinds | SSH contexts, WSL engines without Docker Desktop, and TCP with TLS wait for **P4-039's decision**; local socket, named pipe, Docker Desktop and local contexts ship in Stage B | ADR 0068 |
| D9 | Third-party engine providers | A third-party package may never receive engine access directly; it uses `sorite.docker`'s typed operations. A third-party engine provider (for example a Podman package) is possible only after the runtime and containment decisions and is consented as root-equivalent | ADR 0068 |

## Owner decision (2026-12-11)

The owner approved the plan and D1 to D9 with these amendments, recorded in full in ADRs 0067, 0068 and 0069 and in the [Services specification](../architecture/platform/services.md):

1. **Architecture.** ADRs 0067 to 0069 accepted with amendments; the interim compiled-in provider in its own crate behind public contracts; the Phase 4 placement and staged checkpoints; the Docker CLI as the initial transport; the re-scope of P4-038; the Docker language server and a Dockerfile grammar subject to the normal dependency, licensing and security review. Remote connections stay gated by P4-039. No executable extension runtime is selected or approved.
2. **Generic Services.** Reusable across Docker, databases and future providers without speculative abstractions; extend the existing presentation, command, output, notification, execution and permission infrastructure; reconcile P4-028 so there is no duplicate connection manager, resource tree, stream or permission system; no Docker terminology in Services; the native frontend draws bounded data with the unified UI components.
3. **Security.** Permissions follow actual effects and an operation may need several classes, including for privileged containers, host mounts, devices, host networking, Docker socket mounts and destructive Compose changes. Resolve and validate the effective endpoint before privileged operations; withdraw grants when an outside change to a context or setting changes it; nothing in the environment, CLI configuration, plugins or the workspace redirects an authorised operation; destructive confirmations are bound to the exact resources and operation and re-validated before execution; no unrestricted CLI, socket or pipe access for third parties; AI execution access off unless separately approved; grants never bypass trust or existing permissions.
4. **Provider boundary.** ADR 0069 is interim hosting, not containment; keep the contract-only boundary and supervised execution; the execution interface must be able to move to a brokered runtime without arbitrary process or engine access; keep DS-023 explicit and claim nothing undemonstrated; prefer an approved runtime if one exists before implementation.
5. **Cancellation and lifecycle.** Distinguish cancelling a local CLI process, cancelling a daemon operation and rolling back a completed action; promise none of them where Docker cannot guarantee it; report uncertain outcomes and reconcile with the daemon. Stopping a Sorite run configuration never stops or removes unrelated, independently created or previously running resources. Revocation immediately prevents new calls, cancels local work and invalidates sensitive cached data.
6. **Compose and credentials.** Docker Compose is the authoritative interpreter. Resolved configurations are cached against every input (files, overrides, environment files, profiles, included files, execution context), never with unredacted secrets. The shared credential store and Docker's credential helpers are reused; no new secrets subsystem. Logs, labels, image metadata, build output and inspect results are treated as potentially sensitive; redacting known secrets is distinguished from any guarantee about arbitrary application output.
7. **Performance.** Lazy activation, incremental updates, one shared event stream per active connection, bounded caches; global limits across connections, providers, operations, streams, metrics and pending jobs; coalesced event floods; no polling of hidden views; inactive resources released. Measure total consumption including subprocesses and attributable daemon-side overhead. Budgets stay advisory.
8. **Scope.** DS-001 to DS-023 and their checkpoints kept; remote development, Kubernetes, development containers and further engine providers separately scoped; the Docker work must not block the critical Phase 4 roadmap ([rules](#the-docker-work-never-blocks-the-critical-path)).

Approval of the plan and direction only: Phase 3 and the native frontend queue are not interrupted, and no Docker implementation starts before its prerequisites are met.

## Risks

| Risk | Mitigation |
|---|---|
| The interim compiled-in provider becomes permanent and the "reference extension" claim is never demonstrated | ADR 0069 boundary test (the crate may depend only on contract crates), DS-023 is queued, and acceptance criterion R14 "installed and unloaded through the standard lifecycle" is marked **not met** until DS-023 |
| CLI output changes between Docker versions | Minimum versions recorded; JSON formats only; fake CLI in the fast tier and the real engine in the extended tier |
| Process cost (one process per call) on Windows | Long-lived `docker events` per connection instead of polling; bounded concurrency; Stage E measures it (D3 leaves the API client as an option) |
| Root-equivalent daemon access granted casually | ADR 0068 separates inspect, operate, destroy and execute; consent text states the daemon's privilege; destructive actions confirm natively |
| Secrets in container environment, inspect output or build logs | Redaction by default (R5.1), the existing masking for output, no secret in shared files; tests with planted secrets |
| macOS and Windows engines not available in CI | Fake CLI on every platform; real engine on Linux CI; physical-machine rows recorded as pending, never claimed |

## Not in scope

Development containers, container execution targets for the IDE's own tools, Kubernetes, a bundled engine, a web host, and any runtime, signing or marketplace decision. These stay with P4-038 (re-scoped), P4-039 and their own approvals.
