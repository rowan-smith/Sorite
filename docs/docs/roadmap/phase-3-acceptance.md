---
title: Phase 3 acceptance trace
---

# Phase 3 acceptance trace

The requirements-to-evidence trace of Phase 3 package 039. It maps each package's acceptance requirement in the [Phase 3 requirements](./phase-3.md) to its evidence in the [Phase 3 validation ledger](./phase-3-validation.md), and lists everything that is still unverified.

## Owner final acceptance (2026-12-18) {#owner-final-acceptance}

:::tip[Phase 3 is accepted]

**Phase 3 accepted by the owner on 2026-12-18.** Final engineering acceptance revision `29b47db9`, supported by the extended verification of `6890acc9` (run [50169233574](https://github.com/rowan-smith/Sorite/actions/runs/50169233574)), the [independent review](./phase-3-independent-review.md#final-sequence) and the corrective run [50190652552](https://github.com/rowan-smith/Sorite/actions/runs/50190652552). 039 is closed. Phase 3 is complete under the approved engineering verification policy ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).

Accepted: the Phase 3 features, Phase 3A platform foundations, the unified UI, the native frontend migration, cross-platform real-tool verification, architectural isolation enforcement, the Sorite rename and identifier cleanup, product documentation with real application screenshots, the history rewrite, and the independent review with its corrective work.

Every outstanding requirement and approved deferral below stays in force, including FINAL-000 at the end of Phase 5, P4-026 (Java debugging and stepped prediction), P4H-012 (binary reproducibility), performance attribution and hardening, web-panel containment on Windows and macOS, the platform-specific unsupported combinations, and the documentation and screenshot improvements. The native workbench is the default desktop IDE; the WebView is the foundation for the browser and cloud IDE. Carried items: [Phase 4 handoff](./phase-4-handoff.md). Phase 4, a merge into `main`, tags, signing and releases each still need separate authorisation.

:::

:::info[Owner decision (2026-12-16, 13:06Z)]

The owner accepted the 039 report as the implementation queue's completed acceptance submission, **not** as final Phase 3 acceptance. 039 stays open until the independent reconciliation and the outstanding mandatory verification are complete. The individual decisions are in [Owner decisions](#decision).

:::

:::warning[039 reopened (2026-12-17, 11:16Z)]

The owner reopened 039 and MV-3: the macOS and Windows results for Rust, .NET and Python are valid but partial. Every ecosystem (Rust, .NET, Python, Java, JavaScript/TypeScript, C/C++) must be verified on macOS and Windows with its applicable real-tool workflows (language server, diagnostics, build, run, tests, debugging), including representative workflows through the native workbench. Existing evidence is kept; acceptance criteria are not narrowed. MV-3 stays **partially verified** until then. Hardware, physical-interaction and owner-run checks stay deferred to the end of Phase 5.

**Outcome (2026-12-17, 23:55Z):** every supported cell passes on macOS and Windows on the acceptance revision `6890acc9` ([run 50169233574](https://github.com/rowan-smith/Sorite/actions/runs/50169233574)); MV-3 is verified on CI ([matrix](#mv-3-matrix)). 039 stays open until the owner's final Phase 3 decision.

:::

:::warning[Phase 3 final acceptance is the owner's]

Granted on 2026-12-18 ([above](#owner-final-acceptance)). This trace was prepared by the queue's own worker; the independent review and its follow-up are in the [independent review](./phase-3-independent-review.md). Deferred items remain required ([outstanding verification](#outstanding)). Phase 3 is not accepted until the owner says so after an independent review. Nothing in this page starts Phase 4, switches the production frontend, merges into `main` or publishes a release.

:::

## How to read this page

Each requirement gets one of these statuses:

| Status | Meaning |
|---|---|
| Verified | Checked by tests or real tools, with the platform named. CI runner and development-VM results are named as such. |
| Verified with exception | Verified, except for a recorded exception the owner accepted. The exception is named. |
| Approved deferral | Moved to a later package with the owner's approval. The decision is linked. |
| Outstanding | Required and not yet verified. It blocks final acceptance. |

**Platforms.** No result in this page comes from a physical machine. "CI runner" means GitHub-hosted Linux x86_64, macOS arm64 or Windows x64 runners. The development VM is Linux x86_64 with 4 vCPU, kernel 6.18 and no GPU (Xvfb with software rendering). Real language tools run on Linux CI runners and the development VM. All six ecosystems also run on macOS and Windows CI runners, through the core and the native workbench ([MV-3](#mv-3)). The macOS and Windows runners run the fixture suites.

## Outstanding verification {#outstanding}

These items were carried from owner decisions. Mandatory owner-run and hardware checks are deferred to the end of Phase 5 ([owner decision 2026-12-17](#hardware-deferral)); they stay required, and are not waived.

| Item | Source | State |
|---|---|---|
| Successful extended CI on the reconciled checkpoint revision | 038 decision | **Done.** Run 49787961323 on `2bbe6e47` passed completely, including the java leg with the pinned dependencies and unchanged assertions, and all eight dev builds. See [CI evidence](#ci). |
| Verify all eight development archives: checksums, build metadata, notices, version and launch smoke | 038 decision | **Done** for the CI-built archives. See [development archives](#archives). Physical install-and-launch on each system is a kit check. |
| Archive reproducibility kept apart from binary reproducibility | 038 decision | Archive reproducibility is verified locally. Independent binary reproducibility: **approved deferral to P4H-012** (owner decision 2026-12-17, review MV-6). |
| Physical-hardware performance | 2.5H, NF-027, 038 | **Deferred to the end of Phase 5 (owner decision 2026-12-17)** ([below](#hardware-deferral)). VM figures stay advisory. |
| Real Linux perf on a capable machine | 035 and 036 decisions; 039 amendment | **Done for functional verification (owner decision).** The three perf tests passed on the development VM with `PERF_CAPABLE_REQUIRED=1`; conditions in [Owner decisions](#decision). This does not cover physical-hardware performance or hardware counters. |
| Cross-platform integration and correctness | 038 decision | Fixture suites pass on the three CI runner systems. Physical-machine checks (IME, screen readers, DPI, multi-monitor, GPU): **Deferred to the end of Phase 5 (owner decision 2026-12-17)** ([below](#hardware-deferral)). |
| Security and resource lifecycle verification | 038 decision | Verified on CI (see [Security and resource lifecycle](#security)). Hostile-panel containment on Windows and macOS stays disabled (PV-13, approved limitation). The physical Windows console check of the P0 fix: **Deferred to the end of Phase 5 (owner decision 2026-12-17)** ([below](#hardware-deferral)). |
| Independent requirements-to-evidence reconciliation | 038 decision | **Report accepted 2026-12-16** ([review](./phase-3-independent-review.md)); corrections in [Review corrections](#review-decisions). The focused follow-up review of `18d34f33` was done and accepted by the owner on 2026-12-17. |
| One reconciled revision (core and native frontend) with full extended CI and all eight dev builds | Review CB-2, owner decision | **Done again for the final sequence:** acceptance revision `6890acc9` (after the rename, the documentation pass and the [history rewrite](#history-rewrite)), run [50169233574](https://github.com/rowan-smith/Sorite/actions/runs/50169233574), all eight dev builds verified ([archives](#archives)). Earlier: `18d34f33`, run [49898027119](https://github.com/rowan-smith/Sorite/actions/runs/49898027119), all eight dev builds verified ([CI evidence](#ci)); follow-up review accepted the corrections. |
| Linux Secret Service against a real service | Review MV-9, owner decision | **Done on CI:** passed in run 49898027119 with `SYSTEM_STORE_REQUIRED=1` ([Secret Service](#secret-service)). Physical unlock flows: **Deferred to the end of Phase 5 (owner decision 2026-12-17)** ([below](#hardware-deferral)). |
| Product documentation (standing requirement, [product documentation](../development/product-documentation.md)) | Owner decision 2026-12-17 | **Done for Phases 1 to 3, native workbench first.** Written or updated: getting started (prerequisites, installing, building, running, testing, troubleshooting); 22 feature guides (AI, artifacts, debugging, dependencies, editor and appearance, extensions, HTTP client, keyboard, local history, notifications, profiling and resources, project tool window, search and problems, settings, setup and capabilities, tasks, terminal, testing, toolbar, version control, welcome and projects); language guides for Rust, C#, Python, Java, JavaScript/TypeScript, C/C++, SQL and supporting files, with the platform limits from the [MV-3 matrix](#mv-3-matrix); generated reference pages for commands, settings and keyboard shortcuts. 45 real native screenshots from reproducible example workspaces (`fixtures/docs-workspaces/`, `docs_screenshots` test), all referenced. Verified: the site builds with broken links failing the build; CI checks `tools/docs/reference.py --check`, the keyboard reference test and `tools/ci/legacy_branding.py`. Gaps for the Phase 4 documentation pass (review A-5): 31 of 38 pictured states are dark only; no picture yet for Artifacts, Project tool window, Setup and capabilities, Toolbar and Welcome; coverage, pull requests and a profiling run are not pictured because their tools were not available to the screenshot harness. |
| Real-tool workflows on macOS and Windows | Review MV-3, owner decision | **Verified on CI (2026-12-17), after the reopening.** All six ecosystems and SQL have a [platform-by-ecosystem matrix](#mv-3-matrix) linked to CI runs. Every supported cell passes on macOS and Windows, in the core suites and through the native workbench, on the acceptance revision `6890acc9` ([R11]). Unsupported cells, limitations and the approved serial .NET language-server test are named under [limits](#mv-3-limits). |
| `x86_64-apple-darwin` builds executed | Review MV-5, owner decision | Not executed (built on arm64 runners). Running on Intel hardware: **Deferred to the end of Phase 5 (owner decision 2026-12-17)** ([below](#hardware-deferral)). A Rosetta run on a CI runner, if added earlier, would be recorded as Rosetta, not hardware. |
| Real Java debugging and stepped Java prediction | Review MV-2, owner decision D2 | **Approved deferral to P4-026.** |
| macOS IPC fuzz timeout (backlog P2-8) | 036 decision; 039 amendment | **Moved to P4H-014 by the owner**, still unresolved and intermittent. See [P2-8](#p2-8). |

### Owner and hardware checks deferred to the end of Phase 5 {#hardware-deferral}

On 2026-12-17 the owner removed every mandatory owner-run or physical-hardware check from the acceptance path until the end of Phase 5: the owner-run kit, physical-hardware performance and hardware counters, screen readers, input methods, real-window, DPI, multi-monitor and GPU checks, physical keychain, DPAPI and Secret Service unlock flows, the physical Windows console check, and execution on Intel macOS hardware. The checks are **deferred, not waived**: they remain requirements of the final acceptance at the end of Phase 5. Results that come from CI runners or the development VM stay labelled as such and are never reported as hardware results. The same decision makes the native workbench the default frontend, with the WebView build kept as the browser and cloud version; that switch is recorded by the native frontend queue.

The deferred checks are collected, with the machines, tools, artifacts and commands each needs, in FINAL-000 (`next-impl/phase-5-final/000-deferred-owner-hardware-verification.md`) and the [remaining verification](../testing/remaining-verification.md) page. The standing decisions (verification policy and frontend roles) are recorded in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

The same day the owner also approved **`18d34f33`** with run [49898027119](https://github.com/rowan-smith/Sorite/actions/runs/49898027119) and its eight development builds as the authoritative reconciled engineering acceptance baseline, accepted the follow-up review (FU-1 integrated in `beb9a5bf`; FU-2: no history rewrite, existing hashes and evidence kept, Rono identity for every future commit and merge). FU-2 was later superseded by the one-time [history rewrite](#history-rewrite), moved independent binary reproducibility to P4H-012 (MV-6) and the outstanding advisory performance measurements to the Phase 4H packages (MV-7: P4H-001, 004, 009, 010 and 011 amended). Real-tool runs on macOS and Windows (MV-3) are not a hardware check: they can run on CI runners and stay open for 039. The Java debugging exception (P4-026) and every earlier approved deferral are unchanged.

## Package trace {#trace}

One row per package. The "Carried" column names what the package's own ledger lists as not verified; general platform limits (above) apply to every row and are not repeated.

| Package | Owner decision | Acceptance evidence | Status | Carried |
|---|---|---|---|---|
| 001 Handoff review | 005 checkpoint | Audit findings traced to code and tests; P1 fixes with regression tests ([001](./phase-3-validation.md#001--phase-2-and-25-handoff-review)) | Verified | Native validation was still outstanding (now NF-027 kit) |
| 002 Multi-root workspaces and trust | 005 checkpoint | `multi_root.rs`: overlapping, aliased and unrelated roots, nested deny, removal in flight, damaged saved workspace ([002](./phase-3-validation.md#002--multi-root-workspace-ownership-and-trust)); 039 mixed workspace | Verified | Case-insensitive file systems checked on Linux only |
| 003 Watching, exclusions, search | 005 checkpoint | Nested ignore, negation, overflow, rename and delete, root removal; ignore decisions compared with real Git in 006 ([003](./phase-3-validation.md#003--shared-filesystem-monitoring-exclusions-and-incremental-search)) | Verified | — |
| 004 Local history and transactions | 005 checkpoint | `history.rs`, `transactions.rs`: restore without a repository, secret exclusion, conflicting disk edit, reviewed multi-file change and undo ([004](./phase-3-validation.md#004--local-history-and-extended-document-transactions)); 039 mixed workspace | Verified | File operations are reported, not rolled back, across steps (documented limit) |
| 005 Contracts | 005 checkpoint | `contracts.rs`, contract generation and version skew ([005](./phase-3-validation.md#005--versioned-capability-schema-and-command-contracts)) | Verified | — |
| 006 VCS foundation and Git status | 010 checkpoint | Real Git fixtures (nested, bare, submodule, worktree), `git check-ignore` comparison, malicious-config sentinel, synthetic provider ([006](./phase-3-validation.md#006--version-control-foundation-git-discovery-status-and-ignore-integration)) | Verified | — |
| 007 Diffs and staging | 010 checkpoint | Partial hunk and line staging with exact index checks; synthetic provider diffs ([007](./phase-3-validation.md#007--shared-diffs-and-change-decorations-git-staging)) | Verified | Paths with `filter` attributes refused for partial staging |
| 008 VCS operations | 010 checkpoint | Bare remote, branch, stash, rebase, cherry-pick, bisect, refusals and dirty-buffer protection; synthetic operation ([008](./phase-3-validation.md#008--vcs-operation-framework-git-repository-and-branch-operations)); 039 nested-repository commit | Verified | No credential prompts (helpers and agents only) |
| 009 History and annotations | 010 checkpoint | Merge DAG, paging, renames, detached HEAD, blame against Git ([009](./phase-3-validation.md#009--shared-history-and-annotations-git-commit-graph)) | Verified | Accessibility keyboard checks on physical machines (kit) |
| 010 Merge, submodules, worktrees | 010 checkpoint ([review](./phase-3-validation.md#checkpoint-review-after-010)) | Nested submodules, recursive update refused until approved, worktree conflicts, shared merge editor ([010](./phase-3-validation.md#010--shared-three-way-merge-git-submodules-and-worktrees)) | Verified | — |
| 011 Shell, commands, groups, docking | 013E checkpoint | WebView interaction tests; native shell in NF-011 ([011](./phase-3-validation.md#011--desktop-shell-shared-commands-editor-groups-and-docking)) | Verified | WebView frozen; native shell is the target |
| 012 Advanced semantics | 013E checkpoint | Fake-server capability tests; real servers in the language suites ([012](./phase-3-validation.md#012--advanced-semantic-intelligence-refactoring-and-inspections)) | Verified with exception | Outline, tokens, hints, lenses checked with the fake server only ([matrix](./language-compatibility.md)) |
| 013 Supporting files | 013E checkpoint | [Supporting formats](#supporting-formats) below | Verified | YAML and TOML are not reformatted |
| 013A Toolchain model | 013E checkpoint | Discovery with `PATH` reduced to system folders ([013A](./phase-3-validation.md#013a--shared-toolchain-model-discovery-and-launch-environment)) | Verified with exception | macOS and Windows probes by synthetic trees; desktop-launch check on physical machines outstanding |
| 013B Requirements and versions | 013E checkpoint | Resolution tests on three CI systems ([013B](./phase-3-validation.md#013b--project-requirement-detection-and-version-resolution)) | Verified | Documented unresolved cases (Node `lts`, computed frameworks) |
| 013C Managed installs | 013E checkpoint | Verified acquisition, interrupted installs never healthy, real installs in CI ([013C](./phase-3-validation.md#013c--sorite-managed-tool-installations-with-verified-acquisition)) | Verified with exception | No vendor signature checks; no physical install, repair or remove |
| 013D Development-environment settings | 013E checkpoint | .NET 8 project with a newer server runtime; providers migrated to the shared service ([013D](./phase-3-validation.md#013d--development-environment-settings-and-migration-of-existing-providers)) | Verified | Desktop-launch run on physical machines |
| 013E Matrices | Approved 2026-12-10 | Matrices generated and checked (`language_matrix.py --check`); reviewed cell by cell again in 039 ([matrix review](#matrix)) | Verified | — |
| 014 Java | 018 checkpoint | Real Maven and Gradle, JDT LS, structured results ([014](./phase-3-validation.md#014--java-bundled-vertical-slice)); 039 mixed workspace | Verified with exception | Real Java debugging: approved deferral to P4-026 ([D2](#review-decisions)); java-debug 0.53.1 is refused (all interfaces); Spring Boot not run |
| 015 JavaScript and TypeScript | 018 checkpoint | Real pnpm workspace, TypeScript server, Vitest and Jest ([015](./phase-3-validation.md#015--javascript-and-typescript-bundled-vertical-slice)) | Verified | Yarn PnP, Bun and Deno not recognised |
| 016 C and C++ | 018 checkpoint | Real CMake, compile database, clangd, CTest, Meson and Make ([016](./phase-3-validation.md#016--c-and-c-bundled-vertical-slice)); 039 mixed workspace | Verified with exception | MSVC and Xcode unit-tested only |
| 017 Rust, .NET, Python | 018 checkpoint | Real Cargo, .NET solutions and test runners, Python environments ([017](./phase-3-validation.md#017--rust-net-and-python-integration-improvements)); 039 mixed workspace | Verified | TUnit and xunit.v3 unit-tested only |
| 018 Run and debug profiles | Approved 2026-12-11 (ADR 0062) | Persisted profiles, private overrides, compounds, secret redaction ([018](./phase-3-validation.md#018--persistent-rundebug-profiles-and-global-execution-toolbar)) | Verified | Secrets now in the OS credential store (036) |
| 019 Debugger | Approved 2026-12-11 (ADR 0066) | Fake DAP isolation and real sessions in five ecosystems (Rust, C++, Python, C#, Node.js). Java checks only that java-debug 0.53.1 is refused ([019](./phase-3-validation.md#019--advanced-shared-debugger)) | Verified with exception | Real Java debugging: approved deferral to P4-026 ([D2](#review-decisions)). Hot reload: approved deferral to P4-026; Java and Node attach, browser debugging: P4-026 |
| 020 Predictive debugging | 025 checkpoint | Predictions compared with stepped execution ([020](./phase-3-validation.md#020--predictive-debugging-across-six-ecosystems)) | Verified with exception | Java compared with a real JVM, not stepped: stepped Java prediction is an approved deferral to P4-026 ([D2](#review-decisions)) |
| 021 Artifact inspection | 025 checkpoint | Malformed archives, traversal, bombs, cancellation, stale artifacts ([021](./phase-3-validation.md#021--shared-compiled-artifact-inspection-and-virtual-documents)) | Verified | — |
| 022 .NET IL and decompiler | 025 checkpoint | Real managed fixture, IL, ilspycmd ([022](./phase-3-validation.md#022--net-il-viewer-and-c-decompiler)) | Verified | ilspycmd in CI is known issue P2-9 |
| 023 Java bytecode and decompiler | 025 checkpoint | Real JAR, Vineflower ([023](./phase-3-validation.md#023--java-bytecode-viewer-and-java-decompiler)) | Verified | No line mappings in decompiled Java |
| 024 Native assembly and IR | 025 checkpoint | Real Rust, C and C++ artifacts, DWARF mappings ([024](./phase-3-validation.md#024--rust-and-cc-assembly-disassembly-and-ir)) | Verified | MSVC PDB lines not read |
| 025 Python bytecode and generated JS | Approved 2026-12-12 with one exception | Import sentinel never executed, source maps ([025](./phase-3-validation.md#025--python-bytecode-and-generated-javascript-viewers)) | Verified with exception | macOS WebView runner cancellation (recorded exception) |
| 026 Test explorer | 030 checkpoint | Real tests per ecosystem: pass, fail, skip, single, rerun, cancel, stale, trust ([026](./phase-3-validation.md#026--shared-test-discovery-and-explorer)); 039 mixed workspace | Verified | Debugging refused for VSTest, Java and CTest (reasons shown) |
| 027 Coverage and continuous testing | 030 checkpoint | Real coverage in six ecosystems, CI with `COVERAGE_REAL_REQUIRED=1` ([027](./phase-3-validation.md#027--coverage-and-opt-in-continuous-testing)) | Verified | Continuous testing is P2, experimental |
| 028 Dependencies | 030 checkpoint | Each ecosystem's resolver against its lockfile, no project file changed ([028](./phase-3-validation.md#028--dependency-discovery-manifestlockfile-navigation-and-graphs)) | Verified | Gradle scripts and `conanfile.py` read as text |
| 029 Packages | Approved 2026-12-15 (ADR 0086) | Changes in a copy, consented restores, audits; CI with `PACKAGES_REAL_REQUIRED=1` ([029](./phase-3-validation.md#029--package-management-version-browsing-and-vulnerability-information)) | Verified | Maven and Gradle audits only where configured |
| 030 Resource monitor | Approved 2026-12-15 (ADR 0087) | Owned-tree accounting, no unrelated kill, hidden monitor samples nothing ([030](./phase-3-validation.md#030--ide-resource-monitor-and-service-controls)); E-06 integration ([E-06](./phase-3-validation.md#e06-integration)) | Verified | Hardware overhead figures (kit) |
| 031 Profiling infrastructure | 035 checkpoint (ADR 0088) | Synthetic weights, malformed and huge captures, V8 capture ([031](./phase-3-validation.md#031--shared-profiling-flame-graphs-and-benchmark-infrastructure)) | Verified | — |
| 032 .NET and JVM profiling | 035 checkpoint | dotnet-trace and JFR real captures ([032](./phase-3-validation.md#032--net-and-jvm-profiling)) | Verified | Memory, GC, threads: approved deferral to P4-025 |
| 033 Rust, C/C++, Python, JS/TS profiling | 035 checkpoint | py-spy and V8 in CI; perf on the development VM ([033](./phase-3-validation.md#033--rust-cc-python-and-jsts-profiling)) | Verified with exception | perf on a capable machine: see [outstanding](#outstanding) |
| 034 HTTP client and documentation | 035 checkpoint | Local HTTP fixture, redaction, inert previews ([034](./phase-3-validation.md#034--http-development-client-and-documentation-viewer)) | Verified | — |
| 035 Welcome and desktop maturity | Approved 2026-12-15 | Recent projects, settings migration, context actions, templates ([035](./phase-3-validation.md#035)) | Verified with exception | Native DPI, IME and screen-reader evidence: kit |
| 036 AI and credentials | Accepted 2026-12-16 (ADRs 0091, 0092) | Mock and local HTTP AI tests, credential store, adapter isolation ([036](./phase-3-validation.md#036)) | Verified | Production adapters need an approved out-of-process host |
| 037 Hosted Git and P2 audit | Accepted 2026-12-16 (ADR 0094) | GitHub and GitLab fixtures, P2 coverage matrix ([037](./phase-3-validation.md#037)) | Verified | Deferrals approved ([037 deferrals](./phase-3-validation.md#037-deferrals)) |
| 038 Distribution and first launch | Accepted 2026-12-16 (ADR 0097) | Splash, migration, first launch, reproducible archives ([038](./phase-3-validation.md#038)) | Verified with exception | Maven 429 exception; archive verification and binary reproducibility above |

The Phase 3A platform foundations have their own ledger, [Phase 3A validation](./phase-3a-validation.md), approved at PF-016 on 2026-12-11.

## End-to-end: one mixed workspace {#mixed-workspace}

`crates/ide-core/tests/acceptance_real.rs` drives a single core over three roots:

- a Git repository holding a Cargo workspace, a .NET solution, a Python project with its own virtual environment, a Maven project, a TypeScript package, a CMake C++ project that is a nested repository, a submodule and supporting files;
- a linked worktree of that repository;
- an untrusted folder.

It runs in CI in the `tests-coverage` slice with `ACCEPTANCE_REAL_REQUIRED=1`. That slice installs every tool the test uses, so a missing tool fails the run instead of skipping. Each check prints its result as soon as it is known, so a failed run still shows what ran before the failure.

Result on the development VM (`GIT_CONFIG_GLOBAL=/dev/null ACCEPTANCE_REAL_REQUIRED=1 cargo test -p ide-core --test acceptance_real -- --ignored --nocapture`, warm caches, 45 s):

| Check | Result |
|---|---|
| Discovery | 13 projects in six languages; no language service started |
| Trust | The untrusted root refused execution; the worktree was trusted on its own |
| Tests | Cargo, VSTest, pytest, Maven and CTest each reported 2 passed and 1 failed, as written |
| Language services | rust-analyzer reported E0308, Pyright the assignment error, and typescript-language-server TS2322 (with the workspace's own TypeScript 5.9.3), each started only when a file opened |
| Supporting files | The local schema problem was found offline, JSONC comments were accepted, and EditorConfig applied 3 and 4 spaces |
| Git | Five repositories (the repository, the nested one, the submodule, the worktree and the worktree's submodule); a commit in the nested repository left the parent repository untouched |
| History | A copy was kept on save and the edit was undone |
| Resource monitor | Attributed csharp-ls, Pyright, rust-analyzer and typescript-language-server |
| Shutdown | No process left |

### Fixture identity defect (run 49798933166) {#identity-fix}

Extended run 49798933166 failed at `acceptance_real.rs:738`. The commit in the nested repository was refused with `fatal: empty ident name`.

**This was a fixture defect.** The test's `git` helper passes `-c user.name` and `-c user.email` to the commands the test runs itself. The commit under test is made by Sorite through the shared operation framework, and Git takes its identity from the repository's configuration. This machine has a global identity, so the local runs passed. The CI runner has none, so Git refused. Git's refusal is correct behaviour, and production identity handling is unchanged.

The fix gives the nested fixture repository an explicit synthetic identity in its own configuration (`user.name t`, `user.email t@example.invalid`). The test now passes with the global configuration hidden (`GIT_CONFIG_GLOBAL=/dev/null`). The commit assertions are unchanged: the commit must finish as done, its subject must be the one requested, and the parent repository must stay untouched.

### Six ecosystems {#six-ecosystems}

The 039 requirement names six ecosystems.

- **In one workspace:** the mixed workspace runs real tests for five of them (Cargo, VSTest, pytest, Maven, CTest). It runs real language-service diagnostics for Rust, Python and TypeScript, and starts csharp-ls for C#.
- **JavaScript and TypeScript tests:** not run in the mixed workspace. The supported runners, Jest and Vitest, need a package install from the registry for each fixture. They run against real projects in `tests_real.rs` (`javascript_tests_through_jest_and_vitest`) and `javascript_real.rs` in the same extended tier.
- **Separate per-ecosystem suites:** the other capabilities the requirement lists run in their own real-tool suites in the same extended tier: `tests_real`, `coverage_real`, `debug_real`, `dependencies_real`, `packages_real`, `profiling_real`, the `*_real` language suites, the bytecode suites and the prediction suites.

So all six ecosystems have real evidence. Only five run their tests inside the single mixed workspace.

The same session also passed these real suites locally: the three perf tests, `csharp_ls_serves_the_solution`, the debugpy sessions, `supporting_files` and `ide-schemas`.

**Owner decision D1 (2026-12-16).** The separate real per-ecosystem suites are valid 039 evidence for detailed language-specific functionality, alongside the mixed-workspace test. The mixed test is the evidence for shared workspace ownership, trust, service isolation, representative language functionality, resource attribution and cleanup. Representative JS/TS test execution inside the mixed workspace is scheduled in P4-040. Mandatory real-tool suites must fail when a required tool is missing: see [Review corrections](#review-decisions).

## Capability matrix, checked cell by cell {#matrix}

The per-language matrix is the [language compatibility page](./language-compatibility.md). It is generated from one data file per language and checked by `tools/docs/language_matrix.py --check`. That check makes sure every evidence reference resolves. It does not show whether a cell is still current, so 039 read every cell against the ledger:

| Cells | Finding | Change |
|---|---|---|
| Profiling and coverage (6) | Still said "Planned (027, 033)" although 027 and 031–033 are done | Five Verified on CI runners. Rust and C/C++ are Verified with coverage on CI and perf on the development VM. Evidence: the real coverage and profiling tests. |
| Package management (6) | Still said "Planned (028, 029)" | Four Verified. Java is Partial (audits only where configured). C/C++ is Partial (vcpkg constraints only, `conanfile.py` as text). |
| Syntax, JavaScript and C/C++ (2) | "Implemented", although their highlighting tests run on all three CI systems like the other languages | Verified on the three CI runner systems |
| .NET semantic, Python debugging (2) | Said the development VM lacked .NET and debugpy | Both passed on the development VM in 039; the platform was added |
| The other 62 cells | Still current | None |

### Supporting formats {#supporting-formats}

This matrix is new in 039. Every row is checked by the fast suites on the three CI runner systems and was run again on the development VM in 039: `supporting_files` passed 13, `ide-schemas` passed 9.

| Format | Detection and syntax | Diagnostics | Schema | Completion and hover | Outline and folding | Formatting | Navigation and preview | Evidence |
|---|---|---|---|---|---|---|---|---|
| JSON | Verified | Verified (duplicates) | Verified (bundled, local, user, authorised download) | Verified | Verified | Verified | — | `schemas_validate_complete_describe_and_download_only_when_asked`, `yaml_anchors_navigate_and_json_formats_in_the_core` |
| JSONC | Verified | Verified (comments and trailing commas allowed) | Verified | Verified | Verified | Verified | — | `strict_json_and_jsonc_differ_on_comments_and_trailing_commas`, 039 mixed workspace |
| YAML | Verified | Verified (alias bombs bounded) | Verified (GitHub Actions bundled) | Verified | Verified | Unsupported (no lossless formatter) | Anchors and aliases | `github_actions_completion_offers_job_keys_and_values`, `yaml_errors_duplicates_and_alias_bombs_are_bounded` |
| TOML | Verified | Verified (conflicts) | Verified (Cargo, pyproject) | Verified | Verified | Unsupported (no lossless formatter) | — | `toml_types_tables_and_conflicts` |
| Markdown | Verified (fenced-code injection) | Verified (broken links, lint) | Front matter by schema | Path completion | Verified | — | Links, inert preview with source sync | `markdown_links_outline_front_matter_and_preview_without_a_server` |
| Lockfiles (10 dialects) | Verified | Verified | — | — | Verified | Never regenerated | Package at caret; dependency navigation (028) | `lockfiles_and_line_formats_without_a_server` |
| Git files (`.gitignore`, `.gitattributes`, `.gitmodules`) | Verified | No false invalid or redundant | — | Verified | — | — | Match explanation agrees with real Git | `git_files_explain_document_and_complete`, `nested_ignore_patterns_agree_with_git` |
| EditorConfig | Verified | Unsupported keys reported | — | Verified | Verified | Applied on typing, formatting and save | — | `editorconfig_is_applied_to_typing_formatting_and_saving` |
| OpenAPI | Verified | By declared version | Verified | Verified | Verified | — | — | `openapi_documents_are_checked_by_their_declared_version` |

No supporting format starts a language server, and none needs AI.

## macOS IPC fuzz timeout (backlog P2-8) {#p2-8}

**Finding: not reproduced, cause not found.** The one failure was extended run 49671778867: one request on macOS waited the full 20 s. The logs of that cancelled attempt have expired.

Evidence gathered in 039:

- **macOS CI runners.** The whole `ipc_fuzz` binary took 1.5 to 4.1 s in the seven recent runs whose logs are kept (49749536861 to 49769656209).
- **Linux, development VM.** Ten runs, about 9,350 payloads each. The slowest answer was 8 to 16 ms (`terminal_input`, `semantic_tokens`, `sync_document`, `debug_expand`, `document_digest`).
- **Linux under contention.** The test was pinned to one CPU shared with three busy loops, three runs. The slowest answer was 28 to 40 ms.

The test now names the command, the payload and the wait when a request gets no answer. It also prints the five slowest commands when run with `--nocapture`. A recurrence will therefore say which command waited. The 20 s limit and every assertion are unchanged.

**Owner decision (2026-12-16).** Moved to P4H-014 (reliability). It keeps its unresolved, intermittent status, the evidence above, the instrumentation, the 20 s limit and every assertion. Recorded in the P4H-014 package and in the backlog.

## Native frontend evidence {#native}

The native workbench (queue NF, branch `claude/project-thread-i1tcbp`) is the target frontend. Its startup and hardening evidence at `21bb770f`:

- **Inventory.** 316 working, 0 partial, 0 missing, as declared in the [unified UI inventory](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-i1tcbp/docs/docs/roadmap/unified-ui-inventory.md). The states are kept by hand: the test checks that every registered command, view and setting is listed, not that each one works in the native workbench (review AD-4).
- **038 in the native workbench.** `--version` exits before any window. The splash is conditional (250 ms). It was exercised with the slow-start fixture in real windows on Xvfb at scale 1 and 2 and in both themes. Two defects were found this way and fixed: tabs dropped as busy, and the splash fading in. First launch was checked for these cases: fresh, migrated, interrupted, Done, Skip and unattended. The owner accepted it on 2026-12-16, subject to extended CI.
- **Startup (advisory, VM).** Warm first visible frame was 96–104 ms; cold was 171–329 ms (release build, Xvfb, software rendering, three runs). With 24 restored tabs of 8 MiB, the workbench was usable at 331–360 ms warm and 448–551 ms cold.
- **Per-tab memory.** About 0.5 MiB per tab on the VM, recorded as a baseline. The owner decided there is no fixed tab limit. Lifecycle optimisation goes to P4H-007.
- **Preview host.** Real-host tests passed on all three CI systems. Panels are refused on Windows and macOS until containment passes hostile tests (accepted limitation, PV-13 open).
- **Owner-run kit.** 28 checks need a physical machine, a screen reader or an input method. None has a result yet.

## Security and resource lifecycle {#security}

| Area | Evidence | State |
|---|---|---|
| Workspace trust across roots | `multi_root.rs`, `nested_trust.rs`, 039 mixed workspace | Verified |
| Secrets | OS credential store, `MemoryStore` in tests, redaction in logs, previews and HTTP ([036](./phase-3-validation.md#036-credentials)) | Windows Credential Manager and macOS Keychain verified on CI runners. The Linux Secret Service backend was never exercised there until the real-service leg ([Secret Service](#secret-service)); physical keychain, DPAPI and Secret Service unlock flows are kit checks |
| No execution on read | Malicious Git config sentinel, Python import sentinel, decompilers only in trusted folders | Verified |
| Process cleanup | Resource monitor ownership tests; 039 mixed workspace leaves no process; real-tool cancellation tests leave nothing | Verified on Linux; Windows job objects and the macOS walk verified on CI runners |
| `unsafe` | ADR 0064 register; `unsafe_check.py` in CI; E-06 final approval ([E-06](./phase-3-validation.md#e06-final-approval)) | Verified |
| Supply chain | `cargo deny` licences and advisories in CI; bundled schema provenance | Verified; Dependabot alerts in the record-only reference hosts are an owner decision |
| Hostile preview panels (Windows, macOS) | Refused by design ([ADR 0084](https://github.com/rowan-smith/Sorite/blob/claude/project-thread-i1tcbp/docs/docs/adr/0084-preview-host-arrangement-per-platform.md)) | Accepted limitation; PV-13 open |
| Windows console windows (P0 fix) | Regression test of the condition ([P0 fix](./phase-3-validation.md#p0-fix--windows-console-windows-and-background-launch-storms)) | Physical Windows check outstanding |

## Advisory performance {#performance}

The comparison with Phase 2.5H is measured with `apps/desktop-web/scripts/compare.py`. Both binaries are CI development builds: the 2.5H build `4afa07d6` (the state merged as Phase 2.5) and the 039 checkpoint build. They run on the same VM, with the same workloads and the same number of runs. Results and conditions are in [Advisory comparison with 2.5H](#ab). No figure here is a gate.

### Advisory comparison with 2.5H {#ab}

**Conditions.** The baseline is the CI development build of `4afa07d6`, the last 2.5H state, merged as Phase 2.5. It is compared with the CI development build of `2bbe6e47`, the 039 checkpoint. Both are `sorite-web` release builds with the same profile (thin LTO, line tables). They ran one after the other on the development VM: Linux x86_64, 4 vCPU, Xvfb at 1280×800, software rendering, the system WebKitGTK. Startup is the median of 5 runs, or 3 for the large files. Raw data: [`phase-3-039-ab.json`](./data/phase-3-039-ab.json).

| Measure | 2.5H | 039 | Change |
|---|---|---|---|
| Startup, empty folder, ready | 482 ms | 560 ms | +16% |
| Startup, `small.rs`, ready | 595 ms | 688 ms | +16% |
| Startup, 1 MB text, ready | 609 ms | 756 ms | +24% |
| Startup, 10 MB text, ready | 781 ms | 1,012 ms | +30% |
| Startup, one long line, ready | 600 ms | 768 ms | +28% |
| Idle PSS, `small.rs`, whole tree | 249 MiB | 269 MiB | +20 MiB |
| PSS of the `sorite-web` process alone (sustained idle) | 104 MiB | 128 MiB | +24 MiB |
| PSS of the WebKit processes | 143 MiB | 143 MiB | none |
| Idle CPU over 10 s | 0.30 CPU s | 0.33 CPU s | about the same |
| Typing in a 100 kB file, to next frame, p95 | 32 ms | 37 ms | +5 ms |
| Typing in a 900 kB file, to next frame, p95 | 32 ms | 29 ms | −3 ms |
| Typing, bridge round trip, p95 (100 kB, 900 kB) | 5, 7 ms | 3, 5 ms | about the same |
| Stripped binary | 33.5 MB | 61.9 MB | +85% |

**Reading.** Phase 3 made the WebView build start 16–30% slower on this VM. It also added about 24 MiB to the main process's idle memory and nearly doubled the binary. The WebKit processes did not change, and typing latency is within run-to-run noise. The growth comes from the core: Phase 3 added the shared subsystems, 13 bundled extensions, the schemas and the language analysers. Startup and memory were not attributed to individual subsystems in 039. These are regressions to report, not to explain away. They are advisory, and no gate applies.

**Recommendation.** Attribute the startup time and the idle memory per subsystem in Phase 4H, under the existing startup and memory packages (P4H-001 and P4H-007), on physical hardware. This needs no change to Phase 4 scope. The native workbench, which is the target frontend, has its own figures (warm first frame 96–104 ms on the same VM). Those figures are not comparable with the WebView "ready" time.

Not measured in 039: cold start with the page cache dropped, six-language activation, watcher, search and Git costs, cache cleanup, and profiler and monitor overhead beyond the 030 figures. Their earlier figures stay in their package sections of the ledger.

## CI evidence {#ci}

| Run | Commit | Result |
|---|---|---|
| [49765747541](https://github.com/rowan-smith/Sorite/actions/runs/49765747541) | `2f4e19b2` (038 checkpoint) | Every job passed except the java leg (Maven Central HTTP 429 twice, an infrastructure exception). Dev builds were not made. |
| [49787961323](https://github.com/rowan-smith/Sorite/actions/runs/49787961323) | `2bbe6e47` (038 closed) | **Passed completely:** every test job on Linux, macOS and Windows, all eleven real-toolchain legs (java included) and all eight dev builds with their smoke tests. |
| [49784076516](https://github.com/rowan-smith/Sorite/actions/runs/49784076516) | `e7c48bb7` (native queue) | Passed completely, with all eight dev builds. These are the archives that carry the native 038 work. |
| [49798933166](https://github.com/rowan-smith/Sorite/actions/runs/49798933166) | `acbbc662` | Failed only in `acceptance_real`, because of the fixture identity defect ([fixed](#identity-fix)). |
| [49806670212](https://github.com/rowan-smith/Sorite/actions/runs/49806670212) | `81b72e97` (fixture fixed) | Every test job passed, including `acceptance_real` with `ACCEPTANCE_REAL_REQUIRED=1`. Its log shows all six ecosystems' checks and no process left after shutdown. The Documentation build failed on a raw `<engine>` in the language-extensions page `language-analysers.md`, which belongs to that thread. A final extended run follows its fix. |
| [49815167811](https://github.com/rowan-smith/Sorite/actions/runs/49815167811) | `a2573ab5` (final reviewed revision, with the language-extensions fix `8eafc6a2`) | **All 24 jobs passed** on Linux, Windows and macOS, the Java leg and Documentation build included (dev builds not requested). `acceptance_real` ran with `ACCEPTANCE_REAL_REQUIRED=1`: 13 projects, scratch refused, cargo/pytest/VSTest/Maven/CTest 2 passed and 1 failed as written, rust-analyzer E0308, Pyright and TypeScript 2322 diagnostics, 5 repositories with the nested commit, history, monitor attribution, no process left after shutdown. |
| [49867035341](https://github.com/rowan-smith/Sorite/actions/runs/49867035341) | `460bad61` (first reconciled revision: core and native frontend) | Failed: `path_lookups` on three systems (its exception still named `tasks.rs` after the RC-4 move to `tool_runs.rs`) and the new Secret Service step's package install (stale apt index, HTTP 404). Both fixed in `ec1374c8`. |
| [49878130822](https://github.com/rowan-smith/Sorite/actions/runs/49878130822) | `ec1374c8` | Failed: the native test `merge_requests_are_read_when_asked_and_a_comment_is_sent_once_as_shown` on Linux. The native thread found a **real defect**: re-reading the selected change request closed the comment dialog and dropped the draft. Fixed in i1tcbp `2afd884` with a regression test that forces the re-read. The Java leg hit Maven Central HTTP 429 twice; macOS jobs got no runner. |
| [49898027119](https://github.com/rowan-smith/Sorite/actions/runs/49898027119) | **`18d34f33` (reconciled acceptance revision)** | **All 34 test and check jobs passed** on Linux, Windows and macOS, including `acceptance_real`, `tests_real` with `TESTS_REAL_REQUIRED=1`, the Linux Secret Service leg, the native Java, TypeScript and C++ workflows and the Java leg. Attempt 1 failed only on infrastructure: Docker Hub 401 in the licence check's action image, Maven Central HTTP 429 in the Java Gradle test (the third run in a row), and macOS jobs cancelled after waiting about 20 minutes with no runner. The failed jobs passed on attempt 2, unchanged. These are recorded as infrastructure exceptions, not as proof against intermittency. All eight dev builds succeeded and were verified: see [archives](#archives). |
| [50016253779](https://github.com/rowan-smith/Sorite/actions/runs/50016253779) | `f01edb13` (real tools on macOS and Windows, manual job) | Failed on test and job setup, no product defect: on macOS the .NET test's stand-in home hid the runner's own `~/.dotnet`; the C++ step test stepped over a function's last line, where Apple clang lands back in `main`; Sorite (by toolchain precedence) chose Homebrew's Python, which had no debugpy. On Windows the runner has no `unzip`, so netcoredbg was not installed. Fixed in `56aa82d5` ([MV-3](#mv-3)). |
| [50027591970](https://github.com/rowan-smith/Sorite/actions/runs/50027591970) | `56aa82d5` (manual job) | **Real tools passed on macOS and Windows** on attempt 2. Attempt 1: the macOS job got no runner (GitHub capacity), and on Windows `csharp_ls_serves_the_solution` failed once with csharp-ls not initialising within Sorite's 60-second limit (it passed in run 50016253779 and on attempt 2). Recorded as intermittent, not disproved by the rerun. |
| [50163526480](https://github.com/rowan-smith/Sorite/actions/runs/50163526480) | `180a167d` (first candidate after the history rewrite) | Windows `predict_real` passed for the first time. Found three defects, fixed in `6890acc9`: two Windows-only C/C++ unit tests (rooted sanitizer paths, the CMake slash expectation), and a generated keyboard reference that had lost its screenshot. Java legs failed because Maven Central could not resolve `jacoco-maven-plugin` 0.8.16 (infrastructure; it resolves now). Cancelled after these results. |
| [50169233574](https://github.com/rowan-smith/Sorite/actions/runs/50169233574) | **`6890acc9` (acceptance revision, final sequence)** | **Every test and check job passed** on Linux, Windows and macOS, with the macOS and Windows real-tool slices and native workflows (MV-3, [R11]) and all eight dev builds. Attempt 1 had two failures: macOS Rust was cancelled with no runner, and on Windows the native test `the_version_control_tool_window_stages_and_commits` failed. Its root cause is a **test race**: a status refresh started by granting trust shows a note above the change list, which moves the rows between the test finding a row and clicking it. The race reproduces on Linux on demand. Both jobs passed on attempt 2, unchanged. The test-only fix waits for the refresh and for the menu; it is held for after the review so the acceptance revision stays as run. The UI finding (the note can move a row under the pointer) is in [limitations](./limitations.md#found-while-documenting-2026-12-17). |

## Real tools on macOS and Windows {#mv-3}

Review MV-3 asks for every ecosystem's real-tool workflows on macOS and Windows, both through the core and through the native workbench. The owner reopened it on 2026-12-17 (11:16Z) for all six ecosystems plus SQL. **Status: Verified on CI (2026-12-17).** Every supported cell passes on both systems, and the whole matrix passed together on the acceptance revision `6890acc9` ([R11]). The limits are named in the matrix: UBSan with MSVC, .NET debugging on arm64 macOS, Rust debugging with lldb-dap older than LLVM 22 on Windows, and the .NET language server's start when builds run beside it. These are listed under [Limits and outstanding items](#mv-3-limits).

Two manual CI jobs run with the dispatch input `real_tools_other_os` on hosted macOS arm64 and Windows x64 runners:

- `Real tools (os, slice, manual)` runs the core suites in five slices: `langs`, `java`, `javascript`, `cpp` and `tests-debug`.
- `Native workflows (os, manual)` drives the native desktop app (`acceptance_tests`, `acceptance_tools_tests`, `ui_tests::sql`). Its results are recorded in the native trace.

Both jobs install their tools through `.github/actions/real-tools`. Every download is pinned by version and SHA-256, and a missing tool fails the job.

### Matrix {#mv-3-matrix}

**Key:**

- **Pass** links the run that passed.
- **Fail** names an outstanding failure.
- **Unsupported** means there is no upstream tool for that platform.
- **Deferred** is an owner-approved deferral.
- **Not implemented** is a feature that is not built yet.
- **N/A** is a capability the ecosystem does not have.

Each cell covers both the core suite and the native workbench, unless the cell says otherwise. Cells link the run where each item first passed; **every cell was re-run in full on the acceptance revision `6890acc9` ([R11])** and passed there.

| Ecosystem | Capability | macOS arm64 | Windows x64 |
|---|---|---|---|
| Rust | Language server, diagnostics | Pass ([R5]) | Pass ([R5]) |
| Rust | Build, run (Cargo) | Pass ([R5]) | Pass ([R5]) |
| Rust | Tests (cargo test) | Pass ([R6]) | Pass ([R6]) |
| Rust | Debugging (lldb-dap) | Pass ([R6]) | Pass with lldb-dap from LLVM 22.1.8 ([R8], [R9]). **Limitation:** LLVM 20.1.8's lldb-dap exits on its first `scopes` request for a Rust frame, also without Sorite ([R7], [R8]); see [limits](#mv-3-limits) |
| Rust | Native workbench | Pass ([R7]) | Pass, debugging included ([R9]) |
| .NET | Language server (csharp-ls), diagnostics | Pass ([R6]) | Pass, with the test run on its own (owner decision 2026-12-17): about 13 s to start. **Known limitation:** beside concurrent .NET builds csharp-ls missed the unchanged 60 s limit in 4 of 7 runs. Not verified under contention; follow-up in P4H-010 |
| .NET | Build, run, decompile (SDK, ilspycmd) | Pass ([R5]) | Pass ([R5]) |
| .NET | Tests (VSTest, testing platform) | Pass, test debugging named unsupported ([R6]) | Pass ([R6]) |
| .NET | Debugging (netcoredbg) | **Unsupported**: there is no arm64 macOS netcoredbg build; the job names it and does not run it | Pass ([R6]) |
| .NET | Native workbench | Pass ([R7]); debugging is checked to report "netcoredbg was not found" | Pass ([R4]) |
| Python | Language server (Pyright), diagnostics | Pass ([R5]) | Pass ([R5]) |
| Python | Run | Pass ([R5]) | Pass ([R5]) |
| Python | Tests (pytest, unittest) | Pass ([R6]) | Pass ([R6]) |
| Python | Debugging (debugpy) | Pass ([R6]) | Pass ([R6]) |
| Python | Native workbench | Pass ([R4]) | Pass ([R4]) |
| Java | Language server (JDT LS), diagnostics | Pass ([R5]) | Pass ([R5]) |
| Java | Build, run (Maven, Gradle, loose sources), decompile (Vineflower) | Pass ([R5]) | Pass ([R5]) |
| Java | Tests (Surefire, Gradle) | Pass ([R6]) | Pass ([R6]) |
| Java | Debugging | **Deferred** to P4-026 (owner decision D2): java-debug 0.53.1 listens on every interface and is refused; the refusal is checked ([R5]) | Same ([R5]) |
| Java | Native workbench (no debugging) | Pass ([R4]) | Pass ([R4]) |
| JS/TS | Language server (typescript-language-server), diagnostics | Pass ([R4b]) | Pass ([R6]) |
| JS/TS | Install, build, check, run (pnpm workspace) | Pass ([R4b]) | Pass ([R6]) |
| JS/TS | Tests (Jest, Vitest) | Pass ([R6]) | Pass ([R6]), after two fixes: Jest single-test selection (`3525d447`) and the Vitest failure line (`66a78029`) |
| JS/TS | Debugging (js-debug) | Pass ([R4b]) | Pass ([R6]) |
| JS/TS | Native workbench (TypeScript with js-debug) | Pass ([R4]) | Pass ([R4]) |
| C/C++ | Language server (clangd), diagnostics | Pass ([R5]) | Pass ([R9]): CMake builds use Visual Studio's Ninja, which writes the compile database clangd reads. MSVC errors carry columns in CMake and single-file builds; Meson builds keep `cl`'s default (line only) |
| C/C++ | Build, run (CMake, Meson, Make, single file) | Pass ([R5]) | Pass ([R9]), with the MSVC environment Sorite sets up (`cl`, headers, libraries, Windows SDK tools) |
| C/C++ | Sanitizers | Pass: AddressSanitizer and UBSan ([R5]) | AddressSanitizer passes ([R9]). **Unsupported:** UBSan, which MSVC does not have |
| C/C++ | Tests (CTest with GoogleTest, Catch2) | Pass ([R6]) | Pass ([R6]), after the MSVC GoogleTest failure-line fix (`3525d447`) |
| C/C++ | Debugging (lldb-dap), predictions | Pass ([R6]) | Pass ([R8], [R9]), including the stepped predictions checked against the running program. The compiled ground truth (`predict_real`, which needs UBSan) passes with LLVM 22.1.8's Clang and its own UBSan runtime ([R11]); MSVC has no UBSan |
| C/C++ | Native artifacts (listings) | Pass ([R5]) | Pass ([R9]): MSVC-decorated names are demangled (`msvc-demangler`) |
| C/C++ | Native workbench (with debugging) | Pass ([R4]) | Pass ([R9]) |
| SQL | Language intelligence (sorite.sql: diagnostics, outline, folding, keyword completion, formatting) | Pass (workspace tests on every run; native `ui_tests::sql` [R4]) | Pass (same) |
| SQL | Saved plans (PostgreSQL `EXPLAIN` JSON, `.sqlplan`) | Pass (workspace tests) | Pass (workspace tests) |
| SQL | Connections, introspection, query execution, cancellation, results | **Not implemented**: P4-028/P4-029, gated | Same |
| SQL | Build, tests, debugging | N/A | N/A |

[R4]: https://github.com/rowan-smith/Sorite/actions/runs/50063973224
[R5]: https://github.com/rowan-smith/Sorite/actions/runs/50077361411
[R6]: https://github.com/rowan-smith/Sorite/actions/runs/50086624973
[R7]: https://github.com/rowan-smith/Sorite/actions/runs/50099513817
[R8]: https://github.com/rowan-smith/Sorite/actions/runs/50142973092
[R9]: https://github.com/rowan-smith/Sorite/actions/runs/50147504744
[R10]: https://github.com/rowan-smith/Sorite/actions/runs/50153251851
[R11]: https://github.com/rowan-smith/Sorite/actions/runs/50169233574
[R4b]: https://github.com/rowan-smith/Sorite/actions/runs/50068430834

**Runs:**

- [50027591970](https://github.com/rowan-smith/Sorite/actions/runs/50027591970) on `56aa82d5` (Rust, .NET, Python)
- [50049336020](https://github.com/rowan-smith/Sorite/actions/runs/50049336020) on `50b4987c`
- [50063973224](https://github.com/rowan-smith/Sorite/actions/runs/50063973224) on `0335bd33`. The first macOS native run was here.
- [50068430834](https://github.com/rowan-smith/Sorite/actions/runs/50068430834) on `be40a948`
- [50086624973](https://github.com/rowan-smith/Sorite/actions/runs/50086624973) on `66a78029`. The macOS `tests-debug` slice passed in full here.

An earlier pass is not rerun to prove the same thing. A failure is closed only by a later passing run of the same leg.

### What each capability means

| Capability | Checked by |
|---|---|
| Language server | The real server starts for the workspace, then answers hover, completion and definition across modules or packages (`rust_analyzer_…`, `csharp_ls_…`, `pyright`, `jdt_ls_…`, `the_typescript_server_…`, clangd in `cpp_real`). Native: the same server through the editor. |
| Diagnostics | The server's diagnostics, and the tool's own build errors as problems at the right file and line. |
| Build and run | The ecosystem's build tool through Sorite's tasks, then running the built program. Includes refusal in untrusted folders and a missing tool reported as missing. |
| Tests | The test explorer against the real runner: everything, one test, failures again, cancel, stale marking (`tests_real`), plus each suite's structured results. |
| Debugging | A real adapter session that stops at a breakpoint, inspects, steps and ends (`debug_real`), plus prediction checks where they exist. |
| Native workbench | The same workflow driven through the native desktop app. |

### Limits and outstanding items {#mv-3-limits}

**Outstanding.** None. The last item, the Windows C/C++ prediction ground truth (`predict_real`), needed a UBSan toolchain, which MSVC lacks. The image's Clang 20 is older than its MSVC library accepts, and Clang 22 first linked Visual Studio's own build of the UBSan runtime ([R10]). CI now links LLVM 22.1.8's UBSan runtime by full path, with the C runtime it was built for, and the test passes ([R11]). The test and its assertions are unchanged.

**Limitations found and handled (Windows).**

1. **Rust debugging needs lldb-dap from LLVM 22 or later.** LLVM 20.1.8's lldb-dap (the version on the hosted Windows image) stops at the breakpoint and answers `threads` and `stackTrace`. Then it exits (code `0xC0000409`) on its first `scopes` request for a Rust (MSVC, PDB) frame. `tools/ci/dap_scopes_repro.py` sends the same requests without Sorite and gets the same exit ([R8]). LLDB in batch mode reads the same frame. LLVM 22.1.8's lldb-dap answers the request, so no upstream report was needed. CI pins it by version and SHA-256 (`.github/actions/real-tools`). The newest stable release with a Windows installer was 22.1.8; the `clang+llvm` archives carry no lldb. C++ frames worked with both versions.
2. **C/C++ build environment (fixed).** Sorite now gives `cl` the environment a Developer Command Prompt would: `INCLUDE`, `LIB`, the Windows SDK's tools, and Visual Studio's Ninja for new CMake build folders, so CMake writes the compile database. On a run's `PATH`, `cl`'s own folder comes first, because the AddressSanitizer runtime DLL lives there. CMake paths are passed with forward slashes. MSVC has no UBSan, so that sanitizer is unsupported with MSVC.
3. **MSVC name listings (fixed).** Listings demangle MSVC-decorated names with `msvc-demangler` (approved 2026-12-17).
4. **.NET language server start under contention (known limitation, decided).** On Windows, csharp-ls missed Sorite's 60 s start limit in 4 of 7 runs while other .NET builds ran beside it. Run alone, it started and the test passed in about 13 s ([run 50092706818](https://github.com/rowan-smith/Sorite/actions/runs/50092706818)). The owner approved running this test on its own for MV-3 (2026-12-17). The 60 s limit and production behaviour are unchanged, and nothing is claimed about verification under contention. Startup priority, bounded background concurrency, adaptive initialisation, editing that never waits for a server, and a separate contention benchmark are follow-ups in P4H-010 and P4H-009. Running the test on its own is not the permanent fix.

**Not run on Windows (no matrix cell).** `nested_global_json_is_resolved_by_the_dotnet_that_runs` and `builds_use_the_dotnet_that_runs_in_a_terminal` are Unix-only (`#[cfg(unix)]`), and `real_installs_from_the_bundled_catalogue` runs on macOS in this job and on Linux in `core`. This explains the different test counts per system.

**Unsupported.**

- .NET debugging on arm64 macOS: netcoredbg publishes no build for it.
- The jobs name these cells. Core and native tests check that Sorite reports the adapter as missing.

**Deferred and not implemented.**

- Java debugging is deferred to P4-026 (owner decision D2). java-debug 0.53.1 listens on every interface, and the tests check that Sorite refuses it.
- SQL connections, introspection, execution, cancellation and results are P4-028 and P4-029. They are not built, so they have no real-tool workflow to verify.

**Environment.**

- The jobs run on hosted `macos-latest` (arm64) and `windows-latest` (x64) runners.
- CI's Windows lldb-dap comes from LLVM 22.1.8's installer, unpacked with 7-Zip and pinned by SHA-256. Its `liblldb.dll` needs `python311.dll`, so CI puts the pinned official embeddable Python 3.11.9 beside it. The C/C++ prediction ground truth compiles with the same release's Clang, because the image's Clang 20 is older than its MSVC library accepts.
- No physical-hardware result is claimed. Hardware checks are deferred to FINAL-000 (ADR 0098).
- The macOS runners were often unavailable for 20 minutes or more. Those jobs were cancelled without running and are not counted as results.
- x86_64 macOS is not run (MV-5).

## Development archives {#archives}

All eight archives of each run were downloaded and checked on the development VM.

| Check | Run 49787961323 (`2bbe6e47`) | Run 49784076516 (`e7c48bb7`, native queue) |
|---|---|---|
| SHA-256 file matches (`sha256sum -c`) | 8 of 8 | 8 of 8 |
| `devarchive.py verify-dir`: checksum, licence, notices, `BUILD-INFO.json` unsigned and "not a release", lockfile digests, executable present | 8 of 8 ok | 8 of 8 ok |
| Commit in `BUILD-INFO.json` matches the run | yes | yes |
| Notices | WebView: crate list plus the 20 bundled schemas. Native: 416 crates plus the 20 schemas. | same |
| CI smoke test recorded in `BUILD-INFO.json` | 8 of 8 passed (WebView: bridge self-test in the real WebView; native: first frame presented) | 8 of 8 passed |
| CI version check (WebView, no window) | Passed on every target except `x86_64-apple-darwin`, which runs on an arm64 runner and cannot execute it | same |
| Local version and launch (Linux x86_64) | `sorite-web --version` printed `Sorite 0.1.0 · Development build · 2bbe6e470 (WebView workbench, linux x86_64, unsigned)`. The WebView build launched for every A/B workload with no error. The native build ran on Xvfb until stopped after 10 s. | The native build printed `Sorite 0.1.0 · Development build · e7c48bb71` |

The native archive built from this branch has the native workbench as of this branch. It prints the older `axiom 0.1.0` version line. The native 038 work (version line, splash, first launch) is on the native queue's branch, and its archives are in the second column. The executable is named `sorite-native` in both archives. The internal binary name stayed `axiom` until the branding cleanup (backlog P2-6); superseded by the hard rename, after which every archive uses only Sorite names (see the `6890acc9` paragraph above).

**Acceptance revision `6890acc9` (run 50169233574, final sequence).** All eight archives checked on the development VM: SHA-256 files match (`sha256sum -c`), `devarchive.py verify-dir` reports ok, and `BUILD-INFO.json` names commit `6890acc9`, unsigned, with the CI smoke test passed, for **all eight**. Every file and executable uses the Sorite names; no executable contains the earlier working name. Local Linux run: `sorite-web --version` printed `Sorite 0.1.0 · Development build · 6890acc9d (WebView workbench, linux x86_64, unsigned)`, and `sorite-native --version` printed `Sorite 0.1.0 · Development build · 6890acc9d`, with `sorite-preview-host` beside it. The native build launched under Xvfb and kept running until stopped after 15 s. `x86_64-apple-darwin` builds are still not executed (MV-5, deferred to FINAL-000).

**Reconciled revision `18d34f33` (run 49898027119).** These archives carry both queues' work. Checked on the development VM: SHA-256 files match (`sha256sum -c`), `devarchive.py verify-dir` reports ok, `BUILD-INFO.json` names commit `18d34f33`, unsigned, with the CI smoke test passed, for **all eight** archives (the native `x86_64-apple-darwin` build ran on attempt 3, after two cancellations with no macOS runner). Local Linux run: `sorite-web --version` printed `Sorite 0.1.0 · Development build · 18d34f33e (WebView workbench, linux x86_64, unsigned)`, and the native build printed `Sorite 0.1.0 · Development build · 18d34f33e`, with `axiom-preview-host` executable beside it. `x86_64-apple-darwin` builds are still built on arm64 runners and never executed (review MV-5, outstanding).

**Reproducibility.** Archive reproducibility is verified locally: packaging the same binaries twice gives identical archives. Independent binary reproducibility is not verified. No two independent builds of the same commit have been compared.

## Release readiness {#readiness}

**Recommendation: not ready for a public release. Ready for continued development builds on the dev channel.** This is a recommendation for the owner. It is not an acceptance.

What holds:

- Every Phase 3 package is built, and its owner decision is recorded.
- Functional, build and security checks pass in CI on the three systems, with the real tools on Linux.
- The development archives are honest about their status (unsigned, not a release), checksummed and verified.
- The language matrix and the supporting-format matrix are current, and every cell names its evidence.

What blocks a release, beyond the outstanding verification above:

- No physical-hardware results: performance, IME, screen readers, DPI, GPU, keychains and console windows on Windows.
- The WebView build (the production default under ADR 0029 at the time; the native workbench is the default desktop IDE since 2026-12-17, ADR 0098) starts 16–30% slower and uses about 24 MiB more than at 2.5H on the VM.
- Installers, signing, notarisation and update notifications are not built. They are Phase 4H, per ADR 0097.
- The branding cleanup (P2-6) and the preview-channel approval, which the owner gives per build, are still to do.

The owner answered the three questions this page asked; see [Owner decisions](#decision). Only dev-channel builds continue.

## Review corrections (2026-12-16) {#review-decisions}

The owner accepted the [independent review](./phase-3-independent-review.md) and its findings, without granting final Phase 3 or native frontend acceptance. The core corrections:

| Finding | Correction |
|---|---|
| CB-1 (mixed test never passed in CI) | Already fixed before the decision: extended run [49815167811](https://github.com/rowan-smith/Sorite/actions/runs/49815167811) on `a2573ab5` passed `acceptance_real` with `ACCEPTANCE_REAL_REQUIRED=1`. The final evidence is the run on the reconciled revision. |
| CB-2 (no integrated revision) | The native frontend branch is merged into `claude/project-thread-yyz7ay`; full extended CI and the eight dev builds run on that revision ([CI evidence](#ci)). |
| RC-1 (fixture identity) | Fixed in `31d31ce3`: repository-local synthetic identity, no runner configuration used, assertions and production identity handling unchanged. |
| RC-2 (silent skips) | `tests_real` now has `TESTS_REAL_REQUIRED=1`, set in CI. The audit of every real-tool suite found more silent legs in `tests_real`: test debugging through lldb-dap and netcoredbg, debugpy and Gradle were skipped without a word, and the CI slice had no debug adapters installed. The adapters are now installed there and every leg is required. `coverage_real`, `dependencies_real`, `packages_real`, `profiling_real`, `project_templates` and `acceptance_real` already had required switches set in CI; the language suites (`*_real.rs`) fail when a tool is missing. `system_store` gained `SYSTEM_STORE_REQUIRED` for the Linux leg. Fixture tests that skip without an incidental tool (for example Python in `artifacts.rs`) are not real-tool acceptance suites. |
| RC-3 (overstated claims) | Corrected: Java debugging (019 row, ledger, language matrix: real Java debugging deferred to P4-026), the five-repository comment, the inventory wording (declared, not measured: AD-4) and the secrets row. The native trace's accessibility-tree wording is corrected on the native branch. |
| RC-4 (subsystem isolation) | `no_subsystem_imports_another` checks all 23 subsystems, ignoring only the composition root's `impl Ide` blocks. `every_subsystem_is_checked` fails when a new `impl Subsystem` is not listed. Stateless tool-run helpers moved to the neutral `tool_runs` module. Seven shared-vocabulary allowances are listed with reasons, and an unused allowance fails. Resolving them is the findings register SI-1 to SI-7 in P4-040. |
| D2 (Java debugging) | Real Java debugging and stepped Java prediction are an approved deferral to P4-026, with the investigation options and unchanged security requirements recorded there. |

### Linux Secret Service {#secret-service}

The real-toolchains `core` slice starts its own D-Bus session with `dbus-run-session`, unlocks a gnome-keyring with a throwaway password and runs `system_store` with `SYSTEM_STORE_REQUIRED=1`. Nothing of the runner's own session is used. Locally (Linux x86_64 VM, gnome-keyring 46) the test kept, read and deleted a secret through the Secret Service; without a session bus it fails, as required.

## History rewrite (2026-12-17) {#history-rewrite}

On 2026-12-17 (18:08Z) the owner authorised a one-time history rewrite. It supersedes the FU-2 decision ("no history rewrite") for this branch only. Every commit on `claude/project-thread-yyz7ay` after `main` now has the owner's Rono identity as author and committer. The procedure:

1. All workers stopped. The only refs were `main` and `claude/project-thread-yyz7ay`; there were no tags.
2. Verified Git bundles of the old history were made before the rewrite, and the heads recorded: branch `25db74b9`, `main` `77b2f939`.
3. `git filter-repo` ran on `main..claude/project-thread-yyz7ay` only, with a mailmap and `--preserve-commit-hashes`. `main` and its GitHub-signed merges were not touched.
4. Checks on the result:
   - 1,026 commits, all with Rono as author and committer.
   - The same 134 merges, and every commit has the same parents (mapped through the rewrite).
   - Every commit's tree is identical to the original, so no file changed.
   - Every commit message is byte-identical, including hashes quoted in messages. No AI attribution or co-author trailers were found, and third-party attribution is unchanged.
5. The branch was force-pushed with a lease on `25db74b9`. The new head is `c079b37e`.

**Old evidence keeps its original revisions.** Every commit hash on this page and in the ledgers before this section names the pre-rewrite commit that CI ran, for example `18d34f33` (now `6a3b01b8`), `2bbe6e47` (now `caeb54a0`) and the rename revision `f0dab02f` (now `492eb0c9`). The trees are identical, so each result applies unchanged to the mapped commit. The full map is in [`history-rewrite-2026-12-17.txt`](pathname:///evidence/history-rewrite-2026-12-17.txt). Archives built before the rewrite still name the old commit in `BUILD-INFO.json`.

## Owner decisions (2026-12-16) {#decision}

1. **Perf on Linux.** The development VM is accepted as a capable Linux machine for **functional** perf verification. The three real perf tests passing with `PERF_CAPABLE_REQUIRED=1` satisfy that specific requirement. This does not waive physical-hardware performance verification, and does not establish hardware-counter support. Conditions of the passing run:
   - Machine: development VM, Firecracker guest, kernel `6.18.44-fc-v2641`, 4 vCPU, running as root.
   - Kernel setting: `perf_event_paranoid` = 2.
   - Tool: perf 6.8.12.
   - Event: the software `cpu-clock` event; no hardware counters were used.
   - Tests: `a_rust_binary_is_sampled_by_perf_and_its_hot_function_opens_at_its_line`, `a_c_program_is_sampled_by_perf_and_its_hot_function_opens_at_its_line` and `a_cancelled_perf_recording_leaves_nothing`. All three passed in 16 s (`cargo test -p ide-core --test profiling_real -- --ignored --test-threads=1 perf`).
2. **P2-8** moved to P4H-014 ([above](#p2-8)).
3. **Independent reconciliation.** A separate review thread reconciles requirements and evidence across Phase 3, Phase 3A and the native frontend. The owner-run kit is exercised separately on available physical hardware.
4. **Performance.** The regression findings are accepted as accurately reported. They are not accepted as permanent outcomes. The startup, resident-memory and binary-size attribution requirements are recorded as amendments in P4H-001, P4H-004, P4H-007 and P4H-012. Those amendments keep the two builds as comparable baselines and report executable footprint apart from resident memory.
5. **Fixture defect** in the mixed workspace test: see [the next section](#identity-fix).
6. **Not authorised.** Phase 4, a switch of the production frontend, a merge into `main`, tags and publication each need separate owner approval.
