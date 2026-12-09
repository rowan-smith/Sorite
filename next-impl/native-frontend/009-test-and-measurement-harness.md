# NF-009 — Test and measurement harness; budget instrumentation

**Task identifier:** NF-009. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Give every later package the means to test native views and to measure against the budgets by scope, on any machine.

## Relevant architectural context

The WebView frontend is covered by about 1,100 unit tests, integration tests in src-tauri and session-host, a browser accessibility audit, real-window scripts and a workload matrix. The experiment has kittest UI tests, external tools (xlatency, xready) for X11 and scripts/measure_c.py. Budgets are split into frontend overhead, core document cost, language services and complete workspace.

## Dependencies and prerequisites

NF-003, NF-004.

## Existing implementation to inspect or reuse

`experiments/native-frontend/host-egui/tests/ui.rs`, `experiments/native-frontend/xlatency`, `experiments/native-frontend/scripts/measure_c.py`, atspi_check.py; apps/desktop-web/scripts (workloads.py, compare.py, idle_cpu.py, memory_cycles.py, native_bench.py, selftest, window checks, package_dev_build.py); apps/desktop/src/perf_workloads.rs; docs/docs/development/native-benchmarks.md.

## Functional requirements

- UI test helpers over kittest for views built on `ide-workbench`: open a workspace fixture, drive keys and pointer, read the accessibility tree, compare scenes.
- Scene and picture snapshot tests with a tolerance, in both themes, stored and reviewed like code.
- Real-window checks for the native application on three systems, reusing the existing scripts' approach.
- External measurement on each platform: start-up readiness and key-to-pixels from outside the application (X11 exists; add Windows and macOS equivalents or state what cannot be done there).
- Instrumentation that reports memory by scope: frontend overhead, core documents, each language service, whole tree.
- The workload matrix of the WebView workbench re-pointed at the native binary, so both run the same workloads.
- A hardware kit: one command that runs the matrix on a developer's machine and writes a result file with every condition the specification lists (display resolution, scale, refresh rate, renderer, GPU and driver).
- Experimental development builds of the native application from CI, beside the WebView builds, unsigned and unpublished.

## Architectural and integration requirements

- Measurements never gate CI.
- Tools state their boundary; figures with different boundaries are never put in one comparison.

## Performance and resource requirements

- Every queue, cache, job and buffer has a stated bound and overload behaviour.
- Nothing runs or polls while a view is hidden or the feature is unused; a hidden view builds nothing (assert with the model's counters).
- The editor never waits synchronously on a workspace service; every service call is asynchronous with cancellation, a pending state and a timeout.
- Measurements are advisory, recorded with the full conditions the specification lists (display resolution, scale, refresh rate, renderer, workload, physical or virtual); no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust, per-root permissions, sharing rules and approvals stay enforced in the core; this package adds no path around them and keeps every prompt the WebView workbench has.
- Confirmations are first-party modal dialogs: worded by the asking code, Cancel by default, one at a time, refused in unattended runs.
- Untrusted input (file content, tool output, provider replies) is size-, depth- and time-bounded; fonts are never loaded from a workspace.
- No workspace-controlled code or configuration is executed without the execution permission.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI from this package on.
- Record which evidence comes from CI runners, virtual machines and physical machines; never claim a platform that was not exercised.
- Where physical hardware, a platform, assistive technology or a tester is unavailable, add a row to the pending verification table in the ledger and continue; do not block and do not claim.

## Exclusions and scope boundaries

- No general-purpose toolkit work: a widget the workbench needs is in scope; layout engines, styling systems and widget sets for their own sake are not. Stop and ask the owner if the package seems to need one.
- No change to the WebView workbench (`apps/desktop-web`) except fixes agreed with the Phase 3 owner; it stays the default, buildable and tested.
- No stand-alone feasibility investigation; a concrete blocker is investigated inside this package and reported.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- A deliberately broken view fails a UI test and a snapshot test.
- The kit runs end to end on the CI runners and on the development machine.

## Measurable acceptance criteria

- Both frontends run the same workload matrix from one command.
- A result file without its conditions is rejected by the tool.

## Required documentation and ADR updates

- docs/docs/development/native-benchmarks.md extended to the native application and the scopes.
- docs/docs/testing/ci-strategy.md: where native UI tests run.
- Ledger section for NF-009.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- External latency measurement on Wayland, Windows and macOS may not be possible in the same way; say so and use the closest boundary, labelled.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: testing, performance, ci-cd, visual-testing, cross-platform-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-009 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(009): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
