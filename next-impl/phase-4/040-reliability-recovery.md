# P4-040 — Reliability, recovery and failure isolation

**Task identifier:** P4-040. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Make Sorite dependable over long sessions: recover from crashes and failed services, migrate state safely, and stay consistent across windows.

## Relevant architectural context

Phase 4 spec 18. Recovery records, safe saves, process supervision and bounded transports exist (ADR 0010, 0012, 0013); Phase 4 adds stores, hosts and long-lived services that need the same guarantees.

## Dependencies and prerequisites

P4-001 to P4-037 as delivered.

## Existing implementation to inspect or reuse

Recovery and session locks; index store recovery; LSP and DAP restart logic; settings migration; multi-window handling.

## Functional requirements

- Crash recovery and unsaved-document recovery verified with every Phase 4 store present.
- Automatic, rate-limited recovery from language-server, analysis-host, debugger and extension failures, with a visible state and manual restart.
- Versioned migration for configuration and stores with backup and rollback.
- Graceful shutdown that completes or journals in-flight transactions.
- Multi-window consistency for settings, trust, index writers and toolchain installs.
- Actionable error reports with a copyable, redacted diagnostic bundle created only on request.

## Architectural and integration requirements

- Fault-injection hooks are test-only and compiled out of release builds.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No crash upload service.

## Required automated and manual tests

- Fault injection: kill at random points, low memory, slow and failing filesystem, full disk, network loss, malformed configuration, concurrent external edits, hostile workspace content.
- A multi-hour soak with scripted activity recording memory and handle counts.

## Measurable acceptance criteria

- No injected fault loses saved or recoverable unsaved text.
- The soak shows no unbounded growth in memory, handles or processes, with data in the ledger.

## Required documentation and ADR updates

- architecture/lifecycle.md.
- limitations.md.

## Known risks and limitations

- Some faults cannot be simulated on hosted runners; recorded as unverified.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: concurrency-testing, fuzz-testing, end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-040 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(040): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Finishes migrating the remaining subsystems to the ownership rule of ADR 0054 (PF-006 migrates three), and verifies journal recovery of interrupted mixed proposals (ADR 0058).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: recovery prompts through the shared modal; outcomes in the notification centre (U13).**

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). Include agent sessions in failure isolation and recovery: adapter, debuggee and Sorite crashes during an agent session leave no agent breakpoints and no agent-owned processes where the platform allows (record per platform), audit records survive or fail closed, and takeover after a crash reconciles state before transfer.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Reliability work includes the conversation store (corruption, full disk, retention), concurrent agent runs, restoration of contributed tabs and disabling Sorite AI under load.

## Amendment 2026-12-16: independent acceptance review (owner decisions D1 and RC-4)

Source: [Independent acceptance review](../../docs/docs/roadmap/phase-3-independent-review.md), owner decision 2026-12-16.

- **Mixed-workspace JS/TS tests (D1).** Extend `crates/ide-core/tests/acceptance_real.rs` with representative JavaScript/TypeScript test execution (Jest or Vitest) inside the mixed workspace, from a reviewed, pinned, offline-installable fixture. Do not duplicate every ecosystem-specific operation in that one test: the separate real per-ecosystem suites stay the evidence for detailed language functionality. The test keeps failing, not skipping, when a required tool is missing (`ACCEPTANCE_REAL_REQUIRED=1`).
- **Subsystem isolation findings register (RC-4).** Since the review, `no_subsystem_imports_another` checks every subsystem and `every_subsystem_is_checked` fails when a new `impl Subsystem` is not listed. Stateless tool-run helpers moved to the neutral `tool_runs` module. The remaining cross-subsystem references are shared vocabulary, each listed with a reason in `ALLOWED` (`crates/ide-core/tests/subsystems.rs`). This package resolves them, or records a reason to keep each:

| Id | From | To | Items | Today's reason | Proposed resolution |
|---|---|---|---|---|---|
| SI-1 | coverage | tasks | `RunId`, `RunState` | A coverage run is keyed by the task run the root started | Move run identity and state to a neutral runs module |
| SI-2 | coverage | test_explorer | `TestRunId`, `TestRunKind` | Coverage names the test run the root handed over | Same neutral module, or pass a plain value |
| SI-3 | dependencies | artifacts | `ArtifactId` | A dependency node can point at an artifact | Neutral identifiers module |
| SI-4 | profiling | tasks | `EnvOverride`, `RunId`, `RunState`, `TaskCommand`, `TaskConfig`, `TaskId` | A profile run is a task request value the root submits | Neutral task-request vocabulary module |
| SI-5 | resource_monitor | tasks | `RunId` | Attribution names the owning task run | SI-1's module |
| SI-6 | resource_monitor | terminals | `TerminalId` | Attribution names the owning terminal | Neutral identifiers module |
| SI-7 | test_explorer | tasks | `FinishedTests`, `RunId`, `RunState` | A test run is a task run; results come back as values | SI-4's module |

  **Acceptance:** `ALLOWED` is empty or each remaining entry has an owner-reviewed reason; the check still covers every subsystem; no behaviour change.

## Amendment 2026-12-18: P4-001 reconciliation

Carried from Phase 3: the subsystem-isolation allowances SI-1 to SI-7 move to neutral modules, and JS/TS tests join the mixed workspace (review D1, RC-4). The P4-001 corpus shows session memory is not returned after documents close (glibc keeps freed arenas; allocator work is P4H-006).

