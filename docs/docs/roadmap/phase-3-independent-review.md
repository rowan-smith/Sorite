---
title: Independent acceptance review of Phase 3, 3A, Unified UI and the native frontend
sidebar_label: Independent acceptance review
---

# Independent acceptance review: Phase 3, Phase 3A, Unified UI and the native frontend

:::info[Latest: focused review of the acceptance revision (2026-12-18)]

No blocker found in [the focused review of `6890acc9`](#final-sequence): the rename, the history rewrite, MV-3 and the archives hold up. One small required correction (FS-1) and one test-only fix (FS-2) remain. Phase 3 is then ready for the owner's final acceptance decision; this review does not grant it.

:::

The first review (2026-12-16) recommended:

:::danger[First review: do not grant final acceptance yet (superseded by the reviews below)]

No critical defect was found in product code. But two things block a final acceptance decision. First, the Phase 3 039 mixed-workspace acceptance test has **never passed in CI**. Second, **no single revision** carries both the Phase 3 and the native frontend work with green extended CI. Mandatory physical verification is also still open. Phase 3A and the Unified UI queue can stay accepted as already decided by the owner, with the corrections below. 039, NF-027, NF-028 and NF-029 stay open.

:::

This review was asked for by the owner on 2026-12-16 (decision 3 on the 039 report, then the full brief). It was done in a separate thread from the implementation queues. The workers' acceptance pages were treated as claims to check, not as conclusions. The review changed no product code. It merged, tagged and published nothing, and it switched no frontend.

## Focused review of the acceptance revision (2026-12-18) {#final-sequence}

This is step 9 of the owner's final Phase 3 sequence of 2026-12-17 (18:08Z). It reviews acceptance revision `6890acc9` on `claude/project-thread-yyz7ay`, its evidence commit `a394143f` (documentation only), and CI run [50169233574](https://github.com/rowan-smith/Sorite/actions/runs/50169233574). Each claim was checked against the repository, the CI job logs and the downloaded archives, not against the worker's summaries. Hardware stays deferred to FINAL-000 (ADR 0098) and Java debugging stays in P4-026 (D2); neither was re-reviewed.

**Recommendation: no blocker found.** The rename, the history rewrite, MV-3 and the archives hold up. One required correction (FS-1, the missing Documentation row in the acceptance trace) and one test-only patch (FS-2) are small and need no new CI cycle beyond the normal push run. After them, Phase 3 is ready for the owner's final acceptance decision. This review does not grant it.

Commit ids earlier on this page (for example `fdc47ac1`, `460bad61`, `18d34f33`) are from before the history rewrite. [The rewrite map](pathname:///evidence/history-rewrite-2026-12-17.txt) gives their new ids.

### What was checked {#final-sequence-checked}

| Item | How it was checked | Result |
|---|---|---|
| CI run 50169233574 | Job list of both attempts through the API | Attempt 1: every job passed except `Rust (windows-latest)` (one test, FS-2) and `Rust (macos-latest)` (cancelled, no runner); dev builds skipped because the result job failed. Attempt 2 reran those: all 47 jobs green on `6890acc9`, all eight dev builds included. |
| MV-3 matrix | Logs of the ten `Real tools (os, slice)` jobs and both `Native workflows` jobs, test by test | Every slice ran on `6890acc9` on both systems with no failures and no ignored tests: macOS/Windows `langs` 21/18, `tests-debug` 14/16, `cpp` 10/10, `java` 11/11, `javascript` 9/9, native workflows 8/8 (Rust, C#, Python, mixed workspace, Java, TypeScript, C++, SQL). Windows ran `csharp_ls_serves_the_solution` on its own as the owner approved, both `netcoredbg_*` tests, the lldb-dap tests with the pinned LLVM 22.1.8, and `predictions_match_the_compiled_program` (C/C++ ground truth). macOS named netcoredbg as unsupported (`TESTS_REAL_UNSUPPORTED=netcoredbg`, a notice, `--skip netcoredbg`), not a silent skip. The Windows differences are three Unix-only tests (A-2). Nothing was narrowed: unsupported (netcoredbg on arm64 macOS, UBSan with MSVC), deferred (Java debugging) and not implemented (SQL connections) cells are named. |
| Hard rename | `tools/ci/legacy_branding.py` and its tests; case-insensitive search of every tracked path and file; `git log -S` on the credential service; ADR 0097 #hard-rename, naming.md, backlog P2-6 | The check passes (and runs in CI's Plan job); its 3 tests pass; no tracked path has the old name. The remaining uses are in allowed historical records or in three tests that prove old ids are **not** aliases. The alias table (`aliases.rs`) and the one-time config copy are removed; no code deletes or rewrites the old settings folder. The credential service has been `dev.sorite` since it was introduced (036), so no stored secret is orphaned. naming.md gives the manual transition per OS. See A-3 for allow-list breadth. |
| History rewrite | Old head `25db74b9` fetched from the backup bundle; every pair in the map compared object by object | 1026 of 1026 old commits are mapped, none missing or extra. For every pair: same tree, parents mapped to the mapped parents, same author date, **byte-identical message**. The old head maps to `c079b37e`, an ancestor of `a394143f`. All 1029 commits in `main..a394143f` have author and committer Rono (36 commits authored "Claude" before the rewrite, including the FU-2 merges, are now Rono). `main` is unchanged at `77b2f939`. The pre-rewrite messages held no AI trailers, so none needed removing; merge subjects still name the historical `claude/project-thread-*` branches, which are branch names, not attribution. |
| Attempt-1 failure | Windows job log; the patch `/mnt/project-files/nf/vcs-stage-test-settle.patch`; local run | See FS-2. |
| Archives | All eight artifacts downloaded from the run | `sha256sum -c` passes, `devarchive.py verify-dir` reports ok, and `BUILD-INFO.json` names commit `6890acc9d211…`, `signed: false`, "unsigned and not a release", smoke test passed, for all eight. No file name and no file content (binaries included) contains the old name. Locally: `sorite-native --version` printed `Sorite 0.1.0 · Development build · 6890acc9d`; the native build ran under Xvfb for 15 s until stopped (after installing `libxkbcommon-x11-0`, A-6). `sorite-preview-host` is beside it. The WebView build was not launched here (no WebKitGTK on this VM); the CI smoke test covers it. |
| Product documentation | `npm run build` (`onBrokenLinks: 'throw'`); screenshot references; `tools/docs/reference.py --check`; pages against the MV-3 matrix | The site builds. 45 native screenshots under `docs/static/img/docs/`, all referenced, no reference missing. The reference pages match the data the app writes (check passes, also in CI). Language pages state the platform limits the matrix records (netcoredbg on macOS, UBSan with MSVC, LLDB 22 for Rust on Windows, Java debugging in P4-026). AGENTS.md, the documentation skill and the Phase 4, 4H and 5 plans point at the standing requirement. Findings FS-1, A-5. |

### Findings {#final-sequence-findings}

**FS-1, required correction: the acceptance trace has no Documentation row.** `development/product-documentation.md` (Checks before acceptance) requires the phase's acceptance trace to have a Documentation row listing the pages written or updated and how they were verified. `phase-3-acceptance.md` has none; it mentions "the documentation pass" only in the reconciled-revision row. Add the row: the guides, language, getting-started and reference pages; the screenshot harness and its 45 pictures; the site build, `reference.py --check` and `legacy_branding.py` in CI; and the gaps in A-5.

**FS-2, test-only fix to fold in: the Windows Version Control test race.** Attempt 1 failed in `app::ui_tests::shell::the_version_control_tool_window_stages_and_commits` (`shell_tests.rs:1723`, "No nodes found matching … label: Stage") on Windows only; the rerun of the same job passed without a change, so the failure is intermittent. The root cause in the patch is consistent with the code: the "Refreshing the status…" note moves the rows between finding the row and the secondary click, so no menu opens. The patch waits for `!refreshing` (a real field, `ide-core/src/vcs.rs`) and then for the menu, and keeps every assertion, including that the file ends up staged. It applies cleanly to `6890acc9`. With the patch applied, the test passed 11 of 11 runs here (Linux; the race was seen only on Windows, so this shows the patch does not break the test, not that it cures the race). The product behaviour behind it (the list moving under the pointer) is recorded in `limitations.md`, which is the right place.

**Advisory.**

- **A-1, matrix links.** Most cells link runs on earlier, pre-rename revisions (R4 to R10, with pre-rewrite hashes). The outcome line says R11 re-ran everything on `6890acc9`, and the logs confirm it. Adding "re-run in full on `6890acc9` ([R11])" to the matrix key would make each cell point at the acceptance revision.
- **A-2, Unix-only tests on Windows.** `nested_global_json_is_resolved_by_the_dotnet_that_runs` and `builds_use_the_dotnet_that_runs_in_a_terminal` are `#[cfg(unix)]`, and `real_installs_from_the_bundled_catalogue` runs only on macOS in that job (Linux runs it in `core`). None is a matrix cell, but #mv-3-limits could name them so the Windows count difference is explained.
- **A-3, allow-list breadth.** `legacy_branding.py` allows whole folders (`docs/docs/adr/`, `docs/audits/`, `experiments/`) and whole files. A new ADR or a live instruction in an allowed file can use the old name unseen: backlog **P1-7** (open) still says `cargo test -p axiom-desktop acceptance`, and its status predates MV-3. Correct P1-7, and consider allowing ADRs by number up to 0098 instead of the folder.
- **A-4, stale sentence.** The older #archives text still says "The internal binary name stays `axiom` until the branding cleanup (backlog P2-6)". Mark it as superseded by the rename.
- **A-5, screenshot coverage.** 31 of the 38 pictured states are dark only (light and dark exist for 7). Five guide pages have no picture (Artifacts, Project tool window, Setup and capabilities, Toolbar, Welcome and projects), and coverage, pull requests and a profiling run are not pictured because their tools were not available to the harness. The requirement asks for light and dark "where useful", so this is not a gap against it; list these for the Phase 4 documentation pass.
- **A-6, missing system library.** On a Linux host without `libxkbcommon-x11`, the native build prints a raw Rust panic before its own clear message ("a system graphics library is missing…"). Suppress the panic text or catch the failure earlier (Phase 4H, packaging).

## Owner decision (2026-12-16) {#owner-decision}

The owner accepted this report and its findings on 2026-12-16 (16:56Z). Phase 3 and the native frontend are **not** finally accepted. Phase 3A and Unified UI stay accepted, with the corrections below.

| Decision | What it says |
|---|---|
| D1, six ecosystems (MV-1) | Separate real per-ecosystem suites are valid 039 evidence for language-specific functionality, alongside the mixed-workspace test. Mandatory real-tool suites must fail when a required tool is missing: no silent skips. The mixed test stays as evidence of shared ownership, trust, service isolation, representative language functionality, resource attribution and cleanup. Representative JS/TS test execution in the mixed workspace goes to P4-040. |
| D2, Java debugging (MV-2) | Real Java debugging and stepped Java prediction are an **approved deferral to P4-026**. Matrices, ledgers and acceptance claims are corrected to say so. P4-026 investigates newer upstream adapters, reviewed pinned source builds or alternative adapters with verified containment. Network isolation, adapter authentication and debugger security are not weakened. |
| D3, native real-tool workflows (MV-8) | Representative real Java, JS/TS and C/C++ workflows in the native frontend are required before NF-029 closes: project opening, diagnostics, completion, build and tests, and debugging where supported. They reuse the existing fixtures and native acceptance harness. Linux CI is enough for these; physical platforms stay separate. Java debugging keeps its exception. |
| Corrections | Resolve CB-1, CB-2 and RC-1 to RC-4. The core reports CB-1 and RC-1 fixed with strict mixed-workspace checking and green extended run 49815167811; the follow-up review verifies that evidence. Add strict tool enforcement to `tests_real` and audit the other mandatory real suites. Correct the claims on Java debugging, platform accessibility trees, Linux Secret Service and UI inventory coverage. Extend ADR 0054 isolation checks to every subsystem, with explicit justified allowances, so that no new subsystem escapes the check; small fixes now, larger restructuring in P4-040 with a findings register. |
| Integration (CB-2) | Reconcile the core and native branches into one acceptance revision on `yyz7ay`, keeping all accepted work (including the ADR 0095 and 0096 slices and the native embedded formatting). Review conflicts and dependency changes explicitly. No merge into `main`. Run full extended CI and all eight dev builds on that revision, and point both acceptance traces at it. |
| Outstanding verification | The owner-run kit and every hardware, accessibility, input-method, real-window and cross-platform check stay mandatory. Added: Linux Secret Service with a real service in an isolated session (MV-9); real-tool workflows on macOS and Windows (MV-3); Intel macOS execution on compatible hardware or Rosetta, with the distinction recorded (MV-5). Approved deferrals and performance investigations are kept. |
| Close-out | This reviewer does a focused follow-up review of the reconciled revision and the corrective work. 039, NF-027, NF-028 and NF-029 stay open until their requirements are met. No Phase 4, frontend switch, merge into `main`, tag or publication without separate approval. |

## Owner decision on the follow-up (2026-12-17) {#follow-up-decision}

The owner accepted the follow-up review and the corrective work. **`18d34f33` is the authoritative reconciled engineering acceptance baseline**, supported by extended run 49898027119 and its eight development builds.

| Item | Decision |
|---|---|
| FU-1 | Resolved by `593f02e0` (native trace points at `18d34f33` and run 49898027119), integrated into `yyz7ay` in `beb9a5bf` |
| FU-2 | No history rewrite; existing hashes and evidence are kept. Every future commit and merge uses the Rono identity. Superseded on 2026-12-17 by a one-time owner-authorised rewrite: see the [acceptance trace](./phase-3-acceptance.md#history-rewrite) |
| MV-3, MV-4, MV-5 | Required. The owner's later message the same day defers every mandatory owner-run and hardware check to **the end of Phase 5** (not waived), and makes the native workbench the default with the WebView build as the browser and cloud version. Consolidated list: [remaining manual verification](../testing/remaining-verification.md) |
| MV-6 | Independent binary reproducibility deferred to P4H-012 |
| MV-7 | Outstanding advisory performance measurements deferred to the existing Phase 4H packages; hardware verification is not waived |
| Unchanged | Java debugging exception (P4-026) and all earlier approved deferrals. No further feature work on the baseline. No Phase 4 start, merge into `main` or public release without separate approval |

## Follow-up review of the reconciled revision (2026-12-16) {#follow-up}

**Result: the corrective work is accepted. `18d34f33` is a valid single acceptance revision for the engineering evidence.** Final acceptance of Phase 3 and the native frontend still waits on the mandatory physical and cross-platform verification below, as the owner decided. 039, NF-027, NF-028 and NF-029 stay open.

Reviewed: `claude/project-thread-yyz7ay` at `18d34f33` (the trace commit `a06a724a` adds docs only), extended run [49898027119](https://github.com/rowan-smith/Sorite/actions/runs/49898027119), attempt 3.

| Finding | Status | What was checked |
|---|---|---|
| CB-1 mixed test never green in CI | **Resolved** | `one_mixed_multi_root_workspace_works_end_to_end` passed in the tests-coverage job of 49898027119 with `ACCEPTANCE_REAL_REQUIRED=1`. Run 49815167811 had already shown every leg running, the TypeScript server included |
| CB-2 no integrated revision | **Resolved** | `i1tcbp` head `2afd8843` and every earlier `yyz7ay` commit checked (`aba9bf18`, `307afb05`, `952d797b`, `61ab943a`, `4df928c5`) are ancestors of `18d34f33`. The only conflicts were in the merges `3d548902` (two P4H task files, both amendments kept; CI workflow; `analysis.rs`) and `460bad61` (CI workflow). Their recorded dependency review matches. Every file that still differs from the `i1tcbp` head is a later core correction |
| RC-1 fixture identity | **Resolved** | `acceptance_real.rs` sets `user.name` and `user.email` in the nested repository's own config. Production Git code is unchanged |
| RC-2 silent skips | **Resolved** | `TESTS_REAL_REQUIRED=1` is set and asserted in `tests_real`. The audit found silent debug and Gradle legs, which are now required. The other real suites have no skip path: a missing tool fails them. A source sweep of all 22 `*_real.rs` files found no early return guarded by a tool check |
| RC-3 overstated claims | **Resolved in the Phase 3 trace, matrix and ledger**; one native item open (FU-1) | 019 now says five ecosystems; the Java matrix cell names P4-026. The native trace separates the in-process name check from the platform-tree check, and inventory states are labelled as declared |
| RC-4 subsystem isolation | **Resolved** | `no_subsystem_imports_another` covers all 23 subsystems. `every_subsystem_is_checked` fails on any unlisted `impl Subsystem`. Seven allowances are listed with reasons, and an unused one fails. Cross-references left in `hosting.rs` and `credentials.rs` are inside `impl Ide` (the composition root), which is allowed. Re-run here: `subsystems` 5 passed. Restructuring SI-1 to SI-7 is in P4-040 |
| D1 | **Recorded** | Acceptance trace and P4-040 (mixed-workspace JS/TS tests) |
| D2 / MV-2 | **Recorded** | Approved deferral to P4-026 in the trace, ledger, matrix and P4-026. Containment requirements are unchanged |
| D3 / MV-8 | **Met on Linux CI** | `acceptance_tools::{java,typescript,cpp}_through_the_desktop_app` passed in the debug-acceptance job. They cover opening the project, diagnostics, completion, build and tests, and debugging for TypeScript and C++. Java does not debug, per D2 |
| MV-9 Linux Secret Service | **Met on Linux CI** | `the_system_store_keeps_reads_and_deletes_a_secret` passed against gnome-keyring with `SYSTEM_STORE_REQUIRED=1` |
| CI | **Green** | 35 of 36 jobs succeeded; the manual real-tools matrix was skipped, as designed. Attempt 1 failures were infrastructure only: Docker Hub 401 on the licence job's image pull, Maven Central 429 on the java leg, and two cancelled macOS jobs. Attempt 2 cancelled one macOS dev build. No test was changed between attempts |
| Dev archives | **Sampled** | The Windows native archive was downloaded and checked here: SHA-256 matches, `verify-dir` ok, `BUILD-INFO.json` commit `18d34f33`, unsigned, "not a release". The Phase 3 trace records all eight |

**Still required (unchanged by this follow-up):** MV-3 (real tools on macOS and Windows), MV-4 (owner-run kit, PV and UV rows), MV-5 (`x86_64-apple-darwin` run on Intel or Rosetta), MV-6 (binary reproducibility), MV-7 (unmeasured 039 metrics, now in P4H). The Phase 3 trace lists each as outstanding.

### New items from the follow-up

| Id | Class | Finding | Action |
|---|---|---|---|
| FU-1 | Required correction (small, native queue) | The native acceptance trace still says the D3 workflows are "open until a green Linux CI run on the reconciled revision". It does not cite `18d34f33` or run 49898027119, although the owner asked for both traces to reference them | Point the native trace and ledger at `18d34f33` and 49898027119. Mark D3 as met on Linux CI |
| FU-2 | Advisory (owner) | The merge commits `460bad61` and `18d34f33`, and several older `i1tcbp` merges, are authored as `Claude <noreply@anthropic.com>`. The owner's standing rule is the Rono identity with no Claude attribution | Use the Rono identity for future merges. Rewriting published history needs the owner's approval, so nothing was changed |

## Scope and method

| Item | Value |
|---|---|
| Phase 3 and 3A revision | `claude/project-thread-yyz7ay` at `aba9bf18` |
| Native frontend and Unified UI revision | `claude/project-thread-i1tcbp` at `d02663d6` |
| Requirements read | [Phase 3](./phase-3.md), [Phase 3A](./phase-3a.md), the [native frontend migration](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-i1tcbp/docs/docs/roadmap/native-frontend-migration.md), [Unified UI](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-i1tcbp/docs/docs/roadmap/unified-ui.md), the accepted ADRs they cite |
| Claims checked | [Phase 3 acceptance trace](./phase-3-acceptance.md), [native frontend acceptance trace](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-i1tcbp/docs/docs/roadmap/native-frontend-acceptance.md), the four validation ledgers, the [language matrix](./language-compatibility.md) data files |
| CI evidence read | Runs 49798933166 (failed), 49787961323 (green 039 extended), 49784076516 (green native extended): job lists and the logs of the jobs named below |
| Re-run here | The 039 mixed-workspace test (see [below](#mixed-local)); sampled core suites (see [re-runs](#reruns)). Linux x86_64 cloud container, 4 vCPU, no .NET SDK, no clangd, no rust-analyzer component |

**Limits of this review.** It sampled code and evidence. It did not re-execute every package's suites. Where a row below says "ledger evidence, not re-run", the review read the evidence and found nothing against it, but did not reproduce it. No result here comes from a physical machine.

## Findings register {#findings}

Classes, as the owner asked: **Critical blocker** (an acceptance decision cannot be made correctly until fixed), **Required correction**, **Missing verification**, **Approved deferral** (checked that it is recorded), **Advisory**.

### Critical blockers

| Id | Finding | Evidence | Required action |
|---|---|---|---|
| CB-1 | **The 039 mixed-workspace acceptance test has never passed in CI.** It was added in `3eaca9a6`, after the green run 49787961323 on `2bbe6e47`; that commit's workflow has no `acceptance_real` step. Its only CI run, 49798933166 on `acbbc662`, failed at `acceptance_real.rs:738`: `fatal: empty ident name ... not allowed`. The acceptance trace says the test "runs in CI", which is true only of the workflow file. | `git show 2bbe6e47:.github/workflows/ci.yml` has no `acceptance_real`; job 153425848649 log | Fix the fixture (RC-1), require the tools (RC-2), and get a green run on the reconciled revision (CB-2) |
| CB-2 | **No integrated acceptance revision.** `yyz7ay` and `i1tcbp` are 21 and 359 commits apart (merge base `0ccb8453`). The green Phase 3 run is on `2bbe6e47` and the green native run on `e7c48bb7`. Neither has the other's latest work. The native archive built from `yyz7ay` predates the native 038 work and prints the old `axiom 0.1.0` line. `yyz7ay` also carries owner-approved Phase 4 P4-023 work (ADR 0095/0096 slices) on top of the 039 checkpoint, so its head is not a Phase 3-only revision. | `git rev-list --left-right --count`; acceptance trace, [development archives](./phase-3-acceptance.md#archives) | Name one reconciled revision with both queues' work. Run extended CI with dev builds on it. Re-point the 039 and NF-029 traces to it. Say which post-039 commits it includes. |

### Required corrections

| Id | Finding | Evidence | Required action |
|---|---|---|---|
| RC-1 | **Fixture defect confirmed: Git identity.** The test's own `git()` helper passes `-c user.name=t -c user.email=...`. The commit made through the IDE (`git.commit` on the nested repository) gets no identity, so it uses the machine's. On the runner the name is empty, so git refuses. Production Git code sets no identity (`grep` for `user.name`/`GIT_AUTHOR` in `extensions/version-control/git` and `ide-vcs` finds nothing), which is correct. Locally the test passes because the account has a name. | CI log above; local run with `GIT_CONFIG_GLOBAL=/dev/null` passed (account name `root`) | Write a synthetic identity into each fixture repository's own config (`git config user.name/user.email` in `mono`, `native` and the worktree) before the IDE commits. Leave the assertions and production identity handling unchanged, as the owner asked. |
| RC-2 | **Real-tool suites can pass with legs silently skipped.** CI runs `acceptance_real` without `ACCEPTANCE_REAL_REQUIRED=1`. Locally it reported `ok` with the .NET leg and the rust-analyzer leg skipped. The skip summary is printed only when the test succeeds, so a failing run loses the record of what ran. `tests_real` (026) skips .NET, pytest, Maven, Node and CMake with an `eprintln!` and has no required switch at all. | `ci.yml` step "One mixed multi-root workspace end to end"; `tests_real.rs:381-1017`; [local run](#mixed-local) | Set `ACCEPTANCE_REAL_REQUIRED=1` in CI. Add a required switch to `tests_real` and set it. Print the summary on failure too (for example from a drop guard). |
| RC-3 | **Overstated evidence in the traces.** (a) 019 says "Real sessions in six ecosystems". Java only checks that java-debug 0.53.1 is refused. Its claim that Java "debugs fully with a newer plugin" was never exercised: Maven Central's newest release is still 0.53.1 (November 2024). (b) The mixed test is described as running in CI (CB-1). (c) The test comment says four repositories; the trace and the local run say five. (d) The native trace says every control is named, with "AT-SPI, UIA and AX tree checks in CI". The platform-tree script checks only the editor's text node. "Every control named" is an in-process AccessKit assertion (`assert_every_control_named`). (e) The secrets row says the OS store is "Verified on CI runners". `system_store` is required on Windows and macOS, but on Linux it reports "environment unavailable": the Secret Service path has never run. | `java_real.rs:769-806`; `maven-metadata.xml` (latest 0.53.1); `a11y_tree_check.py` docstring; `system_store.rs:13-37` | Correct the wording in the 039 trace, the 019 ledger row, the language matrix's Java debugging cell and the native trace. Record each item under [missing verification](#missing). |
| RC-4 | **Subsystem isolation (ADR 0054) is enforced for 5 of 23 subsystems.** `no_subsystem_imports_another` lists tasks, terminals, artifacts, analysis and vcs. The 18 subsystems added since PF-006 are not checked, and several name each other's modules: hosting uses `crate::vcs::ops` and `crate::credentials`, `test_explorer` uses `crate::tasks` and `crate::debug`, coverage uses `test_explorer`, profiling uses dependencies, and credentials and `run_configs` use each other. Some of this may be shared types rather than reaching another subsystem's state. That has not been decided anywhere. | `crates/ide-core/tests/subsystems.rs:252-290`; `ide-fields.txt` grew from 75 (PF-016) to 92 entries | Add every subsystem to the check. Where a type is shared on purpose, move it to a neutral module or list the allowance with a reason. Put the result in P4-040's scope. |

### Missing verification {#missing}

All of these are mandatory under the Phase 3 039 text, the native migration specification or an owner decision, unless the owner disposes of them.

| Id | What is not verified | State | Proposed route |
|---|---|---|---|
| MV-1 | **Six ecosystems in one workspace** (see [reconciliation](#six)). In the mixed test, JS/TS is discovered only: no tests, no language service. C#, Java and C++ language services are not started. Gradle is absent. Debugging, prediction, artifacts, dependencies, package operations, profiling, coverage and AI are not exercised in that workspace. | Covered per ecosystem by separate real suites on Linux CI | Either extend the mixed test with the missing legs, or have the owner accept the separate suites explicitly as the 039 evidence for those cells |
| MV-2 | **Java debugging and stepped Java prediction.** There has been no real Java debug session in Phase 3. The refusal of 0.53.1 is correct under the 019 amendment, and no upstream release has the token handshake yet. | P4-026 lists confirming a newer release | Owner decision: record this as an explicit deferral of the 039 cell. Upstream may not move, so also name a fallback, for example a pinned source build with loopback binding, or a host-side guard |
| MV-3 | **Real tools on macOS and Windows.** Every real-tool suite runs on Linux only. macOS and Windows run fixture suites. | Recorded in the trace | Owner-run kit or added CI legs |
| MV-4 | **Physical machines and assistive technology.** Owner-run kit: 28 checks, none run. PV-1 to PV-15 and UV-1 to UV-6 are open. Also open: the Windows console P0 fix on a physical machine, keychain, DPAPI and Secret Service unlock flows, a real Wayland session, and hardware performance (PV-2, PV-7). | Open, correctly labelled as pending | Owner-run kit, as decided on 2026-12-16 |
| MV-5 | **`x86_64-apple-darwin` builds have never run.** They are built on an arm64 runner and the version check is skipped there. | Recorded in the archives table | Run on an Intel Mac or under Rosetta in CI |
| MV-6 | **Independent binary reproducibility.** Only archive reproducibility is verified. | Recorded | Two independent builds of the reconciled revision, compared |
| MV-7 | **039 advisory metrics not measured.** Not measured: cold start with the page cache dropped, six-language activation, watcher, search and Git costs, cache cleanup, and profiler and monitor overhead beyond 030. The native workbench has no 2.5H-comparable baseline. | Listed as not measured | P4H-001/004/007/012, as the owner decided for attribution |
| MV-8 | **Native UI with the real tools of Java, JS/TS and C/C++.** `acceptance_tests.rs` drives Rust, .NET, Python and a mixed Rust/Python/.NET workspace through the native app. The other three ecosystems reach the native UI through fixtures only. | Not listed in the native trace | Add native acceptance legs, or record it as a known gap for NF-029 |
| MV-9 | **Linux Secret Service backend.** It has never run (RC-3e). | Not listed | A CI leg with `gnome-keyring` under `dbus-run-session`, or the kit |

### Approved deferrals (checked as recorded)

Each was found in a ledger or ADR with the owner's decision. None was found waived without a decision.

| Deferral | Recorded in |
|---|---|
| Linux perf on the development VM accepted as functional verification only; hardware counters and physical performance not waived | Owner decision 2026-12-16 (039 report, decision 1); to record in the ledger |
| P2-8 macOS IPC fuzz timeout moved to P4H-014, status unresolved, timeout and assertions unchanged | Same decision, item 2 |
| Startup, resident-memory and binary-size attribution to P4H-001, P4H-004, P4H-007, P4H-012 | Same decision, Performance |
| Hot reload; Java and Node attach; browser debugging to P4-026 | [019 decisions](./phase-3-validation.md), ADR 0066 |
| Allocation, GC, threads and native memory profiling to P4-025; minimap and custom toolbar to P4-023 | [037 deferrals](./phase-3-validation.md#037-deferrals) |
| OAuth, review submission and the D3 and D4 hosted Git follow-ups to Phase 4 | ADR 0094 |
| Production AI adapters need an approved out-of-process host | ADRs 0092 and 0093 |
| Extension web panels refused on Windows and macOS until containment passes hostile tests (PV-13 open) | ADR 0084 owner decision |
| No fixed tab limit; per-tab lifecycle to P4H-007 | Native trace, owner decision 2026-12-16 |
| S-4 and S-5 accepted residual risks | NF-026 |
| Remaining subsystem migrations and per-document invalidation reporters to P4-040 | Phase 3A R-02, R-13 |
| Recoverable deletion and full rollback before destructive extension proposals | Stage B decision 3; backlog |
| Installers, signing, notarisation and update notifications to Phase 4H; branding cleanup P2-6 | ADR 0097, 038 decision |
| WebView stays the production default until a separate approval | ADR 0029 amendments, ADR 0044 |

### Advisory improvements

| Id | Note |
|---|---|
| AD-1 | **Performance measurement validity.** The 2.5H against 039 comparison has 3 to 5 runs per workload. The builds ran one after the other, not interleaved, on one VM, and the baseline's first empty-folder run was cold (7,051 ms; the median absorbs it). Even so, the regression direction holds: per-run ranges do not overlap for 4 of the 5 startup workloads. Use at least 10 interleaved runs on hardware for P4H. Both builds miss the 2.5H objectives (idle PSS under 150 MiB, typing p95 under 25 ms), before and after. |
| AD-2 | The stripped binary grew 85% (33.5 MB to 61.9 MB). Keep executable footprint apart from resident memory in P4H-012, as the owner asked. |
| AD-3 | A commit through the IDE on a machine with no Git identity shows git's raw error. A clear message before the commit would help. This needs no change to how identity is resolved. |
| AD-4 | The Unified UI inventory's "working" states are kept by hand in `unified-ui-inventory.json`. The test checks that every registered entry is listed, not that it works. Shell tests cover many commands, but no test runs every registered frontend command in the native app and checks that none answers "not available here". |
| AD-5 | A dev build whose smoke test fails is still packaged and marked failed in `BUILD-INFO.json`. That is honest. Have `verify-dir` print the smoke result, so nobody misses it. |
| AD-6 | Build native archives only from the reconciled revision (CB-2). Two different `sorite-native` archives with the same 0.1.0 version can confuse. |

## Six-ecosystem acceptance {#six}

The 039 requirement asks, per ecosystem (Rust, .NET, Python, Java with Maven and Gradle, JS/TS, C/C++): real discovery, a lazy service, editing with completion, diagnostics and navigation, advanced features, build, run and test, the test explorer and coverage, debugging and prediction, artifacts, dependencies and a controlled package operation, real profiling, authorised AI and AI off, and cleanup. Key: **M** in the mixed test, **S** in a separate real suite on Linux CI, **F** fixture or fake only, **—** no evidence.

| Capability | Rust | .NET | Python | Java | JS/TS | C/C++ |
|---|---|---|---|---|---|---|
| Discovery, no eager service | M | M | M | M (Maven only; Gradle S) | M | M |
| Language service, diagnostics | M (skipped if missing) | S | M | S | S | S |
| Tests through the explorer | M | M (skipped if missing) | M | M (Maven) | S | M |
| Coverage | S | S | S | S | S | S |
| Debugging | S | S | S | **—** (refusal only) | S | S |
| Prediction against a run | S | S | S | S (JVM run, not stepped) | S | S |
| Artifacts | S | S | S | S | S | S |
| Dependencies, package operation | S | S | S | S (audits only where configured) | S | S (vcpkg only) |
| Profiling | S (perf on the dev VM) | S | S | S | S | S (perf on the dev VM) |
| AI on and off | F (mock and loopback HTTP) | F | F | F | F | F |
| Cleanup, no process left | M | M | M | M | M | M |

**Reading.** The original six-ecosystem requirement is met per ecosystem by separate real suites on Linux, except Java debugging (MV-2). It is not met as one integrated workspace: the mixed test is a five-ecosystem test-run check, and a two-server diagnostics check. Those legs pass locally and have not yet passed in CI (CB-1). The owner should decide whether the separate suites count for the cells marked S (MV-1). No real AI provider is used anywhere, by design (ADR 0092).

## Requirements-to-evidence trace

### Phase 3 packages

"Independent status" is this review's view. "Ledger" means the ledger evidence was read and found consistent, but not re-run.

| Package | Independent status | Notes |
|---|---|---|
| 001 Handoff review | Ledger | — |
| 002 Multi-root and trust | Ledger; mixed test confirms untrusted root refused | Sampled suites re-run ([re-runs](#reruns)) |
| 003 Watching, exclusions, search | Ledger | Watcher overflow not in the mixed test |
| 004 History and transactions | Ledger; mixed test confirms copy on save and undo | — |
| 005 Contracts | Ledger | — |
| 006–010 VCS | Ledger; mixed test: five repositories, nested commit (local) | CB-1, RC-1 |
| 011 Shell and docking | Ledger (WebView) | Native shell under NF |
| 012 Advanced semantics | Verified with exception | Fake server only for outline, tokens, hints and lenses |
| 013, 013A–013E | Ledger | — |
| 014 Java | Verified with exception | MV-2 |
| 015 JS/TS | Verified (separate suite) | Not in the mixed test beyond discovery |
| 016 C/C++ | Verified with exception | MSVC and Xcode unit-tested only |
| 017 Rust, .NET, Python | Verified | Mixed test skips silently when tools are missing (RC-2) |
| 018 Run profiles | Ledger | — |
| 019 Debugger | **Five ecosystems, not six** | RC-3a, MV-2; JS debug confirmed passing in 49787961323 |
| 020 Prediction | Verified with exception | Java compared with a JVM run, not stepped |
| 021–025 Artifacts | Ledger | — |
| 026 Test explorer | Verified with exception | `tests_real` can skip silently (RC-2) |
| 027–029 Coverage, dependencies, packages | Ledger; required switches set in CI | — |
| 030 Resource monitor | Ledger; mixed test attributes services (local) | — |
| 031–033 Profiling | Verified with exception | perf on the VM, accepted as functional only |
| 034, 035 | Ledger | — |
| 036 AI and credentials | Verified with corrections | AI approvals checked ([below](#checked)); RC-3e, MV-9 |
| 037 Hosted Git | Ledger | — |
| 038 Distribution | Verified with exception | MV-5, MV-6, CB-2 |
| 039 Final acceptance | **Not accepted** | CB-1, CB-2, MV-1 to MV-7 |

### Phase 3A Platform Foundations

| Area | Independent status | Notes |
|---|---|---|
| PF-002 `ide-contracts` minimal leaf | Verified | No workspace dependency |
| Crate boundaries (ADR 0042, 0050) | Verified | Language crates depend only on `ide-language-api`, `ide-toolchains`, `ide-artifacts`; `ide-vcs-git` only on contracts, process, toolchains and `ide-vcs`; nothing but `ide-core` and the apps depends on `ide-core` |
| PF-005 access and caller identity | Verified for the AI path | Privileged tools need a user-approved plan, turned into a one-use confirmation |
| PF-006 subsystems (ADR 0054) | **Required correction** | RC-4 |
| PF-004, PF-007 to PF-015 | Ledger | Accepted by the owner at PF-016; remaining items are recorded deferrals |
| R-15 SDK licensing questions | Open (owner or counsel) | Unchanged |

### Unified UI (UI-001 to UI-008)

Accepted by the owner at UI-008. This review found no contrary evidence. The inventory totals (316 working, 0 partial, 0 missing) are declared, not measured (AD-4). UV-1 to UV-6 remain open (MV-4). The screenshots come from Xvfb with software rendering. They show layout, not colour accuracy or sharpness.

### Native frontend (NF-001 to NF-029)

| Area | Independent status | Notes |
|---|---|---|
| ADR 0044 §1–§8 | Consistent with code at the sampled points | `ide-workbench` and `ide-editor-view` declare no egui or winit dependency (`Cargo.toml` checked) |
| Accessibility | Platform tree verified for the editor text on Linux, Windows and macOS CI | macOS AX passed in 49784076516. Wording correction RC-3d. Screen readers PV-5 open |
| Correctness table | Ledger | Bidi seeds fixed in NF-027 (ledger) |
| Real-tool workflows in the native app | Partial | MV-8 |
| Security (NF-025), preview host | Ledger; refusal on Windows and macOS is an approved limitation | PV-13, PV-15 open |
| NF-027 production verification | **Open** | Kit not run |
| NF-028, NF-029 | Open | Draft trace exists and is honest about its pending rows |

## What this review checked directly {#checked}

- **AI approvals.** A task runs only through `agent_approve_task`. Only the native `agent_ui` and the WebView session host call it, and it is not a registered command, so an agent or extension cannot invoke it. Privileged tool classes without an approved plan are refused (`ai_tools.rs` `check_tool`). Agent callers need `sharing_allowed`.
- **Credentials.** Real OS backends through `keyring-core` store crates. The `system_store` test is required on Windows and macOS.
- **Packaging.** `devarchive.py` writes sorted entries with `SOURCE_DATE_EPOCH` times and zero owners. The WebView notices include the bundled npm packages, not only crates.
- **CI logs.** Run 49787961323: `node_debug_…`, `js_debug_predictions_match_the_run` and `java_debug_…` passed. The Java test passed through its refusal branch, because CI pins 0.53.1. Run 49784076516: the macOS AX tree check printed `ok`.
- **Performance data.** `phase-3-039-ab.json` was recomputed per run ([AD-1](#findings)).

### The mixed-workspace test, run here {#mixed-local}

Command: `acceptance_real --ignored --nocapture` with `GIT_CONFIG_GLOBAL=/dev/null`, on revision `aba9bf18`. Result: **passed in 24 s**, with two legs skipped:

| Leg | Result |
|---|---|
| Discovery | 13 projects: cpp, csharp, java, typescript, python, rust |
| Trust | scratch refused |
| Tests | cargo, pytest, Maven and CTest each 2 passed and 1 failed, as written; **VSTest skipped (no dotnet)** |
| Diagnostics | Pyright after 0.7 s; **rust-analyzer skipped (component not installed)** |
| Supporting files, Git (5 repositories, nested commit), history, resource monitor, shutdown | Passed |

This shows both RC-1 (identity comes from the machine) and RC-2 (a run passes with legs skipped).

### Sampled core suites {#reruns}

`cargo test --locked -p ide-core` with `--test access --test ai_tools --test history --test multi_root --test nested_trust --test subsystems --test transactions`, on `aba9bf18`, Linux x86_64 container: **all passed** (access 11, ai_tools 6, history 5, multi_root 6, nested_trust 5, subsystems 4, transactions 12). Nothing else was re-run.

## Recommendation

1. **Do not declare Phase 3, NF-027 or the native migration finally accepted.** Keep 039 open, as the owner already decided.
2. **Fix CB-1 and CB-2 first.** Fix the fixture identity (RC-1) and make the real suites strict (RC-2). Reconcile the two branches into one revision. Run extended CI with dev builds on it, and re-point both traces to it.
3. **Correct the traces** (RC-3) and **extend the subsystem isolation check** (RC-4). Neither needs product behaviour to change.
4. **Owner decisions needed:**
   - whether the separate per-ecosystem suites satisfy the 039 six-ecosystem cells (MV-1);
   - how to dispose of Java debugging while upstream stays at 0.53.1 (MV-2);
   - whether MV-8 (native UI with the real Java, JS/TS and C/C++ tools) blocks NF-029.
5. **Then run the owner-run kit** (MV-4). After that, a short follow-up review of the reconciled revision can close this register.

Phase 3A and the Unified UI queue need no new owner decision beyond RC-4 and the open UV and PV rows.
