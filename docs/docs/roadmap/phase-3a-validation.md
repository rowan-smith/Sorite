---
title: Phase 3A validation
sidebar_label: Phase 3A validation
---

# Phase 3A validation

:::info[In progress]

Evidence for [Phase 3A, platform foundations](./phase-3a.md). Baseline commit `5c05155` on `claude/project-thread-yyz7ay` (Phase 3 013C complete plus its CI fixes). A package is marked done only with the evidence in its section below. Performance figures are advisory and never a CI, merge or release gate.

:::

| Package | Scope | Status |
|---|---|---|
| PF-001 | Baseline, reconciliation and ledger | Done (limits listed) |
| PF-002 | The `ide-contracts` crate | Pending |
| PF-003 | Executable runtime evaluation, SDK requirements and licensing questions | Pending |
| PF-004 | Typed invalidation events from the core | Pending |
| PF-005 | Caller identity and access classification | Pending |
| PF-006 | Subsystem ownership and lifecycle | Pending |
| PF-006A | Execution-target foundation and remote-readiness test target | Pending |
| PF-007 | Command handler registry | Pending |
| PF-008 | Unified plain-data proposals | Pending |
| PF-009 | Capability registry | Pending |
| PF-010 | Presentation registry and declarative views | Pending |
| PF-011 | Provider header, supervised services and execution targets | Pending |
| PF-012 | One outbound client and one redaction module | Pending |
| PF-013 | Manifest format 4 | Pending |
| PF-014 | Declared protocol adapters | Pending |
| PF-015 | AI platform registries and the interoperability seam | Pending |
| PF-016 | Phase 3A checkpoint | Pending |

## Entry format

Each package section records:

- **Changed files** and **decisions** taken inside the package.
- **Requirement to evidence**: each requirement of the package file and the test, command or measurement that shows it.
- **Measurements**: the budget (B-1 to B-9, see [performance budgets](../architecture/platform/performance-budgets.md)), the layer (frontend, core document, platform, language services, complete workspace), before and after from the same machine, with sample count and spread.
- **Environment** for every measurement: machine class (CI runner, virtual machine or physical hardware), operating system, CPU and memory, display resolution, scale factor, refresh rate, renderer, and whether the display was virtual.
- **Limitations and unverified behaviour**, including pending-verification rows for anything that needs physical hardware.

Figures from different machine classes are never compared.

## PF-001: Baseline, reconciliation and ledger

### Environment

| Field | Value |
|---|---|
| Machine class | Virtual machine (cloud container) |
| CPU and memory | 4 vCPU x86-64, 15 GiB |
| Operating system | Linux 6.18 |
| Toolchain | rustc 1.97.0, Node 22.23.5 |
| Display | Xvfb `:99`, 1600x1000, 24-bit, virtual; scale factor 1; no refresh rate (virtual) |
| Renderer | WebKitGTK with software rendering (llvmpipe), Wry sandbox on |
| Builds | Release (`cargo build --release --locked`) for every measurement |

Raw results: [phase-3a-pf001-baseline.json](./data/phase-3a-pf001-baseline.json).

### Structural counts

Re-run with `tools/perf/structure_counts.sh` from the repository root.

| Count | Value |
|---|---|
| Root workspace members | 13 (11 libraries, `axiom-desktop`, `axiom-perf`); the WebView app and session host are two more workspaces |
| Internal dependency edges | As in [components](../architecture/components.md); `ide-core` depends on all ten other libraries |
| Rust lines (src) | `ide-core` 39,258; `ide-languages` 27,040; `session-host` 12,551; `apps/desktop` 11,622; `ide-vcs` 9,192; `ide-ai` 8,767; `ide-toolchains` 7,098; `src-tauri` 5,580; `ide-text` 2,463; `ide-debug` 2,414; `ide-extensions` 2,037; `ide-process` 1,901; `ide-schemas` 1,192; `ide-terminal` 825 |
| Largest `ide-core` modules | `session.rs` 3,680; `semantics.rs` 3,255; `tasks.rs` 1,795; `fsio.rs` 1,647; `ai_session.rs` 1,493 |
| Public methods on `Ide` | 396 |
| Bridge commands (`generate_handler!`) | 190 |
| Session-host change reporters called after every job (`Owner::pump`) | 18 (`report_*_changes`), plus the diagnostics and semantic fingerprints in `pump` itself; the audit counted 16 |
| Typed events | Core `IdeEvent`: 6 variants (`Notice`, `Navigate`, `Saved`, `SaveFailed`, `Changed`, `Review`); session-host `Event`: 35 variants |

### Test baseline

`CARGO_INCREMENTAL=0 cargo test --workspace --locked` at `5c05155`: **857 passed, 0 failed, 25 ignored** (the ignored tests need real toolchains and run in the extended tier).

### Measurements

