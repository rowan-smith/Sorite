---
title: Testing and CI strategy
---

# Testing and CI strategy

Fast feedback on pushes, confidence before merge, and deeper verification when needed. Run only the tests justified by the change and its dependencies.

:::note[Accepted policy]

Performance assessment is advisory. No benchmark result, numerical threshold or benchmark job status may block CI, merges or releases. Functional correctness, security and build checks still apply.

:::

## Validation tiers

| Check | Branch push / draft PR | Ready PR | Main | Scheduled / requested |
|---|---|---|---|---|
| Format, lint, build, unit | Fast | Required as applicable | Smoke / affected | As needed |
| Integration | Fast subset | Affected full suites | Affected | Extended |
| End-to-end | — | Critical smoke flows | Smoke as needed | Comprehensive |
| Property-based | Bounded | Relevant | As needed | Extended |
| Fuzz / concurrency stress | — | Risk-based | — | Extended |
| Visual / accessibility | Targeted where practical | Relevant UI changes | As needed | Broader |
| Supported platforms | Primary | Affected platforms | Packaging checks if applicable | Broader |
| Security / dependency checks | Fast as available | Applicable required checks | As needed | Extended |
| Performance measurements | Optional advisory | Optional advisory | Optional advisory | Advisory |
| Documentation | Affected build | Build and relevant browser checks | Publish | As needed |

A dash means not routinely scheduled, not that a developer cannot run the check. Draft PRs normally receive fast validation only. Required checks must reflect the reviewed commit and applicable merge result; deduplicate only when equivalent evidence is available.

```mermaid
flowchart TD
  A[Branch push] --> B[Fast validation]
  B --> C[Ready pull request]
  C --> D[Integration and E2E smoke checks]
  D --> E{Required functional checks pass?}
  E -->|No| F[Fix and retest]
  F --> B
  E -->|Yes| G[Review and merge]
  G --> H[Main verification and publishing]
  I[Scheduled or requested] --> J[Extended verification]
  K[Pre-release performance assessment] --> L[Advisory findings for maintainer]
```

The performance assessment has no automated dependency on the publishing path.

## Select tests by impact

- Text and editor core: editing invariants, Unicode, undo, concurrency and cancellation.
- Language services: protocol contracts, stale responses, lifecycle and polyglot workspaces.
- UI and themes: rendering, keyboard access, contrast and responsive layout.
- Extensions and AI: permissions, isolation, invalid input and failure recovery.
- Documentation and website: production build, links, diagrams and affected browser interactions.
- Shared contracts, dependencies or toolchains: expand to all affected dependants. If impact is unclear, run broader checks.

## CI efficiency

Cancel superseded validation runs, deduplicate equivalent push and PR checks, bound job execution time, cache dependencies safely, and reuse compatible artifacts. Choose runner sizes based on actual workload. Keep untrusted PR builds isolated from deployment permissions.

:::warning[Required check selection]

A path-filtered workflow can be absent entirely. Do not configure it as an unconditional required status check. Required checks should always report a meaningful pass, fail or explicitly not-applicable result.

:::

## Release assessment

Before a release, prepare a concise assessment of representative startup, input latency, indexing, idle CPU and total process-tree memory where implemented. Record the baseline, environment, workload, results, limitations and material regressions. The maintainer reviews findings and decides whether to improve, defer or accept them. Benchmark failures and thresholds do not stop publishing automatically.

## CI tiers in this repository

`.github/workflows/ci.yml` runs on every trigger. Its first job, **Plan**, runs `tools/ci/selection.py`, which picks a tier from the event and the affected packages from the changed files. The last job, **CI result**, always runs. The plan publishes every job and platform leg it selected, and **CI result** fails when any of them was skipped, cancelled or never ran, or when any job failed; jobs the plan did not select are listed as not applicable (`tools/ci/ci_result.py`). Make **CI result** the only required check. The plan is shown in the run summary.

Two things run whatever the tier ([ADR 0064](../adr/0064-unsafe-rust-exception-policy.md)): the **Unsafe boundary check** on every push and pull request (`tools/ci/unsafe_check.py` plus the seeded lint cases), and, for any Rust change, Clippy on Windows and macOS as well as Linux, since code behind platform conditions is only linted there.

