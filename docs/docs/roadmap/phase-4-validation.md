---
title: Phase 4 validation
---

# Phase 4 validation

:::info[In progress]

Authorised by the owner on 2026-12-18 ([owner brief](./phase-4.md#authorisation)). Baseline: `main` at `b2cf944c`, the Phase 3 squash merge. Requirements: [Phase 4](./phase-4.md); inherited items: [Phase 4 handoff](./phase-4-handoff.md). A package is marked done only with the evidence in its section below. Performance figures are advisory and never a gate.

:::

## Integrated baseline {#baseline}

| Item | Value |
|---|---|
| Integrated baseline | `b2cf944c2a8f9222fab51e27af05fb42ac0dc802` on `main`: "Phase 3: Feature expansion, native workbench, platform foundations and Sorite branding (#5)", squash-merged by the owner on 2026-12-18 |
| Phase 3 pull request head | `ec123255` (pull request #5); its tree is identical to `b2cf944c`'s |
| Accepted Phase 3 revision | `29b47db9` ([acceptance](./phase-3-acceptance.md#owner-final-acceptance)) |
| Difference between `29b47db9` and `ec123255` | One commit, the owner-acceptance closeout: 11 documentation and queue files (103 insertions, 109 deletions), no source code |
| Phase 4 branch | `claude/project-thread-d20nhx`, created from `b2cf944c` |
| Development history | Preserved, not rewritten: the full Phase 3 history is reachable from the pull request ref `refs/pull/5/head`; pre-rewrite hashes in earlier evidence map through `/evidence/history-rewrite-2026-12-17.txt` |

Equivalence check (2026-12-18):

```sh
git fetch origin main refs/pull/5/head:refs/remotes/pr5
test "$(git rev-parse pr5^{tree})" = "$(git rev-parse origin/main^{tree})" && echo SAME   # SAME
git log --oneline 29b47db9..pr5                                                           # ec123255 only
git diff --stat 29b47db9 pr5                                                              # 11 files, docs and queue only
```

Post-merge CI on `main`: see [post-merge CI](#post-merge-ci).

## Reconciliation (2026-12-18) {#reconciliation}

Reviewed: AGENTS.md, `.skills/README.md`, ADR 0098 and the frontend ADRs it amends, the [handoff](./phase-4-handoff.md), the Phase 4 queue and its DS, EM, AG and AW queues, and the [remaining roadmap](./remaining-roadmap.md).

**Outdated frontend statements corrected.** Pages that still described the WebView as the default or the native app as "the egui fallback":

| Page | Correction |
|---|---|
| [Phase 4](./phase-4.md) | Status in progress; principle now names the native workbench as default and the WebView as the browser and cloud foundation; owner brief added |
| `next-impl/phase-4/README.md` | Invariant on frontends follows ADR 0098; amendment 2026-12-18 with the owner's standing requirements |
| `next-impl/README.md` | Phase 4 marked authorised; the frontend feasibility track marked historical |
| `next-impl/native-frontend/README.md` | Default-frontend rule records the 2026-12-17 switch |
| [Remaining roadmap](./remaining-roadmap.md) | State table, decision table and confirmed decisions follow ADR 0098 |
| [Platform overview](../architecture/platform/overview.md), [extension platform](../architecture/platform/extension-platform.md) | Frontend roles |
| [History and file operations](../architecture/history-and-file-operations.md), [toolchains](../architecture/toolchains.md) | The native workbench has the Local History view and the Development Environment page |
| [Limitations](./limitations.md) | Native editor section renamed (anchor kept); engineering line names the native snapshot tests |

The rest of the [limitations](./limitations.md) page is still organised around the WebView editor; restructuring it around the native default belongs to the Phase 4 documentation pass (P4-001 review, [debt list](#p4-001)).

**Carried forward.** Every item in the [handoff](./phase-4-handoff.md#carried-requirements-and-approved-deferrals) keeps its destination. In addition:

- Unsafe-policy packages UP-004 to UP-007 (`next-impl/unsafe-policy/`) remain open and are taken by the owner of the shared crates when their prerequisites are met ([ADR 0064](../adr/0064-unsafe-rust-exception-policy.md)).
- The known defects listed in the handoff are triaged in P4-001.

## Post-merge CI {#post-merge-ci}

`main` at `b2cf944c`: CI run [50291461981](https://github.com/rowan-smith/sorite/actions/runs/50291461981) passed (Plan, Rust on Linux, macOS and Windows, WebView candidate, preview hosts on three systems, unsafe boundary check, licences and advisories, CI result). The Documentation workflow on the same commit passed. Manual jobs (real tools on macOS and Windows, native workflows, dev builds) were not part of the push run; their last results are the Phase 3 acceptance runs.

## P4-001: Phase 3 reconciliation, architecture review and dogfooding corpus {#p4-001}

**Result:** done (see [limits](#p4-001-limits)). P4-001 delivers no product features. It adds the corpus, the runner, the Phase 3 performance baseline, the requirement trace, the review and the competitor checks. The [reconciliation](#reconciliation) above is part of it.

**Changed files:** `tools/perf/src/corpus.rs` (new: the runner and its self-test), `tools/perf/src/main.rs` (`--corpus` options), `tools/perf/corpus.toml` and `tools/perf/corpus.py` (new: manifest, fetch, measure, run), `tools/ci/test_corpus.py` (new), `.github/workflows/ci.yml` (manual `corpus` job), docs: [dogfooding](../development/dogfooding.md) (new), [benchmarking](../development/benchmarking.md), [CI strategy](../testing/ci-strategy.md), [differentiation](./differentiation.md#verification), this ledger; queue amendments in `next-impl/phase-4/` (002 to 004, 012, 016 to 018, 023, 025, 026, 029, 036, 037, 040), `phase-4h/015`, `phase-5/013`, `014` and `016`.

**Decisions:**
- The runner is a mode of `sorite-perf`, which already drives `ide_core::Ide` headlessly, rather than a second automation stack. The session-host protocol was not needed: the runner calls the same core the session host wraps.
- Corpus repositories are opened restricted unless `--trust` is given; fetching needs `--allow-network`; the cache must be outside the repository.
- The corpus runs on demand and in a manual CI job on three systems, never on pushes.

### Corpus {#p4-001-corpus}

Twenty pinned repositories and one multi-root set ([dogfooding corpus](../development/dogfooding.md)): small, medium and large for each of the six ecosystems, Apache Arrow as the polyglot monorepo, and Sorite at `b2cf944c`. The 14 CI-tier entries were fetched and measured on 2026-12-18; the six large manual entries were resolved and pinned but not fetched.

### Phase 3 performance baseline {#p4-001-baseline}

The reference that Phase 4 changes are measured against. Advisory, never a gate.

**Conditions.** Development VM: Linux 6.18 x86_64 (Ubuntu 24.04 userland), 4 vCPU Intel Xeon at 2.3 GHz, 15.7 GiB, no GPU, Xvfb at 1280×800, software rendering (glow on Mesa). Product code is that of `b2cf944c`; the binaries were built from the P4-001 working tree, whose only code changes are in `tools/perf`. Release profile (thin LTO, one codegen unit, line tables), Rust 1.97.0. **Virtual machine figures, never hardware results** (hardware runs are FINAL-000).

**Native workbench** (`tools/native-frontend/kit.py run --native target/release/sorite --tools experiments/native-frontend/target/release --runs 5 --machine virtual`; raw: [`phase-4-001-native-kit.json`](./data/phase-4-001-native-kit.json)). Timings inside the app unless marked external.

| Measure | Median of runs | Range | Runs |
|---|---|---|---|
| Warm start, first frame presented (`small.rs`) | 123 ms | 118–219 ms | 5 |
| Warm start, editable document | 122 ms | 117–217 ms | 5 |
| Process tree PSS at first usable frame | 129 MiB | 127–129 MiB | 5 |
| Typing in a 100 KB Rust file: UI pass per frame, p95 | 1.33 ms | 1.29–1.34 ms | 5 × 200 keys |
| Typing: frame CPU, p95 | 2.75 ms | 2.62–2.86 ms | 5 × 200 keys |
| Typing: syntax re-parse, p95 | 2.37 ms | 2.04–2.71 ms | 5 × 200 keys |
| Idle process tree PSS after 12 s (`small.rs`) | 129 MiB | — | 1 |
| Open 50 files, per file p95 | 19.8 ms | 17.9–20.7 ms | 5 (peak PSS 154 MiB) |
| Tab switch p95 | 10.2 ms | 10.0–10.9 ms | 5 (peak PSS 156 MiB) |
| Page scroll p95 | 10.3 ms | 10.2–11.1 ms | 5 (peak PSS 173 MiB) |
| Typing in a large file p95 | 9.9 ms | 9.5–10.6 ms | 5 (peak PSS 153 MiB) |
| Typing in a long line p95 | 15.4 ms | 15.3–16.0 ms | 5 (peak PSS 141 MiB) |
| Typing into a split, p95 | 12.1 ms | 11.2–12.6 ms | 5 (peak PSS 174 MiB) |
| Typing with several carets p95 | 10.8 ms | 9.4–11.0 ms | 5 (peak PSS 172 MiB) |
| Idle CPU over 10 s (workload `idle`) | 170 ms | 160–180 ms | 5 |
| Terminal flood, frame interval p95 | 14.0 ms | — | 5 |
| External: spawn to first pixels / text shown (xready) | 108 / 318 ms | — | 1 |

**Cold and warm start with a restored session** (`slow_start.py make` then `slow_start.py perf --runs 5`, with `--cold` dropping the page cache first; 24 reopened files of 8 MiB; raw: [`phase-4-001-slow-start.json`](./data/phase-4-001-slow-start.json)):

| Measure | Cold, median (range) | Warm, median (range) |
|---|---|---|
| First visible frame | 204 ms (194–238) | 112 ms (106–119) |
| Usable: every reopened tab read | 458 ms (456–535) | 350 ms (337–360) |
| Process tree PSS then | 415 MiB | 400 MiB |
| Splash shown | yes, every run | yes, every run |

**Headless core on the corpus, restricted** (`corpus.py run --machine virtual`, two runs; raw: [run 1](./data/phase-4-001-corpus-restricted-run1.json), [run 2](./data/phase-4-001-corpus-restricted-run2.json)). Run 2 is shown; between the runs, step times differed by under 10% except where they are under 5 ms or on the multi-root set (search 31 and 54 ms). Idle CPU is the whole process tree over 10 s, with 10 ms resolution. No language server or workspace program ran.

| Entry | Files | MiB | Open | File list | Projects | Search (files, matches) | Open first file | Idle CPU per 10 s | PSS files open | PSS after close |
|---|---|---|---|---|---|---|---|---|---|---|
| sorite | 2318 | 36.5 | 9 ms | 40 ms | 16 ms (23) | 256 ms (2318, 5) | 45 ms | 10 ms | 45.5 MiB | 46.0 MiB |
| rust-small | 25 | 0.3 | 7 ms | 3 ms | 2 ms (2) | 4 ms (25, 30) | 26 ms | 0 ms | 30.8 MiB | 31.3 MiB |
| rust-medium | 231 | 3.2 | 9 ms | 5 ms | 2 ms (2) | 20 ms (230, 24) | 21 ms | 20 ms | 30.4 MiB | 31.5 MiB |
| dotnet-small | 224 | 0.6 | 9 ms | 5 ms | 2 ms (2) | 13 ms (224, 171) | 49 ms | 10 ms | 33.0 MiB | 33.1 MiB |
| dotnet-medium | 1176 | 16.0 | 8 ms | 9 ms | 2 ms (1) | 84 ms (1176, 2081) | 59 ms | 10 ms | 36.7 MiB | 38.0 MiB |
| java-small | 320 | 2.4 | 8 ms | 11 ms | 15 ms (1) | 25 ms (320, 11) | 10 ms | 10 ms | 28.2 MiB | 28.3 MiB |
| java-medium | 755 | 10.7 | 8 ms | 9 ms | 29 ms (1) | 63 ms (755, 3) | 22 ms | 10 ms | 32.5 MiB | 35.3 MiB |
| js-small | 116 | 1.3 | 8 ms | 3 ms | 2 ms (1) | 21 ms (116, 149) | 32 ms | 20 ms | 26.2 MiB | 26.3 MiB |
| js-medium | 216 | 0.7 | 9 ms | 7 ms | 2 ms (1) | 17 ms (216, 415) | 11 ms | 20 ms | 25.5 MiB | 25.5 MiB |
| python-small | 130 | 4.2 | 10 ms | 3 ms | 2 ms (1) | 17 ms (128, 3) | 11 ms | 20 ms | 26.6 MiB | 26.9 MiB |
| python-medium | 236 | 1.7 | 8 ms | 5 ms | 3 ms (4) | 19 ms (236, 2) | 11 ms | 10 ms | 25.9 MiB | 26.1 MiB |
| cpp-small | 148 | 3.1 | 8 ms | 3 ms | 5 ms (8) | 20 ms (148, 52) | 85 ms | 10 ms | 89.1 MiB | 36.4 MiB |
| cpp-medium | 1685 | 22.4 | 9 ms | 15 ms | 5 ms (13) | 102 ms (1402, 5000 (capped)) | 75 ms | 0 ms | 39.2 MiB | 39.2 MiB |
| polyglot-monorepo | 5389 | 63.8 | 9 ms | 57 ms | 18 ms (20) | 241 ms (2650, 5000 (capped)) | 42 ms | 170 ms | 46.9 MiB | 56.7 MiB |
| set:multi-root | 786 searched | — | 13 ms | 13 ms | 11 ms (7) | 54 ms (786, 37) | — | 0 ms | 29.9 MiB | 31.1 MiB |

**Semantic readiness** (`corpus.py run --trust --only …`, isolated VM; two runs, see below). "Service running" is measured after the files are open and their syntax is ready; readiness is the first workspace-symbol answer that names the entry's symbol, a lower bound for full indexing. Memory includes the language servers and the processes they start (rust-analyzer runs `cargo check`).

| Entry | Server | Service running, since workspace open | Readiness: first symbol answer naming the symbol, since open | Process tree PSS at readiness | Tree CPU in the next 10 s |
|---|---|---|---|---|---|
| rust-small | rust-analyzer | 0.06 s | 2.8 s | 802 MiB | 0.8 s |
| rust-medium | rust-analyzer | 0.07 s | 2.9 s | 956 MiB | 0.5 s |
| python-small | Pyright | 0.28 s | 1.5 s | 228 MiB | 0.0 s |
| python-medium | Pyright | 0.20 s | 1.6 s | 268 MiB | 0.0 s |
| js-small | typescript-language-server | failed: no TypeScript in the workspace | — | — (a server was exiting) | 0.0 s |
| js-medium | typescript-language-server | failed: no TypeScript in the workspace | — | — (a server was exiting) | 0.0 s |
| cpp-small | clangd 18 | 0.13 s | 1.1 s | 309 MiB | 1.1 s |
| cpp-medium | clangd 18 | 0.21 s | no answer naming it within 5 min | 291 MiB | 0.0 s |
| sorite | rust-analyzer | 0.38 s | 11.0 s | 4006 MiB | 2.0 s |

Run 2 is shown ([raw](./data/phase-4-001-corpus-trusted-run2.json)). Run 1 ([raw](./data/phase-4-001-corpus-trusted-run1.json)) timed readiness from the service start rather than from workspace open, without C/C++, and left `cargo check` output in the Rust checkouts, so rust-analyzer started warm in run 2 (ripgrep: 7.4 s and 1.5 GiB in run 1, 2.9 s and 0.96 GiB in run 2; treat the Rust rows as warm). clangd answered no workspace-symbol query naming `basic_json` in nlohmann/json, a header-only library opened without a compilation database. The TypeScript rows are finding R-16.

**Not measured here, with the reason:** Java and .NET semantic readiness (jdtls and csharp-ls are not installed on this VM; their start-up is covered by the Phase 3 real-tool suites on CI); WebView workbench (its Phase 3 figures stand: [advisory comparison](./phase-3-acceptance.md#ab)); external key-to-pixel latency (`xlatency` timed out on all 5 samples under Xvfb, so no value); the six large corpus entries; macOS and Windows memory (the runner reads PSS only on Linux; see the CI table below).

**What the baseline shows** (each item is carried to its package in the review below): idle CPU is not zero in either the native app (170 ms per 10 s) or a restricted core session on a large repository (170 ms on Arrow); memory does not drop after documents close; search is capped at 5,000 matches on the largest entries; language servers dominate memory (rust-analyzer 0.96 to 1.5 GiB on ripgrep, 4.0 to 4.3 GiB on Sorite); the slow-start fixture reports usable only after every reopened tab is read.

**CI runners (restricted, manual `corpus` job).** Run [50306595374](https://github.com/rowan-smith/sorite/actions/runs/50306595374) on `d0379f4c`, dispatched after the push; all three legs passed and uploaded their results. One run each, so these are single samples (`median_ms` of one). Memory is not reported on macOS and Windows (the runner reads PSS from `/proc`).

| Entry | Linux open / search | macOS open / search | Windows open / search |
|---|---|---|---|
| sorite (2,318 files) | 11 / 100 ms | 107 / 229 ms | 335 / 648 ms |
| rust-small | 8 / 2 ms | 34 / 26 ms | 586 / 8 ms (first entry, cold) |
| rust-medium | 10 / 11 ms | 56 / 85 ms | 28 / 59 ms |
| dotnet-medium | 8 / 40 ms | 34 / 200 ms | 23 / 211 ms |
| java-medium | 7 / 35 ms | 48 / 169 ms | 22 / 237 ms |
| cpp-medium | 8 / 55 ms | 14 / 379 ms | 25 / 361 ms |
| polyglot-monorepo (arrow) | 9 / 123 ms | 15 / 482 ms | 30 / 787 ms |
| set: multi-root | 11 / 32 ms | 90 / 197 ms | 29 / 227 ms |

Text search on the macOS and Windows runners is 3 to 7 times slower than on the Linux runner for the larger entries; one sample each, so this is a lead for P4-002 (search and indexing) rather than a finding. Linux runner PSS with files open was 26 to 63 MiB. The Linux process lists show `rustc`, `cmake` and `python3` next to `sorite-perf` in restricted runs: toolchain discovery's `--version` probes, run from the temporary folder (traced with `strace -f -e execve,chdir` on this VM), not workspace programs (R-17).

### Requirement trace {#p4-001-trace}

Status of every Phase 4 package against what Phase 3 delivered, read from the [Phase 3 ledger](./phase-3-validation.md), the [acceptance trace](./phase-3-acceptance.md#trace) and the code at `b2cf944c`. "Partial" means Phase 3 delivered a part that the package builds on; the package file carries an "Amendment 2026-12-18: P4-001 reconciliation" where that changes its scope. No package is complete before Phase 4.

| Package | Status | What exists (evidence) | Remaining or gap |
|---|---|---|---|
| P4-002 Semantic fact model | Partial | Revision-tied server results, stale ones dropped (Phase 3 012, ADR 0041, `ide-core` `semantics.rs`) | Authority, provenance, confidence and freshness contract; ready, partial, stale, unavailable states |
| P4-003 Persistent index store | Missing | Nothing persisted; file list and search are in memory (003, ADR 0031) | Store chosen on the corpus |
| P4-004 Indexing coordinator | Partial | Bounded background pool and scan limits (`background.rs`), watcher with overflow (003), idle unloading (030) | Coordinator, prioritisation, incremental invalidation, status; idle CPU finding below |
| P4-005 File, path and text indexes | Partial | Unindexed streaming search with scopes (003, 004); quick-open list | Indexes, with the scan kept as fallback |
| P4-006 Symbol and reference indexes | Partial | Workspace symbols and references from servers only (`symbols.rs`, 012) | Server-independent symbol index; labelled approximate references |
| P4-007 Logical project model | Partial | Provider discovery of projects and tasks; dependency graph (028); targets | One logical model shared by consumers |
| P4-008, P4-009 Project model providers | Partial | Static discovery for all six ecosystems (013D, 014 to 017) | Evaluated models with consent; groups, targets, source sets |
| P4-010 Workspace lifecycle | Partial | Tab restore and conditional splash (038), unsaved-change recovery, idle service unloading (030) | Progressive restore, metadata reload, contributed tabs (AW-002) |
| P4-011 Solution-wide navigation | Partial | Definition, references, implementations and workspace symbols per server (012) | Cross-project and cross-root results with exact and approximate separated |
| P4-012 Hierarchies | Partial | Call and type hierarchies, implementations (012); decompiled and generated documents (021 to 025) | Inheritance trees, source and test, dependency sources, generated markers |
| P4-013 Refactoring transactions | Partial | Reviewed proposals, resource transactions, undo (004, ADR 0016) | Workspace journal, revision validation across files, rollback |
| P4-014 Refactoring operations | Partial | Server code actions for extract, rename, safe delete, imports, all reviewed (012) | Catalogue by provider capability on the P4-013 engine |
| P4-015 Cross-language relationships | Partial | Embedded SQL and regular-expression regions; AI cross-language context | Relationship discovery and navigation |
| P4-016 Inspection framework | Partial | Profiles, severities, rules and suppressions (`inspections.rs`); engineering inspectors (SQL plan) | Explanations, batch fixes, workspace-wide incremental runs |
| P4-017 Dead code and unused dependencies | Partial | Unused imports through servers (012) | Everything else |
| P4-018 Advanced search and replace | Partial | Include and exclude scopes; replace as reviewed proposal (003, 004) | Other scopes, dependency search, history, per-match inclusion |
| P4-019 Structural and semantic search | Missing | — | All |
| P4-020 to P4-022 Framework intelligence | Missing | Only what language servers provide | Framework contract and modules |
| P4-023 Advanced editor | Partial | Phase 3 011 and 012, the native editor (NF-001 to NF-029): carets, folding, templates, sticky scroll | Structural selection, postfix, large documents; two carried defects |
| P4-024 Testing maturity | Done | Test explorer, coverage, opt-in continuous testing (026, 027) | Persistent index, history, flaky evidence, impacted tests |
| P4-025 Profiling maturity | Done | Profilers in six ecosystems (031 to 033) | Memory, GC and threads (approved deferral from 032), comparison, persistence |
| P4-026 Debugging maturity | Done | Logpoints, conditional, function and data breakpoints, attach, concurrent sessions (019) | Tracepoints, Python module launch, loopback endpoint attach, source labels ([P4-026](#p4-026)); Java, hot reload, js-debug features and visualisers carried |
| P4-027 Predictive debugging | Done | Prediction in six ecosystems (020) | Hazards from the languages' analysers joined with observed values, inputs classed observed/static/speculative, predicted state, suggested breakpoints ([P4-027](#p4-027)) |
| P4-028, P4-029 Database | Gated | `sorite.sql` language, embedded SQL, plan inspector (no connections) | Owner approval needed |
| P4-030 Change impact | Done (experimental) | Inputs exist: VCS diffs (007), dependency graph (028), tests (026) | Changed declarations, public API changes, dependent projects and files, affected tests and upgrade previews, each with its basis; corpus precision and recall published ([P4-030](#p4-030)) |
| P4-031 Architecture views | Done | Dependency graph view (028) as input | Project and package graph with cycles, boundary rules with schema, violations in Problems and the editor; no module view (no provider supplies imports) ([P4-031](#p4-031)) |
| P4-032 Code evolution | Done | History, annotations, graph (009) | Symbol-level history, change frequency, co-change, review links; ADR 0094 D2 to D4 (neutral filters, legacy statuses, bound review operations); D1 OAuth waits for its design ([P4-032](#p4-032)) |
| P4-033 Repository-aware AI | Done | Index-first retrieval, declaration, affected-tests and framework sources, confidence classes, index tools ([ledger](#p4-033)) | Database metadata (P4-028/029 gated) |
| P4-034 AI workflows | Done | Citation checks, evidence list, Review with Evidence, Explain Architecture, Document Code ([ledger](#p4-034)) | Graph-edge citations; generated tests are not run by the workflow |
| P4-035 Extension API maturity | Partial | Declarative extensions, contracts (Phase 3A), EM Stage A | Versioned APIs, dependencies, contribution points; EM-007 to EM-016 first |
| P4-036 Executable runtime | Partial | Evaluation page ([extension runtime evaluation](./extension-runtime-evaluation.md)) | Prototype; PV-13 containment (carried) |
| P4-037 Toolchain maturity | Partial | Discovery, resolution, managed installs, settings (013A to 013E) | Health checks, environment config, build-system discovery; two carried defects |
| P4-038 Containers | Missing | — | Development containers, container targets (Docker work is the DS queue) |
| P4-039 Remote development | Partial | Workspace service boundary and local assumptions documented (NF) | Contract and assessment; gated beyond that |
| P4-040 Reliability | Done | Recovery of unsaved work, supervised restarts, damaged stores, two windows, a three-hour run ([ledger](#p4-040)) | Low memory and slow disks for stores other than conversations were not tried |
| P4-041 to P4-043 | Not started | Process packages | — |
| DS, EM, AG, AW queues | Not started (EM Stage A done in Phase 3) | Plans and ADRs accepted | At their positions in the queue |

The owner's numbered specification lives in the planning thread; the repository holds the condensed map in [Phase 4](./phase-4.md), which this trace follows section by section through its packages.

### Architecture and debt review {#p4-001-review}

Since the 2.5H baseline, at `b2cf944c`. Each finding has a disposition; none is a confirmed P0 defect, so P4-001 makes no product fix.

| # | Finding | Evidence | Disposition |
|---|---|---|---|
| R-1 | No persistent intelligence: every session rediscovers files, projects and symbols, and semantic answers exist only while a language server runs | Trace above; corpus runs re-list every repository | P4-003 to P4-006 (the core of Phase 4) |
| R-2 | Idle CPU in a restricted session grows with repository size (polyglot entry far above the others) | [Baseline](#p4-001-baseline), idle row | P4-004 investigates before adding a coordinator; P4H-009 |
| R-3 | Memory is not returned after documents close | Baseline, "closed" memory equals "idle" | P4H-006 (allocator), P4-040 (long sessions) |
| R-4 | Search stops at 5,000 matches on large repositories, by design, with a truncation notice | Corpus: cpp-medium, polyglot | P4-005, P4-018 (indexed search and result paging) |
| R-5 | Phase 3 regressions against 2.5H in the WebView build: startup +16–30%, idle memory +20 MiB, binary nearly doubled, not attributed per subsystem | [Phase 3 advisory performance](./phase-3-acceptance.md#ab) | P4H-001, P4H-004, P4H-007, P4H-012; Phase 4 packages measure against the new baseline |
| R-6 | Seven cross-subsystem type uses allowed in the isolation check (SI-1 to SI-7) | [RC-4](./phase-3-acceptance.md#review-decisions) | P4-040 |
| R-7 | Large composition files: `ide-core` `session.rs` (4,990 lines), native `app.rs` (4,039), WebView host `app.rs` (3,819), `semantics.rs` (3,571) | `wc -l` | New Phase 4 features go into subsystems (ADR 0054), never into these files; split `semantics.rs` when P4-002 migrates it |
| R-8 | Background work competes with language-server start on busy machines (csharp-ls on Windows) | [MV-3 limits](./phase-3-acceptance.md#mv-3-limits) | P4H-009, P4H-010; P4-004 gives interactive work priority from the start |
| R-9 | Language-server results are trusted as authoritative without a recorded basis | 012 design | P4-002 |
| R-10 | Unsafe-policy packages UP-004 to UP-007 still open | `next-impl/unsafe-policy/` | Shared-crate owner, when prerequisites are met (ADR 0064) |
| R-11 | Dependabot updates for the frozen experimental hosts (`apps/desktop-web/hosts/tauri2-servo`) and the docs site fail to build | Dependabot runs on 2026-12-18 | Recorded; the experimental hosts are not part of mandatory CI. Review at P4-041 |
| R-12 | The [limitations](./limitations.md) page is still organised around the WebView editor | Reconciliation above | Phase 4 documentation pass (P4-043 Documentation row) |
| R-14 | The experiment workspace's lockfile (`experiments/native-frontend/Cargo.lock`) is out of date after the rename: `cargo build --locked` there fails, so `xready` and `xlatency` were built without `--locked` and the lockfile change discarded | This baseline | Refresh the lockfile with the next native measurement package (P4H-001); experiments stay outside mandatory CI |
| R-15 | The slow-start fixture reports usable only after every reopened tab is read (350 ms warm, 458 ms cold, against a first frame at 112 and 204 ms); whether the active document accepts input earlier was not checked | [Baseline](#p4-001-baseline) | P4-010 (progressive restore, under the owner's instant-interaction requirement) |
| R-16 | TypeScript semantic readiness needs the workspace's own `typescript` package: typescript-language-server refuses to start in a fresh checkout without `node_modules` | Trusted corpus run | P4-037 ("open unfamiliar repository" flow: say why, offer the consented install or a bundled `tsserver`) |
| R-17 | The corpus runner's restricted note said no build tool started, but toolchain discovery runs machine tools with `--version` (from the temporary folder, never the workspace) in every folder, restricted or not | CI corpus run 50306595374 process lists | Fixed in AG-001's commit: the note and the dogfooding page now say so |
| R-13 | Known defects from Phase 3 (seven items in the handoff) | [Handoff](./phase-4-handoff.md#known-defects-and-findings-not-yet-fixed) | Triaged: Build and Test task choice and jdtls on JDK 21 → P4-037; "Spaces" on TypeScript and merge marker count → P4-023; VCS refresh note → P5-016; ⌘⇥ → P5-014; narrow HTTP panel → P5-013; `libxkbcommon-x11` panic → P4H-015 |

Security: no new data flow or permission is introduced by P4-001. Corpus repositories are untrusted and opened restricted; `--trust` is documented for isolated runners only; fetching needs explicit consent and disables hooks and LFS smudging.

### Unified UI {#p4-001-unified-ui}

P4-001 adds no view. The [unified-UI inventory](./unified-ui-inventory.md) and [validation](./unified-ui-validation.md) were current at Phase 3 acceptance; views not yet on the shell are listed there and in the trace above where Phase 4 packages touch them.

### Validation {#p4-001-validation}

| Check | Command | Result |
|---|---|---|
| Format | `cargo fmt --all -- --check` | Pass |
| Lints | `cargo clippy --locked -p sorite-perf --all-targets -- -D warnings` | Pass |
| Runner self-test | `cargo test --locked -p sorite-perf` | Pass: `corpus_runner_self_test` (0.36 s) |
| CI tooling tests | `python3 -m unittest discover -s tools/ci` | Pass: 87 tests, including the 6 new `test_corpus.py` tests |
| Manifest | `python3 tools/perf/corpus.py check` | Pass: 20 entries, 1 set |
| Test tiers | `python3 tools/ci/selection.py check-tiers` | Pass |
| Branding | `python3 tools/ci/legacy_branding.py` | Pass |
| Workflow syntax | `yaml.safe_load` of `ci.yml` | Pass; the new manual job has not run yet |
| Docs | `cd docs && npm ci && npm run build` | Pass: no broken links or anchors |

Corpus and baseline runs: the commands in the [baseline](#p4-001-baseline) section, all on the development VM, 2026-12-18 12:35 to 13:55 UTC.

### Limits {#p4-001-limits}

- One full corpus run on Linux (restricted, twice) and one trusted run on six entries plus Sorite; macOS and Windows restricted once each on CI runners (no memory figures there).
- The traceability works from the condensed requirement map in [Phase 4](./phase-4.md); the owner's original numbered specification is in the planning thread, not the repository.
- Competitor checks cover public documentation on one date; rows marked "listing" were not read in full.
- Owner decision needed at the first checkpoint: keep, re-scope or move P4-030 to P4-032 ([differentiation](./differentiation.md#verification)).

## P4-002: Semantic fact model {#p4-002}

**Result:** done; [ADR 0099](../adr/0099-semantic-fact-model-and-provider-tiers.md) proposed for acceptance at the next owner checkpoint. P4-002 is a contract: it changes no feature a person sees, so it adds no user guide or screenshot. The [language capabilities](../architecture/languages.md#semantic-facts) and [contracts](../architecture/contracts.md#semantic-facts) pages describe it.

**Changed files:** `crates/ide-contracts/src/wire/facts.rs` and `analysis_host.rs` (new), `wire/mod.rs`; `crates/ide-contracts/tests/contracts.rs` (4 tests); `crates/ide-language-api/src/analysis_host.rs` and `analysis_host/tests.rs` (new: client, fake host, 9 tests); `crates/ide-core/src/facts.rs` (new: mappings, `Ide::fact_place`, `Ide::fact_position`), `tests/facts.rs` (new, 3 tests), `tools/ci/test-tiers.toml`; `crates/ide-extensions/src/contracts.rs` (contract row); docs: ADR 0099, ADR index, [contracts](../architecture/contracts.md), [languages](../architecture/languages.md), [Phase 4](./phase-4.md).

**Decisions:**
- The types live in `ide-contracts` (`wire::facts`, `wire::analysis_host`), because `ide-language-api` has no serde and both the core and providers need them; no new crate.
- Symbol ids are `Stable` only when the provider gives one; otherwise `Session`, made from where the symbol was found and valid for one provider generation. The outline and a workspace symbol search therefore name the same symbol with the same id.
- A tier caps the confidence a provider may claim; the client refuses facts above it.
- In-flight requests beyond 16 are refused, not queued; replies over 5,000 facts or 4 MiB are refused.
- Results outside every root are counted (`Mapped::outside`), not expressed: facts describe workspace code.

### Requirement trace {#p4-002-trace}

| Requirement | Evidence |
|---|---|
| Symbol identity, stable or scoped and marked | `SymbolId` with `IdentityScope`; `symbol_identities_validate_and_scope` (2,000 generated cases) |
| Location with document revision | `FactLocation` (validated range, also on deserialisation); `files_map_to_workspace_paths_and_document_revisions` |
| Nine relation kinds | `Relation::ALL`; `every_relation_round_trips_at_every_tier` |
| Provenance: source, confidence, revision, generations | `Provenance`, `FactSource`, `Generations`; `fact_wire_shape_is_stable` |
| Tier per provider and relation | `ProviderTiers`, `Tier::confidence`; `confidence_and_tiers_are_ordered`, `a_relation_without_a_tier_is_unsupported` |
| Analysis host protocol, versioned and negotiated; fake host only | `HostRequest`, `HostReply`, `HostClient`, `FakeHost`; `a_host_outside_the_accepted_versions_is_refused`; contract listed as Unsupported |
| Staleness rules; consumers can ask | `Fact::is_current`, `IntelligenceState::of`; `facts_are_current_only_for_their_revision_and_generations` (2,000 cases), `answers_from_other_generations_are_stale` |
| Intelligence states ready, partial, stale, unavailable (owner brief) | `IntelligenceState`; wire test; partial answers in `a_limited_answer_is_partial_and_requests_are_bounded` |
| Every navigation result type expressible, with a confidence class | `location_facts` (definitions, references, implementations, four hierarchies), `outline_facts`, `occurrence_facts`, `symbol_facts`; `every_navigation_list_maps_with_its_direction`, `outlines_occurrences_and_symbol_search_map_and_go_stale` |
| Fake host round-trips each relation under cancellation and stale generations | `cancelled_requests_are_dropped_and_the_rest_answered`, `answers_from_other_generations_are_stale`, `random_interleavings_keep_the_invariants` (50 × 200 random steps; every outcome reached) |
| Bounded queues and input | 16 in flight, 5,000 facts, 4 MiB, 512-byte ids; `replies_that_were_never_asked_for_are_dropped` |
| No behaviour change for LSP features | mapping functions only read results; the semantic and navigation suites still pass (below) |
| No work on the UI or owner thread beyond bookkeeping | the client and mappings are pure functions; nothing runs or polls |

Security: no new data flow, process or network access. Host replies are untrusted: size, count, relation, source, generation and confidence are checked before use.

### Validation {#p4-002-validation}

| Check | Command | Result |
|---|---|---|
| Format | `cargo fmt --all -- --check` | Pass |
| Lints | `cargo clippy --workspace --all-targets --features ide-core/testing -- -D warnings` | Pass |
| Contracts | `cargo test -p ide-contracts` | Pass: 38 tests (4 new) and 4 doc tests |
| Analysis host | `cargo test -p ide-language-api` | Pass: 30 tests (9 new) |
| Contract table | `cargo test -p ide-extensions --lib` | Pass: 34 tests |
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | Pass after one fix: every target passed except `access` and `commands`, broken by the earlier AW-003 commit (see [AW-003](./agentic-workbench-validation.md#aw-003)); both pass after the fix, with `facts` (3 new tests) and `test_explorer` |
| Test tiers | `python3 tools/ci/selection.py check-tiers` | Pass |
| Docs | `cd docs && npm run build` | Pass: no broken links or anchors |

All on the development VM (Linux x86_64), 2026-12-18. Windows and macOS: CI runners on push only.

### Limits {#p4-002-limits}

- No real analysis host, transport or process supervision; no index (P4-003).
- Closed files have revision 0 until the index gives them a content generation, so their facts go stale only when a generation moves.
- Most language servers give no stable symbol identity; session ids cannot be joined across sessions.
- Nothing consumes facts yet: the first consumers are the index (P4-003 to P4-006) and later inspections, impact analysis and agents.

## P4-003: Persistent index store {#p4-003}

**Result:** done; [ADR 0100](../adr/0100-index-store-engine-and-layout.md) proposed for acceptance at the P4-006 checkpoint. The engine is redb, chosen on the measurements below. The user-facing part is **Invalidate Caches** in the application menu, documented in [Common problems](../getting-started/troubleshooting.md#indexes-look-wrong-or-out-of-date-invalidate-caches) with light and dark screenshots of the native app. The architecture is on the new [Indexing](../architecture/indexing.md) page.

**Changed files:** `crates/ide-index-store/` (new crate: store, `FamilyStore` and `FamilySnapshot` traits, `tests/store.rs` with 16 tests); `crates/ide-core/src/index_store.rs` (new subsystem), `config.rs` (`ConfigPaths::cache_base`), `session.rs` (field, parts, tick), `lib.rs`, `Cargo.toml`, `tests/index_store.rs` (6 tests), `tests/subsystems.rs`, `tests/fixtures/ide-fields.txt`; `crates/ide-workbench/src/model/shell.rs` (command), `app_menu.rs` (entry, `hidden`, 1 test); `apps/desktop/src/app.rs` (confirmation), `dialogs_tests.rs` (1 test), `docs_screenshots.rs` (scene); root `Cargo.toml` and `Cargo.lock` (redb 5.0.1); `tools/ci/test-tiers.toml`; `experiments/index-store-eval/` (evaluation harness, its own workspace); docs: ADR 0100, ADR index, [indexing](../architecture/indexing.md), [dependencies](../development/dependencies.md), [troubleshooting](../getting-started/troubleshooting.md), reference data, UI inventory, [Phase 4](./phase-4.md), raw data `docs/docs/roadmap/data/phase-4-003-store-eval.jsonl`.

**Decisions:**
- redb over SQLite and purpose-built segment files: lowest memory, fastest lookups, a built-in single-writer mode, no C. Cost: larger files until compacted.
- One store per workspace, keyed by a hash of the sorted root paths, under the user cache folder; never in the workspace.
- The integrity check runs on every open, not only after an unclean close: in testing, a garbage-filled file made the engine panic on a plain open. Engine calls are also wrapped so that a panic becomes `Damaged`.
- Families are tables with their own schema version; a mismatch or damage resets that family alone.
- A second process opens read-only; delete and clear are refused while another process holds the store (`StoreError::InUse`).
- Opening is off the startup path: one `stat` when the folders change, and the open itself on a worker thread on request.
- The default engine cache is 16 MiB per open store.

### Evaluation {#p4-003-evaluation}

Harness: `experiments/index-store-eval` (`build`, `query`, `crash`, `compact`, `check`), release build, on the P4-001 corpus (`tools/perf/corpus.py`). Workload: one record per file (path to size, modification time and hash) and identifier postings (identifier and file number to up to 64 offsets), 500 files per batch. Queries are random point lookups of file records and prefix scans of identifiers. Store size is before compaction. Memory is the change in resident size after opening and querying.

| Corpus entry | Engine | Build | Store | Open | Get p50 / p95 | Prefix p50 / p95 | Memory |
|---|---|---|---|---|---|---|---|
| rust-small (26 files, 6,080 keys) | redb | 9 ms | 0.54 MiB | 0.44 ms | 0.9 / 0.9 µs | 1.3 / 2.4 µs | +1.4 MiB |
| rust-small (26 files, 6,080 keys) | sqlite | 13 ms | 0.25 MiB | 0.31 ms | 1.7 / 2.4 µs | 2.2 / 4.5 µs | +2.2 MiB |
| rust-small (26 files, 6,080 keys) | segments | 4 ms | 0.26 MiB | 2.24 ms | 0.3 / 0.4 µs | 1.0 / 3.6 µs | +0.4 MiB |
| dotnet-medium (1,166 files, 191,539 keys) | redb | 291 ms | 17.0 MiB | 1.12 ms | 1.0 / 1.2 µs | 2.0 / 5.5 µs | +0.8 MiB |
| dotnet-medium (1,166 files, 191,539 keys) | sqlite | 242 ms | 6.73 MiB | 0.8 ms | 1.8 / 2.2 µs | 2.5 / 5.7 µs | +1.8 MiB |
| dotnet-medium (1,166 files, 191,539 keys) | segments | 104 ms | 7.04 MiB | 81.55 ms | 0.5 / 1.0 µs | 1.4 / 10.0 µs | +9.2 MiB |
| cpp-medium (1,669 files, 241,912 keys) | redb | 380 ms | 32.94 MiB | 1.54 ms | 1.0 / 1.2 µs | 3.3 / 8.6 µs | +2.9 MiB |
| cpp-medium (1,669 files, 241,912 keys) | sqlite | 334 ms | 9.47 MiB | 1.36 ms | 1.9 / 3.3 µs | 4.0 / 10.4 µs | +3.5 MiB |
| cpp-medium (1,669 files, 241,912 keys) | segments | 155 ms | 9.82 MiB | 123.58 ms | 0.5 / 0.9 µs | 1.5 / 17.1 µs | +10.7 MiB |
| sorite (2,254 files, 688,794 keys) | redb | 1,563 ms | 68.0 MiB | 3.18 ms | 1.3 / 1.9 µs | 4.6 / 17.4 µs | +1.0 MiB |
| sorite (2,254 files, 688,794 keys) | sqlite | 1,165 ms | 25.96 MiB | 2.07 ms | 1.9 / 2.5 µs | 4.2 / 12.6 µs | +2.0 MiB |
| sorite (2,254 files, 688,794 keys) | segments | 555 ms | 27.04 MiB | 423.91 ms | 0.5 / 1.0 µs | 1.9 / 25.2 µs | +28.0 MiB |
| polyglot-monorepo (5,291 files, 1,177,898 keys) | redb | 2,785 ms | 136.0 MiB | 11.44 ms | 1.3 / 2.4 µs | 4.3 / 8.3 µs | +0.8 MiB |
| polyglot-monorepo (5,291 files, 1,177,898 keys) | sqlite | 2,396 ms | 44.77 MiB | 4.38 ms | 2.0 / 3.0 µs | 4.4 / 8.3 µs | +2.0 MiB |
| polyglot-monorepo (5,291 files, 1,177,898 keys) | segments | 899 ms | 46.85 MiB | 774.71 ms | 0.7 / 1.3 µs | 1.9 / 9.4 µs | +38.4 MiB |

**Crash safety:** a child process writing batches was killed at a random moment 30 times per engine, then the store was reopened and checked. redb 30/30, SQLite 30/30 and segments 30/30 were consistent (whole batches only).

**Compaction** (redb, `CompactionMode::Maximum`): dotnet-medium 17.0 to 6.3 MiB in 81 ms; sorite 68 to 24.5 MiB in 274 ms; polyglot 136 to 42.5 MiB in 490 ms. **Open with the integrity check:** a 17 MiB store in 11.2 ms (6.1 ms compacted); a 136 MiB store in 67.5 ms (40.7 ms compacted); warm page cache.

**Licence and maintenance:** redb is MIT OR Apache-2.0, pure Rust, with one dependency (`libc`) and an active upstream with its own fuzzing. SQLite is public domain but C; the bundled build needs a C compiler on every platform. Segment files would be our own format to fuzz and maintain (the harness version is about 300 lines without compaction or recovery).

### Memory on close {#p4-003-memory}

`experiments/index-store-eval/src/bin/close.rs` uses the product crate, in safe Rust. It builds five stores, then in a fresh process (1) opens, queries (every third key and 2,000 prefix scans) and closes them one after another, and (2) opens and queries them again but keeps every one open. If closing releases a store's memory, the resident size in (1) stays flat because the next store reuses it; in (2) it grows by about one cache budget per store. Raw lines `close` are in the data file.

| Keys per store (file size) | Resident after each store closed, MiB | Resident with 1 to 5 stores held open, MiB |
|---|---|---|
| 200,000 (64 MiB) | 15.6, 18.7, 12.5, 14.5, 14.5 | 19.8, 36.3, 52.9, 69.4, 85.9 |
| 1,000,000 (272 MiB) | 20.1, 20.1, 20.1, 20.1, 20.1 | 20.2, 37.0, 53.8, 70.5, 87.3 |

Each open store costs about 16.8 MiB (its 16 MiB cache), and closing gives it back for reuse: closed stores never accumulate. The allocator keeps the freed pages for the process, so the resident size after the last close does not fall to the starting 2.3 MiB; giving pages back to the system would need the `malloc_trim` exception under ADR 0064, which is not proposed. In the core, `closing_the_workspace_releases_the_store` checks that the store is dropped when the folders change.

### Requirement trace {#p4-003-trace}

| Requirement | Evidence |
|---|---|
| Three approaches evaluated on the corpus (throughput, latency, memory, size, crash safety, licence, maintenance); losers and numbers recorded | [Evaluation](#p4-003-evaluation); raw data file |
| Store API: named families, independent schema versions, batched writes, snapshot reads, lazy per-family opening, size accounting | `FamilySpec`, `Batch`, `Snapshot`, `IndexStore::size`; families checked on first use; `batches_snapshots_and_prefixes`, `a_family_of_another_schema_is_rebuilt_alone`, `reset_clear_and_size` |
| A small trait so the engine can be replaced; one engine shipped | `FamilyStore`, `FamilySnapshot`; `owners_need_only_the_engine_neutral_traits` |
| Under the user cache folder, keyed by workspace identity, never inside the workspace | `store_dir`, `ConfigPaths::cache_base`; `stores_are_keyed_listed_and_deleted`, `nothing_is_opened_until_an_index_asks` |
| Open-time validation; a corrupt or mismatched family discarded alone with a visible notice | `damaged_and_truncated_stores_are_replaced_or_reset`, `a_store_of_another_layout_is_replaced`, `a_damaged_store_is_replaced_with_a_notice` (a notification) |
| Manual actions: size, invalidate, rebuild, delete per workspace | `size`, `list_stores`, `delete_store`, `reset`, `clear`; Invalidate Caches (`invalidate_caches_clears_the_store_with_progress`); a rebuild is the next request |
| Multi-window policy: one writer, others read or wait | `a_second_process_reads_the_writers_store`, `invalidate_caches_is_refused_while_another_window_holds_the_store` |
| Never holds the text of unsaved buffers | The store has no access to documents, and nothing writes to it yet (P4-004 indexes files on disk) |
| Opening is not on the startup path | One `stat` when the folders change; the open on a worker on request (`nothing_is_opened_until_an_index_asks`) |
| Cache memory is a configured budget with a measured default | `Options::cache_bytes`, 16 MiB; [memory on close](#p4-003-memory) |
| Cold open, batched write, point and prefix times on small, medium and large entries | [Evaluation](#p4-003-evaluation) |
| No work on the UI or owner thread beyond bookkeeping | Open and clear run on an `index-store` worker; `index_store_tick` takes one result and drains notices |
| Every bound stated, with its overload behaviour | [Indexing: bounds](../architecture/indexing.md#bounds); `batches_and_names_are_bounded` |
| Nothing runs while unused | No thread, timer or poll until requested |
| Owner-only permissions, excluded from AI context, removed by the clear action | `the_store_is_private` (0700 and 0600); outside the workspace, so no AI context source reaches it; Invalidate Caches deletes the folder |
| Crash injection during batched writes, then reopen | `a_writer_killed_at_any_moment_leaves_whole_batches` (12 rounds) and the harness (30 rounds per engine) |
| Corrupt and truncated files; wrong schema; full disk; read-only cache folder | `damaged_and_truncated_stores_are_replaced_or_reset`, `a_family_of_another_schema_is_rebuilt_alone`, `a_full_disk_refuses_the_batch_and_keeps_earlier_commits`, `a_read_only_cache_folder_runs_in_memory`, `an_unusable_folder_runs_in_memory` |
| Two processes on one store | `a_second_process_reads_the_writers_store` |
| Fuzz the on-disk reader if a custom format is chosen | Not applicable: no custom format |
| Network home folders: detect and fall back | Lock-unsupported and permission errors run the store in memory with a notice; not exercised on a real network file system |
| Invalidate Caches in the application menu (U5): confirmed, progress through notifications, shown only when the store exists | `invalidate_caches_shows_only_with_an_index_store`, `invalidate_caches_asks_then_clears_the_index_store`; screenshots |

### Unified UI {#p4-003-unified-ui}

Invalidate Caches is a shell command (`app.invalidateCaches`) in the application menu (U5) and the palette, on the one command path. `app_menu::hidden` leaves it out of the in-window menu and the macOS menu bar while the workspace has no store. The confirmation uses the shared modal and safe-button components, with Cancel as the default; progress and the outcome go through the notification service. It is listed in the UI inventory. Until P4-004 indexes something, the entry is rarely visible.

### Validation {#p4-003-validation}

| Check | Command | Result |
|---|---|---|
| Format | `cargo fmt --all -- --check` | Pass |
| Lints | `cargo clippy --workspace --all-targets --features ide-core/testing -- -D warnings` | Pass |
| Store | `cargo test -p ide-index-store` | Pass: 16 tests (crash, damage, full disk, read-only, two processes) |
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | Pass: 849 tests, including `index_store` (6 new) and `subsystems` |
| Workbench | `cargo test -p ide-workbench` | Pass, including `invalidate_caches_shows_only_with_an_index_store` and `ui_inventory` |
| Native app | `xvfb-run -a cargo test -p sorite-desktop --bin sorite menu` and `invalidate_caches` | Pass: 16 menu tests and the new dialog test |
| Reference data and screenshots | `DOC_SHOTS=reference` and `DOC_SHOTS=getting-started/troubleshooting/invalidate-caches` runs of `docs_screenshots`, then `python3 tools/docs/reference.py --write` | Pass; 2 new screenshots (not optimised: `oxipng` is not installed on this VM) |
| Test tiers | `python3 tools/ci/selection.py check-tiers` | Pass |
| Docs | `cd docs && npm run build` | Pass: no broken links or anchors |
| `cargo deny` | not run | `cargo-deny` is not installed here; CI runs it |

All on the development VM (Linux x86_64, kernel 6.18, 4 cores, Rust 1.97.0), 2026-12-18. Windows and macOS: CI runners on push only.

### Limits {#p4-003-limits}

- Nothing in the product opens the store until P4-004, so Invalidate Caches is rarely visible.
- No compaction in the product yet; P4-004 decides when to compact after a rebuild.
- On Windows the store folder relies on the user profile's default permissions (no owner-only ACL); on Unix it is 0700 and 0600.
- The in-memory fallback for network folders is tested with an unusable and a read-only folder, not on a real network file system.
- On Linux the resident size does not fall on close (the allocator keeps the pages for reuse); closed stores do not accumulate.
- A second window on the same workspace only reads; indexing in it waits for the first window to close.

## P4-004: Indexing coordinator {#p4-004}

**Result:** done; [ADR 0101](../adr/0101-indexing-coordinator-and-adaptive-budget.md) proposed for acceptance at the P4-006 checkpoint. One coordinator per session schedules, checkpoints and adapts all indexing; no concrete index is registered yet (P4-005 adds the first), so in the product it does not run. The user-facing parts are **Power Save Mode** (application menu check item and status bar item), **Pause or Resume Indexing**, the indexing status bar item and a background progress notification, documented in the new guide [Indexing and Power Save Mode](../guides/indexing.md) with light and dark screenshots of the native app. The architecture is on the [Indexing](../architecture/indexing.md) page. It also carries the owner's adaptive, resource-aware indexing requirement (2026-12-19).

**Changed files:** `crates/ide-core/src/indexing/` (new subsystem: `mod.rs` handle, subsystem and `Ide` API, `scheduler.rs` priority classes with fairness and a bounded queue, `governor.rs` adaptive budget with hysteresis, `worker.rs` coordinator, stamps, limits and status, `platform.rs` Linux memory and battery readings; 14 unit tests), `session.rs` (field, options, tick, typing signal, `running_task_count`), `watch.rs` (watcher batches to the coordinator), `tasks.rs`, `commands.rs` and `command_handlers.rs` (`app.togglePowerSave`, `workspace.pauseIndexing`), `presentation.rs` (two status items), `debug.rs`, `lib.rs`; `crates/ide-contracts/src/wire/invalidation.rs` (`Indexing`, version 1.21); `crates/ide-core/tests/indexing.rs` (new: 14 tests and an ignored corpus measurement), fixtures (`ide-fields.txt`, `commands.txt`, `access-classes.txt`), `tests/subsystems.rs`; `crates/ide-workbench/src/model/status.rs` (indexing and Power Save items), `app_menu.rs` (check items, 1 test), `settings.rs` (test query); `apps/desktop/src/app.rs` (check items in the in-window menu, indexing focus from the editor groups), `shell_tests.rs` (1 test), `settings_tests.rs`, `docs_screenshots.rs` (scene); `tools/perf/src/corpus.rs` (settle before the idle window); `tools/ci/test-tiers.toml`; docs: ADR 0101, ADR index, [indexing](../architecture/indexing.md), [guide](../guides/indexing.md) and sidebar, [troubleshooting](../getting-started/troubleshooting.md), reference data, UI inventory, [Phase 4](./phase-4.md).

**Decisions:**
- Indexers declare inputs (extensions, manifest names, size limit) and an output family; the coordinator derives what to read and redo. A manifest change re-indexes its subtree for the indexers that name it.
- Checkpoints are per-file stamps (size, modification time, indexer schemas) and folder listings in `sorite.index.files`, committed in the same batch as the outputs, outputs first. A killed session resumes from the last batch.
- All work is folder reconciliation or single files; watcher overflow, rescans and manifest changes reconcile. No periodic rescan.
- Six priority classes (active, visible, project, dependency, interactive, background) with a fairness window of 8 picks; a full queue coarsens files into their folder's reconciliation.
- A pure governor maps signals to five modes (Paused, Typing, Constrained, Normal, Idle). Slower applies at once; faster after the condition holds plus a 1 s dwell; ending the person's own pause applies at once. Keystrokes are an atomic counter, not a message. Platform readings at most every 5 s and only while work is queued.
- Power Save Mode is session state in the core, reachable from the application menu, palette and status bar; it lasts for the session.
- Store compaction is not added: no index yet writes enough to measure when it pays (carried to P4-005).

### Owner requirement: adaptive, resource-aware indexing {#p4-004-adaptive}

| Requirement (2026-12-19) | Where |
|---|---|
| Adjust scheduling, concurrency, batching and cache budgets | `Budget` (workers, batch files and bytes, cache bytes) per mode; the coordinator asks before each batch |
| CPU, memory pressure, interaction, battery, thermal, competing work | Cores sizing; `/proc/meminfo` pressure; last keystroke; `/sys/class/power_supply`; thermal reported unknown (no portable source yet); running tasks and live debug sessions |
| Priorities: active documents, relevant projects, dependencies, interactive queries | `Priority` classes; `set_indexing_focus` from the editor groups; `prioritise_indexing` for projects, dependencies and queries |
| Faster when idle, slower during interaction | Idle mode after 30 s quiet; Typing mode holds background classes |
| Bounded scheduling, backpressure, hysteresis, fairness | Queue bound with coarsening; bounded command channel with overflow to a rescan; dwell and quiet windows; fairness window (`every_waiting_class_is_served_within_the_fairness_window`, `a_full_queue_coarsens_files_into_their_folders_and_loses_nothing`, `flapping_signals_do_not_make_the_budget_oscillate`) |
| Coordinate with language services, builds, tests, debugging | Builds, tests and debug sessions Sorite runs count as competing work; language servers' own indexing is not observable yet |
| Correctness, freshness, cancellation, progressive intelligence | Reduced budgets defer, never skip; checkpoints; cancellation on folder change and shutdown; unsaved buffers overlay at query time |
| Never silently incomplete | Every limit reported with examples; status names the mode and reason |
| No constant polling, no needless complexity | Governor consulted only when taking work; readings only while queued; idle CPU measured at 0 for the coordinator |
| Measurement and tuning | Architecture here; cross-platform tuning in P4H-009 |

### Measurements {#p4-004-measurements}

`SORITE_INDEX_CORPUS=<entry> cargo test --release -p ide-core --features testing --test indexing measure -- --ignored --nocapture`, with a stand-in indexer that reads every source-like file and counts its lines (no real index exists yet). Development VM (Linux x86_64, 4 cores), release build, 2026-12-19, one run each. "Cold" starts with an empty store, "warm" reopens it; "typing" is a cold run with 200 keystrokes in the first second.

| Entry | Cold: files, time, CPU | Warm: files unchanged, time | Typing: total time, files indexed while typing, edit p95 | Incremental (new file seen and indexed), median / max | Idle CPU over 10 s |
|---|---|---|---|---|---|
| rust-medium | 150 in 227 ms, 130 ms | 230 in 57 ms | 4.5 s, 11, 0.13 ms | 107 / 183 ms | 0 ms |
| dotnet-medium | 987 in 765 ms, 270 ms | 1,176 in 107 ms | 4.5 s, 5, 0.12 ms | 108 / 162 ms | 0 ms |
| cpp-medium | 1,211 in 452 ms, 310 ms | 1,685 in 147 ms | 4.8 s, 5, 0.12 ms | 107 / 260 ms | 0 ms |
| polyglot-monorepo | 2,860 in 1.75 s, 1.03 s | 5,384 in 646 ms | 6.6 s, 9, 0.13 ms | 107 / 540 ms | 0 ms |

- Edit latency is the core's `edit` plus `poll` while the coordinator runs; the typing budget from P4-001 is the native frame time (UI pass p95 1.33 ms), which this does not replace. Background work yields: 5 to 11 files were indexed during a second of typing (files already in flight).
- After typing stops, background indexing waits about 3 s (2 s quiet, then the 1 s dwell): the typing runs' total time is mostly that wait. P4H-009 tunes it.
- Incremental latency is dominated by the watcher's debounce (about 100 ms).
- An idle session poll costs 0.16 to 0.18 ms median with the coordinator idle.
- One typing run on the polyglot entry reconciled twice (906 folders, 5,381 unchanged): a watcher rescan during the run; correct but repeated work, recorded for P4H-009.

**P4-001's idle CPU finding (R-2) explained.** The P4-001 runner started its 10 s idle window right after the earlier steps, while their background work (workspace scan, test discovery, project reads) was still finishing; that tail grows with repository size. Sampling the process every 0.5 s on the polyglot entry showed 530 ms in the first half second and 10 ms over the next 8 s; per-call timing showed a session poll costs about 20 µs. The runner now waits for a quiet 1 s window (under 20 ms CPU, at most 30 s) and reports it as `settle`: polyglot settle 440 ms over 2.0 s, then idle 20 ms per 10 s; cpp-medium 60 / 10 ms; rust-medium 50 / 10 ms. R-2 is closed as a measurement artefact; the idle figures in the P4-001 table above stand as recorded but are not a recurring cost.

### Requirement trace {#p4-004-trace}

| Requirement | Evidence |
|---|---|
| Indexer registration with declared inputs and outputs; derived invalidation | `IndexerSpec`, `IdeOptions.indexers`; `a_manifest_change_reindexes_what_its_indexer_reads_below_it`, `extensions_select_files` |
| Initial indexing with resumable checkpoints; incremental create, delete, modify, rename | `a_workspace_is_indexed_and_follows_creates_changes_deletes_and_renames`, `a_killed_session_resumes_without_redoing_committed_work`, `the_watcher_feeds_changes_in_watched_folders` |
| Priorities; background yields to input at once | `higher_classes_go_first_and_an_item_is_queued_once`, `every_waiting_class_is_served_within_the_fairness_window`, `typing_slows_background_indexing_at_once` |
| Cancellation on root removal, trust change, shutdown | `a_folder_removed_mid_run_stops_its_work`; `permission_changed` sends a rescan; shutdown joins within 2 s |
| Limits with an "index incomplete" state | `limits_that_are_hit_are_reported`; status item "Index incomplete" with examples |
| Progress, status, pause and resume, resource integration | `power_save_and_pause_run_through_their_commands`, `a_long_run_reports_progress_in_one_background_notification`, `power_save_mode_pauses_background_indexing_and_says_why`, governor tests |
| Unsaved buffers overlay at query time | `unsaved_buffers_overlay_the_index_at_query_time` |
| Never blocks the owner thread; bounded queues | Coordinator thread; bounded command channel and queue; poll cost above |
| Rename storms, watcher overflow, concurrency stress | `a_rename_storm_leaves_the_index_equal_to_the_disk`, `concurrent_changes_while_indexing_converge` (files changing while indexing, compared with the disk) |
| Nothing runs while unused | `nothing_runs_without_an_indexer` |
| Runs no workspace code, follows no symlinks out of a root | Reads files through `WorkspaceFs` with exclusions (`Consumer::Scan`); no process is started |
| Typing during initial indexing on the medium corpus | [Measurements](#p4-004-measurements) |

The scheduler and governor are deterministic and tested with explicit clock readings; the loom model checker is not used (the shared state is atomics and two mutexes held briefly), and the stress test covers concurrent changes instead.

### Unified UI {#p4-004-unified-ui}

Power Save Mode is a core command (`app.togglePowerSave`) shown as a check item in the application menu (U5) and the macOS menu bar, in the palette, and as the **Power Save** status item while on, all on the one command path. The indexing item (U17) comes from the core's status registry and shows nothing when idle; clicking runs **Pause or Resume Indexing**. Long runs report through the notification service as background work, never over the editor. Both items and both commands are in the UI inventory; the "Power Save Mode", "Invalidate caches" and "Indexing state" planned entries are removed.

### Validation {#p4-004-validation}

| Check | Command | Result |
|---|---|---|
| Format | `cargo fmt --all -- --check` | Pass |
| Lints | `cargo clippy --workspace --all-targets --features ide-core/testing -- -D warnings`; session-host fmt and clippy | Pass |
| Indexing | `cargo test -p ide-core --features testing --test indexing` and `--lib indexing` | Pass: 14 integration, 14 unit |
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | Pass: 939 tests (before the last two indexing tests and the commands were added; those suites re-run after) |
| Commands and access tables | `--test commands --test access --test subsystems --test contracts` | Pass |
| Workbench | `cargo test -p ide-workbench` | Pass: 318 unit tests and the integration suites, including `ui_inventory` |
| Native app | `xvfb-run -a cargo test -p sorite-desktop --bin sorite -- power_save experiments_apply menus status_items invalidate` | Pass: 10 tests |
| Toolchains and perf | `cargo test -p ide-toolchains`, `cargo test -p sorite-perf` | Pass |
| Screenshots and reference | `DOC_SHOTS=guides/indexing/power-save` and `DOC_SHOTS=reference/data` runs of `docs_screenshots`, `python3 tools/docs/reference.py --write` | Pass; 2 new screenshots (not optimised: no `oxipng` here) |
| Test tiers, branding | `python3 tools/ci/selection.py check-tiers`, `python3 tools/ci/legacy_branding.py` | Pass |
| Docs | `cd docs && npm run build` | Pass |

All on the development VM (Linux x86_64, 4 cores, Rust 1.97.0), 2026-12-19. Windows and macOS: CI runners.

### Limits {#p4-004-limits}

- No concrete index yet: the coordinator, status item and progress notification are exercised by tests with a test indexer; in the product they appear from P4-005.
- Memory pressure and battery are read on Linux only; Windows and macOS report unknown, which imposes no limit. Thermal pressure is unknown on every platform. P4H-009.
- Language servers' own indexing does not count as competing work (not observable through LSP today).
- Power Save Mode lasts for the session only.
- After typing, background indexing resumes about 3 s later; the constants are advisory and tuned in P4H-009.
- A second window on the same workspace cannot write the store; its status says "Index not saved".
- Filesystem events on network and virtual file systems stay unreliable; the watcher's rescan is the remedy.
- No store compaction yet (carried to P4-005).

## P4-005: File, path and text search indexes {#p4-005}

**Result:** done. A trigram **text index** narrows Find in Files to the files that can match, and **Quick Open** reads the indexing coordinator's folder listings instead of walking once they are complete. Results always equal the scan: the index only rules files out, and the existing matcher reads every other file. On the corpus the index made searches 2 to 7 times faster, but its store file was 1.2 to 5.7 times the source and building it took 9 to 35 s, so **the text index is opt-in** (`search.text_index`, *Text search index* in Settings, Performance; off by default). User docs: [Search](../guides/search-and-problems.md#faster-search-in-large-folders) and [Indexing](../guides/indexing.md#the-text-search-index), with light and dark screenshots of the native app. Architecture: [Files and search](../architecture/files-and-search.md#the-text-index) and [Indexing](../architecture/indexing.md).

**Changed files:** `crates/ide-core/src/indexing/postings.rs` (new: inverted-index support with per-root slots, forward entries and blocked postings; 3 unit tests), `text.rs` (new: `TextIndexer`, file and query trigrams from the regex syntax tree, `TextPrefilter`; 4 unit tests), `listing.rs` (new: files from complete listings), `worker.rs` (postings in the commit, forget and overflow paths; racy stamps with a content hash confirmed after 2 s; complete-listing marks; restart with family reset and forced re-index), `mod.rs` (`text_query`, `index_listing_store`, `text_index_sync`, `with_text_index`, reset thread when the last indexer goes); `search.rs` (prefilter in the walk, listing answer for Quick Open, `SearchResults.files_skipped` and `index_used`, `SearchSettings`, `set_text_index`, `file_list_from_index`), `watch.rs` (an ignore-file change reconciles the index), `config.rs`, `session.rs`, `settings_catalogue.rs`; `crates/ide-schemas/schemas/sorite-settings.json` (`[search]`); `crates/ide-core/Cargo.toml` (`regex-syntax`, already in the workspace) and the three lockfiles; `crates/ide-core/tests/text_index.rs` (new: 6 tests and an ignored corpus measurement), `tests/indexing.rs`; `crates/ide-workbench/src/model/search.rs` (`index_note`), `palette.rs` (`files_note`, 1 test); `apps/desktop/src/search_ui.rs`, `shell_ui.rs`, `docs_screenshots.rs` (scene); `tools/ci/test-tiers.toml`; docs listed above, [limitations](./limitations.md), reference data, [Phase 4](./phase-4.md).

**Decisions:**
- One search entry point. The index is consulted inside the existing walk: a file is skipped only when it is not a candidate and is covered, unchanged and trusted. Everything else, including every unsaved buffer, is read and matched as before.
- Covered means three records agree: the stamp names the text indexer at its schema, the forward entry exists, and its slot maps back to the path in the postings. A family discarded or rebuilt apart from the others therefore never makes a search skip a file.
- Racy stamps (file changed within 2 s of indexing) are not trusted. The coordinator confirms them by content hash after the window, with one timed wake and no indexer run.
- Query trigrams come only from literal runs every match must contain. Files and patterns both read the two characters that Unicode simple case folding maps to ASCII letters (KELVIN SIGN, LONG S) as `k` and `s`, so a case-insensitive `k` or `s` keeps its trigrams and never drops a match; any other class with more than an ASCII pair breaks a run. (The first version broke runs at every case-insensitive `k` and `s`, so `basket` used no trigrams; the screenshot run found it.)
- Quick Open uses listings only when every root is marked complete (no folder limit since the last full rescan) and filters them with the current exclusions and patterns.
- **Opt-in, with numbers** (below): the store file costs 1.2 to 5.7 times the source. The live entries were about 60% of the source on the largest entry; the rest is free pages the storage engine keeps after many small writes. Store compaction would change the decision and is carried to P4H-009.

### Measurements {#p4-005-measurements}

`SORITE_INDEX_CORPUS=<entry> cargo test --release -p ide-core --features testing --test text_index measure -- --ignored --nocapture`. Development VM (Linux x86_64, 4 cores), release build, 2026-12-19, one run each; search times are the median of 3, the indexed and scan results compared equal on every run.

| Entry (size) | Files | Source | Index store file | Build | Quick Open walk | `fn main` scan / index | `TODO` | `unwrap_or_else` | absent literal |
|---|---|---|---|---|---|---|---|---|---|
| rust-small (small) | 25 | 0.3 MiB | 1.6 MiB (572%) | 0.07 s | 2 ms | 2 / 1 ms | 2 / 1 ms | 2 / 1 ms | 2 / 1 ms |
| rust-medium (medium) | 230 | 3.2 MiB | 6.5 MiB (203%) | 0.62 s | 4 ms | 16 / 6 ms | 15 / 3 ms | 15 / 4 ms | 15 / 2 ms |
| rust-large (large) | 2,400 | 21.2 MiB | 26.0 MiB (123%) | 8.89 s | 20 ms | 143 / 68 ms | 134 / 30 ms | 147 / 47 ms | 145 / 19 ms |
| polyglot-monorepo (large) | 5,384 | 63.8 MiB | 104.0 MiB (163%) | 35.4 s | 50 ms | 326 / 53 ms | 319 / 89 ms | 324 / 47 ms | 291 / 42 ms |

- Polyglot store: 38.9 MB stored, 1.8 MB metadata, 64.2 MB fragmented (redb statistics on a copy); a compacted copy was 59 MB.
- Files skipped: 79 to 100% of files for selective literals; `fn main` on rust-large skipped 1,995 of 2,400.
- The Quick Open listing read was measured at the same cost as the walk on these sizes (19 ms vs 20 ms on rust-large; 54 vs 50 ms on polyglot): the measurement session listed before its coordinator had started, so both columns are walks. The listing path is verified by `quick_open_answers_from_complete_listings_and_follows_ignore_changes`, not timed. The large corpus entries in the manifest that need a manual fetch (dotnet, java, js large) were not measured.
- The index is built by the P4-004 coordinator, so it slows down when the person types and pauses in Power Save Mode.

### Requirement trace {#p4-005-trace}

| Requirement | Evidence |
|---|---|
| Persistent file and path index with fuzzy matching and project scoping | Coordinator listings in `sorite.index.files`; Quick Open reads them when complete and ranks with the existing fuzzy scorer and scope filter: `quick_open_answers_from_complete_listings_and_follows_ignore_changes` |
| Text index narrows literal and regex search, verified by the matcher, results equal the scan | `indexed_search_equals_the_scan_and_skips_what_cannot_match` (Unicode, case folding, long lines, ignored, binary, non-UTF-8, oversized, whole word, regex) |
| Property test: the candidate filter never drops a true match | `random_files_and_queries_give_the_scan_s_results` (seeded: 120 random files, 160 random literal and regex queries, both cases); unit tests `case_folding_never_drops_a_true_match`, `regexes_require_only_what_every_match_contains` |
| Stale index after an external change; renamed files | `changed_renamed_and_edited_files_are_searched_before_the_index_catches_up`; `freshly_written_files_are_trusted_once_their_bytes_are_confirmed` |
| Exclusions shared with the ignore service; binary and oversized rules | The walk's exclusions decide what is visited; the indexer uses search's rules (2 MiB, NUL in 8 KiB, UTF-8); an ignore change reconciles the index |
| Queries stream, cancel and stay bounded; unsaved buffers live | Unchanged walk and limits; the prefilter is built on the search thread; unsaved buffers never skipped (test above) |
| Visible state for a partial index | Search window note: files ruled out, and "still building: files it has not reached were read"; Search Everywhere "from the index" |
| Default-on only if justified | Opt-in, numbers above; `the_setting_turns_the_index_on_and_off_without_wrong_results` |
| No work on the owner thread beyond bookkeeping; nothing runs while unused | Postings read on the search thread, listings on the background worker; with the setting off and no other indexer, no coordinator runs |
| Quick Open on the large corpus answers from the index without walking | Listing path tested; see the measurement note above |

### Unified UI {#p4-005-unified-ui}

The Search tool window (U9) shows a muted line under the result count when the text index is on: how many files it ruled out, whether it is still building, or why it was not used. The Files tab of Search Everywhere (U5) says *from the index* on its first file row when the list came from the listings. The setting is a catalogued setting in Settings, Performance, on the one settings path. No new commands.

### Validation {#p4-005-validation}

| Check | Command | Result |
|---|---|---|
| Text index | `cargo test -p ide-core --features testing --test text_index` and `--lib indexing` | Pass: 6 integration, 21 unit |
| Indexing, watcher, presentation | `--test indexing --test watch --test presentation` | Pass |
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | Pass: 954 tests (before the k/s folding fix and the screenshot scene; `text_index` and `--lib indexing` re-run after) |
| Workbench | `cargo test -p ide-workbench` | Pass: 319 unit tests and the integration suites |
| Native app | `xvfb-run -a cargo test -p sorite-desktop --bin sorite -- search settings palette quick_open` | Pass: 17 tests |
| Screenshots and reference | `DOC_SHOTS=guides/search-and-problems/text-index` and `DOC_SHOTS=reference/data`, `python3 tools/docs/reference.py --write` | Pass; 2 new screenshots (not optimised: no `oxipng` here) |
| Lints, tiers, docs | fmt, clippy (workspace and session-host), `selection.py check-tiers`, `legacy_branding.py`, `npm run build` | Pass |

All on the development VM (Linux x86_64, 4 cores, Rust 1.97.0), 2026-12-19. Windows and macOS: CI runners.

### Limits {#p4-005-limits}

- Opt-in because of disk cost; store compaction (P4H-009) may change that.
- With the setting off and no other index, the coordinator does not run, so Quick Open walks as before.
- Listings skip names that are not UTF-8; such files are found by the walk and always read by search.
- Files changed within 2 s of indexing are read by every search until the coordinator confirms them; at most 10,000 are remembered, the rest are confirmed by the next full reconcile.
- No structural or semantic search (P4-019) and no replace changes (P4-018).

## P4-006: Symbol, declaration and reference indexes {#p4-006}

**Result:** done. A **symbol index**, on by default, reads declarations from the syntax of Rust, C#, Python, Java, JavaScript, TypeScript, C and C++ files in the background. **Symbols** and a new **Classes** category in Search Everywhere answer from it before any language server starts and in untrusted folders, with rows labelled *approximate (from syntax)*. When a running server answers for the same symbol, its row replaces the approximate one. Provider-exported facts have a store with generation checks, and a references-by-name query combines provider references with labelled textual matches. User docs: [Search Everywhere](../guides/toolbar.md#symbols-before-a-language-server-starts) and [Indexing](../guides/indexing.md#the-symbol-index), with light and dark screenshots of the native app. Architecture: [Indexing](../architecture/indexing.md#the-symbol-index) and [Language capabilities](../architecture/languages.md#symbol-index) (a symbol index row in each language matrix).

**Changed files:**
- `crates/ide-languages/queries/declarations/*.scm` (new: one query per grammar, contributed by the language crate as data), `src/declarations.rs` (new: `Declaration`, `DeclarationKind`, `Visibility`, bounded extraction with `DeclarationLimits`; 5 unit tests), `tests/declarations.rs` and `tests/fixtures/declarations/` (golden tests, 10 cases).
- `crates/ide-index-store/src/lib.rs`: `Snapshot::visit_prefix`, streaming a family without collecting it (1 test).
- `crates/ide-core/src/indexing/declarations.rs` (new: `DeclarationIndexer`, record format, `DeclarationLookup` on a worker; 3 unit tests), `provider_facts.rs` (new: checked ingestion, generations, current and stale reads), `mod.rs` (`standard_indexers`, `symbol_index_sync`, `symbol_index_languages_changed`, `indexing_release`, roots change waits for the coordinator), `index_store.rs` (Invalidate Caches stops the coordinator first), `symbols.rs` (`Confidence` on every row, `SymbolScope`, `request_symbols`, merge by bare name and place, references by name), `search.rs` (`search.symbol_index`, word search job), `session.rs`, `settings_catalogue.rs`; `crates/ide-schemas/schemas/sorite-settings.json`.
- Tests: `crates/ide-core/tests/symbol_index.rs` (new: 7 tests and an ignored corpus measurement); live-path tests in `rust_real.rs`, `python_real.rs`, `dotnet_real.rs`; adjusted `facts.rs`, `foundations.rs` (the coordinator thread is now expected with a folder open), `index_store.rs` (symbol index off in store life-cycle tests).
- `crates/ide-workbench/src/model/palette.rs` (Classes category, `symbol_class`, partial note; 1 test); `apps/desktop/src/shell_ui.rs` (scope, labels, workspace-relative paths), `shell_tests.rs`, `dialogs_tests.rs`, `docs_screenshots.rs` (scene); `tools/ci/test-tiers.toml`; docs above, [limitations](./limitations.md), reference data, [Phase 4](./phase-4.md).

**Decisions:**
- **On by default, with numbers** (below): about 0.25 KiB of disk per declaration and a few seconds of background work on large folders, against symbol search that works before any server starts. The setting is *Symbol index* in Settings, Performance.
- **Declarations only.** References are not stored: a server keeps its own reference index, and storing occurrences would duplicate it without a measured benefit. References by name use provider facts when exported, otherwise a whole-word search labelled `Textual`.
- **Never more authority than it has.** Syntax rows are `Approximate`, server rows `Derived`, exported facts keep their declared class (never `Textual` in an export). The palette labels approximate rows one by one.
- **Generations decide freshness.** Exported facts carry their project and provider generations; a read returns only facts matching the current ones and counts the rest as stale. An export is validated whole and replaces the previous one; a malformed export changes nothing.
- **No indexer without grammars.** The indexer is built only when some registered language has a declaration query. An empty extension list means "every file" to the coordinator, so this guard matters (the full core suite found it).
- **Merging, conservatively** (revised after the owner's checkpoint review, [follow-ups](#p4-006-follow-ups)): a syntax row is hidden only when it and one surer row are each other's single best match: same file, same bare name (csharp-ls's `decimal Pricing.WithVat(decimal net)` is `WithVat`), compatible kind, containers sharing a name, at most 3 lines apart with same-line rows preferred, different sources. Two surer rows never replace each other; anything ambiguous is shown, each row with its class.

### Measurements {#p4-006-measurements}

`SORITE_SYMBOL_CORPUS=<entry> cargo test -p ide-core --features testing --release --test symbol_index measure -- --ignored --nocapture`. Development VM (Linux x86_64, 4 cores), release build, 2026-12-19, one run each. Store size includes the file listing family.

| Entry | Files with declarations | Declarations | First build | Store | Lookup (5 queries) | Peak process RSS |
|---|---:|---:|---:|---:|---:|---:|
| rust-medium | 98 | 4,771 | 0.46 s | 0.9 MiB | 1.3-2.5 ms | 42 MiB |
| rust-large | 1,376 | 40,502 | 2.4 s | 9.5 MiB | 13-20 ms | 64 MiB |
| polyglot-monorepo | 2,371 | 82,616 | 5.2 s | 26 MiB | 25-30 ms | 83 MiB |
| java-medium | 665 | 17,028 | 1.1 s | 6.5 MiB | 7-10 ms | 49 MiB |
| dotnet-medium | 949 | 14,711 | 1.0 s | 4.9 MiB | 5.5-12 ms | 55 MiB |
| cpp-medium | 638 | 12,647 | 1.7 s | 3.3 MiB | 4-6 ms | 63 MiB |
| python-medium | 77 | 1,756 | 0.14 s | 0.5 MiB | 0.5-1.4 ms | 31 MiB |
| js-medium | 137 | 593 | 0.18 s | 0.2 MiB | 0.2-0.6 ms | 30 MiB |

- Disk per 1,000 declarations: 200 to 330 KiB (store file, including free pages).
- Memory per 1,000 declarations: no resident symbol table is kept; a lookup holds at most 20,000 matches and returns at most 2,000. Peak RSS above is the whole test process (session, scan, parsers, store), not the index alone; the index's share was not separated.
- A lookup streams every stored declaration (about 0.35 µs each), so its time grows with the workspace.

### Requirement trace {#p4-006-trace}

| Requirement | Evidence |
|---|---|
| Syntactic declaration index per grammar: name, kind, container, location, visibility where shown; class approximate | Queries per grammar; golden tests `crates/ide-languages/tests/declarations.rs` (8 languages, TSX through the TypeScript query); `symbol_search_answers_from_syntax_with_no_server_running` |
| Provider-exported facts stored with provider version and generation; authoritative | `provider_facts::ingest`; `provider_exports_are_merged_and_never_shown_once_stale` |
| Reference index limited to what can be justified: exported references, else labelled textual occurrences | `references_by_name_need_an_identifier_and_label_text_matches` |
| Query API merging live answers, indexed facts and approximations, de-duplicated, each with its class | `merge_items` tests (either order, decorated names); live tests below |
| Workspace symbol search before any server, upgraded as servers answer | `symbol_search_answers_from_syntax_then_{rust_analyzer,pyright,csharp_ls}_replaces_it` (real servers) |
| Merge and de-duplication with conflicting sources | `merge_tests` in `symbols.rs`: `surer_results_replace_approximate_ones_in_either_order`, `decorated_server_names_match_the_bare_syntax_name`, `overloads_pair_by_line_and_an_unanswered_one_stays`, `adjacent_declarations_are_kept_apart`, `different_containers_are_different_symbols`, `different_kinds_are_different_symbols`, `conflicting_surer_sources_are_all_kept`, `a_row_without_a_place_or_from_the_same_source_never_merges` (each in both orders of arrival) |
| Stale provider facts after a generation change; never shown | `provider_exports_are_merged_and_never_shown_once_stale`; malformed exports: `malformed_exports_are_refused_whole` |
| Tag queries are data contributed by language modules | `.scm` files in `ide-languages`, keyed by grammar; extensions from the language registry |
| No duplicate of a server's index without measured benefit | No reference occurrences stored (decision above) |
| Memory and disk per thousand declarations on the corpus | Measurements above |
| Opening a symbol search starts no server | The lookup reads the store only; `symbol_search_answers_from_syntax_with_no_server_running` runs with no server configured; live tests start the server separately |
| No owner-thread work beyond bookkeeping; bounded queues and jobs | Lookup and word search on workers, one in flight, newer query cancels; limits: 1 MiB files, 20,000 declarations a file, 256-byte names, 500 ms parse, 20,000 matches, 2,000 results, 5,000 merged rows |
| Nothing runs while unused | With the setting off and no other indexer, the coordinator does not run (`the_setting_turns_the_index_off_and_on`); with it on, the coordinator sleeps once the folder is read |
| Trust, permissions, no execution, no network | Parsing only, works in restricted mode; no process, no network; untrusted file input bounded as above |
| Unsaved buffers and file changes | `unsaved_buffers_and_file_changes_are_followed` |

### Unified UI {#p4-006-unified-ui}

Search Everywhere (U5) gains a **Classes** category between Files and Symbols (Tab cycles through it); Symbols and Classes answer from the index before servers and label approximate rows *approximate (from syntax)*, with a *partial: the symbol index is still looking* note while the lookup runs. Symbol rows now show workspace-relative paths, as Files rows do. The setting is a catalogued setting in Settings, Performance. No new commands.

### Validation {#p4-006-validation}

| Check | Command | Result |
|---|---|---|
| Declarations | `cargo test -p ide-languages --test declarations` and `--lib declarations` | Pass: 10 golden, 5 unit |
| Store | `cargo test -p ide-index-store` | Pass |
| Symbol index, indexing, store, foundations | `cargo test -p ide-core --features testing --test symbol_index --test indexing --test index_store --test foundations --test facts` and `--lib indexing merge_tests` | Pass |
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 959 passed, 7 failed on the first run; all 7 fixed (empty-extension guard, coordinator release on close and Invalidate Caches, foundations thread list) and re-run: pass. After the checkpoint follow-ups, the whole suite again: 973 passed, 0 failed |
| Live path | `cargo test -p ide-core --features testing --test rust_real --test python_real --test dotnet_real symbol_search_answers_from_syntax -- --ignored` with rust-analyzer, Pyright and csharp-ls | Pass (csharp-ls after the decorated-name fix) |
| Workbench | `cargo test -p ide-workbench` | Pass |
| Native app | `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | Pass: 253 tests (2 adjusted for the default-on index; re-run after the follow-ups) |
| Screenshots and reference | `DOC_SHOTS=guides/toolbar/symbol-index`, `DOC_SHOTS=reference/data`, `python3 tools/docs/reference.py --write` | Pass; 2 new screenshots (not optimised: no `oxipng` here) |
| Lints, tiers, docs | fmt, clippy (workspace and session-host), `selection.py check-tiers`, `legacy_branding.py`, `npm run build` | Pass |

All on the development VM (Linux x86_64, 4 cores, Rust 1.97.0), 2026-12-19. Windows and macOS: CI runners.

### Limits {#p4-006-limits}

- Syntax misses declarations that macros, source generators, annotation processors or the C preprocessor produce; containers are what the syntax shows. Stated in the palette label, the matrices and [limitations](./limitations.md).
- No provider exports facts yet (the analysis host has no real implementation), so stored facts and authoritative references are exercised by tests only.
- A lookup is a full scan of the family; very large workspaces (hundreds of thousands of declarations) would need a name-ordered family.
- Find References at a position still asks the language server; references by name have no UI yet (P4-011 and later consume them).
- No cross-project resolution (P4-011).

### Checkpoint follow-ups (owner review, 2026-12-19) {#p4-006-follow-ups}

The owner approved the direction of ADRs 0099, 0100 and 0101 subject to these follow-ups, kept the symbol index on by default and the text index opt-in, and asked for final P4-006 acceptance before P4-007.

**Extended run [50465857385](https://github.com/rowan-smith/sorite/actions/runs/50465857385) on `ae832e4e`: every failure came from the symbol index being on by default.** No test was weakened and no security control changed.

| Failure | Root cause | Fix |
|---|---|---|
| Windows `failed_grant_is_not_trusted_but_failed_revoke_still_stops_servers` (Access is denied) | The test made the trust file unwritable by deleting the whole configuration folder. That folder now also holds the open index store, and Windows refuses to delete an open file. | The test blocks the trust file's lock instead (its lock file becomes a folder), so the write still fails and every assertion is unchanged. |
| Windows: six scene snapshots (shell, extensions, AI, agents, agent session, contributed view) | The status bar showed **Indexing…** for the few hundred milliseconds a small folder takes to index; on the slower Windows runner the snapshot fell inside that window. The item appearing and disappearing also shifted the other status items. | Product change: a run is announced only once it lasts 3 seconds, together with its progress notification (`Ide::indexing_reported`); short runs no longer flash in the status bar. Paused, incomplete and failed states still show at once. Scenes unchanged. |
| macOS `a_remote_schema_downloads_only_after_the_person_agrees` | The same status item appeared between finding **Schema: download** and clicking it, so the click landed beside the item. | The same product change: the status bar no longer moves under the pointer when a folder opens. |
| Windows `an_extensions_commands_join_the_toolbar_explorer_and_tab_menus` ("main.rs is open") | The test waited a fixed 4 frames for an asynchronous open; with the coordinator also reading files the Windows runner needed more. Indexing does not share the file-open pool (it has its own thread). | The test waits for the open, as the other tests in that file do. |
| macOS `nothing_runs_without_an_indexer` | The test's session now had a standard indexer (the symbol index); whether its store opened within 20 polls was a race that macOS lost. | The test turns the symbol index off, which is what "without an indexer" now means; `symbol_index.rs` covers the default-on path. |

**Rerun: extended run [50474443122](https://github.com/rowan-smith/sorite/actions/runs/50474443122) on `ee382d0c`** (extended tier, real toolchains on all three systems, dev builds): every job green except one Windows test.

| Failure | Root cause | Fix |
|---|---|---|
| Windows `the_workbench_activates_on_first_use_only_and_never_with_ai_off` (activation 62 ms, budget 50 ms) | Not related to indexing (the test opens no folder). The first activation of the AI workbench wrote the conversation store's "history moved" marker durably on the owner thread, even when there was no earlier history to move: folder creation, a temporary file flushed to disk, a rename and a folder flush. A disk flush on the Windows runner costs tens of milliseconds. | The marker is written only when earlier history was actually moved (a one-time step); otherwise activation reads and writes nothing. The test now also checks that activation wrote no file. Budget unchanged. Synchronous persistence on the owner thread is measured in full at AW-013 as the owner required. |

**Confirming run: extended run [50481410714](https://github.com/rowan-smith/sorite/actions/runs/50481410714) on `71161e83`** (extended tier, real toolchains on all three systems): **all 39 jobs green** (3 skipped by design: dev builds, which ran green at `ae832e4e`'s checkpoint run and are unaffected by the follow-up changes). No failure remains unexplained; no test or security control was weakened.

**Symbol de-duplication** was revised to the conservative rule in the decisions above. The view is recomputed from every row that arrived (`SymbolSearch.sources`), so the result does not depend on which source answered first; each regression test checks both orders.

**Interaction while indexing** (native app, release build, Xvfb with software rendering, one fresh configuration per run, so the index builds from empty while the measurement runs; `sorite --perf-startup` and `--perf-typing 200` on a file inside the folder; 3 runs each):

| Workspace (file) | Symbol index | First usable frame | Typing UI pass p95 | Typing frame CPU p95 |
|---|---|---|---|---|
| polyglot-monorepo (`column_reader.cc`, 3,189 lines) | off | 158-187 ms | 2.58-2.81 ms | 4.98-5.81 ms |
| polyglot-monorepo | on | 167-169 ms | 2.29-3.26 ms | 4.98-6.98 ms |
| rust-large (`infer.rs`) | off | 145-148 ms (one 544 ms outlier) | 2.31-2.57 ms | 6.75-7.29 ms |
| rust-large | on | 148-160 ms | 2.53-2.75 ms | 6.74-7.06 ms |

- The first frame does not wait for indexing: the store opens on a worker and the coordinator starts after it. Typing p95 with the index building stayed within about 1 ms of the runs with it off (frame CPU at most 6.98 ms against 5.81 ms on polyglot-monorepo), far below a 16 ms frame; the coordinator yields to input. The files differ from the Phase 3 baseline's, so the absolute numbers are not comparable with it.
- Process PSS at the first usable frame was 164-176 MiB with the index on and 169-180 MiB with it off (one on run read 329 MiB and did not repeat in three more). After 15 idle seconds on polyglot-monorepo, once the index was built: 177 MiB on, 152 MiB off (one run each); the difference is the parsers and store pages the allocator keeps. Carried to P4H-009 (memory reclamation).
- VM figures, advisory, not hardware results (FINAL-000).

**Information classes.** Rows keep their class end to end: syntax `Approximate`, servers `Derived`, exports their declared class (`Authoritative` or `Derived`, never `Textual`), name matches `Textual`. Nothing in P4-006 changes code or draws a semantic conclusion from the index; refactoring (P4-013, P4-014) must not use approximate or textual rows as proof, and stale provider facts are never returned.

**Carried to P4H-009** (recorded in its queue file): store compaction; Windows and macOS resource signals; coordinator and lookup tuning; large-workspace lookup scalability (name-ordered family if needed); memory reclamation; interaction latency on the large manual entries with the index on and off.

**Remaining limitations:** no analysis host exports facts yet, so authoritative declarations and stored references are exercised by tests only; syntax misses generated declarations; a lookup scans the family; references by name have no UI yet; the measurements above are one VM's.

## P4-006 checkpoint: indexing foundation {#p4-006-checkpoint}

Owner review of P4-001 to P4-006 ([queue](./phase-4.md)). Decisions asked: accept [ADR 0099](../adr/0099-semantic-fact-model-and-provider-tiers.md) (semantic facts and provider tiers), [ADR 0100](../adr/0100-index-store-engine-and-layout.md) (redb index store) and [ADR 0101](../adr/0101-indexing-coordinator-and-adaptive-budget.md) (coordinator and adaptive budget), and approve P4-007 onwards.

| Question | Answer and evidence |
|---|---|
| Storage choice | redb, one store per workspace, families with schema versions, checked on open, rebuilt when damaged ([P4-003](#p4-003)). Free pages after many small writes inflate the file (text index, [P4-005](#p4-005-measurements)); compaction is carried to P4H-009. |
| Coordinator behaviour under load | One coordinator per session; yields to typing, competing builds and debug sessions, pauses in Power Save Mode and on battery or thermal pressure where the platform reports it, with hysteresis and no constant polling ([P4-004](#p4-004-measurements)). Since P4-006 it runs by default when a folder is open, because the symbol index is on. |
| Correctness of invalidation | Stamps and content hashes for racy writes, watcher and ignore-file reconciliation, family resets on schema or indexer change, unsaved buffers always read live ([P4-005](#p4-005-trace), [P4-006](#p4-006-trace)); generations gate provider facts. Closing a folder and Invalidate Caches now stop the coordinator before releasing the store. |
| Measured cost on the corpus | Symbol index: 0.25 KiB a declaration, 0.2-5 s first build, lookups under 30 ms up to 83,000 declarations ([above](#p4-006-measurements)). Text index: opt-in because of its 1.2-5.7x disk cost ([P4-005](#p4-005-measurements)). Coordinator idle cost: [P4-004](#p4-004-measurements). |
| Carried | See [follow-ups](#p4-006-follow-ups): P4H-009 items, hardware measurements (FINAL-000), real provider exports (when an analysis host exists). |
| Owner review | 2026-12-19: direction of ADRs 0099-0101 approved subject to the [follow-ups](#p4-006-follow-ups). |
| Owner acceptance | **Accepted 2026-12-19 12:33 UTC.** P4-006 and ADRs 0099, 0100 and 0101 formally accepted; the recorded automated evidence (including confirming extended run [50481410714](https://github.com/rowan-smith/sorite/actions/runs/50481410714)) accepted. Symbol index stays on by default, full-text index opt-in. P4-007 to P4-010 approved, alongside AG-012; next stop: the project model and workspace lifecycle checkpoint after P4-010. Carried and kept: P4H-009 (memory reclamation, compaction, resource-aware scheduling, large-workspace lookup scalability), AW-013 (owner-thread persistence latency), FINAL-000. Instant interaction and progressive intelligence are standing architectural requirements. |

## P4-007: Logical project model and workspace graph {#p4-007}

**Result:** done; [ADR 0103](../adr/0103-logical-project-model.md) proposed for acceptance at the project model and workspace lifecycle checkpoint (after P4-010). Projects, their groups, source sets by role, exclusions, references, configurations and variants now live in one model kept apart from the folder tree, filled only by provider contributions and read by every consumer of project ownership. Architecture: the new [Projects](../architecture/projects.md) page. The only visible change is in the focused project view (below); the user guide for the project view is written with P4-008 and P4-009, when providers fill real facts.

**Changed files:**
- `crates/ide-language-api/src/project_model.rs` (new: `ProjectFacts`, `ProjectGroup`/`GroupKind`, `SourceSet`/`SourceSetKind`, `ProjectReference`, `FactOrigin` with `Evaluation`, `Variant`, bounds, lexical `normalize`; 3 tests), `provider.rs` (`ProjectDescriptor::model`, provider contract 3.17), `lib.rs`; `crates/ide-languages/src/lib.rs` (re-export).
- Every `ProjectDescriptor` literal (39 sites in the six language crates, `ide-languages` and core tests) gains `model: Default::default()`; no provider fills facts yet.
- `crates/ide-contracts/src/wire/invalidation.rs`: `Invalidation::Projects` (vocabulary 1.22).
- `crates/ide-core/src/project_model.rs` (new subsystem `ProjectModelState`; `ProjectModel::build`, membership, closure, cycles, classification keys, `WorkspaceGraph`; `Ide::project_model`, `project_model_at`, `project`, `fresh_project`, `projects_of`, `project_context_for`, `set_project_context`, `project_context_choices`, `project_search_scope`, `project_setting`/`set_project_setting`, `workspace_dependency_graph`), `project_model/tests.rs` (8 tests and an ignored measurement); `session.rs` (field, parts, lifecycle list, rebuild on discovery, restart, cancellation and rediscovery; language-server routing through the model), `toolchains.rs` (rebuild on a toolchain choice), `dependencies.rs` (`DependencyView::direct_package_ids`), `watch.rs` (polled project folders stamp their manifests), and the consumers `tasks.rs`, `debug.rs` (two lookup helpers only), `run_sessions.rs`, `coverage.rs`, `test_explorer.rs`, `profiling.rs`, `ai_host.rs`.
- `crates/ide-core/tests/project_model.rs` (new: 6 session-level tests), `fixtures/ide-fields.txt`, `subsystems.rs`; `tools/ci/test-tiers.toml`.
- `crates/ide-workbench/src/model/explorer.rs`: the focused and open-files views read the model; Sources and References groups; the frame fingerprint is the model generation.
- Docs: [ADR 0103](../adr/0103-logical-project-model.md), [ADR index](../adr/index.md), [Projects](../architecture/projects.md), [Components](../architecture/components.md), sidebar.

**Decisions:**
- **Facts travel on the descriptor**, not through a second provider call: providers already read the manifests during discovery, so a second pass would read them twice. A provider that fills nothing gets the root-as-main default, which reproduces the old deepest-root routing exactly.
- **No ecosystem rule in the core.** Groups are a kind plus a defining file; the core never knows what a `.sln` or `Cargo.toml` is.
- **Active context is explicit and per file.** Without a choice the closest match wins (deepest source set, then discovery order); a stale choice (the file left that project) is ignored rather than deleted, so it applies again if the file returns.
- **Stale is labelled, not dropped.** While discovery re-runs after a manifest change the previous model keeps routing and says `stale`; `fresh_project` serves callers that must not act on it (task scope checks, toolchain status, the AI project graph).
- **Generations only move on content.** Rediscovery that finds the same projects keeps the generation, so frontends and caches do not churn.
- **Search scope from source sets.** A project's search scope is its source folders minus its exclusions and, for the default layout, nested projects; patterns carry the root label when several roots are open.
- **Version control is not a consumer.** It works per repository and never asked for projects; nothing changed there.

### Measurements {#p4-007-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU, Rust 1.97.0, release profile), `cargo test -p ide-core --features testing --release --lib measure_model -- --ignored --nocapture`: building a model at the bound (4,096 projects, 2 source sets and 1 reference each, 4,096 edges) took **11.9 ms**; 10,000 membership lookups for files six folders deep took **7.4 ms** (0.74 µs each). A rebuild happens only when discovery finishes, restarts or a toolchain choice changes, never per keystroke or frame. Virtual machine figures, not hardware results.

### Requirement trace {#p4-007-trace}

| Requirement | Evidence |
|---|---|
| Model: workspace, root, group, project, target, configuration, source set, external library, edges | `ProjectFacts` and `ProjectModel`; roots via `root_id`; targets kept from the descriptor; external libraries through `workspace_dependency_graph` packages; `the_model_is_assembled_from_provider_facts` |
| Several groups and nested projects in one root; a file in several projects; explicit active context | `nested_default_layouts_do_not_claim_each_others_files`, `a_file_in_two_projects_lists_both_closest_first`, `a_file_in_two_projects_shows_both_and_routes_by_the_active_context` |
| Membership and exclusions; project settings layered | `test_and_generated_source_sets_and_exclusions`; `project_settings_layer_and_validate` (model-owned keys only, see limits) |
| Workspace dependency graph query | `Ide::workspace_dependency_graph`, asserted in `the_model_is_assembled_from_provider_facts` |
| Change events with generations | `Invalidation::Projects`; `generations_advance_and_stale_queries_are_refused` |
| One contract, no ecosystem rules in the core | Facts on `ProjectDescriptor`; the core module names no ecosystem |
| Static versus evaluated facts; evaluated need permission and record how | `FactOrigin::{Static, Partial, Evaluated(Evaluation)}`; evaluators arrive in P4-008 and P4-009 |
| Exposed to the frontend apart from the file system view | `Ide::project_model()` snapshot; the focused project view reads it |
| Bounded bookkeeping only on the owner thread; bounds and overload behaviour | Rebuild cost above; limits in ADR 0103 decision 9, each trim noted, `large_graphs_are_bounded_and_say_so` |
| Nothing runs or polls while unused | The model is built only from discovery results; no thread, timer or file access of its own |
| Synthetic provider with nested, overlapping and cyclic structures | `tests/project_model.rs` provider (`*.mproj`), `cyclic_references_terminate_and_are_reported` |
| Generation and stale-query tests; large graph bounds | `generations_advance_and_stale_queries_are_refused`; `large_graphs_are_bounded_and_say_so` |
| Every consumer of project ownership reads the shared model | Language-server routing (`service_root`), tasks (`run_task_action_for`, scope checks, provider lookups), debug (launch defaults, provider lookup), run sessions, tests, coverage, profiling, AI project graph, search scope (`project_search_scope`, `consumers_read_the_shared_model`). Version control has no project consumer |
| A file in two projects shows both and routes by the explicit context | `a_file_in_two_projects_shows_both_and_routes_by_the_active_context`; language-server routing prefers the active context |
| Classification keys (appearance amendment) | `ProjectModel::classification` (`project.<language>`, `build-system.*`, `project.group.*`) and `file_classification` (`role.test`, `role.generated`); `SourceSetKind::key` gives `folder-role.*` |

### Unified UI {#p4-007-unified-ui}

Place: the focused project view of the project tool window (U7). The view now reads the logical model instead of the raw discovery report, without changing its layout: a project row names its group (" · in All") and says when its facts are evaluated, and gains **Sources** (source folders by role) and **References** (referenced projects and shared sources) groups when the provider gives them. While discovery re-runs after a project file changes, the previous projects stay shown with "Project files changed: updating…". Classification keys are published as data through the model for the NF-R11 contract; no new scanning, no new commands.

### Validation {#p4-007-validation}

| Check | Command | Result |
|---|---|---|
| Contract | `cargo test -p ide-language-api -p ide-languages` | Pass |
| Model unit tests | `cargo test -p ide-core --features testing --lib project_model` | Pass: 8 |
| Session-level | `cargo test -p ide-core --features testing --test project_model` | Pass: 6 |
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 989 passed, 1 failed: `settings_catalogue::every_schema_setting_is_catalogued`, caused by the concurrent AG-012 change (`ai.agent.limits`) and fixed there in `7f6d0542` |
| Workbench | `cargo test -p ide-workbench` | Pass: 320 unit and the integration targets |
| Native app | `cargo test -p sorite-desktop explorer` and `project` | Pass: 13 and 7 |
| Lints | `cargo fmt --all -- --check`; `cargo clippy --locked -p ide-core -p ide-workbench -p ide-language-api -p ide-languages -p ide-contracts --all-targets --features ide-core/testing -- -D warnings`; same for `sorite-desktop`; `cargo check --workspace --all-targets` | Pass |

All on the development VM, 2026-12-19. Not run locally: the WebView workbench (no WebView file changed; its host compiles against the same core API in CI) and Windows and macOS (CI runners at the checkpoint).

:::note Watcher in the test VM
On this VM the native watcher reported no events for files modified in place, so the session-level test uses the polling watcher. That exposed a real gap: a polled project folder did not notice a manifest edited in place (its folder time does not change). Polled project folders now also stamp their manifest files.
:::

### Limits {#p4-007-limits}

- No provider fills facts yet: every project has the default layout, no group and static origin until P4-008 and P4-009.
- Project-layer settings cover `project.configuration` and `project.variant` only; there is no workspace settings layer in Sorite yet, so the layering is project over user.
- Active-context choices live for the session; persisting them with the workspace is P4-010.
- The model is rebuilt whole on each discovery; incremental rebuilds and large-workspace lookup measurements on real corpora are carried to P4H-009 (large-workspace lookup scalability).

## P4-008: Project model providers: Cargo and .NET {#p4-008}

**Result:** done; [ADR 0104](../adr/0104-project-model-evaluation-host.md) proposed for acceptance at the project model and workspace lifecycle checkpoint (after P4-010). Rust and .NET projects fill the logical project model with static facts at discovery, and with evaluated facts from the project's own build tool when the person runs **Evaluate Project Model** in a trusted folder. A multi-targeted .NET project gets one variant per target framework with its own references, packages and defines. Architecture: [Projects](../architecture/projects.md#evaluated-models); user pages: [Rust](../languages/rust.md), [C# and .NET](../languages/csharp.md).

**Changed files:**
- `crates/ide-language-api/src/project_model.rs` (evaluation exchange: `EvaluationStep`, `EvaluationOutput`, `EvaluatedModel`, bounds; `Variant::target`; variants bound 256), `provider.rs` (`evaluation_consent`, `evaluation_step`, `read_evaluation`; contract 3.17 documented).
- `crates/ide-core/src/project_model/evaluation.rs` (new: evaluations per project, worker job over the shared `tool_runs` supervisor path, staleness from watcher changes, overlay into the model; `Ide::project_evaluation_consent`, `evaluate_project`, `project_evaluation`, `cancel_project_evaluation`, `forget_project_evaluation`, `project_to_evaluate`), `project_model.rs` (subsystem poll, permission and shutdown hooks; `build_with` overlay), `session.rs` (tick), `watch.rs` (changed paths), `commands.rs` and `command_handlers.rs` (`project.evaluateModel`, trusted).
- `extensions/languages/rust/src/project_facts.rs` (new: static facts, `cargo metadata` steps and reader; 4 tests), `providers.rs` (path dependencies, proc-macro flag, workspace declared and profiles; evaluation methods).
- `extensions/languages/dotnet/src/project_facts.rs` and `project_facts_tests.rs` (new: static facts, MSBuild steps per project and framework, reader; 5 tests), `providers.rs` (`.slnf` solution filters, facts on descriptors, `Directory.Build.targets` and `Directory.Packages.props` as manifests; evaluation methods).
- Tests: `crates/ide-core/tests/project_model.rs` (evaluation through the session with a permission sentinel and staleness), `rust_real.rs` and `dotnet_real.rs` (one real-tool test each), fixtures (`commands.txt`, `access-classes.txt`), `tests/subsystems.rs`.
- `crates/ide-workbench/src/model/explorer.rs` (project rows show evaluating, evaluated, out of date or failed); `apps/desktop/src/app.rs` (consent dialog), `dialogs_tests.rs` (1 test).
- Docs: [ADR 0104](../adr/0104-project-model-evaluation-host.md), [ADR 0103](../adr/0103-logical-project-model.md) (variants bound), [ADR index](../adr/index.md), [Projects](../architecture/projects.md), [Rust](../languages/rust.md), [C# and .NET](../languages/csharp.md), language matrix data (`rust.json`, `dotnet.json`) and page, command reference data and page, UI inventory.

**Decisions:**
- **Providers drive, the core runs.** The provider returns one command at a time and reads the outputs; it never starts a process. The core owns permission, supervision, bounds, staleness and the model, so P4-009 ecosystems need no core change.
- **One-shot processes rather than a resident MSBuild host.** `dotnet msbuild -getProperty -getItem` evaluates without running targets and needs nothing shipped; nothing stays loaded after an evaluation. A resident MSBuildLocator host is the recorded alternative if large solutions need it (ADR 0104).
- **The project's SDK is the evaluation runtime.** `dotnet` started in the project folder follows `global.json`; there is no separate runtime to resolve. The `service` role stays for csharp-ls.
- **Stale means static.** A changed input shows the static facts again with a note, rather than old evaluated facts beside new static ones.
- **Projects stay as discovered.** A .NET descriptor is still a folder of solutions and project files (task, test and debug ids depend on it); each project file is a source set and variants carry the project's name as their target.
- **The Phase 3 `evaluate` task stays** for its current consumers (tasks and test discovery read its file). The model does not use it.

### Measurements {#p4-008-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU), .NET SDK 10.0.405, cargo 1.97.0. One `dotnet msbuild -getProperty -getItem` evaluation of a small project: 0.48 s wall. The real .NET test (two discoveries and a five-command evaluation of a two-project solution with one multi-targeted project) finished in 1.75 s; the real Rust test (two discoveries and a three-command evaluation of a three-package workspace) in 0.43 s. Owner-thread work per finished evaluation is one model rebuild (11.9 ms at the 4,096-project bound, P4-007). Nothing runs before the person asks; virtual machine figures, not hardware results.

### Requirement trace {#p4-008-trace}

| Requirement | Evidence |
|---|---|
| Rust: `cargo metadata` under execution permission (workspaces, members, targets, features, cfg, build scripts, proc-macro crates); static fallback marked partial | `cargo_metadata_evaluates_the_project_model_only_when_trusted` (real cargo), `reads_metadata`, `steps_then_done` |
| Feature and target selection as project context | Features are variants (`<package>: default features`, `<package>: feature <name>`) chosen through `project.variant` (P4-007 project settings); targets as before |
| .NET: `.sln`, `.slnx`, `.slnf`; project references | `several_solutions_and_a_filter_share_one_folder_statically`, `a_filter_lists_projects_relative_to_its_solution` |
| Out-of-process evaluation with the project's SDK: properties, items, conditions, imports, `Directory.Build.*`, central packages, multi-targeting, one model per framework | `msbuild_evaluates_each_target_framework_only_when_trusted` (real SDK), `each_framework_has_its_own_references_and_packages` |
| Static fallback marked unresolved where conditions apply | `several_solutions_and_a_filter_share_one_folder_statically` (origin partial, the condition listed) |
| SDK follows `global.json`, never alters the project | `dotnet` runs in the project folder; the real test checks no `obj/` or `bin/` appears |
| Generated sources and intermediate output identified | `obj/` (or `BaseIntermediateOutputPath`, `CompilerGeneratedFilesOutputPath`) as generated source sets, `bin/` and Cargo `target/` excluded; asserted in the provider tests |
| Never builds, restores or runs targets | Step arguments asserted (no `-t`, `-restore`, `build`; `--no-deps --offline`); real tests check no `obj/`, `bin/`, `target/` or `Cargo.lock` |
| Supervised subprocess, versioned protocol, bounded output and timeouts, lazy, unloaded when idle | `tool_runs` supervision (16 MiB, 120 s, cancel), `EVALUATION_VERSION`, 64 steps, 2 at once; supervisor created on first use; one-shot processes (ADR 0104) |
| Requires execution permission, explained in consent, never on opening a folder | `evaluated_models_need_permission_and_go_stale_when_an_input_changes` (sentinel: provider never asked while restricted), `evaluate_project_model_asks_with_the_consent_text_first` |
| Bounded queues, caches, jobs, buffers | Steps 64, concurrent 2 (refused beyond), results 256, inputs 256, changed paths 256, variants 256 |
| Nothing runs or polls while unused | No thread, timer or process until `evaluate_project`; staleness from the existing watcher |
| Model refresh after editing a project file does not restart the IDE | Staleness and rediscovery in `evaluated_models_need_permission_and_go_stale_when_an_input_changes` and `generations_advance_and_stale_queries_are_refused`, in one session |
| Fixtures: Cargo workspace with features and build script; .NET multi-targeted with conditions, central packages, `Directory.Build.props`; several solutions in one folder | The tests above |
| Real SDK matrix in the extended tier | `rust_real` and `dotnet_real` (opt-in, real-toolchains job); run on the development VM so far |

### Unified UI {#p4-008-unified-ui}

Place: the focused project view (U7) and the command palette. **Evaluate Project Model** (`project.evaluateModel`, palette and main menu, trusted folders) acts on the active file's project, or the first project that can be evaluated, and first shows a dialog with the provider's consent text (Cancel is the default). The project row then reads "evaluating…", "evaluated", "evaluation out of date" or "evaluation failed" from the core; groups, source sets and references come from the model through the P4-007 view. No ecosystem node kind is hard-coded in the shell.

### Validation {#p4-008-validation}

| Check | Command | Result |
|---|---|---|
| Contract and providers | `cargo test -p ide-workbench -p ide-language-api -p ide-languages -p ide-lang-rust -p ide-lang-dotnet` | Pass: 664 (new: 4 Rust, 5 .NET provider tests) |
| Session-level | `cargo test -p ide-core --features testing --test project_model` | Pass: 7 |
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 992 passed, 1 failed: `settings_catalogue::the_catalogue_lists_categories_kinds_and_scopes`, from the concurrent AG-012 `ai.agent.limits` settings (not touched here); still failing on the branch after rebasing onto 9387b71, reported to that thread |
| Real tools | `cargo test -p ide-core --features testing --test rust_real cargo_metadata -- --ignored`; `PATH=$HOME/.dotnet:$PATH cargo test -p ide-core --features testing --test dotnet_real msbuild_evaluates -- --ignored` | Pass (cargo 1.97.0; .NET SDK 10.0.405) |
| Native app | `cargo test -p sorite-desktop --bin sorite` filtered to `explorer`, `project`, `evaluate`, `dialogs` | Pass: 13, 8, 1, 7 |
| Fixtures and generated docs | `commands`, `access`, `ui_inventory` tests; `python3 tools/docs/language_matrix.py --check`; `python3 tools/docs/reference.py --check` | Pass |
| Docs | `npm ci && npm run build` in `docs/` | Pass (only the existing CSS minimizer warning) |
| Lints | `cargo fmt --all -- --check`; `cargo clippy --locked -p ide-core -p ide-workbench -p ide-language-api -p ide-languages -p ide-lang-rust -p ide-lang-dotnet -p sorite-desktop --all-targets --features ide-core/testing -- -D warnings` | Pass |

All on the development VM, 2026-12-19. Not run locally: the WebView workbench (not touched), Windows and macOS (CI runners at the checkpoint), and the reference data refresh through the native app (`DOC_SHOTS=reference` needs a GPU adapter the VM lacks; the one new command row was added to the data by hand and the page regenerated).

### Limits {#p4-008-limits}

- Real-tool evidence so far from the Linux x86_64 development VM; the real-toolchains CI job (Linux, macOS, Windows runners) runs the new tests at the checkpoint.
- .NET: F# and VB projects are not modelled; defines added by targets (such as `NET8_0`) are not in evaluated results; runtime identifiers are not modelled; one evaluation covers at most 64 commands, and projects beyond that are listed as not evaluated. Supported SDK range: evaluated with 10.0.405; `-getProperty`/`-getItem` exist since SDK 8.0.100, older SDKs fail the step with MSBuild's message.
- Rust: host target only; cross-compilation targets are not modelled.
- Evaluated results are not persisted across restarts (P4-010 restores the static model and choices) and staleness relies on the watcher seeing the change.
- The project view shows evaluation state but has no row action yet; the command acts on the active file's project.

## P4-009: Project model providers: Java, JavaScript and TypeScript, Python, C and C++ {#p4-009}

**Result:** done. The four remaining ecosystems fill the logical project model with static facts at discovery and, through the P4-008 evaluation path ([ADR 0104](../adr/0104-project-model-evaluation-host.md)), with evaluated facts from their own tools when the person runs **Evaluate Project Model** in a trusted folder. No core contract changed; the core gained watching of evaluated inputs. Architecture: [Projects](../architecture/projects.md#evaluated-models); user pages: [Java](../languages/java.md), [JavaScript and TypeScript](../languages/javascript.md), [Python](../languages/python.md), [C and C++](../languages/cpp.md).

**Changed files:**
- `extensions/languages/java/src/project_facts.rs` (new: Maven and Gradle static facts; offline effective POM and Gradle init-script steps and readers; 3 tests), `providers.rs` (facts on descriptors, evaluation methods).
- `extensions/languages/javascript/src/project_facts.rs` and `project_facts_tests.rs` (new: workspace facts, `tsc --showConfig` steps and reader; 2 tests), `model.rs` (package `exports`), `providers.rs`.
- `extensions/languages/python/src/project_facts.rs` and `project_facts_tests.rs` (new: layout, namespace packages, uv workspace, path and workspace dependencies, environments as variants, interpreter probe and reader; 3 tests), `providers.rs`.
- `extensions/languages/cpp/src/project_facts.rs` and `project_facts_tests.rs` (new: CMake and Meson facts, CMake File API and `meson introspect` evaluation into a private folder; 5 tests), `providers.rs`.
- `crates/ide-language-api/src/project_model.rs` (source sets bound 64 → 512, exclusions 64 → 256: a Gradle build with many modules has more); [ADR 0103](../adr/0103-logical-project-model.md) decision 9 updated.
- `crates/ide-core/src/project_model/evaluation.rs` (`watched_inputs`, bounded at 1,024), `watch.rs` (folders of evaluated inputs are watched and their files stamped when polled; a folder whose set of stamped files changes takes a new baseline instead of reporting its files as edited).
- Real-tool tests: `java_real.rs`, `javascript_real.rs`, `python_real.rs`, `cpp_real.rs` (one each).
- Docs: [Projects](../architecture/projects.md), the four language pages, language matrix data (`java.json`, `javascript.json`, `python.json`, `cpp.json`) and page.

**Decisions:**
- **Offline, private and nothing built.** Maven runs `-o help:effective-pom`; Gradle runs `--offline --no-daemon` with its project cache in the temporary folder, so no `.gradle/` appears in the project; CMake and Meson configure into a private folder outside the workspace, removed after reading; Python runs with `-E -B`.
- **CMake through the File API, not compile databases.** The codemodel gives targets, their folders, defines, include folders, language standards and dependencies, and `cmakeFiles-v1` lists every listfile read, which become the staleness inputs. Compile databases stay the static source for clangd.
- **Python environments are variants.** Each environment found by its files is a choosable context with its version; evaluation reports editable roots from `sys.path`.
- **Evaluated inputs are watched.** Inputs often sit in folders that are neither a project root nor open in the explorer (a member's `tsconfig.json`, a subproject's build file). Their folders are now watched (natively, or polled with file stamps); found while writing the real tests.
- **A newly stamped folder is not an edit.** When a folder became a project root (or gained evaluated inputs), its first stamped poll reported every manifest as changed, which marked a running evaluation stale. The stamp now records which files were stamped, and a different set is a new baseline.

### Measurements {#p4-009-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU). Wall time of each real-tool test (two discoveries and one evaluation): Gradle 8.14.3 with JDK 21, two modules, 5.1 s (Gradle start dominates); TypeScript 6.0.2 global `tsc`, one member, 1.3 s including a staleness round trip; Python 3.13 venv, 0.5 s; CMake 3.28.3 with GCC 13, two targets, 0.6 s. Owner-thread work per finished evaluation stays one model rebuild. Virtual machine figures, not hardware results.

### Requirement trace {#p4-009-trace}

| Requirement | Evidence |
|---|---|
| Java: Maven reactor and effective model; Gradle multi-project and included builds by a supervised process under permission; source sets, test roots, annotation-processor output, language level per module | `gradle_evaluates_the_project_model_only_when_trusted` (real Gradle: edge `app` → `lib`, `java.release=21`, generated source set, no `.gradle` or `build/` in the project), `maven_effective_pom_gives_modules_folders_and_edges`, `gradle_lines_give_source_sets_generated_output_and_edges` |
| JS/TS: npm, pnpm, Yarn workspaces; `tsconfig` references and path mappings; package exports; generated output | `a_workspace_gives_members_edges_exports_and_output_folders`, `show_config_gives_effective_options_and_path_mappings`, `tsc_evaluates_the_project_model_only_when_trusted` (real tsc: `extends` resolved, path mapping, `rootDir`, `outDir` excluded, nothing emitted) |
| Python: `pyproject.toml` and conventional layouts, environments as project context, namespace packages, test roots; build backends not run without permission | `a_uv_workspace_member_has_its_layout_edges_and_group`, `setup_py_and_dynamic_metadata_are_partial`, `the_interpreter_report_adds_editable_roots_and_the_version`, `the_environment_evaluates_the_project_model_only_when_trusted` (real venv: editable root, version on the `.venv` variant) |
| C/C++: compilation databases, CMake File API under permission, presets, targets, include and define sets, generated headers; Meson introspection | `cmake_configure_evaluates_the_project_model_only_when_trusted` (real CMake: conditional target resolved on every platform, defines, dependency edge, nothing in the project), `a_file_api_reply_gives_targets_defines_dependencies_and_inputs`, `meson_introspection_gives_targets_and_build_files`, `cmake_static_facts_have_presets_targets_and_tests` |
| Static versus evaluated marked | Every provider test asserts `FactOrigin` (static, partial with the reason, evaluated with tool and version) |
| Same contract as P4-008, no ecosystem logic in the core | Only provider crates implement the steps; the core change is ecosystem-neutral input watching |
| Supervised, lazy, unloaded when idle | P4-008 path unchanged (`tool_runs`, 120 s per step, 16 MiB, 64 steps, 2 at once); one-shot processes; Gradle `--no-daemon` |
| Executes project code only with the execution permission; restricted-folder sentinel per evaluator | Each real test asserts the restricted refusal; Python and CMake sentinels (a `.pth` import and `file(TOUCH)`) prove the tool never ran while restricted and did run when trusted; Gradle checks `.gradle`; the synthetic core sentinel from P4-008 |
| No network without consent | Maven `-o`, Gradle `--offline`; tsc, Python and CMake configure do not download (a project's own CMake scripts could, as the consent text says) |
| Untrusted input bounded | Replies 16 MiB, targets 512, defines 64 and folders 32 per target, import roots 64, inputs 256 per project and 1,024 watched, File API file names cannot leave the reply folder (tested) |
| Changed-metadata refresh | `tsc_evaluates_the_project_model_only_when_trusted` (an edit to the member's `tsconfig.json` marks the result stale, polled watcher); P4-008 session test |
| Cross-project edges per fixture | Gradle `project(":lib")`, tsconfig and workspace references, uv `workspace = true` and `path` sources, CMake target dependencies |
| Compatibility matrices with evidence | Four language data files and the generated page (`language_matrix.py --check`) |

### Unified UI {#p4-009-unified-ui}

Place: the focused project view (U7). Nothing new in the shell: the P4-007 view shows the groups, source sets and references of the new ecosystems from the model, and the P4-008 command, dialog and row states cover their evaluations. No ecosystem node kind or icon is hard-coded.

### Validation {#p4-009-validation}

| Check | Command | Result |
|---|---|---|
| Providers and contract | `cargo test -p ide-lang-cpp -p ide-lang-python -p ide-lang-javascript -p ide-lang-java -p ide-language-api -p ide-languages` | Pass (new: 3 Java, 2 JS/TS, 3 Python, 5 C/C++ tests) |
| Session-level | `cargo test -p ide-core --features testing --test project_model --test watch` | Pass: 7, 8 |
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 992 passed, 1 failed: `settings_catalogue::the_catalogue_lists_categories_kinds_and_scopes`, the concurrent AG-012 `ai.agent.limits` settings failure recorded at P4-008 (not touched here); passes after rebasing onto AG-012's fix f89fd1f |
| Real tools | `cargo test -p ide-core --features testing --test <java_real\|javascript_real\|python_real\|cpp_real> <gradle_evaluates\|tsc_evaluates\|the_environment_evaluates\|cmake_configure_evaluates> -- --ignored` | Pass (Gradle 8.14.3, JDK 21; tsc 6.0.2; Python 3.13; CMake 3.28.3, GCC 13) |
| Generated docs | `python3 tools/docs/language_matrix.py --check` | Pass |
| Docs | `npm run build` in `docs/` | Pass |
| Lints | `cargo fmt --all -- --check`; `cargo clippy -p ide-core --features testing -p ide-lang-cpp -p ide-lang-python -p ide-lang-javascript -p ide-lang-java -p ide-language-api --all-targets -- -D warnings` | Pass |

All on the development VM, 2026-12-19. Not run locally: Maven evaluation against real Maven (the VM has no local repository, and Maven runs offline), Meson (not installed on the VM), the WebView workbench (not touched), Windows and macOS (CI runners at the checkpoint).

### Limits {#p4-009-limits}

- Maven evaluation is unit-tested against a recorded effective POM only; it needs the help plugin in the local repository. Meson evaluation is unit-tested only. Corpus entries for the four ecosystems are not added yet (P4H).
- CMake evaluation uses the first configure preset (or none) and reads the first configuration of a multi-config generator; per-file flags are summarised per target (defines, standard, include count), not per file.
- Python evaluation runs the first environment found, not yet the interpreter chosen for the project (it does since [P4-037](#p4-037-toolchain)); build backends never run, so dynamic metadata stays unknown.
- JS/TS evaluation reads `tsconfig` files only; conditional exports and bundler configuration are not evaluated.
- Gradle and CMake evaluation are slow and version-sensitive; evaluated with Gradle 8.14.3 and CMake 3.28.3 (the File API needs 3.14+; `--preset` with `-B` needs 3.21+).
- Real-tool evidence so far from the Linux x86_64 development VM; the real-toolchains CI job runs the new tests at the checkpoint.

## P4-010: Workspace lifecycle: session restore, metadata reload and service unloading {#p4-010}

**Result:** done. A folder comes back the way it was left: editor groups, tabs, cursors and project choices are restored, only the shown tab of each group is opened, contributed tabs come back as inert placeholders, and manifests changed while the folder was closed are named in a notice. After an idle unload, the next request starts the language service again and is answered without any action. Architecture: [session restore](../architecture/lifecycle.md#session-restore) and [restart on next use](../architecture/lazy-loading.md#language-services).

**Changed files:**
- `crates/ide-core/src/workspace_session.rs` (new subsystem `WorkspaceSession`: per-root-set session file, bounded format, writer thread with a one-slot mailbox, manifest stamps; `Ide::restore_session`, `store_session`, `flush_session`, `session_write_status`, `restores_editor_session`; 2 tests), `session.rs` (field, parts, lifecycle list), `lib.rs`, `config.rs` (`ConfigPaths::sessions`), `watch.rs` (`manifest_markers` shared).
- `crates/ide-core/tests/workspace_session.rs` (new: 4 session-level tests), `fixtures/ide-fields.txt`, `subsystems.rs`; `tools/ci/test-tiers.toml`.
- `crates/ide-languages/src/lsp/manager.rs`: semantic requests made while a service starts are held (32 at most) and sent once it is initialised and the document is open; completed exactly once with an error on failure, stop, cancel or shutdown. `tests/lsp_lifecycle.rs`: 1 new test.
- `crates/ide-workbench/src/model/session.rs` (new: restored file placeholders, capture and restore of the arrangement; 2 tests), `shell.rs` (`TabKey::Restored`), `contributed_tabs.rs` (`TabState::Restored`, `open_restored`, `show`, `trim_unavailable`: never-shown tabs stay inert, at most 16 unavailable placeholders), `mod.rs`.
- `apps/desktop/src/session_ui.rs` (new: capture and save at most once a second, flush on folder switch and exit, restore with notices, open placeholders when shown), `session_tests.rs` (new: 3 tests), `app.rs`, `shell_ui.rs`, `contributed_tabs_ui.rs`, `ui_tests.rs`.
- Docs: [lifecycle](../architecture/lifecycle.md#session-restore), [lazy loading](../architecture/lazy-loading.md), [limitations](./limitations.md), [Phase 4](./phase-4.md).

**Decisions:**
- **The core owns the file, the frontend owns the arrangement.** The workbench model captures groups and tabs into a plain `EditorSession`; the core validates, stamps and writes it. Both frontends can use the same API; only the native workbench calls it so far (no WebView change, per the frozen WebView rule).
- **Placeholders, not documents.** A hidden restored tab holds a path and a cursor. Opening it is the ordinary open path when it is first shown, so language services, parsing and file reads follow the existing lazy rules unchanged.
- **Project choices always, editors on request.** Project contexts and project settings are workspace state and are restored in every startup mode; editors only in `restoreSession`, which is the existing startup setting.
- **Writes off the owner thread.** The owner thread hands a value to a one-slot mailbox; serialisation, stamping and the atomic replace run on a writer thread. Identical bytes are not rewritten. This keeps the AW-013 owner-thread persistence concern out of this path.
- **Requests queue during a restart instead of failing.** Previously a request while a service was starting returned "not ready", which made the first use after an idle unload fail. Holding it is bounded and keeps the exactly-once completion rule.
- **Unloading stays idle-grace based.** Services and evaluation processes already unload by policy (profile `idle_grace_seconds`; evaluations are one-shot processes); the resource monitor's Unload and Restart remain the visible lifecycle owner. Memory-pressure unloading is not added (see limits).

### Measurements {#p4-010-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU, Rust 1.97.0, debug profile). `Ide::restore_session` with 22 tabs, two project choices and manifest stamps: **0.26-0.34 ms** (3 runs; `a_session_comes_back_lazily_with_its_project_choices -- --nocapture`). Native warm start with 40 restored tabs (20 files, 20 conversation tabs) in the test harness: **114-150 ms to the third frame**, with **1 document open**, 19 file placeholders, 16 conversation placeholders and **0 provider requests** (`twenty_restored_tabs_open_only_the_shown_ones -- --nocapture`). Virtual machine and test-harness figures, not hardware results.

### Requirement trace {#p4-010-trace}

| Requirement | Evidence |
|---|---|
| Restore open documents, editor state, groups, project context and run configuration choice, lazily | `a_session_comes_back_lazily_with_its_project_choices`, `the_arrangement_is_saved_and_comes_back`, `restoring_creates_keys_only_and_capture_gives_the_session_back`; run configuration choice already persisted (`run_configs.rs` private state). Selections beyond the cursor and folds: not restored (limits) |
| Warm start with twenty restored tabs loads only the visible ones, measured | `twenty_restored_tabs_open_only_the_shown_ones` (1 document open; a hidden tab opens with its cursor when shown); measurements above |
| Restoration never starts a language service for a hidden editor | Placeholders do not open documents; same test asserts one open document |
| 20 restored conversation tabs: no activation, no provider contact, no network (AW amendment) | Same test: 16 kept placeholders, no extension activation, 0 requests; `contributed_tabs.rs` keeps never-shown tabs inert on registry changes |
| Restart with moved, deleted and externally changed files | `moved_deleted_and_changed_files_and_metadata_changed_while_closed`, `a_deleted_file_is_not_reopened_and_says_so` |
| Metadata change while closed; refresh affected projects only | Same core test (changed manifest named); model rebuilt from disk at open, watcher refresh while running (P4-007, P4-009) |
| Corrupt state falls back to an empty session with a notice | `a_damaged_session_file_gives_an_empty_session_with_a_notice` (damaged, oversized and newer versions) |
| Idle unloading with transparent restart; unload and restart with requests in flight; next request succeeds without user action | `a_request_after_an_idle_unload_restarts_the_server_and_is_answered`, existing `idle_services_are_released_after_grace_and_reused_within_it`, `every_accepted_request_completes_exactly_once`, `crashed_server_restarts_while_documents_need_it` |
| Reliable close: flush state, stop owned processes, release the index store | Session flushed at exit and folder switch (`on_exit`, `open_path`); subsystem `shutdown` joins the writer; owned processes and index store as before (`shutdown_all`, P4-004 coordinator stop) |
| Unload decisions belong to the lifecycle owner and are visible in the resource monitor | Unchanged: language service manager decides; Phase 3 030 monitor shows and controls them |
| Bounded work on the owner thread; bounds and overload | 256 KiB, 256 tabs, 8 groups, 512 stamps, 512-byte tokens, 16 unavailable placeholders, 32 queued requests; writer thread; save at most once a second |
| Nothing runs while unused | The writer thread waits on a condition variable; no timer or poll |
| Untrusted input bounded | Session file size, version and every list bounded; tabs outside the roots dropped (`bounds_drop_bad_tabs_and_fix_indexes`) |
| No workspace code, no network | Restore reads one file under the config folder; nothing is executed |

### Unified UI {#p4-010-unified-ui}

Place: shell persistence (U4). Restored tabs use the shared tab strip and the existing contributed-tab placeholder; notices use the shared notification path. Tool-window sizes, visibility, selected views and the dock tab were already persisted with the layout (ADR 0040); this package adds editor groups, tabs and focus. No new view or command.

### Validation {#p4-010-validation}

| Check | Command | Result |
|---|---|---|
| Session-level | `cargo test -p ide-core --features testing --test workspace_session --test subsystems --test foundations --test semantics --test languages` | Pass: 4, 5, 1, 21, 8 |
| Language services | `cargo test -p ide-languages` | Pass (lsp_lifecycle 25, including the new test) |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 257 passed, 8 ignored |
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 998 passed, 1 failed under full-suite load: `attach::tests::an_own_process_is_read_and_a_reused_number_is_noticed` read the child's name before it ran `exec` (a race in the test, unchanged since Phase 3); the test now waits up to 5 s for the exec, and passes |
| Workspace build | `cargo check --workspace --all-targets --locked` | Pass |
| Lints | `cargo fmt --all -- --check`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings`; `cargo clippy -p ide-languages -p ide-workbench -p sorite-desktop --all-targets -- -D warnings` | Pass |
| Docs | `npm run build` in `docs/` | Pass |

All on the development VM, 2026-12-19. Windows and macOS: CI runners at the checkpoint. The WebView workbench does not restore editor sessions (frozen).

### Limits {#p4-010-limits}

- Selections beyond the cursor, folds and the exact scroll position are not restored; the cursor is revealed instead of restoring the top line.
- Evaluated project models are not persisted; the static model is rebuilt at open.
- No memory-pressure unloading of language services; only idle grace and the resource monitor's manual Unload and Restart.
- Only the native workbench restores editors.

## P4-010 checkpoint: project model and workspace lifecycle {#p4-010-checkpoint}

Owner review of P4-007 to P4-010 ([queue](./phase-4.md)). Decisions asked: accept [ADR 0103](../adr/0103-logical-project-model.md) (logical project model) and [ADR 0104](../adr/0104-project-model-evaluation-host.md) (project model evaluation), and approve P4-011 onwards.

| Question | Answer and evidence |
|---|---|
| Evaluated-model security | Evaluation runs only on an explicit command in a trusted folder after a consent dialog naming the tools; each step is a supervised one-shot process (120 s, 16 MiB, 64 steps, 2 at once), offline where the tool allows, writing only to a private temporary folder. Restricted folders refuse, proven by sentinels per evaluator ([P4-008](#p4-008), [P4-009](#p4-009-trace)). Results go stale on input changes and fall back to static facts. |
| Cross-platform project discovery | Static discovery for six ecosystems, real-tool evaluation tests for Cargo, .NET, Gradle, tsc, Python and CMake on Linux; Windows and macOS from the extended CI run below. Maven and Meson evaluation unit-tested only. |
| Updated compatibility matrices | Language matrix data and generated page updated at [P4-009](#p4-009); `language_matrix.py --check` passes. |
| Workspace lifecycle | [P4-010](#p4-010): lazy restore (one document for twenty tabs), inert contributed tabs, restart on next use. |
| Extended CI | Extended run [50506668805](https://github.com/rowan-smith/sorite/actions/runs/50506668805) on 3862b99 (contains P4-007 to P4-010 and the fixes below) **passed**, including real tools on Windows and macOS (java, cpp, langs, javascript, tests-debug). Earlier checkpoint run [50503885049](https://github.com/rowan-smith/sorite/actions/runs/50503885049) (2f830d8) found three Windows failures in this package set, each root-caused and fixed: the second csharp-ls test hit the known 60 s start limit beside the new MSBuild evaluations (both csharp-ls tests now run alone on Windows, MV-3, ea768cd); the CMake evaluation fixture used `if(UNIX)` (2fb3426); Gradle failed to delete its lock in a project cache under the 8.3 short temporary path (long path, cache removed after reading, 1ecc2b5). Its remaining failures belonged to AG-012 (containment unit tests, fixed there in 3862b99 and f6724e5). Two one-off failures in 50506668805 passed on rerun (netcoredbg `configurationDone` on Windows; Maven Surefire result read during download errors). |
| Dev builds | Native and WebView dev builds for Linux, Windows and macOS built and packaged in [50503885049](https://github.com/rowan-smith/sorite/actions/runs/50503885049) and [50519166891](https://github.com/rowan-smith/sorite/actions/runs/50519166891) (383dc86, all passed). **Open:** the Windows native dev build's Markdown preview workload timed out at the first preview open in 3 runs (2f830d8 twice, fd08e3d) and passed in 50519166891, on the same runner image. The same workload passed in the Preview host (Windows) job on 3862b99 (first open 1.3 s); in this job the first open has always taken about 7 s (7.2 s now, 6.7-7.5 s at P4-006). No failing run has a log yet: the driver now keeps the app's log and prints it on failure (383dc86), and nothing in P4-007 to P4-010 changes preview spawning. Root cause not established. |
| Windows preview timeout, next occurrence | Caught in [50524144928](https://github.com/rowan-smith/sorite/actions/runs/50524144928) (a5cd987) with the app log: the workspace opened trusted on the software rasteriser, and nothing after that, so the preview host was never asked to start. The workload's timeout report now names each preview tab's stage, whether its host exists, its group and whether its window is shown, and the app logs each host start or failure. Tracked reliability issue for [P4-043](#p4-010-carried); no timeout was raised. |
| Owner acceptance | **Accepted 2026-12-20 03:43 UTC.** P4-010 accepted; ADRs 0103 and 0104 formally accepted. P4-011 to P4-015 approved, stopping at the navigation and refactoring checkpoint. Conditions are listed under [carried](#p4-010-carried). |

### Carried from the P4-010 acceptance {#p4-010-carried}

- **Windows dev-build preview timeout:** an explicit tracked reliability issue. Keep the diagnostic logging, investigate the next occurrence, and resolve it or record an evidence-backed owner decision before P4-043 acceptance. Never raise timeouts or weaken verification to get green CI.
- **Standing:** instant interaction, progressive intelligence and lazy session restoration.
- **Contributed-tab placeholders:** review the 16-placeholder limit so that saved tab arrangements are never lost silently. *Reviewed (P4-011 start):* the 16-placeholder limit on the strip is kept (it bounds what a window holds for extensions that are off), but the tabs over it are no longer dropped from the session. They are kept in the folder's saved arrangement, in their group, until their extension is on again, and the notice says so (`tabs_left_out_at_restore_stay_in_the_saved_arrangement`).
- **Selected context:** semantic navigation and refactoring respect the explicitly selected project, target, build configuration and interpreter. Where evaluation does not yet honour the selected context, label the result that way and refuse unsafe semantic operations that depend on it.
- **Evaluation consent:** explicit consent stays. Offline flags are not sandboxing and do not guarantee that no network or file system effects happen.
- **Phase 4H:** project model rebuild costs and evaluated-model caching go to P4H-009 and P4H-011; memory-pressure unloading and resource reclamation go to P4H-010.
- Remaining provider limitations and deferred physical verification are kept.

## P4-011: Solution-wide semantic navigation {#p4-011}

**Result:** done, with the gaps listed under limits. Find References and Go to Implementations reach the projects that depend on the file's project, through their language servers when those are already running. Results stream into one list grouped by project and class, and the list says which projects were not searched and which selected configurations the servers do not apply. Back and Forward move through a navigation history saved with the folder's session. Names in AI answers resolve across the workspace through the symbol index, with ambiguous names offered as a choice. Architecture: [solution-wide navigation](../architecture/languages.md#solution-wide-navigation); guide: [references across projects](../guides/editor.md#references-across-projects) and [Back and Forward](../guides/editor.md#back-and-forward).

**Changed files:**
- `crates/ide-core/src/navigation.rs` (new, a child module of `semantics`): fan-out over the project graph (`MAX_FANOUT_PROJECTS` 32, `MAX_FANOUT_SERVERS` 8, `MAX_RESULTS` 10,000), merge and de-duplication, streaming publication, cancellation and stale rejection, project labels (the build target inside a solution), `Ide::semantic_context` and `SemanticContext::note`.
- `crates/ide-core/src/semantics.rs`: `ResultClass` (exact, approximate, textual), `Access`, `LocationItem.{class, project, access}`, `LocationList.{partial, context, searching, query}`; Find References and Go to Implementations start the fan-out; the plain list names its projects and context notes. `dependencies.rs`, `linefiles.rs`: list literals.
- `crates/ide-core/src/ai_links.rs`: `Ide::request_answer_symbol_links` and `answer_symbol_links` (worker lookup through the symbol index, `AnswerLink::Choice`, `SymbolPlace`, `MAX_CHOICES` 20, stale refusal). `session.rs`: `waker_handle`.
- `crates/ide-core/src/workspace_session.rs`: `EditorSession.history` (`HistorySession`, `PlaceSession`, `MAX_HISTORY` 100, `bounded_history`). `commands.rs`, `keybindings.rs`: `go.back` (Ctrl+Alt+Left) and `go.forward` (Ctrl+Alt+Right), frontend commands in the Go category.
- `crates/ide-languages/src/bin/fake_lsp/semantic.rs`: references read an unopened file from disk, as real servers do.
- `crates/ide-workbench/src/model/navigation.rs` (new: history model, 4 tests), `references.rs` (groups by file and class, project and searching in the summary, notes, folds and selection kept while a list streams; 2 new tests), `session.rs` and `shell.rs` (history captured and restored), `conversation.rs` (workspace symbol links in conversation tabs, one link per place for an ambiguous name), `ai.rs`, `app_menu.rs` (Back and Forward in the Go menu).
- `apps/desktop/src/navigation_ui.rs` (new: record jumps, Back and Forward), `references_ui.rs` (project and class on file rows, notes under the summary), `app.rs` (jumps recorded on navigation events; history follows renames and deletions; reset on folder switch), `shell_ui.rs`, `ui_tests.rs` (2 new tests), `session_tests.rs`.
- Tests: `crates/ide-core/tests/semantics.rs` (fan-out), `symbol_index.rs` (workspace links), `dotnet_real.rs` (three projects with csharp-ls and the latency measurement), `facts.rs`, `workspace_session.rs`; fixtures `commands.txt`, `access-classes.txt`.
- Docs: [languages](../architecture/languages.md#solution-wide-navigation), [AI links](../architecture/ai.md), [lifecycle](../architecture/lifecycle.md#session-restore), [editor guide](../guides/editor.md#references-across-projects), keyboard and command references, unified UI inventory, [language compatibility](./language-compatibility.md) (new dimension "Solution-wide navigation"; `tools/docs/language_matrix.py` and the schema).

**Decisions:**
- **Ask running servers only.** The project graph names the dependents; their servers are asked only when running or starting, and a dependent whose server is not running is named as not searched. Starting servers per query would multiply memory (the package's known risk) and break instant interaction. Opening one of the project's files starts its server as usual.
- **One server's answer is complete when it covers the solution.** csharp-ls (one server per solution) and rust-analyzer (one per Cargo workspace) answer for every member themselves. The fan-out matters where projects have their own servers (Rust crates joined only by path dependencies; any provider whose service root is a project). With no dependents, the list is the plain answer, unchanged.
- **Selected context is reported, not assumed.** No language server receives `project.configuration` or `project.variant` yet. A project with either selection is therefore "not applied", and its results carry a note that they follow the server's default (owner condition at the P4-010 acceptance). P4-013 uses the same `Ide::semantic_context` to refuse code changes that depend on such answers.
- **Unsaved text stays with its own server.** Other projects' servers read files from disk, so a dirty document is not sent to them; the list says so.
- **Navigation history in the frontend model.** Places are frontend concepts (groups, contributed tabs); the core stores the bounded history with the session. Jumps within ten lines in one file are one stop, and going back from elsewhere keeps that place as a stop so Forward returns to it.
- **AI links: a choice, never a guess.** An exact name with one declaration is a link; several are listed one link per place with its file, line and container. A qualified name keeps only declarations whose container matches. Sharing and the outbound path policy filter every place. A lookup is refused as stale when the folders, permissions, index counts or any open document changed.

### Measurements {#p4-011-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU, Rust 1.97.0, debug profile, .NET SDK 10.0.405, csharp-ls 0.28.0). Find References on `Pricing.WithVat` in the three-project .NET fixture with a warm server, measured from the request to the complete list (20 runs after one warm-up, tight polling loop): **p50 2.7 ms, p95 5.1 ms** (`csharp_ls_serves_the_solution -- --ignored --nocapture`). A first attempt polled every 50 ms and reported about 101 ms, which measured the polling interval; the loop was replaced before recording. No other real server was measured across projects (see limits). The corpus entries of P4-001 were not used: rust-analyzer is not installed on the VM and no corpus entry has a multi-project .NET solution.

### Requirement trace {#p4-011-trace}

| Requirement | Evidence |
|---|---|
| Fan-out decided from the project graph, merge and de-duplication | `references_reach_dependent_projects_with_running_servers` (core library and two dependents; the running one answers, merged and grouped) |
| Results grouped by project and class; read and write access where reported | Same test (projects); `csharp_ls_serves_the_solution` (three .NET projects, "in 3 projects"); `several_projects_and_classes_are_told_apart` (workbench). `Access` is carried; no wired provider reports access yet (limits) |
| Navigation history across documents, groups and virtual documents, persisted within a bound | `back_and_forward_across_files_groups_and_virtual_tabs`, `bounded_and_kept_with_the_session`, `back_and_forward_return_to_where_the_person_was` (desktop, saved in the session) |
| History after file rename and deletion | `renamed_files_are_followed_and_deleted_ones_skipped_or_dropped`; desktop test (file deleted outside Sorite is skipped) |
| Streaming, cancellation, stale rejection | Core test: an edit while answers are coming leaves nothing searching and merges no late answer; `a_streaming_list_keeps_folds_and_selection` |
| Partial states when a provider is loading or unavailable | Core test: "tools: not searched (its language server is not running…)"; restart, failure and stop notes in `finish_fanout` and `cancel_fanout` |
| No provider started only to answer a query | Core test asserts `services_spawned` is unchanged by the query |
| Selected configuration labelled (owner condition) | Core test: "app: the selected configuration release is not applied…"; `semantic_context` |
| Latency p50 and p95 for warm providers | Measurements above (csharp-ls) |
| Multi-project fixtures per ecosystem with real providers, or gaps recorded | .NET verified on the VM; Rust, Python, Java, JavaScript and TypeScript, C and C++ recorded as implemented and not yet checked with real servers ([matrix](./language-compatibility.md)) |
| Two providers returning overlapping results | Merge de-duplicates by position (`merge`); exercised when the document's file is open on both servers (fake server reads it from disk). No test with two real servers |
| One navigation service; the frontend renders one result model | `navigation.rs` in the core; the References view reads `LocationList` only |
| No work on the UI or owner thread beyond bookkeeping; bounds | Requests are asynchronous; merging is bounded by `MAX_RESULTS`; project labels cached per folder; history 100; AI link lookups on a worker, 32 names, 20 places each |
| Nothing runs while unused | No timers; work happens only on a request or an answer |
| AI answer links workspace-wide (amendment): ambiguous names, stale index, excluded root, `MAX_LINKS` | `answer_names_resolve_workspace_wide_through_the_symbol_index` (all four); `answer_names_link_to_declarations_across_the_folder` (desktop conversation tab) |
| No result without its class | `LocationItem.class` is not optional; approximate and textual groups are labelled and dimmed in the view |

### Unified UI {#p4-011-unified-ui}

Place: usages in the References bottom-dock tab (U8), with project and class on the file rows, notes under the summary, and the summary counting projects and answers still coming; exact results come first and non-exact groups are labelled and dimmed. Back and Forward are registered commands in the Go menu and the palette with default keys (U14). Workspace symbol links appear in the conversation tab's link row. No hard-coded command path; the inventory lists `go.back` and `go.forward`.

### Validation {#p4-011-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1003 passed, 0 failed, 121 ignored |
| Real .NET | `cargo test -p ide-core --features testing --test dotnet_real csharp_ls_serves_the_solution -- --ignored --nocapture` (SDK 10.0.405, csharp-ls 0.28.0) | Pass |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 259 passed, 8 ignored |
| Workbench and language services | `cargo test -p ide-workbench -p ide-languages` | 555 passed |
| Fixtures | `UPDATE_COMMANDS=1` (commands), `UPDATE_UI_INVENTORY=1` (inventory page), `UPDATE_KEYBOARD_REFERENCE=1` (keyboard guide); `access-classes.txt` and the command reference data edited by hand (the reference generator needs a GPU adapter); `python3 tools/docs/language_matrix.py --check` | Pass |
| Workspace build | `cargo check --workspace --all-targets --locked` | Pass |
| Lints | `cargo fmt --all -- --check`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings`; `cargo clippy -p ide-languages -p ide-workbench -p sorite-desktop --all-targets -- -D warnings` | Pass |
| Docs | `npm run build` in `docs/` | Pass |

All on the development VM, 2026-12-21. Windows and macOS: CI runners at the checkpoint.

### Limits {#p4-011-limits}

- Only usages and implementations fan out. Definitions and type definitions come from the document's own server, which sees the projects it depends on; there is no Go to Type Definition command yet.
- No provider wired here returns approximate or textual usages or read and write access, so the classes other than exact and `Access` are carried but empty in practice. Symbol search keeps its own exact and approximate separation (P4-006).
- Selected configurations and variants are not passed to any language server; every result for a project with a selection is labelled. Passing them is provider work for later packages.
- A file with unsaved changes is not searched in other projects.
- Real multi-project runs exist only for .NET (csharp-ls, development VM). rust-analyzer is not installed on the VM; the other ecosystems have no real multi-project navigation test yet.
- History records jumps that go through navigation events (definitions, references, problems, search results, links); opening a file from the Explorer or switching tabs is not a jump.
- The WebView workbench is frozen and has neither the grouped view nor history.

## P4-012: Hierarchies and related-symbol navigation {#p4-012}

**Result:** done, with the gaps listed under limits. Call and type hierarchies open as a tree in a new right-dock **Hierarchy** tool window whose levels are asked of the language server one at a time, when the person expands a row. Go to Test or Source pairs files by name and adds the tests the test index knows. Show Related Symbols lists every declaration with the name at the caret. Library sources outside the folder open read-only with a bar that says what they are; generated sources are marked, with a link to their input when the file names it. Verified with three real servers on the development VM. Architecture: [hierarchies and related navigation](../architecture/languages.md#hierarchies-and-related-navigation); guide: [hierarchies](../guides/editor.md#hierarchies), [Go to Test or Source](../guides/editor.md#go-to-test-or-source), [related symbols](../guides/editor.md#related-symbols), [library and generated files](../guides/editor.md#library-and-generated-files).

**Changed files:**
- `crates/ide-languages/src/lsp/semantic.rs`: hierarchy answers decode to items (`SemanticResponse::CallEdges`, `CallEdge`, `TypeItems` for supertypes and subtypes, `MAX_HIERARCHY_ITEMS` 1,000); `hierarchy_locations` flattens them for the location-list path.
- `crates/ide-core/src/hierarchy.rs` (new, a child module of `semantics`): `HierarchyTree`, `HierarchyNode`, `Children`, `TreeStatus`; `Ide::open_hierarchy`, `expand_hierarchy_node`, `reverse_hierarchy`, `open_hierarchy_node`, `close_hierarchy`; own request tags, `MAX_NODES` 2,000, `MAX_CHILDREN` 200, `MAX_IN_FLIGHT` 8, recursion marking, stale-generation and permission rejection.
- `crates/ide-core/src/source_origin.rs` (new): `SourceOrigin`, `dependency_kind`, `Ide::source_origin`, `is_read_only`, `generator_input`. `session.rs` (`edit` and `save` refuse read-only sources), `replica.rs` (`ReplicaError::ReadOnly`).
- `crates/ide-core/src/related.rs` (new): `Ide::go_to_test_or_source`, `show_related_symbols`, `tested_name`; finished from `semantics_tick`, which now receives the poll's events.
- `crates/ide-core/src/semantics.rs` (modules, state, routing, reset closes the tree, a clearer note for results that are server documents rather than files), `symbols.rs` (`kind_label` shared), `commands.rs`, `command_handlers.rs`, `keybindings.rs` (`language.goToTestOrSource` Ctrl+Shift+T, `language.showRelatedSymbols`).
- `crates/ide-workbench/src/model/hierarchy.rs` (new: rows, expansion, keyboard, 2 tests), `views.rs` (the `hierarchy` view on the right dock), `shell.rs` (offered only while a tree is open), `events.rs`, `app_menu.rs` (Go menu).
- `apps/desktop/src/hierarchy_ui.rs` (new), `app.rs` (hierarchy commands open the tree; the source-origin bar), `shell_ui.rs`, `icons.rs`, `main.rs`, `ui_tests.rs` (1 new test).
- Tests: `crates/ide-core/tests/semantics.rs` (tree; unsupported capability), `project_model.rs` (generated, dependency, source/test), `symbol_index.rs` (related symbols), `dotnet_real.rs`, `rust_real.rs`, `python_real.rs`; fixtures `commands.txt`, `access-classes.txt`.
- Docs: [languages](../architecture/languages.md#hierarchies-and-related-navigation), [editor guide](../guides/editor.md#hierarchies), keyboard and command references, unified UI inventory, [language compatibility](./language-compatibility.md) (new dimension "Hierarchies and related navigation").

**Decisions:**
- **A tree in the core, levels on demand.** The first level comes at once; deeper levels only when a row is expanded, so a large call graph costs nothing until it is explored. The tree keeps the server's own items and sends them back unchanged; nothing is inferred from text.
- **The list path stays.** The WebView workbench is frozen and still calls `show_hierarchy`; the decoder returns items and the core flattens them for that list. The native window opens the tree instead.
- **Read-only means outside the folder.** Dependency caches and toolchain sources outside every open folder are never edited or saved (`edit`, replica updates and `save` refuse). A vendored package inside the folder (`node_modules`, `.venv`) and generated sources stay editable, because people do patch them, and the bar says what they are. Classification reads paths and the project model only, so it costs nothing on the typing path.
- **Generated sources come from provider facts.** Only source sets the project model marks generated count. The input is named only when the file names it and that file exists in an open folder; Sorite does not guess generators.
- **Pairs by name are approximate.** Source and test files are paired by naming conventions, with the same extension, over the listing Quick Open already holds (never a second walk). Tests the test index knows are added as exact places; several places in one file go to that file.
- **Related symbols from the symbol index.** An exact name match, marked approximate; Find References remains the usages command, rather than starting a second reference search.
- **Owner conditions.** The tree carries the same selected-context note as P4-011 (`semantic_context`): a project whose selected configuration or variant the server does not apply says so above the tree. Nothing here changes code, so no refusal is needed yet (P4-013).

### Measurements {#p4-012-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU, Rust 1.97.0, debug profile). No latency is claimed for hierarchy levels: each is one request to a warm server, the same path as P4-011's references (csharp-ls p50 2.7 ms there). The real-server tests finish in 3 to 9 s including server start and indexing. Bounds rather than timings protect interaction: 2,000 nodes, 200 children, 8 expansions in flight, 200 source/test results, 20 header lines read for a generator input.

### Requirement trace {#p4-012-trace}

| Requirement | Evidence |
|---|---|
| Type hierarchy, inheritance, implementations; incoming and outgoing calls, lazily | `hierarchy_trees_expand_level_by_level_from_the_server` (fake server: first level at once, deeper on expansion, recursion, reverse, close); `csharp_ls_serves_the_solution` (callers of `WithVat`, expansion, subtypes of an interface and its supertypes back); `rust_analyzer_hierarchies_and_library_sources` (callers across two crates, two levels); `pyright_call_hierarchy_and_test_pairs` (callers including a module) |
| Unsupported capability paths | `servers_without_a_capability_are_not_asked` (`open_hierarchy` refused by name); rust-analyzer and Pyright type hierarchy refused by name in their real tests |
| Source and test navigation both ways, approximate where by convention | `generated_dependency_and_test_sources_are_told_apart` (both ways); csharp-ls (`Pricing.cs` to `PricingTests.cs`); Pyright (`pricing.py` to `tests/test_pricing.py` and back); `test_names_follow_the_common_conventions` |
| External dependency sources read-only with provenance | Core test (Cargo registry: edit and save refused, label); rust-analyzer: Go to Definition on `String` opens the toolchain's `string.rs` as read-only "Rust toolchain source"; desktop test (bar shown, typing changes nothing) |
| Generated sources with a marker and the generator input | Core test (generated source set, `source: api.proto` resolved inside the folder); desktop bar with **Open Input** |
| Related symbols: declarations, overloads, partial definitions | `related_symbols_list_every_declaration_with_the_name` |
| Decompiled documents | Artifact virtual documents (Phase 3 021 to 025) unchanged; language-server documents that are not files are counted and named in the result note (limits) |
| Hierarchies are provider-backed | Every level is a server request with the server's item; no text inference in the core |
| Registered right tool window with contextual visibility (U11) | `hierarchies_open_as_a_tree_and_library_files_say_they_are_read_only` (not offered before, shown on the command, Right expands, Enter opens, Close removes it) |
| Bounds and overload behaviour | `MAX_NODES`, `MAX_CHILDREN` (row says "first N shown"), `MAX_IN_FLIGHT` (refused with a message), `MAX_HIERARCHY_ITEMS`, `MAX_RELATED` |
| Nothing runs while unused | No timers; the related tick is two `Option` checks; the tree asks only on open and expansion |
| Matrices record providers that do not advertise | [Language compatibility](./language-compatibility.md): rust-analyzer and Pyright without type hierarchy, csharp-ls with both |

### Unified UI {#p4-012-unified-ui}

Place: the Hierarchy tool window on the right dock, offered only while a hierarchy is open (U11), built on the shared row, focus and label components; the four hierarchy commands, Go to Test or Source and Show Related Symbols are registered commands in the Go menu, the editor context menu and the palette. Source and test lists and related symbols reuse the References tab. The source-origin bar uses the shared banner component. The inventory lists the new commands; the window view is native-only and noted on the commands.

### Validation {#p4-012-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1007 passed, 2 failed, 123 ignored; the 2 (a fixture line out of order, a trailing full stop kept in a generator input name) fixed and re-run: pass |
| Real .NET | `dotnet_real csharp_ls_serves_the_solution -- --ignored` (SDK 10.0.405, csharp-ls 0.28.0) | Pass (4 runs; see limits for the first) |
| Real Rust | `rust_real rust_analyzer_hierarchies_and_library_sources -- --ignored` (rust-analyzer 1.97.0, installed for this package with `rustup component add rust-analyzer`) | Pass |
| Real Python | `python_real pyright_call_hierarchy_and_test_pairs -- --ignored` (Pyright on PATH) | Pass |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 259 passed, 1 failed, 8 ignored. The failure, `merge_requests_are_read_when_asked_and_a_comment_is_sent_once_as_shown` (no node labelled "Comment"), is in a view this package does not touch and passed 3 times out of 3 when run alone; recorded as a timing failure under full-suite load |
| Workbench and language services | `cargo test -p ide-workbench -p ide-languages` | 557 passed |
| Fixtures | `UPDATE_COMMANDS=1`, `UPDATE_UI_INVENTORY=1`, `UPDATE_KEYBOARD_REFERENCE=1`; `access-classes.txt` and the command reference data edited by hand; `python3 tools/docs/language_matrix.py --check` | Pass |
| Workspace build | `cargo check --workspace --all-targets --locked` | Pass |
| Lints | `cargo fmt --all -- --check`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings`; `cargo clippy -p ide-languages -p ide-workbench -p sorite-desktop --all-targets -- -D warnings` | Pass |
| Docs | `npm run build` in `docs/` | Pass (after fixing one broken link) |

All on the development VM, 2026-12-21. Windows and macOS: CI runners at the checkpoint.

### Limits {#p4-012-limits}

- Language-server documents that are not files (csharp-ls `csharp:/metadata/...` decompiled sources, Eclipse JDT `jdt://` class files) are not opened; the list says how many results it left out. Decompiled artifact documents from Phase 3 still open from the artifact view.
- Attached sources (source jars beside binary ones) are not looked up; a language server that resolves them itself works as any other file.
- Java, JavaScript and TypeScript, and C and C++ hierarchies are checked with the fake server only; which hierarchies their servers advertise is not yet recorded from a real run.
- While a server indexes it may answer a level with `content modified` or with fewer items. A failed level can be expanded again; a level answered too early is refreshed by opening the hierarchy again (seen with rust-analyzer).
- Generator inputs are found only when the generated file names them in its first 20 lines; no generator configuration is read.
- Pairs by name only cover the listed conventions and the same extension (no `src/main` to `src/test` mirroring by folder).
- The csharp-ls source/test step failed once on its first run, then passed three times. The likely cause, seen the same way with Pyright, was that tests the test index knew in the one matching file turned the answer into a list instead of opening the file; one file now always opens. The test prints notices so a repeat would show its cause.
- The WebView workbench keeps the location-list hierarchies and has no tree, bar or new commands.

## P4-013: Refactoring transaction engine and safety {#p4-013}

**Result:** done, with the gaps listed under limits. Every refactoring is still one `EditProposal` through the shared commit engine (ADR 0058), now with a kind (semantic, textual or general), a native **Refactoring Preview** tab with per-file and per-change inclusion, approval checked in the host, redo, and a journalled multi-file save that rolls back on failure or cancellation and is recovered by one action after a crash. Semantic refactorings are refused while a project's explicitly selected configuration, target or interpreter is not applied by its server. Proposed [ADR 0105](../adr/0105-workspace-refactoring-transactions.md); architecture: [refactoring transactions](../architecture/history-and-file-operations.md#refactoring-transactions); guide: [refactoring preview](../guides/editor.md#refactoring-preview).

**Changed files:**
- `crates/ide-core/src/transaction.rs`: `ChangeKind` on `EditProposal` (`General`, `Semantic`, `Textual`, with labels); `Conflict::Context` and `Conflict::NeedsApproval`; context conflicts first in `plan`; records keep the revisions they started from and, bounded, what is needed to reopen documents for redo; `undo_transaction` remaps older records and keeps an `UndoneRecord`; `undone_transactions`, `redo_transaction`; `proposed_text` and `replaced_texts` for the preview diff. The old per-file `save_transaction` is replaced.
- `crates/ide-core/src/refactoring.rs` (new): `Approval`, `RefactoringSummary` (files, edits, new files, operations, symbols, approvals), `merge_proposals` (gathers edits from several providers; mixed kinds refused), context refusal (`refuse_unapplied_context`, `context_conflicts`), `required_approvals` (ignored, excluded or generated targets, resource operations, deletions), `commit_refactoring`, `RefactoringSession` (`open_refactoring`, `set_refactoring_included`, `apply_refactoring`, `close_refactoring`).
- `crates/ide-core/src/transaction_save.rs` (new): journalled save of a transaction on a worker (`Job::SaveSet`): versions checked, both versions copied into the private change journal and flushed before any file is replaced, each file replaced atomically only if still the prepared version, rollback newest first on failure or cancellation; `save_transaction`, `transaction_saving`, `cancel_transaction_save`, `transaction_save_report`, `recovered_saves`; recovery of interrupted save entries (roll back, complete, keep).
- `crates/ide-core/src/proposals.rs` (`commit_proposal_approved`, `InterruptedKind`, `InterruptedChoice::Complete`, save entries in the interrupted scan, orphan copy folders of dead sessions removed), `background.rs`, `session.rs` (`PendingJob::SaveSet`; saving documents count as saving), `semantics.rs` (Rename and code actions refuse an unapplied selection; proposals marked semantic), `search.rs` (replace in files marked textual), `vcs_diff.rs` (`DiffSide::Proposed`), `fsio.rs`, `commands.rs` (Redo Last Change Set, Save Last Change Set, Cancel Change Set Save, Review Interrupted Changes), `lib.rs`, other `EditProposal` literals.
- `crates/ide-workbench/src/model/views.rs` (the `refactoring` view, bottom dock), `shell.rs` (offered only while a refactoring is previewed), `events.rs`, `app_menu.rs` (Edit menu).
- `apps/desktop/src/refactoring_ui.rs` (new: the preview tab, diff in the editor workspace, confirmation and interrupted-changes modals), `app.rs` (proposals that are refactorings open the preview; commands), `shell_ui.rs`, `icons.rs`, `ui_tests.rs`.
- `apps/desktop-web/session-host/src/vcs_diff.rs`: the proposed side has no WebView equivalent (native only).
- Tests: `crates/ide-core/tests/refactoring.rs` (new, 12 tests), `semantics.rs`, `transactions.rs`, `history.rs`, `proposals.rs`; fixtures `commands.txt`, `access-classes.txt`, `writers.txt`; `tools/ci/test-tiers.toml`.
- Docs: ADR 0105, [history and file operations](../architecture/history-and-file-operations.md#refactoring-transactions), [editor guide](../guides/editor.md#refactoring-preview), command reference, unified UI inventory, language matrices (refactoring row).

**Decisions:**
- **No parallel mechanism.** A refactoring session is a held `EditProposal` plus inclusion choices, in the existing transaction journal (no new `Ide` field). Preview, preflight, commit and undo are the engine's; the save worker is a background job like every other save.
- **Textual is a separate, labelled kind.** Replace in Files and other text-matched changes carry `Textual`, are labelled "Textual change (matched by text, not by meaning)" in the preview, never merge with semantic edits, and need confirmation in the modal when they touch more than one file.
- **Selected context (owner condition).** Rename, Prepare Rename and code actions are refused with the reason when the document's project has an explicit configuration, target or interpreter selection the server does not apply; the preflight checks again, so a proposal computed earlier cannot be committed after a selection is made. Formatting and navigation are not refused; navigation keeps the P4-011 label.
- **Approval is enforced in the host.** Ignored, excluded and generated targets, resource operations and deletions are listed in the summary; the commit must carry the matching approvals or it is refused (`Conflict::NeedsApproval`). Paths outside the roots and read-only dependency sources stay refused outright (workspace path checks reused).
- **Redo is conservative.** Redo applies only if no touched document changed since the undo; documents the undo closed are reopened from disk and must still match the version read. Undo no longer closes a document a later redo would need.
- **Disk: journal, then atomic replace per file.** True cross-file atomicity is impossible; the guarantee is "fully changed, or brought back by one action", and a file changed by someone else is reported, never overwritten. Nothing is replayed automatically at start; the person chooses.
- **Buffers are never touched by disk recovery.** Unsaved changes stay in their documents whatever the save or recovery outcome.

### Measurements {#p4-013-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU, Rust 1.97.0, debug profile). No latency figure is claimed. On the owner thread a refactoring costs the existing in-memory apply plus bookkeeping (summary, inclusion, revision remapping); every disk step (version checks, copies, replaces, rollback, recovery) runs on the save worker. Bounds: 4 journalled saves at once (more refused with a message), 256 MiB copied per save (larger refused: save file by file), 32 transactions for undo and 32 for redo, 4 MiB of reopen text per transaction, 16 save reports kept, 20 symbol lines in a summary, and the existing proposal limits (1,000 files, 50,000 edits, 16 MiB text).

### Requirement trace {#p4-013-trace}

| Requirement | Evidence |
|---|---|
| Gather edits from several providers; overlaps and conflicts detected | `gathered_edits_merge_and_overlaps_are_refused`; `conflict_detection_matches_a_reference_model` (property test against a reference model of overlaps) |
| Every base revision and disk stamp validated | Existing preflight plus `concurrent_external_changes_are_never_overwritten`, `a_proposed_text_is_compared_before_it_is_applied` |
| Summary of affected files and symbols | `RefactoringSummary`; desktop `refactorings_are_previewed_confirmed_saved_and_redone` (counts and names in the tab) |
| Per-file and per-change inclusion | Desktop test (unticking a change leaves it out); `set_refactoring_included` in the core tests |
| Ambiguous or destructive changes need explicit approval, enforced in the host | `protected_files_and_deletions_need_explicit_approval`; desktop test (multi-file textual change confirmed in the modal) |
| One undoable workspace transaction; redo | `undo_and_redo_round_trip_across_documents` (property test: random sequences of apply, undo and redo across documents); `transactions.rs` |
| Atomic in memory; atomic replace per file, journal, recovery after a crash | `a_journalled_save_writes_every_file_and_removes_its_journal`, `a_failure_at_any_file_rolls_back_and_keeps_the_buffers` (failure injected at each file), `a_crash_between_file_writes_is_recovered_by_one_action` (crash injected at each file; one action restores or completes), `recovery_leaves_files_changed_after_the_crash` |
| Unsaved changes preserved | `unsaved_buffers_are_preserved`; buffers checked in the failure and crash tests |
| Concurrent external modification during apply | `concurrent_external_changes_are_never_overwritten` |
| Cancellation at every phase | Preview: Cancel closes the session; commit: refused proposals change nothing; save: `cancelling_a_save_puts_back_what_it_wrote`; recovery: Later leaves the entry |
| Textual fallbacks separate and labelled | `ChangeKind::Textual` on replace in files; label in the preview; merge refuses mixed kinds |
| Selected project, target, configuration and interpreter honoured (owner condition) | `semantic_refactorings_refuse_an_unapplied_selection` (Rename and code actions refused while the selection is not applied; a proposal made before the selection refused at preflight; formatting still allowed) |
| Acceptance: after any injected failure, fully changed or recoverable by one action, no unsaved change lost | The failure and crash tests above assert both states for every injection point |
| Preview tab in the bottom dock, diffs in the editor workspace, confirmation through the shared modal (U14, U8) | Desktop test; `ui_inventory` |

### Unified UI {#p4-013-unified-ui}

Place: the Refactoring Preview tab on the bottom dock, offered only while a refactoring is previewed (U11), built on the shared row, checkbox, banner and label components; Open Diff shows the editor or disk version against the proposed text in the editor workspace; confirmations and interrupted changes use the shared modal (U14, U8). Save, rollback and recovery outcomes go through the notification service. Redo Last Change Set, Save Last Change Set, Cancel Change Set Save and Review Interrupted Changes are registered commands (Edit menu and palette). The inventory lists the view and commands; the preview is native only.

### Validation {#p4-013-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1022 passed, 0 failed, 123 ignored |
| Refactoring properties | `cargo test -p ide-core --features testing --test refactoring` (400 conflict seeds, 8 undo and redo seeds; also run once locally with 20,000 and 300) | 12 passed |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 261 passed, 0 failed, 8 ignored |
| Workbench | `cargo test -p ide-workbench` | Pass |
| Fixtures | `UPDATE_COMMANDS=1`, `UPDATE_UI_INVENTORY=1`; `access-classes.txt`, `writers.txt` and the command reference data edited by hand; `python3 tools/docs/language_matrix.py --check` | Pass |
| Workspace build | `cargo check --workspace --all-targets --locked`; `cargo check --locked` in `apps/desktop-web/session-host` | Pass |
| Lints | `cargo fmt --all -- --check` (and in the session host); `cargo clippy -p ide-core --features testing --all-targets -- -D warnings`; `cargo clippy -p ide-languages -p ide-workbench -p sorite-desktop --all-targets -- -D warnings` | Pass |
| Docs | `npm run build` in `docs/` | Pass |

All on the development VM, 2026-12-21. The Tauri shell (`src-tauri`) was not built here; it does not use the changed types. Windows and macOS: CI runners at the checkpoint.

### Limits {#p4-013-limits}

- True cross-file atomicity is not provided; a crash leaves a journal entry that the person resolves with one action at the next start.
- Selections are not yet passed to language servers, so in a project with an explicit selection semantic refactorings are unavailable until the selection is cleared (refused with the reason, not run under the server's default).
- The WebView workbench (frozen) has no preview and cannot give approvals: refactorings that need one are refused there with the reason. The confirmation for multi-file textual changes is a native modal.
- Redo of a transaction whose closed documents carried more than 4 MiB of inserted text is not offered for those documents (they stay open after undo instead).
- Saves larger than 256 MiB of copies are refused; save file by file.
- No individual refactorings are added here (P4-014). Windows and macOS: CI runners at the checkpoint only.

## P4-014: Refactoring operations by provider capability {#p4-014}

**Result:** done, with the gaps listed under limits. The refactoring catalogue is one list of thirteen operations; each language provider declares per operation how its server performs it (rename, `willRenameFiles`, code actions matched by kind and title, or not at all) and how well it is verified. Availability combines that table with the running server's capabilities and the selected-context rule of P4-013, and every disabled state says why. Allowlisted server commands (typescript-language-server, clangd) send their edits back through `workspace/applyEdit`, which Sorite never applies directly: the edit becomes a semantic proposal in the Refactoring Preview. Moving a file or folder updates references through `willRenameFiles`. Rename of a public symbol across three projects passes against real rust-analyzer, csharp-ls, Pyright and typescript-language-server. Analysis hosts are evaluated and deferred to an owner decision. Proposed [ADR 0106](../adr/0106-refactoring-operations-by-provider-capability.md); architecture: [refactoring operations](../architecture/languages.md#refactoring-operations); guide: [refactoring operations](../guides/editor.md#refactoring-operations).

**Changed files:**
- `crates/ide-language-api/src/refactoring.rs` (new): `RefactorOp` (13 operations, labels, keys, whole-document flag), `Mechanism`, `Support`, `RefactorEntry` (title and kind matching), `RefactorCommand` (server name and minimum version, version comparison). `provider.rs`: `LanguageProvider::refactorings`, `refactor_commands`, `server_version` (defaults: none). `support.rs`: `ServerProvider::with_refactorings`.
- `extensions/languages/{rust,dotnet,python,javascript,java,cpp}/src/refactorings.rs` (new): one table per provider; TypeScript and clangd command allowlists; the TypeScript provider reads the installed server's version from its `package.json` (the server reports no `serverInfo`).
- `crates/ide-languages/src/lsp/`: `client.rs` (`workspace/applyEdit` published as `TransportEvent::ApplyEdit` and answered `applied: false` with a reason), `manager.rs` (`ManagerEvent::ApplyEdit`, `serverInfo` kept, `server_info`, `code_action_kinds`, `will_rename_filters`, `did_rename_files`; client capabilities `applyEdit` and file-operation rename), `semantic.rs` (`SemanticOp::WillRenameFiles`, request and decoder). `bin/fake_lsp*`: `serverInfo`, file-operation filters, `willRenameFiles`, a `fake.refactor` command that sends `applyEdit`, scoped refactor kinds.
- `crates/ide-core/src/refactor_ops.rs` (new, under `semantics`): `RefactorAvailability`, `refactor_availability`, `refactor`, the command run window and `applyEdit` routing (`refactor_edit_arrived`, `refactor_tick`, `refactor_unrequested_edits`), `file_move_availability`, `move_with_references`, `cancel_file_move`. `semantics.rs`: `ActionScope::Operation`, operation-scoped code action requests and filtering, allowlisted commands in `choose_code_action` and `propose_code_action`, non-allowlisted commands refused, Prepare Rename at the selection start. `session.rs`: command answers and `ApplyEdit` routed. `commands.rs`, `command_handlers.rs`: ten commands (`language.extractVariable`, `extractConstant`, `extractFunction`, `extractType`, `introduceParameter`, `inline`, `changeSignature`, `safeDelete`, `convert`, `moveWithReferences`), `refactor_op_of`.
- `crates/ide-workbench/src/model/app_menu.rs`: `editor_context_for` adds a Refactor group with only the available operations.
- `apps/desktop/src/app.rs`, `explorer.rs`, `menus_ui.rs`: Move With References dialog (root-relative path), explorer entry shown only where available, editor context menu from the core availability.
- Tests: `crates/ide-core/tests/refactoring_ops.rs` (new, 7 tests), `refactoring_real.rs` (new, 4 ignored real-server tests), `semantics.rs`; `crates/ide-languages/tests/lsp_lifecycle.rs`; `ide-language-api` unit tests; fixtures `commands.txt`, `access-classes.txt`; `tools/ci/test-tiers.toml`.
- Docs: ADR 0106, [languages architecture](../architecture/languages.md#refactoring-operations), [editor guide](../guides/editor.md#refactoring-operations), command reference, unified UI inventory, language matrix dimension `refactoring-operations` (per operation and language, with evidence; `tools/docs/language_matrix.py`, `schema.json`).

**Decisions:**
- **Tables, not guesses.** Operations are offered only where a provider table names a mechanism and the live server advertises it. Unsupported operations are never sent (asserted by counting requests at the fake server). csharp-ls code actions carry no kind, so its table matches title prefixes; rust-analyzer and JDT LS match kinds.
- **Server commands are allowlisted per server name and version** and run only from a person's request; their `applyEdit` results are proposals (ADR 0058, 0105). Any other `applyEdit` is answered not applied, dropped and counted. A code action whose only effect is a non-allowlisted command is refused with the reason.
- **Moves** merge every participating server's `willRenameFiles` edits with the move into one semantic proposal; reviewed and committed through P4-013, including approvals and the journalled save.
- **Analysis hosts deferred.** csharp-ls and JDT LS already expose Roslyn and JDT refactorings as code actions; a separate host (a Roslyn workspace process for change signature and safe delete would be the first slice) is evaluated in ADR 0106 and left to the owner with its runtime, process and licence costs.
- **Selected context (owner condition)** is the P4-013 rule applied to every operation: unavailable, with the reason, while a project's explicit selection is not applied by its server.

### Measurements {#p4-014-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU, debug profile). No latency figure is claimed. Availability is computed from tables and cached server capabilities on the owner thread (no requests); every server request is asynchronous through the existing semantic request path. Bounds: one allowlisted command window at a time (60 s, 2 s grace after the answer; a newer command replaces the window, so a late edit from the older one is dropped), one file move in flight, the existing code action, rename and proposal limits (1,000 files, 50,000 edits), `willRenameFiles` sent only to running servers whose filters match.

### Requirement trace {#p4-014-trace}

| Requirement | Evidence |
|---|---|
| Rename symbols, types, namespaces with reference updates | Real tests: Unicode public function renamed across three crates (rust-analyzer), a public method across three projects (csharp-ls), across three packages (Pyright, typescript-language-server) |
| Rename and move files and folders with reference updates | `moving_a_file_updates_its_references_in_one_reviewed_change`; real: rust-analyzer module file move updates `mod`, typescript-language-server updates imports |
| Extract variable, constant, function, type; introduce parameter; inline; change signature; safe delete; organise imports; conversions | Tables per provider; real: extract variable, function (Rust, C#, TypeScript), constant (Rust), inline (Rust, C#); change signature and safe delete unavailable with reasons (asserted) |
| Capability table drives availability and disabled-state explanations | `availability_follows_the_table_and_the_running_server`; real tests assert reasons |
| Server commands allowlisted per provider and version | `commands_are_allowlisted_per_server_version`, `allowlisted_commands_send_their_edit_back_for_review`; TypeScript extract through `_typescript.applyRefactoring` in the real test |
| All results through P4-013 | Every operation ends in a semantic `EditProposal` reviewed in the preview; `edits_no_refactoring_asked_for_are_dropped` |
| Unicode identifiers, conflicts, stale revisions | `unicode_identifiers_and_stale_answers` (a stale answer after an edit is not proposed); P4-013 preflight for conflicts |
| Unsupported operations are not requested | Request counts at the fake server in `availability_follows_the_table_and_the_running_server` |
| Analysis host, one ecosystem slice | Evaluated in ADR 0106; deferred to an owner decision (see limits) |
| Matrices list every operation per language with evidence | Dimension `refactoring-operations`; `language_matrix.py --check` |
| Selected project context honoured (owner condition) | P4-013 refusal applies through `refactor_availability` and `refactor` |

### Unified UI {#p4-014-unified-ui}

Place: the editor context menu's Refactor group lists only the operations available at the caret (from the core), the explorer context menu has Move With References… where a server takes part, the name dialog takes a root-relative path, and every result opens in the Refactoring Preview (U11, U14). Commands are registered in the palette with the refactor group; the inventory lists them. Native only.

### Validation {#p4-014-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1029 passed, 0 failed, 127 ignored |
| Real servers | `cargo test -p ide-core --features testing --test refactoring_real -- --ignored` (rust-analyzer from rustup, csharp-ls 0.28.0, Pyright, typescript-language-server 6.1.0 with TypeScript 5 via `SORITE_TS5`) | 4 passed |
| Languages | `cargo test -p ide-languages`; `cargo test -p ide-language-api`; extension crates | Pass (with workbench: 930 passed, 0 failed) |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 261 passed, 0 failed, 8 ignored (the editor context menu keeps Rename Symbol and Organize Imports in place; only the new operations are filtered by availability) |
| Workbench | `cargo test -p ide-workbench` | 393 passed |
| Fixtures | `UPDATE_COMMANDS=1`, `UPDATE_UI_INVENTORY=1`; `access-classes.txt` and the command reference data edited by hand; `python3 tools/docs/language_matrix.py --check`; `pytest tools/docs/test_language_matrix.py` | Pass |
| Workspace build | `cargo check --workspace --all-targets --locked`; `cargo check --locked` in `apps/desktop-web/session-host` | Pass |
| Lints | `cargo fmt --all -- --check` (and in the session host); clippy with `-D warnings` on ide-core (testing), ide-languages, ide-language-api, ide-workbench, sorite-desktop and the language extension crates | Pass |
| Docs | `npm run build` in `docs/` | Pass |

All on the development VM, 2026-12-21. Windows and macOS: CI runners at the checkpoint.

### Limits {#p4-014-limits}

- Java (JDT LS) and C++ (clangd) tables are declared from their documented kinds and commands but not run against real servers here (not installed on the VM); they are marked partial.
- Change signature and safe delete are unsupported in every language: no tested server offers them through LSP, and the analysis host that could is deferred (ADR 0106). Python has rename only (Pyright offers no refactoring code actions).
- Dialog-driven server refactorings (csharp-ls extract interface or base class) run with the server's defaults.
- `didRenameFiles` is not sent after a move is committed; servers see the move through file watching.
- A server that changes files itself rather than through `applyEdit` is not supported, and no such command is allowlisted.
- Folder, namespace or package moves depend on each server's file-operation filters; csharp-ls and Pyright take no part, so Move With References is not offered there (plain rename and move stay available).
- No cross-language automation (P4-015). The WebView workbench (frozen) gets the commands through the core but no preview. Windows and macOS: CI runners at the checkpoint only.

## P4-015: Cross-language relationships {#p4-015}

**Result:** done, with the gaps listed under limits. Language providers report the ends of relations (anchors) per file, and the host joins them in the index: build references between projects (Cargo, MSBuild, Maven, CMake, npm), generated files and the contract they come from (protoc, flatc, Thrift), and generated declarations and the contract declarations they derive from. **Show Cross-Language Relations** lists them both ways, and Find References adds them as a separate cross-language group. Each result carries its evidence and class: build references and generator inputs are exact, name-derived contract bindings and anything ambiguous are approximate. Precision was measured on the dogfooding corpus per kind and per provider; only build references from the measured providers (Cargo, CMake, Maven, MSBuild) are automated, and only inside Move With References, as part of the one reviewed change. Rename across a boundary is investigated and not automated. Proposed [ADR 0107](../adr/0107-cross-language-relations-from-provider-anchors.md); architecture: [cross-language relations](../architecture/languages.md#cross-language-relations); guide: [cross-language relations](../guides/editor.md#cross-language-relations); outcome in [differentiation](./differentiation.md#outcome-p4-015).

**Changed files:**
- `crates/ide-language-api/src/relations.rs` (new): `RelationKind` (build reference, generator input, contract binding, configuration binding), `End`, `Anchor`, `DeclaredName`, `FileInput` (declarations computed on demand), `RelationSpec` (with `heuristic`), `RelationProvider`, `resolve` (refuses variables, globs, absolute paths, paths leaving the folder), bounds (4,096 anchors per file, 512 bytes of text). `provider.rs`: `LanguageProvider::relations` (default none); `support.rs`: `ServerProvider::with_relations`.
- `extensions/languages/{rust,dotnet,java,cpp,javascript}/src/relations.rs` (new): Cargo path dependencies and workspace members, MSBuild `ProjectReference` (XML comments blanked), Maven `<module>`, CMake `add_subdirectory` (line and bracket comments, quoted arguments, `${}` skipped), npm `file:`, `link:` and `workspace:` dependencies (a bounded JSON walker); wired on each Projects provider.
- `crates/ide-languages/src/contracts.rs` (new): protobuf, FlatBuffers and Thrift contract declarations; generated files recognised by the generator's own marker plus a nameable input; derived names (exact, protobuf `Outer_Inner`, generator suffixes).
- `crates/ide-core/src/indexing/relations.rs` (new): `RelationIndexer` (family `sorite.index.relations`, schema 1; 2 MiB per file; heuristic providers excluded), `RelationLookup` (worker; at most 500,000 anchors and 2,000 edges; unsaved buffer of the asked file; build references join within one folder; ambiguous targets nearest folder first), `references_into`, `rewrite_reference`, `AUTOMATED_PROVIDERS`, `scan_edges` (corpus measurement). `indexing/mod.rs`: `relation_index_sync` (follows `search.symbol_index` and the language set), `relation_lookup`, `relation_index_enabled`, `relation_build_file`.
- `crates/ide-core/src/cross_language.rs` (new, under `semantics`): `cross_language_relations`, the usages group for Find References (waits up to 60 s for its list), `relation_class`, `relation_note`. `semantics.rs`: `LocationItem.relation`, the plain References list carries its query, ticks. `navigation.rs`: `fanout_add`, cross-language items sorted last. `refactor_ops.rs`: build-reference rewrites in Move With References (worker lookup, per-provider gate, ambiguity, unsaved files, escapes and moves out of the folder listed with reasons; expected text on every edit); a folder or build-file move is offered without a language server when the relation index is on.
- `commands.rs`, `command_handlers.rs`, `app_menu.rs`: `language.showCrossLanguageRelations` in the Go menu. `ide-workbench` `references.rs` and `apps/desktop/src/references_ui.rs`: cross-language results are their own group, labelled with the relation.
- Tests: `crates/ide-core/tests/cross_language.rs` (new, 5 tests), `relations_corpus.rs` (new, ignored, corpus measurement with a `cargo metadata` oracle), unit tests in the new modules and in `references.rs`; fixtures `commands.txt`, `access-classes.txt`; `tools/ci/test-tiers.toml`. `refactoring_real.rs`: the TypeScript fixture's symlink is Unix-only (Windows clippy failed on the unused path in run 50890442066).
- Docs: ADR 0107, [languages architecture](../architecture/languages.md#cross-language-relations), [editor guide](../guides/editor.md#cross-language-relations), [differentiation outcome](./differentiation.md#outcome-p4-015), command reference, unified UI inventory, language matrix dimension `cross-language` (data, schema, `language_matrix.py`, generated page).

**Decisions:**
- **Anchors, not matching.** Providers read one file, run nothing and resolve nothing dynamic; the host joins by key. No heuristic matcher ships, and the index refuses heuristic providers (the package's opt-in rule holds trivially until one exists).
- **Classes:** build references and generator inputs exact; contract bindings approximate (a name derived from a contract declaration, in a file whose generator names the contract); any key with several targets ambiguous and approximate.
- **Threshold for automation:** no wrong edge among the edges reviewed for a provider, and a provider with corpus samples. Cargo, CMake, Maven and MSBuild meet it; npm (no `file:` or `link:` sample, 4 ambiguous `workspace:` edges) and contract bindings do not, and are review-only. Automation is a rewrite of the written path inside Move With References, never a separate action.
- **Rename propagation (investigation):** not automated. Generated code is regenerated, not edited, and running a generator executes workspace tooling (execution permission, out of scope). Contract bindings are approximate by construction; build references carry no symbol names. Find References shows the cross-language group so the person reviews those places.
- **Configuration bindings:** the kind exists in the contract; no framework provider reports typed binding sites yet, so none are shown.

### Precision on the corpus {#p4-015-precision}

Dogfooding corpus tier `ci` (14 repositories, fetched by `tools/perf/corpus.py fetch --allow-network --tier ci`), `SORITE_CORPUS=~/.cache/sorite-corpus cargo test -p ide-core --features testing --test relations_corpus -- --ignored`, development VM (Linux x86_64, 4 vCPU, debug build), 2026-12-21. Edges reviewed by hand unless stated.

| Kind (provider) | Edges | Correct | Notes |
|---|---|---|---|
| Build reference (Cargo) | 124 | 124 | 122 confirmed by `cargo metadata --no-deps --offline` (rust-medium 28/28, rust-small 1/1, Sorite 122/124); the other 2 are Sorite test fixtures without targets that Cargo refuses to parse, reviewed correct |
| Build reference (CMake) | 69 | 69 | |
| Build reference (MSBuild) | 21 | 21 | Small sample |
| Build reference (Maven) | 9 | 9 | Small sample |
| Build reference (npm) | 4 | 1 of 4 targets | All 4 ambiguous (one `workspace:*` in a Sorite fixture, four fixture packages named `util`); shown approximate, the right one listed first |
| Generator input | 9 | 9 | 6 flatc, 3 Thrift (Apache Arrow) |
| Contract binding | 139 | 139 | flatc Builders, enums and Traits; Thrift classes and enums (Apache Arrow) |

Recall gaps seen: forward declarations are not indexed; flatc table structs declared `struct X FLATBUFFERS_FINAL_CLASS : …` are not found by the C++ declaration query (their Builders are); the corpus has no generated protobuf output (fixtures only). Scan time per repository 0.00 to 0.26 s (Apache Arrow, 5,389 files: 0.25 s), advisory.

### Measurements {#p4-015-measurements}

Advisory, development VM (as above). The owner thread only hands a lookup to a worker and turns the answer into a list; the move adds one worker lookup. Anchors are produced only for files a provider reads (build files, contracts, recognised generated files); other files cost an extension check. Bounds: 4,096 anchors per file, 512 bytes per text, 2 MiB per file read, 500,000 anchors read per lookup and 2,000 edges (beyond that the list says it is incomplete), one own lookup and one usages lookup at a time (a newer one cancels the older), a parked usages group for at most 60 s. Nothing runs while no lookup or move is asked for; the index work runs in the existing coordinator under its budget (ADR 0101).

### Requirement trace {#p4-015-trace}

| Requirement | Evidence |
|---|---|
| Relation provider contract with confidence class and evidence | `ide_language_api::relations`; every `RelationEdge` carries kind, provider, evidence, ambiguity; `relation_class`, `relation_note` |
| Generated-binding links from generator metadata; contract files to generated code | `contracts_link_to_generated_code_and_ambiguity_is_said`; contracts unit tests; corpus: 9 generator inputs, 139 contract bindings |
| Build-system references to targets | `build_references_link_projects_both_ways`; provider unit tests in five extensions; corpus table |
| Configuration keys to binding sites where the framework provider reports them | Kind in the contract; no provider reports them (limit) |
| Navigation both ways and a separate cross-language group in usages | `build_references_link_projects_both_ways` (both directions), `find_references_adds_a_separate_cross_language_group`; `cross_language_results_are_their_own_group_after_the_rest` |
| Rename propagation investigation; automation only where precision is measured and sufficient | Decisions above, ADR 0107; `moving_a_project_folder_rewrites_the_build_references_to_it`, `a_reference_from_an_unmeasured_provider_is_listed_not_rewritten`; `a_moved_project_gets_its_references_rewritten_in_their_style` |
| Edges stored in the index with provenance | `StoredAnchor` keeps provider and evidence per anchor (family `sorite.index.relations`) |
| Heuristic matchers opt-in and labelled | None ship; `RelationIndexer::new(…, heuristics: false)` excludes them |
| No work on the owner thread beyond bookkeeping; bounds stated | Worker lookups; bounds under measurements |
| No workspace code executed; untrusted input bounded | Providers are pure text readers with per-file and per-text bounds; nothing runs |
| No automated edit crosses a boundary without evidence | Rewrites only for measured providers, unambiguous, with expected text, reviewed in one proposal; contract bindings never edited |
| Selected project context (owner condition) | Move With References keeps the P4-013 refusal while a selection is not applied (`file_move_availability`) |
| Precision per kind with a threshold decision | Precision table and decisions above |

### Unified UI {#p4-015-unified-ui}

Place U8 asks for gutter and inline navigation affordances in the editor. Delivered: the command in the Go menu and palette, the cross-language group in the References window (labelled with the relation and its evidence), and the build-reference notes in the Refactoring Preview's evidence. **Not delivered:** a gutter or inline marker on anchored lines; carried as a limit. Native only; the frozen WebView workbench gets the command through the core and shows the list as a plain location list.

### Validation {#p4-015-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1038 passed, 0 failed, 128 ignored |
| Cross-language | `cargo test -p ide-core --features testing --test cross_language` | 5 passed |
| Corpus | `relations_corpus -- --ignored` with `SORITE_CORPUS` | Precision table above |
| Languages and workbench | `cargo test -p ide-workbench -p ide-languages -p ide-language-api` and the six language extension crates | 941 passed, 0 failed, 8 ignored |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 261 passed, 0 failed, 8 ignored |
| Fixtures | `UPDATE_COMMANDS=1`, `UPDATE_UI_INVENTORY=1`; `access-classes.txt` and command reference data by hand; `language_matrix.py --check`; `pytest tools/docs/test_language_matrix.py` | Pass |
| Workspace build | `cargo check --workspace --all-targets --locked`; `cargo check --locked` in the session host | Pass |
| Lints | `cargo fmt --all -- --check`; clippy `-D warnings` on ide-core (testing), ide-languages, ide-language-api, ide-workbench, sorite-desktop and the language extensions | Pass |
| Docs | `npm run build` in `docs/` | Pass |

All on the development VM, 2026-12-21. Windows and macOS: CI runners at the checkpoint.

### Limits {#p4-015-limits}

- No configuration-key, FFI, P/Invoke or OpenAPI relations: no provider reports them reliably yet.
- Gradle (scripts are code), `Directory.Build.props` imports, pyproject path dependencies and paths built from variables are not read.
- npm references are review-only (no corpus sample for `file:` and `link:`); MSBuild and Maven automation rests on small samples (21 and 9 edges) and every rewrite is still reviewed.
- Contract bindings miss forward declarations and flatc table structs marked `FLATBUFFERS_FINAL_CLASS`; generated protobuf output has fixture coverage only.
- A reference into a moved folder is found from the index as last updated; a build file changed on disk since then fails the preflight (expected text) rather than being overwritten.
- No gutter or inline affordance (U8). The WebView workbench (frozen) shows the list without groups.

## P4-015 checkpoint: navigation and refactoring {#p4-015-checkpoint}

Owner review of P4-011 to P4-015 ([queue](./phase-4.md)). Decisions asked: accept [ADR 0105](../adr/0105-workspace-refactoring-transactions.md) (refactoring transactions), [ADR 0106](../adr/0106-refactoring-operations-by-provider-capability.md) (refactoring operations, with the analysis-host decision) and [ADR 0107](../adr/0107-cross-language-relations-from-provider-anchors.md) (cross-language relations), and approve P4-016 onwards.

| Question | Answer and evidence |
|---|---|
| Data safety of workspace transactions | Every refactoring is one reviewed proposal ([P4-013](#p4-013)): preflight (stale revisions, overlaps, expected text), approvals for risky targets, journalled multi-file save with rollback and interrupted-save recovery, undo and redo across files. Server edits from allowlisted commands come back for review only ([P4-014](#p4-014)); build-reference rewrites carry expected text ([P4-015](#p4-015)). |
| Provider coverage | Real-server tests: rename across three projects with rust-analyzer, csharp-ls, Pyright and typescript-language-server; extract and inline with rust-analyzer, csharp-ls and TypeScript; hierarchies with csharp-ls, rust-analyzer and Pyright. Java and C++ tables declared, not run against real servers here. Per language in the [compatibility matrix](./language-compatibility.md) (dimensions navigation, hierarchies, refactoring operations, cross-language). |
| Honest capability reporting | Operations offered only where table and live server allow, each disabled state with a reason; selected-context refusal (owner condition); results classed exact, approximate or textual; cross-language links say their evidence and ambiguity; automation only where measured. |
| Extended CI | Extended run [50928137333](https://github.com/rowan-smith/sorite/actions/runs/50928137333) on ed6d0aa (P4-011 to P4-015 and the fixes below, shared with the AG-012 E-07 confirming run): **46 jobs passed** after one re-run of failed jobs, including real tools on Windows and macOS (java, cpp, langs, javascript, tests-debug) and the native workflows on macOS. Attempt 1 failures, each passing on the re-run: Windows `cpp_real` `meson_and_make_projects_build_test_and_run` timed out at project discovery (passed in the two earlier runs on the same P4-015 code); tests-coverage failed on Maven Central HTTP 429 fetching JaCoCo (infrastructure). Earlier runs on this package set, each root-caused: [50890442066](https://github.com/rowan-smith/sorite/actions/runs/50890442066) found Windows navigation-history test paths (1c51412), an unused variable in an ignored TypeScript test on Windows (7bc1f8d), and macOS refactoring tests naming a non-canonical folder (8440a0c); the Windows csharp-ls start timeout there now quotes the server's last output (MSBuild SDK discovery, e244076), and passed in every later run. [50898607636](https://github.com/rowan-smith/sorite/actions/runs/50898607636) (8440a0c): on Windows, JDT LS once answered a method rename with file operations, and the direct apply was refused as designed (file operations always need a review); it passed on Windows at 7bc1f8d and locally (jdtls 1.64, JDK 25) with none, and the test now names the operations if it happens again (ed6d0aa). Root cause of the server's behaviour not established. No timeout was raised. |
| Dev builds | Native dev builds for Linux, Windows and macOS (x86_64, aarch64) and WebView dev builds for Linux and Windows built in 50928137333. The two macOS WebView dev builds were cancelled before any step ran, in both attempts (no macOS runner assigned within the job's wait); the WebView frontend is frozen and untouched by P4-011 to P4-015. |
| Owner acceptance | **Accepted 2026-12-22 06:42 UTC.** The checkpoint is accepted; ADRs 0105, 0106 and 0107 formally accepted. Option chosen: plan a .NET analysis host, consolidated with the P4-020 investigation (D-5) into one .NET intelligence architecture proposal for review ([ADR 0108](../adr/0108-dotnet-intelligence-architecture.md)); no new executable, process boundary or host without separate approval. P4-016 to P4-022 approved under the existing dependency and checkpoint rules. AG-012 normal-session authorisation and Stage C stay separate decisions. Carried items below. |

### Carried from the P4-015 acceptance {#p4-015-carried}

- **macOS WebView dev builds:** the x86_64 and aarch64 macOS WebView dev builds of run 50928137333 were cancelled before any step ran, in both attempts. They are not passed; they must be built in a later run (at the latest the next checkpoint run).
- **Windows C++ discovery timeout:** `cpp_real` `meson_and_make_projects_build_test_and_run` timed out at project discovery on Windows once (50928137333 attempt 1) and passed on the re-run and in the two runs before. Intermittent verification item: investigate the next occurrence; no timeout raised.
- **JDT LS rename with file operations:** on Windows (50898607636) JDT LS once answered a method rename with file operations; the direct apply was refused as designed. Cause not established. The test names the operations if it recurs (ed6d0aa); investigate then. **Explained and refused since [P4H-008](./phase-4h-validation.md#p4h-008-ci).**
- **.NET intelligence architecture:** proposal ([ADR 0108](../adr/0108-dotnet-intelligence-architecture.md)) for review; until a host is approved, Change Signature and Safe Delete stay unavailable rather than approximated.

## P4-016: Inspection framework, profiles and workspace-wide analysis {#p4-016}

**Result:** done, with the gaps listed under limits. Language modules describe the families of findings their tools report (kind of tool, certainty, category, explanation, documentation address, in-source suppression form); Sorite keeps hosting the tools rather than analysing code itself. Findings carry a stable rule id (`source/code`) and a confirmed or heuristic certainty, shown in Problems. Inspection settings now layer a folder's shared `.sorite/inspections.toml` (rules, profiles of the active name, project-folder rules, suppressions) over the user's, with import and export. Suppressions are written the tool's own way as reviewed edits; the preferred quick fixes of a file apply as one reviewed change; and an explicit, cancellable workspace-wide analysis runs each project's analysis task through the task runner, with paged results and re-runs of changed projects only. Guide: [Inspections](../guides/inspections.md).

**Changed files:**
- `crates/ide-language-api/src/inspections.rs` (new): `SourceKind`, `Certainty`, `InspectionFamily` (sources and code prefixes, both required when both are given; `docs_for` takes plain codes only and the bare name of a qualified `tool::code`), `SuppressForm` (`LineEnd`, `LineBefore`, `Around`, `AttributeBefore`; `render` refuses codes that are not plain identifiers), `family_of`. `provider.rs`: `LanguageProvider::inspections`, `workspace_analysis_action` (default `Check`), `is_analysis_task`; contract 3.18. `task.rs`: `TaskDiagnostic.source` and `.code`. `support.rs`: `ServerProvider::with_inspections`.
- `extensions/languages/{rust,dotnet,python,javascript,java,cpp}/src/inspections.rs` (new): the families of rustc (errors and lints), Clippy, rust-analyzer, Roslyn CS/CA/IDE/VSTHRD, Pyright, Ruff, mypy, TypeScript, ESLint, javac, Error Prone, clang, clang-tidy, clangd. Rust and .NET task parsers fill the tool and rule code; .NET, Java and C++ analyse with their build, Python has no analysis task, JavaScript runs only `lint`, `typecheck`, `check` scripts and `tsc --noEmit`.
- `crates/ide-core/src/inspections.rs`: `WorkspaceInspections` (bounded load: 64 KiB, plain file, unknown fields refused), `Inspections::layered`, `level`, project-folder rules deepest first, `Level::label`.
- `crates/ide-core/src/inspection_registry.rs` (new, under `session`): lazy folder profiles in `SemanticState` (read once per folder, cleared by the watcher), `inspections_for`, `inspection_file_issue`, `inspection_families`, `inspection_info`, `inspection_registry` (at most 2,000 rows), export (never overwrites) and import as a named profile, `inspection_profile_names`, `suppression_edit`, `suppression_edit_at`, `propose_suppression`.
- `crates/ide-core/src/workspace_analysis.rs` (new, under `session`, state in `SemanticState`): `workspace_analysis_tasks`, `start_workspace_analysis` (`All` or `Changed`; 256 projects per run), `cancel_workspace_analysis`, `workspace_analysis_tick` (returns at once without a run), `workspace_analysis_paths_changed` (stale only for changes after the run started), `workspace_analysis_status`, `workspace_analysis_page` (500 per page; settings applied when read), `clear_workspace_analysis`.
- `semantics.rs`: `Problem.certainty` and `rule_id`; `ActionScope::SafeFixes` and `propose_safe_fixes`; `set_inspection_profile` accepts folder profiles. The five places that applied the user's settings now use `inspections_for` (`analysis.rs`, `analysis/embedded.rs`, `supporting.rs`, `session.rs`, `semantics.rs`). `watch.rs`: inspection and analysis hooks; polled `.sorite` folders stamp their files (at most 32), so in-place edits of run, inspection and toolchain files are seen while polling.
- Commands `language.applySafeFixes`, `workspace.analyze`, `workspace.analyzeChanged`, `workspace.cancelAnalysis` (`commands.rs`, `command_handlers.rs`).
- `ide-workbench` `model/problems.rs`: `ProblemsTab`, `InspectionsView`, `finding_text`, `finding_open`, `source_suppression`, `InspectionAction::SuppressInSource`, Heuristic marker in rows, folder profiles in the profile list. `apps/desktop`: Inspections tab (`problems_ui.rs`), source suppression in the problem menu (reviewed through the change review dialog), profile export and import (`app.rs`).
- Fake LSP: `DIAG[source|code]` diagnostics and `SAFE_FIXES` quick fixes.
- Tests: `crates/ide-core/tests/workspace_analysis.rs` (new, 4 tests), `semantics.rs` (folder profiles, suppressions, safe fixes), `rust_real.rs` and `dotnet_real.rs` (real analysers), unit tests in `inspections.rs` (core and contract), JavaScript `only_checking_scripts_are_analysis_tasks`, desktop `the_inspections_tab_lists_rules_and_offers_analysis`; fixtures `commands.txt`, `access-classes.txt`; `tools/ci/test-tiers.toml`.
- Docs: [Inspections guide](../guides/inspections.md) (new), [Search and Problems](../guides/search-and-problems.md#problems), command reference, unified UI inventory, language matrix dimension `inspections`.

**Decisions:**
- **Families, not a rule database.** Tools own their rules; modules describe the families (what kind of tool, how certain, where documented). The registry lists the rules actually seen or configured. Explanations are per family; a rule's own text is the tool's message and its documentation link.
- **Certainty** comes from the family: compiler and analysers working on the compiled program are confirmed; rust-analyzer's and clangd's own diagnostics are heuristic; an undescribed tool is shown unclassified rather than guessed.
- **Precedence** (most specific first): project folder, folder profile of the active name, folder rules, user profile, user rules, tool severity. Suppressions are the union. Settings apply when findings are read, so editor, Problems and workspace results agree.
- **Suppressions** are inserted only where the highlighting of the current revision shows the place is plain code; anything uncertain is refused, never approximated. They are ordinary reviewed changes (one undo step), not refactorings.
- **Batch fixes** are the LSP's preferred quick fixes with an edit and no command; overlapping fixes and fixes with file operations are left out and listed, so the review never holds conflicting edits.
- **Workspace analysis** reuses the task runner (execution permission, supervision, cancellation, output bounds) and each ecosystem's own analysis command. Never automatic; stale projects are only marked.

### Measurements {#p4-016-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU, debug build), 2026-12-22. Reading a page of 6 findings, the registry, and an inspection family lookup are bookkeeping on the owner thread (no I/O except one lazy read of a folder file per folder, at most 64 KiB). The analysis itself is the tools' own run: `cargo check` on the two-crate fixture and an MSBuild build of a one-project library (3.4 s including discovery). Bounds: 2,000 findings per project, 500 per page, 256 projects per run, 2,000 registry rows, 64 KiB folder file, 32 stamped `.sorite` files per polled folder.

### Requirement trace {#p4-016-trace}

| Requirement | Evidence |
|---|---|
| Registry with stable ids, categories, default severity, explanation, source kind | `inspection_registry`, `inspection_info`; `folder_inspection_profiles_layer_over_the_user_settings` |
| Profiles at user, workspace and project level with inheritance, import and export | `the_most_specific_layer_wins`, `folder_files_are_bounded_and_checked`, `folder_inspection_profiles_layer_over_the_user_settings` |
| Suppression by the language's mechanism as a reviewed edit | `suppressions_are_written_the_tools_way_as_reviewed_edits` (Ruff, ESLint, C# pragma, Clippy attribute; refusals in strings, mid-expression, unsafe codes, tools without a form) |
| Explicit, cancellable workspace-wide analysis; incremental re-analysis | `workspace_analysis.rs` (4 tests); `workspace_analysis_runs_cargo_check_with_rule_codes`, `workspace_analysis_builds_with_the_roslyn_rule_codes` |
| Fix preview, single and batch application through the refactoring engine; batch limited to safe fixes | `safe_fixes_are_batched_without_conflicts` (conflicting fix left out); single fixes unchanged (`choose_code_action`) |
| Findings carry a certainty | `Problem.certainty`, `AnalysisFinding.certainty`; real Rust and .NET tests assert Confirmed; `inspection_info` for rust-analyzer is Heuristic |
| Host existing analysers, no Sorite analyser | Families only; analysis runs each ecosystem's task |
| Results bounded per project and paged | `MAX_FINDINGS_PER_PROJECT`, `MAX_PAGE`; paging asserted |
| One profile change alters editor, Problems and workspace run consistently | `folder_inspection_profiles_layer_over_the_user_settings`, `projects_are_analysed_with_the_current_settings_and_paged` |
| Heuristic findings visibly distinct | "Heuristic ·" in Problems rows and findings (`row_text`, `finding_text`) |
| No workspace code without execution permission | `an_untrusted_folder_runs_nothing`; task runner checks; commands in the trusted list |
| Nothing runs or polls while unused | `workspace_analysis_tick` returns without a run; folder files read lazily; `the_inspections_tab_lists_rules_and_offers_analysis` asserts nothing runs |
| Real analysers per ecosystem | Rust (cargo check) and .NET (MSBuild, Roslyn) real; others listed under limits |

### Unified UI {#p4-016-unified-ui}

Place U14 asks for an Inspections tab in the Problems dock and U16 for inspection profiles as a settings page. Delivered: the **Inspections** tab (analysis toolbar, findings with paging, rules with certainty, level and documentation), the in-source suppression in the problem menu (through the shared change review), Apply Safe Fixes in the editor menu and palette, and folder profiles in the Problems profile list. **Not delivered:** a profiles page under Settings > Editor with language pages (U16), grouping the Inspections findings by project, and a batch-fix preview with per-fix toggles beyond the shared review; carried as limits. Native only; the frozen WebView workbench reaches the commands through the core.

### Validation {#p4-016-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1047 passed, 131 ignored (needs real tools or `--ignored`); one failure on the first run (`proposals` writers list did not name `inspection_registry.rs`, which exports a profile to a new file) fixed and re-run: 10 passed |
| Workspace analysis | `cargo test -p ide-core --features testing --test workspace_analysis` | 4 passed |
| Semantics | `cargo test -p ide-core --features testing --test semantics` | 28 passed |
| Real Rust | `--test rust_real workspace_analysis -- --ignored` (cargo 1.97.0 on PATH) | 1 passed |
| Real .NET | `--test dotnet_real workspace_analysis -- --ignored` (.NET SDK 10.0.405) | 1 passed |
| Languages and workbench | `cargo test -p ide-workbench -p ide-languages -p ide-language-api` and the language extension crates | 988 passed, 8 ignored |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 262 passed, 8 ignored (first run: the shell scene snapshots lacked the new Problems and Inspections tab toggles; regenerated with `UPDATE_SNAPSHOTS=1`, reviewed, re-run green) |
| Fixtures | `UPDATE_COMMANDS=1`, `UPDATE_UI_INVENTORY=1`; `access-classes.txt` and command reference data by hand; `language_matrix.py --check` | Pass |
| Workspace build | `cargo check --workspace --tests`; `cargo check --tests` in the session host | Pass |
| Docs | `npm run build` in `docs/` | built (one existing CSS minimizer warning) |

All on the development VM, 2026-12-22. Windows and macOS: CI runners at the next checkpoint.

### Limits {#p4-016-limits}

- Real analysers verified for Rust and .NET only; Python has no analysis task (Pyright and Ruff report open files through the server), and the JavaScript, Java and C++ analysis paths are exercised with the fake provider only. Gradle's `build` also runs the tests.
- **Analyze Changed** sees changes only in folders Sorite watches (open files' folders, expanded folders); changes elsewhere need **Analyze Workspace**.
- A .NET folder with several solutions is analysed through its first solution only.
- Findings positions use the tool's character columns, opened at the nearest position.
- No Java suppression (`@SuppressWarnings` needs a declaration); Rust attributes only at a statement or item start; no in-source suppression in JSX.
- Clippy is not part of `cargo check`; its findings come from rust-analyzer's check command when configured.
- U16 profiles settings page, project grouping of findings and per-fix batch toggles are not delivered.

## P4-017: Dead code, unused declarations and unused dependencies {#p4-017}

**Result:** done, with the gaps listed under limits. Unused-code findings of the compilers and analysers are confirmed only where the file uses nothing the compiler cannot see through; otherwise they are heuristic with the reason. An explicit scan reports visible declarations whose names appear nowhere else in the workspace, and those used only by tests, always as heuristic. Unused and undeclared dependencies come from each ecosystem's own tool through the existing package operations (plan, consent, supervised run, bounded output), and removing one is the package manager's removal, previewed and applied as a reviewed change. Guide: [Inspections: unused code and dependencies](../guides/inspections.md#unused-code-and-dependencies).

**Changed files:**
- `crates/ide-language-api/src/inspections.rs`: `UnusedCode`, `UnusedRule` (exact codes), `DynamicUse` (marker and reason), `is_unused`, `dynamic_reason`. `provider.rs`: `LanguageProvider::unused_code`; contract 3.19. `support.rs`: `ServerProvider::with_unused_code`. `packages.rs`: `PackageRequest::Unused`, `PackageAnswer::Unused`, `UnusedReport` (tool, findings, limits), `DependencyFinding`, `DependencyIssue` (unused, undeclared, misplaced).
- Language modules: `UNUSED` in each `inspections.rs` (rustc, rust-analyzer; C# CS/IDE; Pyright, Ruff; TypeScript, ESLint; JDT `IProblem` ids; clang, clangd, clang-tidy; unreachable-code codes where the compiler has them). New `unused_deps.rs` in Rust (cargo-machete), Python (deptry), JavaScript (knip) and Java (Maven `dependency:analyze`); .NET, C++ and Gradle refuse the request with the reason.
- `crates/ide-core/src/unused_code.rs` (new, under `session`, state in `SemanticState`): `unused_trust` (open text, or a bounded read of a closed file remembered until it changes), the unreferenced-declaration scan (`start_unused_declaration_scan`, `cancel_…`, `clear_…`, `unused_declaration_scan`, `unused_declaration_tick` from `Ide::poll`), `is_test_file`. `search.rs`: `file_listing_job`. `inspections.rs`: `[unused]` folder settings (`entry_points`, `public_api`). `semantics.rs`: `Problem.caveat`, `trusted`. `workspace_analysis.rs`: `AnalysisFinding.caveat` for the page shown. `package_ops.rs`: `UnusedDependencies`, `unused_reports`. `dependencies.rs`: `unused_dependency_reports`, `plan_dependency_removal` (unused findings only).
- Commands `workspace.findUnusedDeclarations` (reads files; no trust needed) and `packages.findUnused` (plans per project).
- `ide-workbench` `model/problems.rs`: scan and dependency sections of `InspectionsView`, `unused_scan_summary`, `unused_declaration_row`, `dependency_row`, caveats in rows; `dependencies_view.rs` shows unused reports. `apps/desktop`: Inspections tab buttons, sections and **Plan Removal**.
- Tests: `crates/ide-core/tests/unused_code.rs` (new, 3 tests), `semantics.rs::unused_code_findings_in_conditional_files_are_heuristic`, four real slices in `packages_real.rs`, unit tests in the contract, the four adapters and `unused_code.rs`; fixtures and `tools/ci/test-tiers.toml`.
- Docs: [Inspections guide](../guides/inspections.md#unused-code-and-dependencies), [limitations](limitations.md#languages), command reference, unified UI inventory, language matrix dimension `unused-code`.

**Decisions:**
- **Trust follows what the compiler saw.** A compiler's unused finding covers one configuration. Each language module lists constructs that make it unsafe (conditional compilation, reflection, dynamic imports, injection, foreign exports); a file using one, or a file that cannot be read, gets a heuristic label with the reason. Text markers over-approximate: a false alarm costs a "heuristic" label, never a wrong "confirmed".
- **Unreferenced declarations by name counting, not reachability.** The scan uses the P4-006 declaration queries and counts whole-word occurrences of each name in every searched file (code, comments, configuration, markup). It is conservative: any other occurrence keeps a declaration off the list. Only declarations visible beyond their module are considered, since private ones are the compiler's. Live per-symbol reference queries were not used for the batch: one server request per declaration across a workspace is unbounded work against the session's servers; the person can still run Find References on any result.
- **Dependency tools are package operations.** They reuse ADR 0086's plan, consent, supervision, output bounds and unavailable markers, and the removal reuses the reviewed `Remove` operation, so there is no second runner or edit path. Tool review: cargo-machete (MIT/Apache-2.0, maintained; static) over cargo-udeps (nightly, builds); deptry (MIT, maintained; imports nothing); knip (ISC, maintained; loads configuration, so consent to run code) over depcheck (unmaintained); the Maven Dependency Plugin (Apache-2.0; compiles). No tool for NuGet (ReferenceTrimmer needs a package in the build), Gradle (the analysis plugin needs editing the build) or Conan and vcpkg (no imports to match): refused with the reason. All dependency findings are heuristic.
- **Safe Delete stays unavailable.** No supported server offers it (P4-014 tables); Sorite does not delete by text, consistent with the owner's requirement 11 of the analysis-host decision.

### Measurements {#p4-017-measurements}

Advisory, development VM (Linux x86_64, 4 vCPU, debug build), 2026-12-22. The scan of the test fixture (10 files) takes well under a second on its worker; it reads each searched file twice (declarations, then names) within the bounds: 50,000 files, 1 MiB per file, 20,000 declarations, 2,000 results. A trust check is a text search of the open document, or one stat and at most one bounded read (512 KiB) of a closed file, cached for 4,096 files. The dependency tools are the tools' own runs: cargo-machete and deptry under a second on the fixtures; knip a few seconds; Maven `dependency:analyze` with downloads on the first run. No large-workspace timing yet.

### Requirement trace {#p4-017-trace}

| Requirement | Evidence |
|---|---|
| Unused imports, locals and private declarations from compilers and analysers (confirmed) | `UNUSED` rules per language; `unused_code_findings_in_conditional_files_are_heuristic` (plain file stays Confirmed) |
| No finding in the reflection or conditional fixtures labelled confirmed | `unused_findings_in_conditional_or_reflective_files_are_never_confirmed` (Rust cfg, C# typeof and `#if`, Python getattr, TypeScript `import(`, Java `@Inject`, C++ `#ifdef`); semantics test above |
| Unused non-private declarations from reference queries, labelled possibly used externally, with entry-point and public-API configuration | `the_scan_labels_test_only_use_and_keeps_reexported_and_gated_code` (test-only use, re-export, feature-gated use, config file use, `entry_points`, `public_api`, private left out); `UNREFERENCED_CAVEAT` on every result |
| Unused and undeclared dependencies from the best ecosystem tool, with licence and maintenance review | Decisions above; adapter unit tests; real slices for cargo-machete, deptry, knip, Maven |
| Removing a reported unused dependency keeps each fixture building | `cargo_machete_…_keeps_the_build` (`cargo build`), `deptry_…_keeps_the_import` (`python3 -c "import app"`), `knip_…_keeps_the_require` (`npm install`, `node -e "require('ms')"`), `maven_analyze_…_keeps_the_build` (`mvn compile`) |
| Results as inspections with fixes through the reviewed transaction path | Inspections tab sections; `plan_dependency_removal` → package removal preview → `apply_reviewed` in each real slice; Safe Delete unavailable (limits) |
| Uses the inspection framework; no separate UI | Sections of the Inspections tab; plans reviewed in Dependencies |
| No workspace code without execution permission; no network without consent | Scan reads files only; knip and Maven plans declare code (`knip_…` asserts the run is refused without consent); cargo-machete and deptry declare none and no network |
| Bounded queues, caches and output; nothing runs while unused | Constants in `unused_code.rs`; `unused_declaration_tick` returns without a scan; package-operation bounds |
| Fixtures with reflection, test-only use, feature-gated code and re-exports | `unused_code.rs` tests |

### Unified UI {#p4-017-unified-ui}

Place U14 puts results in the Problems dock, labelled with what the analysis can and cannot know. Delivered in the Inspections tab: **Find Unused Declarations** (with Stop), **Find Unused Dependencies**, an unused-declarations section with the scan's summary and caveat, one section per project's dependency report with the tool's limits and **Plan Removal**, and caveats appended to Problems rows. Plans are reviewed and run in the existing Dependencies tool window (one package-operation path). Native only.

### Validation {#p4-017-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1,052 passed, 135 ignored (one test-file naming case failed on the first run: `Attest.cs` was taken for a test; fixed to need a capitalised `Test`/`Tests` suffix, and the library tests rerun: 256 passed) |
| Unused code | `cargo test -p ide-core --features testing --test unused_code` | 3 passed |
| Semantics | `--test semantics unused_code` | 1 passed |
| Real tools | `--test packages_real -- --ignored --test-threads=1 cargo_machete deptry knip maven_analyze` (cargo-machete 0.9.1, deptry 0.25.1, knip 6.57.0, Maven on PATH) | 4 passed |
| Languages and workbench | `cargo test -p ide-workbench -p ide-languages -p ide-language-api` and the language extension crates | 1,000 passed, 8 ignored |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 262 passed, 8 ignored |
| Fixtures | `UPDATE_COMMANDS=1`, `UPDATE_UI_INVENTORY=1`; `access-classes.txt` and command data by hand; `language_matrix.py --check` | Pass |
| Docs | `npm run build` in `docs/` | Built. `cargo clippy -D warnings` on the changed crates and `cargo fmt --check` are clean |

All on the development VM, 2026-12-22. Windows and macOS: CI runners at the next checkpoint. cargo-machete 0.10.1 does not build with Rust 1.97 (it uses an API that is unstable there), so 0.9.1 was used. **Correction (P4-022 checkpoint):** the cargo-machete slice counted above as passed had returned early: its tool check ran `cargo machete --version` from inside `cargo test`, where cargo-machete 0.9 (which treats `CARGO` without `CARGO_PKG_NAME` as subcommand mode) took the arguments for paths and failed, and without `PACKAGES_REAL_REQUIRED` a failed check skips. CI, which requires the tools, found it in run 51095880075. Sorite's own run had the same fault whenever it was started by Cargo, so the plan now runs the `cargo-machete` binary directly; the slice then passed locally with `PACKAGES_REAL_REQUIRED=1` ([P4-022 checkpoint](#p4-022-checkpoint)).

### Limits {#p4-017-limits}

- Unreferenced declarations are found by counting names: a name reused anywhere hides an unused declaration, and methods called through traits or interfaces defined outside the workspace are reported (labelled heuristic). Overloads share a name and are reported only when every declaration of the name is unreferenced.
- Safe Delete is unavailable in every language; no remove-declaration fix is offered.
- Unused dependencies: Cargo, Python, JavaScript and Maven only. cargo-machete can miss crates used only through macros or renamed imports; deptry maps imports through the metadata of the environment it runs in; knip runs the project's tool configuration; `dependency:analyze` misses reflection and inlined constants. A removal fails visibly when the package manager cannot remove from that table (for example a Cargo dev-dependency).
- Dependency reports are kept with their run, so at most 8 package runs: later runs can push an old report out.
- The dynamic-construct check is a text match per file, not per declaration, and is cached by modification time.

## P4-018: Advanced search and coordinated replace {#p4-018}

Find in Files gained scopes from the project model, dependency-source search on request, context previews, results that keep up with changes, private per-workspace history and named sets, and replace with per-match inclusion and case preservation, applied as one transaction.

### Changed files {#p4-018-files}

- Core: `crates/ide-core/src/search_targets.rs` (new: `SearchTarget`, walk plans), `search.rs` (one entry point `search_in`, plan-driven walk and named files, hit context, freshness and `refresh_search`, `ReplaceOptions`, `preserve_case`), `workspace_session.rs` (search history and sets in the session file; manifest stamps kept on memory-only writes), `project_model.rs` (`search_pattern`), `watch.rs` (changed paths reported to search), `session.rs` (refresh jobs).
- Workbench: `model/search.rs` (`ScopeChoice`, `ActiveEditor`, ticks, history and sets). Desktop: `search_ui.rs` (scope list, History, saved sets, tick boxes, Preserve case, context on hover, update note), `app.rs`.
- Tests: `tests/search_targets.rs` (new), `tests/search_replace_corpus.rs` (new, ignored), desktop `search_scope_ticks_and_history_shape_the_replace`.
- Docs: `architecture/files-and-search.md`, `guides/search-and-problems.md`, `roadmap/limitations.md`.

### Decisions {#p4-018-decisions}

- **One entry point.** `Ide::search_in(query, target, limits)`; `search_workspace` is the workspace target. Scopes resolve to a walk plan on the owner thread from state the core holds, and the walk starts at the plan's folders, so a project search never reads another project's folders.
- **Project scope exclusions** come from the project model (exclusions, nested default-layout projects), except folders searched as another included project's root.
- **Dependency sources** are vendored folders in the project's root and the package folders of open dependency files, at most 64, walked without the ignore rules. Resolving every package of an ecosystem's cache needs per-ecosystem knowledge; not done (limits). Replace never edits read-only caches.
- **Freshness is bookkeeping, refresh is asked.** The core records watcher paths (at most 256) and document revisions; the Search view asks for a refresh while it is shown, which re-reads only those files on the worker and splices their hits in place. Nothing runs while the view is hidden.
- **History and sets** live in the existing per-roots session file in the configuration folder (private, never in the workspace), written by the session writer thread: 50 searches, 32 sets, patterns up to 1 KiB.
- **Case preservation** maps all-upper, all-lower and capitalised matches; mixed case keeps the replacement as typed.
- No new command: the controls live in the Search window.

### Requirement trace {#p4-018-trace}

| Requirement | Evidence |
|---|---|
| Scopes: file, selection, project, project and dependencies, workspace, open editors, changed files, named sets | `scopes_come_from_the_project_model_and_cover_only_their_files` (two roots), `changed_files_come_from_version_control`, `history_and_sets_are_private_bounded_and_kept_per_workspace` |
| Dependency sources and attached documents on request | Same scope test (vendored folder, refusal without dependencies); package folders of open dependency documents (`dependency_plan`) |
| Previews with context, grouping, incremental updates | Hit `before`/`after` asserted in the scope test; `results_follow_edits_and_file_changes` (edited buffer, new file in the project joins, one outside does not) |
| Bounded private history per workspace | History test (dedup, long pattern not kept, reopened workspace, nothing in the workspace) |
| Replace: preview, per-match inclusion, captures, case preservation, one transaction | `replace_takes_chosen_hits_keeps_case_and_undoes_as_one_step`, `a_replace_after_an_external_change_is_refused_and_captures_expand`, `case_follows_the_replaced_text` |
| Project scope does not walk other projects | Walk starts at the plan's folders (`WalkPlan::units`, unit test `nested_starts_are_walked_once_and_need_a_root`) |
| Large result sets and cancellation | `large_result_sets_stop_at_the_limit_and_cancel` |
| Replace across 1,000 files previews, applies and undoes as one step, timed | `search_replace_corpus` (below) |
| No owner-thread work beyond bookkeeping; bounds | Plans from held state plus at most 4 vendored-folder checks per project and 8 parent checks per open dependency file; constants `MAX_REFRESH_FILES`, `MAX_DEPENDENCY_FOLDERS`, `MAX_NAMED_FILES`, history bounds |

### Measurement {#p4-018-measurement}

`SORITE_CORPUS=~/.cache/sorite-corpus cargo test -p ide-core --features testing --release --test search_replace_corpus -- --ignored --nocapture`, development VM (4 cores, Linux x86_64), 2026-12-22. The entry is copied to a temporary folder first.

| Entry | Matching files | Replaced files | Search | Proposal | Preview | Apply | Undo |
|---|---|---|---|---|---|---|---|
| polyglot-monorepo | 4,731 (4,739 hits) | 1,000 | 232 ms | 25 ms | 53 ms | 406 ms | 9 ms |

The 3,731 other files' hits were left out through per-match inclusion. Advisory; no CI gate.

### Unified UI {#p4-018-unified-ui}

Place U9, the Search tool window: a scope list beside **Search**, **History** with **Clear History**, **Saved Sets** and **Save Set** under the filter button, tick boxes on matches and **Preserve case** while the replace field is shown, the lines around a match on hover, and an update note while changed files are read again. Replace keeps the reviewed proposal path (bottom dock). Native only.

### Validation {#p4-018-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1,063 passed, 136 ignored |
| New tests | `--test search_targets` | 8 passed |
| Languages and workbench | `cargo test -p ide-workbench -p ide-languages -p ide-language-api -p ide-lang-rust -p ide-lang-dotnet -p ide-lang-python -p ide-lang-javascript -p ide-lang-java -p ide-lang-cpp` | 956 passed, 8 ignored |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 263 passed, 8 ignored |
| Docs | `npm run build` in `docs/` | Built. `cargo clippy -D warnings` (ide-core, ide-workbench, sorite-desktop; after it, `SearchJob.plan` is boxed and a type alias added, and the library and search tests were rerun: pass) and `cargo fmt --check` are clean |

All on the development VM. Windows and macOS: CI runners at the next checkpoint.

### Limits {#p4-018-limits}

- Dependency-source search does not resolve every package in an ecosystem cache; it covers vendored folders and packages already opened.
- The watcher covers watched folders only, so a file created in an unwatched folder joins at the next search. A reported folder is listed one level deep.
- Changed-files search is refused until version-control status is known.
- Matches are per line (a regular expression does not span lines), and a match beyond the 400-character preview cannot be replaced from the results.

## P4-019: Structural and semantic search and replace {#p4-019}

The Search window gained a **Structural** mode: code patterns with `$name` placeholders matched by syntax in nine grammars, matched by meaning through rust-analyzer's structural search where the server offers it, a reviewed replace with one undo step, and saved queries.

### Changed files {#p4-019-files}

- Languages: `crates/ide-languages/src/structural.rs` (new: pattern compiler and tree matcher), `lsp/semantic.rs` (`SemanticOp::StructuralReplace`, `experimental/ssr` request and capability).
- Core: `crates/ide-core/src/structural_search.rs` (new subsystem state in `SemanticState.structural`: worker search, replace proposal, server path, saved queries), `transaction.rs` (`ChangeKind::Syntactic`), `refactoring.rs` (confirmation for syntax-matched changes), `semantics.rs` (`Purpose::Structural`, `send_structural`), `search.rs` (`plan_listing_job`), `symbols.rs` (`request_symbols_of_kinds`), `workspace_session.rs` (saved queries and pattern history), `session.rs` (poll tick).
- Workbench: `model/structural.rs` (new). Desktop: `search_ui.rs` (Text and Structural tabs, Structural mode), `app.rs`, `refactoring_ui.rs`.
- Tests: `crates/ide-languages/tests/structural_patterns.rs` (new), `crates/ide-core/tests/structural_search.rs` (new), `rust_real.rs` (`rust_analyzer_structural_search_and_replace_by_meaning`), desktop `structural_mode_searches_reviews_and_saves_a_query`.
- Docs: `guides/search-and-problems.md#structural-search`, `architecture/files-and-search.md`, `roadmap/limitations.md`, `roadmap/backlog.md` (P3-3 embedding search assessment), language matrix dimension *Structural search and replace*.

### Decisions {#p4-019-decisions}

- **No new parser.** A pattern is parsed by the grammar's Tree-sitter parser, as written or in a wrapper (function body, class, statement with `;`, or value position), and the node spanning exactly the pattern becomes a `(kind) @match` query. Candidates are confirmed by tree comparison; placeholders bind one node each, and a repeated placeholder must bind the same text.
- **Placeholders and kinds only** (risk in the package): no list placeholders, no type constraints, no regular expressions inside patterns.
- **Labels.** The status line says *by syntax* or *by meaning, server*; replace proposals are `ChangeKind::Syntactic` (labelled "Structural change (matched by syntax, not by meaning)", confirmed across files like textual changes) or `Semantic` for a server's replace.
- **Server path** only where the server advertises `experimental.ssr`. A search sends the pattern as its own template and uses the returned edit places, ignoring the server's rewritten text. Edits come back through `proposal_from_lsp`, so they keep the host's revision checks and the reviewed transaction path.
- **Saved queries** are patterns, implementations or callers of the symbol at a remembered place, or symbols of chosen kinds. They live in the per-roots session file (private), 32 queries and 20 recent patterns. Kind filtering is a new `SymbolSearch.kinds` applied to both server and symbol-index answers.
- **Embedding search** assessed in writing only (backlog P3-3); no index, no model.

### Requirement trace {#p4-019-trace}

| Requirement | Evidence |
|---|---|
| Structural search with code-like templates and placeholders, per grammar, labelled syntactic | `structural_patterns` (18 documented patterns on Rust, TypeScript, TSX, JavaScript, Python, Java, C#, C, C++; every supported grammar has a case), `syntax_matches_skip_comments_strings_and_other_languages`, desktop test ("1 match (by syntax)") |
| Provider-backed semantic search and replace where advertised, labelled semantic | `rust_analyzer_structural_search_and_replace_by_meaning` (rust-analyzer: `calc::add($a, $b)` also finds `super::add(2, 3)`, not a local `add` or a comment; replace proposed as `Semantic`), `the_server_path_is_unavailable_without_a_server_that_offers_it` |
| Structural replace through the reviewed transaction path, correctness and undo | `replace_is_reviewed_labelled_and_undone_in_one_step` (comments and strings untouched, one undo), `a_replace_after_an_external_change_is_refused`, `replacements_keep_captures_on_every_grammar`, desktop test (Refactoring preview of kind `Syntactic`) |
| Kind-filtered symbol queries, implementations, callers as saved queries | `saved_queries_and_history_live_in_the_session_file`, `a_saved_symbol_query_keeps_only_its_kinds` |
| Patterns compile to Tree-sitter queries or provider requests | `structural.rs` unit tests (query source), `experimental/ssr` request |
| Scopes, unsaved text, cancellation, bad input | `scopes_and_unsaved_text_are_honoured`, `cancelling_drops_the_running_search`, `bad_patterns_and_templates_are_refused_before_searching` |
| No owner-thread work beyond bookkeeping; bounds; nothing while unused | Compile on the owner thread (pattern at most 4 KiB); listing, parsing and matching on a worker; 50,000 files, 5,000 matches, per file 1 MiB / 2,000 matches / 500 ms; no polling unless a search runs |
| Embedding search assessed in writing | `roadmap/backlog.md` P3-3 |

### Measurement {#p4-019-measurement}

`SORITE_CORPUS=~/.cache/sorite-corpus cargo test -p ide-core --features testing --release --test structural_search measure -- --ignored --nocapture`, development VM (4 cores, Linux x86_64), 2026-12-22. Whole-workspace scope, cold (no open files).

| Entry | Pattern | Files parsed | Matches | Start (owner thread) | Total |
|---|---|---|---|---|---|
| sorite | Rust `$e.unwrap()` | 432 | 5,000 (limit reached) | 3.0 ms | 1,880 ms |
| js-small | TypeScript `console.log($a)` | 99 | 0 | 9.5 ms | 198 ms |
| python-medium | Python `print($a)` | 83 | 0 | 1.2 ms | 95 ms |
| java-medium | Java `$l.size() == 0` | 665 | 0 | 0.9 ms | 954 ms |
| dotnet-medium | C# `Console.WriteLine($a)` | 951 | 268 | 11.4 ms | 1,359 ms |
| polyglot-monorepo | C++ `delete $p` | 2,243 | 65 | 6.8 ms | 7,126 ms |

Cross-check by text: `grep` finds no `.size() == 0` in java-medium and no `print(` calls in python-medium; js-small's 19 `console.log(` occurrences are inside documentation comments, which structural search skips; 253 one-argument `Console.WriteLine(...)` lines outside `//` comments in dotnet-medium (the regular expression also counts lines whose argument contains a comma, so it is approximate). Advisory; no CI gate. The Rust row stopped at the match limit, which the status line reports.

### Unified UI {#p4-019-unified-ui}

Place U9, a mode of the Search tool window: **Text** and **Structural** tabs at the top; in Structural, the language list, pattern and replacement fields, the shared scope list, **Use language server** (disabled with a reason unless the active file's server offers it), **Search**, **Replace All…** (the existing Refactoring preview), **Saved Queries** with **Query name**, the status line with its *by syntax* or *by meaning* label, and result rows showing what each match becomes. Native only.

### Validation {#p4-019-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1,073 passed, 138 ignored |
| New tests | `--test structural_search`; `-p ide-languages --test structural_patterns` | 10 passed; 3 passed |
| Real server | `--test rust_real rust_analyzer_structural_search_and_replace_by_meaning -- --ignored` (rust-analyzer from rustup, Rust 1.97) | passed |
| Languages and workbench | `cargo test -p ide-workbench -p ide-languages -p ide-language-api -p ide-lang-rust -p ide-lang-dotnet -p ide-lang-python -p ide-lang-javascript -p ide-lang-java -p ide-lang-cpp` | 965 passed, 8 ignored |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 264 passed, 8 ignored |
| Lints and docs | `cargo clippy -p ide-languages -p ide-core -p ide-workbench -p sorite-desktop --features ide-core/testing --tests -- -D warnings`, `cargo fmt --check`, `tools/docs/language_matrix.py --check`, `npm run build` in `docs/` | clean; built |

All on the development VM. The WebView workbench was not touched.

### Limits {#p4-019-limits}

- Placeholders match single nodes; there is no placeholder for a list of arguments or statements.
- Search by meaning is available for Rust only (rust-analyzer). csharp-ls, the TypeScript server, Pyright, JDT LS and clangd offer no structural search; C# by meaning waits for the .NET intelligence work of ADR 0108.
- A server search covers what the server indexes (its whole workspace), not the scope list.
- Saved Implementations and Callers queries remember a place and ask to be saved again when the symbol moves.
- Windows and macOS: CI runners at the next checkpoint.

## P4-020: Framework intelligence contract and .NET frameworks {#p4-020}

**Show Frameworks of the Current Project** detects the frameworks of the current project and lists their facts in a contextual **Frameworks** window: ASP.NET Core routes, service registrations, options bindings and launch profiles; Entity Framework Core contexts, entities and migrations; Razor and Blazor page routes. Routes link to handlers and registrations to implementations. Facts are read from syntax and labelled *by convention*; the contract (ADR 0109, proposed) accepts compiler-backed facts later.

### Changed files {#p4-020-files}

- Contract: `crates/ide-language-api/src/frameworks.rs` (new: `FrameworkModule`, `FrameworkSpec`, `FactKind`, `Basis`, `FactLink`, bounds and helpers), `provider.rs` (`LanguageProvider::framework_modules`, provider contract 3.20), `ide-languages` re-export.
- .NET: `extensions/languages/dotnet/src/frameworks/` (new: `aspnetcore.rs`, `efcore.rs`, `razor.rs`, `syntax.rs`, `tests.rs`), `providers.rs`.
- Core: `crates/ide-core/src/frameworks.rs` (new: state in `SemanticState.frameworks`, detection, worker scan, units, link resolution, per-unit inspection), `commands.rs` and `command_handlers.rs` (`project.showFrameworks`), `session.rs` (poll tick), `semantics.rs`.
- Workbench: `model/frameworks.rs` (new), `views.rs`, `shell.rs`, `events.rs`. Desktop: `frameworks_ui.rs` (new), `app.rs`, `shell_ui.rs`, `icons.rs`.
- Tests: `crates/ide-core/tests/frameworks.rs` (new; real fixture), dotnet `frameworks::tests`, workbench `model::frameworks` unit tests, desktop `show_frameworks_lists_routes_and_goes_to_the_handler`; fixtures `commands.txt`, `access-classes.txt`.
- Docs: `guides/frameworks.md` (new), `adr/0109-framework-module-contract.md` (new, proposed), `architecture/languages.md#framework-modules`, `roadmap/limitations.md`, .NET matrix cell *Framework intelligence*, command reference, unified UI inventory.

### Decisions {#p4-020-decisions}

- **Modules come from language providers** (ADR 0109): pure per-file facts, detection from project files, the host resolves links and runs inspections. The core holds no framework knowledge; the view is generic over fact kinds.
- **Units.** A .NET solution is one project whose targets are its project files; each project file's folder is a unit. Links prefer candidates in the fact's unit (and the same file for bare handler names); inspections run per unit. Found on Microsoft's eShop sample, where routes of separate services and same-named classes produced false duplicates and ambiguous links.
- **Routes as ASP.NET Core composes them**: `[Route]` prefixes with `[controller]`/`[action]` replaced; actions without route attributes reported as conventionally routed with the default `{controller}/{action}` assumed (said in the detail, excluded from the duplicate rule); `MapGroup` prefixes followed through chained calls; API versions from `HasApiVersion` and `MapToApiVersion` shown in the route name and used by the duplicate rule (endpoints conflict only when their versions overlap).
- **Razor**: Microsoft's Razor tooling is MIT-licensed but runs as an extension of the Roslyn language server ([roslyn-language-server](https://www.nuget.org/packages/roslyn-language-server.linux-x64), [Microsoft.VisualStudioCode.RazorExtension](https://packages.nuget.org/packages/Microsoft.VisualStudioCode.RazorExtension)); integrating it is the shared host of ADR 0108, which needs separate approval. This package reads `@page` routes only and documents the gap.
- **Supported versions 8 to 11**, each built for real: the fixture targets `net8.0;net9.0;net10.0;net11.0`. .NET 11 is current (Microsoft's eShop targets it), so the .NET 11 SDK (11.0.101) was installed beside 10.0.405 on the VM.
- **Lazy**: nothing runs until the person asks; one cancellable scan on a worker; the window is offered only while a report exists.

### Requirement trace {#p4-020-trace}

| Requirement | Evidence |
|---|---|
| Module contract: detection from project facts, relations, inspections, supported versions | `ide-language-api` `frameworks` unit tests; ADR 0109; `frameworks_are_detected_with_their_versions` |
| Route to handler, registration to implementation (acceptance) | `routes_lead_to_handlers_and_registrations_to_implementations` (controller actions, minimal API with group, lambda; `IOrders` to `OrderService`), desktop `show_frameworks_lists_routes_and_goes_to_the_handler` (Go to handler moves the caret to the handler) |
| ASP.NET Core: controllers, minimal APIs, DI, configuration binding, launch profiles | dotnet `frameworks::tests` (13), `entities_migrations_components_and_profiles_are_listed`, `versioned_groups_keep_their_prefix_and_versions_split_duplicates`, `actions_without_route_attributes_are_conventionally_routed` |
| EF Core entities, contexts, migrations, read-only | `entities_migrations_components_and_profiles_are_listed` |
| Razor and Blazor evaluated; integrate or document the gap | Decision above; `@page` routes listed; gap in `guides/frameworks.md#limits` and `limitations.md` |
| Lazy loading; convention facts labelled | Nothing before the command (`a_plain_library_has_no_frameworks`, no tick work without a job); `Basis::Convention` on every fact, shown per row |
| Real fixtures on the supported SDK range | `the_fixture_builds_for_every_supported_version` (ignored; `dotnet build` of the fixture for net8.0, net9.0, net10.0 and net11.0 with SDK 11.0.101, passed) |
| Separate projects of a solution | `units_of_a_solution_are_inspected_and_linked_separately` |
| Bounds, no UI-thread work, untrusted input bounded | Worker thread; 20,000 files, 1 MiB per file, 256 KiB project files, 2,048 facts per file, 10,000 facts, 200,000 declarations, 20 candidates; cancel flag checked per file |
| No execution, no network | Modules read text only; nothing is built or run by the scan |

### Measurement {#p4-020-measurement}

`SORITE_FRAMEWORK_CORPUS=~/.cache/sorite-corpus/aspnet-eshop cargo test -p ide-core --features testing --release --test frameworks measure -- --ignored --nocapture`, development VM (4 cores, Linux x86_64), 2026-12-22. Corpus: Microsoft's eShop sample (`dotnet/eShop` at f75cb1d, 28 project files, .NET 11), cold.

| Run | Facts | Links resolved | Findings | Files read | Time |
|---|---|---|---|---|---|
| Before the unit and route fixes | 167 | 124 of 147 | 4 (all false: versioned groups, conventional routes, routes of separate services) | 614 | 636 ms |
| After | 167 | 137 of 147 | 0 | 614 | 626 to 680 ms |

The 10 links not resolved are 6 library types (for example `IHostedService`, `HttpMessageHandler`) and 4 names declared in more than one project with no project-reference graph to choose (listed as candidates). EF Core's version shows as unknown because eShop keeps versions in `Directory.Packages.props`. Advisory; no CI gate.

### Unified UI {#p4-020-unified-ui}

Place: contributions through the language module. The command `project.showFrameworks` (palette, main menu) and the contextual native **Frameworks** window on the right dock (offered only while a report exists, like Hierarchy). The window is generic: detected frameworks with version, evidence and supported versions, findings, one foldable section per fact kind with a filter, rows with place, basis and **Go to …** links. No framework-specific control or label in the shared shell. Native only.

### Validation {#p4-020-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1,079 passed, 140 ignored |
| New tests | `--test frameworks`; `-p ide-lang-dotnet --lib frameworks` | 6 passed, 2 ignored; 13 passed |
| Real build | `DOTNET_ROOT=~/.dotnet cargo test -p ide-core --features testing --test frameworks -- --include-ignored` (.NET SDK 11.0.101) | 8 passed |
| Languages and workbench | `cargo test -p ide-workbench -p ide-languages -p ide-language-api -p ide-lang-rust -p ide-lang-dotnet -p ide-lang-python -p ide-lang-javascript -p ide-lang-java -p ide-lang-cpp` | 981 passed, 8 ignored |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 265 passed, 8 ignored |
| Lints and docs | `cargo clippy -p ide-language-api -p ide-lang-dotnet -p ide-core -p ide-workbench -p sorite-desktop --features ide-core/testing --tests -- -D warnings`, `cargo fmt --check`, `tools/docs/language_matrix.py --check`, `npm run build` in `docs/` | clean; built |

All on the development VM. The WebView workbench was not touched.

### Limits and carried items {#p4-020-limits}

- Every .NET fact is by convention. Compiler-backed facts, DI graph analysis (missing registrations, cycles, captive dependencies), LINQ, serialization and async inspectors wait for ADR 0108.
- Razor and Blazor editing intelligence is not provided (ADR 0108 host); only `@page` routes are read.
- Central package versions (`Directory.Packages.props`) are not read; detection of a solution is the union of its project files; no project-reference graph for choosing among same-named declarations.
- Not in this contract version, carried: framework completion sources, run-configuration types, configuration-key relations to `appsettings.json`, and `framework.*`/`role.*` classification keys for appearance packs (ADR 0065 amendment; publishing them needs facts without a background scan, so they wait for a lazy classification path, P4-035).
- Windows and macOS: CI runners at the checkpoint after P4-022.

## P4-021: Framework intelligence for Java and JavaScript or TypeScript {#p4-021}

The Frameworks window now covers Spring Boot and Jakarta Persistence for Java, and Node.js packages, Express, React, Angular and Vue for JavaScript and TypeScript, on the ADR 0109 contract with four additions. Request mappings lead to handlers, injection points to the injected type, routes to components, and lazy routes to the files they load. Every fact is labelled *by convention*.

### Changed files {#p4-021-files}

- Contract: `crates/ide-language-api/src/frameworks.rs` (`FrameworkSpec::project_files`, `FactKind::Injection`, `FactLink::Symbol`, `FactLink::File`, helpers `relative_import` and `major_of`; still provider contract 3.20).
- Core: `crates/ide-core/src/frameworks.rs` (detection per package, folder packages read through `project_files`, per-module units so a module reads only the packages it was detected in, `Symbol` and `File` resolution with module-specifier lookup and refusal of `..` and absolute paths).
- Java: `extensions/languages/java/src/frameworks/` (new: `mod.rs`, `syntax.rs`, `spring.rs`, `jpa.rs`, `tests.rs`), `providers.rs`, `lib.rs`.
- JavaScript: `extensions/languages/javascript/src/frameworks/` (new: `mod.rs`, `syntax.rs`, `node.rs`, `express.rs`, `react.rs`, `angular.rs`, `vue.rs`, `tests.rs`), `providers.rs`, `lib.rs`.
- .NET modules: `project_files: &[]`. Workbench: the warning for an unstated version.
- Tests: `crates/ide-core/tests/frameworks_jvm_js.rs` (new; Spring fixture and npm workspace fixture), `tools/ci/test-tiers.toml`.
- Docs: `guides/frameworks.md` (Java, JavaScript and TypeScript sections, limits), ADR 0109 addendum, `architecture/languages.md#framework-modules`, Java and JavaScript matrix cells, `limitations.md`.

### Decisions {#p4-021-decisions}

- **Same contract, four additions** (ADR 0109 addendum): Java and JavaScript packages are folders (a Maven module, an npm workspace package), so modules name the build files they read; injection points are their own kind; links can name any declaration (a React component constant) or a file (a `.vue` component, an Angular template, a lazily loaded module).
- **Per-package detection.** A workspace's packages each detect their frameworks; a module keeps every package it was found in as a unit and reads only those packages' files. Without it, the Vue module read the Angular package's `{ path, component }` routes and listed them twice.
- **Links name declarations, not script files.** TypeScript ESM imports name `./orders.js` for `orders.ts`, so script imports link by symbol; files are linked for non-script imports and lazy module specifiers, which the host resolves by adding the module's extensions or an `index` file.
- **Template intelligence evaluated, not integrated.** Vue's language server 3 (`@vue/language-server` 3.4.4) runs as a TypeScript plugin and needs the editor to forward `tsserver/request` notifications to a separate TypeScript server; Angular's (`@angular/language-server` 22.3.4) serves templates through an HTML document language and needs the TypeScript server beside it. Sorite has no HTML or Vue document language and no TypeScript server forwarding, so the gap is documented (matrix: template intelligence unsupported). Templates are read only for their file links.
- **Spring tooling not integrated.** The Spring Tools language server (Eclipse Public License) is a separate Java process that talks to the Java language server through a JDT LS extension, so adopting it is a new server and extension mechanism; the conventions Sorite reads cover mappings, beans, injection and properties without it. Which bean the container injects (qualifiers, `@Primary`, profiles, conditions) is not decided.
- **Versions checked = versions built.** Each module states only the versions its fixture was built with: Spring Boot 3 (3.5.16) and 4 (4.2.1), Jakarta Persistence 3, Express 5, React 19, Angular 22, Vue 3, Node.js 22. Earlier majors show the outside-the-checked-range warning rather than an unverified claim.

### Requirement trace {#p4-021-trace}

| Requirement | Evidence |
|---|---|
| Spring: beans and injection, request mappings, configuration properties | `spring_mappings_lead_to_handlers_and_injection_to_types`; java `frameworks::tests` (`request_mappings_join_the_class_prefix_and_link_the_handler`, `beans_injection_points_and_properties_are_listed`, `duplicate_mappings_are_findings`) |
| JPA: entity mappings, read-only | `jpa_entities_relationships_and_repositories_are_listed`; `entities_relationships_and_repositories_are_listed` |
| React: component relationships, props navigation | Components and routes linked to components (`the_javascript_workspace_lists_each_frameworks_facts`, `react_components_and_routes_are_listed`); props navigation stays the TypeScript server's go to definition (documented, matrix partial) |
| Angular and Vue template intelligence where redistributable | Evaluated (decision above); unsupported and documented in the guide, matrix and limitations |
| Node: scripts, entry points, one server framework's routing | `package_scripts_and_entry_points_are_launch_profiles`, `express_routes_follow_receivers_and_route_chains`, workspace test (Express 5 routes to handlers) |
| Prefer existing framework services | Evaluated for Vue, Angular and Spring (decisions above) |
| One real fixture per framework with stated versions | `the_spring_fixture_builds_for_spring_boot_3_and_4` (Maven 3.9.11, JDK 21: Boot 3.5.16 and 4.2.1 compile), `the_javascript_fixture_installs_and_type_checks` (npm 10.9.9, Node.js 22.23.5: install, `tsc` build of the Express server, `tsc --noEmit` of React 19 and Angular 22, `vue-tsc` 3 of Vue 3; TypeScript 6.0) |
| Matrix rows with status and evidence | Java and JavaScript *Framework intelligence* cells (partial), `language_matrix.py --check` |
| Lazy, bounded, no execution, no network | Unchanged host bounds (ADR 0109); modules read text only; the real-build tests are ignored tests run by hand |

### Measurement {#p4-021-measurement}

`SORITE_FRAMEWORK_CORPUS=<corpus> cargo test -p ide-core --features testing --release --test frameworks measure -- --ignored --nocapture`, development VM (4 cores, Linux x86_64), 2026-12-22, two warm runs each.

| Corpus | Frameworks | Facts | Links resolved | Findings | Files read | Time |
|---|---|---|---|---|---|---|
| Spring PetClinic (`spring-projects/spring-petclinic` at 3be767b) | Spring Boot 4, JPA 3 | 49 | 46 of 48 | 0 | 50 | 49 to 50 ms |
| Angular RealWorld (`gothinkster/angular-realworld-example-app` at a7a19c5) | Node.js packages 20, Angular 21 | 104 | 68 of 104 | 0 | 48 | 63 to 71 ms |

PetClinic: every mapping (17), entity (6) and repository links to its declaration; the 2 unresolved are `@Bean` types from libraries (`LocaleResolver`, `MySQLContainer`). RealWorld: the 36 unresolved are all Angular library types injected (`Router`, `DestroyRef`, `HttpClient`, `ActivatedRoute` and 3 others); before the module-specifier fix the 12 lazy routes were unresolved too. Child routes of a lazily loaded route file are listed without the parent's prefix (`/:username`, not `/profile/:username`). Angular 21 shows the outside-the-checked-range warning. Advisory; no CI gate.

### Unified UI {#p4-021-unified-ui}

Place: contributions through the language module. No new control: the generic Frameworks window gains the Injection points section and the **Go to injected type** and **Go to component** links from the fact kinds and links the modules report. Native only.

### Validation {#p4-021-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1,083 passed, 142 ignored |
| New tests | `--test frameworks_jvm_js`; `-p ide-lang-java --lib frameworks`; `-p ide-lang-javascript --lib frameworks` | 4 passed, 2 ignored; 6 passed; 6 passed |
| Real builds | `cargo test -p ide-core --features testing --test frameworks_jvm_js -- --include-ignored` (Maven 3.9.11, JDK 21.0.13, Node.js 22.23.5, npm 10.9.9) | 6 passed |
| Languages and workbench | `cargo test -p ide-workbench -p ide-languages -p ide-language-api -p ide-lang-rust -p ide-lang-dotnet -p ide-lang-python -p ide-lang-javascript -p ide-lang-java -p ide-lang-cpp` | 994 passed, 8 ignored |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 265 passed, 8 ignored |
| Lints and docs | `cargo clippy -p ide-language-api -p ide-lang-dotnet -p ide-lang-java -p ide-lang-javascript -p ide-core -p ide-workbench -p sorite-desktop --features ide-core/testing --tests -- -D warnings`, `cargo fmt --all --check`, `tools/docs/language_matrix.py --check`, `npm run build` in `docs/` | clean; built |

All on the development VM. The WebView workbench was not touched. Windows and macOS: CI runners at the checkpoint after P4-022.

### Limits and carried items {#p4-021-limits}

- Every fact is by convention. Spring's injection resolution (qualifiers, `@Primary`, profiles, conditional beans) is not evaluated; an interface injection links to the interface.
- Angular and Vue template intelligence is unsupported (needs an HTML or Vue document language and TypeScript server forwarding); React props navigation is the TypeScript server's.
- Routes of a lazily loaded route file are not prefixed with the parent route; Express routers mounted from another file are listed as mounts, not joined. Class components in React are not listed.
- A framework found in several packages of a workspace shows the first stated version.
- Carried for all languages (from P4-020): framework completion sources, run-configuration types, configuration-key relations, `framework.*`/`role.*` classification keys (P4-035). Carried from the 2026-12-16 amendment: Java streams, promise and async chains, serialization contracts and OpenAPI links for endpoints.


## P4-022: Framework and build intelligence for Python, Rust, C and C++ {#p4-022}

The Frameworks window now covers Django, Flask, FastAPI and SQLAlchemy for Python and Axum for Rust. A project's selected build configuration or Cargo feature variant now reaches clangd and rust-analyzer, which restart alone and mark inactive code; macros expand, headers and sources switch, and a file's includes are listed through the servers that offer them. Framework facts are labelled *by convention*; build facts come from the servers.

### Changed files {#p4-022-files}

- Contract: `crates/ide-language-api/src/provider.rs` and `support.rs` (`LanguageProvider::apply_selection`, provider contract 3.21), `frameworks.rs` (`FrameworkFact::group`).
- Language client: `crates/ide-languages/src/lsp/manager.rs` (pull diagnostics for listed servers merged with pushed ones, `inactiveRegions`, server extensions recorded by `serverInfo` name), `client.rs`, `semantic.rs` (`ExpandMacro`, `SwitchSourceHeader`, `DocumentLinks`), `bin/fake_lsp.rs` (unused hints, inactive regions, pull diagnostics, macro expansion, header switch, document links).
- Core: `toolchains.rs` (launch applies selections, `selection_changed` restarts only that project's service), `navigation.rs`, `semantics.rs` (expansion shown as hover, switch, includes, `server_extension_available`), `documents.rs`, `decorations.rs` (`DecorationKind::Inactive`, layer 5), `project_model.rs` (`build_context_choices`), `frameworks.rs` (units, provider-scoped modules, same-file symbol links), `commands.rs`, `command_handlers.rs`, `session.rs`, `analysis.rs`, `analysis/embedded.rs`, `supporting.rs`, `resource_monitor.rs`.
- Python: `extensions/languages/python/src/frameworks/` (new: `mod.rs`, `syntax.rs`, `django.rs`, `flask.rs`, `fastapi.rs`, `sqlalchemy.rs`, `tests.rs`), `providers.rs`, `lib.rs`.
- Rust: `extensions/languages/rust/src/frameworks/` (new: `mod.rs`, `axum.rs`), `lib.rs` (`apply_selection` for feature variants), `providers.rs`.
- C++: `extensions/languages/cpp/src/providers.rs` (`apply_selection` through compile databases), `model.rs` (preset `binaryDir`), `project_facts.rs` (built-in Debug, Release and ASan configurations; `--preset` only for real presets), tests.
- Other modules: `group: None` in the .NET, Java and JavaScript modules.
- Frontends: `apps/desktop/src/menus_ui.rs` (**Select Build Configuration…** picker), `editor_host.rs` (inactive code faded), `apps/desktop-web/session-host/src/appearance.rs`, `crates/ide-workbench/src/model/app_menu.rs` (Go menu and editor context menu).
- Tests: `crates/ide-core/tests/build_context.rs` and `frameworks_python_rust.rs` (new), new ignored tests in `rust_real.rs` and `cpp_real.rs`, the measure output in `frameworks.rs`, fixtures (`commands.txt`, `access-classes.txt`), `tools/ci/test-tiers.toml`.
- Docs: `guides/frameworks.md` (Python and Rust sections, limits), `guides/editor.md` (inactive code, build configuration, macros, headers and includes), `architecture/languages.md#build-selection`, ADR 0109 addendum, ADR 0110 (proposed), command reference, unified UI inventory, Python, Rust and C++ matrix cells, `limitations.md`.

### Decisions {#p4-022-decisions}

- **Selections reach the server through the provider** (ADR 0110, proposed). `apply_selection` changes the launch and returns the keys it honoured; the same answer drives `semantic_context.applied`, so P4-013's labels and refusals stay truthful. rust-analyzer gets `cargo.features`; clangd gets `--compile-commands-dir` only when the configuration's compile database exists (Sorite does not configure CMake for it).
- **Pull diagnostics for rust-analyzer.** A protocol probe showed rust-analyzer 1.97 sends type errors and inactive-code hints only on `textDocument/diagnostic`; the client now pulls for listed servers and merges the pulled set with pushed `cargo check` results. Other servers are unchanged until measured.
- **Server extensions are capabilities.** `rust-analyzer/expandMacro` and clangd's `switchSourceHeader` are not advertised, so they are recorded by server name and offered only where answered; document links give clangd's includes.
- **Duplicate routes per application** (ADR 0109 addendum). Grouping project-wide reported 21 findings in Flask's own repository and 8 in Axum's, all tests and examples building separate applications. Facts now carry a group (file, enclosing functions, receiver, and Flask's host and subdomain), and findings compare only facts of one group.
- **Modules apply to their own provider's projects.** The FastAPI template's root is both a uv and a Bun workspace; Node.js was listed in the Python project too.
- **C and C++: build intelligence, no framework module.** Configurations, defines, inactive code, includes and header pairing come from CMake and clangd; no C++ web or application framework was chosen.
- **Versions checked = versions built.** Django 6 (6.1.4), Flask 3 (3.1.3), FastAPI 0.168 (0.168.4), SQLAlchemy 2 (2.1.10, Flask-SQLAlchemy 3.1.1), Axum 0.8 (0.8.9).

### Requirement trace {#p4-022-trace}

| Requirement | Evidence |
|---|---|
| Python: routes and views, models and relationships, settings for Django, Flask and FastAPI | `the_django_site_lists_urls_models_and_settings`, `the_fastapi_service_lists_operations_dependencies_and_models`, `the_flask_app_lists_routes_blueprints_and_models`; python `frameworks::tests` (7) |
| Labelled static analysis | Every fact `Basis::Convention`; guide section "How sure the facts are" |
| Rust: feature and cfg awareness (inactive code, feature selection) | `rust_analyzer_follows_the_selected_feature_variant` (real rust-analyzer 1.97: `shout` inactive while `loud` is off, `quiet` inactive after selecting `calc: feature loud`, applied); `the_selected_feature_variant_reaches_rust_analyzer` |
| Rust: macro expansion through the provider | Same real test (expansion of `format!`); `macro_expansion_is_offered_only_by_a_server_that_expands_macros` |
| Rust: one web framework's routes | `the_axum_service_lists_its_routes`; axum unit tests (3); `the_axum_fixture_builds` |
| C/C++: CMake targets, active configuration and defines | `clangd_follows_the_selected_configuration` (real clangd 22.1.1: `-DFAST` region inactive per configuration; ASan without a database not applied); `the_selected_configuration_points_clangd_at_its_compile_database`; project facts tests |
| C/C++: include navigation, header and source pairing | Same real test (includes = `main.h`, switch to `main.h`); `header_and_source_switch_and_includes_come_from_clangd` |
| Switching features or configuration updates inactive code without restarting unrelated services | `a_selected_configuration_restarts_only_its_own_projects_server`, `unnecessary_and_inactive_code_is_faded_and_follows_edits` |
| Real fixtures per item | `the_python_fixtures_pass_djangos_check_and_import` (virtual environment; Django's system check passes; FastAPI routes compared through `app.openapi()`; Flask's URL map), `the_axum_fixture_builds`, real rust-analyzer and clangd tests |
| No duplicate findings across applications; each language's modules on its own projects | `applications_built_by_different_functions_never_conflict`, `routers_built_by_different_functions_never_conflict`, `a_folder_of_two_languages_reports_each_projects_own_frameworks` |
| Matrix rows updated with evidence | Python, Rust and C++ cells; `language_matrix.py --check` |
| Bounded, lazy, no execution, no network | Unchanged host bounds (ADR 0109); modules read text; one pull in flight per document, 30 s; the real-build tests are ignored tests run by hand |

### Measurement {#p4-022-measurement}

`SORITE_FRAMEWORK_CORPUS=<corpus> cargo test -p ide-core --features testing --release --test frameworks measure -- --ignored --nocapture`, development VM (4 cores, Linux x86_64), 2026-12-22, two warm runs each.

| Corpus | Frameworks | Facts | Links resolved | Findings | Files read | Time |
|---|---|---|---|---|---|---|
| Flask (`pallets/flask` at 49943b5), root project | Flask (version unstated: its own `pyproject.toml`) | 510 | 368 of 368 | 2 | 65 | 164 to 183 ms |
| FastAPI full-stack template (`fastapi/full-stack-fastapi-template` at 7578e89), backend | FastAPI 0.141, SQLAlchemy 2 | 50 | 24 of 24 | 0 | 40 | 36 to 49 ms |
| Axum (`tokio-rs/axum` at 6627d33), workspace root | Axum 0.8 | 88 | 30 of 50 | 0 | 249 | 261 to 277 ms |
| Django RealWorld (`gothinkster/django-realworld-example-app` at 29c9d42) | none | 0 | | | | |

Before grouping, Flask had 21 findings and Axum 8, all from tests and examples building separate applications; Axum resolved 2 of 50 links before the same-file preference. Flask's 2 remaining findings are real duplicate rules on one application in `tests/type_check/typing_route.py`. Axum's 20 unresolved links are nested handler functions declared several times in one test file (listed as ambiguous). Django RealWorld has only `requirements.txt`, so it is not a Python project (documented limit). FastAPI 0.141 shows the outside-the-checked-range warning. Advisory; no CI gate.

### Unified UI {#p4-022-unified-ui}

Place: contributions through the language module. **Select Build Configuration…** is a frontend command using the shared picker, offering the configurations and variants the project model reports; **Expand Macro**, **Switch Header/Source** and **Show Includes** are core commands in the Go menu and the editor context menu, listed only where the server offers them. Inactive code is a decoration layer drawn faded with theme colours. Framework facts reuse the Frameworks window. Native only; the WebView session host draws the new decoration kind.

### Validation {#p4-022-validation}

| Check | Command | Result |
|---|---|---|
| Core | `cargo test -p ide-core --features testing --no-fail-fast` | 1,093 passed, 146 ignored |
| New tests | `--test build_context`; `--test frameworks_python_rust`; `-p ide-lang-python --lib frameworks`; `-p ide-lang-rust --lib frameworks` | 5 passed; 5 passed, 2 ignored; 7 passed; 3 passed |
| Real servers | `cargo test -p ide-core --features testing --test cpp_real -- --ignored --test-threads=1` (clangd 22.1.1, GCC 13.3, CMake 3.28); `--test rust_real -- --ignored` (rust-analyzer 1.97.0) | 7 passed; 12 passed |
| Real builds | `cargo test -p ide-core --features testing --test frameworks_python_rust -- --include-ignored` (Python 3.13 virtual environment: Django 6.1.4, FastAPI 0.168.4, Flask 3.1.3, SQLAlchemy 2.1.10; Cargo 1.97 with Axum 0.8.9) | 7 passed |
| Languages and workbench | `cargo test -p ide-workbench -p ide-languages -p ide-language-api -p ide-lang-rust -p ide-lang-dotnet -p ide-lang-python -p ide-lang-javascript -p ide-lang-java -p ide-lang-cpp` | 1,006 passed, 8 ignored |
| Desktop | `cargo test -p sorite-desktop --bin sorite` | 265 passed, 8 ignored |
| Lints and docs | `cargo clippy -p ide-language-api -p ide-languages -p ide-lang-dotnet -p ide-lang-java -p ide-lang-javascript -p ide-lang-python -p ide-lang-rust -p ide-lang-cpp -p ide-core -p ide-workbench -p sorite-desktop --features ide-core/testing --tests -- -D warnings`, `cargo fmt --all --check` (and in the session host), `tools/docs/language_matrix.py --check`, `tools/docs/reference.py --check`, `python3 -m unittest discover -s tools/ci`, `npm run build` in `docs/` | clean; 120 cells; 94 passed; built |

All on the development VM (Linux x86_64). The WebView session host was checked with `cargo check` for the new decoration kind; WebView tests were not run. Windows and macOS: CI runners at the checkpoint.

### Limits and carried items {#p4-022-limits}

- Framework facts are by convention. A Python folder with only `requirements.txt` is not a project; routes built by helpers, loops or computed `include()` are missed; routes on different objects are not compared (a blueprint mounted without a prefix); a bare handler declared several times in one file stays ambiguous.
- Only clangd and rust-analyzer honour selections; Python interpreters, .NET configurations and target frameworks, Java profiles and JavaScript conditions stay labelled as not followed. clangd needs an existing compile database per configuration. Diagnostics are pulled only from rust-analyzer. clangd does not report which files include a header.
- No C or C++ framework module.
- Carried (2026-12-16 amendment): Python generators, decorators, ORM queries and async inspectors, Rust iterator pipelines and trait resolution, C++ template instantiation. Carried for all languages: framework completion sources, run-configuration types, configuration-key relations, `framework.*`/`role.*` classification keys (P4-035).

## P4-022 checkpoint: inspections, search and framework intelligence {#p4-022-checkpoint}

Owner review of P4-016 to P4-022 ([queue](./phase-4.md)). Decisions asked: accept the checkpoint, accept [ADR 0109](../adr/0109-framework-module-contract.md) (framework module contract, with the P4-021 and P4-022 addenda) and [ADR 0110](../adr/0110-build-selection-reaches-language-servers.md) (build selection reaches language servers), and approve P4-023 onwards. [ADR 0108](../adr/0108-dotnet-intelligence-architecture.md) (.NET intelligence) has its own pending stage-1 decision and is not part of this checkpoint.

| Question | Answer and evidence |
|---|---|
| Packages | P4-016 inspections ([ledger](#p4-016), c0f90b7), P4-017 unused code ([ledger](#p4-017), 9a3d6dd), P4-018 search ([ledger](#p4-018), 5b8b206), P4-019 structural search ([ledger](#p4-019), b002247), P4-020 framework contract and .NET ([ledger](#p4-020), c7d9d26), P4-021 Java and JavaScript frameworks ([ledger](#p4-021), 2307992), P4-022 Python, Rust and C/C++ ([ledger](#p4-022), 53ac237). |
| Compatibility matrices refreshed | Every language's *Inspections*, *Unused code*, *Structural search* and *Framework intelligence* cells were written by the package that delivered them; P4-022 also updated Rust *Semantic* and *Targets and runtimes* and the C++ cells. 120 cells: 45 verified, 29 implemented, 46 partial; no cell claims more than its evidence (audit below). `tools/docs/language_matrix.py --check` passes. |
| Capability claims audited against evidence | Every test named as evidence exists (367 references: 303 tests, 64 documents). Two partial cells named no evidence; they now name the tests of what does work (Python *Targets and runtimes*, .NET *Language versions*). Verified cells whose only tests are ignored real-tool tests are run by the extended CI real-tool jobs, except three refactoring cells (Rust, .NET, JavaScript `refactoring_real`), which are verified on the development VM and say so in their platforms, as accepted at the P4-015 checkpoint. All framework cells are partial: facts are by convention and compiler-backed .NET facts wait for ADR 0108. |
| Honest labelling | Findings carry certainty (confirmed or heuristic; unused code always heuristic); structural matches say syntax or meaning; framework facts say *by convention*; selections not honoured are labelled and dependent refactorings refused (ADR 0110). |
| Extended CI | Three extended runs with real tools on Windows and macOS and dev builds, each failure root-caused. [51075177761](https://github.com/rowan-smith/sorite/actions/runs/51075177761) on 53ac237: Windows path bugs in P4-022 (a preset `binaryDir` kept a `/` after the expanded source folder; tests compared `/`-joined paths and labels) and the `dependencies-packages` job never installed cargo-machete, deptry and knip that P4-017's real slices require (fixed a1b5788). [51095880075](https://github.com/rowan-smith/sorite/actions/runs/51095880075) on a1b5788: `build_context` canonicalised with `std` (a `\\?\` path on Windows) where the core strips the prefix, and a real P4-017 defect: cargo-machete 0.9 treats `CARGO` without `CARGO_PKG_NAME` as subcommand mode, so `cargo machete` started by a Cargo-launched process (Sorite under `cargo run`, the tests) took `machete` for a path; the slice had skipped silently on the development VM and P4-017's ledger is corrected (fixed adcea80: the binary is run directly). [51108946213](https://github.com/rowan-smith/sorite/actions/runs/51108946213) on adcea80: 36 jobs passed, including every real-tool slice on Linux and Windows and macOS cpp; remaining failures not from these packages: Windows `declared_adapters` `any_change_to_the_approved_program_or_launch_asks_again` (fake server not running within the test's 400 ms poll; also failed in 51075177761 and 51004227298, passed in 51095880075), macOS `the_languages_page_lists_file_associations` (a dialog did not make way within its wait; passed locally and in earlier runs), tests-coverage on Maven Central HTTP 429 (infrastructure). Earlier, once each: Windows WebView `documents.rs` `events_of_one_turn_are_coalesced_and_bounded` (51095880075). No timeout was raised. Re-run of the failed and cancelled jobs (attempt 2): Rust on Windows (including `declared_adapters`), tests-coverage (Maven), macOS real-tool java, both macOS native dev builds and the macOS native workflows passed; seven macOS jobs (Rust, WebView candidate, both WebView dev builds, real-tool javascript, langs and tests-debug) were cancelled again before any step with no runner. Across the three runs and the re-run every Linux and Windows job passed at least once on the final code, and every macOS job did except the macOS Rust job, the macOS WebView candidate and the aarch64 WebView dev build. |
| Dev builds | Native dev builds: Linux and macOS (both architectures) built in at least one run; Windows built in 51108946213 and failed in the two runs before on the tracked intermittent preview `first_open` timeout (stage now reported as "the preview host stopped responding"). WebView dev builds: Linux and Windows in all three runs, macOS x86_64 in 51095880075. |
| Carried items from P4-015 | macOS WebView dev builds: the x86_64 WebView dev build now built (51095880075); the aarch64 one was cancelled with no runner in all three runs, so it is still not passed. Windows C++ discovery timeout: not seen again; Windows real-tool cpp passed in all three runs. JDT LS rename with file operations: not seen again; Windows real-tool java passed in all three runs, cause still not established. |
| Owner acceptance | **Accepted 2026-12-23 05:07 UTC.** The checkpoint is accepted; ADRs 0109 and 0110 formally accepted, subject to the recorded capability limitations. Option chosen: accept, but fix the carried items first. Before P4-023: the Windows declared-adapters test checks authorised starts and prohibited starts with distinct mechanisms, every security assertion kept; the Windows native Markdown preview `first_open` timeout is root-caused and corrected, not given more time; the macOS Rust job, the macOS WebView candidate and the ARM64 WebView dev build are verified; the macOS settings-dialog failure is investigated apart from runner availability. Unavailable macOS runners alone do not block native development indefinitely: unavailable verification is recorded honestly and must be completed before final Phase 4 acceptance. Architectural requirements: lazy, bounded framework analysis on the language-independent contract; future compiler-backed facts consumed without duplicate semantic indexes or repeated syntax scans; selected, requested, applied and verified server build contexts distinguished; stale-generation protection, cancellation and refusal of unsafe semantic operations kept; convention labels and framework limits kept. ADR 0108 stage 1 approved separately (unmodified Roslyn language server as an optional, off-by-default provider, measured against csharp-ls; never both servers for one project context; no extension or default change without approval). Then P4-023 to P4-027, stopping at the predictive debugging checkpoint; database, agentic, extension-runtime and remote-development boundaries unchanged. |

### Carried from this checkpoint {#p4-022-carried}

- **Windows `declared_adapters` start timing:** three failures in four Windows runs at the 400 ms poll for the fake server. Likely cause (found by the AG-012 thread, not yet changed): the test's `start` helper uses one 400 ms poll both as the window in which nothing may start (refusal cases) and as the deadline for a real spawn and initialisation (the approved cases at line 350 and after cases 2 and 3), which a just-written executable under Windows scanning can exceed; case 1 already waits for the re-approved server with the normal helper deadline. Proposed fix after the checkpoint: the positive cases wait the same way, and the 400 ms window stays for refusals only.
- **Windows native preview `first_open`:** the tracked intermittent timeout recurred twice ("the preview host stopped responding"); still to be resolved or decided before P4-043.
- **macOS aarch64 WebView dev build:** not built in any run of this checkpoint (no runner); not passed.
- **macOS runner capacity:** most macOS jobs were cancelled before any step in at least one run; each macOS job here passed in at least one run except the aarch64 WebView dev build, the macOS WebView candidate and the macOS Rust job (one run reached it and failed on the settings dialog wait above).

### Carried items corrected after acceptance {#p4-022-corrections}

Done before P4-023, as the acceptance asked. No timeout or poll window was raised and no assertion was removed.

| Item | Root cause | Correction and evidence |
|---|---|---|
| Windows `declared_adapters` `any_change_to_the_approved_program_or_launch_asks_again` | One 400 ms poll served both as the window in which a refused server must not start and as the deadline for an approved server's real spawn and initialisation; a just-written executable on Windows can take longer to start. | The test has two mechanisms. An authorised start waits for the running server with the suite's usual deadline. A prohibited start waits until the refusal naming its reason is reported, then polls for another 400 ms asserting after every poll that nothing was spawned and the server is not running, and finally that nothing was spawned and the extension still needs consent. Every earlier assertion is kept (the reason in the warning, no running server, consent withdrawn), and the no-spawn check is new. 5 tests pass locally. |
| Windows native Markdown preview `first_open` | The host greets, then builds its window and WebView2 engine before its message reader starts, so it cannot answer a ping during engine creation. The workbench pinged every 2 s from the moment the first page was sent and ended the host when no answer came within 5 s, so a slow engine start on a loaded runner read as "the preview host stopped responding". The `Hello` and `Ready` limits in the preview channel existed but the desktop never used them. | Pings start only after the host's first `Ready`; until then the host must show its first page within the documented start-up limit (`Hello` + `Ready`, 25 s), else it is ended with "the preview host did not show a page within 25 s". Hang detection after the first page is unchanged (2 s ping, 5 s answer). The fake host gained `slow-start:<ms>` and `hang-after-ready`; new test `a_host_still_starting_is_not_taken_for_a_hung_one` (1.5 s start with an 800 ms ping answer limit) stays shown, and fails with "the preview host stopped responding" when the start-up gate is removed, reproducing the CI failure. A host that never shows a page and one that stops after its first page are each tested. 13 preview tests pass. [Preview host](../architecture/preview-host.md) updated. |
| macOS `the_languages_page_lists_file_associations` | egui numbers unnamed widgets in drawing order. On the Languages page the installations list is drawn above Open Settings File, so when discovery finishes (or an override or error appears) the button is renumbered. The test presses the button through its accessibility action, which egui delivers to the widget id it had in the previous frame; if the list changed in between, the press reached no widget and the dialog never closed. The macOS runner discovers many toolchains slowly, and the failing run's wait reported no notice, which is consistent with a lost press rather than a slow open. A screen reader user would lose a press the same way. | Every list on the page whose length can change while it shows (error line, installations, overrides, associations) is drawn in its own id scope, so the buttons after it keep their identity. New test `page_buttons_keep_their_identity_while_lists_above_change` renders the page, changes the installations and overrides, and checks that Open Settings File and Choose Executable keep their accessibility ids; without the scopes it fails (both ids change). Full desktop suite: 267 passed. |


#### macOS and WebView verification after the corrections {#p4-022-macos}

Extended run [51255462932](https://github.com/rowan-smith/sorite/actions/runs/51255462932) on f2d00bf, with real tools on every system and dev builds.

| Item | Result |
|---|---|
| macOS Rust | Passed (Rust (macos-latest), 28 min). |
| macOS settings dialog | Passed in Native workflows (macos-latest), the job that failed before the correction. |
| macOS real tools | Passed: java, langs, javascript, cpp, tests-debug; preview host (macOS) passed. |
| ARM64 WebView dev build | Built for the first time: WebView dev build (aarch64-apple-darwin) passed. |
| Native dev builds | x86_64-apple-darwin passed; aarch64-apple-darwin recorded below. |
| WebView candidate (macOS) and WebView dev build (x86_64-apple-darwin) | **Not run.** GitHub cancelled both after about 40 minutes queued: "The job was not acquired by Runner of type hosted even after multiple attempts" (macOS capacity). Re-run on the same run (attempt 2): WebView dev build (x86_64-apple-darwin) **passed** (finished 06:57 Z); WebView candidate (macOS) **passed** (finished 07:02 Z). Every macOS item the acceptance listed has now passed on this run. |
| Windows and Linux | Every job passed, including the Windows declared-adapters suite and the Windows and Linux WebView dev builds. |

Two reliability findings from the ADR 0108 Stage 1 trial (its own thread, "Trial Microsoft's Roslyn language server") belong to this list:

- **Initialize timeout (fixed).** The language-server manager sent `initialize` with the 10 s request timeout, so a server that answered later was dropped and then reported failed at the 60 s start limit. The trial's fix (initialize waits for the start limit, with a regression test in `lsp_lifecycle.rs`) is taken here as its own commit. It may explain some Windows csharp-ls start timeouts; that has not been shown on Windows.
- **First Find References on a widely used type (open).** In Newtonsoft.Json the first Find References on a widely used type takes about 30 s with both csharp-ls and the Roslyn server, above the 10 s request timeout, so the first search fails and a repeat succeeds. Not fixed; recorded in the [limitations](./limitations.md). Raising the timeout is not the fix; progress-aware waiting for person-asked searches is the follow-up.

### Architectural requirements from the acceptance {#p4-022-architecture}

| Requirement | Where it stands |
|---|---|
| Distinguish selected, requested, applied and verified server build contexts | Done ([ADR 0110 addendum](../adr/0110-build-selection-reaches-language-servers.md#addendum-selected-requested-applied-and-verified-2026-12-23)). `SemanticContext.states` holds one `ContextState` per selection. *Applied* now also needs the running process to have been started from the launch: applying the selection to the service's launch configuration must change nothing (provider selections are documented as idempotent). *Verified* needs server evidence; no server reports its build context, so nothing is verified yet (carried). Notes name the lowest state reached, and code changes still refuse below *applied*. The native build-context picker reports where a choice reached. Tests: `build_context` `a_selected_configuration_restarts_only_its_own_projects_server` covers selected, requested (a compile database written after the selection, server not restarted) and applied. The real-server tests `cpp_real` `clangd_follows_the_selected_configuration` and `rust_real` `rust_analyzer_follows_the_selected_feature_variant` pass locally with the stricter rule. |
| Stale-generation protection, cancellation, refusal of unsafe semantic operations without the required context | Unchanged and still tested (`semantics` `semantic_refactorings_refuse_an_unapplied_selection` and the P4-013 suites). The refusal now also covers the window in which the server still runs its earlier launch. |
| Lazy, bounded framework analysis on the language-independent contract; future compiler-backed facts without duplicate indexes or repeated syntax scans | The contract and core are unchanged (lazy, one cancellable scan, bounded). The binding rules for the first compiler-backed source are in the [ADR 0109 addendum](../adr/0109-framework-module-contract.md#addendum-consuming-compiler-backed-facts-owner-acceptance-2026-12-23): one report, a pair a compiler source covers is not read by convention, no syntax pass for compiler facts, links resolved once, the same bounds and generations. Recorded honestly: today's convention scan reads declarations for its own links (bounded) instead of using the symbol index; moving it is the next step named there. |
| Convention labels and framework limits | Unchanged: every fact and finding still carries its basis, and the P4-020 to P4-022 limits stand. |
## P4-023: Advanced editor capabilities {#p4-023}

The native editor now toggles comments with each language's own tokens, grows and shrinks the selection by syntax, folds comments, imports and regions and keeps folds per file, compares ignoring whitespace or against the clipboard, detects indentation from the file, keeps large files editable with stated reductions, offers template sets, provider postfix completion and templates in the completion list at once, decodes string literals for embedded SQL and regular expressions in JavaScript, TypeScript, Java, C# and C++, shows embedded symbols in the outline, and has an optional minimap and a toolbar the person chooses. Commits: a656217, 9d4decf, 3c88068, 9f13da0, aade72a, 41a71e4, e7290ae, 0dd8a7f, 1f6c5cd, 0e8d27a, 2314dcc, e835422, 5bf5682, f286570 and this close-out.

### Changed files {#p4-023-files}

- Text model: `crates/ide-text/src/editing.rs` (`detect_indent`), `document.rs` (`LARGE_DOCUMENT_BYTES`, `LARGE_DOCUMENT_LINES`, `is_large_document`).
- Core: `documents.rs` (`detected_indent`, `is_large`), `session.rs`, `semantics.rs` (indentation order, large-file refusal, progressive template completion), `structural_selection.rs` (new), `templates.rs` (template sets), `analysis/embedded.rs` (`EmbeddedSymbol`, `embedded_outline`, inward display ranges), `vcs_diff.rs` (ignore whitespace, clipboard), `workspace_session.rs` (folds per tab), `config.rs` (`editor.detect_indentation`, `editor.minimap`, fold settings, `WorkbenchLayout.toolbar`), `settings_catalogue.rs`, `commands.rs`, `command_handlers.rs`, `keybindings.rs`, `toolchains.rs` (`SemanticStatus::LargeDocument`).
- Language layer: `crates/ide-language-api/src/embedded.rs` (`quoted` decoding and encoding rules), `crates/ide-languages/src/syntax.rs` and `syntax_service.rs` (fold kinds, enclosing nodes), `language.rs` (declared comment tokens), `lsp/semantic.rs` and `manager.rs` (selection ranges), `bin/fake_lsp/semantic.rs`.
- Language extensions: new `literals.rs` in `extensions/languages/{javascript,java,dotnet,cpp}/src/`, their `lib.rs` and `extension.toml` (`literals` providers, comment tokens).
- VCS: `crates/ide-vcs/src/merge.rs` (`unresolved_lines` counts base and separator lines), `diff.rs` (whitespace-insensitive comparison).
- Editor view: `crates/ide-editor-view/src/comments.rs` (new), `view.rs`.
- Workbench model: `folding.rs` (kinds, large files), `semantics.rs` (`with_embedded`), `toolbar.rs` (`custom`), `shell.rs`, `app_menu.rs`, `keymap.rs`, `diff.rs`, `navigation.rs`, `session.rs`, `status.rs`.
- Native app: `minimap.rs` (new), `editor_host.rs`, `toolbar_ui.rs`, `app.rs`, `diff_ui.rs`, `shell_ui.rs`, `session_ui.rs`, `navigation_ui.rs`, tests and scene snapshots (`vcs-*-merge`, `vcs-*-diff`).
- WebView session host: `vcs_diff.rs`, `workbench.rs` (keeps native toolbar items), status mapping.
- Docs and data: `guides/editor.md` (comments, structural selection, folding, indentation, large files, templates in completion, template sets, postfix, minimap), `guides/toolbar.md`, `guides/version-control.md`, `guides/keyboard.md`, `architecture/language-analysers.md`, reference commands and settings, unified UI inventory, the syntax cells of five language matrices, `limitations.md`, schema `sorite-settings.json` and `sorite-extension.json`.

### Decisions {#p4-023-decisions}

- **Indentation order:** EditorConfig, then `[language.*]`, then what the file shows, then `[editor]`. A file's own indentation beats a global preference; `editor.detect_indentation = false` turns detection off. Detection reads at most 10,000 lines.
- **Large files keep editing.** Over 8 MiB or 200,000 lines the server is not given the file and indented blocks do not fold; the status item says why. The thresholds are chosen, not measured; the existing 1 MiB syntax and 64 MiB open limits stay.
- **Postfix completion is the provider's.** rust-analyzer offers it; Sorite adds no postfix rules of its own.
- **Progressive completion (adaptive hybrid intelligence, fast path).** Live templates are in the list as soon as it opens while the server works, labelled *Template*; server items are added above them when they arrive, the selected item stays selected, and a template expands through the same path as **Tab**. No new analysis, nothing runs while completion is closed.
- **Literal codecs refuse what they cannot round-trip.** C# UTF-8 and interpolated raw literals and C++ adjacent literals are not decoded, so no region is offered there; Java text blocks strip and restore their indentation.
- **Embedded symbols nest under the innermost host symbol** in the structure view, with the embedded language as detail; at most 1,000 per document.
- **Minimap off by default**, drawn from the editor's existing marks; one settings check per frame while off.
- **Toolbar items are command ids**, at most 12, saved with the layout; a command that is gone is removed with a notice, and Reset Layout restores the default.

### Requirement trace {#p4-023-trace}

| Requirement | Evidence |
|---|---|
| Structural selection, provider ranges where offered | `session` `expand_selection_follows_the_syntax_tree_and_shrink_retraces_it`, `expand_selection_takes_the_servers_smaller_step_when_it_offers_one`, `expand_selection_without_any_structure_says_why`; desktop `expand_selection_keys_grow_and_shrink_by_syntax` |
| Comment toggling with declared tokens (amendment) | editor view `comments` tests (3); desktop `comment_keys_toggle_the_languages_own_comments` |
| Live templates with user-defined sets; postfix where offered | `semantics` `template_sets_from_the_configuration_folder`, `templates_show_at_once_and_the_selection_survives_the_servers_answer`; `rust_real` `rust_analyzer_postfix_completion_rewrites_the_receiver` (ignored; passed locally with rust-analyzer 1.97) |
| Signature assistance and inline documentation | Unchanged from Phase 3 012: `semantics` `hover_and_signature_help_follow_the_text` |
| Folding of regions, imports, comments, provider ranges, persisted per document | syntax `folds_find_comment_runs_imports_and_regions`; desktop `comments_imports_and_regions_fold_by_kind`, `folds_are_saved_with_the_tab_and_put_back_where_they_still_fold` |
| Comparison: side-by-side and inline, ignore whitespace, clipboard, local history, any revision | `vcs_diff` `whitespace_can_be_ignored_and_the_clipboard_compared`; desktop `compare_with_clipboard_and_ignore_whitespace`, `local_history_compares_and_restores_through_review`; `vcs.compareWithRevision` (Phase 3 009) |
| Split editor: one document, several views, own selections and scroll, shared undo | workbench `split_views_share_one_history_and_keep_their_own_selections_and_scroll` (property test over random edits, undo and redo in either view) |
| Large-document mode with stated reductions | `session` `large_documents_edit_but_are_not_given_to_the_language_server`; workbench `large_documents_fold_no_indented_blocks`; guide table "Large files" |
| Unicode: graphemes, bidi, combining sequences, width | Existing suites: editor view `combining_marks_and_emoji_sequences_are_one_step`, `long_grapheme_clusters_move_and_delete_as_one`, `a_grapheme_cluster_is_never_cut`, `cjk_and_emoji_fall_back_to_other_fonts`, and the bidi seeds fixed at NF checkpoint C |
| IME composition in every editor input | desktop `ime_preedit_is_inline_and_only_a_commit_reaches_the_document`, `a_cancelled_composition_leaves_no_trace`, `a_composition_replaces_the_selection_when_committed`, `a_composition_with_several_carets_is_drawn_and_committed_at_each` (synthetic events). Physical IME: **not available** |
| Embedded languages: codecs for JavaScript, Java, C#, C++; embedded outlines | `analysis` `annotated_literals_in_javascript_java_csharp_and_cpp_are_checked`; workbench `embedded_symbols_nest_under_the_host_symbol_that_holds_them` |
| Carried defects: "Spaces: 4" on two-space TypeScript; merge marker count | `supporting_files` `indentation_is_detected_from_the_file_below_editorconfig_and_settings`; merge `blocks_are_found_taken_and_checked`; scene snapshots `vcs-*-merge` |
| Minimap (P2): off by default, click and drag scroll, markers from decorations | desktop `the_minimap_is_off_by_default_and_scrolls_when_on`; minimap unit test |
| Customisable toolbar (P2): add, remove, reorder, reset, removed commands dropped with a notice, keyboard and screen-reader access | desktop `the_toolbar_takes_the_persons_commands_and_reset_restores_it`; workbench `toolbar::custom` test |
| One command path | New commands in the core registry or `SHELL_COMMANDS`; `commands`, `ui_inventory` and reference checks |

### Unified UI {#p4-023-unified-ui}

Place: editor workspace (U8). Structural selection, comment and fold commands are in the Edit and View menus and the keymap; folds and the minimap use the editor's existing gutter and decoration colours; templates use the completion popup; the toolbar editor is a modal dialog built from the shared list, button and text-field components with accessible names; embedded symbols reuse the structure view. Native only; the WebView session host keeps the native toolbar items when it saves the layout.

### Validation {#p4-023-validation}

Development VM (Linux x86_64, 4 cores), Rust 1.97.0, 2026-12-23. Build environment `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only CARGO_PROFILE_TEST_DEBUG=line-tables-only`.

- `cargo test -p ide-core --features testing` in five batches: all 125 test binaries pass (after the template-set change; the later literal codec, outline and completion changes re-ran `analysis`, `semantics`, `session`, `supporting_files`, `settings_catalogue`, `commands`, `access`, `vcs_merge`: all pass).
- `cargo test -p ide-workbench`, `-p ide-text`, `-p ide-vcs`, `-p ide-language-api`, `-p ide-languages`, `-p ide-editor-view`, the six language extension crates: pass.
- `cargo test -p sorite-desktop --bin sorite`: the full run passed except the known-flaky `change_requests` merge test and `show_frameworks`, which passed on re-run; the minimap, toolbar, fold, comment, comparison and token tests pass.
- `cargo test` in `apps/desktop-web/session-host`: pass.
- `cargo clippy -D warnings` and `cargo fmt --check` for the changed crates: clean.
- `python3 tools/docs/reference.py --check`, `python3 tools/docs/language_matrix.py --check` (6 languages, 120 cells): ok.
- Not run here: the WebView workbench (not touched beyond the session host), Windows and macOS (CI on the next shared run), the docs site build.

### Limits and carried items {#p4-023-limits}

- **Physical IME: not available.** Composition is tested with synthetic events; per-platform evidence with a real input method stays with FINAL-000.
- **Typing budget not re-measured in this package.** No change touches the per-keystroke path except a settings check for the minimap; the 2.5H and P4-001 typing figures are re-measured with the native kit at the 023–027 checkpoint, as its README asks.
- **Minimap cost while off** is one settings check per frame, not measured separately (same checkpoint run).
- **Embedded languages:** recognition only through annotations (semantic API recognition and `+` concatenation need P4-002 facts); C++ adjacent literals and C# UTF-8 and interpolated raw strings not decoded; dialect regex engines and authoritative matching (D-6 phase 2); aggregate workspace resource and lifecycle verification (P4H-010).
- **Progressive completion** covers templates; ranking from indexes and learned history stays with P4H-004 and P4H-009.
- **Template sets** are read once per session; editing a set needs a restart.
- **Large-file thresholds** are chosen, not measured on reference hardware.

## P4-024: Testing maturity: persistent discovery, history and affected tests {#p4-024}

Tests and results now survive a restart, and the next scan reads only test files that changed. Results keep their duration and a stamp of the code they ran on. A test is marked flaky only when it passed and failed on the same stamp. Coverage totals form a history. **Find Affected Tests** suggests tests for changed files, each with its basis, and continuous testing runs that suggestion by default. Everything is in the one shared test explorer: providers still contribute only discovery and runs.

### Changed files {#p4-024-files}

- Core: `crates/ide-core/src/test_explorer.rs` (restore, incremental scan reuse, records with durations and run ids, code-stamp jobs, persistence, `record_coverage`, `clear_history`, affected-tests requests and runs, continuous testing on affected tests, `tests.continuous_selection` and `tests.history_days`), new `test_explorer/store.rs` (store format, retention, writer thread, code stamps, `flaky_of`) and `test_explorer/impact.rs` (affected tests on a worker), `coverage.rs` (coverage runs recorded in the history), `commands.rs` and `command_handlers.rs` (`test.findAffected`, `test.runAffected`, `test.clearHistory`), `settings_catalogue.rs`.
- Workbench model: `crates/ide-workbench/src/model/tests_view.rs` (flaky, history, affected and coverage-history texts; the answer and the history in the view).
- Native app: `apps/desktop/src/tests_ui.rs` (Find Affected Tests and Run Affected Tests, the answer with bases, a test's History and flaky evidence, Coverage History).
- Tests: `crates/ide-core/tests/test_history.rs` (new), `affected_tests_corpus.rs` (new, ignored measurement), `tests_support/mod.rs` (`open_ide`, `Fixture::restart`), `test_explorer.rs` (continuous test now chooses `all` explicitly for its source-file case), fixtures (`commands.txt`, `access-classes.txt`), `subsystems.rs` (the new files are checked), `apps/desktop/src/test_explorer_tests.rs`, `tools/ci/test-tiers.toml`.
- Schema and docs: `sorite-settings.json`, `guides/testing.md` (history and flaky tests, affected tests, continuous testing), reference commands and settings, unified UI inventory, `limitations.md`.

### Decisions {#p4-024-decisions}

- **One file per project in the cache folder**, owner-only on Unix, written on a writer thread that keeps only the newest content per file. It holds the index (items, test-file size and time, contexts), up to 50 results per test, the last failure message and up to 20 coverage totals. Nothing in it grants anything, and a foreign, oversized or older-format file is ignored. Retention is `tests.history_days` (30, `0` keeps none). Results restored from it are marked *from an earlier session* and stale.
- **Incremental scan.** A test file whose size, modification time and provider context match the saved ones keeps its items unread. A file rescanned from unsaved text loses its saved time, so the next scan reads it.
- **Code stamps, not guesses.** Each run stamps the project's source and build files (names, sizes, times; known extensions and manifest names; outputs, caches and hidden folders excluded) on a worker when it starts and when it ends. Its results keep a stamp only if the two match and the listing was not cut short. `flaky_of` counts pass/fail switches among results on one stamp. Skipped and unknown results are no evidence.
- **Affected tests by trust:** test changed, build file changed (project graph, dependents included), names the change (declared names and module name, matched as whole words, plus one step through source files that mention them), named after the change. Per-test coverage would come first, but no provider records it. A mention picks the nearest test above it, and a mention above all tests picks the file. Bounds: 500 changes, 5,000 tests, 200 names per file, 4,000 per change, 64 MiB read, 20,000 source files per project.
- **One graph step** (`MAX_HOPS = 1`). The Flask measurement below showed the trade-off: names alone miss many failing tests, and one step misses none.
- **Continuous testing on affected tests** by default (`tests.continuous_selection = "affected"`; `"all"` keeps the earlier behaviour). Nothing runs when nothing is found, and the status says so. Continuous testing itself stays off by default.

### Requirement trace {#p4-024-trace}

| Requirement | Evidence |
|---|---|
| Persisted discovery, incremental rediscovery, nothing run in restricted folders | `test_history` `the_index_and_results_survive_a_restart_and_unchanged_files_are_not_read` (3 reused unread, 1 read after a change); static discovery needs no trust (existing `test_explorer` test `static_discovery_marks_and_filters_need_no_trust_and_runs_do`) |
| Bounded history with durations | store unit test `retention_drops_old_results_and_keeps_the_bounds`; `no_results_are_kept_with_a_history_of_zero_days` |
| Flaky indicator only from pass/fail flips on unchanged code, shown with its evidence | `flaky_marks_need_a_pass_and_a_fail_on_the_same_code` (regression on changed code not flaky); unit tests `flaky_needs_a_flip_on_the_same_code`, `stamps_follow_source_files_not_outputs`; workbench `flaky_text`, `history_lines` |
| Coverage history and comparison; overlays | `coverage_totals_are_kept_across_sessions`; comparison and overlays unchanged from Phase 3 027 (`coverage` tests) |
| Test and source navigation both ways | Unchanged from P4-012: `language.goToTestOrSource` (`related` tests), gutter marks and Go to Test |
| Affected tests with basis, never presented as complete | impact unit test `bases_follow_the_change`; `affected_tests_name_their_basis_and_continuous_testing_runs_them`; desktop `the_tests_window_shows_affected_tests_with_their_basis` (summary says "Not a complete list") |
| Configurable continuous testing on the affected set | same core test (2 affected tests run); `continuous_testing_runs_the_changed_test_file_or_everything` with `all` |
| History and coverage private, with retention controls | owner-only writes on Unix (`store.rs` `write_private`), `tests.history_days`, `test.clearHistory` |
| One shared implementation; providers contribute discovery | No provider contract change; `subsystems` checks the new files |
| Miss rate measured on the corpus | Below |

### Measurement {#p4-024-measurement}

`SORITE_AFFECTED_CORPUS=~/.cache/sorite-corpus/python-medium SORITE_AFFECTED_PYTHON=<venv> SORITE_AFFECTED_SOURCES=src/flask cargo test -p ide-core --features testing --test affected_tests_corpus -- --ignored --nocapture`. Development VM (Linux x86_64, 4 cores), 2026-12-23. Flask at `49943b5`, pytest 9.2.0, 391 tests found statically, 2 failing before any change.

Fault injection: in each of the 18 modules of `src/flask`, up to 3 functions (evenly spread) start with `raise RuntimeError`. That gives 40 mutants; 36 make at least one test fail. A failing test is missed when no suggested test or suite covers it.

| Reference graph steps | Mutants with a failing test suggested | Failing tests missed | Tests suggested per mutant |
|---|---|---|---|
| 0 (names in the changed file only) | 33 of 36 | 981 of 1,589 (61.7%) | 103 of 391 (26%) |
| **1 (shipped)** | **36 of 36** | **0 of 1,589 (0%)** | **382 of 391 (98%)** |
| 2 | 36 of 36 | 0 of 1,589 (0%) | 391 of 391 (100%) |

Flask's modules all use one another (`app.py` names nearly every module), so one step reaches almost the whole suite, which is what the failures show too. A less coupled project would get a smaller selection; that is not measured here. Misses with names alone come from functions every request passes through (`get_debug_flag`, `request`, `blueprints`), which tests never name. The measurement takes about 95 s; it is advisory and has no gate. Only Python was measured. The other ecosystems share the implementation (no language code), but their miss rates are unmeasured.

### Unified UI {#p4-024-unified-ui}

Place: the Tests tool window (U14). **Find Affected Tests** and **Run Affected Tests** sit under the continuous-testing switch, and the answer is a collapsible list with each test's basis and reason. A selected test shows its flaky evidence in the warning colour and a collapsible **History**. **Coverage History** sits in the coverage section. All of it uses the shared buttons, labels and collapsing headers, and every control has an accessible name (`assert_every_control_named`). The three commands are in the palette through the one command path. Native only.

### Validation {#p4-024-validation}

- `cargo test -p ide-core --features testing --lib --test test_explorer --test test_history --test coverage --test commands --test access --test subsystems --test settings_catalogue --test proposals --test foundations`: all pass (lib 264).
- `cargo test -p ide-workbench`: pass. `cargo test -p sorite-desktop --bin sorite`: 276 passed, 8 ignored.
- `cargo check` of `apps/desktop-web/session-host`: clean.
- `cargo clippy -p ide-core -p ide-workbench -p sorite-desktop --features ide-core/testing --tests -D warnings`, `cargo fmt --all --check`: clean.
- `tools/docs/reference.py --check`; `UPDATE_UI_INVENTORY=1 cargo test -p ide-workbench --test ui_inventory`: ok.
- Not run here: the real-toolchain test suites (`tests_real`; the providers did not change), Windows and macOS (next shared CI run), the docs site build. The full ide-core suite was not rerun after this package; the affected binaries above were.

### Limits and carried items {#p4-024-limits}

- **No per-test coverage.** No tests provider records which test covered which line, so the most trusted basis is not available. The contract has no such capability yet; adding it is a provider change for a later package.
- **Names, not resolution.** Affected tests come from matched words, not symbols resolved by a language server. A test reached through configuration, reflection, fixtures in data files or a re-exported alias can be missed.
- **Miss rate measured on one Python project.** Miss rates for the other five ecosystems are not measured.
- **Code stamps** cover files with known source and build extensions only. A change in another file the tests read (data, templates) leaves the stamp equal and could make a real regression look flaky. A listing cut by the snapshot bounds gives no stamp, so there is no flaky mark.
- **The writers review fixture** (`tests/fixtures/writers.txt`) scans top-level core modules only. The new `test_explorer/store.rs` writes only its cache files, and it is described here and in the module documentation.
- **Restored results** are shown stale until a run; their details (other than the failure message) and durations of results beyond the newest are kept only as numbers.

## P4-025: Profiling maturity: allocations, runtime timeline, kept profiles {#p4-025}

Profile configurations can now measure allocations as well as CPU time, each with its runtime's own tool. Flight Recorder GC pauses and lock waits form a timeline, captures that name threads show each thread's share, and hotspots link to their source, their file's tests and its history. Comparisons refuse profiles that count different things and note the remaining differences. A profile can be kept by name between sessions.

### Changed files {#p4-025-files}

- Capture readers (`crates/ide-profiling`): `lib.rs` (threads, timeline and their bounds in the shared model, Massif detection), `jfr.rs` (allocation samples as bytes with the allocated class as innermost frame, GC pauses, lock waits, thread names), new `massif.rs`, `speedscope.rs` (byte profiles; profiles in another unit left out, as memray's counts are), `perf.rs` (threads from `comm tid`), `tests/captures.rs`.
- Contract 3.23 (`crates/ide-language-api/src/profiling.rs`, `provider.rs`): `ProfileKind` on `ProfileRequest`, `CaptureFormat::{V8HeapProfile, Massif}`, `ProfileConversion::output`, shared `massif_plan`.
- Providers: JavaScript `--heap-prof`; Java allocation events and the timeline events for both kinds; Python memray, plus the project's `.venv` now used as for its dependencies (it was ignored unless an interpreter was selected); Rust and C++ through `massif_plan`; .NET refuses allocations with the reason.
- Core (`crates/ide-core/src/profiling.rs`, new `profiling/kept.rs`, `runconfig.rs`, `config.rs`, `settings_catalogue.rs`): `profile_kind` in profile configurations, conversions to a file, converted captures kept readable, `keep_profile`, `rename_kept_profile`, `restore_kept_profiles`, `open_kept_profile`, `profile_comparison_notes`, allocation-format refusal in `compare_profiles`, `ProfileState::Stored`, `ProfileSource::Kept`, `[profiling] kept_days`.
- Workbench and native app: `model/profiler.rs` and `apps/desktop/src/profiler_ui.rs` (Threads and Timeline tab, Keep and Rename, hotspot menu, comparison notes, byte figures), `model/run_configs.rs` and `run_configs_ui.rs` (the **Measure** field).
- Tests: `ide-core/tests/profiling.rs` (two new tests and a kept converted profile), `profiling_real.rs` (four real allocation captures), `apps/desktop/src/profiler_tests.rs`, unit tests in `jfr.rs`, `massif.rs`, `kept.rs`, provider tests.
- Docs: `guides/profiling-and-resources.md`, `architecture/profiling.md`, reference settings, the six language matrices (profiling cells), `limitations.md`.

### Decisions {#p4-025-decisions}

- **One profile model.** Allocation profiles reuse the shared tree with byte weights (Phase 3 037), so hotspots, flame graph, comparison and source links need nothing new. Threads and the timeline are optional parts of the same model, bounded at 1,024 threads and 10,000 events with the rest counted.
- **What the bytes mean differs per tool** (Node: sampled allocations live at exit; Java: sampled allocations; Massif: the heap at its largest snapshot; memray: peak heap). Allocation profiles of different formats are therefore refused for comparison, not only CPU against bytes. Other differences (profiler, configuration, an incomplete profile) are shown as notes, not refusals.
- **Massif with every snapshot detailed** (`--detailed-freq=1`): by default only every tenth snapshot keeps its tree, which made the known 10,000,000 bytes read as 9,900,000 in the real test. Massif's runtime cost is disclosed in the guide.
- **memray writes its conversion to a file**, so the contract gained `ProfileConversion::output` rather than piping through a shell.
- **Kept only when asked.** Unkept profiles keep the Phase 3 rule (deleted with the session). A kept profile copies its readable capture and the provider's frame locations, so it opens in a later session without the provider or its tools. It is listed when the Profiler is first shown and read only when selected. Retention: `profiling.kept_days` (30) and at most 32.
- **Links** reuse existing services: tests through affected tests for the frame's file (P4-024, with bases), history through the version-control history view. No new index.
- **Not added:** heap snapshots with retained sizes, .NET allocation and GC events, `dotnet-counters`, `heaptrack`, live counters. Each needs its own reader or runtime attachment. They are carried (below), not claimed.

### Requirement trace {#p4-025-trace}

| Requirement | Evidence |
|---|---|
| Allocation profiling where the tools support it, from a run configuration | `profiling_real`: `a_node_heap_profile_finds_the_known_allocations_at_their_line`, `flight_recorder_allocations_name_the_allocating_method_and_keep_gc_pauses`, `massif_finds_the_known_native_allocations_at_their_line` (exactly 10,000,000 bytes), `memray_finds_the_known_python_allocations_at_their_line`; provider unit tests; .NET refusal in `dotnet` plan |
| JVM GC and allocations from Flight Recorder | Same Java test (GC pauses on the timeline); `captures` `flight_recorder_allocations_read_as_bytes_with_classes_threads_and_a_timeline` |
| Thread and contention views | JFR lock waits with stacks (same capture test); per-thread shares from JFR, perf (`perf_samples_name_their_threads`) and speedscope profiles |
| Comparison with compatible-metadata checks | `allocation_profiles_compare_only_within_one_format_and_differences_are_noted`; CPU against bytes refused (Phase 3 test kept) |
| Persistent, named sessions with retention and deletion | `a_kept_profile_survives_a_restart_and_deleting_it_deletes_its_copy`; kept converted profile with provider locations in `a_capture_is_converted_by_its_providers_tool_and_frames_are_located_only_in_the_project`; `kept.rs` unit test (owner-only modes, expiry, bound of 32, foreign folders skipped) |
| Links from hotspots to source, tests and history | Hotspot menu in `profiler_ui.rs` (Open Source, Find Tests for This File, Show File History); source links tested since Phase 3 031 |
| Malformed and huge captures | `massif.rs` `broken_and_empty_files_are_refused`; `a_huge_timeline_is_bounded_and_counted`; capture size bound unchanged (128 MiB) |
| No profiler without an explicit action; nothing while hidden | Unchanged run path; kept profiles are listed only when the Profiler is shown (`follow_profiler`) and read only when selected |
| Captures local, never sent | Kept copies in owner-only folders under the cache; no new export path |
| Matrices list each runtime's profile kinds with evidence | Profiling cells of the six language matrices |

### Measurements {#p4-025-measurement}

No performance measurement was taken beyond the tests. The four real allocation tests ran in 2.3 s together on the development VM (Linux x86_64, 4 cores; Node 22.23.5, OpenJDK 21.0.13 `jfr`, Valgrind 3.22 with gcc, memray 1.21.0 on Python 3.13), debug build. Massif slows the program it runs; its overhead on a real workload is not measured.

### Unified UI {#p4-025-unified-ui}

Place: the Profiler (bottom dock, U14). New: the **Threads and Timeline** tab next to Flame Graph, **Keep…** and **Rename…** with an inline name field in the profile list, a hotspot context menu, comparison notes in the warning colour, and byte figures in the summary. The configuration form gains **Measure** (CPU time or Allocations) for profile configurations. Shared buttons, labels, links and selects only, and every control is named (`assert_every_control_named` in `the_profiler_window_shows_threads_the_timeline_and_keeps_a_profile`). No new commands. Native only.

### Validation {#p4-025-validation}

- `cargo test -p ide-profiling`: pass (lib 4, captures 20).
- `cargo test -p ide-core --features testing --lib --test profiling --test settings_catalogue --test run_configs --test subsystems --test foundations --test commands`: pass.
- `cargo test -p ide-core --features testing --test profiling_real -- --ignored --test-threads=1` for the Node, TypeScript, Java and allocation tests (with `SORITE_MEMRAY_PYTHON=<venv with memray>`): pass. Not run here: the .NET (no dotnet-trace on the VM), py-spy (not installed) and perf (VM kernel refuses) slices.
- Provider unit tests (`profiling` filter) in the six language crates and `ide-language-api`: pass.
- `cargo test -p ide-workbench`; `cargo test -p sorite-desktop --bin sorite profiler`: pass. `cargo check` of the session host: clean.
- `cargo clippy … -D warnings`, `cargo fmt --all --check`, `tools/docs/reference.py --check`, `tools/docs/language_matrix.py --check`: clean.
- Not run: Windows and macOS (next shared CI run), the docs site build.

### Limits and carried items {#p4-025-limits}

- **.NET:** allocation profiles, GC events (`dotnet-trace` GC providers), `dotnet-counters` and `dotnet-gcdump` are not available; an allocation configuration for .NET is refused with the reason. Carried from the Phase 3 037 deferral list (items 3 and 4).
- **Heap retention** (V8 `.heapsnapshot`, Java `hprof`, `.gcdump`: dominators and paths to roots) is not read. Carried (item 4).
- **Native:** only Massif, on Linux; `heaptrack` is not read, and macOS and Windows report allocation profiles as unavailable. Carried (item 5, partly delivered).
- **Live runtime counters** (item 7) are not sampled; the Resources window still shows per-process CPU, memory and threads.
- **Thread timeline:** threads are shares, not a per-thread time axis; only Flight Recorder records GC pauses and lock waits. Formats without threads say so.
- **Node heap profiles** hold only allocations still live at exit, so a program that frees what it allocated shows little.
- **Kept profiles** on Windows rely on the cache folder being in the person's own profile (no ACL is set).

## P4-026: Debugging maturity: tracepoints, module launch, endpoint attach {#p4-026}

Logpoints now count their hits and keep their latest messages (tracepoints) when the debugger names the line that wrote them. Python run and debug configurations start a module by name (`python -m`). An Attach configuration can name a loopback endpoint where a program listens for a debugger, with a security notice, owner checks and confirmation for endpoints from shared files. Call-stack frames say when their source is a dependency, generated, outside the workspace or served by the debugger. The rest of the package is carried with reasons (below): most of it needs debug adapters that are not available (java-debug with the token handshake, js-debug) or runtime features none of the available adapters offers.

### Changed files {#p4-026-files}

- `crates/ide-debug`: `session.rs` (`Breakpoint::hits`, `Breakpoint::trace`, `TRACE_KEPT` 50, attribution of located `output` events), `bin/fake_dap.rs` (logpoint output names its source and line), `connection.rs` (`listener_owners` from `/proc/net/tcp{,6}`).
- Contract 3.24 and 3.26 (`crates/ide-language-api/src/provider.rs`): `DebugRequest::Module`, `DebugRequest::Connect`, `AdapterTransport::Endpoint`, `module_refused`, `connect_refused`, `valid_module`; `check_attach_options` covers endpoints. 3.25 is ADR 0108 stage 1's.
- Providers: Python (module launch with debugpy's `module` and the `module:<name>` task; endpoint attach straight to debugpy's `--listen` adapter); Rust, C and C++, .NET, Java and JavaScript refuse both with a reason.
- Core: `attach.rs` (`parse_endpoint`, `check_endpoint`), `debug.rs` (`debug_module_options`, `debug_module_with`, `debug_attach_endpoint`; module and endpoint requests in `start_debugging_masked`, the endpoint checked again there), `tasks.rs` (`debug_launch_plan_for_module`, `debug_endpoint_plan`), `runconfig.rs` (`module`, `endpoint` and their checks), `run_sessions.rs` (module task, module and endpoint starts, preview text and notice, `confirm_attach_endpoint`, `ENDPOINT_NOTICE`), `run_configs.rs` (confirmed endpoints), `agent_debug.rs` (module configurations refused for agents).
- Workbench and native app: `model/debug.rs` (tracepoint status and rows, frame source labels), `model/run_configs.rs` and `run_configs_ui.rs` (**Module** and **Or endpoint** fields, **Allow Attaching to …** in the Debug preview), `debug_ui.rs` (tracepoint messages under the row).
- Tests: `ide-core/tests/breakpoints.rs`, `run_configs_providers.rs` (module refusals; endpoint confirmation and refusals), `debug_real.rs` (two real debugpy tests), `ide-workbench/tests/debugger.rs` (two tests), unit tests in `attach.rs`, `connection.rs` and the Python provider.
- Docs: `guides/debugging.md`, `architecture/debugging.md`, `architecture/run-configurations.md`, the Python language matrix, `limitations.md`.

### Decisions {#p4-026-decisions}

- **Tracepoints from located output only.** DAP has no logpoint-hit event. A hit is counted only when an `output` event names the source and line of a logpoint, so nothing is guessed from message text. debugpy 1.8.23 writes logpoint output as plain `stdout` without a location (checked in its pydevd source), so Python logpoints show no count. That is reported, not worked around.
- **Module launch is its own request** (`DebugRequest::Module`) rather than a program path, so a provider that does not know it refuses it instead of starting something else. Only dotted names reach `-m`, checked in the run configuration, the core and the provider (`-c`, paths and spaces are refused).
- **Endpoints on loopback only.** The queue asks for an explicit, user-configured endpoint verified against a loopback target. ADR 0066's loopback rule covers adapter listeners, and reaching other computers falls under the remote-development boundary the owner kept on 2026-12-23. So only `127.0.0.1` and `localhost` are accepted, and the owner was asked whether other hosts should wait for that gate (decision card in this thread). IPv6 loopback is refused because the debugger connects over IPv4.
- **Endpoint checks, three times.** When saved (syntax and host), when planned, and when the session starts, whoever made the plan: nothing on the port may listen beyond loopback, and on Linux every listener must belong to the person. Elsewhere the owner cannot be read, and the preview says so.
- **Confirmation for shared files only.** An endpoint written in a shared (workspace) file is used only after the person confirms that exact endpoint for this session; the person's own private configurations need none. A changed endpoint needs confirming again.
- **debugpy `--listen` is an adapter.** The program's debugpy runs its own adapter at the endpoint, so `AdapterTransport::Endpoint` connects there and starts nothing. Running a second adapter with `connect` (the first attempt) never completed the handshake.
- **Agents.** Tracepoints are part of the person's breakpoints. Module launches and endpoint attach have no ADR 0077 class, so agent sessions refuse configurations that use them, and endpoints are person-only in the core too. The person's debugging is unchanged.
- **Source labels reuse `source_origin`** (P4-012), so frames, search results and editors label dependency and generated sources the same way. Async boundaries were already shown as labels (019).

### Requirement trace {#p4-026-trace}

| Requirement | Evidence |
|---|---|
| Tracepoints and richer logpoints | `breakpoints.rs::a_logpoint_counts_its_hits_and_keeps_its_latest_messages_as_a_tracepoint`; `debugger.rs::a_logpoint_row_shows_its_hits_and_latest_messages` |
| Remote attach over an explicit, user-configured endpoint with a security notice; never from workspace files without confirmation | `run_configs_providers.rs::an_endpoint_from_a_shared_file_waits_for_confirmation_and_never_leaves_this_computer`; `attach.rs` unit tests `endpoints_name_this_computer_only`, `an_endpoint_must_listen_on_loopback_only`; `connection.rs` owner parsing |
| Remote attach against a local loopback target | `debug_real.rs::debugpy_attaches_to_a_listening_program_and_detaching_leaves_it_running` (attach, stop, inspect, detach; the program finishes by itself) |
| Python module launch for debug and run configurations | `debug_real.rs::debugpy_debugs_and_runs_a_module_by_name` (src layout, breakpoint in an imported module, then Run); `run_configs_providers.rs::a_module_launch_is_refused_by_debuggers_without_one_and_starts_nothing_else`; Python provider unit tests |
| Stepping into dependency, generated and decompiled sources with a label | `debugger.rs::a_frame_in_a_dependency_says_where_its_source_comes_from`; served sources open read-only (019) |
| Thread inspection, async stacks where supported | Delivered in 019 (threads tab, label frames); unchanged |
| Features negotiated per adapter, unsupported hidden with a reason | Module and endpoint refusals per provider; contract checks for providers before 3.24 and 3.26 |
| New debugger features declare agent use | `agent_debug.rs` refuses module configurations; endpoint attach refused for any holder but the person (`start_run_configuration_held`, `debug_attach_endpoint` is person-only) |
| Fake adapter for every capability | Fake adapter covers tracepoints and refusals; module launch and endpoint attach need a real adapter, so they are real debugpy tests |

### Measurements {#p4-026-measurements}

Development VM, Linux x86_64, Python 3.13, debugpy 1.8.23, debug build. Tracepoint attribution is one map lookup per `output` event that names a location (a canonical-path comparison only when the adapter spells the path differently); there is nothing to measure separately. The real debugpy tests take 1.9 s (module) and 21 s (endpoint, mostly the program's own 50 ms ticks) and are not timing gates.

### Unified UI {#p4-026-unified-ui}

Everything is in the Debugger workspace of the bottom dock and the Run/Debug Configurations dialog: the Breakpoints tab shows tracepoint counts and messages, the call stack shows source labels, and the configuration form has **Module** and **Or endpoint** fields, with the security notice and **Allow Attaching to …** in its Debug preview. One command path: the same run configurations start Run and Debug.

### Validation {#p4-026-validation}

- `cargo test -p ide-debug`; `cargo test -p ide-core --features testing --test breakpoints --test run_configs --test run_configs_providers` and `--lib attach`; `cargo test -p ide-workbench`; `cargo test -p ide-lang-python` and the other language crates' unit tests; `cargo test -p sorite-desktop` (run configuration and debugger tests): all pass.
- Real: `PATH=<venv with debugpy>:$PATH cargo test -p ide-core --features testing --test debug_real -- --ignored debugpy` (five debugpy tests, including the two new ones): pass on the development VM.
- `cargo clippy --all-targets -- -D warnings` on the changed crates and `cargo fmt --check`: clean. `tools/docs/language_matrix.py --check`: ok.
- Not run: Windows and macOS (no runner used for this package; the endpoint owner check is Linux-only by design), real js-debug, java-debug and netcoredbg sessions (not installed), the docs site build.

### Limits and carried items {#p4-026-carried}

- **Real Java debugging and stepped Java prediction** (owner decision D2): blocked upstream. java-debug 0.53.1 (November 2024) is still the newest release on Maven Central, and it listens on every interface, which stays refused. No reviewed source build or alternative adapter was adopted. Carried to P4-037 (adapter provisioning).
- **Hot reload and hot swap** (.NET Hot Reload, JVM HotSwap, JavaScript live editing): no adapter on the verification machines offers them (debugpy, lldb-dap, GDB), netcoredbg is not installed, and the JVM and JavaScript paths need java-debug and js-debug. Nothing pretends to apply a change. Carried to P4-037.
- **Java and Node.js attach, browser debugging through js-debug, child-process following beyond the existing `startDebugging` children:** need js-debug or java-debug. Carried to P4-037.
- **Visualisers contributed as data:** not built. They must use non-side-effecting inspection only, and debugpy and netcoredbg list values in ways that can run program code; only lldb-dap and GDB qualify today. Placement and design for the owner at the 023–027 checkpoint.
- **Async and Concurrency Inspectors (runtime amendment):** not built; they need adapters that expose tasks and locks (for example .NET parallel tasks). Placement for the owner at the checkpoint.
- **Platform verification of the 019 security checks and the P4-026 endpoint checks on Windows and macOS:** carried to P4-042.
- **Tracepoint counts** need adapters that name the line of logpoint output; debugpy 1.8 does not.
- **Endpoints** are IPv4 loopback only; off-machine endpoints wait for the owner's decision and the remote-development gate.

## P4-027: Predictive debugging extensions {#p4-027}

A prediction now says what it rests on. Each predicted statement lists its inputs as observed (shown by the debugger at this stop), static (written in the source, or reported by the language's analyser) or speculative (worked out from an earlier prediction). The Debug panel shows the predicted state of the variables, the hazards the language's compiler or analyser already reported on the predicted lines (possible null dereferences, exceptions, resource lifecycle), and a suggested breakpoint where prediction stops. When an observed value makes a hazard real (Pyright warns `user.upper()` may be on `None`, and `user` is `None`), the status line says that line may fail, still labelled as the analyser's report. Nothing runs and the debugger is asked nothing.

![Paused on line 4 of a Python file: the status says line 6 may fail (Pyright/reportOptionalMemberAccess) because user is observed as null; Prediction details list the analyser's report, inputs with classes, the predicted state and Set Suggested Breakpoint.](/img/docs/guides/debugging/prediction-hazards-dark.png)

### Changed files {#p4-027-files}

- Contract 3.28 (`crates/ide-language-api/src/predict.rs`, `provider.rs`): `HazardKind`, `PredictionHazard`, `hazard_of`, `LanguageProvider::prediction_hazards` (default none), `observed_evidence` and `parse_observed` (the evidence line format every language now writes through). 3.27 is ADR 0108 stage 2's.
- Providers: hazard tables in the prediction providers of Python (Pyright optional rules), C# (CS8600/8602/8603/8604, CA2000/CA1001/CA2213), JavaScript and TypeScript (2531–2533, 18047–18049), Rust (`unconditional_panic`, `arithmetic_overflow`) and C and C++ (`-Wnull-dereference`, `-Wdivision-by-zero`, `bugprone-use-after-move`). Java has none.
- Core: `prediction_insight.rs` (new: `derive`, input classes, state, hazards on the path with the value that makes them real, suggestion; bounds `MAX_INPUTS` 8, `MAX_STATE` 16, `MAX_HAZARDS` 16, `MAX_CANDIDATES` 64), `prediction.rs` (insight computed on the worker and cached with the result; hazard diagnostics in the context key; `prediction_insight`, `set_suggested_breakpoint`), `semantics.rs` (`hazard_candidates`), `agent_evidence.rs` (inputs, hazards and the suggestion in the Predicted record).
- Workbench and native app: `model/debug.rs` (`InsightParts`, status wording, hazard notes in the editor, `Intent::SetSuggestedBreakpoint`), `debug_ui.rs` (three new groups in **Prediction details** and **Set Suggested Breakpoint**), `docs_screenshots.rs` (scene `guides/debugging/prediction-hazards`).
- Tests: `prediction_insight.rs` unit tests, `predict.rs` contract test, `ide-core/tests/prediction.rs` (fake adapter), `ide-workbench/tests/debugger.rs`, `debug_real.rs` (real debugpy and Pyright forecast; measurement).
- Docs: `architecture/prediction.md` (new section and table), `guides/debugging.md`, the Python language matrix, `limitations.md`.

### Decisions {#p4-027-decisions}

- **Hazards come from the languages' own tools.** Sorite writes no null analysis. A provider declares, as data, which diagnostics are hazards; the host only reads diagnostics a running server already published (an open document's live ones, otherwise the last published). Without a server there are no hazards, and nothing is started or requested for them.
- **A hazard is a forecast only with a value.** An analyser warning on the path is listed as *reported*; it becomes "this line may fail" only when a name in it (or the receiver just before the marked member, as Pyright marks `upper` in `user.upper`) is null at this stop or predicted null. It is never shown as a predicted failure (`PredictEnd` is unchanged).
- **Null locals count even when unused.** The interpreter often stops at a call before reaching the receiver, so the null check also reads the frame's typed locals, not only the evidence the provider used. Found by the real Pyright test.
- **Input classes by token scan.** Names and numbers of the predicted statement's source range are classed by the prediction's own data (evidence, earlier assignments, opaque locals). Language-independent and bounded; it cannot see syntax (a keyword never matches a local, so it is skipped). Recorded as a limit.
- **Suggestion = the first unknown point**, never the line already stopped on. Setting it is the person's own plain breakpoint through the normal breakpoint path; agents get it in evidence and may only set their own unconditional breakpoint within their charter (AG-012 amendment).
- **Diagnostics in the context.** A change in the file's hazard diagnostics starts a new prediction, so a warning that arrives after the stop is not missed; it is the same bounded, cancellable job.

### Requirement trace {#p4-027-trace}

| Requirement | Evidence |
|---|---|
| Exception and null-dereference prediction from observed values plus provider static facts | `debug_real.rs::debugpy_and_pyright_forecast_a_none_dereference_that_the_run_confirms` (the run raises `AttributeError` on the forecast line); `prediction_insight.rs::a_static_null_hazard_on_the_path_names_the_observed_none`; per-language failures from Phase 3 020 unchanged |
| Branch outcome and variable state summaries | `prediction.rs::a_prediction_explains_its_inputs_and_suggests_a_breakpoint_where_it_stops` (state), branches from 020 |
| Resource lifecycle and invalid-state warnings where the provider reports them | C# CA2000/CA1001/CA2213 and clang-tidy use-after-move tables; matching tested in `predict.rs` and `prediction_insight.rs`; no real C# or C++ lifecycle run (limit) |
| Explanation listing inputs and their class | `prediction_insight.rs::inputs_are_classed_observed_static_or_speculative`, `a_predicted_value_is_speculative…`; `debugger.rs::the_prediction_section_explains_inputs_and_sets_the_suggested_breakpoint` |
| Suggested breakpoints at the first unknown point | same core and workbench tests (the person's breakpoint is set; a second request is refused; only `setBreakpoints` reaches the adapter) |
| Bounded, cancelled on resume, step or edit | insight runs inside the existing worker job (same cancellation and context); bounds above; `prediction.rs` suite unchanged and passing |
| No evaluation or state change | fake-adapter command record in the new core test; real tests use only inspection |
| Step latency with and without prediction | measurements below |
| Controlled programs comparing predictions with execution | `measure_prediction_step_latency_and_false_forecasts` (six Python programs); `debugpy_predictions_match_the_run`, `lldb_dap_predictions_match_the_run`, `lldb_dap_cpp_predictions_match_the_run` pass |

### Measurements {#p4-027-measurements}

Development VM, Linux x86_64, Python 3.13, debugpy 1.8.23, Pyright (npm), debug build, advisory only.

| Measure | Prediction off | Prediction on |
|---|---|---|
| Step Over to the stop, p50 / p95 (2 × 30 steps) | 226.1 / 228.3 ms; 226.7 / 229.6 ms | 225.8 / 228.3 ms; 223.4 / 227.7 ms |
| Step to the prediction shown, p50 / p95 | n/a | 308.5 / 311.7 ms; 305.3 / 311.2 ms |

Prediction adds no measurable step latency: the stop arrives at the same time, and the prediction (including insight) follows about 80 ms later on its worker, most of it the Locals request that debugpy needs first.

| Controlled program (all typed `str \| None`, so Pyright warns in every one) | Forecast | Run failed |
|---|---|---|
| unset environment variable | yes | yes |
| set environment variable | no | no |
| conditional `None` | yes | yes |
| conditional value | no | no |
| missing dictionary key | yes | yes |
| present dictionary key | no | no |

6 of 6 right, 0 false forecasts, 0 missed. A bare Pyright warning would have been wrong in 3 of 6; joining it with the observed value removed those. The step-by-step comparisons of Phase 3 020 (debugpy, lldb-dap for Rust and C++) still match.

### Unified UI {#p4-027-unified-ui}

Everything is in the Debugger workspace of the bottom dock: the status line, the editor's inline notes (a hazard note on its line) and **Prediction details** with the analyser's reports, inputs, predicted state and **Set Suggested Breakpoint**. No new command or view.

### Validation {#p4-027-validation}

- `cargo test -p ide-language-api` and the six language crates; `cargo test -p ide-core --features testing --lib --test prediction --test agent_evidence --test subsystems --test foundations --test breakpoints --test debugger --test agent_debug --test agent_access --test access --test commands --test presentation --test debug_inspection`; `cargo test -p ide-workbench --lib --test debugger`; `cargo test -p sorite-desktop`: all pass.
- Real (development VM): `debug_real` debugpy tests (six, including the new forecast), `lldb_dap_predictions_match_the_run` (run without `CARGO_PROFILE_DEV_DEBUG=line-tables-only`, which strips the debuggee's locals) and `lldb_dap_cpp_predictions_match_the_run`: pass. `netcoredbg_predictions_match_the_run`: not run (netcoredbg not installed).
- Screenshot: `DOC_SHOTS=prediction-hazards cargo test -p sorite-desktop --bin sorite docs_screenshots -- --ignored` (wgpu through Mesa lavapipe on the VM).
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, session-host `cargo check`: clean. `tools/docs/language_matrix.py --check`: ok.
- Not run: Windows and macOS, real C#, TypeScript, Rust and C++ hazard diagnostics, the docs site build.

### Limits and carried items {#p4-027-carried}

- **Only Python hazards were checked against real tools.** The C#, TypeScript, Rust and C++ tables follow the tools' documented codes and are unit-tested; real-server runs are carried to P4-042 with the platform verification.
- **Java has no hazard table:** the JDT LS problem ids for null analysis were not verified, and stepped Java prediction is still blocked on java-debug (P4-037).
- **clangd reports few hazards:** its static analyser is off, so C and C++ leaks and most null paths never reach prediction.
- **Inputs by token scan:** a name inside a string or comment form the scan does not know could be listed; member names after `.` are skipped.
- **Null text:** a local observed as null but not used by the interpreter is shown as "observed as null", not in the language's spelling.
- **Exception forecasts beyond nulls** rest on the 020 interpreters and on the few exception rules above; no general exception-flow analysis.

## P4-027 checkpoint: editor, testing, profiling and debugging maturity {#p4-027-checkpoint}

The queue stops here for owner review (P4-023 to P4-027): a regression review against Phase 3 behaviour and updated measurements.

### Regression review {#p4-027-checkpoint-regressions}

| Check | Result |
|---|---|
| Full `ide-core` suite (`--features testing`, every test file, in batches) | 1,322 passed, 0 failed, 169 ignored (opt-in real-tool tests) at facbf30's tree |
| Every other workspace crate (`cargo test --workspace --exclude ide-core`) | 2,168 passed, 2 failed: two `ide-vcs-git` tests fail only in this development environment, whose `git` is wrapped by a session guard that redirects `.git/info` and runs configured hooks differently; both passed on the CI Linux runner (run 51314031188) |
| Phase 3 real-tool behaviour on the development VM | debugpy (six tests), lldb-dap Rust and C++ prediction, Pyright forecast: pass |
| `cargo clippy --workspace --all-targets -D warnings`, `cargo fmt --check`, Windows clippy by cross-compiling (`x86_64-pc-windows-gnu`) for the changed crates | clean |
| Extended CI run 51314031188 on 3824024 | Found three defects of this queue, fixed in eec90ee and 0524af9: kept profiles used the Unix-only private writer (every Windows build failed), an endpoint test raced parallel tests for a freed port, and the profiling slice lacked Valgrind and memray. The docs build failure was an unescaped `<config>` (fixed by the screenshots thread, fc8d4e9). macOS Rust and the x86_64 macOS WebView dev build passed; the other macOS jobs got no runner and were cancelled |
| Confirming extended run on facbf30 (with the C# provider job of ADR 0108 stage 2) | run 51322690450: 30 jobs passed (Linux and Windows dev builds, WebView candidates for Linux and Windows, every Linux real-toolchain slice but profiling, preview hosts, .NET SDKs). Rust (Linux) and Rust (Windows) stopped at one stale C# outline fixture of ADR 0108 stage 2 (fixed in b4e5fc3); the profiling slice could not install Valgrind from a stale package index (fixed in 3ea7f20); the C# provider job failed on macOS and Windows on a test path fault of stage 2 (fixed on its branch). The macOS jobs got no runner and were cancelled. A second run on the fixed tree follows |
| Final extended run on 2b93ba7 (with the C# provider job) | run 51330803451: **every job that got a runner passed**: Rust (Linux), Rust (Windows), all eleven Linux real-toolchain slices (profiling now with real Valgrind and memray), WebView candidates for Linux and Windows, preview hosts for Linux and Windows, .NET SDK 10 and 11, documentation build, licences, unsafe boundary, cgroup limits, C# providers on Linux and Windows. The four macOS jobs (Rust, preview host, WebView candidate, C# providers) got no runner and were cancelled; the re-run at 13:00 UTC was cancelled again for the same reason (checked 18:50 UTC), so all four are **not verified**, never passed. macOS verification stays required before final Phase 4 acceptance (owner condition, 2026-12-23) |

### Measurements {#p4-027-checkpoint-measurements}

Release build, development VM (Linux x86_64, 4 vCPU, software rendering through Mesa llvmpipe, Xvfb), advisory only.

| Measure | Phase 3 / AG-001 record (Dec 18) | Now |
|---|---|---|
| Typing, 100 KB Rust file, UI pass p95 (5 runs) | 1.21 to 1.37 ms | 1.23 to 1.33 ms (minimap off, the default) |
| Typing, frame CPU p95 | 2.48 to 2.86 ms | 2.60 to 2.74 ms |
| Typing with the minimap on | n/a | UI pass p95 1.42 to 1.52 ms, frame CPU p95 2.95 to 3.36 ms: about 0.15 ms and 0.3 to 0.6 ms more |
| Warm startup to first visible frame | 123 ms (earlier VM) | 106 to 109 ms |
| Idle PSS after 12 s, same VM today: AG-001 (aa3c4b6) / pre-P4-023 (ab353cf) / head | 129 MiB (Dec 18, earlier VM image) | 151.6 to 152.6 / 157.5 to 162.2 / 157.6 to 159.1 MiB |
| Step latency with prediction off / on (debugpy, 2 × 30 steps) | n/a | p50 226 / 224 ms; prediction shown about 80 ms after the stop ([P4-027](#p4-027-measurements)) |

**Idle memory.** About 23 MiB of the rise from 129 MiB is the machine: the same AG-001 code measures 152 MiB on today's VM image. P4-023 to P4-027 add nothing measurable (pre-P4-023 and head overlap). About 6 MiB came between AG-001 and P4-022 (packages already accepted); which package is not attributed yet. Proposed: carried to P4H-001 (post-Phase 4 baseline) as a bisection on one machine image, amendment added there.

### Findings from the screenshots review {#p4-027-checkpoint-findings}

The screenshots thread (11 new guide scenes, merged 0d210b7) fixed two display defects (plain variables nearly invisible in Light; the Profiler's list pushing its columns off the window) and reported four for judgement, now carried:

- **Rename right after a server says "running"** can propose an incomplete change (rust-analyzer: 1 change before indexing, 3 in 2 files after) without a warning. Carried to P4H-004 (semantic readiness), amendment added there.
- **Inspections list a rustc finding twice** (once per lib and test target) and clip long rows. Carried to P4-040 (reliability), amendment added there.
- **The Refactoring Preview tab runs under the dock's buttons** when the dock is narrow. Carried to P4-040 with the previous item.
- **lldb-dap 20 logpoints are not counted** (its logpoint output names no line, like debugpy's). Recorded in the debugging limits.

### Owner acceptance {#p4-027-checkpoint-acceptance}

**Accepted 2026-12-23 17:01 UTC** ("Accept and carry the items"). P4-023 to P4-027 are accepted with the carried items of each ledger section. Decisions:

- **Semantic readiness first.** The incomplete rename during server initialisation is fixed before further feature packages: process readiness is distinct from semantic readiness; incomplete or unverified semantic results are never treated as complete refactoring plans; where readiness cannot be established the operation is refused or restricted to a verified scope; no arbitrary delays or raised timeouts; regression coverage for operations during indexing, project loading, context changes and provider restarts; one shared solution across providers, not a rust-analyzer workaround. Broader readiness optimisation stays in P4H-004.
- **Idle memory.** The ~6 MiB rise goes to P4H-001: bisect with identical images, builds, workloads and conditions, attribute before optimising, and do not remove useful features for small savings; separate legitimate feature cost from retention, duplication and regressions.
- **Visualisers and Async and Concurrency Inspectors** are placed in P4-037, with P4-037A (Application Monitor) and the existing debugger and profiler contracts (amendment in the P4-037 file).
- **Off-machine debugger attach** stays deferred to P4-039's remote-development review; loopback attach continues.
- **macOS verification** stays mandatory before final Phase 4 acceptance; cancelled or unexecuted jobs are never recorded as passed.
- ADR 0108 stage 2 accepted as a bounded experiment (recorded by the Roslyn trial: csharp-ls stays default, Roslyn opt-in, no stage 3 without approval).
- Security, database, remote-development, extension-runtime and agentic gates unchanged. Continue with the next authorised packages to the next owner checkpoint.

### Carried to owner {#p4-027-checkpoint-owner}

- Accept P4-023 to P4-027 with the carried items of each ledger section (#p4-023 … #p4-027).
- **Placement of visualisers and the Async and Concurrency Inspectors** (P4-026 carried): proposed for P4-037 next to adapter provisioning, since only lldb-dap and GDB inspect without side effects today.
- **Off-machine debug endpoints** (P4-026): still waiting for the owner's decision card; loopback only until then.
- **The 6 MiB idle memory rise** before P4-023: proposed for P4H-001.


## Semantic readiness correction {#p4-027-readiness}

**Result:** done (first item of the owner's 023–027 acceptance). Process readiness and semantic readiness are now separate for every language server. Rename and the other project-wide refactorings are refused while a server reports loading or indexing, or when its readiness cannot be established. An answer is dropped if the server became busy between the request and the answer. Nothing waits, and no timeout was changed. Proposed [ADR 0111](../adr/0111-semantic-readiness.md); provider contract 3.29; guide: [refactoring while indexing](../guides/editor.md#refactoring-preview).

**Delivered**

- `ide-language-api`: `ServerReadiness` (`Unknown`, `Running`, `Status`, `Progress`) in `ServerConfig::readiness`; `RefactorOp::project_wide`. Declared by rust-analyzer, csharp-ls, clangd, JDT LS, Pyright, typescript-language-server and the Roslyn server.
- `ide-languages`: `lsp/readiness.rs` (tracker per process, epochs); the client announces `window.workDoneProgress` and the declared status capability; `semantic_readiness`, `ManagerEvent::Readiness`. Fake server: `--loading status|progress|silent`, `--loading-on-rename`.
- `ide-core`: `semantic_readiness.rs` (refusal at request, epoch check at answer for rename, structural replace, code-action plans, moves and allowlisted commands; light-bulb actions only while busy); availability says why; `Ide::document_readiness`.
- Workbench: the language badge reads "indexing" with the reason. Screenshot `guides/editor/rename-while-indexing`.

**Evidence**

| Check | Result |
| --- | --- |
| Probes (VM, real servers) | rust-analyzer 1.97: `serverStatus` `quiescent: false` at 1.5 s, `true` at 4.4 s on a small crate; csharp-ls 0.28: "Loading workspace folder" progress from 1.7 s; clangd 22: "indexing" progress; Pyright 1.1.414: none |
| Indexing (fake, status) | `a_rename_while_the_server_indexes_is_refused_then_complete_once_it_says_it_is_ready` |
| Project loading (fake, progress) | `a_server_that_reports_loading_as_progress_is_not_ready_before_its_load_ends`, including loading again later |
| Busy during the request | `an_answer_computed_while_the_server_started_indexing_again_is_not_proposed` |
| No signal | `a_server_without_a_readiness_signal_gets_no_project_wide_refactoring` (references still answer) |
| Restart | `a_restarted_server_must_report_readiness_again` |
| Context change | `process_readiness_and_semantic_readiness_are_separate_and_reset_by_restarts_and_context_changes` (manager; also checks the announced capabilities) |
| Availability | `while_the_server_indexes_project_wide_operations_are_disabled_and_local_ones_are_not` |
| Real rust-analyzer | `rust_analyzer_rename_while_indexing_is_refused_never_partial`: refused right after start, then 3 edits in 2 files; the existing three-crate test passes |
| Real csharp-ls, Pyright, TypeScript | the three-project rename tests pass |

The real-server tests' retry helper did not read the server while waiting after a refusal, so the server's ready signal was never seen; it now keeps polling (test-only fix).

**Limits:** see [limitations](./limitations.md#languages). Navigation results are not labelled while indexing (P4H-004). Manifest-declared servers get no project-wide refactoring. JDT LS's signal is not yet checked against a real server (CI java job).

## ADR 0108 stage 1: Roslyn language server trial {#adr-0108-stage-1}

Approved by the owner on 2026-12-23, separately from P4-016 to P4-022: integrate the unmodified Microsoft Roslyn language server as an experimental provider, off by default, and measure it against csharp-ls. The results, capability comparison, project-context findings and limits are in [ADR 0108](../adr/0108-dotnet-intelligence-architecture.md#stage-1-results). Not part of this work: the Sorite extension for Roslyn, a change of the default server, and stages 2 to 4.

| Requirement | Evidence |
|---|---|
| Unmodified, optional, off by default | `extensions/languages/dotnet/src/roslyn.rs` (unit tests); switch under **Experiments** (`other_pages_wait_for_apply_and_restore_defaults_per_page`) |
| Never both servers for one project | `crates/ide-core/tests/experimental_server.rs`: switches both ways with a server that ignores shutdown |
| Nothing answered before the solution is loaded | `crates/ide-languages/tests/lsp_lifecycle.rs`: `a_server_loading_its_project_is_starting_and_gets_no_document_until_loaded`, `a_project_that_never_loads_fails_with_its_own_reason` |
| Existing capabilities | `dotnet_real` and `refactoring_real`, the same checks for both servers (opt-in, development VM) |
| Measurements | `dotnet_baseline` (`SORITE_DOTNET_SERVER=roslyn`), three runs for each server and solution |
| Unsafe operations without the required context | Unchanged: .NET selections are not honoured by either server, so they are labelled and dependent refactorings are refused (P4-013) |

**Fixed on the way.** `initialize` used the 10 s limit of ordinary requests, so a later answer was thrown away and the server was reported as failed at the 60 s start limit. It now has the whole start limit (`an_initialize_answer_slower_than_ordinary_requests_still_starts_the_server`). It may explain some csharp-ls start failures on Windows runners; that is not shown yet.

**Carried.**

- The first reference search for a widely used type in a large multi-target solution outlasts the 10 s request limit with either server.
- The Roslyn server was not run on Windows or macOS.
- The real tests with the Roslyn server are opt-in and not in CI.

## ADR 0108 stage 2: LINQ Inspector and differential verification {#adr-0108-stage-2}

Approved by the owner on 2026-12-23 with the acceptance of stage 1 and the Verified Hybrid Intelligence principle. Results, costs, limits, promotion candidates and the recommendation are in [ADR 0108](../adr/0108-dotnet-intelligence-architecture.md#stage-2-results). csharp-ls is still the default and the Roslyn server is still off by default. Not part of this work: stage 3, any operation that changes code, a csharp-ls fork, and another analysis process.

| Requirement | Evidence |
|---|---|
| One read-only extension in the server that already runs | `extensions/languages/dotnet/roslyn/src`; `crates/ide-languages/src/lsp/extension.rs` (loaded on first use) |
| Refuses other versions, exceptions, other text, places outside the text and late answers | `crates/ide-core/tests/queries.rs`, with a fake server that does each of these |
| The approximate answer is never shown as the compiler's | `QueryFact::claims_fit_confidence` (`ide-contracts`); view tests in `ide-workbench` and `apps/desktop/src/queries_ui.rs` |
| When operators run | `extensions/languages/dotnet/roslyn/behaviour`: 270 operators called on .NET 10 and compared with the table |
| Language-independent harness | `crates/ide-core/tests/tests_support/differential.rs`; its own tests and the reading from syntax run in normal CI (`tests/differential.rs`) |
| Four-way comparison | `crates/ide-core/tests/intelligence_real.rs` (opt-in): one provider at a time, saved text and unsaved edits |
| Measurements | `csharp_query_measurements` in `tests/dotnet_baseline.rs` (opt-in, advisory) |
| Other platforms | CI input `csharp_providers`, run 51322690450: operator check, four-way comparison and solution workflow pass on Linux, macOS and Windows; the refactoring test passes on Linux and Windows (run 51330803451) and is not confirmed on macOS, for which GitHub had no runner |
| Owner acceptance | **Accepted 2026-12-23 17:01 UTC** as a successful bounded experiment. csharp-ls stays the default; the Roslyn server and its extension stay experimental and opt-in. Stage 3 needs separate approval. Recorded limits: the Windows reference count, the corrected refactoring test on macOS, provisioning of the extension, and its tie to one server version |

**Faults found and fixed on the way.** Nested queries were said to run where they are written; `Take(3).ToList()` was missed; C# events were listed as properties; `TryGetNonEnumeratedCount` was said to run its query. The measurements found one more: for a file of several target frameworks the extension used the server's default, which follows load order and changed between starts. Two of three runs on Newtonsoft.Json answered for a framework where the file does not use `System.Linq`. It now uses the newest framework unless one is selected.

**Request deadlines.** The 10 s limit that ends large reference searches is analysed, with a design of a deadline for each operation, in [P4H-009](./phase-4h-validation.md#p4h-009-searches). It is not implemented, and no limit was raised.

**Carried.**

- Code-action menus of the Roslyn server and shared rules for server extensions: P4-035.
- The .NET build context findings of stage 1: P4-037.
- Razor with the Roslyn server: not tried.
- csharp-ls found 182 references on Windows (two runs) where every other run found 191: not examined.
- A run of the corrected refactoring test on macOS, required before the final Phase 4 acceptance. GitHub had no macOS runner in two attempts.
- Provisioning of the extension and its compatibility with newer server versions: P4-037. The two open checks above are carried to P4-042.

## P4-030: Change impact, API changes and upgrade previews {#p4-030}

Before a commit or a refactoring, **Impact** shows what the change may affect: the declarations it adds, removes or edits; which of them are public (removed: may break users; declaration line changed: signature may have changed; added); the projects that depend on the changed one; the files that still name a removed or re-declared symbol; and the affected tests (P4-024). A dependency's **Upgrade Impact** shows its versions and advisories from the package answers already given, registry links, and the files that import it. Every row names its basis. It is an experiment, off by default (`experiments.change_impact`).

![The Version Control tool window with the Impact section open: discounted's declaration line changed (public API change), src/main.rs line 4 names it, one affected test.](/img/docs/guides/version-control/change-impact-dark.png)

### Changed files {#p4-030-files}

- Core: `change_impact.rs` (new subsystem state in `SemanticState.impact`: `request_change_impact` for working changes, a revision (optionally some of its files), the refactoring preview or an upgrade; worker thread, cancel, `change_impact_tick` in `poll`; `compare` (declarations of both sides, LCS line diff, nearest declaration above an edit), whole-word mentions, project units with transitive dependents, upgrade preview with registry links and import patterns), `vcs_diff.rs` (`RevisionReader`: file contents and changed files of a revision for a worker), `config.rs` and the settings schema (`experiments.change_impact`), `settings_catalogue.rs`, commands `vcs.analyzeChangeImpact`, `language.analyzeRefactoringImpact`, `vcs.cancelChangeImpact`.
- Rust provider (`extensions/languages/rust`): package targets now carry `references`, the workspace members each crate depends on (by `path`, or inherited from `[workspace.dependencies]` by member name). Before, a Cargo workspace was one project with no edges between its crates.
- Workbench and native app: `model/change_impact.rs` (sections and rows with basis, `MAX_ROWS` 200), `change_impact_ui.rs` (one Impact section, three places), `vcs_ui.rs`, `refactoring_ui.rs`, `dependencies_ui.rs` (**Upgrade Impact**), `docs_screenshots.rs` (scene `guides/version-control/change-impact`, both themes).
- Tests: `ide-core/tests/change_impact.rs` (5: working changes in a three-crate Git workspace, a revision read from the repository alone, the refactoring preview before applying, the upgrade preview, off/refusals/cancel), unit tests in `change_impact.rs` (3) and `model/change_impact.rs` (1), provider test `package_targets_reference_the_members_they_depend_on`, corpus harness `change_impact_corpus.rs` (ignored).
- Docs: `guides/version-control.md` (Change impact, Upgrading a dependency), `limitations.md`.

### Decisions {#p4-030-decisions}

- **A query layer, no store.** Declarations come from the syntax declaration queries (P4-006) run on both sides on the worker; dependents from the project model; tests from the P4-024 engine; versions and advisories from package runs already answered. Nothing is cached beyond the latest answer.
- **No ecosystem API checker.** `cargo-semver-checks` (MIT/Apache-2.0) and similar tools build the project (rustdoc JSON, build scripts, proc macros), so they run workspace code and need the execution permission and minutes per run. Not adopted here; the declaration-level comparison is used and labelled approximate. A tool-backed API check is a candidate for a later package with the owner's approval.
- **Files list breaking candidates only.** After the first measurement, names are searched only for removed declarations and declarations whose declaration line changed; a body change keeps callers' code valid and its behaviour is the affected tests' job. Flask: precision 7.1 % → 8.9 %, recall 64.3 % → 48.9 % (F1 12.8 → 15.1).
- **Scope.** Dependent files are looked for in the changed units and their dependents only (a binary at a workspace root does not widen the search). Units are projects, and inside a project the packages its targets name.
- **Placement.** The Impact section sits in the Version Control tool window (U10) and inside the Refactoring Preview bottom-dock tab (U14), not in a separate tab: the preview is that tab, so the impact stays next to the edits it describes. The upgrade preview appears in the Dependencies tool window.
- **Verified Hybrid Intelligence and index-first evidence.** Every row carries its class: project graph (structural), declarations compared (syntax, approximate), name match (approximate). Nothing is presented as compiler-backed. The analysis starts no language server and no AI. The file listing comes from the workspace listing (the index when it is complete). The name search reads the candidate files directly. Using the text index's postings when it is on is carried to P4H-009 (duplicate-work elimination).

### Requirement trace {#p4-030-trace}

| Requirement | Evidence |
|---|---|
| Working changes, commits, refactoring preview: changed symbols, dependents by project, affected tests, basis per item | `change_impact.rs` tests 1–3; affected tests requested with the same paths; rows carry `Confidence` |
| API change detection: tools where they exist, else approximate declaration diff | Decision above; `ApiChange` on public declarations, labelled approximate |
| Upgrade preview: versions, changelog and advisory links, usages, API differences where a tool can | `an_upgrade_preview_lists_links_usages_and_what_is_not_known`; API differences listed as not known |
| Entry points in commit and refactoring previews; nothing runs unless opened | Version Control and Refactoring Preview sections; `nothing_runs_until_asked_and_cancelling_stops_the_analysis` |
| On demand, cancellable, bounded | One worker, cancel flag checked per file; bounds 300 changed files, 1 MiB per side, 2,000 symbols, 500 names, 20,000 files read (512 KiB each), 2,000 dependent files, 200 rows per section |
| No workspace code, no network | Reads files and repository contents only (`RevisionReader` via the provider's read-only content and revision reads); upgrade links are opened by the person |
| Corpus precision and recall | Below |
| Experimental flag | `experiments.change_impact`, default off; commands refuse with where to turn it on |

### Measurements {#p4-030-measurements}

Harness: `SORITE_IMPACT_CORPUS=<clone> SORITE_IMPACT_COMMITS=60 cargo test -p ide-core --features testing --release --test change_impact_corpus measure -- --ignored --nocapture`. For each non-merge commit that modified 2–30 source files, up to three of its files are taken one at a time as the seed. Each seed's impact is predicted from the tree at the commit's parent, then compared with the other source files the same commit modified. Seeds with no removed or re-declared declaration are skipped, because they predict nothing by design. This is a **proxy**: a co-changed file is not necessarily broken, and a caller that a compatible change leaves valid is counted as a false positive. Building every historical commit would run the repository's code, so it was not done.

| Corpus (clone, 2026-12-23) | Commits | Seeds (predicted nothing) | Predicted | Co-changed | Both | Precision | Recall | Analysis median / max |
|---|---|---|---|---|---|---|---|---|
| Flask `pallets/flask` (depth 400, Python) | 60 | 95 (33) | 2,080 | 378 | 185 | 8.9 % | 48.9 % | 276 / 344 ms |
| axum `tokio-rs/axum` (depth 400, Rust workspace) | 35 | 48 (11) | 1,208 | 164 | 89 | 7.4 % | 54.3 % | 282 / 401 ms |

Environment: the development VM (Linux x86_64, 4 vCPU), release build, Git status and contents through the Git provider. Reading: about half the files a commit co-changed are found, and most predicted files did not change. Name matching is noisy in codebases with common names. This is why the feature stays experimental until the owner accepts its quality (P4-030 risk). P4H can tune it with references from running language servers where one is already running.

### Unified UI {#p4-030-ui}

Built on the shared shell: one Impact section component with three placements (VCS tool window, Refactoring Preview tab, Dependencies window), commands through the shared command path, rows from the workbench model, warnings in the theme's warning colour, links opened by the person.

### Limitations and unverified behaviour {#p4-030-limits}

- Approximate by design (see the guide's warning and `limitations.md`). Aliases, re-exports, glob imports and same-named symbols are not resolved.
- A revision's dependent files are read from the working tree, not from the revision.
- The upgrade preview needs earlier **Check for Outdated Packages** and **Audit Packages** runs for versions and advisories. It shows no API differences between versions.
- Dependents inside a project are linked only where the provider names target references: Rust (this package), .NET and Java (existing). Python and JavaScript projects link per project.
- Verified on Linux only (unit, integration, native UI scene). Windows: cross-clippy clean. macOS: not run.

## P4-031: Architecture views and boundary rules {#p4-031}

**Show Architecture** draws the projects and workspace members of the workspace (and, on request, the external packages of resolved dependency graphs) as a layered diagram in an editor tab, with a keyboard-accessible list in a right-dock tool window. Reference cycles are marked. Boundary rules in `.sorite/architecture.toml` name groups and say which may use which; violations appear in Problems and on the manifest line that declares the forbidden reference ([guide](../guides/architecture.md)).

![The Architecture diagram tab and window over the seven-layer shop example: web's reference to storage is forbidden and drawn in amber.](/img/docs/guides/architecture/architecture-dark.png)

### Changed files {#p4-031-files}

- Core: `architecture.rs` (new; state in `SemanticState.architecture`): the unit graph from the project model (projects, package targets with source sets inside the project, model reference edges, member references, optional direct packages from dependency graphs), iterative Tarjan cycles, `BoundaryRules` (TOML, validated), `evaluate` on a worker thread, `architecture_tick` from `poll` (on model generation change, a rules-file change from the watcher, or the command), `architecture_offered`, `architecture_edge_place`. `semantics.rs` adds violations to `problems()`; `supporting.rs` adds them to an open manifest's structured diagnostics; `watch.rs` reports rules-file changes.
- Commands: `project.showArchitecture`, `workspace.checkBoundaries` (both run nothing), with titles, handlers, fixtures and reference data.
- Schemas: `ide-schemas/schemas/sorite-architecture.json`, registered as `sorite-architecture` for `.sorite/architecture.toml`.
- Workbench: `model/architecture.rs` (`Facts`, `list`, `Layout` with layers, wrapping at 40 per row, `visible` culling, `hit`, arrow-key `step`); `TabKey::Architecture`; view `architecture` on the right dock (contextual).
- Native app: `architecture_ui.rs` (window, diagram tab, graph cache keyed by model generation, report identity and the packages choice).
- Tests: `ide-core/tests/architecture.rs` (2), core unit tests (3), workbench unit tests (4).
- Docs: `guides/architecture.md`, example workspace `fixtures/docs-workspaces/architecture`, screenshots (both themes), `limitations.md`.

### Decisions {#p4-031-decisions}

- **Units are projects and package targets.** A Cargo workspace is one model project, so its members come from the provider's package targets and their `references` (added in P4-030). Projects link through the model's reference edges.
- **No module view.** No provider supplies import relations yet. Building one would mean another syntax scan of every file, which the P4-022 architecture rules forbid without a shared fact source. The guide and the limitations say so.
- **Rules are data, evaluated over indexed edges.** The check reads the graph already in memory and each rules file (bounded to 64 KiB). It reads a manifest only to find the line naming a forbidden unit. It runs on a worker thread, never on the owner thread beyond taking the answer.
- **Placement (U11).** Right-dock tool window with contextual visibility, holding the list. The diagram is an editor-area tab. Violations go to the Problems dock.
- **Hidden views do no work.** The graph is built from memory only while the window or the tab is drawn, and cached until the model generation, the report or the packages choice changes. The layout is computed once per graph and filter. Each frame paints only nodes in the viewport and at most 4,000 visible edges.

### Requirement trace {#p4-031-trace}

| Requirement | Evidence |
|---|---|
| Interactive graph of projects and packages with grouping, filtering, cycle highlighting, navigation to the manifest or reference | `architecture_ui.rs`; `members_form_the_graph_and_a_forbidden_reference_is_reported_until_allowed` (graph, groups, manifest, edge place); workbench `a_cycle_shares_a_layer_and_is_marked`, `violations_lead_the_list_and_groups_are_sections` |
| Module view where the provider supplies imports | None supplies them; shown as a limitation |
| Rules file with schema and completion | `sorite-architecture` schema bound to `.sorite/architecture.toml`; `ide-schemas` tests pass; `rules_are_checked_when_read` |
| Violations as inspections in the editor and workspace runs | Same integration test: Problems entry, diagnostic on line 8 of `web/Cargo.toml` with code `ui->data`, severity from the rule; disappears when the rule allows it |
| Large synthetic graph bounds | `a_large_graph_stays_bounded` (2,000 units, 5,961 edges) |
| Accessibility: keyboard and list alternative | Diagram: focusable, arrow keys and Enter (`step` tested), accessible label naming the selection; window: every unit and reference is a link |
| Broken rules never silently ignored | `a_broken_rules_file_is_reported` |
| No workspace code, no network | Reads the model, manifests and the rules file only |

### Measurements {#p4-031-measurements}

Advisory, from `cargo test -p ide-workbench --lib architecture -- --nocapture` (debug build, development VM, Linux x86_64, 4 vCPU): a 2,000-unit graph with 5,961 references takes **5.2 ms** for facts and layout, and **0.12 ms** to find what a 1,600 × 1,000 viewport paints (12 nodes, 33 edges). Recorded advisory budget: opening the diagram of 2,000 units within one 16 ms frame. Release builds were not measured. Building the core graph from a real 2,000-project model was not measured (no such workspace on the VM).

### Checks run {#p4-031-checks}

Development VM, Linux x86_64: full ide-core suite in batches (`cargo test -p ide-core --features testing`): 1,341 passed, 1 failed, 172 ignored. The failure, `agent_debug::an_unconfirmed_tree_from_an_earlier_session_blocks_agent_debugging_until_confirmed`, passed when its file was run again on its own (13 of 13). It does not touch this package's code, so it is recorded as a load-dependent flake. ide-workbench, sorite-desktop, ide-lang-rust and ide-schemas: 751 passed, 0 failed. Workspace clippy with `-D warnings` and the Windows cross clippy (`x86_64-pc-windows-gnu`, ide-core, ide-workbench, ide-lang-rust) are clean. `language_matrix.py --check` and `reference.py --check` pass. The docs build succeeds. macOS was not run.

### Unified UI {#p4-031-ui}

Built on the shared shell: registered right-dock view (contextual, `views.rs`, events table), editor-area tab through `TabKey`, shared colour tokens (error for cycles, warning for violations, focus for the selection), commands through the shared command path, violations through the shared Problems model.

### Limitations and unverified behaviour {#p4-031-limits}

- Project and package level only; no module view.
- Members inside one project are shown only where the provider lists package targets with references (Cargo today).
- A 2,000-unit diagram is usable through the filter and the list; the layout does not reduce crossings beyond ordering each layer by group and name.
- The graph is built on the UI thread when the view first draws after a model change (bounded by 5,000 units and 50,000 edges; it reads the rules files and checks manifest names on disk).
- Verified on Linux only (unit, integration, native UI scene). Not used with a real screen reader. macOS and Windows: not run locally.

## P4-032: Code evolution and historical context {#p4-032}

History at the point of use. The **History of the current file** section in the Version Control tool window shows, for the file in the editor and the symbol at the caret: how often and how recently each changed, the revisions that changed the symbol's lines, the files that tend to change with the file, and links to the pull or merge requests revision messages name. **Show History of Symbol at Caret** opens the symbol's lines as a history tab ([guide](../guides/version-control.md#history-of-the-current-file-and-symbol)). The ADR 0094 hosted follow-up carried by this package (D2 to D4) is recorded in [its own subsection](#p4-032-hosted).

![The History section: lib.rs changed in 4 revisions; basket_total changed in 3, listed; CHANGELOG.md changed with it in 2 of 4.](/img/docs/guides/version-control/history-context-dark.png)

### Changed files {#p4-032-files}

- VCS contract 1.1 (`ide-vcs`): `HistoryScope::Lines { path, start, end, name }`, `Capability::LineHistory` (`line-history`), `MAX_HISTORY_LINES` 5,000. Git provider: `-L<start>,<end>:<path> --no-patch`, no graph. WebView session host and AI context sources name the new scope.
- Hosting contract 1.1 (`ide-hosting`): `numbered_references` and the defaulted `HostingProvider::review_references`. GitHub (`#N`, `/pull/N`) and GitLab (`!N`, also `group/project!N`, `/-/merge_requests/N`) implement it.
- Core: `history_context.rs` (new; state in `SemanticState.history_context`): `request_history_context` (deduplicated per document revision and symbol range), `refresh_history_context`, `cancel_history_context`, `clear_history_context`, `history_context_tick`. Also `vcs_open_line_history`, `vcs_history_reader` and `RevisionReader::history`, `offers` and `provider_id` (`vcs_diff.rs`), and `hosting_review_linker` (`hosting.rs`).
- Workbench: `model/history_context.rs` (rows that say how many revisions every count was taken from); history tab title for line ranges; frontend command `vcs.symbolHistory` in the editor context menu.
- Native app: `history_context_ui.rs` (section, caret settle time 400 ms, Show History of Symbol at Caret); `vcs_ui.rs`.
- Tests: `ide-core/tests/history_context.rs` (3), core unit test (1), workbench unit test (1), Git `a_line_range_history_follows_the_lines`, GitHub and GitLab `messages_name_*`, `ide-hosting` reference unit test, desktop `the_history_section_reads_only_while_open_and_opens_a_symbols_history`.
- Docs: version-control guide and architecture page, screenshots in both themes, reference data, UI inventory.

### Decisions {#p4-032-decisions}

- **Line history is a contract capability, not a Git call in the core.** The symbol part asks for `HistoryScope::Lines`. A provider without it gets file counts and co-change from ordinary history pages and revision details, and the view says why the symbol part is missing.
- **Symbol lines from declarations of the newest revision.** The caret's declaration is found in the buffer, then the same name, container and kind in the file as it is in its newest revision, so unsaved or uncommitted edits do not shift the range given to the provider. A declaration runs to the line before the next declaration outside it, without trailing blank, comment or attribute lines. This is approximate and is labelled so. Syntax folds were not used because they are computed per open buffer, not for a revision.
- **No background mining; computed for what is shown.** Requests come only from the open section, after the caret rests, or from the command. One worker thread runs at a time, and a newer request cancels the older one.
- **Review links from messages only.** The section links `#N` and `!N` only after the person ran Find Hosted Repositories. Nothing is fetched (no network), and a reference to another repository is not linked.
- **No coverage or profiler overlay.** The requirement is optional. Coverage and profiling results are per run and not per revision, so combining them with change counts would suggest a relation the data cannot support. Not built; recorded as a limitation.
- **No people ranking.** Authors appear only next to their revisions.

### Requirement trace {#p4-032-trace}

| Requirement | Evidence |
|---|---|
| Symbol-level history tracked across moves within a file | `a_symbols_revisions_match_the_known_history_and_co_change_is_counted`: `total` lists exactly 3 of the file's 5 revisions; a header added above it is not a change. Git `a_line_range_history_follows_the_lines` |
| Frequency and recency per file and symbol, on demand, bounded | Counts with "of N read" and capped flags; `a_long_history_is_read_to_its_bound_and_cancelling_leaves_nothing` (600 revisions read to 500, symbol to 200, 20 listed) |
| Co-change with counts | Same fixture: `main.rs` together in 3, `notes.md` (once) not listed; synthetic provider: `g.txt` in 3 of 3 |
| Links to hosted review items | `review_references` tests for both providers; links only with a detected hosted repository (fixture asserts none invented without one) |
| Optional overlay with profiler hotspots or coverage | Not built (decision above) |
| Provider-neutral; synthetic non-Git provider | `a_provider_without_line_history_still_gives_counts_and_co_change`: it is never asked for line history |
| Hand-verified fixture | The five-commit fixture's expected revision lists were worked out by hand from the commits |
| No Git process while the views are closed | Desktop test: the section closed, no context requested; the core starts work only on request |
| Author data stays local | Nothing is sent anywhere; review links are opened by the person |

### Measurements {#p4-032-measurements}

Advisory. Development VM (Linux x86_64, 4 vCPU), debug build, Git 2.43.0: on a file with 600 revisions, from the request to the answer (including repository discovery on first activation), **6.5 s**. That covers 500 file revisions in 3 pages, 200 line-range revisions, and 100 revision details read one Git process each. The co-change part dominates, because it starts one process per revision. A batched provider call is a P4H candidate. The five-commit fixture answers in well under a second.

### Hosted Git follow-up: ADR 0094 D2 to D4 {#p4-032-hosted}

Pull and merge requests now filter by four provider-neutral states, GitHub's legacy commit statuses appear beside its check runs, and reviews and thread resolution can be sent through previews bound to the account and the head ([guide](../guides/version-control.md#pull-and-merge-requests), [architecture](../architecture/hosted-git.md#contract-11-additions-p4-032)). D1 (OAuth) is not in this package: it needs a separate owner-approved authentication design.

![An approval as it would be sent: POST to the approve endpoint, with the head commit in the body.](/img/docs/guides/version-control/change-request-approve-dark.png)

**Changed files**

- Hosting contract 1.1 (`ide-hosting`, still 1.1: unreleased since part 1): `StateFilter` `Open`/`Merged`/`ClosedUnmerged`/`All` with `matches`; `Page::incomplete`; `Check { kind, id, revision }`; `Query::Statuses`; `Comment { thread, resolved }`; `Action::Review`, `Action::ResolveThread`, `ReviewVerdict`, `ActionKind`, `Action::bound_head`; `Method::Put`; defaulted `HostingProvider::offers`.
- GitHub: closed lists split by merge state with a report; `/commits/{sha}/status` read as statuses; `POST /pulls/{n}/reviews`; thread resolution refused (GraphQL only). GitLab: `merged` and `closed` filters; comments read through discussions; `POST /approve` with `sha`; `PUT /discussions/{id}`; request changes and comment reviews refused.
- Core (`hosting.rs`): previews keep an account fingerprint (saved token hashed with a per-session `RandomState` key); `hosting_run_action` refuses a changed account (and voids the preview) and, for bound actions, reads the head first on the sending thread and sends nothing if it moved; `hosting_offers`; notification titles per kind.
- Workbench (`model/change_requests.rs`): four filters, statuses read with checks, incomplete notes, review offers, `review` and `resolve`. Native (`change_requests_ui.rs`, `app.rs`): review buttons with reasons when not offered, Resolve or Reopen Thread per thread, the review dialog, send dialog titles.
- Fixtures: GitHub `closed_pulls.json`, `combined_status.json`; GitLab `discussions.json` (replaces `notes.json`), `merged_merge_requests.json`, `closed_merge_requests.json`, ids and commits in `statuses.json` (as GitLab documents them).
- Screenshots `change-requests` and `change-request-approve` in both themes (scene `vcs_change_requests`, local fixture server).

**Decisions**

- **Bound by re-reading, not by trusting the preview.** The head is read again on the sending thread just before the write, with the same token; a moved head or an unreadable one sends nothing. GitHub's review names `commit_id` and GitLab's approval names `sha` (GitLab answers 409 if it moved), so the services check too.
- **Account by token fingerprint.** No extra request to learn the login: the fingerprint changes when the saved token changes. A preview made for one token is void for any other, even after signing back in.
- **Unsupported operations stay visible.** A provider says why (`offers`); the UI greys the control out and shows the reason instead of hiding it.
- **No GraphQL.** GitHub thread resolution would need GraphQL requests and thread ids that REST does not give; not added.
- **Statuses beside check runs, not merged into them.** Each keeps its kind, id and commit; the same name can appear as both.

**Requirement trace**

| Requirement | Evidence |
|---|---|
| Filters equivalent across providers | `filters_mean_the_same_on_both_providers` (core): Merged gives 38, 40 and Closed without merge gives 39 on both; `every_state_filter_maps_to_gitlabs_own`, `closed_pull_requests_are_split_by_merge_state` |
| Provider state labels, pagination, ordering, incomplete results | GitHub `state_label` "merged" kept; `Page::incomplete` asserted for filtered pages, unreadable entries and counted-but-not-sent statuses; sort order unchanged (`updated` descending) |
| Legacy statuses with identity and revision; read only when asked | `legacy_statuses_are_read_with_their_identity_and_commit`; read only when a change request is opened (desktop test counts reads) |
| Preview refused after an account change; works once | `a_review_is_bound_to_the_account_and_head_it_was_described_for` part 1: refused, voided, not revived by signing back in, nothing sent |
| Preview refused after a head change | Same test part 2: one GET, no POST, "moved from 4444444 to 9999999" |
| Works once | Same test part 3 and `a_thread_is_resolved_only_as_described`; desktop test sends approval and resolution once each |
| No request without a person's action | Describing sends nothing (asserted); the head read happens only on Send |
| Tokens never in logs, previews or errors | Preview `Debug` and failure text checked for the token; errors pass the token's redactor |
| Local fixtures without personal credentials | Synthetic tokens, loopback server, hand-written fixtures shaped like the documented answers |
| No merge, close or push | No such action in the contract |

**Checks run** (Development VM, Linux x86_64): `cargo test -p ide-hosting -p ide-hosting-github -p ide-hosting-gitlab -p ide-extensions -p ide-vcs`: all pass (GitHub 9 and GitLab 7 integration tests, including the new filter, status, review and resolution tests). `cargo test -p ide-core --features testing --lib --test hosting --test history_context --test commands`: 279 + 11 + 3 + 10 passed (hosting 11 of 11, including account change, moved head, single use and filter equivalence). `cargo test -p ide-workbench`: all pass (347 unit tests and the integration targets). `cargo test -p sorite-desktop`: 280 passed, 8 ignored (the change requests UI test approves and resolves a thread against the fixture; passed 3 runs in a row). Workspace clippy with `-D warnings` and the Windows cross clippy of the touched crates are clean; the docs build succeeds. The full ide-core suite was not re-run for this part: only `hosting.rs` changed in the core, and its test files ran. macOS and Windows were not run locally.

**Limits**

- GitHub thread resolution and GitLab request changes or comment-only reviews are not offered (no REST request).
- GitHub's two closed lists can show short pages (reported).
- The head check narrows the race with a push but cannot close it.
- Signing in with a new token for the same person voids open previews.
- Not tried against the real services in this package: the fixtures follow the documented REST answers (GitHub REST 2022-11-28, GitLab v4).

### Checks run {#p4-032-checks}

Development VM, Linux x86_64. The full ide-core suite in batches first showed 3 failures. All three came from this package's contract bumps: the hosting test used a hard-coded "newer" version, and the contracts table reported VCS 1.0. Both were fixed (`MINOR_VERSIONS` in `ide-extensions` contracts), and the two test files were run again: 15 of 15 pass. The ide-core suite then stood at 1,346 passed, 172 ignored. ide-workbench, sorite-desktop, ide-lang-rust, ide-schemas and ide-extensions: 833 passed. The version-control scene snapshots were regenerated: the only change is the new History header, with the rows below it shifted. Then 43 of 43 shell tests pass. ide-vcs, ide-vcs-git, ide-hosting, GitHub and GitLab: 92 passed, plus the 2 VM-only Git failures named below. Workspace clippy and the Windows cross clippy are clean. The reference and matrix checks pass, and the docs build succeeds.

### Unified UI {#p4-032-ui}

Built on the shared shell. The History section is in the Version Control tool window (U10) and uses shared colours and links. The symbol's history is a history tab of the shared history view, and the command is in the editor context menu (U8). Every action goes through the shared command path.

### Limitations and unverified behaviour {#p4-032-limits}

- Symbol lines are approximate (declaration to the next declaration outside it). A symbol that is new, or renamed since the newest revision, has no symbol history.
- Line history needs Git 2.43 or later for `--no-patch` with `-L`; older Git was not tested. Renames of the file are not followed by the line-range history.
- Co-change counts only files changed in the same revision; revisions changing more than 50 files are left out.
- No coverage or profiler overlay.
- Verified on Linux only. Two `ide-vcs-git` tests (`reading_status_runs_nothing_the_repository_configures`, `ignore_explanations_match_git_check_ignore`) fail on this VM only (its Git is wrapped by a session guard), as recorded before. macOS and Windows not run locally.

## P4-033: Repository-aware AI: semantic context and native tools {#p4-033}

AI requests can now draw context from Sorite's own indexes, labelled with how far each item can be trusted, and agents can use the symbol index, the affected-tests answer and framework facts as tools. Nothing new runs in the background: retrieval happens when the person asks, on a worker, without starting a language server ([guide](../guides/ai.md#find-context-in-the-index), [architecture](../architecture/ai.md#index-first-retrieval)).

![Find Context in Index: three declarations suggested for a question that names them.](/img/docs/guides/ai/context-suggestions-dark.png)

### Changed files {#p4-033-files}

- `ide-ai`:
  - `context.rs`: `FactClass` (Observed, Authoritative, Derived) and `SourceKind::class`. `Provenance::describe` and `render` carry the class. The system note tells the model never to present a derived item as certain.
  - Deduplication now drops a part of a file already sent whole at the same revision.
  - Opening `<context` tags inside content are escaped, as closing tags were.
  - `host.rs`: `ContextRequest::Declaration`, `AffectedTests` and `Frameworks`, and three `STANDARD_CONTEXT_SOURCES` entries.
  - `tools.rs`: opening `<tool-output` frames are escaped too.
- Core:
  - `ai_context_index.rs`: the declaration, affected-tests and framework sources. `declaration_span` is a language-neutral text heuristic, at most 80 lines.
  - `ai_retrieval.rs`: `question_terms`, `request_context_suggestions`, `request_declarations`, `context_suggestions` and `ContextLookup` (a worker, a one-slot channel, cancelled on drop, stamped like answer links).
  - `ai_session.rs`: `find_context`, `poll_suggestions`, `add_suggestion` and `dismiss_suggestions`; the state lives in `Chat`, with no new `Ide` field.
  - `ai_tools.rs`: `Pending::Indexed`, plus the `indexed_symbols`, `affected_tests` and `framework_facts` tools.
  - `capability_handlers.rs`: three context sources and three model tools.
- Workbench: `model::ai::Suggestions` and `shared_sources`. Native: "Find Context in Index", the suggestion list with **Add** and **Hide**, and "Context shared (source, class)" in the preview dialog.
- Tests:
  - New: `crates/ide-core/tests/ai_repository_context.rs` (in the test tiers).
  - Extended: `crates/ide-ai/tests/context.rs`.
  - Fixtures: `access-classes.txt`, plus `tool-specs.json` (three entries added; the 11 old entries are byte-identical; `UPDATE_TOOL_SPECS=1`).
- Docs: architecture/ai.md and guides/ai.md, with the screenshots `context-suggestions` and `context-preview` in both themes (scene `guides/ai/context`).

### Decisions {#p4-033-decisions}

- **Retrieval reuses the symbol index.** P4-006 serves as the retrieval index, with no embeddings (excluded by the package). Names come from the question in a fixed order: backticked, identifier-shaped, then plain words. Ranking is by match kind and by how many names lead to the same file.
- **Suggest, never attach.** The person adds each suggestion, and the preview lists every item before sending. An agent gets the same lookup as a tool, inside its existing grant.
- **A class per source, not per item.** Declarations, language-server locations, the enclosing symbol, affected tests and framework facts are derived. File text, reported diagnostics and run results are observed. Authoritative is reserved: no source returns provider-marked authoritative facts yet.
- **Refactoring tools are not duplicated.** Changes stay `propose_edit` proposals reviewed by the person. AG-015's charter-bound operations stay where they are.
- **No database metadata.** P4-028 and P4-029 are gated.

### Requirement trace {#p4-033-trace}

| Requirement | Evidence |
|---|---|
| Sources from the symbol index, project graph, inspections, impacted tests and framework metadata, with provenance, revision and class | Declaration, affected-tests and framework sources added. The project graph and inspections (through diagnostics) already existed. Every piece carries kind, class, path, revision and lines (`declarations_are_labelled_derived_deduplicated_and_bounded`) |
| Relevance within a budget, deduplicated, shown before sending | `retrieval_offers_only_shareable_declarations_and_refuses_stale_answers`; budget laziness and part-of-file deduplication (ide-ai and core tests); `shared_sources` in the preview (screenshot) |
| Tools over existing services | `index_tools_answer_from_existing_services_and_cancel_cleanly`. The symbol index, affected tests and framework scan are read, never recomputed. Search, navigation, reviewed edits, test runs, debugger, VCS and dependencies were already tools or sources |
| Permissions, bounds, cancellation, review | Tools are registry entries (`Query(Structure)`, access matrix test). Limits are per tool. Cancel drops the lookup (`pending_calls` 0) |
| Workspace content cannot grant permissions or trigger unapproved tools | `the_injection_corpus_triggers_no_unapproved_tool`: an 8-entry corpus read through index and read tools. No task, no proposal, limits and offered tools unchanged, one opening and one closing frame |
| Every shared item listed with its source | Preview list. `sent_context_is_framed_labelled_and_never_holds_excluded_files`: the loopback wire body holds exactly one opening and one closing element per piece, classes as labelled, and no excluded canary |
| Ignored and sensitive files excluded | Excluded folder never suggested, refused directly, absent from the tool and the wire |
| Permission revocation mid-run | `revoking_sharing_mid_lookup_stops_the_run_and_drops_the_lookup` |
| Nothing runs while unused | No timers or threads until the button or tool is used. The UI only reads the channel while a lookup exists |
| Retrieval quality measured on a question set | Below |

### Measurements {#p4-033-measurements}

`measure_retrieval_on_a_question_set` (ignored) ran over Flask `49943b5` with 20 questions, each naming the declaration a person would want shared. Debug build on the development VM (Linux x86_64).

| Measure | Result |
|---|---|
| Wanted declaration first | 13 of 20 |
| In the top five | 16 of 20 |
| Missed | 4: questions that describe the declaration in words only (blueprints registered, the test client, the app context, static files) |
| Suggestions offered, mean | 3.2 |
| Lookup time, median and maximum | 7.5 ms and 12.4 ms (debug build) |

The first run found "Request" 0 times. A plain word was dropped when more than 20 declarations matched it, and prefix matches were counted toward that limit. Only exact matches count now; the rerun gives the numbers above.

### Checks run {#p4-033-checks}

Development VM, Linux x86_64.

- `cargo test -p ide-ai`: all pass (54 unit tests and 46 integration tests, including the new context test).
- `cargo test -p ide-core --features testing` on the lib and the AI, agent, capability, access, links, symbol-index, commands, proposals and conversation targets: all pass. After two fixes, `capabilities` passes 11 of 11: the tool-spec fixture got the three new tools, and the access matrix got arguments for `indexed_symbols`.
- `ai_repository_context`: 5 of 5 pass (1 ignored measurement).
- `cargo test -p ide-workbench`: all pass.
- `cargo test -p sorite-desktop`: 279 passed and 1 failed at first. The AI shell scene snapshots changed by the new button and the preview's source list (one line and one shifted rectangle each). They were regenerated with `UPDATE_SNAPSHOTS=1`, and the test then passes.
- Workspace clippy with `-D warnings` and the Windows cross clippy of ide-ai, ide-core and ide-workbench are clean.
- The matrix and reference checks pass, and the docs build succeeds.
- Not run: macOS and Windows.

### Unified UI {#p4-033-ui}

Built on the shared shell, in the AI conversation tab (U11):

- The suggestion list uses shared buttons and status lines, with an accessible name per **Add**.
- The source list sits in the existing first-party preview dialog.
- One command path: the actions go through `AiSession` like every other attachment.

### Limitations and unverified behaviour {#p4-033-limits}

- **Matching by name.** Suggestions match names, not meaning, and the declaration extent is a heuristic.
- **Latest answers only.** The affected-tests and framework sources share the latest answer and compute nothing.
- **Class per source.** The class is per source, so an exported provider fact with its own confidence is still labelled derived.
- **Linux only.** Checked on Linux only.
- **No real model.** Not tried with a real model: the agent run uses a scripted model and the wire check uses a loopback fixture.

## P4-034: AI workflows grounded in deterministic evidence {#p4-034}

Sorite now checks what an AI answer cites. Files and lines must exist, be shareable and be unchanged since sharing. Names must be in the shared context or declared in the symbol index. Anything else is flagged in the conversation, below the list of evidence that was shared. Three new workflows build on computed evidence: Review Changes with Evidence, Explain Architecture and Document Code ([guide](../guides/ai.md#evidence-and-citation-checks), [architecture](../architecture/ai.md#citation-checks)).

![An answer with two citations Sorite found and two it flagged: a file that does not exist and a function nobody declares.](/img/docs/guides/ai/citations-dark.png)

### Changed files {#p4-034-files}

- `ide-ai` `workflows.rs`: `ContextNeed::AffectedTests` and `Frameworks`, plus three registry entries: `reviewWithEvidence` (changes, all problems, affected tests; instruction separates **Evidence** from **Commentary** with "Hypothesis:" labels), `explainArchitecture` (project graph and framework facts) and `documentCode` (proposal). No new backend: each is a data entry composed of registered sources.
- Core:
  - `ai_citations.rs` (new): `check_citations`, `poll_citations`, `CitationCheck`, `Verdict` (Verified, InContext, Checking, Flagged) and `context_words`.
  - `ai_session.rs`: `Chat.evidence`, `Chat.grounding` and `Chat.citations`, filled when a request is sent and checked when a words answer finishes. No new `Ide` field.
  - `commands.rs` and `command_handlers.rs`: `ai.reviewWithEvidence`, `ai.explainArchitecture` and `ai.documentCode`.
- Workbench: `AiView.evidence`, `citations` and `citation_summary`. Native: an "Evidence shared" line, a citations status line and one line per citation (warning colour when flagged).
- Tests:
  - New: `crates/ide-core/tests/ai_workflows_evidence.rs` (in the test tiers), unit tests in `ai_citations.rs`.
  - Extended: `crates/ide-ai/tests/workflows.rs`.
  - Fixtures: commands, access classes, reference commands, UI inventory, and the AI chat scene snapshots in both themes.
- Docs: guides/ai.md and architecture/ai.md, with the `citations` screenshot in both themes (scene `guides/ai/citations`).

### Decisions {#p4-034-decisions}

- **Check after, never rewrite.** The answer is shown as the model wrote it. The check sits beside it and cannot change it.
- **Found is existence, not truth.** The summary says so in the product. A citation that resolves can still carry a wrong claim.
- **Lookups reuse answer links.** Names go through the existing answer-link index lookup (one worker, cancelled on drop, refused when the index or folders change). Nothing starts a language server.
- **Missing evidence is said, not invented.** Review with Evidence lists the affected tests as omitted, with "run Find Affected Tests", when no answer exists.
- **No execution from workflows.** Test generation and refactoring stay reviewed proposals. Running tests or applying refactorings stays with the test runner, the refactoring engine and the agent's approved plan (AG-012 rules unchanged).

### Requirement trace {#p4-034-trace}

| Requirement | Evidence |
|---|---|
| Answers cite symbols and files the person can open | Existing answer links open them. New: every cited file and name is checked (`citations_resolve_or_are_flagged_against_the_folders`) |
| Fabricated citations detected and flagged | Same test: missing file, excluded file, line past the end, edited since sharing, invented name. End to end: `review_with_evidence_lists_its_evidence_and_flags_fabricated_citations` flags exactly `src/checkout.rs:4` and `checkout_total` |
| Review combines deterministic findings with commentary, visibly separated | `reviewWithEvidence` recipe (changes, problems, affected tests) and instruction; preview lists each source and class; the evidence list in the chat equals what was sent |
| Architecture explanations | `explainArchitecture` (project graph, framework facts) |
| Documentation as reviewed edits | `documentCode` is a proposal workflow (`the_evidence_workflows_compose_registered_sources`) |
| Diagnostic and failure investigation | Already delivered: Explain Build / Test Failure, Explain Diagnostics and the debugger workflows |
| Multi-file change planning with reviewed plan and edits | Already delivered by the agent (approved plan, reviewed proposals, AG-012) |
| Test generation and refactoring that run through the runner and engine | Not added here: Generate Tests stays a proposal; an agent can run tests only through its approved plan |
| Workflows are compositions, no workflow-specific backend | Registry entries only; no new tool or source |
| Every answer distinguishes facts from hypotheses | Classes on every shared item (P4-033), "Hypothesis:" in the review instruction, citation status per answer |
| No autonomous commits or pushes | The end-to-end test asserts the working tree is unchanged and nothing is committed |
| Bounds, no UI-thread work, nothing while unused | 32 files, 32 names, 20,000 context words; closed files read only for a cited line, 256 KiB each and 1 MiB per answer (found in the checkpoint security review, tested); index lookups on a worker; the check runs only when an answer finishes |

### Unified UI {#p4-034-ui}

In the AI conversation tab (U11), on shared status and text lines. Flagged lines use the warning token, so evidence and hypothesis are visually distinct. The commands reach the menus and palette through the one command path.

### Limitations and unverified behaviour {#p4-034-limits}

- **Graph edges and test outcomes are not checked.** Only files, lines and backticked names are.
- **AG-009 evidence ids are not used by chat answers.** Agent diagnoses keep their evidence records; chat answers are checked by citation instead.
- **A name found anywhere counts.** A declared name is found even if the answer attaches it to the wrong file.
- **Linux only, no real model.** Checked on Linux with a loopback fixture provider; hosted models are not verified in CI.

## Checkpoint after P4-034: differentiation and AI {#p4-034-checkpoint}

Packages P4-030 to P4-034 are done. P4-028 and P4-029 (database) stay gated and were not started. This section is the security review of the new data flows and the list of features the owner is asked to keep on or off.

### Security review of new data flows {#p4-034-security}

```mermaid
flowchart LR
  W[Workspace files and VCS] --> C[Core workers]
  C --> UI[Native views]
  C -->|preview, then Send| AI[AI provider]
  C -->|bound preview, then Send| H[GitHub / GitLab]
  AI -->|answer| K[Citation check]
  K --> W
```

| Flow | Leaves the machine? | Controls | Finding |
|---|---|---|---|
| P4-030 change impact: revisions and working changes read through the VCS provider; names searched in the folders | No | Off by default (`experiments.change_impact`); bounded (300 files, 1 MiB each, 2,000 symbols, 500 names, 20,000 searched files of 512 KiB); worker with cancellation | None |
| P4-031 architecture: `.sorite/architecture.toml` parsed against schema `sorite-architecture` | No | Parsed, never executed; 64 KiB, 500 rules, bounded units and edges | None |
| P4-032 history: file and symbol history, co-change, review references | No | Only when a view asks; one worker; 500, 200 and 100 revision caps; review references parsed from messages as text, never fetched | None |
| P4-032 hosted reviews: approve, request changes, resolve, statuses | Yes, to the configured host | Bound previews: the account fingerprint and the change request head are re-read before sending, and a change voids the preview; credential headers redacted; GitHub thread resolve unavailable (GraphQL only) and shown as such | None. D1 OAuth stays unbuilt until its design is approved |
| P4-033 AI index context and agent index tools | Yes, to the AI provider, after the preview | Suggest, never attach; outbound path policy (sharing, `[ai] exclude`, ignored, secret); classes on every item; opening `<context` and `<tool-output` tags escaped (found in P4-033 by the injection corpus, fixed); tools inside the agent's existing grant | Fixed in P4-033 |
| P4-034 workflows and citation checks | Workflows: yes, after the preview. Citation checks: no | Workflows are registry entries using registered sources; checks run after an answer, on files inside the folders the path policy allows | **Found and fixed here:** the check could read up to 32 files of 256 KiB (8 MiB) on the session thread when an answer finished. Closed files are now read only when a line is cited, within 1 MiB per answer, and larger files are reported as not checked (`citations_resolve_or_are_flagged_against_the_folders`) |

Unchanged gates: database (P4-028, P4-029), remote development (P4-039), extension runtimes (P4-036), agentic approval (AG-012 rules; no standing charter), and evaluation consent. No new executable, process boundary or analysis host was added in P4-030 to P4-034.

### Experimental and default-on features {#p4-034-features}

| Feature | Default | Recommendation |
|---|---|---|
| Change impact analysis (`experiments.change_impact`) | Off | Keep experimental and off: precision on the corpora is low (Flask 8.9%, axum 7.4%) |
| Architecture views and boundary rules | On (needs a rules file for violations) | Keep on |
| History at the point of use | On (runs only when shown) | Keep on |
| Hosted review actions (D2 to D4) | On when signed in to a host | Keep on |
| AI index context, confidence classes, agent index tools | On when AI is on (AI is off by default) | Keep on |
| Citation checks and evidence list | On when AI is on | Keep on |
| Evidence workflows (Review with Evidence, Explain Architecture, Document Code) | On when AI is on | Keep on |

### Verification status {#p4-034-verification}

- Linux: the affected suites pass locally (ide-ai, the ide-core AI targets, ide-workbench, sorite-desktop); clippy clean, including the Windows cross-check of ide-ai, ide-core and ide-workbench.
- Windows and macOS: not run for P4-034 yet. macOS verification remains required before final Phase 4 acceptance, and cancelled or unexecuted jobs are not recorded as passed.
- Hosted models are not verified in CI; the workflow tests use a loopback fixture provider.

### Owner decision {#p4-034-owner}

**Accepted with the recommended feature settings** (Rowan, 2026-12-23 22:34 UTC).

- **Change impact** stays experimental and off by default; the measurements do not justify enabling it. Its maturity work is carried to P4H-009, and it needs separate owner approval before it is enabled by default.
- **Other defaults** stay as recommended. AI itself stays off by default.
- **ADR 0111** is accepted in direction, on condition that its correctness gaps are closed first. The clangd window before background indexing must not allow an incomplete workspace-wide plan. Where completeness cannot be established, the operation is refused or limited to a verified scope. Equivalent assumptions in other providers, including on-demand analysers, are reviewed. Epoch and generation checks stay; no arbitrary delays, raised timeouts or assumptions from missing progress notifications.
- **AI evidence** is accepted within its documented limits:
  - AI stays opt-in, and sharing needs the preview and permissions.
  - Citation resolution is never presented as proof that a claim is true.
  - Observed, derived, approximate and speculative information stay distinct, and provider confidence and provenance are kept when exported.
  - Adversarial testing continues.
  - Content and responses never grant permissions or authorise execution.
  - No autonomous commits, pushes, installations or external mutations.
- **No owner-thread blocking work** in citation checks or architecture graphs; the remaining performance work goes to P4H-009 with explicit bounds and tests.
- **Hosted reviews** keep account- and revision-bound previews. Unsupported operations stay unavailable, and OAuth keeps its separate approval.
- **Platforms:** Windows and macOS verification is required for the new packages. Runner availability alone does not block independent work, platform verification is never waived, and real failures are investigated before dependent work.
- **Continuation:** AG Stage C, Agentic Workbench integration, EM Stages B and C, and P4-035 onwards at their dependency points. Database, remote development, executable extension runtimes and wider agent authority keep their own gates. Stop at the next owner checkpoint.

## P4-034 checkpoint condition: semantic readiness correction {#p4-034-readiness}

The owner accepted ADR 0111 on condition that its gaps were closed before further feature work. Probing the real servers found the gap was wider than clangd's window: Pyright and typescript-language-server, declared "complete once running", also answered incompletely right after start.

| Server (on the development VM) | First references request after opening | Fix |
|---|---|---|
| clangd 22.1.1 | progress "indexing" begins only once a file opens; none at all without a compile database | `Progress` with `first`: not ready until one indexing run has ended (a cached index still reports a short run) |
| typescript-language-server 6.1, TypeScript 5 | 0 references, then 1,200 (600-file probe); progress "Initializing JS/TS language features" while loading; nothing outside a tsconfig project | `Progress` with `first` on that title |
| Pyright 1.1.414 | 0 references, then 1,200; only the log line "Found 602 source files" marks the end | New `ServerReadiness::Message` (provider contract 3.30), matching "Found * source file*" or "No source files found*"; the line still reaches the output log |

### Changes {#p4-034-readiness-files}

- `ide-language-api`: `ServerReadiness::Message`, contract 3.30.
- `ide-languages`:
  - `lsp/readiness.rs`: the `Message` state and a small `*` pattern matcher.
  - `lsp/manager.rs`: a readiness message is applied and still logged.
  - Fake server: `--loading log`.
- Providers: cpp (clangd `first`), javascript (progress title, `first`), python (`Message`).
- Core:
  - `ai_citations.rs`: closed files are read on a worker.
  - `architecture.rs`: graph groups come from the rules the check read on its worker, so `architecture_graph` reads no file.
- ADR 0111, architecture/languages.md, architecture/ai.md and limitations.md updated. Residuals are carried to P4H-004 (readiness) and P4H-009 (change impact, owner-thread work).

### Evidence {#p4-034-readiness-evidence}

| Check | Result |
|---|---|
| `refactoring_real` (ignored, real servers): `pyright_first_rename_after_opening_is_complete`, `typescript_first_rename_after_opening_is_complete`, `typescript_without_a_project_is_refused`, `clangd_first_rename_after_opening_is_complete`, `clangd_without_a_compile_database_is_refused` | All pass with the fix |
| The same five with the old declarations | 3 fail: TypeScript proposed a 1-file rename for 121 files, and the two no-project cases were not refused. The Pyright and clangd-with-database cases pass either way, because Sorite's own start sequence does not hit their window on this VM; the fake-server test covers the `Message` logic |
| `semantic_readiness::a_server_that_only_logs_when_it_has_listed_the_project_is_not_ready_before` | Refused before the log line, complete after it; the line is in the output |
| Tracker unit tests (`a_message_server_…`, `glob_matches_stars_anywhere`) | Pass |
| Citations: `quick.pending()` right after `check_citations` with a closed file | The verdict is `Checking` until the worker answers |
| Architecture: the rules file is removed after the check and the graph is rebuilt | Groups unchanged, so no file was read |
| Language suites (language API, languages, Python, JavaScript and C++ providers; core semantic, semantics, languages, refactoring_ops) | Pass (Linux) |

Not yet run then: Windows and macOS (CI dispatched with this push), and JDT LS against a real server.

### Extended run on Windows and macOS

Run 51459522386 on `b97c8f5` (tier extended, real tools on Windows and macOS, dispatched 2026-12-23 23:03Z):

| Platform | Result |
|---|---|
| Windows | Rust, native workflows, WebView candidate and real tools for JavaScript, languages (including the readiness real-server tests), Java and tests-debug pass. Real tools for C++ failed in one test, `meson_and_make_projects_build_test_and_run`: discovery after `meson setup` timed out after 60 s |
| macOS | Real tools for JavaScript, languages, Java and tests-debug, and the WebView candidate pass. Rust, native workflows, the preview host and real tools for C++ were cancelled without ever getting a runner, so they are **not run** and not passed |

**The Windows C++ failure.** This is the intermittent Windows C++ discovery timeout carried since P4-015. The cause is in the test, not the product. When the watcher reports the build files `meson setup` wrote, discovery stops and leaves itself to be asked for again (`rediscover_projects`, which the tasks view drives). On Windows that report can arrive after the test's single `request_projects`, so nothing asked again and the state stayed `NotRequested` until the timeout. The test now asks again while it waits, as a consumer does, and the 60 s limit is unchanged. It passes on Linux (7 of 7). The Windows confirmation waits for the next extended run.

macOS Rust, native workflows, the preview host and C++ real tools still need a run with runners. That is required before final Phase 4 acceptance.

## P4-034A: External-agent MCP dogfooding pilot {#p4-034a}

Owner request 2026-12-24 02:44Z. Built on `88c1540` (after AW-012), Linux VM (kernel 6.18, Xvfb, Mesa llvmpipe), rustc 1.97.0, Claude Code 2.1.357, MCP 2026-07-28. Design and decisions: [specification](../architecture/platform/external-agent-dogfooding.md#p4-034a-implementation), [ADR 0112](../adr/0112-external-agent-mcp-dogfooding.md) (still proposed: returned for owner review). Setup: [Using Sorite from Claude Code](../development/dogfooding.md#claude-mcp).

### Changed files {#p4-034a-files}

- `tools/dev-mcp` (new crate `sorite-dev-mcp`): MCP server, disposable instance, CLI fallback; `tests/protocol.rs` (opt-in).
- `apps/desktop/src/agent_bridge.rs` (new, `dev-agent-bridge` feature), `app.rs`, `main.rs`, `Cargo.toml`; `ai_workbench_ui.rs` external-run card with **Stop**.
- `ide-ai`: `AgentRequest::Cancel`, `ExternalAgent::offer_tools`, `IsolatedAgent`/`IsolatedToolSource::spawn_waking`.
- `ide-core`: `ai_interop.rs` (catalogue, ownership, staleness, AI and sharing gates, cancel, end-all, no polling), `ai_agent_runs.rs`, `capabilities.rs` (`caller_staleness`), `session.rs` (AI off ends external runs), `ai_tools.rs` and `ai_host.rs` (diagnostics wording).
- `ide-workbench` `model/agents.rs` (`ExternalRow`).

### Seam audit {#p4-034a-audit}

| Requirement | Before | After |
|---|---|---|
| Same dispatch as internal agents | yes (`call_capability`, `ToolSession`) | unchanged; catalogue projected from the registry |
| AI on/off lifecycle | not checked | start refused while off; turning off ends runs |
| Sharing without request preview | default sharing (Granted) allowed reads | explicit grant on every folder required |
| Writer ownership | none | held and released like internal runs; both exclude each other |
| Staleness | none | AW-012 revision vector, shown on the card |
| Agents window | not shown | card with origin, step, calls, folders, **Stop** |
| Cancel one call | not possible | `AgentRequest::Cancel`, late result dropped |
| Idle cost of a waiting run | 50 ms poll | woken by the adapter thread |

### Claude connection {#p4-034a-claude}

- `claude mcp add --scope local sorite-dev -- <wrapper>` then `claude mcp get sorite-dev`: **Status: Connected**. Wire log: `server/discover` (protocol 2026-07-28, client `claude-code`), `subscriptions/listen` (answered -32601, Claude continued), `tools/list` answered with 12 tools in 75 to 245 ms. Temporary folder removed afterwards; the local registration was removed.
- **Blocker.** A model session (`claude -p --strict-mcp-config --mcp-config …`) showed the server connected but answered "Claude Code isn't signed in inside this container", at zero cost. This session cannot load an MCP server mid-session. So no tool call was made by Claude; every tool call below ran through the CLI fallback on the same adapter and dispatch.

### Dogfooding results (CLI fallback) {#p4-034a-dogfooding}

Rust fixture (`fixtures/docs-workspaces/rust`), `--share --trust`, `cli script`:

| Call | Result |
|---|---|
| `project_info`, `list_files`, `indexed_symbols with_vat`, `search_text with_vat`, `read_range` | answered (148, 41, 20, 21 ms; reads 15 ms warm) |
| `diagnostics src/lib.rs` (not open) | answered "No problems." although nothing had checked it: **defect, fixed** |
| `definitions`, `references` | refused: "the file is not open in the editor; definitions and references need its language server" (missing capability, see recommendations) |
| `read_range` with a `caller` field | refused: unknown field |
| `run_task` | refused: proposes or acts, not callable as a query |
| absolute path, `..` path | refused |
| first `indexed_symbols` in a cold instance | refused "index or folders changed during the lookup; ask again" (correct; led to script mode) |
| 25th call in one run | run ended at its 24-call limit; client was told only "the run ended": **defect, fixed** (reason relayed) |
| read without `--share` | succeeded before the fix: **security defect, fixed** (now refused) |

### Defects and regression tests {#p4-034a-tests}

| Found | Test |
|---|---|
| reads under default sharing | `ai_interop::an_external_agent_reads_only_with_the_sharing_permission`; `sorite-dev-mcp protocol::without_the_operators_sharing_grant_nothing_is_served` |
| AI setting ignored | `ai_interop::turning_ai_off_ends_external_runs_and_none_starts_while_off` (found by the desktop card test failing) |
| no ownership between external and internal writers | `agent_ownership::an_external_agent_and_an_internal_writer_exclude_each_other` |
| catalogue and handler parity | `ai_interop::the_catalogue_is_the_registrys_query_tools_and_calls_reach_the_same_handlers` |
| cancel one call | `ai_interop::an_external_agent_cancels_its_own_call_and_gets_no_late_result` |
| 50 ms polling | `ai_interop::a_waiting_external_run_costs_no_polling_and_its_agent_wakes_the_host` |
| misleading diagnostics | `ai_tools::diagnostics_of_an_unchecked_file_say_it_was_not_checked` |
| card and Stop | desktop `an_external_agent_run_is_shown_and_stopped_from_the_agents_window` |
| bridge framing, one call at a time, oversized lines, disconnect | desktop `agent_bridge` unit tests (3) |
| protocol: discover, initialize, list, calls, forged field, unknown/nameless tool, bad version, malformed JSON, approval method, concurrent call, disconnect cleanup | `sorite-dev-mcp protocol::handshake_listing_calls_refusals_and_cleanup` (opt-in: `SORITE_DEV_MCP_SORITE=… xvfb-run cargo test -p sorite-dev-mcp -- --ignored`, 2 of 2 pass) |

`foundations` now runs with AI on and still starts nothing while idle.

### Measurements {#p4-034a-measurements}

Release build, Xvfb, `fixtures/docs-workspaces/rust`, `--share`; process-tree PSS from `smaps_rollup`, CPU over 10 s after 15 s idle. Advisory.

| | Plain Sorite (same binary, no flag) | Through the adapter |
|---|---|---|
| Processes | 1 | adapter + Sorite |
| PSS | 168.6 MiB | 1.2 MiB + 168.6 MiB = 169.8 MiB |
| Threads | 22 | 4 + 24 |
| Idle CPU | 0.0% | 0.1% (43.9% before the polling fix) |

Connect to first tool list 75 ms (`server/discover` 2 ms). `read_range` 15 ms median, p95 40 ms, max 99 ms (15 calls); `search_text` 16 ms median (8 calls). Disconnect to adapter exit 66 ms; temporary folder removed; Sorite process gone. A default build (`cargo build -p sorite-desktop`) contains no bridge strings, so there is no adapter thread, process, pipe or polling unless built with the feature and started with `--agent-bridge`. Language services and the index are the instance's own: the adapter never starts a second one, and calls in one instance reuse them (warm `indexed_symbols` 20 ms).

### Verification {#p4-034a-verification}

Linux: ide-core AI, agent, capabilities, extension and foundations suites (35 targets, 237 tests) and lib (288); ide-ai 54 plus integration; ide-workbench 347; desktop 285 without and 288 with the feature (one known load-flaky change-requests test passed on rerun); `sorite-dev-mcp` unit and opt-in protocol tests; clippy `-D warnings` for Linux and `x86_64-pc-windows-gnu`, with and without `dev-agent-bridge`. A later full fast-tier run found that `access::the_check_is_the_only_place_that_decides` failed: the explicit-sharing check read the trust decision outside `access.rs`. Fixed with EM-011 (`Ide::sharing_explicitly_granted`). Windows and macOS were **not run** for this package; the adapter's process handling (environment allow-list, kill on timeout) is written for all three but verified only on Linux.

### Limitations and recommendations {#p4-034a-limits}

- No Claude-driven tool call yet (sign-in blocker above). Recommended next: one session where Claude Code is signed in, recording its calls through the same adapter.
- Read-only: no proposals, approvals or native observation over MCP. Screenshots over MCP are not implemented.
- `definitions` and `references` need the file open in the editor. Recommend one shared, Query-class "open for analysis" capability (bounded, no editor tab) rather than an MCP-specific workaround.
- An external run is capped at 24 tool calls and 10 minutes (built-in limit); the adapter exits after a run and the client must reconnect. Raising the cap for dogfooding is an owner decision.
- One call at a time, one client, one instance per connection; a cold instance may refuse the first index lookup until the index settles.
- `subscriptions/listen` is not supported; `notifications/tools/list_changed` is sent on the request stream instead.

### Owner decision (2026-12-24) {#p4-034a-owner}

Accepted by the owner (Rowan, 2026-12-24 07:58Z) as a bounded development-only pilot, together with ADR 0112, within the limitations above.
- Claude-driven MCP execution is unverified; the handshake and same-dispatch CLI execution count as preliminary interoperability evidence. Dogfooding continues through the CLI fallback until an authenticated Claude session is available.
- The shared open-for-analysis capability is approved: analysis leases without editor tabs on the existing document, language-service and readiness architecture, with trust and sharing preserved, cancellation, expiry and reclamation, and no AI-specific store. Configurable bounded development-session limits are to be evaluated, keeping hard ceilings, deadlines, cancellation and budgets. Both are queued as P4-034B.
- An Agent Effectiveness Benchmark specification is added to Phase 4H (P4H-018).
- Production MCP exposure and expanded execution authority stay separately gated.

## P4-034B: Open for analysis, waiting, and development-session limits {#p4-034b}

Owner requirements: [EM-016 decision](./extension-management-validation.md#em-016-owner). Design: [files open for analysis](../architecture/ai.md#open-for-analysis), [waiting](../architecture/ai.md#agent-waits), [development sessions](../architecture/platform/external-agent-dogfooding.md#p4-034b).

### What was built

- `analysis_leases.rs`: leases on the session's own documents, behind the shared Query-class tool `sorite.open_for_analysis`. No document store, index or server of its own.
- `tool_waits.rs`: one mechanism for every call that waits, replacing the one made for test results. It now covers debugger stops, stacks, scopes and variables, analysis, diagnostics, project files, profiles, artifacts and HTTP. Waiting tools have a 60 s limit; the wait itself ends at 45 s with an answer.
- `lsp/save_check.rs` and provider contract 3.31 (`ServerConfig::save_check`): whether the check a server runs after a save covers the current text.
- `sorite-dev-mcp --calls/--minutes`, with Sorite's ceilings of 120 calls and 30 minutes.

### Dogfooding {#p4-034b-dogfooding}

Debug build of this package on Linux (Xvfb), rust-analyzer 1.97.0, through the adapter's MCP server with a scripted client. The workspace was a disposable copy of three Sorite crates (`ide-text`, `ide-contracts`, `ide-language-api`), shared and trusted by the operator. No model was involved, so this says nothing about AI productivity.

The work: rename a public function in one file on disk, see what breaks, fix it, add a module, move it, add a crate that uses it. Files were changed by another program (a shell), as an external agent would.

| Observed | Result |
|---|---|
| First `open_for_analysis` with `wait` (cold server) | 14 to 16 s, one call |
| References and symbols after the file changed on disk | current text, 20 to 50 ms |
| `diagnostics` after the rename | "No problems.": **defect, fixed**. rust-analyzer only finds these errors through `cargo check`, which nobody had asked for. Now the five uses and the broken import are listed, 0.4 s |
| `project_info` right after adding a crate | the project list from before the change: **defect, fixed** with `wait` |
| A file that was moved away | refused: "its analysis ended: the file was deleted" |
| Definition and references across the new crate | correct |
| Calls for the whole task | 24, exactly the production limit, before any test or debugger work |

Found while writing the tests:

- `tests_results` with `wait` was cut off with an error at the tool's 5 s limit. Fixed by the 60 s limit.
- The error for a leased file that cannot be read contained its absolute path. Fixed.
- A call that waited would have been answered after the person interrupted or took over the session. Now refused.

### Development-session limits {#p4-034b-limits}

**Defect found and fixed.** Until this measurement, `--calls` above 24 and `--minutes` above 10 were accepted but had no effect. The agent registry lowered every external agent to the built-in agent's limits. The first version of this section missed it, because its task ended after exactly 24 calls and the test only tried a lower limit. The registry now takes the ceiling from the host for a development session. `ai_interop::a_higher_limit_counts_only_as_far_as_the_persons_budgets_allow` and the adapter's end-to-end test (26 calls allowed, the 27th refused) cover it. An external agent without that choice still gets 24 calls and 10 minutes.

A scripted client then did a cross-file rename again and again in one shared trial folder (the three Sorite crates above, debug build, Linux VM, rust-analyzer). Each round is 8 calls: search, references, read, waiting diagnostics, open a second file, all diagnostics, waiting diagnostics, definition.

| | Default limits | `--calls 120 --minutes 30` |
|---|---|---|
| Rounds finished | 2 of 3 planned | 8 of 8 |
| Calls answered | 24, then refused | 66, none refused |
| Time spent waiting for answers | 17.4 s | 23.0 s |
| of which the first file (cold server) | 13.8 s | 13.7 s |
| Median call | 38 ms | 37 ms |
| Diagnostics that waited for `cargo check` | 0.3 to 1.6 s | 0.3 to 2.9 s |
| Text returned | 15 KB | 33 KB |

| Limit | Default | Most a development session gets | When reached |
|---|---|---|---|
| Calls | 24 | 120 | "the run reached its tool call limit"; the run ends and the adapter exits |
| Time | 10 min | 30 min | "the run reached its time limit"; likewise |
| One answer | 32 KiB | the same | cut, and marked as cut |
| All answers | calls × the per-call limit | grows with the calls | "the run reached its size limit" |
| At once | 1 (adapter), 4 a caller (Sorite) | the same | refused at once, never queued |
| Per minute | 120 calls a caller | the same | refused with the reason |

A cancelled call still counts as a call. A client that reconnects gets a new disposable Sorite and a new run, not more calls in the old one, and only its operator can start it. One workload does not show an optimum, so the ceiling of 120 stays a judgement. Production defaults are unchanged; changing them needs a separate decision.

**MCP and CLI.** Six calls (files, search, a read, a refused path outside the folder, project information, definitions) gave the same text and the same refusals through the MCP server and through `cli script`.

### Waiting: what was evaluated

| Operation | Decision |
|---|---|
| Debugger stops and reads, profiles, artifacts, HTTP approval and result, tests, analysis, diagnostics, project files | wait through the shared mechanism |
| Definitions and references | already answer when the server does; now say when the server was still loading |
| Commit proposals | no wait: a person's decision that may never come, and nothing depends on it |
| Task results | no wait: an agent's own task run already answers when the task ends |

### Safeguards of 2026-12-25 {#p4-034b-safeguards}

| Requirement | What holds, and the test |
|---|---|
| One identity per file | another spelling and an overlapping folder give the same document; links are refused: `analysis_leases::a_file_has_one_identity_whatever_it_is_called` |
| Shared ownership | two leases and the editor on one file with unsaved text, while the file changes on disk: releasing both leases sends no `didClose`, keeps the text and shows the usual conflict: `…releasing_a_lease_leaves_the_persons_document_and_conflict_alone` |
| No answer from older text | every open file of the server is compared on a worker first: `…an_answer_waits_for_the_other_files_the_server_has`. Refused when that cannot be done in time |
| Restart | the server dies while a call waits; the lease stays, nothing says "No problems.", and the next answer is current: `…a_lease_survives_its_server_restarting` |
| Debugger waits | a stop before the call is given once and to its own operation; the next step is refused until the last stop's location has arrived, so a late answer cannot be mixed up; ending the program ends the wait: `agent_observe::a_stop_reported_before_the_wait…`, `…the_next_step_waits_until…`, `…a_wait_ends_when_the_debugged_program_does` |
| One folder for agent and Sorite | end to end with rust-analyzer: an edit that breaks another file, its fix, a renamed file, a deleted file and a new crate each show in the next answer; afterwards the folder holds exactly what the "agent" wrote (and `Cargo.lock`): `sorite-dev-mcp protocol::a_trials_folder_is_shared…` |
| Which folder is refused | unmarked, another trial's, relative or linked path, in a checkout (also a worktree), a link that leads outside, Sorite or the adapter inside it: `sorite-dev-mcp` unit tests |

Found by the end-to-end test: a waiting question about one file could end early when another open file changed on disk during the check. That is why all files of the server are compared now.

The lease tests (32 runs, four at once) and the debugger tests (12 runs, three at once) had no failure.

### Tests {#p4-034b-tests}

| Requirement | Test |
|---|---|
| no tab, one document, shared server, equal for two callers | `analysis_leases::a_leased_file_is_answered_by_the_shared_server_and_shows_no_tab` |
| changes on disk, unsaved text, bounds, expiry, release, cancellation, trust and sharing, external agents | the other `analysis_leases` tests (17 in all) |
| "No problems." only after the check | `analysis_leases::no_problems_is_only_said_once_the_servers_check_covers_the_text`, `…a_check_still_running_at_the_bound…`; with real tools `rust_real::rust_analyzer_and_cargo_check_answer_for_files_changed_by_an_agent` |
| project files | `analysis_leases::a_waiting_project_question_reads_the_project_files_again` |
| leases end with the run, and only that run's | `agent_runs::files_opened_for_analysis_end_with_the_run_that_opened_them` |
| stop reports in one operation, bound, cancellation, no lost report | `agent_observe::waiting_for_a_stop_is_one_operation…`, `…ends_at_its_bound_and_when_cancelled…` |
| nothing delivered after interrupt, take-over or end | `agent_observe::a_waiting_read_is_refused_once_the_person_steps_in` |
| profiles, artifacts, HTTP | `agent_inspect::waiting_for_a_capture…`, `agent_http::waiting_for_an_approval…` |
| session limits | desktop `session_limits_have_a_ceiling…`; `sorite-dev-mcp protocol::a_session_ends_at_the_operators_limit…` |

The lease tests also ran 36 times with three copies at once, without a failure.

### Security

- Reads only: the tool is Query class, with trust and sharing checked on every call, and withdrawn permissions close the files.
- Asking for diagnostics with `wait` makes the language server run its check, which can run build scripts. It is the same process and the same check that a save starts, and only where the folder's trust already lets that server run. An agent with only Sorite's tools cannot change a file first: its proposals still need the person.
- No new process, listener or authority. The bridge feature is still absent from default builds.

### Verification {#p4-034b-verification}

Linux, 2026-12-25, with the safeguards: `ide-core` 1,282 tests in all its targets, none failed; `ide-ai`, `ide-language-api`, `ide-languages`, `ide-extensions`, `ide-workbench` and `sorite-perf` pass; desktop 291 with the bridge feature; `sorite-dev-mcp` 3 unit tests and 4 of 4 with a real instance; the tool tests 106. Clippy with `-D warnings` for Linux and `x86_64-pc-windows-gnu`. The waiting tests ran ten more times in four targets at once, without a failure. An earlier full run found one failure, the list of the session's fields (`subsystems`), where the lease table is now recorded with its reason. Windows and macOS runs come from CI and are not claimed here.

[Extended run 51695494915](https://github.com/rowan-smith/sorite/actions/runs/51695494915) on `9f7fe854`: every selected job passed on Linux, macOS (both architectures' builds, the Rust tests, the preview host and the WebView candidate) and Windows, except one test in Rust (windows-latest): `analysis_leases::a_waiting_project_question_reads_the_project_files_again` timed out waiting for the projects. Two causes, both corrected:

- Harness race: the watcher reported the last edit of `Cargo.toml` only after the test's cancelled question. That report drops the discovery under way, and consumers ask again; the test did not. It now does, and also checks that cancelling the question itself does not stop the read.
- Product defect found while tracing it: the same report arriving *during* a waiting `project_info` ended the wait with "projects have not been discovered yet". The wait now asks for the next read, within its bound. Reproduced and covered by `analysis_leases::a_waiting_project_question_survives_a_dropped_read`, which fails without the change.

No time limit was changed. The corrected test has not yet run on Windows; the next extended run covers it.

### Limits

- The comparison with disk runs on a worker. Checking a path's identity (the existing containment check, and resolving its real name) still reads file metadata on the session's thread, as for every other agent tool.
- The trial folder is not a sandbox: the agent, Sorite and its language servers have the operator's rights. Hidden checks have to stay outside the machine or container the agent runs in.
- Claude-driven MCP is still unverified (no signed-in client here). The evidence above is from a scripted MCP client and the CLI fallback.
- `cargo check` progress carries no save number. If a check that was started before a save reports its beginning just after it, that check is taken for the new one. rust-analyzer restarts the check on every save, so the answer could miss problems only in the moment between the two.
- With `checkOnSave` switched off in rust-analyzer, a waiting `diagnostics` takes the full 45 s and then says that `cargo check` has not finished.
- Without `wait`, a change in a file that is not open is not known to make the last check outdated.

## P4-035: extension API maturity {#p4-035}

Done 2026-12-25, in parts A to F. What was not delivered is in the [requirement list](#p4-035-requirements).

| Part | State |
|---|---|
| A. Local packages, author commands, authoring guide, versioning policy | delivered below |
| B. Cancelling one model provider's requests; workspace switch lifecycle | delivered below |
| C. Extension profiles and recommendations | delivered below |
| D. Appearance and icon packs | delivered below |
| E. Contribution points, grouped code actions, feature owners, language versions | delivered below |
| F. What framework modules contribute (carried from P4-020 to P4-022) | [done](#p4-035-frameworks); templates and inspectors carried |

### Part A: local packages {#p4-035-packages}

Decisions: [ADR 0113](../adr/0113-local-extension-packages.md) (proposed). Code: `ide-extensions::package`, `ide-core` `extension_packages.rs`, `ide-workbench` `model/extension_packages.rs`, the Extensions tool window. No new dependency, process, listener or permission.

| Requirement | Evidence |
|---|---|
| Install from a local file, person-confirmed, listing what it adds | `extension_packages::a_package_is_reviewed_installed_replaced_and_removed_without_a_restart`; native `an_extension_package_is_installed_and_removed_through_native_prompts` |
| Integrity | `package::content_that_is_not_what_the_listing_says_is_damaged`, `…a_package_that_changed_after_the_check_is_not_installed` |
| Hostile packages: traversal, names, links, oversized, cyclic | `package::names_that_escape_or_differ_between_platforms_are_refused`, `…links_are_refused`, `…oversized_packages_are_refused_by_what_comes_out`, `…packages_that_require_each_other_fail_without_affecting_others`; 3,000 mutated archives in `…damaged_archives_are_refused_without_a_trace` |
| No inherited permissions | `extension_packages::permissions_are_never_inherited_by_name_and_kept_by_the_same_package`, `package::a_removed_installation_leaves_no_grants_for_the_next_one` |
| Deactivation first; dependents named and brought back | `extension_packages::dependents_are_named_first_and_come_back_with_a_version_that_suits_them` |
| Failure and crash | `extension_packages::a_package_that_changed_since_the_review_leaves_everything_as_it_was`, `package::a_crash_leaves_the_old_files_or_the_new_ones`, `…another_running_change_is_neither_disturbed_nor_joined` |
| A person's own files are kept | `extension_packages::a_folder_a_person_made_is_kept_when_it_is_removed_or_replaced`, `package::removing_a_linked_folder_leaves_what_it_points_to` |
| Manifest compatibility matrix | `extension_packages::every_supported_manifest_format_installs` (formats 0 to 6) |
| Validation command and guide | `sorite --check-extension`, `--pack-extension`; [Write an extension](../guides/extension-authoring.md), whose example is tested by `…the_guides_example_packs_installs_and_works` |

Found on the way:

- A manifest of a newer format was reported by the first key this build could not read, not by its format. The format is now checked first.
- The review kept no memory of why a package was refused once the person pressed Install; a package for another extension API would have been installed as Incompatible. It is refused now, before anything is written.

**Unified UI.** Built on the shared dialog, tokens and Extensions tool window; one command (`extensions.installPackage`) with the toolbar button; the state shown is the core's; progress and errors appear in the tool window. Editor state is kept through install and removal. The WebView workbench is unchanged.

**Limits.** Packages are not signed, so replacing an extension asks for its permissions again. Work of an extension's dependents is asked to stop but not waited for before the files move. Another open Sorite window sees the change at its next start. No file type is registered with the operating system. The crash test recreates the folder states a crash leaves; no process was killed in the middle of a rename.

**Verification (Linux, 2026-12-25).** `ide-core` 1,292 tests in all its targets: one failed at first, the list of the session's fields, where the package state is now recorded with its reason; that test passes since. `ide-extensions` and `ide-workbench` pass. Desktop 292 with the bridge feature: one failed at first (a number without a token or a reason in the toolbar) and passes since. Clippy with `-D warnings` for Linux and `x86_64-pc-windows-gnu`, the docs build, the reference check and the test tiers pass. Windows and macOS runs come from CI and are not claimed here.

### Part B: one provider's requests, and workspace switches {#p4-035-lifecycle}

Closes the EM-011 limit and the two owner requirements of 2026-12-24 (see the [EM-013 owner decisions](extension-management-validation.md#em-013-owner)). Code: `AiRegistry::set_providers`, `AiService::set_providers`, `AiSession::follow_providers`, `extension_scopes.rs`. No new setting, prompt or permission.

| Requirement | Evidence |
|---|---|
| Disabling one model provider kind cancels only its requests; the service, audit, token budget, other requests and clients stay | `service::turning_a_provider_kind_off_ends_only_its_own_requests`; through the extension, with real loopback connections, `extension_ai::disabling_a_provider_ends_only_its_requests` |
| Late output of a cancelled request is not delivered | both tests above; the reason is the only event that arrives |
| Its grants end, and an open preview for it closes | the service test; `AiSession::follow_providers` |
| A kind that returns with settings that are not valid stops nobody else | `service::a_kind_that_returns_misconfigured_does_not_stop_the_others` |
| The disable plan names its running requests, like every other owned operation | `extension_ai::disabling_a_provider_ends_only_its_requests` |
| A workspace switch stops only affected owned work, keeps unsaved edits, earlier results and settings, drops late results, asks nothing and says why | `extension_disable::a_workspace_switch_stops_only_the_affected_work_and_says_why` |

Changes a person sees:

- A request that Sorite ended itself now says why: *Cancelled: the model provider `local` is off: its extension `sorite.local-models` is disabled*, or *Cancelled: the workspace or its permissions changed*. A request the person cancelled still reads *Cancelled*.
- Disabling a model provider in the Extensions view while it is answering asks first, as disabling any extension with running work does. A workspace switch never asks; it leaves a notice such as *Stopped run "build": Example is off in this workspace.*

Found on the way:

- Before this change, disabling a provider dropped the service while the chat was waiting for an answer, so the chat never got an end for that request.
- A workspace without a definition is known by its first folder. Moving another folder to the front, or saving a definition, changed which preferences and grants belonged to the workspace, but they were applied only when a folder was next added or removed. They are applied at once now.

**Limits.** Opening another folder still ends every AI request of the previous workspace, whichever provider it uses, because its context may be sent only from there. Registering an adapter's provider kind no longer disturbs running requests.

**Verification (Linux, 2026-12-25).** `ide-core` 1,294 tests in all its targets, `ide-ai` service tests, `ide-workbench` and the desktop tests with the bridge feature pass; clippy with `-D warnings` for Linux and `x86_64-pc-windows-gnu` is clean. Two tests that expected a bare *cancelled* after a permission or workspace change now expect the reason as well. Windows and macOS runs come from CI and are not claimed here.
### Part C: extension profiles and suggestions {#p4-035-profiles}

Decisions: [ADR 0114](../adr/0114-extension-profiles.md) (proposed). Code: `/extensions/profiles.toml`, `ide-extensions::profiles`, `ide-core` `extension_suggestions.rs`, `ide-workbench` `model/extension_profiles.rs`, `extension_profiles_ui.rs`, schema `sorite-extensions`. No new dependency, process, listener or permission. The manifest format does not change.

| Requirement | Evidence |
|---|---|
| Bounded, strict, acyclic, deterministic catalogue | `ide-extensions` `tests/profiles.rs` (7 tests: composition, cycles, sizes, unknown keys, versions, partial facts) |
| Only delivered extensions are named; published table is current | `tools/docs/reference.py --check` in CI, `test_a_profile_names_only_bundled_extensions` |
| EF Core and Minecraft (Paper in Maven, Fabric in Gradle) from package facts, polyglot folder | `extension_suggestions::a_package_fact_suggests_an_extension_once_and_a_person_turns_it_on` |
| Detection does not need the suggested extension; file names are weak | `…a_language_that_is_off_is_found_by_file_names_only` |
| Follows manifest changes; disables nothing | `…suggestions_follow_the_manifest_and_disable_nothing` |
| Dismiss, never here, reset; kept over a restart and per workspace | `…putting_a_suggestion_away_lasts_as_long_as_the_person_said` |
| Repository advice changes no setting; other keys refuse the file | `…a_repositorys_advice_changes_nothing_by_itself` |
| One notice per workspace, none for weak matches | the first two tests above |
| Review, turn on selected in a scope, import with a preview, export | `ide-workbench` `tests/extension_profiles.rs`; native `a_suggested_extension_is_turned_on_from_the_profiles_page` |

Found on the way:

- The Entity Framework module reported `PackageReference Microsoft.EntityFrameworkCore` when a project referenced only a package of that family. It now says `Microsoft.EntityFrameworkCore*`.
- When a folder is polled, a project file edited before the first round of polling was finished is not noticed as an edit. That is the documented baseline rule. The status now counts rounds (`WatchStatus::polls`), so a test waits for the round and not for a time.

**Unified UI.** The page replaces the list inside the Extensions tool window with the shared breadcrumb, dialogs, tokens and icons. Command `extensions.showProfiles` is in the shared table, the palette and the inventory. The WebView frontend is frozen and unchanged.

**Verification (Linux, 2026-12-25).** `ide-core` 1,303 tests in all its targets: 1,302 passed at once. `writers_are_enumerated_and_agents_only_propose` failed because the new module writes the person's profile files; it was reviewed, listed and re-run. Only a person's action reaches those writes. `ide-extensions`, `ide-workbench`, `ide-schemas` and `ide-lang-dotnet` pass; desktop 293. Clippy with `-D warnings` for Linux and `x86_64-pc-windows-gnu`. Documentation build without broken links.

**Not delivered or not verified.** Profiles in third-party manifests; advice on unused extensions; detection results kept over a restart; measurements of the time to a suggestion and of idle use (Phase 4H, P4H-001). NeoForge is matched by its library dependency only, not by its Gradle plugin. Version ranges are supported by the format, and no bundled profile uses one yet. Not yet run on Windows or macOS.

### Part D, first half: icon packs {#p4-035-icon-packs}

Decisions: [ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md) (accepted 2026-12-11); differences from the specification are listed in [as built](../architecture/appearance-packs.md#as-built). Code: `ide-svg` (leaf crate), `ide-extensions` manifest format 6, `ide-core` `icon_packs.rs`, `icon_images.rs`, `appearance_packs.rs`, `appearance.rs`, `ide-workbench` `model/file_icons.rs` and `model/settings.rs`, `apps/desktop/src/pack_icons.rs`. New dependencies: `resvg` with `usvg` and `tiny-skia` ([record](../development/dependencies.md#svg-icons)), approved with ADR 0065. No new process, listener or permission.

| Requirement | Evidence |
|---|---|
| Strict SVG subset, bounded work | `ide-svg` `tests/icons.rs`, `tests/svg_fuzz.rs` (found one hang, fixed) |
| Manifest format 6, refused in older formats, schema | `ide-extensions` `tests/metadata.rs`, `tests/manifest_fuzz.rs`; `ide-schemas` `tests/real_files.rs` |
| Selected pack, the pack it extends, then built-in, tier by tier | `icon_packs::every_tier_asks_the_pack_then_the_one_it_extends_before_the_next` |
| Never used in part; reported before installing | `…a_pack_with_a_mistake_is_not_used_in_part`, `…packages_say_what_is_wrong_with_their_icons_before_they_are_installed` |
| Choice kept while the extension is away | `…a_chosen_pack_answers_until_its_extension_goes_and_again_when_it_returns` |
| High contrast takes only what was made for it; protected icons stay | `…high_contrast_takes_only_what_was_made_for_it`; the refusal of protected glyphs is part of `…a_pack_with_a_mistake_is_not_used_in_part` |
| Bytes checked are the bytes drawn; links not followed | `…links_out_of_the_extension_are_not_followed`, unit tests of `icon_images` |
| Mapping files from strangers | `icon_packs::tests` (3,000 inputs per run, 1,000,000 in the scheduled run) |
| Drawn in the native window and released afterwards | native `a_chosen_icon_pack_is_drawn_and_leaves_nothing_behind`; screenshot scene `guides/extensions/icon-pack` |

**Measured** (development machine, release build, one run of `measure_a_pack_at_its_limits`; advisory). Resolution of one item: 139 ns built in, 170 ns with a pack of 8,192 entries (target 1 µs). Choosing that pack with 1,000 files until its tables are ready: 9.3 ms (target 50 ms). Reading, checking and drawing 1,000 small icons at 32 px: 38 ms in all (target 2 ms each). Process memory: 1.6 MiB more with the tables, 1.9 MiB with the images (target 2 MiB, which also counts textures; those were not part of this run). Not measured: scrolling a tree of 100,000 entries, live switch, texture memory, binary size.

**Verification (Linux, 2026-12-25).** `ide-core`: every target passes. `writers_are_enumerated_and_agents_only_propose` failed at first because a test helper that writes files stood outside the test module; it was moved, and the list of writers did not change. `ide-extensions`, `ide-contracts`, `ide-svg`, `ide-schemas` and `ide-workbench` pass; desktop 294. Clippy with `-D warnings` for Linux and `x86_64-pc-windows-gnu`. Documentation build without broken links. Not yet run on Windows or macOS.

### Sorite used by the development agent through the CLI {#persistent-cli}

Owner request of 2026-12-25: real use now, from the development session itself, without MCP registration, another Claude process or a sign-in workaround. Design: [persistent CLI](../architecture/platform/external-agent-dogfooding.md#persistent-cli). Code: `tools/dev-mcp/src/session.rs`, `tools/dev-mcp/dogfood.py`. No new dependency, listener, permission or backend.

**Tests.** `sorite-dev-mcp` unit tests (one session per folder, a stranger's folder is left alone, the lock goes with the process, bounded whole requests, short names), `a_session_answers_separate_command_lines_and_closes` against a real Sorite on Linux, `tools/ci/test_dogfood.py` (only tracked files reach the copy, links are not followed, nothing goes back). Not run on Windows or macOS; the Windows target is only compiled and linted. The first push (`f6ea0e49`) failed that lint because the check was run after the push; corrected in the next commit.

**MCP blocker.** Claude Code in this container has no signed-in account for model sessions of its own, and this session's tool list is fixed from outside. All figures below are CLI figures. There are no MCP figures.

#### First session: how colour themes work, before part D's second half

Build `f83eef6e` plus the session code, debug build, Linux, 4 cores, 15 GB, rust-analyzer 1.97.0. Trusted, shared, disposable copy of 2,884 files. The agent chose each call after reading the last answer; its record is `calls.jsonl`.

| Measure | Value |
|---|---|
| Copy and start until tools are listed | 0.6 s |
| First opened file until rust-analyzer was ready | about 103 s |
| Calls | 37, 1 refused (references asked while the server still loaded, 10 s limit) |
| Time waiting for answers | 111 s, of which 87 s for the cold start and 10 s for the refusal |
| Median answer | names 147 ms, references 550 ms, text 540 ms, lines 42 ms |
| Size of all answers | 64 KiB, half of it one `project_info` |
| Memory of rust-analyzer | 5.8 GB resident |

What was asked, and an independent check of each answer with `grep` and reading:

| Question | With | Answer | Check |
|---|---|---|---|
| Who uses the colours an extension theme inherits (`Theme::app`)? | Sorite, 1 call | One use outside `theme.rs`: `tokens::for_theme`, with three callers. The design for workbench colours follows from it | **Incomplete**: `grep` found two more uses in `apps/desktop-web`, a separate Cargo workspace the language server does not load. The answer did not say so |
| Where are contrast rules? | Sorite, 1 call | `tokens.rs`, a file the agent did not have in mind | right |
| Who reads the setting `high_contrast`? | Sorite, 2 calls, 0.7 s | 14 places, all of this field | right; `grep` for the word gave 19 lines, 8 of them other things with that name (the icon pack files, with many more, were filtered out by hand) |
| Who uses `editor_theme` and `theme_label`? | `grep`, 20 ms | 30 places | the same places from Sorite in 2 calls, 0.8 s |
| Where are contributed themes built? | Sorite, 3 calls, 0.8 s | `session.rs:4918` | right |

**What this says.** Once warm, reference questions were exact, and best where a name is common. For a unique name `grep` was as right and faster. The cold start costs more than all other calls together, so a session pays off for several questions, not for one. One of five answers was incomplete without saying so.

**What it does not say.** This is one agent, which already knew the code, on questions it chose itself. It is not a controlled comparison, and no productivity gain is claimed. Tokens and cost are not visible to the session and are not estimated. A controlled comparison needs independent agent sessions with and without Sorite; the infrastructure exists ([P4H-018](./agent-effectiveness-benchmark.md)), and its runs wait for the owner's approval of cost and data sharing.

**Defects found by use:**

| Finding | State |
|---|---|
| Places in files that are not open came without their source line (most of them), so each cost another read | Fixed for every agent: the lines are read on the scan worker, under the same sharing and exclusion rules, at most 1 MiB a file. `references_in_files_that_are_not_open_come_with_their_line` |
| Reference answers do not say that code outside the loaded project is not covered | The tool's description says it now. The answer itself cannot name what was left out yet |
| Text search skipped files over 256 KiB without a word; here that hid this ledger | Fixed: the answer counts them. `a_search_says_that_it_left_large_files_out` |
| Text search stops at 32 MiB read, reached in this repository, and cannot be limited to a folder | Open, P4H-009 |
| `project_info` is over 30 KiB here and cannot be narrowed | Fixed in P4H-018: `summary` and `project` |
| A reference question during loading fails after 10 s with a reason that does not mention loading | Open, P4-040 |

### Extended run on parts A to C {#p4-035-run-1}

Run 51706512195 on `0c318b58` failed. Rust tests on Linux passed. The macOS jobs were cancelled without a runner: **not verified**.

| Failure | Class | Cause and fix |
|---|---|---|
| WebView builds, WebView acceptance, unsafe boundary check | Harness | Lock files of the separate workspaces lacked the package reader's dependency; `bf817744` |
| Windows `results_asked_while_the_server_indexed_are_asked_again_when_it_refreshes` | **Product defect**, small | A server's refresh of one kind of result (colours, hints, lenses) also asked again for the other kinds that were still unanswered. `Ide::semantic_refreshes` now counts each kind. The fake server can leave a gap between its refreshes (`--refresh-gap`), so the old behaviour fails every time. The test's clock stands still, so a second try after two slow seconds is not counted as a refresh; the bounds became exact |
| Windows `agent_sessions_are_chartered_shown_and_controlled_natively` | Harness race | The plan's row arrived between the pointer's move and its press and moved the button away. Reproduced by delaying the plan; the test waits for the plan |

No time limit or budget was raised. Both fixes still need a Windows run.

### Extended run on icon packs {#p4-035-run-2}

Run 51717915808 on `f83eef6e`. Every Linux and Windows job passed except Linux Rust. Windows Rust passed, which confirms both fixes of the [run before](#p4-035-run-1) there. **macOS is not verified:** Rust, the preview host, the WebView candidate, the WebView build for Apple silicon and the native build for Intel were cancelled without a result, and the native build for Apple silicon had not finished when this was written. Only the WebView build for Intel Macs passed.

| Failure | Class | Cause and fix |
|---|---|---|
| Linux `turning_a_provider_kind_off_ends_only_its_own_requests` | **Product defect** | A cancelled request keeps its slot until its thread has ended. The scheduler counted the slot as free at once, so a request sent just after was refused ("4 AI requests are already running") instead of waiting. It now waits in the existing queue, and the ending thread frees its slot before it wakes the host. `a_request_after_cancelled_ones_waits_for_them_to_end` fails with that message on the old scheduler every time |

**Run 51724797819** on `3ae308d4`: every job passed, on Linux, Windows and macOS (Apple silicon and Intel), without a re-run of a failed test. This is the first complete macOS verification of parts A to C and the first half of D. Commits after `3ae308d4` are not covered by it.

### Part D, second half: colour themes {#p4-035-colour-themes}

| Requirement | Evidence |
|---|---|
| Format 6 only, checked before use, no `safety.*` roles | `colour_themes_need_format_6_and_name_colours`, `colour_themes_validate_from_format_6_on`, `a_colour_theme_keeps_what_it_sets_and_says_what_it_cannot`; manifest fuzz seed |
| Contrast on composed surfaces with fallback per role | `colours_that_cannot_be_read_give_way_to_the_built_in_ones`; `no_combination_of_colours_leaves_a_pair_unreadable` tries 1,200 random themes over all four kinds |
| Protected areas | `a_colour_theme_never_restyles_trust_or_questions` paints a theme that hides warnings and compares the fills below the banner, the status bar's trust item and the trust question; it fails with the protection off. The agent approval rows, session controls and provenance use the same function and have no fill test of their own |
| High contrast themes | `every_built_in_theme_passes_contrast_for_every_pair`: 7:1 for text and syntax colours, 4.5:1 for icons and focus rings, 3:1 for borders |
| Selection, disable and return | `a_colour_theme_is_chosen_and_gives_way_when_its_extension_is_off` |
| Authors | The example `fixtures/docs-workspaces/color-themes` passes `--check-extension` without a warning |

**Sorite used for this work.** A second session of the [persistent CLI](#persistent-cli), on a copy of `159fd268`: 17 calls, 4 refused, 97.1 s waiting, most of it two waits of 45 s for rust-analyzer.

| Question | Answer | Used for |
|---|---|---|
| Who draws banners (`style::banner`) | One caller | One place to protect all banners |
| Where a contributed theme goes (`ThemeContribution`, `ThemeKind`) | 8 places for the first | Themes pass through one function, which now checks them |
| Who reads `TEXT_PAIRS` | 4 places | Extending the table instead of adding a second check |

Once the server was ready, references took 0.3 to 2.5 s and agreed with a text search made separately. Names from the index answered in under 0.2 s while the server was still loading. What did not help: a question asked during loading was refused with only "content modified"; three were refused because I had not opened the file for analysis first; a text search reached its byte limit. There was no comparison run without Sorite, so this says nothing about time saved. Tokens and cost are not visible to the session.

**Finding for the owner.** Sorite Dark draws quiet text on a selected row at 3.5:1, and on a hovered row at 4.4:1, below WCAG AA's 4.5:1. The colours are the owner's reference and were not changed.

**Limits.** Checked natively on Linux only. The frozen WebView workbench lists the themes but draws their editor colours only. Sorite does not follow the system's high contrast setting.

### Part D, last piece: fonts and bundles {#p4-035-fonts}

| Requirement | Evidence |
|---|---|
| Installed families only, format 6, values in range | `font_profiles_and_bundles_need_format_6_and_stay_in_range`, `font_profiles_and_bundles_validate_from_format_6_on`; manifest fuzz seeds |
| Own choice over profile over default; hand-written nonsense left out | `own_choices_win_over_the_profile_and_the_profile_over_the_defaults`, `a_value_written_by_hand_that_cannot_be_drawn_is_left_out` |
| Bundle, disable, return, Sorite's own look | `a_bundle_chooses_theme_and_fonts_and_gives_way_when_its_extension_is_off` |
| Drawn in both text engines; missing and uneven fonts said once | `chosen_fonts_are_drawn_and_unusable_ones_are_said_once`, `installed_fonts_are_found_and_measured`, `an_unknown_font_changes_nothing_and_ligatures_can_be_off` |
| Settings preview and cancel | `fonts_preview_follow_the_profile_and_go_back_with_the_look` |

**Defect found and fixed.** While the extension of the chosen colour theme was off, every other appearance change was refused ("theme is not available"). A kept choice no longer blocks other changes; a new choice of a missing theme is still refused.

**Defect found by the core suite and fixed.** `the_history_follows_activation_errors_and_toggles` failed once. A missing language server is given up on a thread of its own. When that came before the first message was sent, the service was dropped together with its failure: nothing was reported, and every file opened later tried again. The service is kept now and reports once. The old order fails every time with the pause that forces it; `a_server_that_ends_before_the_first_message_is_reported_once` forces it with an event.

**Sorite used for this work.** A third session on a copy of `3ae308d4`: 5 calls, 2 refused. The symbol index found where the text size is declared (139 ms). A lookup was refused because the index was still changing, and a references question because I had not opened the file first. For how fonts are loaded I read the code instead.

**Limits.** Checked natively on Linux only. An editor size of exactly 14 cannot override a profile. The frozen WebView workbench does not use the font choices.

### Part E: colours for SQL and regular expressions {#p4-035-lexical}

Decision D-2 asked for lexical highlighting first. SQL files, SQL fences in Markdown, and annotated SQL and regex strings now have colours from the extension's own lexer. The design is in [language analysers](../architecture/language-analysers.md#lexical-highlighting).

| Requirement | Evidence |
|---|---|
| The lexer's token kinds through ADR 0073 | `line_by_line_agrees_with_the_whole_text`: 20,000 generated texts in five dialects, and the four dialect fixtures, give the tokens of the whole-text lexer |
| Correct wherever the view is; follows edits | `an_sql_file_is_coloured_from_its_lexer_wherever_it_is_scrolled` |
| Setting and extension decide | `the_dialect_and_the_extension_decide` |
| Embedded, through source maps, same bounds | `sql_and_patterns_inside_other_languages_are_coloured` |
| State too long to hold is left out, not guessed | `a_state_too_long_to_hold_is_unresolved` |

**Measured** on the development VM (Linux x86_64, 4 cores, release build, one run; advisory). `sorite-perf --decorations` with a 902 KB, 24,794-line SQL file, 60 lines a view:

| Operation | Median | p95 | Longest |
|---|---|---|---|
| Scroll one view | 0.22 ms | 0.33 ms | 0.59 ms |
| Key, view and owner turn | 0.33 ms | 0.50 ms | 0.54 ms |
| Go to a line, until drawn | 1.8 ms | 2.1 ms | 2.8 ms |
| Jump to the end after an edit at the top, until drawn | 23 ms, over several owner turns | 23 ms | 23 ms |

One view fits the shared budget of about 2 ms a turn. In a separate debug run, scrolling the whole file added 0.3 MiB to the process. Inside Rust, a 100-line window with 25 annotated literals takes 0.42 to 0.48 ms the first time on the worker and 0.15 ms from the cache (`embedded_cost` example; 0.14 ms without regions).

**Sorite used for this work.** A fourth session on a copy of `47510613`: 11 calls, 1 refused (a path I guessed wrongly), 0.9 s waiting. The symbol index found the highlighting functions and the settings reader. **It also gave a wrong answer:** right after the start it said "no declaration matches" for a function that exists, because its index was still being built. The answer now says so (`sorite.indexed_symbols`; `index_tools_answer_from_existing_services_and_cancel_cleanly` asks while indexing waits). No comparison without Sorite was made.

**Limits.** No grammar: no colour for function or table names, and a column named like a keyword has the keyword's colour unless it follows a dot. Grammar-based highlighting stays with P4H-012, and full dialect-aware syntax analysis stays outstanding. Checked natively on Linux only.

### Part E: contribution points {#p4-035-points}

Manifest format 6. Design: [views, tabs and status items](../architecture/extensions.md#surfaces), [schemas and run templates](../architecture/extensions.md#project-data). The example is `fixtures/docs-workspaces/team-desk`.

| Requirement | Evidence |
|---|---|
| Views, tabs, status items; shown, opened, gone with the extension | `extension_surfaces::written_content_is_shown_and_needs_no_permission`, `…surfaces_follow_the_extension`; native tests in `contributed_tests.rs` |
| A query runs with the extension's permissions only | `…a_query_is_asked_with_the_extensions_own_permissions` |
| Menu groups; commands that open surfaces | `…commands_open_surfaces_and_group_in_menus` |
| Schemas for the files they name, after the person's, the project's and the built-in ones | `…a_packaged_schema_checks_the_files_it_names` |
| Run templates: offered, saved and started only by the person | `…a_run_template_is_offered_and_saved_only_by_the_person` |
| Mistakes reported, the rest kept | `…the_example_passes_its_check_and_bad_queries_do_not`, `…unusable_schemas_and_templates_are_reported_and_left_out`; manifest fuzz seeds |
| **Acceptance:** bundled languages use only public contribution points | `extensions::bundled_languages_use_only_public_contribution_points`: each of the eight manifests passes the author check under another publisher's name, and every compiled-in language provider is named by a manifest. The one exception is the Roslyn server, which the C# experiment puts in place of csharp-ls |
| **Acceptance:** a broken extension is reported and isolated | `extensions::broken_extensions_are_reported_and_leave_the_others_alone`: nine kinds of damage beside a good one; the good one works and the built-in ones are as without them |

**Unified UI.** The shared tree, table, tab, status item, menu and dialog components and tokens. One command path: rows, items and menus run registered commands. Tool windows start off the activity bar, and the person places them. State is the core's. Tabs come back with the workspace only when they ask to. The frozen WebView workbench draws trees only.

**Defect found and fixed.** In the run configuration form the label "Arguments" was not connected to its field for assistive technology.

### Part E: grouped code actions {#p4-035-action-groups}

The Roslyn server's Introduce Local, Introduce Constant, Introduce Parameter and Fix All now work (contract 3.33, [languages](../architecture/languages.md)).

| Requirement | Evidence |
|---|---|
| List, choose, preview, apply | `refactoring_ops::a_grouped_action_lists_what_is_inside_and_proposes_the_chosen_one`; with the real server 5.13.0-1.26514.10 across three projects, `refactoring_real::roslyn_language_server_refactorings_across_three_projects` (opt-in; Linux, .NET SDK 10.0.405) |
| Unknown shapes refused | `roslyn::grouped_actions_are_listed_as_the_server_sends_them` and its neighbours |

### Part E: who answers, and language versions {#p4-035-owners}

Design: [per feature](../architecture/language-analysers.md#feature-ownership), [language versions](../architecture/languages.md).

| Requirement | Evidence |
|---|---|
| Automatic, prefer external, native only, off; per language | `feature_owners` (8 tests); native `who_answers_a_language_is_chosen_on_the_languages_page` |
| Applied at once; no old answer stays | `…problems_follow_the_choice_at_once_and_come_back`, `…the_outline_changes_hands_and_no_old_answer_stays` |
| Native only is honest | `…native_without_a_native_form_is_unavailable_and_never_made_up` |
| Effective state, and what suppression does | `Ide::feature_states`, shown in Settings: *not asked* or *not shown*, never a claim that the server does less |
| Typed, inherited, resettable, transferable | `…choices_are_checked_saved_and_removed`; `settings_catalogue`, `settings_transfer` |
| Effective language version | `the_c_sharp_version_is_stated_or_the_frameworks_default_and_never_guessed`; Rust's edition in its provider's tests |
| Verified constructs and known gaps per grammar | `syntax_versions` tests: about 60 constructs parse, and each recorded gap still fails |
| No false native syntax errors | Checked in the code: no parser error is ever reported as a problem, and structural replace refuses such files |

**Defects found and fixed.** `analysis = "analyser"` was documented as "the analyser's only" but showed the server's problems too (`…the_analyser_preference_shows_only_its_own_problems`). The setting `analysis` was missing from the settings schema, so the editor marked it as a mistake. The provider contract's version constant had stayed at 3.32 when 3.33 was added; it is 3.34 now.

**Limits.** Java, Python, JavaScript, TypeScript, C and C++ report no version yet. A gap is found by trying constructs, so one that was not tried is not listed. Provider-specific settings (rust-analyzer's cache or Pyright's type-checking mode) have no typed form or preview.

**Sorite used for this work.** Two sessions of the persistent CLI. The fifth: 2 calls, 1 refused (a wrong argument name). The sixth, on a copy of `018a57fe`: 6 calls, none refused, 1.7 s waiting (median text search 319 ms, symbol 103 ms).

| Question | Answer | Used for |
|---|---|---|
| Where analyser and server problems are merged | The exact function | Reading it showed the `analyser` defect above |
| `LangVersion` | Only documentation that says it is not tracked | The list of pages to correct |
| Who reports parser errors (`parse_errors`, `has_error(`) | None, and one place that refuses | No suppression was needed |

The text search did not read 907 files over 256 KiB and said so. No comparison without Sorite was made, tokens and cost are not visible, and nothing here comes from MCP.

**Verification (Linux, 2026-12-25).** All targets of `ide-core` ran. Two failures were in tests that had not followed the change: `semantics` did not compile (a new field), and one of its lists lacked the fake server's two new entries. `ide-workbench` had one more, which still said that only trees are drawn. All three pass now. Desktop: 299 passed. The language, extension, schema, contract and editor crates pass. Clippy with `-D warnings` for Linux and `x86_64-pc-windows-gnu`, the docs build, and the reference, matrix, tier and unsafe checks pass. The session host compiles; the WebView shell was not built here because this machine has no GTK. Windows and macOS runs come from CI and are not claimed here.

### Part F: what framework support contributes {#p4-035-frameworks}

Provider contract 3.35. Decisions: [ADR 0107](../adr/0107-cross-language-relations-from-provider-anchors.md) and [ADR 0109](../adr/0109-framework-module-contract.md) (consequences). Guides: [configuration keys](../guides/editor.md), [run what a framework offers](../guides/frameworks.md#run).

| Requirement | Evidence |
|---|---|
| Configuration keys: from code to every file that sets one, and back | `config_keys::a_key_leads_to_the_files_that_set_it_and_back`; provider tests for C#, Spring and Django |
| Keys offered while writing one; values never shown | `config_keys` completion test |
| A program's own settings first; a library's readers see every program's | `config_keys::a_program_reads_its_own_settings_and_a_library_everyones` |
| Run configurations from launch profiles, servers and scripts; nothing saved or started | `framework_runs` (3 tests); desktop `show_frameworks_lists_routes_and_goes_to_the_handler` |
| Real programs start from them | `framework_runs`, ignored tests, run here: ASP.NET Core on SDK 10.0.405 (variables, addresses, arguments and precedence checked in the program), Flask 3 and Django 6.1.4 servers. `python -m fastapi dev` (0.168.4) was started by hand |
| A launch profile reaches Run and Debug alike | `run_configs_providers::a_launch_profile_reaches_run_and_debug_alike` (fake debugger). Debug of a real ASP.NET Core project with a profile was not run |
| Framework icons and names on project rows | `extension_suggestions::a_projects_frameworks_give_it_an_icon` |

**Link precision (advisory).** `relations_corpus` on shallow clones of `dotnet/eShop`, `dotnet/AspNetCore.Docs.Samples`, `spring-petclinic`, `spring-petclinic-microservices`, `wagtail/bakerydemo` and `saleor` (10,191 files). The first version linked a reader to every file in the workspace folder that sets the key.

| Provider | Links before | Several targets before | Links now | Several targets now |
|---|---|---|---|---|
| `appsettings.json` | 1,730 | 1,718 | 136 | 88 |
| Spring properties | 71 | 70 | 15 | 12 |
| Django settings | 1,070 | 240 | 952 | 5 |

Of the links that remain, 50 picked at random were read. All name the right key in the right project. Those with several targets are real variants (`appsettings.Development.json` beside `appsettings.json`, the parts of a Django settings package) or a test's settings beside the program's. Reading and linking all six took 1.3 s in a debug build.

**Defects found and fixed.**

- **Product:** the form's **Launch profile** field was saved, checked and never used. Run and Debug now read the profile, and refuse one that is missing or starts another program.
- **Product:** suggestions "From Your Projects" named the package for every one of its scripts, so each started the first. A target that several tasks share is now named by the task's id.
- **Product:** a `launchSettings.json` with a byte order mark, as Visual Studio writes it, listed no profiles.
- **Build:** ordinary desktop builds, without the `dev-agent-bridge` feature, did not compile from `47510613` to `87ea342a`: an attribute had moved to the wrong module. Fixed in `0c3c8869`.
- **Build:** the `embedded_cost` example did not name the `sql` feature it needs. CI's one-language-at-a-time check now also covers SQL and regular expressions.

- **Product:** the form offered **Build configuration**, **Debug adapter**, **Console** and **Open in browser**, which Run and Debug ignore: choosing Release started a Debug run without a word. The checks and the preview now name them, and the form shows them only where a file sets them. Making them work is carried to P4-037. Tests: `a_setting_that_does_nothing_yet_is_reported`, `a_preview_names_settings_that_do_nothing_yet`, `a_form_round_trips_every_field_its_type_shows`.

Both build defects passed the local checks, which always turned every feature on. The checks before a push are now CI's own commands: Clippy with default features and all targets, each language feature alone, and the product build.

**Sorite used for this work.** Two sessions of the [persistent CLI](#persistent-cli), by the development agent itself. These are CLI figures.

| Session | Copy | Calls | Result |
|---|---|---|---|
| 7 | `87ea342a`, 2,931 files | 10, none refused | Found where framework reports are declared and where configuration keys are read. A name asked right after the start was wrongly said not to exist, because the index was still being built and the answer did not say so (fixed since: the answer now says it). Two text searches reached their byte limit |
| 8 | the feature commit, 2,940 files | 23, 2 refused (a tool name and an argument name guessed wrong) | "Who reads this field?" for 12 fields of a run configuration found the four settings above that nothing uses |

In session 8 rust-analyzer was ready after 101 s. The reference questions then took 0.3 to 1.1 s, except two of 2.8 and 7.4 s. The first list left out `runconfig.rs` by the agent's own filter, so that file was asked again, and `grep` for four of the names confirmed the result. `grep` alone returned about 60 lines there, most of them other things called `adapter` or `console`. One agent, questions of its own choosing: no productivity gain is claimed. Session 7 also ended by itself after 15 minutes without a question, as designed.

**Checks.** Linux, 2026-12-25: core 1,354 passed; desktop 299 (with the bridge) and 295 (without); CI's own commands; Clippy for Windows; docs build. After the last fix only the affected targets ran again (732 tests). Windows and macOS tests of part F: see the extended run below.

**Extended runs.** 51742578962 on `87ea342a` was cancelled by the agent when the desktop build defect was found. 51743855011 on `0c3c8869` (parts A to E): Linux Rust failed on the `embedded_cost` example (above). Windows Rust failed in `surfaces_follow_the_extension`, a **harness** fault: the test looked for text with `\n` in the example's manifest, which a Windows checkout writes with `\r\n`. Reproduced here with such a copy, and fixed in the helper that edits the manifest. macOS Rust passed, as did the native builds for both kinds of Mac. The macOS WebView candidate and the WebView build for Apple silicon were cancelled: **not verified** on this commit.

51750934163 on `a980f0ef` covers part F and the whole package: 34 jobs passed, among them the Rust tests on Linux, Windows and macOS and the native builds for both kinds of Mac. Two macOS jobs never got a machine from GitHub, the preview host and the WebView build for Intel Macs: **not verified** on this commit. The run therefore ends as failed.

### Requirement list {#p4-035-requirements}

| Requirement | State |
|---|---|
| Versioning, ranges, refusals; dependencies and conflicts; local install and removal; validation command; authoring guide | Part A |
| Enable and disable per workspace; diagnostics view | EM-008, EM-012, EM-014 |
| Settings, commands, themes, keymaps, icon packs, fonts, bundles, languages, adapters for servers and debuggers | Earlier formats, parts A and D |
| Tool windows, tabs, status items, menu groups, schemas, run templates | Part E |
| Settings pages | Settings of an extension form its page (EM-004) |
| Toolchain probes | An adapter names its tool; the toolchain service finds it and the person approves it. No probe of another kind |
| Toolchain catalogue entries | **Not delivered.** The owner decided on 2026-12-10 that the download catalogue is reviewed and kept in the repository. Entries from extensions would change that and need a decision |
| Notification sources | **Not delivered.** A declarative extension has no event of its own to report; belongs with a runtime (P4-036) |
| Grammars | A manifest can reuse a built-in grammar. A packaged grammar is native code, so its loading waits for the measurements of P4H-012 and the runtime decision |
| `[[contributes.services]]` | Coordinated with DS-007, as the amendment allows; Services Stage A has not run |
| SQL: lexical colours, embedded SQL and regex | [Part E](#p4-035-lexical) |
| SQL: dialect-aware syntax analysis | **Outstanding.** No parser met the bar on 2026-12-16; stays with P4H-012 |
| Profiles and suggestions | Part C |
| Provider-specific AI cancellation; workspace switch | Part B |
| Grouped code actions; feature ownership; language versions | Part E |
| Typed provider-specific settings with preview | **Not delivered**; carried to P4-037, which owns provider configuration and runtime selection |
| Contributed server extensions | Out of scope until P4-036 |
| External agents: capabilities from the shared registry | The dogfooding bridge projects the registry (P4-034A). Declarative extensions add no agent tools |
| Moving AI code under `/extensions/ai/` | Not done; needs its own approval (decision D10) |
| Framework completion, run configurations, configuration-key relations, `framework.*` keys | [Part F](#p4-035-frameworks). Code roles stay name rules in the language manifests |
| Angular and Vue templates; the other framework inspectors | **Not delivered.** Language intelligence with its own grammar, server or compiler, not a gap in the extension API. Written up as [P4-035B](https://github.com/rowan-smith/Sorite/blob/main/next-impl/phase-4/035B-framework-language-intelligence.md), proposed; the owner places it |
| `apply_selection` of other servers; `.env` keys | **Not delivered**; carried to P4-037 |

## P4-035A: agents, skills and capabilities {#p4-035a}

Agent files, the real capabilities and the known connections, shown in three native tabs: [guide](../guides/ai.md#agents--skills), [specification](../architecture/platform/agent-skill-capability-management.md). ADR 0115 was accepted by the owner on 2026-12-26. No new runtime, listener, network access, model use or authority was added.

### What was built

| Area | Delivered |
|---|---|
| Discovery | `crates/ide-core/src/guidance/`: `AGENTS.md`, `CLAUDE.md`, `.skills`, `.claude/skills` and `.claude/agents` of every open folder, and of personal folders the person adds. One worker, only while the tab is open. It reads at most the first 16 KiB of each file; a whole file is read when it is previewed. Limits: 512 files a folder, 2,048 in all, 128 KiB a file |
| Use in conversations | The person reviews a text and chooses it. The choice holds the SHA-256 of that text; a changed file is left out until it is reviewed again. It goes through the ordinary context sources (`sorite.context.guidance`), so sharing, exclusions, budgets and the request preview apply |
| Capabilities | A projection of the one capability registry, of the agent's tool list and of the catalogue a real external agent is offered. Registered, offered, missing and "who decides" are separate lines |
| MCP connections | What this Sorite knows is connected, and on request the names in a project's `.mcp.json`. Commands, addresses and secrets are counted and never kept |
| Commands | **Agents & Skills**, **Capabilities** and **MCP Connections**, in the AI menu and the palette while AI is on. They belong to `sorite.ai` and go with it |

The formats and fields are in the guide's [table](../guides/ai.md#supported-files). They were checked on 2026-12-25 against the published pages for AGENTS.md, Agent Skills and Claude Code.

### Evidence

| Required | Tests |
|---|---|
| Discovery | `crates/ide-core/tests/guidance.rs`: scopes, nested files, duplicates, broken files, two folders, personal folders, edit, rename and removal. The formats have unit tests |
| Security | Hostile text and fields change no tool, permission or setting and cannot leave their frame in the request; links are not followed; ignored, foreign and unshared files are refused even when written into the settings by hand; nothing in `.mcp.json` runs and no secret of it is kept |
| Capability parity | `tests/ai_interop.rs`: the report against the registry and the catalogue of a connected external agent, after a capability is withdrawn and with things missing |
| Lifecycle | Closing the tab, turning AI off and changing folders free everything; an answer from an earlier opening is never taken; an open tab reads nothing again on its own |
| Native UI | `apps/desktop/src/ai_management_tests.rs`: arrow keys and focus, names for screen readers, filters, choosing, the request preview, a narrow window, closing, AI off and on |
| Performance | Below |

**Measurements**, Linux VM with software rendering, optimised build, 2026-12-25. Advisory.

| Measurement | Result |
|---|---|
| Usable after start, tabs never opened, median of 5 | AI off 116.4 ms, AI on 116.6 ms |
| Memory of the process (PSS) at that moment, median of 5 | AI off 184.3 MiB, AI on 185.3 MiB; single runs differ by up to 14 MiB |
| Memory after 8 s idle, 3 runs | No conclusion: 196 to 253 MiB in both cases, because the repository is being indexed |
| Listing this repository's 32 files | 9.5 ms, slowest 11.5 ms; read the second time, once watched, after 18 ms |
| Listing a folder at the limit (1,024 skills, two thirds broken, 512 listed) | 98 ms, slowest 100 ms; the second time after 180 ms |
| Longest turn of the main thread while opening | 1.5 ms (repository); 18 ms at the limit, once, when 512 folders are handed to the file watcher |
| A turn with the page open and nothing changing | 0.001 ms |
| Preview of one file | 1.2 ms |
| Capability report | 0.09 ms |
| Memory after opening and closing 20 times | 1.0 MiB more (repository), none at the limit; keeping the page open added 0.1 MiB |

The start and memory figures were taken before the watcher fix below, which does nothing until a page is opened. The others were taken after it.

Repeat with `cargo run --release -p sorite-perf -- --guidance . --iterations 20` and the application's `--perf-startup`.

**Defects found and fixed in this package.**

- **Product:** a file attached "to the next message" stayed attached to every later one. No test covered it, which showed when Sorite was asked who uses `attach_guidance`. Test: `a_file_attached_once_goes_with_the_next_message_only`.
- **Product:** an open page missed files changed in folders that the Project window had not opened, because the file watcher covers folders someone looks at, not whole trees. The page's folders (512 at most) are now watched while it is open and read once more when the watch begins. Test: `a_change_on_disk_reaches_the_open_page_without_a_refresh`.
- **Product:** after AI was turned off and on again, the page could wait for ever for a text, because scans were numbered from one again. Test: `turning_ai_off_closes_the_reading_and_the_tabs_say_why`.
- **Harness:** a test expected the second scan to be still running when it looked. It now checks what matters, that the first folder's answer is never shown for two.

**Sorite used for this work.** Two sessions of the [persistent CLI](#persistent-cli) by the development agent itself. These are CLI figures.

| Session | Copy | Calls | Result |
|---|---|---|---|
| 9 | `a980f0ef`, 2,941 files | 19, 3 refused (the index was still being built) | Found the registry, the external catalogue and the context request types by name in 0.1 to 0.2 s. After that the agent went on with ordinary tools |
| 10 | the feature commit, 2,965 files | 23, 2 refused (time limit, rust-analyzer still loading) | "Who uses this?" for 17 new functions and fields. 15 had the callers and tests expected. `attach_guidance` had no test, which led to the first defect above; the file watcher's part had none either, and writing one led to the second |

In session 10 rust-analyzer was ready only at the third wait, about four minutes after the start, while an optimised build ran beside it. Once it had loaded, answers took 0.1 to 0.6 s. The calls waited 169 s in all, most of it for loading; `grep` would also have shown the missing test, and faster, had the question been asked. One agent, questions of its own choosing: no productivity gain is claimed.

**Checks.** Linux: 689 core tests in the 54 affected test files and the library; desktop 303 with the bridge and 299 without; the small crates; CI's own commands; Clippy for Linux and Windows; docs build. The whole core suite was not repeated here; the extended run does that on all three systems.

**Extended run** 51764998651 on `48fa6332`: Rust on Linux failed in one test, `ide_gains_no_field_outside_the_allow_list`: the two new fields of the session were not in the reviewed list. A mistake of the package, not of the product or the machine. The agent had left the test out of the affected ones it ran before pushing. Both fields are now listed with their reason. Windows and macOS failed in the same test and no other. The Rust jobs stop at the first failing test file, so the core test files after it did not run on the three systems. All other jobs that ran passed, including every real-toolchain slice and the preview hosts. Three macOS jobs were cancelled without a runner and are **not verified** on this commit: the WebView candidate, the WebView dev build for Apple silicon and the native dev build for Intel.

### Limits and choices for the owner {#p4-035a-limits}

- Files of personal folders are shown and never sent. This is the careful choice; allowing them needs the owner's word.
- Chosen files go to conversations and edit requests, not to agent runs, whose requests have no preview. Carried to AW-014.
- Extensions cannot contribute agents or skills: there is no contract for it. The page says so in the guide's table.
- Personal folders are not watched, and neither is a project folder that has had no agent file so far and is not open in the Project window; **Refresh** reads them again.
- Where instructions disagree, the page suggests the nearest file. Other tools have their own rules, and Sorite never says that another client loaded a file.
- No model was asked anything. Whether chosen files improve answers is not known.
- Not verified: a real screen reader, and hardware rendering (ADR 0098).

## P4-036: executable extension runtime, prototypes {#p4-036}

Done on 2026-12-25. An evaluation: nothing in the product changed and nothing is selected. Results: [measured prototypes](./extension-runtime-prototypes.md). Proposal: [ADR 0116](../adr/0116-executable-extension-runtime.md).

### What was built

- `experiments/extension-runtime/`, a workspace of its own: one extension as a process, as a WebAssembly component and in JavaScript; one host interface; a program that gives up files and network before it starts another (Linux); 13 tests and a measuring program.
- A manual CI job, `Extension runtime prototypes`, for Linux, Windows and macOS. It is not part of the CI result.

### Requirements

| Requirement | Evidence |
|---|---|
| Command and decoration provider | `every_carrier_does_the_work` |
| Files only through host calls, by grant | `the_host_reads_only_what_was_granted`, `what_the_carrier_itself_keeps_away` |
| Limits, bounded messages | `growing_memory_is_stopped`, `a_flood_of_host_calls_is_stopped`, `what_is_not_the_protocol_ends_it`, `asking_never_waits_and_the_queue_is_bounded` |
| Crash isolation | `a_crash_is_an_error_and_three_are_enough` |
| Cancellation, late results, real unload (ADR 0072) | `a_loop_ends_with_its_deadline`, `turning_it_off_ends_it_and_drops_what_was_on_its_way`, `one_that_does_not_read_holds_nobody`; memory after turning off is measured |
| Nothing when unused | `an_unused_one_goes_and_comes_back`; at most 48 KiB for an installed one |
| Version check when loading | `one_for_another_contract_is_refused_before_it_is_used` |
| Measurements M-1 to M-7 | [Measurements](./extension-runtime-prototypes.md#measurements) |

### Decisions

- **No `unsafe` in the prototypes.** Generated component bindings need it in the extension's crate, so the extension is an ordinary program instead. What that leaves unmeasured is stated.
- **PF-003's component runtime version** (51) stays, because 52 needs a newer Rust.

### Carried

- Web panels on Windows and macOS (PV-13) stay refused. No containment is proposed.
- The F-2 rule for real AI adapters is unchanged. The prototype host has the properties it asks for, but no adapter was built.
- EM Stage D and DS-023 stay blocked until the owner decides.

Checks: the prototypes' tests, Clippy and formatting on the Linux VM; the unsafe boundary check covers the new workspace; docs build. The language matrices do not change.

### Owner decision (2026-12-26) {#p4-036-owner}

WebAssembly components in a process of their own are accepted as the direction for third-party code ([ADR 0116](../adr/0116-executable-extension-runtime.md#owner-decision-2026-12-26)). Planning and preparation continue as EM-016A; the licence and `unsafe` exceptions, and turning the runtime on, stay with the owner. A separate assessment of other extension ecosystems is P4-036A.

## P4-037A: launched application monitor {#p4-037a}

| Part | Content | State |
|---|---|---|
| 1 | CPU, memory, processes and threads of each program over time | Done |
| 2 | What was started: program, arguments, folder and environment with secrets hidden; exit reason; stop and restart; compound parts; links from Run and Debug | Done |
| 3 | Profiler controls beside the program, and one real live collector or a recorded blocker | Done |

### Part 1: a program over time {#p4-037a-history}

The Resources window lists each task and debug session with its CPU and memory over time ([guide](../guides/profiling-and-resources.md#your-programs), [design](../architecture/resource-monitor.md#programs)). It uses the samples the monitor already took: no new sampler, thread, timer or process walk.

- **Core tests:** four of the history (what counts below the debugger, highest values, bounds of 900 points, eight ended programs and 8 MiB, gaps) and `a_programs_history_comes_from_the_monitors_own_samples` with a real process.
- **Window tests:** three of the view model with Linux, Windows-like and macOS-like figures, and `a_running_program_is_shown_over_time`, which runs a real command, opens its output, stops it and clears it.
- **Real program:** the guide's screenshot is a Python script whose memory rises to 208 MiB.
- **Not verified:** the window with real figures on Windows and macOS until the extended run, a real debugger on any system, and the cost of a full history (P4H-010).

**Sorite used on this change**, session 17 of the [persistent CLI](#persistent-cli), by the development agent: 10 calls, none refused, 98.2 s waiting, of which 91.4 s for rust-analyzer to load; six references took 0.2 to 1.9 s. The question was which recorded figures nothing shows. Thread counts were recorded, with their highest value, and read by nothing but their own arithmetic. The window now shows them. A text search for `threads` gives many unrelated matches, so the references were the shorter way here; one case, no general gain is claimed.

### Part 2: what was started {#p4-037a-launch}

**How it was started** lists the program, arguments, folder and variables by source ([guide](../guides/profiling-and-resources.md#your-programs), [design](../architecture/resource-monitor.md#launch-record)). **Stop**, **Run Again** and links from the Run and Debugger windows go with it.

- **Secrets:** `a_secret_is_in_no_part_of_a_record` puts marked, named and embedded secrets in variables, arguments and addresses and finds none in the record. `environment_overrides_apply_and_secrets_stay_out_of_debug_and_snapshots` checks a real task, `a_projects_own_variables_reach_what_is_started_for_it` a task and a debug session.
- **Window:** `a_running_program_is_shown_over_time` now also goes from the output to the charts, unfolds the record, stops the program and runs it again.
- **Compound configurations:** each component is a program of its own in the list. They are not grouped under the compound.
- **Not known:** the variables a debugger adds, and what a program changes after its start.

### Part 3: recording a running program {#p4-037a-record}

**Record CPU** and **Record Allocations** beside a running Java program record it without a restart ([guide](../guides/profiling-and-resources.md#record-running), [design](../architecture/profiling.md#running-program), provider contract 3.44).

- **Real program:** `a_running_java_program_is_recorded_with_whole_stacks_and_goes_on` runs a Maven project's class with the JDK 21 of the development machine, records its CPU time and then its allocations, and checks that it still runs after each. The guide's pictures are such a recording. Verified on Linux only; CI's Java slice runs it there.
- **Core tests with a synthetic tool:** only the program's own processes; one recording at a time; ending at once; the program ending first; cancelling during the start; the tool's own refusal; a capture outside the private folder; a restricted workspace; an agent's program (`a_capture_of_an_agent_launch_is_read_as_evidence`).
- **Window:** `a_running_program_is_shown_over_time` checks the named buttons and that a refusal is shown.
- **Three defects found while building it.** The buttons were missing for a Maven project, because the run's folder is not one of its source folders; the guide's screenshot showed it, and the real test now uses that layout. Cancelling during the start cut the start command short and left the recording on in the program. The Profiler's tabs did not wrap, so in a narrow window its table ran past the edge and lost its last column.
- **Unavailable, recorded:** live recording for .NET, Python, Node.js and native programs ([reasons](../architecture/profiling.md#running-program)), live runtime counters, .NET allocations and GC events, retained heap sizes. A collector that runs for as long as it records needs a further addition to the contract.
- **Not verified:** a real Java recording on Windows and macOS ([a defect found on Windows](#p4-037a-windows)), and what a recording costs the program (P4H-010).

**Sorite used on this change**, session 18 of the [persistent CLI](#persistent-cli), by the development agent: 6 calls, one refused (the file had not been opened), 110.0 s waiting, of which 103.7 s for rust-analyzer to load. The question was which code treats every running profile as a program to stop. The 22 references to `ProfileState::Running` took 6.2 s and named the places to read. Reading `cancel_profile` among them led to the cancelling defect above, which the tests until then had missed. A text search for `ProfileState::Running` finds the same places in this case; no general gain is claimed.

### Java profiles were cut to five calls {#p4-037a-java-stacks}

**Product defect since Phase 3 032:** `jfr print` prints five frames of each stack unless told otherwise. Sorite did not tell it, so every Java profile showed the five innermost calls and nothing above them, and did not say so. A flame graph then has many short towers and `main` has almost no time. Sorite now asks for all recorded frames, and marks stacks that the recorder itself cut (at 64 by default). It reads the tool's text instead of its JSON, which for whole stacks was 24.6 MB instead of 0.49 MB for 277 samples. Imported JSON still works. The real test checks a program that works 40 calls below `main`. Kept Java profiles from before keep their short stacks.

### Programs with a window on Linux {#p4-037a-xauthority}

`js_debug_stops_in_a_page_of_a_real_browser` ran for the first time in extended run 51843651080 on `616198c1` and failed: js-debug stopped because its browser ended at once. **Product defect, for every program with a window that is run or debugged on Linux under X11:** Sorite leaves out variables named like secrets, and `XAUTHORITY`, the path of the X server's cookie file, has `AUTH` in its name. Chrome under Xvfb on the development machine shows the same: it stays open with the variable and ends with "Missing X server" without it. The desktop's own variables now pass to tasks and debuggers ([list](../architecture/process-supervision.md)); language servers still get an allowlist without them. `minimal_env_keeps_toolchain_and_drops_secrets` checks both.

The message only said `}`, the last line of Node.js's report. A stopped adapter is now described by the line that names its error (`a_stopped_adapters_error_is_named_not_its_last_line`).

The page test passed on the fix in extended run 51850957076.

### Threads that wait for another one {#p4-037a-join}

Extended run 51841036354 on `de4d3ae1` failed in `debug-acceptance`: two tests with a real LLDB found no thread that waits for another to end. **Product defect:** the rule knew only the system library's own function, and that has no name where the library's debug symbols are missing, as on CI's Ubuntu and on most people's systems. The development machine has them. The rules now also know Rust's `JoinHandle::join` and C++'s `std::thread::join`; `the_functions_native_debuggers_name_are_known` holds the names CI reported. **Cancelled, not verified in that run:** Rust (macOS), the preview host on macOS and three macOS development builds. All other jobs passed.

## P4-036A: extensions of other editors, assessment {#p4-036a}

Done on 2026-12-26, in a pause at a checkpoint. Documents only: [the assessment](./extension-ecosystem-interoperability.md). No product code, no host, no connection to a registry.

- **Method.** The terms and documentation of VS Code, Open VSX, Theia and JetBrains were read on their own pages. The manifests of the 300 most downloaded extensions on Open VSX were counted; no extension was downloaded or run. The types of VS Code's interface were counted from their npm package.
- **Result.** 84% of those extensions need code to run. Themes, key bindings and, after an engine for placeholders, snippets can be converted from a file. Servers and debuggers are reached by declaring them. A JavaScript host and Open VSX are not recommended now, and Microsoft's store is closed to other products.
- **No decision record**, because nothing changes. [Three questions](./extension-ecosystem-interoperability.md#questions) are put to the owner.
- **Not done:** no converter was tried, and no lawyer was asked. Sorite itself was not used: there was no code to look into.

The language matrices do not change.

### Owner decision (2026-12-27) {#p4-036a-owner}

- **Approved for Phase 5:** converters for colour themes and keymaps of VS Code and IntelliJ, beside the icon importer that exists (P5-023); and one snippet engine with placeholders, tab stops, linked placeholders, cancelling and undo, used for Sorite's own snippets, those of language servers, and compatible imported ones (P5-022).
- Converters work offline on files the person picks. They run nothing, fetch nothing, keep where a file came from and its licence, check the package they make, and list what they could not convert or lost.
- How language servers and debug adapters that exist on their own are used with Sorite is documented (P5-023).
- TextMate grammars keep their own evaluation (P4H-012). **Running VS Code extensions and Open VSX are put off**; the contracts stay free of any runtime, so that an isolated JavaScript bridge stays possible. Running IntelliJ plugins stays excluded.

## P4-037: toolchain and environment maturity {#p4-037}

Done 2026-12-25, in parts. [What each requirement rests on, and what stays unavailable](#p4-037-close).

| Part | State |
|---|---|
| 1. Build and Test ask once when several tasks fit | Done |
| 2. Health checks: components, tools that fail, a server's missing runtime | Done |
| 3. Run configuration settings that did nothing; environment per project | Done |
| 4. Runtime selection applied by every consumer, Python first | Done |
| 5. One summary for an unfamiliar repository, against expectation files | Done |
| 6. Managed store, dependency and licence inventory, debugger items | Done |

### Requirements and what stays open {#p4-037-close}

| Requirement | Result |
|---|---|
| Health checks per tool, with repair guidance | [Part 2](#p4-037-health). .NET workloads, MSVC and the Windows SDK are not checked against real installations |
| Variables per project and configuration, secrets | [Variables per project](#p4-037-environment); `.env` files are not read, by decision |
| Build systems through one service; Build and Test ask once | [Part 1](#p4-037-tasks) |
| One runtime per project, used by every consumer | [Per project](#p4-037-toolchain), [.NET](#p4-037-dotnet), [other languages](#p4-037-other-languages) |
| One summary for an unfamiliar repository | [Part 5](#p4-037-folder), compared with expectation files on Linux, Windows and macOS |
| Managed store, licences, plan for `Sorite.Roslyn` | [Store](#p4-037-storage), [licences](#p4-037-licences). Shipping the Roslyn file waits for the owner |
| Run settings that did nothing | [Part 3](#p4-037-run-settings) |
| Node.js attach, web pages, value view, threads and tasks | [Attach](#p4-037-node-attach), [web page](#p4-037-page), [values](#p4-037-values), [threads](#p4-037-threads). Attach, web pages and threads passed in CI on Linux with real debuggers; the value view was checked with a real debugpy on the development machine |

**Unavailable, because no debugger offers it safely today:** debugging, attaching and hot swap for Java (java-debug up to 0.53.1 listens on every interface without a token), hot reload in any language, following child processes beyond js-debug's own, and who holds a lock. Task lists exist for Python only; .NET, Rust and JavaScript debuggers do not list tasks. These wait in P4E-028.

**Carried:** value layouts that an extension contributes as data, and typed provider settings with a preview, to P4-035B; web pages, Node.js attach and Release runs on Windows and macOS, and the wait functions' names there, to P4-042.

### Part 1: which task Build and Test start {#p4-037-tasks}

They took the first task of a kind, for example CMake's address sanitizer build. `Ide::task_for_action` now returns the only task that fits, the one chosen before, or the list to choose from. A choice belongs to a project (or to the folder) and an action, and is kept with the workspace's session, at most 256. A chosen task that is gone is asked about again.

Evidence: `build_asks_once_when_several_tasks_fit_and_remembers_the_answer` (core, with a restart), `build_asks_which_task_once_and_the_answer_can_be_changed` (native, keyboard). The WebView workbench cannot ask, so it still starts the first when nothing was chosen.

### Part 2: health checks {#p4-037-health}

- Components are probe data and read from files: tests `components_are_found_in_the_files_and_missing_ones_come_with_advice` (without any runner), `component_probes_are_checked`, `components_a_project_asks_for_are_read`, `a_component_the_project_asks_for_and_the_toolchain_lacks_is_a_problem`.
- Compared on the Linux VM with the tools' own answers: Rust's components and targets equal `rustup component list --installed`, and Python's packages equal what each interpreter can import.
- A tool that fails when run is broken: `a_tool_that_fails_when_run_is_broken_and_one_that_was_not_run_is_not`.
- JDT LS on Java 21 writes a warning where a message belongs (carried from P4-001). Sorite already chose a Java 25 for it when there is one. Without one, the failure now says so (`a_server_that_fails_without_its_runtime_says_which_one_it_needs`; provider contract 3.36, `ServerConfig::runtime_gap`). The output is not filtered: this server cannot run there anyway.
- **Not verified:** .NET workloads, the MSVC libraries and the Windows SDK against real installations. Only their paths' logic is tested.

### Part 3: the four settings that did nothing {#p4-037-run-settings}

`build_configuration`, `adapter`, `console` and `browser` were kept and checked but had no effect. They work now ([what each does](../architecture/run-configurations.md#settings)); provider contract 3.37 (`resolve_task_with`, `builds_configurations`, `debug_adapters`, `DebugConfig::adapter`).

| Setting | Evidence |
|---|---|
| Build configuration | With real tools on the Linux VM: `a_release_configuration_builds_and_runs_release` (Cargo and .NET: the program itself reports whether it is a debug build), `a_cmake_project_configures_builds_tests_and_runs` (CMake's Release folder). With a fake language: `a_build_configuration_reaches_run_and_the_build_before_debug`. Native form: `a_build_configuration_is_chosen_from_what_the_project_offers` |
| Debug adapter | `a_named_debug_adapter_is_used_or_refused`, and the C++ provider's own test: a missing `lldb-dap` is refused although `gdb` is there |
| Terminal | Core tests with a real terminal: input reaches the program, Stop and closing end it, revoking trust ends it, output readiness is refused |
| Page | Opens only once something listens; an agent's start opens none and gets no terminal (`an_agent_gets_no_terminal_and_opens_no_page`) |

- `console = "none"` never discarded anything. It is no longer offered, and older files read it as the Run window.
- **Known limit:** when another program already listens on the page's port, the page opens at once.
- **Not verified:** a Release run on Windows and macOS with real tools, and Debug of a Release build in a real debugger.
- **Sorite used for this** (persistent CLI, session 16; figures kept apart from any MCP session): 8 calls, 1 refused because my call lacked its path, 105 s of waiting (mostly rust-analyzer getting ready), 4 KiB of answers. It answered who reads the four fields: only the form and the checker, without the name collisions of a text search (`adapter` is also a field elsewhere), and it found a use in a test that my own text search had left out. The first useful answer came after about 100 s; a text search takes under a second. No token or cost figures: this session does not show them.

### Part 3: variables per project {#p4-037-environment}

[What it does and where it does not apply](../architecture/run-configurations.md#project-variables).

- `a_projects_own_variables_reach_what_is_started_for_it` (core): tasks, a configuration that overrides one, the preview, a debug launch without a configuration, a masked secret that is not in the file, a missing secret, another project that gets none, and the approval fingerprint that changes.
- `a_damaged_project_entry_costs_only_itself` (core), `a_projects_variables_are_set_in_the_settings` (native form, with the secret's removal).
- **Decision on `.env` files** (carried from P4-035): they are not read, not even for names. Reversible; no code reads them.
- **Not verified:** the real credential stores of Windows and macOS with these entries (tests use a store in memory; the store itself was accepted with Phase 3 036). An older Sorite that saves the private file drops the projects' variables, because it does not know them.

### Part 4: one toolchain per project {#p4-037-toolchain}

What was found before anything changed: Python had four rules for its interpreter. Tasks, tests and debugging used the chosen one or `PATH`; packages, dependencies and profiling also knew `.venv`; the evaluated model always used the first environment found, whatever was chosen; Pyright got only an explicit choice. A choice made on the Development Environment page was a second list that the first did not see, and it refreshed nothing.

| Requirement | Evidence |
|---|---|
| Every consumer uses one interpreter | `every_consumer_uses_the_same_interpreter`; real run with two Python versions: `another_environment_reaches_every_part_and_a_missing_one_is_not_replaced` (`python_real`, Linux VM, 3.13 and 3.11) |
| Selected, applied and verified are told apart | `toolchain_use` in the same test and in `choosing_an_interpreter_is_validated_saved_and_restarts_only_that_service` |
| A missing choice is not replaced | the same real test: run and evaluation refuse while the project's own `.venv` is healthy |
| Only the affected service restarts | the Rust server in the same folder keeps running (`toolchains.rs`); Pyright itself in `pyright_follows_the_chosen_interpreter` |
| Both pages make one choice | `an_interpreter_chosen_before_the_service_migrates_to_a_tool_choice` |
| Trust withdrawn | the same real test: neither environment runs |
| Conda, including Windows folders | `a_conda_environment_gets_its_folders_and_names`, from the documented layout. No real conda environment was run on any system |

**Changed behaviour:** with nothing chosen, tasks, tests, debugging and Pyright now use the project's own environment, as packages, profiling and evaluation already did. Before, they used Python from `PATH`.

Two defects found on the way and fixed:

- A task whose program is an absolute path (every task with a chosen interpreter) did not get the `PATH` that the environment preview showed, so programs it started could be another version.
- Java debugging took the saved `java` program for the JDK's folder, so Debug could use another JDK than Run (`debugging_starts_the_java_of_the_chosen_jdk`). No real Java debug session was run, because java-debug is not available.

A third finding was in a test, not in Sorite: `a_full_outbound_queue_restarts_and_resynchronises_instead_of_dropping_edits` failed once in the full local run. Eight copies at once reproduced it (5 of 24 failed): the first fake server could be replaced before it stopped reading, and then its replacement was the one that stopped. The test now waits for the first server to have stopped; 80 of 80 passed under more load. No time limit changed.

Not verified: Windows and macOS (CI), real conda and pyenv installations, and debugging with debugpy in the chosen environment beyond the plan (debugpy is not on the VM).

### Part 4: .NET target framework and configuration {#p4-037-dotnet}

The experimental Roslyn server now follows both ([design](../architecture/languages.md#build-selection), [first measurements](../adr/0108-dotnet-intelligence-architecture.md#stage-1-context)). csharp-ls stays the default, has no way to follow either, and keeps its label.

| Requirement | Evidence |
|---|---|
| Diagnostics are those of the selected `#if` branch | `roslyn_language_server_follows_the_selected_framework_and_configuration` (`dotnet_real`; Linux VM, .NET 10, roslyn-language-server 5.13.0-1.26514.10): `net10.0` to `netstandard2.0`, then Release |
| Another framework restarts nothing; a configuration restarts once | the number of started services in the same test |
| Requested, applied and verified are told apart | the same test: the framework is verified by the server's own list, the configuration only applied, because no request reports it |
| Nothing is answered for the wrong build | `requests_name_the_chosen_build_and_another_one_needs_no_restart` (scripted server): requests wait for the list; a build the file is not in is reported and gets the default |
| A framework that is no longer declared is not claimed | `a_selected_framework_and_configuration_reach_the_server` |

Two findings from running the real test many times (it failed about half the time at first):

- With nothing selected, the Roslyn server answers for the framework it loaded first, and that differs from start to start. A project with several frameworks therefore needs a selection for repeatable answers.
- **Product defect, fixed:** when a server restarted while it still owed diagnostics, the new process was not asked until something else changed. The old ones stayed on screen. This could happen with rust-analyzer too. `diagnostics_are_asked_again_when_the_server_restarts_before_answering` fails without the fix. The real test then passed 12 of 12.

The requests are Visual Studio's additions to the protocol, not a documented contract. A server version without them answers with its default, and the selection is then not reported as verified. Not verified: Windows and macOS (CI), and solutions larger than the test's.

### Part 4: Java, Node.js, Rust, C and C++ {#p4-037-other-languages}

Each language was measured first: choose another compiler or runtime, then look at what really ran. Real tools on the Linux VM; the tests are opt-in and run in CI's real toolchain jobs.

| Language | Found | Evidence |
|---|---|---|
| Rust | **Product defect, fixed:** a chosen `rustc` reached neither builds nor rust-analyzer | `a_chosen_rust_compiler_reaches_builds_and_rust_analyzer` (two rustup toolchains, both 1.97.0; told apart by their folders) |
| C and C++ | **Product defects, fixed:** in a build folder made with another compiler, CMake lost the build type, the compile database and ASan's flags; Meson kept the old compiler; Make never got the choice | `another_compiler_reaches_every_build_system` (GCC 13, Clang 18), `another_compiler_starts_a_build_folder_over_with_its_settings` |
| Java | Programs and Gradle already followed it; the evaluated model did not say which JDK it ran on, now it does | `another_jdk_reaches_programs_and_gradle` (JDK 21 and 25) |
| Node.js | Files and scripts already followed it | `another_node_reaches_files_and_scripts` (22 and 24) |
| TypeScript | Nothing to select: the service takes the nearest `tsconfig.json` | |

**Product defect, fixed:** Gradle and Maven modules and TypeScript references were offered under **Select Build Configuration…**, although no server can follow them (`modules_are_not_offered_as_build_variants`).

- Gradle 8.14.3 refuses to run on JDK 25 and says so; Sorite does not pick another JDK for it.
- `cargo test` sets `LD_LIBRARY_PATH`, which changes what `rustc --print sysroot` answers. The Rust test runs itself again without it.
- Not verified: two Rust versions (the VM has one), MSVC beside Clang on Windows, JDT LS with a chosen JDK. The C++ test runs on Linux only, because `gcc` is Clang on macOS.

### Part 5: what an unfamiliar folder needs {#p4-037-folder}

Opening a folder now says what it needs ([how it works](../architecture/toolchains.md#folder-needs), [guide](../guides/setup-and-capabilities.md#folder-needs)); provider contract 3.40. The guide had claimed a notice for missing tools that did not exist. There is one now, and its other claim, an entry in Problems, is removed.

**Real repositories.** What 20 repositories need was written down by hand from their own files (`tools/perf/corpus-setup.toml`): 14 of the corpus and 6 framework samples. `corpus.py setup` opens each one restricted. All 20 agree, 0.5 s or less each (debug build, Linux VM). They did not at first:

| Repository | What was wrong | Now |
|---|---|---|
| Express | `"node": ">= 18"` was not understood because of the space | Read |
| MediatR, other solutions | The projects of a solution were not read; one runtime stood for all | Members are read, each runtime is a need |
| gson, PetClinic | The enforcer rule and `java.version` were not read; a Gradle toolchain counted in a Maven build | Read; only the build in use counts |
| Django sample | Not found: it has `manage.py` and `requirements.txt` only | A Python project |
| Angular and FastAPI samples | Bun was not mentioned | A note |
| Arrow | `python_requires` in `setup.py` was not read | Read as text |
| Newtonsoft.Json, eShop | Computed versions were called missing | Undecided |
| axum, fmt, json | Scripts beside pages asked for Node.js | Single files, no notice |

The hand-written list and the fixes were made in one session, so this shows that the readers handle these repositories, not how often they are right on others. The comparison runs in the manual corpus job on three systems; **so far only on Linux**.

**Tests.** `crates/ide-core/tests/project_setup.rs` uses a made-up machine: six ecosystems with nothing installed, tools that do not fit, a solution's runtimes, computed versions, loose scripts, the notice once. Its wrapper scripts record being started, and none was. `the_notice_about_missing_tools_opens_what_the_folder_needs` covers the way from the notice to the page.

**Limits.** Projects deeper than four folders are not found (Rust benchmarks in nlohmann/json). A Makefile that belongs to an R package counts as a C++ build (Arrow). `CMakePresets.json` naming Clang is a need beside the default compiler.

### Part 6: where managed tools are kept {#p4-037-storage}

Tools Sorite installed move out of the settings folder at the first start ([what happens](../architecture/toolchains.md#managed-storage), [decisions](../adr/0061-managed-tool-installations.md#amendment-2026-12-25-storage-as-built-p4-037)).

| Case | Test |
|---|---|
| Moved whole: same files and hashes, no download, old path followed | `installed_tools_move_to_the_new_folder_whole_and_without_a_download` |
| Choices, an override set in Sorite and one written by hand follow; repair and deletion of downloads | `tools_move_out_of_the_settings_folder_and_choices_follow` (core) |
| Repair without the network, from the download kept in the old folder | `a_repair_uses_the_download_kept_in_the_earlier_folder` |
| Another window, both folders, a folder that does not match | `what_cannot_move_stays_and_keeps_working` |
| A linked folder is left alone; its tool is repaired and removed there | `a_linked_folder_is_left_to_its_owner` |
| A running program, started outside Sorite, prevents moving and removing | `a_running_program_keeps_its_tool_in_place_until_it_ends` (Linux) |
| A removal interrupted in the old folder | `an_interrupted_change_in_the_earlier_folder_is_settled_there` |
| Downloads: other files, partial and running ones are spared | `deleting_kept_downloads_spares_tools_other_files_and_running_downloads` |
| The settings page | `installed_tools_are_repaired_and_their_downloads_deleted` |

This also closes the limitation tracked since the 013E checkpoint, removing a tool that a task or debug session uses, on Linux and Windows. **Not verified:** a move across disks, a running program on Windows, and any of this on a physical machine.

### Part 6: opening a folder wrote to it {#p4-037-opening-writes}

**Product defect** of part 5 (`208deed0`), found by the .NET jobs of run 51828644694 (`msbuild_evaluates_each_target_framework_only_when_trusted`). To learn which programs a folder's builds need, Sorite resolves its tasks, and two providers made folders while resolving: `obj` for .NET, and `build` with a question file for CMake. So opening a folder created them, also before it was trusted. Nothing ran and no file was changed.

- **Fixed at the contract.** A resolved task now lists what its program expects to find (`TaskPlan::prepare`, contract 3.41), and the core makes it right before the program starts. Resolving writes nothing.
- **Regression tests:** `a_bare_machine_is_told_what_six_ecosystems_need_and_nothing_starts` compares the folder before and after opening. The CMake task test checks that resolving makes no build folder. The two tests with real CMake and MSBuild pass (Linux).

### Part 6: licences and the Roslyn extension {#p4-037-licences}

- [External tools and their licences](../development/external-tools.md): about 60 tools, what was read for each, and what a new downloadable tool needs. Six entries were not re-read and MSVC's was not read; the page says which. No tool was added to the catalogue.
- [How the Roslyn extension could be provided](../adr/0108-dotnet-intelligence-architecture.md#provisioning): proposed, waits for the owner. Measured: 34 KiB, and the same bytes from two folders once source paths are mapped.

### Part 6: attaching to Node.js {#p4-037-node-attach}

A program started with `node --inspect` is attached to by its address, under the rules of P4-026: this computer only, on Linux only the person's own program, never an agent ([guide](../guides/debugging.md#tracepoints-modules-and-attaching-to-a-listening-program)).

- **Not by process number.** Node.js opens its inspector only when told to. The refusal says how to start the program.
- **Child processes are not followed:** js-debug would change the environment they get.
- **Stopping detaches.** js-debug debugs the program in a child session, which could have asked to end it. The core now decides: a child of an attached session never sends `terminate` and always asks to leave the program running (`a_child_of_an_attached_program_never_ends_it`, with the fake adapter).
- **With js-debug itself:** `js_debug_attaches_to_a_listening_program_and_detaching_leaves_it_running`, in CI only. js-debug is not on the development machine, so it had not run when this was written.

### Part 6: the value view {#p4-037-values}

A paused value is laid out as a table, fields, JSON or XML ([guide](../guides/debugging.md#value-view), [design](../architecture/debugging.md)).

- **Nothing runs program code on its own.** Rows are read automatically only for C, C++ and Rust, whose adapters read memory. debugpy calls `repr()`, so with it the person presses **Read Rows** first. `a_list_of_objects_is_a_table_whose_rows_are_read_when_asked` counts the requests the fake adapter gets; four unit tests cover the layouts and lazy values.
- **With real debugpy 1.8.22:** the guide's picture is a paused Python program with four orders.
- **A defect found on the way:** the debugger's tabs ran past the dock and under the Agents panel in a narrow window. They now take two lines; the native agent session test checks every tab.
- **Not done:** layouts contributed by extensions. The table with a real C++, Rust, C# or JavaScript debugger was not looked at.

### Part 6: threads and tasks {#p4-037-threads}

The **Threads** tab says where every thread is and what blocked ones wait for, and lists asyncio tasks when asked ([guide](../guides/debugging.md#threads-and-tasks), [design](../architecture/debugging.md)).

| Requirement | Result |
|---|---|
| Threads and their states | Function and line for every language, from the debugger |
| Locks and synchronisation | C, C++ and Rust, derived from call stacks. Who holds a lock: **unavailable**, no adapter reports it |
| Tasks, futures and async call chains | Python asyncio, observed. .NET, Rust and JavaScript: **unavailable** |
| Deadlock evidence | A circle of asyncio tasks. For threads only that several wait for a lock |
| Nothing run on its own | Call stacks run no code. Tasks are evaluated on a button; agents cannot send `evaluate` |

- **With real debuggers, on Linux:** `lldb_dap_call_stacks_say_what_blocked_threads_wait_for` (C++), `…_blocked_rust_threads_wait_for` and `debugpy_lists_the_asyncio_tasks_when_asked`. The names were also read from GDB by hand.
- **Found by the screenshot:** Rust's locks do not enter the C library, so its threads had no wait at first. The Rust names and test were added.
- **Not verified:** the macOS and Windows function names, which come from the systems' documentation.
- **A defect found on macOS and Windows** (run 51921431044, 2026-12-26): both tests waited for threads that never appeared. Since LLVM 21, lldb-dap answers its first `threads` request with the list from before the program ran, so the first stop showed one thread. Linux has LLVM 18 and did not show it. Sorite now asks once right behind `configurationDone`; `the_first_stop_shows_the_threads_there_are_now` failed before. The function names on the two systems are still to be confirmed by the next run.

### Part 6: debugging a web page {#p4-037-page}

A **Web Page** run configuration opens a page of this computer in a Chromium-based browser under js-debug ([guide](../guides/debugging.md#debug-a-web-page), [design](../architecture/debugging.md)). Provider contract 3.43.

- **Limits that hold everywhere:** loopback pages only, checked by the core when the configuration is saved and again when the session starts; a new empty profile each time, deleted afterwards; no arguments for the browser; never by an agent, even when its charter names the configuration.
- **Tests:** `a_page_is_debugged_with_a_profile_that_is_deleted_afterwards` (fake adapter), `an_agent_opens_no_page_in_a_browser`, and four checks of the plan and of finding a browser.
- **With a real browser:** `js_debug_stops_in_a_page_of_a_real_browser` stops in a served file, reads a local, ends the browser and checks that its profile is gone. It runs in CI only, because js-debug is not on the development machine; it passed in extended run 51850957076 on `884efa46`, after [a defect it had found](#p4-037a-xauthority) was fixed.
- **Not verified:** browsers on Windows and macOS, Edge and Brave, and a page of a bundler such as Vite.

### Runs on part 6 {#p4-037-ci-part-6}

Extended run 51833709404 on `a155b20d`:

| Jobs | Result |
|---|---|
| Rust (macOS) | **Failed**: two tests that [the run on part 5](#p4-037-ci-part-5) had found already, fixed in `47cf2bd5` |
| Debugger acceptance (Linux) | **Failed**: `lldb --version` could not answer in discovery's 3 s while 18 real debugger tests and their builds ran side by side, so the agent test was refused, as it should be. An environment failure. Linux now runs them one at a time, as Windows and macOS do; the limit is unchanged |
| Native and WebView builds for Apple silicon, WebView build for Intel Macs | **Cancelled, not verified** |
| All others | Passed, js-debug attaching to Node.js and Rust on Windows among them |

Extended run 51832688975 on `94d8b8ca` was **cancelled, not verified**. The push runs 51837805749 on `47cf2bd5` and 51841037251 on `de4d3ae1` passed. Extended run 51841036354 on `de4d3ae1` is recorded [below its fix](#p4-037a-join).

Extended run 51850957076 on `884efa46`, as far as it had finished when this was written: every Linux job passed except Rust on Linux, still running, the page and waiting-thread tests among them. The WebView and preview host jobs passed on Linux, Windows and macOS. Rust on macOS and the native build for Apple silicon were **cancelled, not verified**. Rust on Windows and four development builds were not finished.

Extended run 51843651080 on `616198c1`:

| Jobs | Result |
|---|---|
| Debugger acceptance (Linux) | **Failed**: the two tests that [the run before](#p4-037a-join) had found; this commit did not have the fix |
| JavaScript tools (Linux) | **Failed**: the page test, by [a product defect](#p4-037a-xauthority) |
| Rust, WebView candidate and preview host on macOS | **Cancelled, not verified** |
| All others | Passed, Rust on Windows among them |

The push run 51843646000 on `616198c1` passed except for Rust and the preview host on macOS, which were **cancelled, not verified**.

### Runs on parts 4 and 5 {#p4-037-ci-part-5}

Extended run 51823669446 on `ab69c7cf`:

| Jobs | Result |
|---|---|
| Rust (Windows) | **Failed**: two C++ task tests. Test defects: one compared a path with `/` where Windows joins with a backslash, the other expected no variables although MSVC's environment is set there. Both now check what they mean |
| Rust (macOS), WebView candidate (macOS), three macOS development builds | **Cancelled, not verified** |
| All others | Passed |

Extended run 51828644694 on `208deed0`: five Linux jobs failed (.NET SDK 10.0 and 11.0, C++, dependencies, tests and coverage) in [the defect above](#p4-037-opening-writes); in the last one the stray `build` folder counted as a second Git change. The .NET, CMake and multi-root tests pass on the fix locally; Conan and vcpkg wait for CI. The corpus comparison passed on Linux, Windows and macOS.

Its other failures were not that defect:

| System | Test | Cause |
|---|---|---|
| macOS | `a_bare_machine_is_told_what_six_ecosystems_need_and_nothing_starts` | **Discovery defect, test hosts only:** a described machine's system root applied to folders but not to locator programs, so the Mac's own `/usr/libexec/java_home` was asked. Fixed; `a_locator_program_is_the_described_machines_own` checks it |
| macOS | `make_and_standalone_tasks`, `another_compiler_starts_a_build_folder_over_with_its_settings` | Test defect: they expected no variables, but macOS names its SDK. They now check for build settings |
| Windows | the same two C++ tests | Test defects, as in the run above |
| Windows | `a_program_that_reads_input_runs_in_a_terminal`, `a_projects_own_variables_reach_what_is_started_for_it` | Harness races: each read the output right after an earlier event. They now wait for the line they check |

**Cancelled, not verified:** WebView candidate (macOS), WebView build for Apple silicon, native build for Intel Macs.

### A variable lost while typing {#p4-037-typing}

The extended run [51811399533](https://github.com/rowan-smith/Sorite/actions/runs/51811399533) failed on Linux in `a_projects_variables_are_set_in_the_settings`: the variable was saved with an empty value. **Product defect:** the text fields of that page had no ids of their own, so a line that appeared above them, for example when tool discovery ended, took the focus away and the text typed next was lost. The fields of the settings pages, run configurations and tasks now keep their id. `a_variable_being_typed_survives_a_change_above_it` changes the page between the click and the typing.

Everything else that ran passed: Rust on Windows and macOS, all eleven real toolchain slices including `debug-acceptance`, both .NET SDKs, the preview host and WebView candidate on three systems. **Not verified:** the native build for Apple silicon and the WebView build for Intel Macs, cancelled without a runner.

The same test failed again later, on the VM, in a different way: a click on **Edit Variables…** did nothing. **Product defect:** "Reading project files…" was a line of its own above the buttons, so each re-read moved them away from the pointer. It now stands beside the heading. Six copies at once failed 8 of 72 times before and 0 of 120 after; `reading_project_files_again_moves_no_button` checks it.

### CI: run 51819457410 (extended, `298139c6`) {#p4-037-ci-298139c6}

| Finding | Cause |
|---|---|
| Linux, `a_projects_variables_are_set_in_the_settings` | Product defect: the moving buttons [above](#p4-037-typing), fixed |
| Linux, `a_log_follows_pauses_searches_and_stops_with_the_window` | **Harness:** the test wrote a line before its click on **Pause** was handled. It now waits until the log is paused; six copies at once passed 120 of 120 |
| `debug-acceptance`, `python_through_the_desktop_app` | **Harness:** since the project's own environment is the default, two entries name `.venv`, and the test matched both. With debugpy 1.8.22 it now passes on the VM to the end |

### CI: Maven Central {#p4-037-ci}

The slice `dependencies-packages` failed twice on its four tests that download from Maven Central. Its cache of downloads was shared by all Java slices, and its first entry (12 MB) always matched exactly, so it was never saved again and these tests fetched everything each time. Each slice now has its own cache, saved after a failed run too. Whether refused downloads were the only cause is not proven yet: the next run's messages carry Maven's own reason (`d0d14e66`).

The third failure (run 51792948407, before the separate caches) says "could not be resolved from the configured repositories" for Maven and "Gradle could not resolve it" for Gradle. That still does not name the HTTP answer.

Asked from the development machine on 25 December, Maven Central (behind Cloudflare) answered some requests for `commons-text-1.12.0.pom`, a file that exists, with **404** and `Retry-After: 10562` (about three hours); the others got 200. Over 20 requests to both host names, 5 were answered so, apparently by the address the request left from. A build tool cannot tell this 404 from a missing artefact, which fits the messages above. That the CI runners got the same answer is not proven: the job now prints how both host names answer it before the tests. Maven and Gradle remember "not found", so those records are removed before a failed run's downloads are cached.

Run 51803266062 (on `9a3eb34d`): both host names answered 200 on the runner, and the slice passed with the separate caches. That fits the explanation; it does not prove what the earlier runners were told.

### CI: Windows findings of run 51792948407 {#p4-037-windows}

| Test | Cause | Kind | Change |
| --- | --- | --- | --- |
| `search_targets::results_follow_edits_and_file_changes` | Polling's first look at a folder was reported to the search as a change, so current results were called out of date (`Changed(7)`). The same count was reproduced on Linux. | Product | Such folders count only when modified after the search. New test `starting_to_check_a_folder_is_not_a_change` fails without the fix. The old test also relied on the false reports for its second file; it now has a file of that folder open. |
| `session::switching_workspace_stops_services_without_blocking` | A 200 ms clock on a loaded runner. | Harness | The server in the test now never ends by itself, and the test checks that it is still running when the switch returns. |
| `the_ai_window_is_named_works_from_the_keyboard_and_idles_while_hidden` | The folder's file list arrived after the bounded settling. | Harness | Waits for the file list first; the check that nothing rebuilds the view is unchanged. |

In that run the Linux and macOS Rust jobs passed. Both native macOS builds were cancelled before they ended, so they are not verified by it.

### CI: macOS finding of run 51803266062 {#p4-037-macos}

`installed_fonts_are_found_and_measured` failed on macOS: a font family in the list was not found when it was asked for by name. The system scan lists font files in an order that differs each time. When two files hold a family's regular face and one of them has no letters, that order decided which one was looked at. **Product defect:** a font offered in the settings could then be reported as not installed. The faces are now looked at in a fixed order and the first with letters is taken. `a_family_with_two_regular_faces_does_not_depend_on_their_order` fails without the fix (on Linux, with two fonts under one name); the macOS test itself waits for the next run.

### CI: run 51803266062 (extended, `9a3eb34d`) {#p4-037-ci-result}

| Job | Result |
|---|---|
| Linux Rust, the other real toolchain slices, WebView and native builds on Linux and Windows | Passed |
| macOS Rust | One failure: the font finding above. Product defect, fixed |
| Windows Rust | One failure: `an_open_page_costs_no_work_and_opening_again_leaves_nothing` counted one reading more than expected |
| Real toolchains, `debug-acceptance` | Five desktop workflows waited for a build that never started |
| macOS native build (Apple silicon) | Passed |
| macOS WebView builds, Intel native build, WebView candidate and preview host | **Not verified:** no runner took the jobs |

- **Windows, agent files page.** The reading is the one the page makes when the system reports a change in its folders. The likeliest cause is a late report of the files the test had just written; it was not reproduced on Linux, so this is inferred. **Harness:** the test now needs one round of 50 turns without any reading, allows at most two readings before it, and still fails for a page that keeps reading.
- **Desktop workflows.** Since part 1, Build and Test ask once when several tasks fit, and these tests did not answer. **Harness:** they now take the first task with Enter. On the Linux VM the Rust and the mixed workspace workflows pass to the end with real tools. C#, Python and Java got past the question or were stopped by tools this machine lacks (netcoredbg, a system debugpy, JDT LS); the next run has to show them.

## P4-038: development containers {#p4-038}

**State: partly delivered, blocked for the rest.** The package was narrowed by the owner's decision D6 (11 December 2026). Building and starting a container needs the Docker provider (DS-007), which waits for the DS-006 checkpoint and ADR 0116. The package file stays with that note.

| Requirement | Result |
|---|---|
| Recognise development container definitions | Done: `ide-languages/src/dev_container.rs`, read on the worker that reads project requirements, shown under [What this folder needs](../guides/setup-and-capabilities.md#dev-containers) |
| Schema support | Done: a schema of Sorite's own, written from the public list of properties (containers.dev) |
| Explicit action to build and start | **Blocked** by DS-007. The page says that Sorite can't do it yet |
| Containers as execution targets | [Assessed](../architecture/platform/remote.md#containers), not delivered: there is no transport, and seven kinds of launch still use this machine only |
| Other engines | [Podman assessed](../architecture/platform/remote.md#other-engines) from documentation; nothing was run |
| Environment-specific execution profiles | [Assessed](../architecture/platform/remote.md#environment-profiles): existing settings cover this machine; a target field comes with the first target that works |

**Decisions.**

- Reading works in Restricted Mode, because nothing is run. A definition that a link takes out of the folder is not read.
- At most 256 KiB a file, 16 definitions a folder, 32 lines a heading and 300 characters a line.
- Variables are named without their values. Commands are shown as written, since they are what a person has to judge.
- The definitions' folders are watched, one check for each open folder, and only after the requirements were asked for. Without that a change went unnoticed; the test found it.
- The published schema is only in another repository, so it was not copied. Properties Sorite does not know are accepted.

**Tests.** Five unit tests of the reader; `a_development_container_is_explained_and_never_started` (the folder is unchanged afterwards, and an edit is followed) and `a_folder_without_projects_shows_its_container` in the core; `development_containers_are_checked` for the schema; `a_development_container_is_explained_in_the_settings` in the native window.

**Interface.** Part of an existing settings page, with its components and tokens; no new command, no setting, nothing drawn or polled while the page is closed.

**Sorite used on this change**, session 19 of the [persistent CLI](#persistent-cli), by the development agent: 10 calls, 2 refused, 123.9 s waiting, of which 106 s for rust-analyzer to load, 15 KiB of answers. The question was which launches could go to a container. References of `ExecutionTarget` gave more than a hundred places; references of the field `ProcessSpec::target` gave eight and settled it: only the language server client and the debug adapter connection set it. A text search for the same assignment returned twenty lines about unrelated fields and missed both, because its output was cut at twenty. The answer agrees with the list kept since PF-011. Problems: the first request for that field ran past its ten seconds, the same request took 1.1 s later; one path was guessed wrong and one line number was wrong, both by the agent.

### CI: run 51850957076 (extended, `884efa46`) {#p4-038-ci}

| Jobs | Result |
|---|---|
| Linux jobs, with the debugger acceptance and the real browser test; WebView candidate and preview host on three systems | Passed |
| Rust (Windows) | **Failed**: `the_branch_selector_follows_the_repository`. The test's own `git checkout` was refused, reason not recorded. **Unresolved**, listed in P4-040; the test now prints Git's message |
| Rust (macOS), WebView and native development builds for Apple silicon | **Cancelled, not verified** |
| Native and WebView development builds for Intel Macs | Passed |

### CI: run 51855299547 (extended, `8e62eea4`) {#p4-037a-windows}

| Jobs | Result |
|---|---|
| Rust (Linux and macOS), WebView candidate on three systems, preview host on Linux and Windows, all development builds, all real toolchain slices, kernel limits, .NET SDK 10 and 11 | Passed |
| Rust (Windows) | **Failed**: `a_running_program_is_recorded_and_goes_on`, `a_cancelled_recording_is_ended_in_the_program_and_its_file_deleted`, `a_recording_is_refused_with_the_tools_reason_and_never_leaves_its_folder` |
| Preview host (macOS) | **Cancelled, not verified** |

**Product defect, Windows only, since P4-037A part 3.** Windows reports the processes of a job by number, without a name, and Sorite left the name empty. A profiler is offered for a program it recognises by name, so **Record CPU** and **Record Allocations** never appeared there. The first process of each tree now carries the name of the program it was started with (`ide_process::TreeUsage::program`), checked on every system by `job_trees_count_cpu_once_and_never_sum_partial_memory`. Before a recording starts, the process is still read again and refused when it is not that program. **Confirmed on Windows** by run 51867096018 on `c1210dd5`, where all three tests passed.

**What stays open:** the processes below the first have no name on Windows, so a Java program that Maven or Gradle started is not offered. Reading their names needs one more Windows call in `ide-sys`, which the [unsafe policy](../adr/0064-unsafe-rust-exception-policy.md) leaves to the owner.

## P4-039: remote development, contract and assessment {#p4-039}

**State: done; accepted by the owner on 2026-12-26** ([ADR 0117](../adr/0117-remote-development.md#owner-decision-2026-12-26)). No transport, no helper program and no slice was built here. The approved experimental WSL slice is P4-039A.

| Requirement | Result |
|---|---|
| Written assessment: tools only, or a core on the target | [Remote development assessment](./remote-development-assessment.md): the core on the target is recommended |
| Proposed decision record | [ADR 0117](../adr/0117-remote-development.md), with six questions for the owner |
| A contract so that work can run on a named target | [One rule](./remote-development-assessment.md#contract) for every process: it goes to the target of its folder, or is refused |
| Contract tests with a loopback target | `nothing_of_a_folder_elsewhere_starts_here` (a task, a terminal and Git, none of which names a target; closing the folder ends it), `a_folder_on_another_target_starts_nothing_here` (`ide-process`); the synthetic target's older tests pass unchanged |
| Local behaviour unchanged | The regression suites below |
| A slice on WSL or SSH | WSL: approved on 2026-12-26, built as the experiment [P4-039A](#p4-039a). SSH: not started |
| Attaching a debugger to another computer | Assessed: keep refusing it. The adapter attaches on the other machine once there is a workspace host |

**The gap that was closed.** Only the language server client and the debug adapter connection named a target ([found with Sorite](#p4-038)). Everything else would have started on this machine for a folder that belongs elsewhere. The rule sits in `Supervisor::spawn`, with a check for terminals, which start another way. Its cost for a local folder is one lock on an empty list for each started process.

**Interface.** None: nothing a person can choose exists yet.

**Not verified.** No WSL, SSH or container was used. The comparison rests on this code, the synthetic target and the documentation of other editors.

## P4-039A: experimental workspace host in WSL {#p4-039a}

**State: built as an experiment on 2026-12-26. Not production-ready and in no product build.** It works in a real WSL 2 distribution on a CI machine. How to try it: [WSL experiment](../development/wsl-experiment.md).

| Requirement | Result |
|---|---|
| A separate program that holds the existing core | `sorite-workspace-host` (`apps/workspace-host`). It calls `ide-core`; no part of the core is written twice |
| One protocol that knows nothing of WSL | Over the input and output of a started program. `crates/ide-remote`, below the core like every library ([ADR 0050](../adr/0050-platform-contracts-crate.md)). Only its `wsl.rs` knows how WSL starts one. SSH and containers are not implemented |
| Version negotiation | Both sides name their version; a different one is refused with both numbers (`another_version_is_refused_with_both_numbers`) |
| Unsaved text stays here; edits and saves name a revision | `a_file_is_edited_here_and_saved_there`, `the_host_refuses_what_is_not_the_text_it_has` |
| A file that changed there asks | `a_file_that_changed_there_is_never_overwritten_unasked`: also when it changes again between the question and the answer |
| Cancellation | `a_cancelled_question_is_answered_once`. A save is not taken back; its answer says what became of it. A task is stopped (`a_task_runs_there_and_can_be_stopped`) |
| A lost connection loses no text | `a_lost_connection_loses_no_text`, `after_a_lost_connection_two_changed_texts_ask` |
| Trust for each target, target added by the person | Asked before anything is started, held for the session only, never stored. No file of a folder can name a target |
| One task and one language server there | Cargo and rust-analyzer, [measured below](#p4-039a-measurements) |
| Everything else is refused and never runs here | The document has no file here, so no local feature applies to it. The protocol has no message for anything else |
| Settings, consent, credentials and AI calls stay here | The protocol has no message for them. The host starts with an empty settings folder and a credential store in memory |
| The host is not trusted | `what_is_not_a_message_ends_the_connection` (seven kinds), `an_answer_to_nothing_or_to_something_else_ends_the_connection`, `a_name_that_leads_elsewhere_ends_the_connection`, `a_host_that_floods_is_cut_off`, `a_silent_host_is_given_up`, `a_host_cannot_change_a_text_that_was_edited_here` |
| No listener, no debugger attach, no remote Docker | None exists |
| Not in release packages | `release_features.py`. Its entry for the preview host named the wrong workspace and therefore checked nothing of it; this is corrected |

### Checks {#p4-039a-checks}

| | Linux VM | Windows | macOS |
|---|---|---|---|
| Protocol over the loopback, 21 tests | Passed, 8 more times without a failure | All 20 it has there passed in run [52004847510](https://github.com/rowan-smith/Sorite/actions/runs/52004847510) on `8166e2ba` | All 21 passed in run 52004847510 |
| The window | Passed | Not verified | Not verified |
| The steps of the WSL test, against the host in an environment as empty as WSL gives it | Passed | | |
| A real distribution (`wsl_real`) | | Passed in run [51990998517](https://github.com/rowan-smith/Sorite/actions/runs/51990998517) on `82c3de19`: Ubuntu 24.04, WSL 3.0.5, kernel 6.18. Passed again in run 52004847510 | |

What run [51990998517](https://github.com/rowan-smith/Sorite/actions/runs/51990998517) found in the loopback tests, both fixed:

- **Windows, a defect of the host:** no file opened ("it is not there"). The host follows links before it checks that a file is inside the folder, and Windows gives the result in another form (`\\?\C:\…`) than the folder has. It now uses the form that Sorite uses everywhere. The host is meant for Linux, so WSL was not affected.
- **macOS, a fault of the test:** `a_host_that_floods_is_cut_off` waited in vain. A window reads at most four messages ahead, so a slow one makes the host wait, and what arrives then stays within the allowance of 400 a second. The test now reads everything at one instant, which does not depend on the machine's speed. The limits are unchanged.

### Measurements {#p4-039a-measurements}

One run on the Linux VM with an unoptimised build, host and window on the same machine. The WSL column is one run on the CI machine, also unoptimised, with everything started for the first time.

| | Linux VM | WSL |
|---|---|---|
| Connected, folder open | 32 ms | 5.7 s |
| Tasks found | 16 ms | 3.4 s |
| `cargo run` ended | 117 ms (already built) | 8.5 s (with its first build) |
| First problem from rust-analyzer, in text that is not saved | 2.7 s after typing | 6.8 s after typing |
| Connected again | 32 ms after the host was killed | 3.4 s after the whole distribution was stopped |
| Text typed while disconnected saved there | 30 ms | 3.7 s |

Why WSL took seconds for steps that take milliseconds on the VM was not examined.

### Limits {#p4-039a-limits}

- The host is not installed for the person. Both sides are built from one commit.
- `wsl.exe` starts the host without the person's shell profile. A tool that only the profile puts on `PATH` is found when [discovery](../architecture/toolchains.md) knows its place, as it does for rustup.
- Problems are the only language feature. There is no completion, navigation or formatting.
- Of a task whose output exceeds 4 MiB the rest is not shown.
- A task that reads input or needs a terminal is not offered.
- A chat in Sorite can be given such a document like any text without a file. That stays the person's choice, under the existing consent.
- Not verified: a screen reader, a slow or lossy connection beyond the tests' cuts, and any physical machine (ADR 0098).

### Sorite used for this work {#p4-039a-dogfooding}

Session 30 of the [persistent CLI](#persistent-cli), by the development agent, on the finished change: 5 calls, 1 refused, 117 s waiting, of which 114 s while rust-analyzer loaded. The question was where a document without a file is treated in a way that is wrong for one whose file is elsewhere. The references of one field (2.6 s) gave all its uses in 25 files. **It found a defect:** closing such a file with **Save** answered "it has no location yet; use Save As" instead of saving it there. It is fixed and in the window's test. The refused call named a file that was not opened first; the message said so. No saving of time or tokens is claimed.

## P4-040: reliability and recovery {#p4-040}

Done on 2026-12-26. It began with a finding of CI. What is not done or not explained: [requirements](#p4-040-requirements) and the two unresolved rows in [tests and CI](#p4-040-ci).

### A reviewed commit was refused for no reason {#p4-040-reviewed-plans}

**Product defect, all systems.** `the_version_control_tool_window_stages_and_commits` failed now and then on Windows. Run 51867096018 (`c1210dd5`) printed the reason for the first time: "the repositories changed since this was reviewed; review it again". Nothing had changed. Sorite looks for repositories again on its own, for example after files change, and a plan reviewed before that was refused whatever the search found. Anybody could meet it by pressing **Run** at that moment, on any system; a slow machine makes it likelier.

Now the repository itself is compared, with its branch, and Git still has to plan exactly what was reviewed. An unrelated repository that appears beside it no longer matters. A branch switched in the meantime is still refused.

| Test (`crates/ide-core/tests/vcs_ops.rs`) | Shows |
|---|---|
| `a_reviewed_plan_survives_finding_the_same_repository_again` | Fails with the old rule, with the message of the CI run |
| `unsaved_buffers_and_stale_plans_are_protected` | A plan reviewed on another branch is refused. Before, this test used an unrelated new repository, which was the mistaken rule |

### A click in the Agents window that missed {#p4-040-missed-click}

**Harness race.** `a_proposed_change_set_is_used_from_the_agents_window` failed on Windows in run 51869629369, with an empty commit message after **Use in Commit**, and once on Linux in a full local run on 2026-12-26, where the session dialog did not open. The agent's plan arrives in its own time and puts a line above the buttons. A click aimed before that lands where the button no longer is. Two neighbouring tests already waited for the plan; this one did not. That it is the same cause on Windows is an inference: the run printed no message. The test now waits, and prints Sorite's messages if it fails. It passed 25 of 25 times on Linux with the processor busy, and on Windows in run 51882690152 (`98fddec8`).

**The same in the product.** A person can miss in the same way: a line appears above, and the press lands on a button that was not there. Buttons that grant something (**Approve Session**, **Approve Request**, **Allow** for a service, **Trust Folder**, **Allow Sharing**, and the confirmations of AI) now ignore a press of the pointer unless they have been in their place for 0.3 s. Keyboard and screen readers name the button and always count. Test: `an_approval_that_just_moved_takes_no_click`.

### A save cut short by a crash {#p4-040-interrupted-saves}

**Product defect, all systems.** A save writes a temporary file beside its target and swaps the two. Killed in between, Sorite left `.<name>.<random>.sorite-save` in the project. Nothing knew of it. Before the swap it could be the only copy of a text the person had just asked to save: the copy kept for recovery is made at most every 2 s.

Found by `crates/ide-core/tests/crash_recovery.rs`: a second process edits, saves, writes conversations, settings, breakpoints, run configurations and the session without pause, and tells what is stored; the test kills it at a random moment, opens the same folder and compares.

**The test was wrong first.** The working process stopped by itself after its first round, because it asked for a theme and a breakpoint line that do not exist. Later "kills" killed nothing, and earlier counts (750 and about 2,400) are void. The test now fails when the process ended by itself, and prints what it said.

Each save is now noted before its temporary file exists ([Safe saving](../architecture/lifecycle.md#safe-saving), `crates/ide-core/src/save_notes.rs`).

| Evidence | Result |
|---|---|
| 3 runs of 1,000 kills on Linux (seeds 87109, 174218, 261327), 0 to 0.4 s after the work starts | Nothing that was told as stored was lost. 2 kills left a part of a text: the process died while the system copied it. The person is told where it is |
| `a_save_cut_short_by_a_crash_is_offered_and_leaves_nothing_behind` | The text is offered, the project is clean, and a folder that is not open keeps its note until it is |
| `what_an_interrupted_save_left_is_told_apart` | Each case, and a planted note that names another file does nothing |

CI runs 8 kills per system. `SORITE_CRASH_ROUNDS` and `SORITE_CRASH_SEED` run more or repeat a run.

### Damaged files and a full disk {#p4-040-damaged}

`crates/ide-core/tests/store_damage.rs` damages each file of nine kinds of store in five ways (empty, cut in half, noise, zeros, one bit) and then works: opens the folder, uses every store, edits and saves. The work always went on. Three product defects came out:

- **Settings.** One mistyped line made Sorite use the defaults, with a message. The next setting that was changed then wrote those defaults over the file, model providers included. The file is now copied aside first.
- **Copies of unsaved text.** One that could not be read was skipped without a word. It is now kept under another name and named in a message.
- **Conversations.** One that could not be written because the disk was full left an empty folder, reported as "file not found" at every later start. Empty folders are now ignored and removed after an hour.

`a_full_disk_loses_nothing_that_was_stored` limits the size of a file (0, 1 and 8 blocks), so that writes stop in the middle as they do on a full disk; it runs on Linux and macOS. With `SORITE_SMALL_DISK=/tmp/smalldisk`, a 2 MiB `tmpfs` filled to the last byte, it passed as well ("No space left on device"). Windows is not covered: it has no such limit. What Sorite does with the error is the same code on all three.

What happens for each file: [Damaged files and a full disk](../architecture/lifecycle.md#damaged-stores).

### AI turned off while everything is busy {#p4-040-ai-off}

`turning_ai_off_while_everything_is_busy_loses_nothing` turns AI off and on 30 times, at different moments, while an answer streams, turns of 8 conversations are stored, their text is searched and a file is saved. Every turn is there after each round and after a restart, no request runs on, and the file is saved. No defect found.

### Requests of an agent whose session ended {#p4-040-agent-http}

A request in flight when its session ends is now cancelled. The cleanup report says that the program may have received it. `ending_the_session_cancels_its_request_in_flight` uses a server that never answers. This closes limit 5 of [AG-019](./agentic-operation-validation.md#ag-019).

### Subsystems that named each other's types {#p4-040-shared-ids}

SI-1 to SI-7 and three later ones are resolved. Ids that several subsystems name are in `shared_ids.rs`; a task to run and what came of it are values in `task_requests.rs`. Neither holds state. `ALLOWED` in `crates/ide-core/tests/subsystems.rs` is empty, and public paths are unchanged. No behaviour changed.


### Settings and layouts of two windows {#p4-040-settings-windows}

**Product defect, all systems.** A window wrote its whole settings with every change, as it had read them at its start. A theme chosen in one window was undone by a font size chosen in another, and so was an edit of `settings.toml` by hand. Now a window writes only its own changes (`crates/ide-core/src/settings_merge.rs`, [Several windows](../architecture/lifecycle.md#several-windows)).

| Evidence | Shows |
|---|---|
| `each_window_writes_only_what_it_changed` (`tests/settings_windows.rs`) | Two sessions and an edit by hand: everything is kept |
| `changes_at_the_same_moment_are_all_kept` | 40 keybindings written at once from several threads are all there |
| Unit tests of the merge | Removed keys, nested tables, lists with and without ids |
| `two_windows_keep_each_others_layouts` (`ide-workbench`) | The same for the layouts of two folders and the list of recent ones |

A window does not take over another's changes while it runs. AI history is still written by the last one. The frozen WebView workbench still replaces the whole layout file.

### Findings listed twice {#p4-040-repeated-findings}

Carried from the P4-027 checkpoint. rustc reports a finding once for a library and once for its tests, and Problems and Inspections listed both. Findings that agree in place, rule, source and text are now listed once. There are two ways in: the language server (`a_finding_reported_for_two_targets_is_listed_once`, with a server that repeats itself) and **Analyze Workspace**, which runs a build. Commit `faa65ba7` fixed only the first; the new picture of the guide still showed each finding twice. The tests in `workspace_analysis.rs` now report everything twice.

### A question while the language server loads {#p4-040-loading-question}

A question of an agent that ran out of time while the server read the project said only that. It now names what the server is doing, and `sorite.open_for_analysis` with `wait`. The limit is unchanged. Test: `a_question_that_runs_out_of_time_while_the_server_loads_says_so`.

### Tabs of a narrow bottom panel {#p4-040-panel-tabs}

Carried from the P4-027 checkpoint. The tabs took the room they wanted, which made the panel wider than its place: the right side covered its buttons and also **Apply Changes** and **Cancel** of the Refactoring Preview. The tabs now scroll in the room the buttons leave, and the shown one is brought into view when it or the room changes. Test: `the_panels_tabs_never_run_under_its_buttons`, from 160 to 1200 points and back; it fails with the old layout. In a very narrow window the kind of change beside the preview's title is still covered by its buttons, and the right panel's title is cut.

### Long rows in Problems and Inspections {#p4-040-long-rows}

Carried from the P4-027 checkpoint. A finding wider than its panel ran out of it. Rows now end in an ellipsis, the place keeps up to two fifths of the line, and pointing at a row that was cut shows all of it, further lines included. Screen readers get the whole text. Test: `a_long_finding_stays_in_its_panel_and_is_shown_whole_when_pointed_at`.

### A problem report on request {#p4-040-problem-report}

**Create Problem Report** (application menu, palette) opens an untitled text about Sorite itself ([guide](../getting-started/troubleshooting.md#problem-report), `crates/ide-core/src/problem_report.rs`). Nothing is stored, copied or sent. Folder names, the home folder and values that look like credentials are replaced; settings are listed by name only. `a_report_names_no_folder_and_no_secret_and_stores_nothing` checks each of these, and that messages below a warning are left out. The replacement works by patterns: a message can still name a file or a branch, and the text says so at its top.

### Files of an older version {#p4-040-upgrades}

`trust.toml` of format 1 was replaced without a copy at the next change, and `settings.toml` lost keys that are no longer written. Both are now copied first ([Files of another version](../architecture/lifecycle.md#other-versions)). Tests: `version_one_files_are_migrated`, `a_file_that_cannot_be_copied_is_not_upgraded`, `older_settings_are_kept_before_they_are_upgraded`. No other store has had a second format that is written over the first. Going back is done by hand; there is no command for it.

### JavaScript tests in the mixed workspace {#p4-040-acceptance-js}

Decision D1 of the acceptance review. `acceptance_real.rs` runs Jest in the mixed workspace, beside cargo, pytest, VSTest, Maven and CTest: 2 pass and 1 fails, as written. The packages are pinned with their hashes by `tests/fixtures/acceptance-web/package-lock.json` and installed with `npm ci --ignore-scripts`; `ACCEPTANCE_REAL_OFFLINE=1` takes them from npm's cache only, which passed here. The licences of the 320 packages are MIT, ISC, BSD, Apache-2.0, BlueOak-1.0.0, CC-BY-4.0 and CC0; none is shipped with Sorite. The test also checks now that no test file failed to load, which the counts of passed and failed do not show.

### The development MCP adapter when a side dies {#p4-040-mcp}

`either_side_killed_ends_the_other_and_nothing_waits`: with Sorite killed, the client's next call is answered with an error and the copy of the workspace is removed; with the adapter killed, Sorite ends by itself. A killed adapter leaves its temporary folder behind, because nobody is left to remove it. Same-dispatch parity, malformed frames, an unknown protocol version, refused second calls, limits and disconnecting were covered already (`tools/dev-mcp/tests/protocol.rs`, `agent_bridge.rs`). These tests run on demand and not in CI.

### Hours of work in one session {#p4-040-soak}

`crates/ide-core/tests/soak.rs` works without pause: files are opened, edited, undone, saved and closed, the folder is searched, a task and a terminal run, Git looks again, conversations grow and are deleted, settings change and the language server (a stand-in) is stopped and started. Open files, threads and processes must not grow. Memory is written down and not judged.

**What it found.** Private memory grew by about 1 KiB a round without levelling off: 11 MiB at the start, 38 MiB after 20,881 rounds. A heap profile (Massif) named the indexer's queue. Each save writes a temporary file and renames it; the watcher reports that name, and each one waited in the queue for as long as background indexing was held back for typing. The queue is bounded at 100,000 entries, so this was waste and not an endless leak. A path that is gone and that the index never recorded is not queued any more. `names_that_came_and_went_do_not_pile_up_while_work_is_held` leaves 62 paths waiting after 60 saves of one file without the fix, and at most 6 with it.

With the fix, private memory was 25,528 KiB after 20,145 rounds (20 minutes), and open files, threads and processes were level.

**Three hours** (2026-12-26, 04:13 to 07:13 UTC, Linux virtual machine with 4 cores, other builds running beside it): 114,379 rounds, passed.

| | First third, after warming up | Last third |
|---|---|---|
| Private memory, median | 26,244 KiB | 26,892 KiB |
| Open files, median | 17 | 17 |
| Threads, median | 22 | 22 |
| Child processes, median | 2 | 2 |

Private memory rose by 648 KiB over the run, about 6 bytes a round. That is not explained and too small to act on. Only Linux was measured for hours.

### Services that stop or crash {#p4-040-services}

Traced, not changed:

| Service | After a crash | Evidence |
|---|---|---|
| Language server | Started again with growing pauses and a limit on attempts, which a stable run renews; then it stays down, says so and can be restarted by hand | `lsp_lifecycle` and `declared_lsp` in `ide-languages`, `language_services_restart_and_unload_through_their_owner` |
| Debug adapter | The session ends and leaves nothing of an agent behind. It is not started again by itself: that would run the person's program a second time | `an_adapter_crash_leaves_nothing_owned` |

### Every owner of background work follows one rule {#p4-040-ownership}

ADR 0054 asks that the root cannot forget a part of the core when trust changes, a folder goes or the session ends. Six parts with workers of their own were still handled by hand, and two of them had been forgotten in places:

| Defect | Seen before the change | Now |
|---|---|---|
| Text search results and references by name of the old folder were still shown after another folder was opened | `results_go_with_the_folder_they_were_found_in` failed | They go with any folder they were found in. A folder that is added, moved or removed beside it changes nothing |
| Ending the session did not stop a tool download | `closing_ends_a_running_download` failed: the download ran on | It stops at its next read. A server that sends nothing holds it until the stall limit, as Cancel does |

Debugging, prediction, text search, symbol search, tool discovery and tool installs are subsystems now, and the root passes the same four steps to each. The types they share with others are values in neutral modules, so the list of allowed exceptions stays empty. The check lists every violation at once instead of the first. What stays with the root, and why: [crate architecture](../architecture/platform/crates.md#not-subsystems).

**Used with Sorite itself**, session 22 of the [persistent CLI](#persistent-cli), by the development agent: 8 calls, 2 refused, 104 s waiting, of which 90 s for rust-analyzer to load. Both refusals came from asking before it had loaded; the second one said so and named the call that waits. Then the references to `shutdown` (0.7 s) showed that only one place ends a session, and those to `permission_epoch` (1.0 s, 28 places) gave the lookups that guard themselves by hand (the last row of the table linked above). The two defects were not found by it: they came from reading the fields' uses and from the new test.

### Failure cases of the amendments {#p4-040-amendments}

Most cases asked for by the amendments were tested when their feature was built. This is where:

| Asked for | Evidence |
|---|---|
| Interrupted mixed proposals recover (ADR 0058) | `an_interrupted_change_is_offered_at_the_next_start` and its neighbours in `proposals.rs` |
| Agent session ends by crash, expiry, revocation or shutdown; takeover; results in flight | `agent_cleanup.rs`, 100 cycles included |
| Run identity and exit races, detach leaves an attached target running, a stale target is refused | `program_history.rs`, `attach_joins_a_running_process_and_detaching_leaves_it_running` (which also attaches to a program that has ended, and is refused) |
| Several views, one sampler; none while nothing shows it; bounded history | New: `two_views_share_one_sampler_until_both_are_hidden`. `a_hidden_monitor_takes_no_samples`, `histories_are_bounded_and_say_what_they_left_out` |
| Recordings cancelled or revoked leave nothing | `a_cancelled_recording_is_ended_in_the_program_and_its_file_deleted`, `profiling_needs_trust_and_a_cancelled_profile_leaves_nothing` |
| Tool installs: two windows, interrupted, moved | `two_windows_installing_the_same_tool_install_it_once`, `an_interrupted_repair_rolls_back_to_the_old_installation`, `tools_move_out_of_the_settings_folder_and_choices_follow` |
| Network loss | `a_truncated_transfer_resumes`, `a_failed_connection_is_tried_again_more_and_more_slowly` |
| Agents, skills and capabilities: edits, removal, late results, switch of workspace | `guidance.rs`, `ai_management_tests.rs` |
| External agents: queue pressure, late results, AI turned off, a tool that goes away during a run | `a_flooding_agent_gets_a_bounded_share_of_each_turn`, `an_external_agent_cancels_its_own_call_and_gets_no_late_result`, `turning_ai_off_ends_external_runs_and_none_starts_while_off`, `a_tool_unregistered_mid_run_is_refused_per_call` |
| A newer language server turned off again | `an_experimental_server_is_opt_in_and_never_runs_beside_the_one_it_replaces` |
| Native and server answers compared | `differential.rs` |

### Requirements and evidence {#p4-040-requirements}

| Requirement | State | Evidence |
|---|---|---|
| Crash and unsaved-text recovery with every store present | Done | [Interrupted saves](#p4-040-interrupted-saves), [damaged files](#p4-040-damaged) |
| Limited automatic recovery, visible, with a restart by hand | Done for language servers. Debug adapters end the session on purpose. There is no analysis host and no extension process to restart: extensions are declarations, and a compiled-in service provider that panics fails one read (`a_provider_that_panics_fails_one_read_only`) | [Services](#p4-040-services) |
| Versioned migration with a copy and a way back | Done; going back is by hand | [Older files](#p4-040-upgrades) |
| Shutdown completes or records what is in flight | Done | [Interrupted saves](#p4-040-interrupted-saves), [ownership](#p4-040-ownership) |
| Several windows: settings, trust, index, tool installs | Done | [Settings](#p4-040-settings-windows), `invalidate_caches_is_refused_while_another_window_holds_the_store`, `two_windows_installing_the_same_tool_install_it_once` |
| A redacted report, made only on request | Done | [Problem report](#p4-040-problem-report) |
| Fault injection stays out of release builds | Done: the faults are made from outside (kills, damaged files, size limits, servers that stop answering). The hooks that exist need the `testing` feature, which `tools/ci/release_features.py` refuses in a product build | CI |
| Faults: random kills, failing and full disk, network loss, malformed configuration, edits from outside, hostile content | Done | The sections above; `differential.rs`, `store_damage.rs`, the fuzz slice |
| Slow disk | Partly: conversations (`a_slow_disk_holds_nobody_up_and_later_changes_are_written_once`). No other store was tried on one | |
| Low memory | **Not done.** Rust ends the program when an allocation fails, so what counts is recovery after a sudden end, which the random kills cover. The system's own out-of-memory killer was not tried | |
| Hours of work without growth | Done on Linux: three hours, files, threads and processes level, private memory up 0.6 MiB | [The soak](#p4-040-soak), `soak.rs` |

User interface: the report, the interrupted save and refused settings use the existing notifications, menu and editor. No new kind of dialog was added.

### Intermittent tests and CI {#p4-040-ci}

| Test | Class | State |
|---|---|---|
| `taking_it_back_and_turning_docker_off_stop_what_runs` (Windows, run 51882690152) | Harness race: the test took the permission back before the stand-in program had written down its call | Waits for that record now; the assertions are unchanged. Passed on Windows in run 51891251635 |
| `results_follow_edits_and_file_changes` (Linux, run 51521567528) | Product defect | Fixed earlier, in `9f306117`, with a test of the cause |
| `the_branch_selector_follows_the_repository` (Windows) | Unresolved | Did not fail in run 51882690152. Prints Git's message if it does. Sorite's own Git commands take no optional locks, so the usual cause, a held `index.lock`, is ruled out |
| The WebView window check on Linux ended with status 1 at the close step (run 51578092584) | Unresolved, but not a failure to close | The app left no process behind. The step runs the app's compatibility checks, and the app exits with 1 when one of them fails; the script threw away which one. `cleanup_check.py` now prints it |
| `no_damaged_store_stops_the_work_or_is_written_over` (Windows, run 51891251635) | Harness fault: the test dropped its session without closing it, which the application never does, and listed the settings folder during a write | It closes the session as the application does (`Ide::shutdown` waits for the writer) |
| `damaged_mapping_files_for_a_long_time` (fuzz, seed 51891251635) | Product defect, minor: the message about a wrong name in an icon pack repeated a control character from the pack's own file | Control characters are spelled out. Test: `a_control_character_in_a_name_is_spelled_out`. The same seed passes a million inputs |
| `merge_requests_are_read_when_asked_and_a_comment_is_sent_once_as_shown` (local, full desktop run) | Harness race: after signing in the test waited for the request only, and the files and checks that arrive later moved the button under the press | It waits for everything it waited for the first time. Under load (96 runs, 24 at once) 6 failed before and none after |
| `cancel_stops_a_server_that_never_answers` (Linux, run 51897257932) | Harness race: the test slept 150 ms and cancelled. On a loaded runner the request had not connected yet, so it was never sent and there was no connection to see closed. Without the sleep it fails every time in the same way | It waits until the server has read the request. The other half is a test too: `cancelled_before_it_connects_a_request_is_never_sent` |
| `names_that_came_and_went_do_not_pile_up_while_work_is_held` (Windows, runs 51897257932 and 51900909715) | Product defect, small: a file that was queued while it existed and was gone when its turn came stayed in the queue. "7 paths wait after 60 saves" against the budget of 6, which is unchanged | The queue forgets a file that is gone and was never indexed. Test: `a_file_that_went_is_forgotten_and_nothing_else` |
| `workspace_boundary` (Windows, run 51897257932) | Harness race: the test failed the next reply of any kind, and another one than the save's could come first | It drops the reply to the save by kind |
| `a_check_still_running_at_the_bound_is_said_to_be_running` (macOS, run 51900909715) | Harness fault: with a bound of 60 ms, comparing the files with disk alone took it on a busy machine, and the tool said so correctly | The test asks again, as the tool says. The check it waits for outlasts every such answer |
| `a_build_past_its_time_limit_is_stopped` (Windows, run 51910540461) | Harness fault: the limit of 8 s was spent on compiling the build script, so the script the test waits for never ran | The script is built first; then a file it looks for makes it wait. The limit is unchanged |
| `names_that_came_and_went…` once more (Windows, runs 51910540461 with the fix above in it) | Not explained. Likely the names of the last save had not left the queue yet when the test counted | The test waits up to 10 s for them. The budget of 6 is unchanged, and work is held meanwhile, so a real pile-up stays. Confirmed on Windows in run 51949852946 |
| `rust_tests_through_cargo` (Linux, real toolchains, run 51910540461) | Product defect of AG-020: the run before wrote a lock file, so the projects were being found again while the agent session was approved. What was approved could not be read in that moment, and every test run of the session failed with "the project is no longer available". A build asked for then was refused with the same words | The last known project is used to find out what would run; the start still waits for the new report and compares. Tests that fail without the fix: `tests_can_be_approved_while_the_projects_are_found_again`, `a_build_can_be_asked_for_while_the_projects_are_found_again` |
| `an_agents_build_is_approved_from_the_agents_window` (Windows, run 51915383901) | **Unresolved.** The build had ended, and the window did not say "built, 0 errors, 0 warnings" for 15 s. Which part differed is not in the log | The test now compares the build's own report first and prints it with its problems, so the next failure tells whether the build, its record or the window is at fault. No wait was made longer. It passed in every Windows run since, 51949852946 the last, so the cause stays unknown |
| `names_that_came_and_went…` a third time (Windows, run 51920928082) | Product, most likely: waiting did not help, so a name stayed in the queue for good. On Windows a name can still be there, or be refused, while its file is being removed, and no later report comes. Seen from the code, not from the machine | The newest unknown files in the queue are looked at again with each change, and a name that cannot be read counts as gone. Test of the part: `a_new_file_that_went_without_a_report_is_noticed`. The test prints what the folder holds if it fails again. Confirmed on Windows in run 51949852946 |
| `what_a_build_script_leaves_running_ends_with_the_build` (Windows, run 51920928082, its first) | Harness fault: the process the script left behind had inherited the pipe Cargo reads, and Cargo waits as long as anything holds it. The build could not end by itself; its time limit would have ended it | The shell starts the process, which passes no pipe on. Confirmed on Windows in run 51949852946 |
| `the_scheduler_queues_bounds_and_enforces_the_total_deadline` (Linux, run 51920928082) | Harness race: a request that the test before had cancelled still held its place for a moment, so the first request waited and the second found the queue full | Every test of the file waits until no request of another one runs |
| `a_hidden_monitor_takes_no_samples` (Linux, run 51921431044) | Harness race: while a process of another test ends, its memory cannot be read, and the monitor then gives no total, as it should | The test waits for a sample with a total |
| `names_that_came_and_went…` a fourth time (Windows, run 51927798393) | Mostly the test, and a small part of the product. "7 paths wait" every time, after 60 saves: not a pile. The folder has five subfolders and two files, and Windows reports changed folders too, so exactly these seven are the likely content; the test could not say. One real gap: the names of the very last save were looked at again only with a next change | The status names the first waiting paths. The test now asks for the property itself: nothing waits that is not there, except the removed file the index knows. New files are looked at once more half a second after the last change. Confirmed on Windows in run 51949852946 |
| `a_package_s_own_file_is_compared_and_not_followed`, `projects_and_imports_elsewhere_are_followed` (Windows, run 51927798393, their first) | Product defect on Windows for folders whose path has the long form `\\?\`: `..` in an import was not worked out, so an agent's .NET test run was refused. Nothing unsafe followed | Such paths are worked out by name. Test on every system: `a_verbatim_path_is_worked_out_by_name`. The `?` in that form was also taken for a pattern, seen from the code while fixing the reviewer's points. Confirmed on Windows in run 51949852946 |
| `installed_tools_are_repaired_and_their_downloads_deleted` (macOS, run 51927798393) | Harness race: the tools found on the computer are listed above the button, and they arrived between looking for the button and pressing it | The test waits until the search for tools ended |
| `a_killed_session_resumes_without_redoing_committed_work` (macOS, run 51934386120) | **Product defect on every system.** 45 files were read before the session ended and 254 after it, of 300. The end of the session interrupted the reading of the last one, and that was recorded as "cannot be read". Such a file is left alone until it changes, so search and symbols did not know it, without a word | An interrupted read records nothing. Files that an earlier version recorded this way are tried again once per session, which also helps a file whose permissions were corrected. Tests: `a_read_the_end_of_a_session_interrupts_says_nothing_about_the_file`, `an_unreadable_file_is_tried_again_in_the_next_session` |
| `ordinary_flags_and_folders_are_not_refused`, `a_tool_that_is_not_there_yet_is_refused` (Windows, run 51934386120, their first) | Harness fault: they asked for `target/debug/app`, and a program is called `app.exe` there, so the build was refused for that | They ask for the program by its name on each system. So does the test of what is refused, `folders_of_programs_and_libraries_in_the_project_are_refused`, which would have passed on Windows for the wrong reason. Confirmed on Windows in run 51949852946 |
| `a_problem_in_a_personal_folder_is_counted_and_not_told` (Windows, runs 51934386120 and 51943415086, its first two) | Harness fault, explained by the report the second run printed: the job for Windows and macOS sets `RUSTFLAGS: -D warnings`, the build inherits it as it would for the person, and the two warnings the test planted became errors. Sorite's report was right. Reproduced on Linux with the same flag | The test plants two errors, which no flag changes, and passes with and without it |
| `an_edit_plan_reaches_the_right_lines_of_a_closed_windows_file` (Windows, run 51943415086, its first) | Harness fault: it looked for the opened file by the short form of the temporary folder's path (`RUNNER~1`), and the open file has the full one. The edit itself had been applied | It finds the file by its place in the project |
| `tests_can_be_approved_while_the_projects_are_found_again` (macOS, run [52004847510](https://github.com/rowan-smith/Sorite/actions/runs/52004847510)) | Product defect on macOS, most likely from the code: a program of an agent that ended at once was reported as "failed to start: Invalid argument", although it ran. Its supervisor had already ended too, and macOS refuses to set a time limit on a connection whose other end is closed. Only the answer to a failed start allowed for that. Agent operation is off in product builds on macOS, so only test builds were affected | The refusal is ignored there, since a closed connection never makes a read wait. Test: `a_supervisor_that_has_already_ended_is_still_heard`, which builds that state on every system. It passes on Linux, where the defect never was, and passed on macOS in run [52012725041](https://github.com/rowan-smith/Sorite/actions/runs/52012725041) |

**Extended run 51949852946 on `556c6be4`: Rust passed on Linux, Windows (3,959 tests) and macOS (4,049 tests), none failed.** It is the first run in which all three did for this state of the code. Its real tools found three more points ([findings](#p4-042-tools)): Gradle and two profiling tests.

Extended run 51934386120 on `615a9238`, with real tools on Windows and macOS: Rust failed on Windows and macOS with the tests above, the new jobs with [these findings](#p4-042-tools). On macOS the WebView builds and the WebView window check were cancelled without a runner (**not verified**); the native builds, the preview host and everything on Linux passed.

Extended run 51943415086 on `d7fe9750`: everything on Linux passed. On Windows, Rust failed with the two tests above and no other, and the real tools with Gradle and with LLDB's own defect ([findings](#p4-042-tools)). On macOS the real tools for tests, debugging, languages, C++, Java and JavaScript passed; **Rust, and coverage with profiling, were cancelled without a runner (not verified)**.

Extended run 51927798393 on `62cd8a9a` (the first fixes of the independent review): the tests failed on Windows and macOS with the last three rows above and nothing else, and passed on Linux. The Intel macOS build was cancelled without a runner (**not verified**). Everything else passed. `an_agents_build_is_approved_from_the_agents_window` and `what_a_build_script_leaves_running_ends_with_the_build` passed on Windows.

Run 51921431044 on `5a874494`, with real tools on Windows and macOS: C# providers and the corpus passed on all three systems. Rust on Linux failed with the last test above. Extended run 51920928082 on the same commit: Rust failed on Linux and Windows with the three tests before it. It passed on macOS. The push run 51920905977 passed on Linux; on Windows it [only compiled and checked](#p4-042-tiers).

Extended run 51915383901 on `ee58a1e9` (AW-015): 3 tests failed on Windows, `a_build_past_its_time_limit_is_stopped`, `names_that_came_and_went…` and the last one above. Rust on macOS was cancelled without a runner (**not verified**). Every other job passed. The push run 51915385397 on the same commit passed on Linux, [only compiled and checked](#p4-042-tiers) on Windows, and its macOS job was cancelled too.

Extended run 51897257932 on `c73cbe2d`: Rust passed on macOS and failed on Linux and Windows with the tests above. The native build for Apple silicon was cancelled (**not verified**). Extended run 51900909715 on `02244adb`: Rust on Linux passed, macOS and Windows failed with the tests above; every other job passed.

Extended run 51891251635 on `faa65ba7`: 30 jobs passed. Rust on Windows and the fuzz slice failed with the two tests above. Rust on macOS and the WebView build for Apple silicon were cancelled without a runner (**not verified**).

Extended run 51882690152 on `98fddec8`: everything that ran passed except the first test above. The native build for Intel macOS and the WebView build for Apple silicon were cancelled without a runner (**not verified**).

## P4-041: security and privacy review {#p4-041}

Done on 2026-12-26. The review was done by the development agent that also wrote most of the code: [what that means](#p4-041-independent). Rules that came out of it: [security](../architecture/security.md#shared-temporary-folder).

### Findings {#p4-041-findings}

| # | Finding | Weight | State and test |
|---|---|---|---|
| 1 | **A private key of several lines was hidden only in its first line** wherever output is cleaned line by line: builds, tasks, Git, services. For an agent the rest went to the model | High | Fixed: one `LineRedactor` for all of them, which also removes a key whose first or last line was cut off. `a_key_of_several_lines_goes_whole_however_it_arrives` |
| 2 | **Text an agent reads could pose as reviewed instructions**: a file or a tool's answer could contain the marks Sorite puts around project files the person reviewed. It gave no authority, since tools and approvals never read such text | Medium | Fixed: `ide_ai::framing` makes the marks harmless in every spelling. The independent review found that the plan, the objective and the excerpt of the conversation were left out; they are included since ([G1](./agentic-workbench-validation.md#aw-015-review)). Three tests, one with 200,000 random mixtures, and `a_file_the_agent_reads_cannot_pose_as_a_reviewed_one` |
| 3 | **Programs ran below `/tmp`** on Linux: version checks of tools, before any folder is trusted, and tools working on copies. Another user of the same computer could put `/tmp/rust-toolchain.toml` or `/tmp/.yarnrc.yml` there. Tried by hand: `rustc --version` and `yarn --version` in a folder below ran the planted program | High on shared computers, none elsewhere | Fixed. `a_program_is_never_started_below_a_folder_everybody_can_write`, `nothing_runs_in_a_folder_that_everybody_can_write` |
| 4 | **Names in `/tmp` that can be guessed**: the script Gradle runs, programs built from single C and C++ files, build folders and reports. Another user could own them first and change them after Sorite looked | High on shared computers | Fixed: a folder of the person's own, checked at each use. `the_private_folder_is_never_one_that_others_can_change` |
| 5 | **Copies in `/tmp` could be read by other users**: copies of projects for package changes, recordings, coverage reports, a debugged browser's profile. The documentation said they were private | Medium on shared computers | Fixed: owner only. `a_folder_for_a_tool_is_in_the_cache_and_old_ones_go` |
| 6 | **Settings and trust from the current folder** for a user without a home folder, as in some containers: `.sorite-config` in a cloned repository would have been read, with its trust decisions | High where it applies, which is rare | Fixed. `without_a_home_folder_no_settings_come_from_the_current_folder` |
| 7 | Files of a workspace read without a limit, or through a link, in change impact, unused code and two build tools | Low: memory, and a wait on a very large file | Fixed: bounded, regular files only. `a_changed_file_is_read_within_its_bound_and_never_through_a_link`, `a_file_over_the_bound_is_not_read` |
| 8 | In a program's launch details, a password that begins with a dash and follows `--password` was shown | Low | Fixed: whatever follows such a name is hidden. `a_password_that_looks_like_an_option_is_hidden_too` |
| 9 | The development MCP adapter's command line took over a session folder that others could write in | Low, development only | Fixed: refused. `a_folder_serves_one_session_and_a_strangers_folder_is_left_alone` |
| 10 | 14 dependency alerts | Low | 10 fixed: `css-what`, `domutils` and `parse5` of the documentation site, whose built pages are the same to the byte. 4 remain, [below](#p4-041-residual) |

Found on the way, not a security problem: a lock of a tool installation could look taken for a moment after it was given back, because a program started at that moment has a copy of the lock file until it runs. "It is being changed by another window" was then wrong. The new test for finding 3 made it visible (3 of 30 runs). The lock is now given back by hand: none of 35.

### Subsystems {#p4-041-subsystems}

What was looked at, and the tests that hold it. "Read" means that this review read the code; the others rest on the tests and on earlier reviews.

| Subsystem | Looked at | Held by |
|---|---|---|
| Files and paths | Read: every place in the core and the extensions that opens a file by path (findings 3 to 7) | `workspace_fs`, `links_are_never_followed`, `undo_leaves_changed_results_alone_and_links_are_not_followed` |
| Index stores | Damage and size | `no_damaged_store_stops_the_work_or_is_written_over`, `a_full_disk_loses_nothing_that_was_stored`, `exclusions.rs` |
| Evaluation, analysis hosts and leases | Where scripts and folders are (finding 4) | `trust_and_sharing_are_needed_and_withdrawing_either_closes_the_files`, `leases_are_bounded_in_number_and_size`, `a_file_has_one_identity_whatever_it_is_called`, `an_experimental_server_is_opt_in_and_never_runs_beside_the_one_it_replaces` |
| Hybrid intelligence | Tests | `a_majority_decides_nothing`, `an_answer_computed_while_the_server_started_indexing_again_is_not_proposed`, `a_server_without_a_readiness_signal_gets_no_project_wide_refactoring` |
| Refactoring transactions | Tests | `transactions.rs`, `a_disk_change_during_review_is_refused`, `nothing_is_overwritten_unsaved_buffers_are_protected_and_paths_checked` |
| Extension packages | Read: package reader, installing | `what_cannot_be_used_is_refused_before_anything_is_written`, `permissions_are_never_inherited_by_name_and_kept_by_the_same_package`, manifest fuzzing |
| Extension profiles and suggestions | Tests | `a_repositorys_advice_changes_nothing_by_itself`, `advice_behind_a_link_is_not_read`, `a_cloned_repository_cannot_enable_anything`, `no_preference_overrides_a_restriction` |
| Declared adapters | Tests | `any_change_to_the_approved_program_or_launch_asks_again`, `programs_in_the_workspace_or_the_extension_and_missing_ones_are_refused` |
| Appearance packs | Tests and fuzzing | `links_out_of_the_extension_are_not_followed`, `a_pack_with_a_mistake_is_not_used_in_part`, `svg_fuzz` |
| Tool downloads | Read: unpacking, store, locks | `ide-toolchains` install tests (links in chains, bombs, names), `disabled_sources_and_guided_tools_are_never_downloaded` |
| Services and Docker | Read: how programs are started | [DS-007](./docker-services-validation.md#ds-007), `another_installation_of_the_extension_does_not_inherit_the_permission`, `a_connection_that_leads_elsewhere_is_asked_about_again`, `secrets_go_to_one_call_and_nowhere_else` |
| Development containers, remote | Nothing is started or connected; recognition only | `ide-languages` `dev_container` tests; a process for another target is refused |
| AI context and tools | Read: marks around text (finding 2), stream limits | `ai_privacy.rs`, `personal_folders_are_opt_in_known_paths_only_and_never_sent`, `hostile_text_changes_no_tool_permission_or_setting` |
| Agents (T1 to T31) | Read: agent builds and files in runs again, gaps closed | [Threats and tests](./agentic-operation-validation.md#ag-019-decisions), [AG-020](./agentic-operation-validation.md#ag-020-built) |
| Bridge of the WebView window | The generated contract and the number of commands are those of Phase 3: Phase 4 added none, so there is nothing new to fuzz | The contract test and the IPC fuzzing of Phase 3 |
| Agentic workbench (W1 to W14), stored conversations | Tests | [Threats and tests](./agentic-workbench-validation.md#aw-014-security) |
| Development MCP adapter | Read: session folder, trial folder, requests (finding 9) | `only_the_marked_folder_of_the_named_trial_is_opened`, `links_are_refused_where_they_leave_the_folder`, `protocol.rs`. Not in any product build (`agent_product.py`) |
| Run configuration secrets | Read: launch details (finding 8) | `a_configuration_runs_through_the_task_lifecycle_with_its_secret_masked_in_the_preview`, `an_old_secrets_file_moves_into_the_credential_store_once`, `a_secret_is_in_no_part_of_a_record`, `a_compound_starts_in_order_waits_for_readiness_and_stops_only_its_own_runs` |
| Debugger transports, attach | Tests | `an_endpoint_from_a_shared_file_waits_for_confirmation_and_never_leaves_this_computer`, `debugging_needs_trust_and_attach_never_joins_this_process_or_process_0`, `attach` tests (other users, reused numbers) |
| Programs watched and recorded | Read: records, converters | `a_recording_is_refused_with_the_tools_reason_and_never_leaves_its_folder`, `an_agents_capture_is_converted_under_its_sessions_limits` |

**A recording's converter.** While the session lives, the converter runs in it, with its limits, and ends with it. When the session has ended first, the recording is the person's, and the converter runs like every other tool of the person: supervised, with a time limit and a bound on what is read, without a memory limit. It reads a file that an agent's program wrote. That is the same as opening a recording from elsewhere, and is accepted.

### Is this an independent review? {#p4-041-independent}

No. It was done with a fresh look at each boundary, but by the same agent, and has the same blind spots. For agent builds and project files in runs the owner asked for an independent review: that one is separate. It was done on the same day and found fourteen problems, some of them in what this review had read again ([agent builds](./agentic-operation-validation.md#ag-020-review), [project files](./agentic-workbench-validation.md#aw-015-review)). All are fixed. Both stay in test builds until the owner has decided.

### Sorite used on itself {#p4-041-cli}

Persistent CLI, session 25, on the uncommitted code. Question: which product code uses the system's temporary folder, and for what? `references` of `std::env::temp_dir` from one use answered in 2.5 s with 71 places, by file and line. Three of them started a program there. That was finding 3; the search before, for files with guessable names, had not shown it. A text search finds the same lines here, and its list had been read once without noticing. The finding came from reading each use for its purpose.

7 calls, one refused (a file that was not open), and five of them were the wait until the project was loaded (45 s at the longest). **What failed:** folders made by the `tempfile` library were not in the answer, and the question about them needed a second file to be opened, so they were found with a text search. The MCP adapter was not used.

### Left as it is {#p4-041-residual}

| Risk | Why |
|---|---|
| 4 alerts: `glib` in two experimental window hosts, `rsa` and `cookie` in one | Experiments that are not built by CI and never shipped. Removing them is the owner's choice |
| On Windows the audit of agent sessions and stored conversations have the permissions of the person's settings folder, and no list of their own | That folder is the person's own by default. An own list needs the Windows calls the [unsafe policy](../adr/0064-unsafe-rust-exception-policy.md) reserves |
| Who owns a named pipe is not checked on Windows; child processes have no names there | The same calls |
| A project in a folder others can write, such as `/tmp/shop` | Its tools read what lies above it. That is where the person put it |
| A user without a home folder keeps settings and caches in the private temporary folder, so tools run below `/tmp` for them | Such users exist in containers, which nobody shares |
| A process that changes something in the moment between the last check of a build and its start may run for a moment | It is noticed right after the start and the build is ended |
| A new `.gitignore` rule written outside Sorite is seen late when nothing watches that folder | Before each request of an agent run the file itself is checked again |
| Redaction recognises patterns, not every secret | The preview and the sharing permission decide what leaves the computer |

### Checks {#p4-041-checks}

On the Linux development machine, before the push: the CI steps, Clippy for Linux and Windows, every test of the core, the languages, the workbench and the native window, the small crates, the WebView host's check, the documentation build and the rule checks. Two tests failed at first and were brought up to date: the list of modules that write files (`tool_runs.rs` is new), and the corpus of injected text, which now also expects the marks of attached context to be harmless.

Two tests of the Git provider could not be judged there: `reading_status_runs_nothing_the_repository_configures` and `ignore_explanations_match_git_check_ignore` compare with plain `git`, which that machine replaces by a guarded version that runs with a changed configuration. Both fail in the part that runs plain `git`. They count when CI has run them.

Longer fuzzing on the same machine, release build, all from seed 1798273198: 4 million damaged manifests (379 s), 20 million images of which 2.3 million were accepted (268 s, the slowest took 22 ms), and 20 million messages of the preview channel (157 s). No crash, no hang, nothing accepted that should not be.

CI on `5a874494` (this package) and on `bbb2ded6` (the independent review's first fixes):

| Run | Result |
|---|---|
| 51920905977 (push) | Tests passed on Linux. On Windows the code was compiled and checked by Clippy; [no test ran](#p4-042-tiers) |
| 51920928082 (extended) | Tests passed on macOS and failed on Linux and Windows with three of them, explained in [the list](#p4-040-ci); two macOS development builds and the macOS preview host were cancelled without a runner (**not verified** by this run). Everything else passed |
| 51921431044 (real tools on Windows and macOS) | The Rust tests ran on Linux only here and failed with one harness race, explained in the same list. The two tests of [blocked threads](#p4-037-threads) failed on both systems and are fixed since. Everything else passed |
| 51949852946 (extended, `556c6be4`, with every fix of the independent review) | Tests passed on Linux, Windows and macOS. With it this package is closed |
| 51922515433 (push, `bbb2ded6`) | Tests passed on Linux, with both Git tests named above, and the preview host on all three systems. Windows was compiled and checked. The same on macOS was cancelled without a runner, which is why GitHub calls the run failed |

## P4-042: cross-platform validation {#p4-042}

Done on 2026-12-26, with one test not yet confirmed on macOS ([below](#p4-042-tools)). All results are from hosted CI runners unless a line says otherwise. Physical machines stay with FINAL-000 ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).

### Requirements {#p4-042-requirements}

| Requirement | State and evidence |
|---|---|
| Corpus workflows and real-tool suites on each system | [Done](#p4-042-tools) on Linux x64, Windows x64 and macOS arm64 runners. Dependencies, packages, coverage and profiling, which had never run there, pass on Windows. On macOS they pass except one test, whose repair has [not run there yet](#p4-042-tools). Intel macOS: builds and starts under Rosetta, no suite |
| Paths, letter case, process lifecycle, SDK discovery, WebView, international text, accessibility tree | The extended test suite on each system; findings in [the list](#p4-040-ci). Screen readers, input methods, scaling and GPU need physical machines (FINAL-000) |
| Results labelled by kind of machine | Done; nothing here comes from a physical machine |
| Defects fixed or recorded | [Findings](#p4-040-ci), [threads of LLDB](#p4-037-threads), [csharp-ls](#p4-042-csharp-ls) |
| Every cell of the tables checked against evidence | [Done](#p4-042-tables) |
| C# provider comparison on each system ([ADR 0108](../adr/0108-dotnet-intelligence-architecture.md)) | Passed on all three, with Roslyn's refactorings across three projects on macOS for the first time. Differences are listed by the test per provider, not hidden |
| Security of attaching and of debug listeners on Windows and macOS (from P4-026) | Passed in extended runs on both: `attach_joins_a_running_process_and_detaching_leaves_it_running`, `this_process_and_process_0_are_never_attached`, `endpoints_name_this_computer_only`, `windows_owner_from_tasklist`. With real adapters, detaching from Python and Node.js leaves the program running. Who owns a listener can be told on Linux only and is reported as unknown elsewhere |
| Monitoring of started programs (P4-037A) | `a_programs_history_comes_from_the_monitors_own_samples` and the measures of each system passed on Windows and macOS. `a_running_java_program_is_recorded_with_whole_stacks_and_goes_on` passed with real Java on both |
| Leases on analysed files and waiting of agents (P4-034B) | All 20 tests of `analysis_leases` passed on Windows and macOS |
| Agents, skills and capabilities (P4-035A) | Format, scope, hostile text and window tests passed on Windows and macOS |
| The development MCP adapter (P4-034A) | **Linux only, by hand.** The protocol tests need the built application with a display and are ignored in CI, so nothing is claimed for Windows and macOS |
| Web pages: Edge, Brave and a bundler's page; .NET workloads, MSVC libraries and the Windows SDK in the health checks | **Not verified** on any system. The first browser Sorite finds passed on all three; it looks for Chrome first, and the log does not say which it took |

### Real tools on Windows and macOS {#p4-042-tools}

Run 51921431044 on `5a874494`, on hosted runners (Windows x64, macOS arm64):

| Area | Windows | macOS |
|---|---|---|
| Rust, .NET, Python, Java, JavaScript and TypeScript, C and C++ in the core | Pass | Pass |
| The native window with C#, Python, Rust, C++, Java, TypeScript, SQL and a mixed workspace | Pass | Pass |
| Debugging with real adapters, with the inspection that runs no getter | Pass, except the threads view | Pass, except the threads view. .NET debugging: not available on arm64 |
| **A web page in a real browser**, attaching to Node.js, a Release run | Pass | Pass |
| Tests of all six languages | Pass | Pass |
| C# providers compared with the reviewed fixture, and Roslyn's refactorings across three projects | Pass | Pass |
| The dogfooding corpus | Pass | Pass |
| An agent debugging with a real LLDB in a product build | Pass, 7 checks | Refused, as designed |

The threads view failed because newer LLDB answers its first question about threads with the list from before the program ran. It is [fixed](#p4-037-threads), and the names shown are right on both systems since (run 51958099272), except for Rust on Windows, where LLDB itself ends (below).

**Never run with real tools on Windows and macOS until now:** dependency graphs, package operations, coverage and profiling. The comparison below showed it. The manual run has two slices for them from this package on. What they cannot do there is named in the job and not counted as passed: perf and Valgrind exist on Linux only, py-spy needs root on macOS, Memray has no Windows build, vcpkg is not on the macOS image, and C++ coverage needs GCC or Clang.

**What their first run found** (51934386120 on `615a9238`, Windows; macOS where named):

| Finding on Windows | Class | State |
|---|---|---|
| A cancelled .NET recording left its folder with the capture on disk | Product defect. Sorite deleted the folder before `dotnet-trace` had ended, and Windows deletes no file a program has open. A capture can hold what the program worked on | It is deleted once the run has ended. `a_capture_that_is_open_is_deleted_later` (Windows), `a_cancelled_dotnet_trace_leaves_nothing` |
| NuGet, Poetry and Yarn: a change to a lock file with Windows line endings could not be applied ("invalid range") | Product defect. The change was computed on the file's bytes and applied to the text as the editor holds it. A byte order mark had the same effect, on every system | Both are compared as the editor holds them; endings and mark stay the file's own. `a_change_keeps_a_files_line_endings_and_byte_order_mark` |
| Unused Rust crates were never listed | Product defect. cargo-machete writes `.\Cargo.toml` there, which was not recognised, and the report said that nothing is unused | `machete_reports_name_the_manifest_of_each_crate` |
| An agent's .NET test run was refused: "names `$(NuGetPackageRoot)…`, which Sorite cannot work out" | Product defect, on the safe side. NuGet writes `$(UserProfile)`; the variable is called `USERPROFILE`, and MSBuild ignores the case | Both spellings are looked up. `a_variable_is_found_in_any_case` |
| A C++ thread that waits for a lock counted as waiting for a condition; on macOS a Rust thread that waits for a message counted as waiting for a semaphore | Harness fault. The test read a call stack from the innermost function on, and there the system shares its functions between locks, channels and conditions. The window reads from the function the program itself called, and was right in both | The test reads as the window does. The stacks LLDB gave are a test of the window's own code: `what_the_system_does_innermost_is_not_what_a_thread_waits_for` |
| `lldb-dap` 22.1.8 ended while the call stacks of a Rust program's blocked threads were read | **A defect of LLDB.** Asked the same without Sorite it ends in the same place with an access violation (`0xC0000005`, run 51943415086). It is the newest release. Sorite says that the adapter stopped. But the **Threads** tab asked for every call stack by itself, so opening it could end the session: a product defect | The tab reads none by itself for Rust on Windows and says why (contract 3.47, `stacks_on_request`). What is left is a [limitation](./limitations.md): selecting a blocked thread can still end the session. The test is left out there and named in the job, **not counted as passed**; a step asks LLDB again in every run and says when it answers |
| Gradle could not resolve the fixture | Product defect, two parts. Gradle on Windows cannot delete its own lock file when its cache folder is named by a short name such as `RUNNER~1`, also without Sorite (run 51953867228: the same project works in a folder with an ordinary name). Sorite knew this and named the folder in full when it reads projects, but not for the dependency graph. And it showed only Gradle's first line, "Build failed with an exception", so nobody could see the cause | The folder is named in full in both places: `gradles_cache_is_named_by_its_real_path`. The innermost cause is shown, for the person too |
| `a_typescript_file_is_profiled…` (Windows, run 51949852946) | Harness fault: the program ran for 600 ms, and Node.js took longer than that to start on this runner, so there was nothing to see of it | It runs for 4 s. The assertions are unchanged |
| `flight_recorder_allocations…` (macOS, the same run) | Harness fault, and a property of Java's recorder: it takes samples and writes them down about once a second, so of 1 GB allocated in less than a second it saw between 64 and 737 MB when repeated on Linux | The program allocates 20 GB. The [guide](../guides/profiling-and-resources.md) says that a short program shows less than it allocates |
| Flask and Django through a run configuration | Harness fault: the test put all of the runner's `PATH` into the configuration, which holds 4096 bytes per value | The test names the folders it needs |

**With all fixes, on `0b3d883a`:** every one of these jobs passed on Windows (runs 51958099272 and 51958096907), Gradle and both profiling tests among them. On macOS all 11 dependency and 18 package tests passed. The macOS job for coverage and profiling was cancelled without a machine in both runs, so the repair of `flight_recorder_allocations…` was not verified there. It was later: all 11 profiling and 7 coverage tests passed on macOS in run [51969283672](https://github.com/rowan-smith/Sorite/actions/runs/51969283672) on `5d46caf0`.

Everything else in these jobs passed on Windows: 10 of 11 dependency tests, 14 of 18 package tests, all 6 coverage tests and 11 of 12 profiling tests, a running Java program's recording among them. On macOS the dependency, package, coverage and profiling tests passed, and so did Java, JavaScript and C++; the job for the other languages was cancelled without a runner (**not verified** in this run).

### Sorite on its own code {#p4-042-dogfooding}

Persistent CLI, session 26, on the uncommitted code. Question: do other parts of the product make the two mistakes the runs had just shown, taking an interrupted read for a fact about the file, or counting positions in a file's bytes? The first `open_for_analysis` waited 103 s in three calls until rust-analyzer was ready. `references` of `WorkspaceFs::read` (4.9 s, 23 places) and of `TextChange::chars` (1.1 s) gave short lists to read. One call was refused because its file was not open, and said what to do.

- No other place records an interrupted read.
- **Three more places counted positions in the bytes** of a file that is not open. With Windows line endings or a byte order mark these changes were refused, never applied in the wrong place: an edit proposed by the assistant or an agent, a structural replacement, and a rule added to an existing ignore file. All use the text as the editor holds it now. Each test fails without the fix: `an_edit_plan_reaches_the_right_lines_of_a_closed_windows_file`, `a_replace_in_a_closed_file_with_windows_line_endings_is_applied`, `an_ignore_rule_is_added_to_a_file_with_windows_line_endings`.

The lists did not show the structural replacement, which builds its change without that function; a text search for the type did. No saving of time or tokens is claimed.

### Language tables {#p4-042-tables}

All 120 cells were compared with the logs of runs 51897257932, 51915383901, 51920928082, 51921431044 and 51927798393. A cell now names each system on which **all** of its evidence tests passed there. 97 of them gained at least one system, 242 entries in all. The nine evidence tests that had [never run in CI](#p4-042-unrun) have passed there on Linux. No cell claimed a system without evidence. A name of a system says where the tests ran, not that everything in the cell's status is complete; "partial" stays partial.

### Why csharp-ls found fewer references on Windows {#p4-042-csharp-ls}

182 references to `ReflectionUtils` on Windows, 191 everywhere else, again in run 51921431044. The project builds for eight target frameworks and its tests for six. Counting the name in the source with each framework's conditional code switched on gives exactly **182 for .NET 10 alone and 191 for all frameworks together**. The nine are in code compiled only for .NET Framework and .NET Standard, for instance in `JsonArrayContract.cs` lines 266 and 270. So on Windows csharp-ls answered for one framework. Why it loads only one there was not looked for in its source. Its answers on Windows took 28 ms instead of 390 to 610 ms, which fits.

Microsoft's Roslyn server found all 191 on all three systems. Sorite shows what csharp-ls answers and cannot tell that a part is missing. [Known limitations](./limitations.md) says so.

### What a passed push run says {#p4-042-tiers}

A push run runs the tests on Linux only. Its jobs called "Rust (windows-latest)" and "Rust (macos-latest)" compile everything and run Clippy; their test step is skipped. The same holds for a manual run that does not ask for the extended tier. **Only extended runs test on Windows and macOS.** This is by design ([testing](../development/testing.md)), but some records of this project read as if tests had passed there: the push runs named under the reliability and security packages above (corrected on 2026-12-26), and those of the third run and after the fifth run in [extension management](./extension-management-validation.md). Read those as "compiles there". No row of the language tables rests on one, because the comparison counts only tests a log shows as passed.

### Tests that no run had carried out {#p4-042-unrun}

`tools/docs/matrix_evidence.py` reads the logs of finished jobs and compares them with the evidence each cell of the [language tables](./language-compatibility.md) names. The first comparison (extended run 51915383901, and macOS from run 51897257932) found no platform claimed without a passing test. It did find nine tests that were **in no log at all**: they need real tools and were only ever run by hand on the development machine.

| Tests | Were named as evidence for | On the development machine, 2026-12-26 | From now on in CI |
|---|---|---|---|
| `rust_analyzer_…`, `csharp_ls_…`, `typescript_refactorings_across_three_…`, `pyright_renames_across_three_packages` | Refactoring operations, "verified" for Rust, C# and TypeScript | Pass | Linux in every extended run; Windows and macOS in the manual run with real tools |
| `the_spring_fixture_builds_…`, `the_javascript_fixture_…`, `the_python_fixtures_…`, `the_axum_fixture_builds` | Framework intelligence | Pass | The same |
| `the_fixture_builds_for_every_supported_version` (ASP.NET Core 8 to 11) | Framework intelligence | Cannot run: it needs .NET SDK 11, that machine has 10 | Linux, with SDK 11 |

Three more that no table names, `rust_analyzer_rename_while_indexing_is_refused_never_partial`, `a_real_program_gets_the_profile` and `real_python_servers_start` (the development servers of .NET, Flask and Django), pass here too and run in the same places. The last had the path of a virtual environment written for Unix only, and the TypeScript fixture could not be made on Windows; both are repaired.

## P4-043: acceptance of Phase 4 {#p4-043}

**State: accepted by the owner on 2026-12-27**, with the open parts kept ([decision](#p4-043-owner)). The same development agent that wrote most of Phase 4 made this report. That is weaker than a separate reviewer. Agent builds and chosen files were [reviewed by a separate session](./agentic-operation-validation.md#ag-020-review); the rest was not. So the report starts from evidence that can be repeated, not from what the sections above say.

### Result {#p4-043-result}

**Phase 4 is complete except for what the table names.** Of 216 requirements 174 are delivered, 24 in part, 4 are deferred by a decision, 11 wait for the owner's approval of database tooling, and 3 are not delivered. No defect that loses data, breaks a permission or gives wrong authority is known to be open.

What an owner should know before accepting:

- **Databases** (P4-028, P4-029) were never started, because they need an approval.
- **Containers** are the weakest part of the phase: they are recognised, and nothing is built or started in one. Compose projects and execution profiles are missing.
- **Refactoring** offers what the language servers offer. Change signature and safe delete exist in no language.
- **Memory** with a folder open grew by a third, [mostly memory that is free and not given back](#p4-043-measurements).
- **macOS** is the least verified system. GitHub's machines for it were often not available, and a cancelled job is never counted as passed.

### How it was checked {#p4-043-method}

1. The functional requirements of every package were read back from its package file in the history, not from this ledger: 216 in 43 packages, without this package and the experiment P4-039A.
2. `tools/docs/ledger_evidence.py` looked for every test the five ledgers of this phase name, first in the code and then as a pass in the logs of extended run [51958099272](https://github.com/rowan-smith/sorite/actions/runs/51958099272) on `0b3d883a`.
3. The limits each section states were compared with the code of today. Those that no longer hold are not repeated here.
4. What CI cannot run was run by hand ([below](#p4-043-hand)).

| Ledger | Tests named | Failed in the run | In no log of the run |
|---|---|---|---|
| Phase 4 | 684 | 0 | 17 |
| Agentic operation | 185 | 0 | 0 |
| Agentic workbench | 84 | 0 | 0 |
| Docker services | 72 | 0 | 0 |
| Extension management | 39 | 0 | 0 |

Linux and Windows are from this run and from 51958096907 on the same commit. For macOS the Rust tests are from run 51949852946 on `556c6be4`, because both newer jobs were cancelled without a machine.

The 17 in no log: 13 tests of the [extension runtime prototypes](./extension-runtime-prototypes.md) and one of Roslyn's framework choice, which run only when asked for; the tests of the development adapter, [run by hand](#p4-043-hand); and two measurements, which are not checks. About ten names in the ledgers belong to tests that a later commit replaced or renamed. The sections keep them, because they describe the day they were written.

### Requirements {#p4-043-requirements}

Delivered means that the requirement is in the product and that its tests passed in the run above. "Partial" means that a person can use it and that a stated part is missing.

| Package | Delivered | What is missing |
|---|---|---|
| [P4-001](#p4-001) | 5 of 5 |  |
| [P4-002](#p4-002) | 4 of 4 |  |
| [P4-003](#p4-003) | 6 of 6 |  |
| [P4-004](#p4-004) | 7 of 7 |  |
| [P4-005](#p4-005) | 5 of 5 |  |
| [P4-006](#p4-006) | 4 of 5 | Partial: Facts exported by a provider: the store takes them and refuses stale ones, but no provider exports any. |
| [P4-007](#p4-007) | 5 of 5 |  |
| [P4-008](#p4-008) | 5 of 5 |  |
| [P4-009](#p4-009) | 4 of 5 | Partial: JavaScript and TypeScript: conditional package exports are not evaluated. |
| [P4-010](#p4-010) | 2 of 4 | Partial: Editors come back with their cursor and folds, not with their exact scroll position or further selections. Partial: Language services are unloaded when idle or by hand, not because memory is short. |
| [P4-011](#p4-011) | 4 of 5 | Partial: Read and write access is carried and shown, but no server reports it. |
| [P4-012](#p4-012) | 4 of 5 | Partial: Decompiled sources that a language server offers without a file (csharp-ls, Eclipse JDT) are counted and not opened; attached source archives are not looked up. |
| [P4-013](#p4-013) | 6 of 6 |  |
| [P4-014](#p4-014) | 3 of 5 | Partial: Change signature and safe delete exist in no language, because no tested server offers them; Python has rename only. Deferred: An analysis host for more than LSP can express: deferred by [ADR 0106](../adr/0106-refactoring-operations-by-provider-capability.md); Roslyn's own server is there by choice since. |
| [P4-015](#p4-015) | 4 of 4 |  |
| [P4-016](#p4-016) | 6 of 6 |  |
| [P4-017](#p4-017) | 3 of 4 | Partial: No fix removes an unused declaration, for the reason under P4-014; removing an unused dependency works. |
| [P4-018](#p4-018) | 4 of 5 | Partial: Dependency sources: vendored folders and packages already opened, not every package cache. |
| [P4-019](#p4-019) | 5 of 5 |  |
| [P4-020](#p4-020) | 4 of 4 |  |
| [P4-021](#p4-021) | 4 of 5 | Deferred: Angular and Vue templates: written up as P4-035B, not placed by the owner. |
| [P4-022](#p4-022) | 3 of 3 |  |
| [P4-023](#p4-023) | 6 of 7 | Partial: Input methods are tested with synthetic events; real ones wait for the physical machines of FINAL-000. |
| [P4-024](#p4-024) | 6 of 6 |  |
| [P4-025](#p4-025) | 3 of 5 | Partial: No allocation profiles for .NET, native ones on Linux only; saved heap dumps are not read. Partial: Counters of a runtime are not sampled; pauses, locks and threads come from recordings. |
| [P4-026](#p4-026) | 2 of 6 | Partial: Child processes are followed only where js-debug does it itself. Deferred: An address off this computer is refused, by the owner's decision of 2026-12-26. Partial: The value view is built; layouts that an extension contributes as data are not (P4-035B). Partial: Task lists exist for Python only, because no other debugger lists them. |
| [P4-027](#p4-027) | 4 of 5 | Partial: Warnings from an analyser were checked with real tools for Python only; Java has none. |
| P4-028 | 0 of 5 | Gated: Database connections: gated by the owner. |
| P4-029 | 0 of 6 | Gated: Schema and SQL tooling: gated with it. |
| [P4-030](#p4-030) | 3 of 4 | Partial: An upgrade preview shows versions, links and uses, not what changed in the package's API. |
| [P4-031](#p4-031) | 3 of 4 | Partial: No view of modules: no provider supplies imports. |
| [P4-032](#p4-032) | 4 of 5 | Not delivered: The optional overlay with coverage or profiles. |
| [P4-033](#p4-033) | 3 of 4 | Partial: Database metadata as a source: gated with P4-028. |
| [P4-034](#p4-034) | 5 of 7 | Partial: Files, lines and names in an answer are checked; edges of a graph are not. Partial: A generated test is proposed, and the person runs it; the workflow does not. |
| [P4-035](#p4-035) | 5 of 6 | Partial: Packaged grammars and catalogue entries from extensions: the first waits for the runtime, the second is excluded by the owner's decision of 2026-12-10. |
| [P4-036](#p4-036) | 3 of 3 |  |
| [P4-037](#p4-037) | 5 of 5 |  |
| [P4-037A](#p4-037a) | 5 of 6 | Partial: Live recording for Java only; on Windows not for a program Maven or Gradle started. |
| [P4-038](#p4-038) | 1 of 4 | Partial: Development containers are recognised; building and starting one waits for the Docker packages. Not delivered: Services started together from a Compose file: DS-011. Not delivered: Execution profiles for each environment: assessed, not built. |
| [P4-039](#p4-039) | 2 of 3 | Deferred: The slice on WSL is P4-039A, approved on 2026-12-26 and built as an [experiment](#p4-039a). |
| [P4-040](#p4-040) | 6 of 6 |  |
| [P4-041](#p4-041) | 6 of 6 |  |
| [P4-042](#p4-042) | 5 of 5 |  |

Four packages were described as a whole and not as a list:

| Package | State |
|---|---|
| [P4-034A](#p4-034a), development adapter for outside agents | Done. It is not in product builds (`agent_product.py`). A signed-in Claude client has never driven it |
| [P4-034B](#p4-034b), open for analysis and waiting | Done |
| [P4-035A](#p4-035a), agents, skills and capabilities | Done |
| P4-035B and P4-036A | The first is not started and not placed. The second, an assessment, was [done after this report](#p4-036a) |

### Requirements added on the way {#p4-043-amendments}

| Amendment | Traced to | What stays open |
|---|---|---|
| Verified hybrid intelligence | C# servers compared with a reviewed fixture on three systems ([P4-042](#p4-042-tools)); `a_majority_decides_nothing`; damage, restarts and stale answers in [P4-040](#p4-040). No provider was promoted: csharp-ls is the default, Roslyn is off until chosen, and [the candidates](../adr/0108-dotnet-intelligence-architecture.md#stage-2-promotion) wait | On Windows csharp-ls [misses references](#p4-042-csharp-ls) of other frameworks. Only C# has a comparison of two servers |
| Extension profiles and suggestions | [P4-035, part C](#p4-035-profiles): Entity Framework Core and Minecraft from package facts, a folder with several languages, and `a_repositorys_advice_changes_nothing_by_itself`. Guide: [Extensions](../guides/extensions.md) | Extensions of Phase 4E are not suggested, because they do not exist |
| Monitoring of started programs | [P4-037A](#p4-037a): one sampler, no samples while hidden, variables cut from the record, optional tools never fetched by themselves | Live recording for Java only |
| Development adapter for outside agents | [P4-034A](#p4-034a), with real calls and one shared dispatch; no part of it in a product build | No signed-in Claude client has used it |
| Leases and waiting | [P4-034B](#p4-034b): 20 tests on three systems | Comparing models needs trial folders and separate judges, and an approval |
| Agents, skills and instructions | [P4-035A](#p4-035a), [AW-014](./agentic-workbench-validation.md#aw-014) and [AW-015](./agentic-workbench-validation.md#aw-015) | Files of a personal folder are shown and never sent, by decision |
| Memory and start of EM-015 and EM-016 | [Measurements](#p4-043-measurements) | Phase 4H |
| Checks on physical machines | None, moved to FINAL-000 by the owner | [Not verified](#p4-043-unverified) |

### Queues beside Phase 4 {#p4-043-queues}

| Queue | State |
|---|---|
| Agentic operation | Done. Agent builds (AG-020) were in test builds only then, and are [on since 2026-12-29](./agentic-operation-validation.md#ag-020-on). AG-016 (Docker) and AG-018 (databases) come later |
| Agentic workbench | Done. Chosen files in agent runs (AW-015) were in test builds only when this was written |
| Extension management | Stages A to C done. Stage D (code from extensions) needs a plan (EM-016A) and the owner's exceptions for licences and unsafe code |
| Docker services | DS-001 to DS-008 done. DS-009 to DS-023 are open and move behind this checkpoint. They never block Phase 4. The provider is compiled in; that is a way to deliver it, not containment |

### The unified interface {#p4-043-interface}

Every capability above is reached through the shared shell, its commands and menus. The inventory test (`UPDATE_UI_INVENTORY`) fails when a command has no place. The WebView workbench is frozen and lacks the native views, as decided in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

### Repeated runs {#p4-043-runs}

Before this acceptance the owner asked for repeated extended runs with every first failure listed. All are in [the list](#p4-040-ci), each with its class: defect of the product, fault of the test, or unresolved.

Since that request on 2026-12-24, 46 extended runs ran the Rust tests. In 7 of them these passed on all three systems. The others failed or lacked a machine on at least one system, most often Windows, usually with one to three tests out of about 4,000. The names of all failed tests were read from the logs again for this report and compared with the ledgers: each has an entry, alone or with the group it failed in. Two came new, both from run 51953867228 on `37130eac`:

| Failure | Class | State |
|---|---|---|
| `an_unconfirmed_tree_from_an_earlier_session_blocks_agent_debugging_until_confirmed` (Linux). It had also failed once on the development machine, at the P4-027 checkpoint, and had passed when repeated | **Product defect, small.** A program that is being started has a copy of every open file until it runs. A lock that Sorite gave back in that moment stayed with the copy. Confirming a leftover process tree could then do nothing until it was tried again. In the test, which plays the crashed Sorite and the next one in a single process, the leftover also read as owned by a running Sorite, and the agent was let through. After a real crash the locks end with the process | The lock is given back for every copy. `a_lock_let_go_does_not_stay_with_a_copy_of_its_file` fails without the fix. Under load the first test failed in 18 of 400 repetitions before and in 0 of 800 after |
| `csharp_…`, `rust_…` and `cpp_through_the_desktop_app` (Windows) | Environment: GitHub answered 503 while the C++ test libraries were being fetched, so the debuggers were never installed | Passed in both later runs. Nothing changed |

**Still unresolved**, each seen once in these runs: `the_branch_selector_follows_the_repository` (Windows), the end status of the WebView window check on Linux, and `an_agents_build_is_approved_from_the_agents_window` (Windows). All three print more now if they fail again. They are open, not explained by the passes since.

**The Windows preview timeout** of P4-010, which had to be settled before this acceptance, has a [cause and a fix](#p4-022-corrections): the workbench asked a host that was still starting whether it is alive, and ended it. The test that reproduces it is `a_host_still_starting_is_not_taken_for_a_hung_one`. No timeout was raised. The Windows build job, which runs that workload, has passed 47 times since the fix. It failed once, because that commit did not compile, and was cancelled 4 times.

**After this report was written**, on 2026-12-26:

| Run | Commit | Linux | Windows | macOS |
|---|---|---|---|---|
| [51969283672](https://github.com/rowan-smith/Sorite/actions/runs/51969283672), extended | `5d46caf0`, this report | All jobs passed | All jobs passed | Coverage and profiling, C++, Java, packages, window workflows and two Intel builds passed. Eight jobs were cancelled without a machine, the Rust tests among them |
| [51958373547](https://github.com/rowan-smith/Sorite/actions/runs/51958373547), C# providers, extension runtime, corpus | `0b3d883a` | All passed | All passed | C# providers and corpus passed; the extension runtime, the preview host and the Rust job were cancelled |

No test failed in either. The cancelled jobs are **not verified** by these runs.

### Measurements {#p4-043-measurements}

Two release builds, `b2cf944c` (end of Phase 3) and `0b3d883a`, measured in turns on the development VM (Linux x86_64, 4 cores, no graphics card, 2026-12-26): `tools/native-frontend/kit.py`, twice five runs each. Medians; no figure is a limit.

| Window | Phase 3 | Now |
|---|---|---|
| Start until usable | 118 ms (108 to 289) | 125 ms (117 to 161) |
| Frame while typing in a 100 KB file, p95 | 2.9 ms | 3.4 ms |
| Typing in a large file, p95 | 8.9 ms | 9.9 ms |
| Typing in a long line, p95 | 15.3 ms | 16.4 ms |
| Switching tabs, p95 | 9.0 ms | 9.1 ms |
| Scrolling a page, p95 | 9.9 ms | 10.6 ms |
| Opening 50 files, p95 for each | 17.5 ms | 18.2 ms |
| Opening the file of the scroll test | 42 ms | 50 ms |
| Processor time in 10 s idle | 0.17 s | 0.17 s |
| Processor time of a flood of terminal output | 0.47 s | 0.76 s |
| Memory (PSS), one small file, no folder | 149 MiB | 165 MiB |
| Memory (PSS), a folder open, idle | 151 MiB | 205 MiB |
| Memory (PSS), 50 files open | 172 MiB | 225 MiB |

**Where the 54 MiB come from:** asking the C library to give back free memory in the running window took 40 MiB off (205 to 165 MiB) and 2 MiB off the Phase 3 build (150 to 148). So most of it was used while the folder was read, is free, and stays with the process. 11 MiB are more pages of a larger program (95.6 MB of code against 77.2 MB). With a single allocation arena the difference was 40 MiB instead of 55. This is an observation for P4H-006; no allocator is preferred by it and nothing was changed.

**The core alone on 15 real projects**, `sorite-perf` of P4-001 (`d0379f4c`) and of today, in turns, two runs each, restricted folders:

| Project | Memory idle | Opening the slowest file | First text search | Processor time in 10 s idle |
|---|---|---|---|---|
| Sorite (2,318 files) | 46 → 100 MiB | 46 → 48 ms | 107 → 123 ms | 20 to 90 → 0 to 10 ms |
| .NET, medium (1,176) | 38 → 74 MiB | 61 → 68 to 81 ms | 48 → 63 ms | 10 → 10 to 20 ms |
| Java, medium (755) | 35 → 75 MiB | 22 → 28 to 39 ms | 40 → 40 ms | 10 to 30 → 10 to 20 ms |
| C++, medium (1,685) | 40 → 83 to 89 MiB | 76 to 83 → 94 to 102 ms | 45 → 77 ms | 0 → 0 to 10 ms |
| Apache Arrow (5,389) | 57 → 117 to 129 MiB | 38 → 85 ms | 127 → 170 ms | **170 to 240 → 10 ms** |

The search figures are the second run, when the files were in the system's cache. The search and the first files opened now share the processor with building the symbol index, which costs 8.4 s of processor time once for Arrow and 2.7 to 3.4 s for Sorite. The finding of P4-001 that a large project is never idle is gone.

### Run by hand {#p4-043-hand}

- The development adapter against a built Sorite in a window (Linux): all 6 of its tests passed, `a_session_answers_separate_command_lines_and_closes`, `either_side_killed_ends_the_other_and_nothing_waits` and the limits of a session among them.
- Docker Engine 29.9.3 on Linux: the 6 tests with a real engine, at [DS-008](./docker-services-validation.md#ds-008).
- Sorite on its own code, through the [persistent CLI](#persistent-cli): 27 sessions in this phase, each recorded with what helped and what failed. No saving of time or tokens is claimed.

### Not verified {#p4-043-unverified}

- **No physical machine.** Graphics cards, real input methods, screen readers, scaling and several monitors wait for FINAL-000 ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)). Everything here comes from CI runners and one virtual machine.
- **Intel Macs:** built and started, no test suite.
- **No AI model.** Every AI test uses a local stand-in. Nothing is claimed about the quality of answers, the cost of tokens or prompt caches (P4H-018).
- **Docker** on Windows and macOS, and Docker Desktop.
- **Edge, Brave** and a bundler's page in the debugger; .NET workloads, MSVC libraries and the Windows SDK in the health checks.

### Open for the owner {#p4-043-decisions}

As asked on 2026-12-26. Numbers 1, 2, 3 and 9 are [answered](#p4-043-owner); the others are open.

| # | Decision | Recommended |
|---|---|---|
| 1 | Accept Phase 4 with the partial, deferred and missing parts above | Accept |
| 2 | Turn on agent builds in product builds ([limits](../adr/0118-agent-builds-of-an-approved-program.md#limits)) | Asked separately |
| 3 | Turn on chosen files in agent runs | Asked separately |
| 4 | Database tooling (P4-028, P4-029) | Decide before Phase 4E, which builds on it |
| 5 | Place P4-035B (Angular, Vue, more framework inspectors) | After Phase 4H |
| 6 | Ship the Roslyn extension file with Sorite ([ADR 0108](../adr/0108-dotnet-intelligence-architecture.md#provisioning)) | With the first release |
| 7 | More Windows calls in `ide-sys`: names of child processes, the owner of a pipe, an own access list for the audit and conversations | One request, prepared in P4H-013 |
| 8 | Remove the experimental window hosts that hold the last four dependency alerts | Remove |
| 9 | Exceptions for licences and unsafe code of the extension runtime | After the plan of EM-016A |

### Owner decision (2026-12-27) {#p4-043-owner}

**Phase 4 is accepted as described above, with every partial, deferred, missing and unverified requirement kept as such.** Phase 4H may start. This is not an approval of a production release, and nothing that was not verified counts as passed. Physical machines stay with FINAL-000; the gates for security, databases, runtimes and publication stay as they are.

The six open questions were answered together:

| Question | Answer |
|---|---|
| Phase 4 | Accepted, as above |
| Extension runtime (EM-016A) | The interpreter first, in a process of its own ([ADR 0116](../adr/0116-executable-extension-runtime.md#owner-decision-2026-12-27)). No new exception for licences or `unsafe` |
| Other editors' extensions (P4-036A) | Converters for colour themes and keymaps, and a shared snippet engine: [P5-022 and P5-023](#p4-036a-owner) |
| Docker (DS-010) | Accepted; DS-011 to DS-015 go on, stop at DS-016 ([requirements](./docker-services-validation.md#ds-010-owner)) |
| Chosen files in agent runs (AW-015) | On in product builds ([decision](./agentic-workbench-validation.md#aw-015-activation)) |
| Agent builds (AG-020) | **Not** in product builds. A revised design comes back ([decision](./agentic-operation-validation.md#ag-020-activation)). It did, and was [turned on](./agentic-operation-validation.md#ag-020-on) on 2026-12-29 |

#### Where every open requirement goes {#p4-043-assigned}

"Deferred" means that no package builds it. It is a requirement with an identifier, kept until the owner places or drops it. A row does not promise a result: a package can also find that its part is not worth building.

| Open part | From | Goes to |
|---|---|---|
| Facts exported by a provider | P4-006 | Deferred, D4-01: needs a provider that exports any |
| Conditional package exports of JavaScript and TypeScript | P4-009 | Deferred, D4-02 |
| Exact scroll position and further selections after a restart | P4-010 | P5-012 |
| Language services unloaded when memory is short | P4-010 | P4H-010 |
| Read and write access at references | P4-011 | Deferred, D4-03: no server reports it |
| Decompiled sources without a file, attached source archives | P4-012 | Deferred, D4-04 |
| Change signature, safe delete, more for Python; removing an unused declaration | P4-014, P4-017 | Deferred, D4-05: no tested server offers them |
| An analysis host beyond LSP | P4-014 | Deferred by ADR 0106 |
| Sources in every package cache | P4-018 | Deferred, D4-06 |
| Angular and Vue templates, further inspectors, value layouts as data | P4-021, P4-026 | P4-035B, still not placed |
| Real input methods | P4-023 | FINAL-000 |
| Allocation profiles for .NET and beyond Linux, saved heap dumps, counters of a runtime | P4-025 | Deferred, D4-07 |
| Child processes in debuggers other than js-debug, task lists beyond Python | P4-026 | Deferred, D4-08: no adapter lists them |
| An address off this computer | P4-026 | Restricted by the owner, 2026-12-26 |
| Analyser warnings beyond Python checked with real tools, one for Java | P4-027 | Deferred, D4-09 |
| Databases, and what waits for them | P4-028, P4-029, P4-033 | Gated; their files stay in the queue |
| What changed in a package's API | P4-030 | Deferred, D4-10 |
| A view of modules | P4-031 | Deferred, D4-11: no provider supplies imports |
| Overlay with coverage or profiles | P4-032 | Deferred, D4-12 |
| Edges of a graph checked in an answer; running a generated test | P4-034 | P4H-018 measures whether it matters; then deferred, D4-13 |
| Packaged grammars | P4-035 | P4H-012 |
| Catalogue entries from extensions | P4-035 | Excluded by the owner, 2026-12-10 |
| Live recording beyond Java, and on Windows below Maven and Gradle | P4-037A | Deferred, D4-14; names of child processes on Windows: P4H-013 prepares the request |
| Building and starting a development container, execution profiles | P4-038 | P4-038 keeps its file and goes on after DS-016 |
| Services from a Compose file | P4-038 | DS-011, DS-015 |
| WSL beyond the experiment, SSH, remote Docker | P4-039, P4-039A | Gated; DS-019 for Docker |
| A signed-in Claude client on the development adapter | P4-034A | Deferred, D4-15: needs the owner's sign-in |
| csharp-ls misses references of other frameworks on Windows; a second server compared for more languages | P4-042 | P4H-010 |
| Three failures seen once and not explained | P4-040, P4-043 | P4H-014 |
| Residual risks of the security review | P4-041 | P4H-013 |
| Removing the experimental window hosts | P4-043 | P4H-013 asks again; not answered |
| Shipping the Roslyn extension file | P4-043 | P4H-015 asks again; not answered |
| Intel Macs without a test suite, Edge and Brave, MSVC libraries and workloads in the health checks | P4-042, P4-043 | FINAL-000 |
| macOS preview host in the last run | P4-043 | The next extended run |
| The value of answers, tokens and prompt caches | P4-043 | P4H-018, after its approval |
| Findings of the measurements | P4-043 | [Table below](#p4-043-4h) |

#### What Phase 4H looks at first {#p4-043-priorities}

Memory kept by the allocator and files parsed twice; how long the indexer's threads live and what they take from the person; code and dependencies in memory; the start and the editor against Phase 3; the cost of terminal output; memory of language servers and the time until they answer after a cold start; limits for providers and hybrid intelligence; measurements of the whole process tree; the effect of agents and what repeated instructions cost. The matched workloads of this acceptance stay as regression workloads.

### For Phase 4H {#p4-043-4h}

| Observation | Data | Package |
|---|---|---|
| Free memory is not given back after a folder was read | 40 of 54 MiB | P4H-006, P4H-011 |
| The program grew by 18 MB of code | 77.2 to 95.6 MB | P4H-012 |
| Building the symbol index competes with the first files a person opens | Arrow: 38 to 85 ms for the slowest file | P4H-004, P4H-009 |
| Terminal output costs more processor time | 0.47 to 0.76 s, the time until it is shown is the same | P4H-001 (find the change first) |
| Typing costs up to 1 ms more for each frame | Table above | P4H-001 |
| Instructions repeated in each request of an agent | Not measured: needs a model and its approval | P4H-018 |
| Files without an owner check on Windows | [Residual risks](#p4-041-residual) | P4H-013 |