All results are from the environment above, release builds of `c6a86c1`, five runs unless stated. The fixes in `5c05155` touch debugging, a settings schema and tests, none of them on a measured path. "Spread" is the lowest and highest per-run value.

| Budget | Layer | What | Command | Result (median of runs, spread) |
|---|---|---|---|---|
| B-1 | Core document | Keystroke in the middle of a 100 KB Rust file (500 keystrokes per run) | `axiom-perf --json` | median 0.037 ms (0.035 to 0.039), p95 0.063 ms (0.057 to 0.068), max 1.0 ms (0.37 to 4.1) |
| B-1 | Core document | Keystroke, 900 KB Rust file | same | median 0.048 ms (0.046 to 0.052), p95 0.077 ms (0.071 to 0.088), max 1.1 ms (0.67 to 2.8) |
| B-2 | Platform | New session plus opening the 500-file sample (20 samples per run) | same, `ide_new_plus_workspace_open` | median 2.29 ms (2.04 to 2.34), p95 2.54 ms (2.34 to 3.56) |
| B-3 | Complete workspace | Whole-tree idle memory (PSS), WebView app with `small.rs` open, after 5 s | `scripts/compare.py --no-default-apps --app web=<release> --runs 5 --sustained 10` | 263.3 MiB (262.3 to 266.0) over 5 processes; empty folder 243.6 MiB (240.6 to 246.3) |
| B-3 | Core document | Core alone, after opening the sample folder, no documents | `axiom-perf --json` | 12.2 MiB (12.1 to 12.3) PSS; all sample files open 28.1 MiB (26.4 to 28.7) |
| B-4 | Platform | Installed inactive extensions | `axiom-perf --extensions N` (new) | See below |
| B-5 | Platform | Owner turn (job, pump, hand-off) with a no-op job, 500 per run | `session-host` example `owner_turns --runs 5` | 0 documents: p50 28 µs (24 to 32), p95 42 µs; 10 documents: p50 19 µs, p95 42 µs; **100 documents: p50 136 µs (79 to 141), p95 182 µs** |
| B-5 | Platform | Owner turn with one typed character (core reports `Changed`, so every open document's diagnostics are hashed) | same | 10 documents: p50 107 µs (84 to 125), p95 177 µs; **100 documents: p50 574 µs (358 to 691), p95 897 µs (561 to 969), p99 1.2 ms** |
| B-5 | Platform | Bridge round trip, trivial command, no frame wait (200 per run) | `scripts/workloads.py --app web=<release> --workloads ipc --runs 5` | p50 1 ms, p95 1 ms, p99 1 to 3 ms; 60 lines of spans p50 1 ms, p95 2 to 3 ms; ten concurrent calls p50 2 ms |
| B-5 | Platform | Idle bridge traffic with a file open, 10 s | `workloads.py ... --workloads idle --runs 5` | 8 calls (`semantic_request`) and 0 events per 10 s in every run; 0.15 CPU s (0.14 to 0.16) |
| B-6, B-7 | Platform | Native dispatch and access checks | Not measurable | No registry or access check exists yet; PF-005 and PF-007 add the micro-benchmarks and their own baseline (a direct method call) |
| B-8 | Platform | Events per owner turn | Not measured | No storm workload exists yet; the cap of 64 is enforced by an existing test. PF-004 adds the storm workload |
| B-9 | Build | Clean and incremental build times | `tools/perf/build_times.sh` (new) | See below |
| Objective | Complete workspace | Warm start to ready, empty folder | `compare.py` as above | 461 ms (430 to 2,060; the first run is cold) |
| Objective | Complete workspace | Typing to next frame, 100 KB file (300 keystrokes per run, 3 runs) | `compare.py` as above | p95 23 ms (21 to 24), p99 28 ms |
| Objective | Complete workspace | Idle CPU over 10 s, `small.rs` open | `scripts/idle_cpu.py --runs 5 --settle 12 <release>` | 0.11 CPU s (0.11 to 0.12); without focus 0.01 s; without the editor 0.00 s |

**Language services** were not part of this baseline: no workload above starts a language server, and the separate efficiency investigation owns their figures.

#### Installed extensions (B-4)

`axiom-perf --extensions N` starts a fresh process, installs N synthetic declarative extensions (format 1, one command and one decoration each, like the bundled TODO example) in the configuration folder, opens an empty folder and records whole-tree PSS after 500 ms. Five processes per count; every extension was discovered and enabled.

| Installed extensions | PSS, median (spread) |
|---|---|
| 0 | 11.53 MiB (11.47 to 11.59) |
| 10 | 11.49 MiB (11.43 to 11.65) |
| 100 | 12.32 MiB (12.12 to 12.41) |

About 8 KiB retained per installed declarative extension (0.79 MiB for 100); 10 extensions are within noise. Declarative extensions run no code today, so this is the manifest and registry cost only.

#### Build times (B-9)

`tools/perf/build_times.sh <manifest-dir> <empty-target-dir> <label>`: a clean dev build with `--timings` and default incremental compilation, then a one-line comment appended to a file and `cargo build` again, one run each. Nothing else ran on the machine during the clean builds.

| Workspace | Clean build | Edit in `ide-text` | Edit in `ide-core` | Edit in `ide-languages` (`provider/rust.rs`) |
|---|---|---|---|---|
| Root (`cargo build`, all members) | 392 s | 5.7 s | 5.8 s | 5.5 s |
| WebView app (`apps/desktop-web/src-tauri`) | 447 s | 6.7 s | 6.5 s | 6.2 s |
| Session host (`apps/desktop-web/session-host`) | 61 s | 3.9 s | 3.9 s | 3.8 s |

A comment edit changes no item, so these incremental figures are the floor (fingerprinting, re-checking and relinking every dependant); edits that change code cost more. The core and every library still compile once per workspace, as the audit found (A-9).

### Reconciliation with the queues

Checked against the queue directories at `5c05155`.

| Plan as written | Repository today | Effect |
|---|---|---|
| Sources at Phase 3 `60f625a` (013A second commit); 013B and 013C "in progress" | 013A, 013B and 013C are done (ADRs 0059, 0060, 0061); the next Phase 3 package is 013D | None on PF packages. PF-012 (needs 013C) is unblocked. |
| ADRs 0050 to 0058 for Phase 3A | Present; 0059 to 0061 were taken by 013A to 013C | The next free ADR number is 0062 |
| Native frontend queue NF-001 to NF-029 | 29 files, NF-001 to NF-029 | Matches |
| Phase 4 P4-001 to P4-043, 4H P4H-001 to P4H-017, Phase 5 P5-001 to P5-020, Phase 5 final | All present with those counts | Matches |
| Amendments headed "Amendment 2026-12-10: platform foundations" in the files listed in the plan | Present in all 45 package files the plan lists (and in P4H-005) | Matches |
| The audit counted 16 fingerprint reporters | 18 (`toolchains` and `managed` were added by 013A and 013C) | PF-004 removes 18, not 16 |
| Debugging a build right after it wrote `Cargo.lock` | Failed in extended CI after 013B (the session had dropped the project report while discovery re-ran) | Fixed in `5c05155` before the baseline |

No PF package needs amending.

### Changed files

- `docs/docs/roadmap/phase-3a-validation.md` (this ledger), `docs/docs/roadmap/data/phase-3a-pf001-baseline.json`, `docs/sidebars.js`, `docs/docs/roadmap/phase-3a.md` (status, link).
- `docs/docs/architecture/components.md` and `docs/docs/architecture.md`: the real crate list and dependency graph (audit A-6, R-26); `axiom` names explained, nothing renamed.
- New measurement drivers: `apps/desktop-web/session-host/examples/owner_turns.rs` (owner turn cost; in the session host because `tools/perf` is in the root workspace and cannot depend on it), `axiom-perf --extensions N`, `tools/perf/structure_counts.sh`, `tools/perf/build_times.sh`.

### Decisions

- The owner-turn driver measures job plus pump plus hand-off from outside, with no change to product code. A reply is sent before `pump`, so a loop of back-to-back calls measures one turn per call.
- The baseline commit is `5c05155`, not `c6a86c1`: three CI failures after 013C were fixed first so that the baseline is a passing state.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Ledger with sources, entry format, measurement fields | This page, "Entry format" and "Environment" |
| Structural counts with commands | "Structural counts", `tools/perf/structure_counts.sh` |
| Existing drivers with variance over five runs | "Measurements" table and the raw JSON |
| Missing workloads named, smallest drivers added | B-4 and B-5 drivers added; B-6 to B-8 not measurable yet (stated) |
| Build times for the root and both WebView workspaces | "Build times (B-9)" |
| Reconciliation with the queues | "Reconciliation with the queues" |
| Stale component documentation corrected | `components.md`, `architecture.md` |
| Workspace tests pass with counts | "Test baseline" |
| Docs build passes | `cd docs && npm run build` |

### Limitations

- Every figure is from one virtual machine with a virtual display and software rendering. **Pending verification on physical hardware**: all frontend and complete-workspace figures (startup, idle memory and CPU, typing to frame). Core and platform figures are less sensitive but were also taken only here.
- Run-to-run spread on this VM is large for maxima and tail latencies (owner turn p95 at 100 documents varies from 561 to 969 µs). B-2 to B-4 thresholds should be judged against the spread, not the median.
- The 100-document case uses structured-format diagnostics (broken JSON), not a language server.
- B-6 to B-8 have no baseline; the packages that add the mechanisms record "before" as the direct call.
- Observation for PF-004: with a file open and nothing happening, the page makes 8 `semantic_request` calls per 10 s.