```mermaid
flowchart LR
  E[Event + changed files] --> P[Plan: selection.py]
  P --> U[Unsafe boundary check]
  P --> L[Rust Linux]
  P --> O[macOS / Windows]
  P --> R[Real toolchains]
  P --> N[.NET SDK 10 / 11]
  P --> D[Licences and advisories]
  P --> W[Docs build]
  P --> V[WebView candidate]
  U & L & O & R & N & D & W & V --> C{CI result}
```

| Event | Tier | What runs |
|---|---|---|
| Push to a branch | fast | Format; Clippy on affected packages on Linux, Windows and macOS; unsafe boundary check; unit tests and fast integration targets; docs build if docs changed; dependency audit if manifests changed |
| Draft PR from this repository | none | Nothing extra: branch pushes already validate the head commit. CI result passes as not applicable |
| Draft PR from a fork | fast | As a branch push |
| Ready PR (opened, synchronize, reopened, ready for review) and merge queue | deep | Every test target of the affected packages, on the merge result; desktop smoke launch; macOS and Windows build of all targets; dependency audit |
| Push to `main` | main | Fast tests on affected packages, desktop smoke launch. The docs workflow publishes the site |
| Weekly schedule, or manual run with `tier=extended` | extended | Everything: all packages, timing-sensitive suites repeated four times, full test suites on macOS and Windows, opt-in tests against real tools on Linux (rust-analyzer, csharp-ls, Pyright, lldb-dap, debugpy, netcoredbg), `dotnet_real` once per pinned .NET SDK (10 and 11), dependency audit, docs build |

A manual run can pick `fast`, `deep` or `extended`. It always covers every package.

### Real toolchains on Linux, in legs

The deep and extended tiers build and run the test programs in parts: unit tests and programs, then each half of the integration tests, then the examples in the documentation. Linked all at once, they filled the disk of a Linux runner. The packages are the same in each part, so nothing is compiled twice.

One window test starts a real build and waits for it. It runs by itself, right after the other window tests (`ALONE` in `tools/ci/selection.py`), with the same limits. Beside about 360 other tests it got too little of a Windows runner.