## Amendment 2026-12-23: verified hybrid intelligence

Integrate test-only differential harness per /docs/docs/architecture/adaptive-hybrid-intelligence.md: reviewed oracles, matched snapshots/contexts, capability-specific equivalence, incremental-vs-fresh, stale responses, cancellation and restart/failure regressions. Preserve unresolved disagreements, test no-start eligible native paths and safe fallback. Deterministic required correctness gates CI; performance advisory. No product shadow providers or reopened packages.

## Amendment 2026-12-23: launched application monitoring and profiler integration

Exercise P4-037A run identity/exit races, compound ownership, multi-view sampling leases, bounded history, stale target/attach rejection, stop/detach without terminating an attached target, cleanup on exit/cancel/revocation, and no idle sampler/collector. Test compatible existing-tool preference, storage migration/recovery, install lease conflicts and newer-language fallback/restore without duplicate provider. See resource-monitor.md and toolchains.md; don't reopen delivered packages.

## Amendment (P4-027 checkpoint, 2026-12-23)

- Inspections list each rustc finding twice (once per lib and test target) and clip long rows: deduplicate by rule, file and range across targets, and wrap or elide rows with the full text available.
- The Refactoring Preview tab runs under the dock's buttons when the dock is narrow: lay the tab strip out within the dock at every width (UI test at the narrowest dock).

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

Exercise the development pilot's same-dispatch parity, stale replies, cancellation/disconnect, queue pressure, malformed frames, version mismatch, client/IDE death, extension disable and recovery with no residual owner resources. Reuse existing lifecycle tests and deterministic protocol client; real Claude use is additional dogfooding evidence, not a CI dependency. See /docs/docs/architecture/platform/external-agent-dogfooding.md.

## Amendment 2026-12-24: unresolved intermittent failures (owner)

Source: ledger extension-management-validation.md#em-016-owner. Resolve, or record evidence for the owner on:

- `the_version_control_tool_window_stages_and_commits` timed out once on Windows (run 51578090424). **Explained and fixed 2026-12-26** (ledger /docs/docs/roadmap/phase-4-validation.md#p4-040-reviewed-plans): a product defect.
- `the_branch_selector_follows_the_repository` failed once on Windows (run 51850957076): the test's own `git checkout -b` was refused while Sorite may have been reading the repository. Git's message was not kept, so the cause is not known. A product cause is possible: someone's own Git command being refused because Sorite reads at that moment. The test now prints the message.
- `search_targets::results_follow_edits_and_file_changes` failed once on Linux (run 51521567528): folders reported again when watching starts count as changed files. **Fixed in 9f306117**: a product defect.
- The Linux WebView window check ended with status 1 at the close step once (push run on `bcf9c15`). Not investigated.

For every new failure: class it as product defect, harness race, environmental or unresolved; add a regression test that reproduces it; wait on observable readiness or completion, not sleeps; run the relevant concurrency tests under load with delayed and reordered events. Never weaken an assertion, raise a budget or extend a timeout to pass. Review the timing-dependent tests as a group.

## Amendment 2026-12-25: reliability evidence

Carry the six extended first-attempt failures in EM-016 as evidence, including the three genuine product defects. A successful rerun is not a fix. Use refusal reasons, process completion and workbench generations to diagnose the Windows Git failure; retain the frozen WebView boundary. Audit agent waits, approval-button readiness, citation/suggestion publication, semantic readiness, index recovery and adapter replacement for timing assumptions; exercise delayed/reordered/coalesced events, load, cancellation and shutdown. Record exact jobs, reproduction attempts and unresolved causes. Verify P4-034B shared document ownership, invalidation, wait and teardown regressions and same-workspace trial isolation. Fix relevant product defects before dependent work; independent authorised work may continue.

## Amendment 2026-12-25: questions during loading

A reference or definition question sent while the language server still loads the project fails after its 10 s limit with "the call ran past its time limit" ([ledger](/docs/docs/roadmap/phase-4-validation.md#persistent-cli)). Say that the server is loading and name `sorite.open_for_analysis` with `wait`. Do not raise the limit.

## Amendment 2026-12-25: agent, skill and capability management

Exercise P4-035A catalogue/source identity, edit/rename/delete, overlapping roots, stale selection, worker cancellation, late results, extension removal, workspace switch, AI disable and restore. Test registry and outward catalogue projection invalidations and conditional states; opening/closing views must not start or stop runs or adapters. Preserve the existing timing/failure classification and regression requirements.

## Amendment 2026-12-26: carried from AG-019 and AW-014 (owner)

Source: /docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner, /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.

- An HTTP request of an agent that is in flight when its session ends goes on today, and only its answer is withheld. Cancel it.
- Conversations and other stores: interrupted writes, damaged files, a full disk, and turning AI off while runs, saving and searching are busy.

## Progress

Done, with evidence in /docs/docs/roadmap/phase-4-validation.md#p4-040: interrupted saves, damaged stores, full disk, AI turned off under load, agent HTTP cancel, SI-1 to SI-7, settings of several windows, repeated findings, the question during loading, the narrow panel's tabs, buttons that grant something, long rows, problem report, copies before an upgrade, Jest in the mixed workspace, a killed MCP side, soak. Open: everything else in this file.