The opt-in tests against real tools run as eleven independent legs of **Real toolchains**, one per area: `fuzz`, `core`, `python`, `java`, `javascript`, `cpp`, `tests-coverage`, `dependencies-packages`, `profiling`, `debug-acceptance` and `webview-acceptance`. Each leg installs only the tools its tests use, keeps its own Rust cache, frees unused runner disk first and reports the disk at the end. The legs share one Rust cache, which the `core` leg saves; `fuzz` has its own (see [CI time](#ci-time)). Every leg is a required job of **CI result** (`REAL_TOOLCHAIN_SLICES` in `tools/ci/selection.py`), so a missing leg fails the run.

:::note Runner shutdowns are infrastructure failures
Until 2026-12-15 this was one job, and its hosted runner was shut down mid-run five times that day, during setup or the first steps. A shutdown is recorded as an infrastructure failure, never as passed tests. With legs, only the leg that was hit needs re-running (**Re-run failed jobs**).
:::

### Kernel cgroup limits (Linux, systemd)

The **Kernel cgroup limits (Linux, systemd)** job runs whenever `ide-process` is affected, and is part of **CI result**. It starts a systemd user manager for the runner account (`loginctl enable-linger`) and runs `crates/ide-process/tests/kernel_cgroup.rs` with `--include-ignored`, then the containment suites, so agent trees get their own delegated scope and the kernel enforces their memory, process and CPU limits ([ADR 0102](../adr/0102-agent-process-containment.md)). The tests fail if the session is missing rather than fall back. It runs straight from the runner's shell, whose open descriptors must be present and must not reach an agent tree (register entry E-07), then repeats the descriptor tests under real launchers (`bash` holding descriptors up to 4095, `setsid`, `nohup`, `env -i`, `systemd-run --scope`) and with `close_range` blocked by a seccomp filter (`ENOSYS`, `EPERM`), where a tree with inherited descriptors must be refused. Each test prints an `EVIDENCE` line that the job copies to the run summary. Elsewhere those tests are ignored; the fail-closed test runs in every tier.

### Real tools on macOS and Windows (manual)

The **Real tools (macOS / Windows, manual)** jobs run only in a manual run of `ci.yml` with `real_tools_other_os` ticked. One job per system and slice (`langs`, `java`, `javascript`, `cpp`, `tests-debug`) installs the same pinned tool versions where the platform has a package, through the shared action `.github/actions/real-tools` (also used by the native workflows job), runs every ecosystem's opt-in real-tool suites, and launches the desktop app on the runner's own display (review MV-3). It is not part of **CI result** and uses no secrets: a failure is evidence to record, not a gate. Debug adapters without a package for the platform are not attempted (netcoredbg on arm64 macOS, lldb-dap on Windows), and the job says so in its steps.

The **Dogfooding corpus (manual)** jobs run only in a manual run of `ci.yml` with `corpus` ticked, on Linux, macOS and Windows. Each builds `sorite-perf`, fetches the CI tier of the pinned corpus and runs it restricted (no language server or workspace program starts), uploading the JSON as an artifact. Not part of **CI result**; the figures are advisory evidence ([dogfooding corpus](../development/dogfooding.md)).

### Performance against the last milestone (weekly and manual)

The **Performance against the milestone (advisory)** job runs with the weekly schedule and in a manual run of `ci.yml` with `performance` ticked. It measures this commit and the last milestone in turns on one runner and uploads the raw figures and a report. Not part of **CI result**: a slower figure never fails it ([method and procedure](../development/benchmarking.md#milestones)).

### Compare the language tables with real runs

`python3 tools/docs/matrix_evidence.py linux=<log> macos=<log> windows=<log> …` reads the logs of finished jobs and says, for every cell of the [language tables](../roadmap/language-compatibility.md), on which systems its evidence tests passed, which tests are in no log, and which platforms are claimed without a pass. Use it after an extended run and a manual run with real tools, before a cell's platforms are changed. Fetch a log with `gh api repos/<owner>/<repository>/actions/jobs/<job>/logs`.

### WebView development builds (manual)

The **WebView dev build** and **Native dev build** jobs run after **CI result** passes, in a manual run of `ci.yml` with `dev_builds` ticked (at each checkpoint), or after a push whose head commit message ends with `[dev-build]` and that touched either desktop frontend. The branch's next push run waits until those builds finish. They build unsigned, experimental release archives of the WebView workbench for Linux x64, Windows x64 and macOS arm64 and x64, with a smoke test where the runner can run them. They are not part of **CI result**, use no secrets and publish nothing outside the run's artifacts. See [WebView development builds](../development/web-dev-builds.md).

### Native frontend tests, snapshots and measurements

The native frontend ([ADR 0044](../adr/0044-native-workbench-and-editor.md)) is tested where it runs:

| What | Where it runs | Tier |
|---|---|---|
| UI tests of the native app over `egui_kittest` (`apps/desktop/src/ui_tests.rs`, `editor_tests.rs`, the kit in `ui_kit.rs`) | Linux under Xvfb; macOS and Windows runners | Fast (Linux), deep and extended (all) |
| Editor scene snapshots (`crates/ide-editor-view/tests/snapshots.rs`) | All three systems | Fast |
| Editor picture snapshots, dark and light, 1 % tolerance | Linux only, where CI pins the fonts | Fast |
| Accessibility trees (AT-SPI, UI Automation, AX) and the X11 keyboard check | Linux, Windows, macOS runners; keyboard on Linux | Fast when the desktop app is affected |
| Measurement kit self-test | Linux | Fast when the desktop app is affected |
| Measurement kit run (`kit.py run`), uploaded as an artifact | Linux (app figures and workloads), macOS and Windows (app figures) | Extended; advisory, never a gate |
| Native development builds | Four targets, after **CI result** passes | Push touching the native app, or manual with `dev_builds` |

The kit's job fails only when the kit cannot run or writes a result without its conditions; its figures never fail CI. Snapshots are reviewed like code: after an intended change, run with `UPDATE_SNAPSHOTS=1`, look at the pictures and commit them. Every UI check of the kit (`assert_every_control_named`) and the snapshot comparison has a test proving that a deliberately broken view fails it. See [native benchmarks](../development/native-benchmarks.md#native-application-and-the-measurement-kit).

### Hosted AI providers

CI never calls a hosted model. Adapter tests use local fixture servers. To smoke-test a real provider, configure it in Sorite with your own key on your own machine and use the AI panel; do not add keys to the repository or to CI.

### How packages are selected

- A changed file belongs to the workspace member whose folder contains it. That package and everything that depends on it, through normal, dev, build or target-specific dependencies, are tested.
- A branch push is compared with the last commit of the branch whose push run passed, so commits whose runs were skipped, cancelled or failed are tested again. Without such a commit it is compared with the previous push.
- `Cargo.lock` selects the workspace members whose resolved dependencies changed (added, removed, new version or checksum, anywhere below them), and their dependants. `tools/ci/test-tiers.toml` selects the packages whose entries changed. Both still audit dependencies, and both select **every** package when the old and new versions cannot be compared.
- The CI tooling's own unit tests (`tools/ci/test_*.py`) select no package: the **Plan** job runs them.
- Root `Cargo.toml`, `rust-toolchain.toml`, `deny.toml`, workflows, the rest of `tools/ci/`, `extensions/` and any path the script does not recognise select **every** package.
- `docs/` selects the docs build only.
- `apps/desktop-web/` (the Phase 2.5 WebView candidate, a separate Cargo workspace) selects only the **WebView candidate (Linux)** job: type check, Vitest, production build, `cargo fmt`, Clippy and tests of its host. A change to `ide-core` or anything it depends on selects that job too, because the candidate runs on the real core.
- Root README, legal and contributor files, `next-impl/` and `.skills/` select nothing.
- If the changed files are unknown, for example on a new branch or after a force-push, every package is selected.

### Fast and deep tests

Tests are classified by **target**, not by name. Unit tests (`--lib --bins`) are always fast. Each integration test file (`tests/*.rs`) is listed as fast or deep in `tools/ci/test-tiers.toml`. Planning **fails** if a test file is missing from that list, so a new test cannot silently drop out of CI.

| Tier | Command per affected package |
|---|---|
| fast, main | `cargo test --locked -p <pkg> --lib --bins --test <each fast target>` |
| deep | `cargo test --locked -p <pkg> ...` (all targets, including doc tests) |
| extended | deep for every package, then each deep target 4 more times |

Deep targets today are `lsp_lifecycle` and `async_core`, which start many processes and depend on timing. `session` and `supervisor` are fast.

:::note[Equivalent evidence]

A branch push tests the head commit and a ready PR tests the merge result. These are different commits, so both run. A draft PR adds nothing, because it cannot be merged.

:::

### Efficiency and safety

- A run in progress is not cancelled by a newer push; only the newest waiting run of a branch is kept. Pull request updates cancel superseded runs.
- Every job has a timeout. Cargo uses `--locked`, and dependencies are cached by `Swatinem/rust-cache`.
- The workflow has read-only `contents` permission and uses no secrets, so fork PRs run untrusted code without credentials.
- `ci.yml` has no path filters, so CI result always reports. The docs PR workflow keeps its path filter and is not a required check.
- No job measures performance. Benchmarks stay manual and advisory.

:::warning[Branch protection]

Branch protection is not changed by this workflow. A maintainer should mark **CI result** as the required check, replacing the old per-job checks.

:::

### CI time

Measured on 300 runs from 12 to 16 December 2026, before the changes below.

- **Cold Rust caches were the main cost.** GitHub keeps 10 GB of caches per repository and evicts the least recently used. Each working branch saved about 10 GB of Rust caches (1.5 GB for **Rust (Linux)**, eleven Real toolchains legs, eight dev builds at 0.5 to 0.8 GB each), so **Rust (Linux)** often found no cache: 18 to 41 minutes cold against about 6 warm.
- **Cancelled runs saved nothing.** A cancelled job saves no cache, and pushes a few minutes apart cancelled most runs before the cold build finished, so the next run was cold again.
- **Dev builds after every push** added eight release builds, four of them on macOS runners. A free account runs at most 5 macOS jobs at once, and later runs waited up to 19 minutes in the queue.
- **Manual extended runs** (about 25 jobs each) were started often, and their jobs queued behind other branches' runs.

What the workflow does about it:

- Runs in progress finish and save their caches; only the newest waiting push run of a branch is kept.
- **Rust (Linux)**, **Rust (macOS/Windows)** and the **WebView candidate** jobs build tests with `line-tables-only` debug info (file and line in panics and backtraces are kept). The Real toolchains legs, which debug real programs, keep full debug info.
- When both the core and the window are tested, Linux does so in two jobs, **Rust (Linux)** and **Rust (Linux, window)** (`linux_parts` in `tools/ci/selection.py`), and Windows in **Rust (windows-latest)** and **Rust (windows-latest, window)** (`workspace_flags`). In one job the test programs were still being compiled when its time ended (January 2027: first on branch pushes, then in extended run 53266904607), and a cancelled job saves no cache, so the next one was as slow. Each test still runs once, with the same limits.
- The Real toolchains legs and the .NET SDK jobs share one Rust cache, which the `core` leg saves.
- Dev builds cache the Cargo registry only, and run at checkpoints or on request rather than after every push.

Checkpoint runs (19 December 2026). A green manual run with dev builds took about 64 minutes: about 40 of tests, then 24 of dev builds that waited for **CI result**. Each failure cost a re-run of the failed jobs (about 25 minutes for a Rust job on macOS or Windows) plus the dev builds again.

- Dev builds start with the tests instead of after **CI result**. Re-running only the failed jobs keeps dev builds that passed. Use the archives of a run whose **CI result** passed.
- In a manual run with dev builds, the preview reclamation measurement runs in the macOS (Apple Silicon) and Windows **Native dev build** jobs, on the release build they make anyway. The **Preview host** jobs used to build the workbench in release mode a second time, 15 to 20 minutes of a macOS and a Windows runner.
- **Native workflows** (manual, macOS and Windows) saves its Rust cache when a test fails too, so a failed run no longer leaves the next one cold (15 to 18 minutes of build).
- Re-run only the failed jobs (**Re-run failed jobs**, or `gh api -X POST repos/<owner>/<repo>/actions/runs/<run>/rerun-failed-jobs`), never the whole run.
- Lockfile and test-tier changes select only the packages they affect (see [How packages are selected](#how-packages-are-selected)). On the last 150 commits of the Phase 3 branch this cut the commits that tested every package from 53 to 33.

No test, assertion or tier changed. The real-toolchain, other-platform and performance coverage is the same; it runs when a manual or scheduled run asks for it.

#### Working practice for long-running work

- **Run the affected tests locally first.** `python3 tools/ci/selection.py plan --event push --ref refs/heads/<branch> --base origin/<branch> --head HEAD` prints what CI will select; `python3 tools/ci/selection.py test --tier fast --packages "<packages>"` runs the same commands as **Rust (Linux)**. Run a failing real-toolchain test locally with `cargo test -p <package> --test <name> -- --ignored` when the tool is installed.
- **Push in batches.** Commit as often as you like. Push when a task or a coherent slice is done and passes locally, or at least every 30 minutes so the work is safe. Not after every commit.
- **Extended runs at checkpoints.** Start a manual `extended` run for a checkpoint, for a change to code that drives real tools, or to confirm a fix to a failing extended job. Otherwise rely on the push run's fast tier and local runs. To check a single real-toolchain area, run it locally instead of a whole extended run.
- **Dev builds at checkpoints.** Tick `dev_builds` on the checkpoint's manual run, or end the message of the commit you push with `[dev-build]`.

### Limits

- Scheduled runs use the workflow on the default branch, so the weekly extended run starts once this workflow reaches `main`.
- macOS and Windows test suites run only in the extended tier until they have a passing history; ready PRs build all targets there.
- The rules are tested by `python3 -m unittest discover -s tools/ci`, which the Plan job runs first.
