---
title: Phase 3A validation
sidebar_label: Phase 3A validation
---

# Phase 3A validation

:::info[All packages done; checkpoint approved 2026-12-11; extended CI green]

Evidence for [Phase 3A, platform foundations](./phase-3a.md). The [PF-016 checkpoint](#pf-016-phase-3a-checkpoint) compares everything with the baseline. Baseline commit `5c05155` on `claude/project-thread-yyz7ay` (Phase 3 013C complete plus its CI fixes). A package is marked done only with the evidence in its section below. Performance figures are advisory and never a CI, merge or release gate.

:::

| Package | Scope | Status |
|---|---|---|
| PF-001 | Baseline, reconciliation and ledger | Done (limits listed) |
| PF-002 | The `ide-contracts` crate | Done (limits listed) |
| PF-003 | Executable runtime evaluation, SDK requirements and licensing questions | Done (written; nothing selected). Stage A approved 2026-12-10; the four contract rules are in ADR 0051 |
| PF-004 | Typed invalidation events from the core | Done (remaining reporters listed) |
| PF-005 | Caller identity and access classification | Done (limits listed) |
| PF-006 | Subsystem ownership and lifecycle | Done (limits listed) |
| PF-006A | Execution-target foundation and remote-readiness test target | Done (limits listed) |
| PF-007 | Command handler registry | Done (limits listed) |
| PF-008 | Unified plain-data proposals | Done (limits listed) |
| PF-009 | Capability registry | Done (limits listed) |
| PF-010 | Presentation registry and declarative views | Done (limits listed). Stage B approved 2026-12-11 (decisions in [Phase 3A](./phase-3a.md#stage-b-checkpoint-2026-12-11)) |
| PF-011 | Provider header, supervised services and execution targets | Done (limits listed) |
| PF-012 | One outbound client and one redaction module | Done (limits listed) |
| PF-013 | Manifest format 4 | Done (limits listed) |
| PF-014 | Declared protocol adapters | Done (limits listed) |
| PF-015 | AI platform registries and the interoperability seam | Done (limits listed) |
| PF-016 | Phase 3A checkpoint | Done; approved by the owner 2026-12-11; extended CI green (run 48718077579) |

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

## PF-002: The `ide-contracts` crate

Commits `1e820d1` (crate and adoption) and the close-out commit. Environment as in PF-001.

### What was built

- `crates/ide-contracts`, a leaf crate whose only dependency is `serde` ([ADR 0050](../adr/0050-platform-contracts-crate.md)). Module `wire`: validated `ExtensionId`, `QualifiedId`, `ContractId`, `TargetId`; `ContractVersion`, `VersionRange`; `Origin`, `ProviderHeader`; `ExecutionTarget`, `ResourceId`, `Place`, `RelPath`, `RootId`, `DocumentId`, `LooseFileId`; `Sensitivity`, `Privilege`, `AccessClass`, `Scope`, `Budget`, `TimeBudget`, `CancelRequest`, `CallerRecord`; `Invalidation`, `RegistryKind`; the plain-data `Proposal` with `Proposal::validate`; `ContractError`. Module `runtime`: `CancelToken` (with child tokens), `Deadline`, `Caller`, `CallContext`. The as-built list with its differences from the sketches is in [interfaces](../architecture/platform/interfaces.md#what-exists-as-built).
- Consumer converted end to end: `ide-vcs`. Its `Cancel` is the shared token; `Offer.contract` is a `ContractVersion`; the registry builds a `ProviderHeader` (`sorite.vcs/<id>`, built in, local) for every enabled provider and refuses a provider whose id is not a valid qualified id.
- Tokens shared without moving users: the AI and language-provider `CancelToken`s wrap the shared token and convert both ways, sharing one flag. The contract table (`ide-extensions`) validates ids with `ContractId`, offers `contract_id()` and `contract_version()`, and manifest extension ids use the `ExtensionId` grammar.

### Decisions

- **`Proposal.source` is a `CallerRecord`, not a `Caller`.** ADR 0058 wants the source to be a caller identity, and ADR 0050 forbids runtime types in wire data. A `CallerRecord` is the readable wire record of a caller; it grants nothing. `Caller::record()` produces it.
- **Version acceptance in `ide-vcs` stays "this version or older"** (`offer.contract <= CONTRACT_VERSION`). A `VersionRange` cannot express it (its upper bound is a whole major version), and the range type is for callers stating what they accept, which comes with PF-013.
- **`thiserror` was not added**: `ContractError` implements `Display` and `Error` by hand, so the crate has one dependency.
- **Compile-time separation without a new dependency**: four `compile_fail` documentation tests show that `CancelToken` and `Deadline` cannot be serialised and that `Caller` and `CallContext` cannot be deserialised. Every wire type derives `Serialize`, so a runtime field in one would not compile.
- `RelPath` refuses absolute paths, empty, `.` and `..` parts, backslashes, NUL and drive prefixes. The core's own `RootId` and `DocumentId` are not migrated (later packages, as they touch each subsystem).

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Leaf crate, `serde` only, no workspace dependencies | `crates/ide-contracts/Cargo.toml`; `tests/dependencies.rs` (over `cargo metadata`) |
| No library crate depends on `ide-core` | Same test |
| Types and pure functions only; `wire` and `runtime` apart | Crate layout; `compile_fail` doctests |
| Validation without panics; bounded, linear parsing | `tests/contracts.rs`: 50,000 random strings over a hostile alphabet (control characters, bidirectional marks, separators) never panic, and every accepted id round-trips |
| Version range semantics | Exhaustive grid test against the definition; empty ranges refused, also from JSON |
| Cancellation reaches children, once, not parents | `runtime::tests` (hooks run once, late hooks run at once, dropped children are not kept) |
| Serde round trips of every wire type | `wire_types_round_trip`; malformed ids and paths refused on deserialisation |
| Proposal validation of overlapping edits | Fixed cases plus 20,000 random edit sets checked against a pairwise definition |
| One consumer converted, behaviour unchanged | `ide-vcs` tests (70, all pass; the synthetic-provider test now also checks the headers); `ide-core` VCS tests pass |
| Semantic-version policy | Crate documentation (`lib.rs`) |
| Fast tier and CI selection | `tools/ci/test-tiers.toml` (`contracts`, `dependencies` fast); `tools/ci/test_selection.py` dependants test |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --all-targets -- -D warnings` (root) | Clean |
| `cargo test --workspace --locked` (root) | 877 passed, 0 failed, 25 ignored (PF-001 baseline: 857; the difference is the new tests) |
| `cargo clippy --locked --all-targets -- -D warnings` in `session-host` and `src-tauri` | Clean (both lockfiles updated for the new crate) |
| `cargo test --locked` in `src-tauri` (Xvfb) | 91 passed, 0 failed |
| `python3 -m unittest discover -s tools/ci` | 28 passed |
| `cd docs && npm run build` | Passes |

### Measurements

| Budget | Layer | Before (PF-001) | After | Note |
|---|---|---|---|---|
| B-9 clean root build | Build | 392 s | 379 s | One run each; within run-to-run variation. `ide-contracts` itself compiles in 1.8 s and starts early in the build graph. |
| B-9 one-line edit in `ide-text` / `ide-core` / `ide-languages` | Build | 5.7 / 5.8 / 5.5 s | 5.5 / 5.5 / 5.8 s | Same |
| B-1 keystroke | Core document | | Not re-measured | No code on the edit path changed: the edit path neither creates nor checks a cancellation token, and no type it uses moved. |

### Limitations

- Most types are not used yet: access classes, invalidations, proposals and the call context wait for PF-004, PF-005 and PF-008. They are tested as data only.
- The core keeps its own cancellation flags, `RootId` and `DocumentId`; they move as later packages touch each subsystem.
- Windows: `cargo check --tests --target x86_64-pc-windows-gnu` with warnings denied for `ide-contracts`, `ide-vcs` and `ide-ai` is clean; Windows tests and macOS run in the extended CI tier only.

## PF-003: Executable runtime evaluation, SDK requirements and licensing questions

Written package: the close-out commit only. No product code, no dependency, no measurement. Third-party facts were checked on 2026-12-09 against crates.io, project documentation and vendor pages; each is listed with version and date in the page's sources, and anything not checked is labelled *unverified*.

### Changed files

- New: [extension runtime evaluation](./extension-runtime-evaluation.md) (in the roadmap sidebar).
- [Extension platform](../architecture/platform/extension-platform.md): the candidate table now covers all eight candidates with a finding each and links the evaluation; grammar row and measurement section link it.
- [Security model](../architecture/platform/security-model.md): links to the per-platform mechanisms and to the licensing-consequence table.
- [Dependencies](../development/dependencies.md): candidate crates reviewed, none added (`birdcage` noted as GPL-3.0, excluded by policy; `wasmtime` needs a licence exception).
- `next-impl/platform-foundations/003-…` deleted; its queue line replaced by the Stage A checkpoint note.

### Decisions

- **Nothing is selected.** The page suggests that P4-036 prototype a WebAssembly component (A), a supervised process (B) and optionally a component runtime hosted in a process (A′); that is a suggestion for the owner, and P4-036's roadmap text is unchanged.
- **Shape rules of ADR 0051 confirmed** for every remaining candidate. Four additions are **proposed** to the owner, not applied: declared size limits per contract, no host callbacks or handles across the boundary, explicit bounded streams, typed errors as data.
- **No performance figure** appears except the ADR 0005 estimate ("tens of MB"), which is labelled as an unmeasured repository estimate.

### Requirement to evidence

| Requirement or criterion | Answered in |
|---|---|
| Eight candidates evaluated (declarative, adapters, WebAssembly, processes, embedded scripting, JavaScript, WebView script, native libraries) | [Candidates](./extension-runtime-evaluation.md#candidates) 1 to 8 |
| Security, with fault isolation apart from sandboxing, and what each does **not** protect | "Security" item of each candidate; [answer first](./extension-runtime-evaluation.md#answer-first) |
| Performance and memory: what to measure, no invented numbers | "Performance" item of each candidate; [measurement plan](./extension-runtime-evaluation.md#measurement-plan-for-p4-036) |
| Start-up and idle cost | "Start-up and idle" items; M-1, M-2, M-6 |
| Portability (Linux, macOS, Windows; x86_64, arm64) | "Portability" items; Wasmtime tier table cited |
| Author reach, debugging and tooling, maintenance, dependency size | the matching items of each candidate; [comparison](./extension-runtime-evaluation.md#comparison) |
| Licences of runtimes and of what an SDK would ship | "Licences" items; dependencies page table |
| Third-party claims verified with date and version, or labelled | [Sources](./extension-runtime-evaluation.md#sources); *unverified* labels inline |
| SDK requirements independent of the runtime | [SDK requirements](./extension-runtime-evaluation.md#sdk-requirements-independent-of-the-runtime) |
| P4-036 measurement plan: workloads, hostile cases, per-extension memory and start-up, pass criteria for the owner | [Measurement plan](./extension-runtime-evaluation.md#measurement-plan-for-p4-036) |
| Third-party grammars (R-28) and the form untrusted grammar code would need | [Third-party grammars](./extension-runtime-evaluation.md#third-party-grammars-r-28) |
| OS sandbox mechanisms per platform | [Operating-system mechanisms](./extension-runtime-evaluation.md#operating-system-mechanisms) |
| Seven licensing questions with what each answer changes; no commitment | [Licensing questions](./extension-runtime-evaluation.md#licensing-questions-and-what-each-answer-changes) |
| Ecosystem objective (open-source and proprietary extensions, separately usable SDK) against each candidate | "Proprietary extensions" item of each candidate; comparison column |
| No candidate called secure where unverified | Mechanism table "status" column; constraint in [answer first](./extension-runtime-evaluation.md#answer-first) |
| ADR 0051 shape rules confirmed or amendments proposed | [Shape rules](./extension-runtime-evaluation.md#shape-rules-adr-0051-against-the-candidates) |
| Page ends with constraints on contract design and open decisions | last two sections of the page |
| Docs build passes; links resolve | `cd docs && npm run build`: success (only the existing CSS minimiser warning); no broken-link warnings |

### Limitations and unverified behaviour

- No candidate and no OS mechanism was exercised for Sorite; the only existing evidence is WebKitGTK's bubblewrap sandbox and Windows job-object tree ownership.
- Not verified: Landlock kernel releases for ABIs after 1, Ubuntu's default for the user-namespace restriction per release, the status of macOS `sandbox_init`, AppContainer for unpackaged desktop helpers, cgroup use without systemd, V8's own licence, WebAssembly debugging per platform, componentisation toolchains for JavaScript, Python, .NET and Go.
- No licensing question has an answer; the page marks which conclusions depend on them.

## PF-004: Typed invalidation events from the core

Commits `2472f6b` (the set; tasks, terminals, debugger), `a4ca52f` (search, diagnostics, semantics), `e622cbc` (version control, history, roots, explorer) and the close-out commit. Environment as in PF-001 (the same virtual machine class: 4 vCPU, Linux, no physical display).

### What was built

- `ide-core/src/invalidations.rs`: a bounded, coalescing set of `ide_contracts::wire::Invalidation` values per session. `Ide::mark` (crate-internal), `Ide::take_invalidations` (drain), `Ide::invalidation_counts` (marks, overflows), `Invalidations::take_marked` (a non-empty-since flag for frontends that only repaint). Capacity 256 distinct values. Coalescing: identical values merge; `Document` keeps the latest revision; `VcsDiff` merges document lists (over 256 documents it becomes `Vcs`); on overflow the whole set becomes one `Resync { target: Local }` until drained.
- Marks at the point of change: tasks (run threads set a shared flag; the owner turns it into `Tasks`), terminals (version or exit per terminal), debugger (`ide-debug` `Session::version`, documents touched while a session is active), search and workspace symbols, diagnostics (store, documents, structured analysis, roots, reloads, language changes), semantics (a flag set wherever popup, outline, folds, hints, tokens, lenses or snippet state may change, turned into `Semantics { doc }` for current and previously shown documents when the set is drained; the typing path only sets the flag), version control and local history (where their version counters move), roots (epoch and generation), explorer (file-tree versions compared once per drain, O(roots)).
- Session host: `Owner::report_invalidations` maps each value to its existing wire event; `Resync` announces every area. The fingerprint reporters for tasks, terminals, debugger, search, diagnostics and semantics, and the counter reporters for version control, history, roots and explorer, are deleted. Wire events and payloads are unchanged; the page was not touched.

### Decisions

- **Semantics are flagged, then marked at drain time.** Semantic state has more than forty mutation sites, many with early returns. Each mutating function sets one flag on entry; the drain turns it into per-document marks. A mark only means "pull again", so marking an unchanged document is harmless, and the set of documents is at most eleven.
- **Explorer is compared at drain time.** File trees are plain data changed by owner commands, watcher batches and background listings; giving the tree access to the session to mark would widen its interface. Comparing per-root version counters at drain is O(roots), independent of open documents.
- **The old fingerprints are kept as test oracles only** (`#[cfg(test)]`). Property tests drive random operation sequences and require every fingerprint change to be marked in the same poll or, for worker races, the next one. Removing a mark makes the matching test fail (checked for tasks, debugger, structured diagnostics, semantic responses and history).
- **`IdeEvent::Changed` is unchanged.** The session host forwards it to the page as `changed`; deriving it from every mark would add page refreshes, and egui ignores it (it repaints on input). `take_marked` is there for a frontend that wants it (NF-007).
- **Diagnostics oracle skips documents with no diagnostics.** Opening a document is announced by its own events, and the page shows nothing for an empty list.

### Remaining reporters

| Reporter (session host) | Why it stays in this package | Removed by |
|---|---|---|
| AI (`report_ai_changes`, `AiSession` version) | `AiSession` is owned by the host beside `Ide`, so the core cannot mark it | PF-015 (AI platform registries move AI state behind the core) |
| Locations list (`check_locations`) | No contract variant for a global locations list; hash is over the list only, independent of open documents | PF-010 (the list becomes a registered view) |
| Version-control operations, toolchains, managed toolchains (version counters) | O(1) counters with no contract variant; a variant needs a contract version change | PF-006 (version control becomes a subsystem) and PF-011 (toolchains as providers) |
| VCS diff, history and merge change queues (`vcs_take_*`) | Already filled at the point of change and drained; they carry ids (comparisons, views, paths) that `Invalidation` cannot name | PF-006 |
| Per-document disk state, language status, closed or moved documents, background revisions | Compared per open document each turn; language status has many inputs (services, schemas, EditorConfig, profile, trust) and needs its own property test | P4-040 (remaining subsystem migration); the residual per-document cost is the measurement below |

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| `mark` internal, `take_invalidations` public, fixed capacity, documented coalescing | `invalidations.rs` module documentation; unit tests `identical_values_merge_and_documents_keep_the_latest_revision`, `vcs_diff_lists_merge` |
| Overflow collapses to `Resync`, never drops silently | `a_storm_stays_bounded_and_overflow_becomes_one_resync` (10,000 marks: one `Resync`, counts (10000, 1)) |
| A consumer pulling on `Resync` ends like one that saw every value | `pulling_on_resync_matches_seeing_every_value` (drains every 997 steps, must overflow) |
| Every converted subsystem misses no change | `session-host/src/invalidation_tests.rs`: tasks, terminals, debugger (fake adapter), search, structured diagnostics, semantics plus server diagnostics (fake language server), explorer plus roots plus version control plus history |
| Fingerprint reporters deleted; bridge tests unchanged | Reporters removed from `owner.rs`, `tasks.rs`, `terminal.rs`, `debug.rs`, `search.rs`, `diagnostics.rs`, `semantics.rs`, `vcs.rs`, `history.rs`, `files.rs`; `src-tauri` tests pass without edits |
| Remainder listed with reasons and packages | Table above |
| Rule for new subsystems | AGENTS.md engineering rules; [shared contracts](../architecture/platform/shared-contracts.md#3-typed-invalidation-events); [desktop WebView](../architecture/desktop-web.md) |
| 64 events per turn | Unchanged: the host's per-turn bound applies after mapping |
| Wire events unchanged; no page change | No change under `apps/desktop-web/src` |
| Typing path only sets flags | `after_changes`: diagnostics and debugger marks, semantics flag; no allocation added (B-1 below) |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check`; `cargo fmt --check` in `session-host` | Clean |
| `cargo clippy --all-targets -- -D warnings` for `ide-core`, `ide-debug`; in `session-host` | Clean |
| `cargo test --workspace --locked` (root) | 906 passed, 0 failed, 27 ignored (PF-002: 877; 013E close-out raised it) |
| `cargo test --lib` in `session-host` (includes the property tests) | 9 passed |
| `cargo test` in `src-tauri` (Xvfb) | 25 suites, all passed (3 acceptance tests ignored as before) |

### Measurements

Release builds, same virtual machine as the PF-001 baseline, five runs each; advisory only.

| Budget | Layer | Workload | Before (PF-001) | After |
|---|---|---|---|---|
| B-5 | Platform | Owner turn, no-op job, 100 open documents (`owner_turns --runs 5`) | p50 136 µs (79 to 141), p95 182 µs | p50 75 µs (75 to 135), p95 94 to 168 µs |
| B-5 | Platform | Owner turn, one typed character, 100 open documents | p50 574 µs (358 to 691), p95 897 µs (561 to 969) | p50 248 µs (243 to 322), p95 326 to 662 µs |
| B-5 | Platform | Owner turn, one typed character, 10 open documents | p50 107 µs (84 to 125) | p50 73 µs (73 to 111) |
| B-5 | Platform | Owner turn, no-op job, 0 open documents | p50 28 µs (24 to 32) | p50 25 µs (24 to 26) |
| B-1 | Core document | Keystroke, 100 KB Rust file (`axiom-perf --json`, 500 per run) | median 0.037 ms, p95 0.063 ms | median 0.030 ms (0.029 to 0.032), p95 0.042 to 0.051 ms |
| B-1 | Core document | Keystroke, 900 KB Rust file | median 0.048 ms, p95 0.077 ms | median 0.033 to 0.038 ms, p95 0.047 to 0.057 ms |

The owner turn still grows with open documents (25 µs at 0, 75 µs at 100, no-op job): that is the per-document reporters listed above, mainly language status. B-5's "independent of open documents" is therefore **not yet met**; it moves with P4-040.

### Limitations and unverified behaviour

- Pulls for documents and semantic state carry revisions; tasks, debugger, search and the explorer return current state without one. The owner thread serialises drains and pulls, so an older result cannot overtake a newer one in the WebView; a remote consumer needs revisions there (PF-006A).
- The 64-event bound is unchanged and still counts mapped wire events, not invalidations.
- macOS and Windows run in the extended CI tier only.

## PF-005: Caller identity and access classification

Commit `pf(005)` (one commit). Environment as in PF-001.

### What was built

- `crates/ide-core/src/access.rs`: `Ide::check(cx, Request)` and `Ide::check_confirmed`, the only place that combines the caller chain, the access class, the root that owns the work (with its permission epoch) and the root permission it needs (workspace trust, external sharing). It returns the `Authorization` (moved here from `session.rs`, now bound to origin, class, root and epoch); `Ide::is_authorized` re-checks it. `user()` and `first_party(name)` build contexts at entry boundaries.
- Caller axis (intersection over the chain): user and first party may do everything the root allows; an agent may observe, query and propose when the root allows sharing, run a process step only with the user's confirmation of that exact step, and nothing else; an extension is denied everything until PF-013 grants something.
- One-use confirmations: `confirm_for_user(cx, operation, path)` mints, `check_confirmed` consumes. Bound to the operation key, the caller chain, the root and its epoch. `Confirmation` is neither `Clone` nor constructible outside the core.
- Named elevations (`ELEVATIONS`): read-only version control and tool version probes, which already run in restricted folders, now say so and are audited on first use.
- Bounded audit log (256 entries per session): denials, commands, proposals, privileged steps and elevations, with caller record, delegate count, class and folder label; never content.
- Routed through the check: command execution (`execute_command_as`; `execute_command` is the user's path), AI tool calls (each run is `Caller::Agent` with its run, provider and model, built by the host), the agent's task runs (the approved plan becomes a confirmation of that plan), proposals applied by the user, version-control operations (`vcs_run_operation_as` with a confirmation of the plan), task and debug launches and AI content sharing (`authorize_in` and `authorize_scope` now call the check as the user), schema downloads (`download_schema_as`).
- Session host: the bridge's native-dialog flag now becomes a confirmation minted by the host for exactly the plan or download shown; the bridge protocol is unchanged.

### Decisions

- **Class of a command from its existing permission.** `CommandPermission::Trusted` maps to a privileged process step that needs a trusted folder; every other command is the command class. `ToolAccess` maps per tool (`tool_class_of`). The old vocabularies stay as the registration-time inputs to the mapping; they are no longer consulted for a decision. Removing them is left to PF-007 (commands) and PF-015 (AI tools).
- **Audit volume.** Allowed events and queries are not logged (they run per shared item); everything else is.
- **The `bool` wrappers stay.** `vcs_run_operation(plan, confirmed)` and `download_schema(doc, confirmed)` keep their signatures for the egui frontend and existing tests: they are the user's path and mint the confirmation from the host's flag. The WebView host uses the `_as` forms with its own confirmation.
- **Interior lock for state.** The audit log and confirmations sit behind an uncontended mutex so that checks made from `&self` queries can record denials.
- **AI provider grants stay in `ide-ai`.** They bind provider, model and endpoint per request and are checked before dispatch, as before; the core check adds the caller and root axes.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| One check combining trust, root permissions, AI rules and epoch | `access.rs`; `tests/access.rs::decision_table` (4 callers × 11 classes × trust × sharing × 3 root permissions, against an independent expectation) |
| Five classes; privileged needs a confirmation the core accepts only from the user path | `an_agent_task_runs_only_with_the_users_confirmation`; boundary test lists where confirmations are minted |
| Authorisation bound to caller, scope and epoch, re-checked | `stale_epochs_and_removed_permissions_invalidate_authorisations` |
| Caller set at the boundary; no request field honoured | `Caller` has no `Deserialize` (PF-002 `compile_fail` tests); `forged_caller_fields_in_tool_input_are_refused` (every built-in tool) |
| Call context, intersection, no fresh first-party context | `delegation_only_narrows` |
| Named elevations in a tested table | `access::tests::every_elevation_has_one_row`; audit entry `Elevated` |
| Confirmation bound to operation, chain and scope, used once | `confirmations_bind_to_operation_chain_and_epoch_and_are_used_once` |
| Typed denials, bounded redacted audit | `ContractError::Denied { reason, needs }`; `the_audit_log_is_bounded_and_has_no_content` |
| Classification table of every command and tool, enforced | `every_command_and_tool_is_classified` over `tests/fixtures/access-classes.txt` (95 entries) |
| Confused deputy: agent or extension through a first-party command | `confused_deputy_through_first_party_commands` (every registered command) |
| No scattered checks | `the_check_is_the_only_place_that_decides` (no `.is_granted()` outside `access.rs` and `trust.rs`) |
| Existing trust, permission and AI approval tests unchanged | `cargo test -p ide-core -p ide-ai`: all pass, no test edited |
| Bridge protocol unchanged | `src-tauri` suites pass without edits |
| B-7 | Below |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core -p ide-ai` | 48 test binaries, all passed (11 new in `access`) |
| `cargo clippy --all-targets -- -D warnings` in `session-host` | Clean |
| `cargo test` in `src-tauri` (Xvfb) | 25 suites, all passed, no test edited |
| `python3 -m unittest discover -s tools/ci` | Passes (`access` added to the fast tier) |

### Measurements

Release build, `cargo run --release -p ide-core --example access_check`, three runs of 20,000 calls each; same virtual machine as PF-001; advisory only.

| Budget | Layer | Workload | p50 (range over runs) | p95 (range) |
|---|---|---|---|---|
| B-7 | Platform | `check`, user command | 0.40 to 0.62 µs | 0.49 to 0.69 µs |
| B-7 | Platform | `check`, agent content query (sharing) | 0.44 to 0.83 µs | 0.51 to 0.93 µs |
| B-7 | Platform | `check`, user process step in a trusted root | 0.44 to 0.75 µs | 0.49 to 0.83 µs |
| B-7 | Platform | Command class lookup, 10 extension commands | 0.12 to 0.20 µs | 0.12 to 0.21 µs |
| B-7 | Platform | Same, 1,000 extension commands | 3.1 to 3.5 µs | 3.5 to 3.7 µs |
| B-7 | Platform | Same, 10,000 extension commands | 36 to 47 µs | 57 to 73 µs |

The check is constant: it reads no registry. The command lookup an execution needs is the registry's existing linear search and grows with registered commands; **B-7 is met for the check and not for the lookup**, which PF-007 (the handler registry) replaces with an indexed one.

### Limitations and unverified behaviour

- Extensions get nothing yet; grants arrive with PF-013. Agents' provider grants (per provider, model, endpoint) remain `ide-ai`'s own.
- Command lookup is the registry's existing linear search (see B-7); PF-007's handler registry replaces it.
- The confirmations of the egui frontend and of the core's own tests come through the `bool` wrappers; only the WebView host mints its own.
- Elevations are recorded once per session, not per run, to keep the log useful.

## PF-006: Subsystem ownership and lifecycle inside the core

Commits `pf(006)` (six, each revertable alone: pool, context and terminals, tasks, version control, lazy start and tests, close-out). Environment as in PF-001.

### What was built

- `crates/ide-core/src/subsystem.rs`: `Cx` borrows only the access check, the invalidation set, the exclusion service, the waker and the clock. `Subsystem` is the four lifecycle steps of ADR 0054. `Ide::parts()` splits the session into a `Cx` beside the subsystems, and `Ide` runs every lifecycle step over all of them.
- `access.rs`: the check now runs over a borrowed `Access` view (folders, trust table, audit), so a `Cx` can carry it. The `Ide` methods forward to it.
- **Terminals** own open, close, list and poll, and are closed through the lifecycle on revocation, folder removal and shutdown.
- **Tasks** own poll, cancellation, revocation, folder removal, workspace close and shutdown.
- **Version control** owns discovery, status scheduling, back-off, focus folding and status results. It follows folder changes through `roots_changed`, which replaces a per-turn comparison of counters, and cancels its reads and operations at shutdown.
- `pool.rs`: three bounded lanes for version control: `vcs-status` (2 workers, 32 queued), `vcs-read` (2, 64) and `vcs-write` (2, 16). All 14 version-control thread spawns now use it.
- `GitProvider::lazy` looks for Git on first use. `SupportingState` gathers eight supporting-file fields into one.

### Decisions

- **Trait shape from the accepted ADR.** The task file proposed `workspace_changed` and `suspend`; ADR 0054 (accepted) and the interface page say `permission_changed` and `roots_changed`, so those were built. `permission_changed` has no root argument, because the trust store does not report which folder changed. Nothing calls for `suspend` today.
- **What stays on `impl Ide`.** Feature operations that read documents or several kernel parts stay as `impl Ide` methods over the subsystem's state:
  - task launch and queue start, because a provider run may need project discovery;
  - version-control diff, history, operation and merge results.

  The rule now in AGENTS.md is that a subsystem changed materially is migrated in that change. P4-040 finishes the rest.
- **Pool held by version control.** The lanes serve only the migrated subsystem, as the non-goal requires. The kernel's file-work pool is unchanged and still starts with the session, because changing product-wide background coordination is out of scope.
- **Fewer `Ide` fields** came from grouping supporting-file state (a trivial migration), because the three subsystems already had one field each.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| `Cx`, trait and pool, minimal | `subsystem.rs`, `pool.rs`; `Cx` has only what the three subsystems use |
| Three subsystems migrated, public API unchanged | Terminals, tasks and version control commits; all existing tests pass unedited; session host and `src-tauri` build without edits |
| Version control on a bounded pool, documented limits, never blocks the owner thread | `pool::tests` (lazy workers, refusal without blocking, a panicking job keeps its worker, drop does not wait); no `thread::Builder` left in `vcs*.rs` |
| Pool saturation with user jobs served first | `a_full_lane_refuses_at_once_and_user_work_is_not_delayed` (read and write lanes served while status is saturated) |
| Cancellation during shutdown | `subsystems::shutdown_cancels_a_running_version_control_read` |
| Workspace change during a running job | `subsystems::a_read_finishing_after_the_workspace_changed_is_dropped` |
| Deferred start-up work (R-23) | `lazy_start::version_control_workers_start_on_first_use`; `ide-vcs` `a_lazy_provider_looks_for_git_on_first_use_only` |
| Field allow-list; no cross-subsystem imports (fast tier) | `subsystems::ide_gains_no_field_outside_the_allow_list`, `no_subsystem_imports_another`; `subsystems` and `lazy_start` in `test-tiers.toml` fast tier |
| Fewer fields than the baseline | 69 now; 73 at `5c05155` (PF-001) |
| Rule recorded | AGENTS.md; ADR 0054 implementation note; crate architecture "As built (PF-006)" |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core -p ide-vcs` | All passed (new: 2 pool tests changed or added, 4 in `subsystems`, 1 in `lazy_start`, 1 in `ide-vcs`) |
| `cargo clippy --all-targets -- -D warnings`, `cargo test --lib` in `session-host` | Clean; 9 passed |
| `cargo test` in `src-tauri` (Xvfb) | 25 suites, all passed, no test edited |
| Docs build (`npm run build`) | Success |
| `python3 -m unittest discover -s tools/ci` | OK |

### Measurements

`axiom-perf --json`, release builds of `99b1d35` (before, end of PF-005) and of this package, three runs each, alternating, on the same virtual machine. Advisory only.

| Budget | Layer | Workload | Before (median, 3 runs) | After |
|---|---|---|---|---|
| B-1 | Core document | Keystroke, 100 KB Rust file | 0.033 to 0.039 ms (p95 0.058 to 0.076) | 0.034 to 0.035 ms (p95 0.055 to 0.063) |
| B-1 | Core document | Keystroke, 900 KB Rust file | 0.042 to 0.046 ms | 0.042 to 0.044 ms |
| B-2 | Platform | New session plus opening the 500-file sample | 2.40 to 3.36 ms (p95 2.96 to 5.32) | 2.30 to 2.37 ms (p95 3.52 to 6.13) |
| B-3 | Core document | Core PSS after opening the sample folder, no documents | 13.14 to 13.22 MiB | 13.11 to 13.34 MiB |

Session creation is within this VM's spread, and the lazy Git lookup gives no measurable gain here. That lookup runs no process; it only checks probe folders and `PATH`, which are warm in this container. Memory is unchanged.

### Limitations and unverified behaviour

- Remaining subsystems, and the feature operations of tasks and version control that read documents, are still `impl Ide` blocks (P4-040).
- The kernel's file-work pool starts with the session; it is not part of this package.
- The thread-name test (`lazy_start`) runs on Linux only.

## PF-006A: Execution-target foundation and the remote-readiness test target

Commit `pf(006A)`. Environment as in PF-001. Shapes agreed with the native frontend thread (NF-008) before coding; its requests were folded in: a state enum with `Resynchronising`, latency and loss covering save completion, and replies that fail with a chosen `ContractError`.

### What was built

- `crates/ide-core/src/targets.rs`: per-target state (`TargetState`, epoch), `Ide::target_status`, `Ide::targets`, `Ide::target_of`. `Local` is always connected. A root becomes non-local only through `attach_target`, which is crate-private; no workspace file can select or add a target.
- A disconnection marks `Invalidation::Target` and interrupts work in flight. While disconnected, entry points refuse with `ContractError::Disconnected`. A reconnection advances the epoch, marks `Target`, and calls `Subsystem::resync` once per subsystem. The set coalesces these into one `Resync { target }`, and the state stays `Resynchronising` until the frontend takes it.
- Replies from a non-local target pass `through_targets` before they apply: held for the latency, lost (reported `Interrupted`), failed with a given error, or interrupted by a disconnection. A save that is not confirmed leaves the buffer dirty and its text intact; nothing is replayed.
- `crates/ide-core/src/testing.rs` (feature `testing`): `TestTarget::attach(&mut ide, root, name)` with `set_latency`, `drop_replies(n)`, `fail_replies(n, error)`, `disconnect` and `reconnect`. The paths are this machine's, because the wrapped services are local. A frontend that needs another path form uses `ResourceId` at its own boundary.
- Typed errors: `SaveError::Target`, `OpenError::Target`, `FileOpError::Target`. String-returning entry points (`run_task`, `open_terminal_in`) return the contract error's text.

### Workspace service entry points

| Entry point | Asynchronous form | Refuses while disconnected |
|---|---|---|
| Open a file | `open_file_async` (the synchronous `open_file` is kept for tests and egui) | Yes, both |
| Reload | `reload_async`; automatic external-change reloads | Yes; automatic ones skip silently |
| Save, Save As | `save_async` (event `SaveFailed`) | Yes, all three |
| List a folder | `expand_root_directory` (background) | Yes (notice) |
| File operations | `create_file`, `create_folder`, `rename_path`, `delete_path` submit background jobs | Yes |
| Search in files | `search_workspace` (background walk over all roots) | **No**: a walk covers every root; per-root skipping belongs with the search service (PF-011 or P4-039) |
| Tasks | `run_task` (runs on the task supervisor) | Yes |
| Terminals | `open_terminal_in` | Yes |
| Version control, language services, toolchains, debugging | Background workers or supervised services, all asynchronous | Not gated: they run locally even for the test target; targets in their launch specifications and service keys are PF-011 |

None was added in a synchronous form.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Per-target state and epoch; `Local` always connected | `targets::local_is_always_connected_and_roots_are_local_until_attached` |
| Disconnect: `Target` invalidation, `Disconnected` from entry points, editing unaffected | `disconnected_entry_points_refuse_with_a_typed_error_and_editing_goes_on` (edit, undo, redo; save, save_async, open, reload, create, terminal) |
| Reconnect: epoch advances, exactly one `Resync`, save then succeeds with the edits made meanwhile | Same test |
| Latency: replies held, editing never waits | `latency_delays_replies_but_never_editing` (200 ms; slowest edit below half the latency; the written revision is confirmed and later edits stay dirty) |
| Dropped and failed replies; not replayed | `a_lost_reply_is_reported_and_not_replayed`, `a_failed_reply_is_reported_and_nothing_opens` |
| Work in flight interrupted; stale result dropped after reconnection | `a_disconnection_interrupts_work_in_flight_and_its_late_reply_is_dropped` |
| Unsaved text never discarded | Asserted in every case above |
| Constant-time checks, nothing on the typing path | `target_ready` returns at once when no target is attached; editing calls none of it |
| Usable from the native frontend's tests | `ide-core` with `features = ["testing"]`; the crate's own tests depend on itself that way |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core` | All passed (5 new in `targets`, fast tier) |
| `cargo clippy --all-targets -- -D warnings` in `session-host` | Clean |

### Measurements

`cargo run --release -p ide-core --features testing --example target_latency`: 500 keystrokes in a 100 KB file whose folder is served through the test target, with a save kept in flight; three runs on the PF-001 virtual machine. Advisory only.

| Budget | Layer | Workload | p50 | p95 | Max |
|---|---|---|---|---|---|
| B-1 | Core document | No injected latency | 0.003 to 0.006 ms | 0.015 to 0.050 ms | 0.11 to 0.33 ms |
| B-1 | Core document | 200 ms injected latency | 0.003 to 0.005 ms | 0.005 to 0.008 ms | 0.02 to 0.07 ms |

Typing does not slow down under latency. The tail is lower with latency because save completions, which touch the document, land later than the typing window.

### Limitations and unverified behaviour

- No transport, agent or remote feature exists. Only the synthetic target can be non-local.
- Search is not refused per target (see the table). Tasks, terminals, version control and language services run locally for the test target, and a disconnection does not stop them. Their targets arrive with PF-011.
- A lost save reply may hide a write that happened: the next save then reports a conflict with the file on disk, which is the safe outcome.

## PF-007: Command handler registry

Commit `pf(007)`. Environment as in PF-001 (Linux virtual machine, Rust 1.97.0).

### What was built

- `crates/ide-core/src/commands.rs`: four handler kinds (`Native`, `Declarative`, `Frontend`, `Endpoint`), origins `BuiltIn`, `Extension` and `Frontend`, and a registry indexed by id.
  - Commands are kept in three groups in listing order: built-ins, extensions, then frontend-local commands.
  - `register` refuses, with a typed `RegisterError`: a duplicate id (naming both origins); a handler kind its origin may not use; an extension id outside `<extension id>/`; a frontend command that needs a trusted folder; any `Endpoint`.
  - `unregister` removes a command only for its own origin; built-ins are never removed.
  - Per-origin counters (registrations, invocations, denials, failures), bounded to 64 origins plus `other`.
- `crates/ide-core/src/command_handlers.rs`: the static table of the 34 first-party native handlers, each named for its owning subsystem (documents, presentation, trust, semantics, languages).
- `session.rs`: one `dispatch` behind `execute_command`, `execute_command_as` and `execute_command_in`: look up, check enablement (when the caller reported where it was invoked), check access, invoke.
  - `register_commands` and `unregister_command` are the public path. They rebuild the keymap and mark `Registry{Commands}`, as reloading extensions now does too.
  - The `match` on command ids is gone.
- WebView session host: `WEB_COMMANDS` (the 37 commands the page used to append as `LOCAL_COMMANDS`) is registered with the frontend kind when the session starts. `App.tsx` now lists only what the host sends. `core_executable` maps handler kinds.
- egui: the palette's origin label knows the frontend origin. egui registers nothing, so its palette is unchanged.
- `examples/command_dispatch.rs`: the B-6 micro-benchmark.

### Decisions

- **A frontend command is never privileged.** Five built-ins carried out by the frontends need a trusted folder: `tasks.runTask`, `tasks.build`, `tasks.test`, `terminal.new` and `debug.startOrContinue`. Their access class changes from `Privileged(Process)` to `Command`, and the trusted folder stays a precondition of the check.
  - Nothing is weakened. The user is refused in a restricted folder with the same message as before. An extension is refused as before. An agent is now refused outright, where before it was asked for confirmation.
  - The privileged step itself (`run_task`, opening a terminal, starting a debugger) is checked where it happens, as before.
  - The reviewed classification table `access-classes.txt` records the five changes, and the PF-005 test for tool-running commands now selects them by their trusted-folder precondition.
- **The frontend's local commands are registered from Rust**, by the session host, so that the frontends need no new bridge command and one list drives the palette, keys and menus. A user key binding for one of them is now honoured by the keymap; before, it was reported as an unknown command.
- **Enablement keeps the existing context set** (`CommandState`): workspace, trust and editor come from the core, while selection and the Explorer target come from the frontend. No arbitrary keys were added.
- **Lookup is a hash of the id**, not an interned handle. At 10,000 commands it is 0.06 µs, so interning would not be measurable.
- **Order.** Listing order is built-ins, then extensions, then frontend-local commands, which is the order the page produced before.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Registry with id, metadata, access class, enablement, origin and handler | `commands.rs`; `Ide::command_class` |
| Four handler kinds; `Endpoint` defined, not implemented | `CommandHandler`; registering an endpoint is refused (`duplicates_shadowing_and_foreign_handler_kinds_are_refused`) |
| `match` converted; ids and behaviour kept | `tests/commands.rs::the_command_list_is_unchanged`. The snapshot was taken before the change: every id, title, category, icon, default key, context, menu, permission and capability, and what the core does with each command with no folder open and in a restricted folder. It is unchanged after. No `match` on a command id remains in `session.rs` |
| Frontend-local commands registered; one list for both frontends | `WEB_COMMANDS`; `src-tauri` `workbench_commands_are_registered_in_the_core_registry` (same ids, titles, categories, contexts, palette menu and order as the page's old list); `LOCAL_COMMANDS` removed |
| Duplicates rejected with both origins; no shadowing of built-ins | `duplicates_shadowing_and_foreign_handler_kinds_are_refused` |
| Removal marks `Registry{Commands}` | `a_synthetic_registrant_registers_runs_is_denied_and_is_removed` |
| Synthetic second registrant (fast tier) | Same test: registered, listed, dispatched, denied (agent, extension, agent through a first-party handler, enablement), removed; `commands` in the `test-tiers.toml` fast tier |
| Originator's restrictions follow for every kind; a frontend command cannot be privileged | `every_handler_kind_dispatches_and_keeps_the_callers_restrictions`; PF-005 `confused_deputy_through_first_party_commands` unchanged and passing |
| Bounded per-origin counters | `commands::tests::counters_are_bounded_per_origin` |
| Typing is not a dispatch (I-1) | Editing calls `Ide::edit` directly; no handler is on the typing path |
| Existing tests pass unchanged | Core, session host, `src-tauri` and Vitest suites. The only edits are the PF-005 access table and test described under Decisions |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core -p ide-extensions --no-fail-fast` | All passed (new: 4 in `commands`, 1 unit test) |
| `cargo clippy --all-targets -- -D warnings`, `cargo test --lib` in `session-host` | Clean; 9 passed |
| `cargo clippy --all-targets -- -D warnings`, `cargo test` in `src-tauri` (Xvfb) | Clean; 25 suites, all passed (1 new test) |
| `npx tsc --noEmit`; `npx vitest run` in `apps/desktop-web` | Clean; 1,422 passed |
| `python3 -m unittest discover -s tools/ci`; docs build | OK; success |

### Measurements

`cargo run --release -p ide-core --example command_dispatch`: five rounds of 20,000 calls each, reported as the min to max of the round p50s and p95s. The same example file was built against `3cb3188` (before) in a separate worktree and target directory. Two alternating runs each on the same virtual machine. Advisory only.

| Budget | Layer | Workload | Before p50 (µs) | After p50 (µs) |
|---|---|---|---|---|
| B-6 | Platform | Direct call `select_all` (reference) | 0.04 | 0.04 |
| B-6 | Platform | `execute_command(edit.selectAll)` | 0.77 to 0.78 | 0.70 to 1.04 (second run 0.70 to 0.71) |
| B-6 | Platform | `execute_command_in(edit.selectAll)` with enablement | 0.94 to 0.95 | 0.89 to 1.40 (second run 0.89 to 0.90) |
| B-6 | Platform | Lookup, 10 extension commands | 0.12 to 0.16 | 0.06 to 0.08 |
| B-6 | Platform | Lookup, 1,000 extension commands | 2.85 to 2.86 | 0.06 to 0.07 |
| B-6 | Platform | Lookup, 10,000 extension commands | 36.6 to 41.2 (p95 up to 70.9) | 0.06 |
| B-6 | Platform | Registering 10,000 extension commands | 130 to 139 ms | 9.1 to 9.3 ms |

Native dispatch is within noise of the previous direct call. The first run after the change had one slow round. The access check (about 0.5 µs, PF-005) is most of the dispatch cost. The linear lookup that PF-005 recorded is gone.

### Limitations and unverified behaviour

- Each frontend still implements its own frontend commands. egui does not list the WebView's local commands, because it cannot carry them out.
- Typed command arguments (shared-contracts §2) are not built; no command takes arguments yet.
- Declarative handlers are still the two manifest actions; command sequences and settings changes arrive with manifest format 4 (PF-013).
- The WebView was not run by hand. The page change only removes the appended list, which the `src-tauri` test checks is now supplied by the host in the same shape and order.

## PF-008: Unified plain-data proposals

Commits `pf(008)` (two: the engine, then the tests, docs and close-out). Environment as in PF-001 (Linux virtual machine, Rust 1.97.0).

### What was built

- **One commit function**, `Ide::commit_proposal` (`crates/ide-core/src/proposals.rs`). It runs the access check for the approver, then the text engine's checks (and, after a review, that nothing moved since), then the text as one transaction, then the file operations as one journalled resource transaction. `apply_proposal`, `apply_reviewed` and `apply_reviewed_with_resources` keep their signatures and call it.
- **Plain-data submission.** `submit_proposal`, `review_proposal`, `approve_proposal`, `reject_proposal` and `expire_proposals`, with `ProposalSource::Caller` for the proposer. `proposal_from_contract` converts the `ide-contracts` `Proposal`. Pending proposals are a subsystem (`ProposalStore`): they expire as time passes and are dropped when their folder closes.
- **Order, journal and rollback** (`resources.rs`). Proposal operations run in ADR 0058 order (`commit_order`). A journal entry in `<config>/recovery/changes/` is flushed before the first step and marked after each. A failure triggers a rollback job that runs every undo step newest first and records each result. Undoing a committed proposal undoes its text too.
- **Interrupted changes.** `interrupted_changes` and `resolve_interrupted_change` (roll back or keep), with a notice at start.
- **Fault injection** (`testing` feature): `set_proposal_fault_hook` makes any step fail, or stop as if the process died.
- **Fix found by the property test.** A text edit that changes nothing left no undo step, but it was still recorded in the transaction. Undoing the transaction then undid an older change. Such documents are no longer recorded.
- **Audit outcomes.** `AuditOutcome::Outcome` records proposals committed, rejected and expired.

### What already satisfied the rules

- The four sources the audit named already built the one core `EditProposal`: AI edits (`proposal_from_plan`), local-history restore, version-control ignore rules, and language-server edits with resource operations. No conversion was needed, only the single apply path.
- The resource transaction already had a simulated preview, stamps re-checked on the worker, a stop at the first failure, and undo that leaves changed results alone. Its undo is reused as the rollback step.
- The recovery store's session locks are reused to tell an interrupted change (its session is gone) from a running one.
- Path checks (inside a root, never the root, links never followed, no overwrite) are the engines' own, so no validation code was duplicated. The contract type's structural checks (`Proposal::validate`) run first.

### Decisions

- **Closed files are not written.** A commit opens a closed file as an unsaved buffer, as before. The step "replace closed files by temporary file and rename" therefore has nothing to do, and no commit writes text to disk.
- **Deletions keep their local-history copy.** They are not moved into a recovery area, so the existing Explorer behaviour and its tests are unchanged. A rollback reports a deletion as not rolled back. Deletions run last, so this happens only when a later deletion fails or the process stops during deletions.
- **Order is kept when operations touch the same path.** A language server may delete and recreate a file in a stated order, and that order is a dependency.
- **Approval.** Only `Caller::User` with no delegates may approve, so an agent, an extension or a chain through either is refused. No grant covers any kind of proposal yet, so every agent and extension proposal is reviewed. Extensions cannot submit at all yet, because they have no grants (PF-005).
- **Explorer operations are unchanged.** The user's own Explorer operations do not roll back automatically; they report and offer undo as before.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| One commit function for all sources | `Ide::commit_proposal`; the three public apply functions call it. `ai_session` (inline suggestions), `semantics`, `search`, `templates`, `history` and `vcs` reach it through them |
| Plain data, no references into the core | `proposal_from_contract` takes the `ide-contracts` `Proposal` (ids, relative paths, positions, versions) |
| Validation: bounds, overlap, root-relative paths, links, access per path | `bad_proposals_are_refused_before_review` (escaping paths, a link, overlapping edits, oversized, extension denied) |
| Stale returns `Stale` with current state; nothing applied | Same test (changed file with its current version, wrong document revision, source changed between review and approval) |
| Approval by the person only; no self-approval | `only_the_person_approves_and_never_through_a_delegate` |
| Pending bounded per caller, explicit expiry, audited | `pending_proposals_are_bounded_per_caller_and_expire`; audit entries asserted in two tests |
| Fixed order; journal before the first step; removed on completion | `an_agents_proposal_is_reviewed_and_committed_in_adr_order` |
| Property: text-only commits whole or not at all, undo is exact, stale never commits | `text_only_proposals_commit_whole_and_undo_exactly` (6 seeds × 150 random proposals over three open documents) |
| Fault injection at every step (injected failure such as a full disk or denied permission, file changed underneath, target exists) | `a_failure_at_any_step_rolls_back_and_reports_every_operation`: outcomes match the tree, which is back to its prior state apart from what the fault wrote; text undone; journal gone |
| Rollback never clobbers changed content | `rollback_leaves_content_that_changed_after_the_step` |
| Crash after each journal marker; recovery choices | `an_interrupted_change_is_offered_at_the_next_start` (crash before each of the 4 steps and after the last; both choices) |
| Undo of a committed mixed proposal as one step | `a_committed_mixed_proposal_undoes_as_one_step` |
| Writer enumeration | `writers_are_enumerated_and_agents_only_propose` with `tests/fixtures/writers.txt` (reviewed list; the AI modules write nothing directly) |
| Existing proposal tests unchanged | `transactions`, `resources`, `semantics`, `history`, `ai*` and the `src-tauri` suites pass with no test edited |
| No atomicity claim | Module docs, shared contracts, history page, limitations and ADR 0058 note say "not atomic" |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --no-fail-fast` | All passed (10 new in `proposals`, fast tier) |
| `cargo clippy --all-targets -- -D warnings` in `session-host` and `src-tauri` | Clean |
| `cargo test` in `src-tauri` (Xvfb) | 25 suites, 93 tests pass, 0 failed |
| Docs build | Success |

Extended CI on three operating systems runs at the Stage B checkpoint; platform differences in rename semantics are recorded there.

### Measurements

None were taken; this package sets no performance budget. Validation is linear in the number of changes and edits (one sort per text change) and bounded by `MAX_CHANGES` and `MAX_EDITS`. The commit's text step is the existing engine's.

### Limitations and unverified behaviour

- Neither workbench has a view for interrupted changes. The person sees a notice at start, and the choices exist in the core API.
- Pending proposals have no bridge command or review panel. Agents in the product still build core proposals through the AI host; the submission path is for the extension and agent protocols to come.
- A deletion is never rolled back from disk.
- The rename and no-clobber guarantees differ by platform (no-clobber renames on Linux only; see the limitations page). Fault injection ran on Linux only.
- Extensions cannot submit proposals until they have grants (PF-013).

## PF-009: Capability registry

Commit `pf(009)`. Environment as in PF-001 (Linux virtual machine, Rust 1.97.0).

### What was built

- **Descriptor as contract data** (`ide-contracts`, `CapabilityDescriptor`): id and version, contract id, description, output, JSON Schema of the input, access class, cost hints, limits (`Budget`), origin, whether it is offered as a tool, and a context role with a priority.
- **The registry** (`crates/ide-core/src/capabilities.rs`). Entries in registration order with an index by id. Handlers are the same four kinds as commands; only native handlers run, the other three are refused at registration. Registration also refuses duplicates (naming both origins), bad ids, and inconsistent roles (a context source must be a query and not a tool; an entry that is not a tool must be a query; every entry declares an output bound and a time limit). It is a subsystem (ADR 0054) and marks `Registry{Capabilities}` when it changes.
- **Three views.** `tools()` is the whole tool list an agent sees; `context_sources()` is what context collection asks, in priority order; `list(filter)` and `Ide::call_capability` serve any caller with access.
- **The built-in table** (`capability_handlers.rs`): the 11 AI tools with the same ids, descriptions, schemas and limits; 5 shared read-only queries (`sorite.outline`, `sorite.workspace_symbols`, `sorite.vcs_status`, `sorite.vcs_diff`, `sorite.toolchain_snapshot`); the 11 context sources (`sorite.context.*`). Each handler is one function.
- **One call path.** An agent's call (`ToolSession::start_tool`) and a query (`Ide::call_capability`) both look the entry up, run the access check with the entry's class, apply the caller's limits, then call the handler. Results are cut to the entry's output bound and marked `[truncated]`. Calls have a deadline (the caller's or the entry's, whichever is sooner); cancelling the caller's token ends a call; a result for an older document revision or permission epoch is returned as `Stale`; unregistering an entry ends its calls as unavailable.
- **Per-caller limits** for background callers (agents and extensions): 4 calls in flight and 120 calls a minute by default, refused with a typed `Limit` error. The person is not limited.
- **User-first scans.** The scan pool has a second queue for background callers' scans. A worker takes from it only when none of the person's scans is waiting.
- **Counters** by origin and by caller: calls, denials, failures, time and bytes, bounded to 64 keys plus `other`, for the resource monitor (Phase 3 030).
- **`ide-ai` declares no tools.** `ToolDef` names its validator; `ToolInput` is the tool id, the validated arguments, a summary and the paths. The agent takes its tools from the host (`AiHost::ai_tools`) and filters them by the run's grants for each turn. Context collection asks only the sources the host registered.
- **Line endings.** Core test fixtures are checked out with LF on every system (`.gitattributes`), fixing the Windows failures another branch reported for `access-classes.txt` and `commands.txt`.

### Decisions

- **Context requests keep their typed form.** `ContextRequest` is the argument vocabulary the frontends already send; each variant names one registered source (`ContextRequest::source`). Collection asks only registered sources, in their registered priority. Generic arguments for sources contributed by extensions wait for a runtime or adapter (PF-014, PF-015).
- **Tool validators stay in `ide-ai`.** They are pure functions next to the typed inputs, and the host names one per tool. The list itself is only the registry.
- **A query cannot propose or act.** Proposal and privileged entries are refused as queries; they are reached only as agent tools, with their review or approval.
- **The tool list is filtered per turn.** The debugger snapshot is offered only while the run holds the debugger grant. Every call is still checked when made.
- **Workspace symbols share one slot with Quick Open.** A background query is refused while the person's own search is still arriving, and a search the person starts replaces it (the background call ends as stale).

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| No fixed tool list in `ide-ai` or `ide-core`; the list is the registry | `ToolRegistry::new` only; `generated_tool_specifications_are_unchanged` compares `Ide::ai_tools` with `tests/fixtures/tool-specs.json`, dumped from the code before this package |
| Migrated tools behave the same | `ai_tools`, `agent_scans`, `ai`, `search_scope`, `nested_trust`, `hardening_acceptance`, `multi_root` and the `ide-ai` suites pass. Two test edits: the inputs are built by the validator instead of enum variants, and one agent test now checks the grant-filtered list |
| Registered shared queries | `queries_answer_through_the_registry`; classes in `access-classes.txt` |
| Context collection iterates registered sources | `context_comes_from_registered_sources_only` |
| Access matrix per capability | `access_matrix_follows_the_registered_class` (3 callers × 3 folder states × every entry) and the reviewed `access-classes.txt` |
| Grants checked per call | `a_tool_unregistered_mid_run_is_refused_per_call`; per-call check in `start_registered` |
| Limits and flood (I-10) | `a_flood_from_a_background_caller_is_limited_and_the_person_is_not`; `the_persons_scans_run_before_queued_background_scans` (unit test of the scan queue) |
| Stale results dropped (I-9) | `a_late_result_for_an_older_revision_is_stale` |
| Cancellation and deadline | `cancelling_or_passing_the_deadline_ends_a_call_mid_way` |
| Bounded output with a marker | `an_oversized_result_is_cut_and_marked` |
| Synthetic second registrant, slow and oversized | The `acme.*` entries in `tests/capabilities.rs` |
| Registration rules | `registration_refuses_duplicates_bad_ids_foreign_handlers_and_bad_roles` |
| Counters | Asserted in the flood and oversized tests |
| Tool output framed as untrusted, existing redaction | Unchanged agent path (`frame_output`, `context::redact`); `output_is_framed_as_data` |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all`; `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core -p ide-ai -p ide-contracts --no-fail-fast` | 58 suites: 509 passed, 23 ignored, 1 failed: `session::missing_language_server_degrades_gracefully` (a notice count under load). It passed alone and in two more runs of its suite; it does not touch this package's code |
| `cargo clippy --all-targets -- -D warnings` in `session-host` and `src-tauri` | Clean |
| `cargo test` in `src-tauri` (Xvfb); `session-host` library tests | 25 suites, 93 tests pass; 9 pass |

### Measurements (B-6, B-7)

`cargo run --release -p ide-core --example capability_dispatch`, 20,000 calls a round, five rounds (min to max of the round medians and 95th percentiles), Linux virtual machine. Advisory only.

| Measure | p50 µs | p95 µs |
|---|---|---|
| Direct call: `known_tools` | 3.69 to 3.82 | 3.98 to 5.84 |
| Registry: `sorite.toolchain_snapshot` (validate, access check, limits, handler, bound, count, poll) | 5.84 to 5.88 | 6.99 to 9.19 |
| Lookup with 10, 1,000 and 10,000 entries | 0.06 | 0.06 |

The registry call adds about 2 µs over the direct call, which also includes formatting the text the direct call does not. Lookup does not grow with the number of entries. Registering 10,000 entries took 9.5 ms.

### Limitations and unverified behaviour

- Extension and adapter capabilities are not executed (no runtime); only native handlers are registered.
- The shared queries return text, like the tools. Typed result schemas for first-party callers are not built; features keep calling their `Ide` methods.
- Context size estimates exist for files and open documents only; collection does not use them yet (budget allocation across sources is PF-015).
- Calls are polled; there is no push of finished results to callers other than through `Ide::poll`.
- The per-caller limits are fixed defaults with a setter; there is no setting for them yet.
- Workspace symbols share one slot with Quick Open (see Decisions).

## PF-010: Presentation registry and declarative views

Commit `pf(010)`. Environment as in PF-001 (Linux virtual machine, Rust 1.97.0, Node 22).

### What was built

- **The registry** (`crates/ide-core/src/presentation.rs`, `Ide` field `presentation`, listed in `ide-fields.txt`). Views, activities, status items and settings sections as data. It holds no layout, focus or visibility. Shapes were agreed with the native frontend queue (NF-007, NF-011) before coding and are recorded in [Interfaces](../architecture/platform/interfaces.md#presentation-in-ide-core).
- **Built-ins with their current ids**: 13 views (same titles and default docks as the WebView's old list), 3 activities (primary and secondary side bars, panel) and 13 status items. `tests/fixtures/presentation.txt` is the oracle.
- **Order**: views and activities in registration order; status items by side, then ascending priority, then id, so every frontend lays them out alike.
- **Registration rules**: one id namespace across kinds; contributions are namespaced by their extension (`publisher.ext/name`); titles and tooltips are plain text of at most 256 characters; icons are names, never paths; commands and data sources must be registered (a data source must be a query); built-in content and isolated views are refused to contributors; at most 64 entries per origin; `RESERVED_IDS` (trust, sharing, AI approval, attribution) cannot be contributed. Only the owning origin removes an entry; built-ins stay. A removed id can come back only from its owner.
- **Invalidations**: registering or removing marks `Registry{Presentation}`; removing also marks `Presentation`, so shown declarative data is pulled again.
- **Declarative data**: typed cells (text, number, badge, icon, path, timestamp), row actions as registered command ids with arguments, paging by cursor, `truncated`, and the origin as attribution. The core bounds every page with public limits (256 KiB, 500 rows, depth 8, 8 cells, 4 actions, 256 characters), removes control characters, replaces unknown icons and drops actions naming unregistered commands. `Ide::request_view_data` calls the view's query through the capability registry as the person; `Ide::view_data` answers `Pending`, `Ready(page)` or `Failed`.
- **Session host**: commands `presentation`, `view_data_request`, `view_data`, `view_data_release`; events `presentationChanged` and `viewDataChanged {view, stale}`. A pending answer is picked up in the owner's turn and announced, so the page draws a pending state without polling. A view's `refresh_on` kinds and `Presentation` mark shown data stale. Capability `presentation` in `hello`.
- **WebView** (fix-level, under the feature freeze): `dock.ts` takes its list from the core (`setViews`), keeping the built-in list only until the host answers or for a host without `presentation`. Built-in views keep their renderers and availability checks; a contributed tree view is drawn by `DeclarativeView.tsx` (WAI-ARIA tree: arrows, Home, End, Enter; `aria-level`, `aria-setsize`, `aria-posinset`, `aria-expanded`; accessible names from label and cells; roving focus), text only, with "From" and the origin, and a truncation note.
- **egui**: the View menu lists the core's views and toggles those egui draws as panels (problems, tasks, debug, terminal, search, AI). It does not draw contributed views (fallback frontend, ADR 0029).
- **`DocumentClosed`** (request from the native frontend thread): `Ide::close_document` now marks it; every close goes through it (the person, deleted files, removed roots, transactions).
- **`validate::page`** in `ide-ai`: a validator for paged queries (an optional cursor of 1 to 256 characters).

### Decisions

- **Two invalidations, two meanings.** `Registry{Presentation}` says the list changed; `Presentation` says shown declarative data is stale. Removal marks both.
- **Ids are never reused by another origin**, so a frontend can tell a removal from a rename (native frontend request).
- **Docks stay Left, Right, Bottom.** Floating and other places belong to the workbench model.
- **Built-in availability stays in each frontend.** The core's `when` conditions are coarse (folder open, capability); the frontends keep their finer checks for built-in views and use the conditions for contributed ones.
- **Row action arguments are carried but not yet passed.** `execute_command` takes no arguments today, so the page runs the action's command without them.
- **Output channels and toolchain changes get no invalidation here.** The native frontend asked for both; new variants are a contract version change, so they move to PF-011 with the toolchain reporter already listed there.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Every existing view, activity and status item registered with its current id | `built_in_views_and_status_items_are_unchanged` (oracle `presentation.txt`); `the_page_reads_the_core_list` (host) |
| Both frontends build their view lists from the core | `dock.ts` `setViews` on `presentation` and `presentationChanged`; Vitest `view list` tests; egui View menu iterates `Ide::presentation().views()` |
| Registration, removal and invalidation | `registration_and_removal_mark_invalidations_and_never_reuse_ids`; host test `a_contributed_tree_arrives_at_once_or_later_and_its_removal_is_announced` |
| Stable order | `status_items_have_one_stable_order` |
| Declarative model: bounded rows and depth, paging, typed cells, actions, no markup | `a_declarative_tree_is_lazy_paged_bounded_and_attributed`, `hostile_view_data_is_contained` |
| Hostile registrant: oversized data, markup, unknown commands, reserved ids, flood | `a_hostile_registrant_is_refused`, `hostile_view_data_is_contained` |
| Text rendered as text with attribution | Vitest `draws contributor markup as text`, `shows the origin and a pending state`; host test checks `<b>` arrives as text |
| One kind end to end with keyboard and accessible names | Vitest `tree model` and `rendering`; browser audit (below) |
| Lazy activation | `a_declarative_tree_is_lazy_paged_bounded_and_attributed` (no call until asked), `many_contributions_cost_nothing_while_hidden` |
| Synthetic second registrant | `acme.*` entries in `tests/presentation.rs` (core) and `tests/presentation.rs` (app) |
| Safety-critical chrome not contributable | `RESERVED_IDS`; trust status item refused in `a_hostile_registrant_is_refused` |
| `DocumentClosed` marked | `files::every_close_marks_document_closed` |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all`; `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core -p ide-ai -p ide-contracts --no-fail-fast` | 59 suites: 518 passed, 0 failed, 23 ignored |
| `cargo clippy --all-targets -- -D warnings` in `session-host` and `src-tauri` | Clean |
| `session-host` library tests | 9 pass |
| `src-tauri`: `cargo test --lib`, then each `--test` target in turn (Xvfb; run one by one because the disk filled during a full build) | 24 suites: 95 passed, 0 failed, 3 ignored |
| `UPDATE_CONTRACT=1 cargo test contract` then `cargo test contract` | Contract regenerated, digest test passes |
| `npx tsc --noEmit`; `npx vitest run` | Clean; 33 files, 1431 tests pass |
| `node scripts/a11y-browser.mjs` (Chromium, Playwright) | The contributed tree view (opened, then expanded with the keyboard) audits with 0 problems, as do the explorer, search, debug, AI and palette views. The harness had fallen behind the host (layout and workspace fields since tasks 002 and 011); fixed here. Its last step, the Extensions dialog opened from the palette, still times out; it is not in CI and is unrelated to this package |
| `npm run build` in `docs` | Succeeds (one existing CSS minimizer warning) |

### Measurements (B-3, B-4)

`cargo run --release -p ide-core --example presentation_memory`, Linux virtual machine. Advisory only. Registry heap is counted from capacities (allocator overhead not included); the resident-set delta is page-granular.

| Contributions | Registry bytes | Added | Per contribution | RSS delta KiB | Capability calls |
|---|---|---|---|---|---|
| 0 | 10,950 | 0 | 0 | 0 | 0 |
| 10 | 15,370 | 4,420 | 442 | 4 | 0 |
| 100 | 56,392 | 45,442 | 454 | 44 | 0 |

Hidden contributions cost their descriptors only (about 450 bytes each) and start no work.

### Limitations and unverified behaviour

- Only the tree kind is drawn, and only by the WebView. Table, list, form, text and Markdown are specified; NF-022 and P4-035 draw them. egui draws no contributed views.
- No manifest field registers views yet; only in-process registrants (tests) can. Isolated views stay refused.
- Row action arguments are not passed to commands (see Decisions). Settings sections are registered but no frontend reads them yet.
- Status items with query text are registered and listed, but neither frontend draws contributed status items yet; built-in items keep their renderers.
- The browser audit's Extensions dialog step fails (see Checks run). The real-app AT-SPI check (`a11y_tree_check.py`) was not run locally for this package; it runs in extended CI.
- Native frontend requests moved to PF-011: invalidations for toolchain discovery and installs, and for output channels.

## Stage B checkpoint (2026-12-11)

The owner approved Stage B (PF-004 to PF-010) subject to green extended CI and the requirements recorded in [Phase 3A](./phase-3a.md#stage-b-checkpoint-2026-12-11) and ADRs 0050 to 0058.

### Contributed views and their contributor's grants

The owner asked to verify that contributed views cannot use the person's permissions beyond their contributor's grants. They could: PF-010 asked for a declarative view's data as the person. Fixed in `pf(fix)` after the checkpoint:

- `Ide::request_view_data` runs the view's query as its contributor (`presentation::contributor_caller`): the person for Sorite's own views, the extension for an extension's, the adapter's extension for an adapter's.
- Extensions hold no grants yet, so every extension view's query is refused, whether it names the extension's own query or one of Sorite's. The same query in a first-party view is answered, so the refusal is the contributor's.
- Evidence: `a_contributed_view_gets_only_its_contributors_grants` (core; fails when the call is made as the person), and the host test `a_contributed_tree_arrives_at_once_or_later_and_its_removal_is_announced`, which checks the refusal through the session host.
- Row actions are not affected: they run a registered command only when the person picks it.

### Extended CI

Run 48573384025 on `96fe0ae`: every job passed except the macOS Rust job, which GitHub never assigned a runner (twice, capacity). Dev builds came from push run 48567536155 for Linux, Windows and Apple silicon; the Intel macOS build was cancelled the same way. Re-run on the commit that follows this section; result recorded below.


## PF-011: Provider header, supervised services and execution targets

Commits `ba493dc`, `3603ee7` and the close-out `pf(011)`; CI fix `85642e3`. Environment as in PF-001. The native frontend thread asked for the toolchain and output-channel invalidations here (its temporary adapters go once it merges `3603ee7`); the API was agreed with it before coding.

### What was built

- **Supervision policy** (`crates/ide-process/src/supervision.rs`): `ServicePolicy` (crash budget, restart backoff and its cap, the run length that earns a fresh budget), `Supervision` (started, stopped with `Crash`, `LaunchFailure` or `LostSync`, restart due, suspend and resume) and `Decision`. Language servers use `LANGUAGE_SERVER` (3 restarts, 2 s × n up to 60 s, 2 minutes resets); the manager's own counters and constants are gone. Debug adapters use `DEBUG_ADAPTER` (no restart: a crash ends the session).
- **Execution targets**: `ProcessSpec.target`, `ServiceKey.target`, `LaunchSpec.target`. Only `Local` launches; another target is refused with `SpawnError::Target`. `ide_process::emulate_target_locally` lets the PF-006A test target run its wrapped services here. A target's disconnection suspends its language servers (state Failed, "its target disconnected", no restart while away) and ends a debug session on it; reconnection starts the servers again.
- **Environment allowlist**: `VIRTUAL_ENV`, `CONDA_PREFIX`, `JAVA_HOME`, `GOPATH` and `GOROOT` left the generic list in `ide-process`. Pyright declares the first two (`ServerConfig::inheriting`); Git hooks keep them through the VCS crate's own list.
- **Provider headers**: `ProviderHeader::admit` and `ContractError::Version` in `ide-contracts`. Language providers (`LanguageProvider::contract`, `ProviderRegistry::headers`), version control (`Refusal.error`) and toolchain probe sets (`probe_header`, refused sets are logged and skipped) all admit through it. `Ide::provider_headers` merges them.
- **Output channels and invalidations** (`crates/ide-core/src/output.rs`, a subsystem in the `Ide` field `output`): see [shared contracts](../architecture/platform/shared-contracts.md#10-error-handling-and-observability). Invalidation vocabulary 1.1 adds `Toolchains`, `Output { channel }` and `Registry { OutputChannels }`. `ide-process` now keeps a stderr line count so a reader can take only new lines (`ProcessHandle::stderr_since`).

### Decisions

- **Older providers are admitted.** `admit` refuses only a newer version or another contract, as the VCS registry (ADR 0034) and language contributions already did.
- **An output entry is one message.** A multi-line notice (a settings parse error with context) stays one entry with one level and time; its text may hold newlines. Agreed with the native frontend thread.
- **Stderr is collected on each poll**, from the bounded tail; a line that left the tail before a poll is skipped, never buffered without bound.
- **Debug adapter output is not a channel yet.** It was optional in the request.

### Places that still assume a local target

| Place | What happens today |
|---|---|
| Tasks (`ide-core/src/tasks.rs`), project requirement checks | `ProcessSpec` with the default `Local` target |
| Terminals (`ide-terminal`) | A local pseudo-terminal; no launch specification carries a target |
| Git commands (`ide-vcs/src/git/command.rs`) | Default `Local` |
| Toolchain probes and environment import (`ide-toolchains` host) | Default `Local`; probe headers say `Local` |
| Managed toolchain installs, schema downloads | Local files and the local network |
| Debug sessions | Target taken from the adapter's working folder (`Ide::target_of`) |
| Test target | Registered with `emulate_target_locally`, so its services run here |
| Search in files | Walks every root locally (PF-006A table) |

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| One policy, two service kinds, behaviour unchanged | Unit tests `crashes_back_off_then_give_up`, `a_stable_run_earns_a_fresh_budget`, `launch_failures_and_unneeded_services_are_not_restarted`, `backoff_is_capped`, `a_disconnected_target_suspends_restarts_until_it_returns`; the existing `ide-languages` lifecycle suites and `ide-debug` sessions pass unchanged, plus the policy asserts in `broken_adapters_fail_the_session_with_a_reason` |
| Target in launch specs and service keys; only `Local` runs | `only_the_local_target_launches` (`ide-process`); `language_servers_follow_their_target_without_restart_loops` asserts the key's target |
| Disconnected: unavailable, no restart loop; back after reconnect | `language_servers_follow_their_target_without_restart_loops` (no spawn across 30 s steps of fake time while away; one spawn after reconnection); `broken_adapters_fail_the_session_with_a_reason` (debug session ends, adapter gone) |
| Headers on every registry; typed refusal; merged list | `admission` (`ide-contracts`), `registrations_carry_headers_and_unsupported_versions_are_refused` (`ide-languages`), `a_newer_contract_is_refused_and_a_provider_can_be_turned_off` (`ide-vcs`), `every_provider_family_has_headers` (`ide-core`) |
| Ecosystem prefixes leave `ide-process` | `output.rs` `ALLOWED`; Pyright's `inheriting` list; Git `HOOK_TOOLCHAIN_PREFIXES` |
| Output bounded and redacted | `channels_stay_bounded_and_report_gaps`, `the_least_recent_channel_goes_but_never_notices`; stderr lines are the redacted tail of `ide-process` |
| Toolchain and output invalidations | `notices_are_kept_in_their_channel`, `language_server_logs_and_stderr_are_kept`, `toolchain_discovery_marks_toolchains` |
| A workspace file cannot select or add a target | Unchanged from PF-006A: `attach_target` is crate-private; no setting or manifest names a target |
| No synchronous workspace service call reachable from a frontend | Language, debug and toolchain calls are request and poll. The only blocking owner call in the WebView host is the bounded shutdown at exit (`app.rs`) |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all`; `cargo clippy --workspace --all-targets --locked -- -D warnings` | Clean |
| `cargo test -p ide-process -p ide-contracts -p ide-vcs -p ide-languages -p ide-debug` | All passed |
| `cargo test -p ide-core` per test target (`targets`, `output`, `contracts`, `languages`, `semantics`, `debugger`, `session`, `subsystems`, `toolchains`, `tool_discovery`, `lazy_start`, `async_core`, `vcs`) and `--lib` | All passed |
| `cargo test --locked` in `session-host` | 9 passed |
| `python3 -m unittest` in `tools/ci` | 29 passed |

### Measurements

`cargo run --release -p ide-core --features testing --example target_latency` (as in PF-006A), three runs on the PF-001 virtual machine after this package. Advisory only.

| Budget | Layer | Workload | p50 | p95 | Max |
|---|---|---|---|---|---|
| B-1 | Core document | No injected latency | 0.004 ms | 0.014 to 0.015 ms | 0.035 to 0.100 ms |
| B-1 | Core document | 200 ms injected latency | 0.003 ms | 0.004 ms | 0.022 to 0.154 ms |

Typing still does not wait on the target. The workload has no language server, so it does not exercise the supervision path; the service tests above do.

### Limitations and unverified behaviour

- No transport, agent or remote feature exists; only the synthetic target is non-local, and it runs its services here.
- Stderr reaches a channel on the next poll; a server that writes more than its tail (40 lines) between two polls loses the oldest of them from the channel (they stay out of memory by design).
- Debug adapter output has no channel.
- A frontend cannot append its own messages to `notices` (noted by the native frontend thread, which keeps its own bounded channel for now). Backlog candidate, not required by this package.
- The extended tier on three operating systems ran on the close-out commit: see the PF-012 section.

## PF-012: One outbound client and one redaction module

Commit `pf(012)`. Environment as in PF-001.

**PF-011 extended CI:** run 48681988055 on `674518f`: Plan, Rust on Linux, Windows and macOS, the WebView candidate on Linux and macOS, real toolchains, both .NET opt-in jobs, licences and documentation passed; the Windows WebView job was still running when this section was written.

### What was built

- **`ide_process::redaction`**: one rule set (private key blocks, URL user information except a password-less `git@`, `Authorization` values, bearer tokens, known token formats, values assigned to secret-named keys including typed declarations, code kept). `redact(text, Profile)` returns the text and the count; the profile (`Log`, `UserInterface`, `ModelContext`) picks only the marker. `ide_process::redact` (one log line) and `ide_ai::context::redact` (model context) now call it; their own rules are deleted. `scrub_value` masks one known value.
- **`ide_process::outbound`** (feature `outbound`, the only user of `ureq`): `Request` (purpose, caller, method, URL, headers, time limits, loopback HTTP and private-address options), `prepare` (policy), `Call::send`, `Canceller`, `Response` and a counting `BodyReader`, `Request::redirected`, `check_destination`, `is_private`, `join`, and the bounded log (`log`, `log_since`, 256 entries).
- **Clients moved**: AI adapters and the model catalogue (`ide-ai/src/http.rs`, `anthropic.rs`, `openai.rs`, `catalog.rs`), schema downloads (`ide-schemas/src/fetch.rs`) and toolchain downloads (`ide-toolchains/src/install/fetch.rs`, `UreqFetcher` renamed `HttpFetcher`). Endpoints, headers, limits and redirect rules are unchanged; `ureq` left those crates' manifests.
- **Visible in diagnostics**: the core copies each request to the output channel `network` (`OutputKind::Network`), so any frontend's Output view lists them.
- **Bans**: both `deny.toml` files refuse `reqwest`, `hyper`, `hyper-util`, `isahc`, `attohttpc`, `minreq`, `curl` and `surf`, allowing Tauri's own `reqwest` (and its `hyper`) only as Tauri's dependencies.

### Decisions

- **The client lives in `ide-process`**, behind a feature, not in a new crate: every crate that makes requests already depends on it (or could without a cycle), and crates that make none do not compile `ureq`.
- **Redirects stay manual.** The module never follows one; a caller that does builds the next request with `redirected`, which keeps the policy and drops credential headers on a host change. AI calls follow none, schema downloads re-check each target, toolchain downloads stay on the catalogue host.
- **Who may call is decided before `prepare`.** The module cannot see the core's access state; the core's entry points check the caller (PF-005: `download_schema_as`, the managed-toolchain commands, the AI host's sharing permission) and take destinations from consented configuration. An agent or extension has no request API.
- **`Secret::scrub` and the `Secret` display keep `<redacted>`.** They mask the session's own key value, not a pattern; changing the marker would change visible AI error text.
- **Merged rules differ from the old ones only by masking more**: quoted values in logs keep their quotes (`token="[redacted]"`), and a field declared as `token: Token` is masked in model context.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Three clients on one module, behaviour unchanged | `ide-ai` suites (`transport`, `adapters`, `service`, `agent`, `context`), `ide-schemas` fetch tests, `ide-toolchains` installer tests, all unchanged and passing; the real managed install (`managed_toolchains -- --ignored`) downloaded Node 26.15.0 and .NET SDK 10.0.405 over HTTPS through the module |
| HTTPS only unless a configured local endpoint | `destination_policy` (unit), `plain_http_needs_a_loopback_host_and_permission` |
| No cross-host redirect carrying credentials | `redirects_resolve_and_drop_credentials_across_hosts` (unit), `a_redirect_to_another_host_carries_no_credentials` (server sees no `Authorization` or `x-api-key` on the second host, no cookies) |
| Size and time limits | `a_stalled_body_times_out`, `an_oversized_body_is_cut_by_the_reader_limit`, the callers' own limit tests (`oversized_non_json_and_redirects_to_refused_places_fail`, AI stream bounds) |
| Invalid certificate | `tls_to_a_server_without_a_valid_certificate_fails` (TLS to a non-TLS loopback server fails, no fallback) |
| No ambient credentials; userinfo never logged | `requests_are_logged_without_bodies_or_credentials`; URLs with credentials are refused before sending |
| Per-session outbound log, visible | `requests_are_logged_without_bodies_or_credentials`, `outbound_requests_are_listed_in_the_network_channel` |
| No bypass | `no_request_bypasses_the_module` (scans `crates`, both WebView crates and `tools` for client use or a client dependency); `cargo deny check bans` passes for all three workspaces |
| Merged redaction a superset; idempotent | `log_suite` and `model_context_suite` are the two old suites verbatim; `the_merged_set_covers_both`; `redaction_is_idempotent` (2,000 generated texts, two profiles) |
| Redaction at the boundaries | Process output (`drain_lines`), task output, version control errors (`ide_process::redact`), model context (`ide_ai::context::redact`), the outbound log's outcome text |
| Limits of redaction stated | [Security model](../architecture/platform/security-model.md#data-exfiltration) warning |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all`; `cargo clippy --workspace --all-targets --locked -- -D warnings` | Clean |
| `cargo test -p ide-process -p ide-ai -p ide-schemas -p ide-toolchains -p ide-vcs -p ide-debug -p ide-languages` | All passed |
| `cargo test -p ide-core` targets `ai`, `ai_privacy`, `ai_tools`, `supporting_files`, `managed_toolchains`, `toolchains`, `tasks`, `output`, `vcs_ops`, `session`, and `--lib` | All passed |
| `cargo test -p ide-core --test managed_toolchains -- --ignored` | Passed (real downloads, 4.7 s and 14.2 s) |
| `cargo test --locked` in `session-host`; `cargo check --locked` in `src-tauri` | Passed |
| `cargo deny check bans` for the root, `src-tauri` and `session-host` | `bans ok` (duplicate-version warnings only) |
| `python3 -m unittest` in `tools/ci` | Passed |

### Measurements

None taken. Redaction is one pass per rule over each line and runs only at the boundaries listed; it is not on the typing path. No benchmark was run for this package.

### Limitations and unverified behaviour

- Redaction is pattern-based (see the warning in the security model). A private key read one line at a time is masked only on its `BEGIN` line.
- The invalid-certificate test uses a server that does not speak TLS; a self-signed certificate is not tested, because no certificate generator is a dependency.
- Proxy settings are read from the environment (`HTTPS_PROXY`, `NO_PROXY`), as before; a settings-file proxy does not exist.
- The outbound log is per process and keeps 256 entries; the `network` channel keeps what the output log keeps.

## PF-013: Manifest format 4

Commits `29bde8e` (code) and the `pf(013)` close-out. Environment as in PF-001.

**Earlier extended CI:** run 48681988055 on `674518f` (PF-011) finished green, including the Windows WebView job that was still running when the PF-012 section was written. No extended run has covered PF-012 yet; one is dispatched after this package.

### What was built

- **Format 4** (`ide-extensions/src/manifest.rs`): `[host]` with the host API range and `runs_on`, `requires` with version ranges, `conflicts`, `permissions` with a reason each, `activation` events, `[limits]` (capped by the host's own), and richer settings (scopes, enumerations with labels, bounded lists). `check` returns the model and every problem with its key path; `diagnostics::validate` adds line and column from `toml_edit` spans. Size, nesting (16), count and string bounds are checked before the model is built.
- **Older formats** (1 to 3) are upgraded in memory to the format 4 model with no permissions and start-up activation, so declarative behaviour is unchanged. Format 4 fields in an older file, and `engine` in a format 4 file, are errors.
- **Lifecycle** (`lifecycle.rs`): Installed, Resolved, Inactive, Activating, Active, Deactivating, Failed, Disabled, with typed transitions and routes. Only Active extensions contribute decorations and capabilities; descriptors (commands, settings, languages) are listed while Inactive.
- **Resolution** in the registry: disabled, Incompatible host API, permissions not granted (NeedsConsent), `conflicts` (the declaring extension gives way), cycles, depth limit 8, missing, inactive or out-of-range requirements to a fixed point. Activating an extension activates its requirements.
- **Activation events** (`activation.rs`): `onStartup`, `onLanguage`, `onCommand`, `onView`, `onWorkspaceContains` (a bounded name check, depth 4, never a scan). Every contributed language and command adds its implicit event. The core fires them on document open, command dispatch, view data requests and root changes.
- **Identity** (`install.rs`): an `InstallId` (installation key plus declared id) is the caller identity in `ide-contracts`; the key is bound to the folder, so a folder cannot take over another installation's grants by declaring its id. Provenance is BuiltIn or Folder (location and SHA-256 of the manifest; signer empty until signing is approved). Records are kept in `<config>/extensions/installs.toml`.
- **Grants**: per installation and workspace in `<config>/extensions/grants.toml` (never in the workspace), consented only through the native prompt (`grant_extension` needs a one-use user confirmation; `grant_extension_as` refuses any caller but the user). An update keeps grants only for permissions it still declares unchanged. `Ide::check` allows an extension caller only for classes its granted permissions map to; everything else is denied with "the extension holds no grant for this in this workspace".
- **Renamed ids**: built-in extension, provider and AI tool ids moved from `axiom.*` to `sorite.*` (`aliases.rs`). Old ids in settings, disabled lists, themes and commands resolve with one warning each. `sorite.*` is reserved for built-ins: a user folder declaring it is Invalid.
- **Frontends**: the WebView's Extensions dialog shows NeedsConsent and Conflict with reasons; enabling an extension that needs permissions opens the native consent prompt (src-tauri) listing each permission and its reason. egui lists the states and points to the WebView for consent (no new egui UI).
- **Schema**: `sorite-extension.json` covers formats 1 to 4 with format-dependent requirements; all bundled and corpus manifests validate.
- **Bundled manifests** are format 4, declare `onStartup` (they are data only) and `[host] api = "^0.1"`.

### Decisions

- **Old manifests are upgraded, not rejected.** The corpus (eight format 1 and 2 manifests and a format 3 file) is kept in `tests/corpus` and must keep loading.
- **Contributions of inactive extensions are listed but not applied.** Command palette entries and settings stay visible (they activate the extension when used); decorations and capabilities are applied only while Active.
- **Consent is a frontend native prompt, not a core dialog.** The core holds the rule (user only, one-use confirmation); the frontend that has native dialogs (src-tauri) asks. The egui fallback does not grow a consent UI (WebView feature freeze and ADR 0029 split).
- **Adapters, views in manifests, and `onContract`, `onDebug` and `onTask`** are left as unknown fields or refused events until PF-014, P4-035 and a runtime decision; nothing loads with weaker meaning.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Parse and validate format 4 with bounds; format 3 upgraded | `format_4_fields_parse_and_are_refused_in_older_formats`, `bad_format_4_entries_are_refused`, `every_existing_manifest_still_loads`, manifest unit tests |
| Diagnostics with positions | `diagnostics` unit tests (key path, line and column for each problem) |
| Resolution matrix (missing, cycle, range, duplicate, conflict) | `resolution_matrix` |
| Activation events; deactivation leaves nothing behind | `activation_events_and_deactivation_leave_nothing_behind`, `activation_events_register_behaviour_and_disabling_removes_everything` (core) |
| Consent per installation and workspace, native only | `consent_is_per_installation_and_workspace`, `consent_comes_only_from_the_native_prompt_and_is_per_workspace` (core), access table regenerated |
| Updates and grants | `updates_keep_grants_only_for_unchanged_permissions` |
| Identity is the installation | `identity_is_the_installation_not_the_declared_name`, `a_file_on_disk_cannot_claim_a_built_in`, `a_folder_cannot_claim_a_built_in` (core) |
| Renamed ids keep saved settings | `settings_written_before_the_rename_keep_working` (core), alias unit tests |
| Richer settings | `richer_settings_generate_a_view` |
| Untrusted input fuzzed | `short_campaign` (3,000 mutations, fast tier); `long_campaign` in the scheduled extended tier (500,000 mutations, new seed per run). Locally: 30,000 (seed 42) in 3.3 s and 500,000 (seed 7) in 53 s, no panic, no unbounded result |
| Inactive extensions cost B-4 at most; none activates at start-up unless declarative and declared | B-4 below; bundled manifests are the only `onStartup` users |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all`; `cargo clippy --workspace --all-targets -- -D warnings` (root, `session-host`, `src-tauri`, egui app) | Clean |
| `cargo test -p ide-extensions` | 28 unit, 11 registry, fuzz short campaign: passed |
| `cargo test -p ide-contracts -p ide-ai -p ide-schemas -p ide-languages -p ide-language-api` and every `ide-lang-*` crate | Passed |
| `cargo test -p ide-core`, every test target run separately, and `--lib` | All passed |
| `cargo test` in `session-host`; every `src-tauri` test target and `--lib` | Passed |
| `UPDATE_CONTRACT=1 cargo test --lib contract`, then `cargo test --lib contract` in `src-tauri` | Contract regenerated; digest test passes |
| `npx tsc --noEmit`; `npx vitest run` | Clean; 33 files, 1431 tests |
| `cargo deny check` (root) | advisories, bans, licences, sources ok |

### Measurements (B-4)

`axiom-perf --extensions N` now writes format 4 synthetic extensions (one command and one decoration each) that activate only on their own command, so all stay inactive. Release build, three fresh processes per count, whole-tree PSS after opening an empty folder. Advisory only.

| Installed (inactive) | PSS, median (spread) | Active |
|---|---|---|
| 0 | 14.26 MiB (14.16 to 14.30) | 0 |
| 10 | 14.36 MiB (14.30 to 14.39) | 0 |
| 100 | 14.56 MiB (14.54 to 14.62) | 0 |

About 3 KiB per installed inactive extension (0.30 MiB for 100), against about 8 KiB per active format 1 extension at PF-001. The absolute baseline is higher than PF-001's 11.5 MiB because of the work merged since (Stage B registries and 014 to 017); this table compares counts, not commits.

### Limitations and unverified behaviour

- Provenance digests cover the manifest file only; whole-package hashes come with the package format (P4-035). Signer stays empty until signing is approved.
- No uninstall action yet: removing a folder leaves its install record, which is reused if the folder returns. Records are bounded (512) and grants (2,048).
- `onWorkspaceContains` checks names to depth 4 when roots change; files created later inside an open root do not fire it until the next root change.
- The consent prompt exists only in the WebView frontend; egui shows the state and a pointer to it.
- Declared limits are stored and capped but enforce nothing yet: nothing runs extension code.
- The native consent dialog was not exercised in a real desktop session here; the core rule it relies on is tested.

## PF-014: Declared protocol adapters

Commit `pf(014)`. Environment as in PF-001.

**Earlier extended CI:** run 48693215100 on `5a9d7f1` (PF-012, PF-013 and the merged unified UI plan): every job passed except the Windows WebView development build, still running when this section was written.

### What was built

- **Manifest** (`ide-extensions/src/adapters.rs`): `[[contributes.adapters]]` in format 4 with `kind` (`language-server` or `debug-adapter`), the languages it serves (only ones the same extension contributes), a **tool name**, an argument list, `initialization_options` (language servers) and `adapter_type` plus a `launch` table (debug adapters). Validation refuses paths, unknown variables, NUL, more than 32 arguments or 512 bytes each, options over 16 KiB, a missing permission, a second adapter of one kind for a language, and adapters in older formats. New permissions `process.languageServer` and `process.debugAdapter` (class Privileged, process).
- **Approvals** (`install.rs`): kept with the grant they belong to (`AdapterApproval`: adapter, resolved path, identity, launch digest), so withdrawing a grant withdraws them.
- **Program identity** (`ide-process/src/identity.rs`): SHA-256 of programs up to 4 MiB, else size and modification time, in a text form that says which.
- **Providers** (`ide-languages/src/provider/declared.rs`): a declared adapter is a `LanguageProvider` with `Origin::Extension` registered in the same `ProviderRegistry` (new `origin()` trait method with a built-in default, `remove_declared`, `is_declared`). Language servers give a `ServerConfig` with the tool name; debug adapters discover one project per folder holding files of the language and plan single-file launches from the `launch` table.
- **Server launch** (`ide-language-api`, `lsp/manager.rs`): `ServerConfig` gains `initialization_options` (sent in `initialize`) and `approved`; the manager refuses to start or automatically restart a server whose program no longer has the approved identity.
- **Host** (`ide-core/src/declared_adapters.rs`): registers the active extensions' adapters on every rebuild; resolves the tool through the user's override, else the launch `PATH`; refuses programs inside open roots or the extension's folder; checks the grant and compares path, identity and launch digest with the approval before every start (`launch_config` for language servers, used by attach, retry and reconfigure; `approve_declared_plan` for `debug_program` and `debug_artifact`). A difference withdraws the grant and says what changed. `set_tool_override` accepts tools that installed adapters declare.
- **Consent**: `Ide::extension_adapters` lists what each adapter would start; the confirmation key includes those programs, identities and launch digests. The session host's native prompt lists them ("runs with your full privileges and is not sandboxed") and returns the key; `grant_extension` grants only if the key still matches what the prompt showed.
- **Labels**: `LanguageStatus.third_party` and the wire field `thirdParty`; the WebView status bar appends "(third-party)" (a label, no new UI). Diagnostic sources gain "(third-party, from the extension's name)".
- **Activation**: after extensions change, open documents' languages fire `onLanguage`, so a language that became available for an already open document wakes its extension (the PF-013 core test was updated for this).
- **Schema**: `sorite-extension.json` covers adapters and the two permissions.

### Decisions

- **Approval belongs to the grant.** Recording it with the per-workspace grant reuses PF-013's consent path: a change revokes the grant, the extension shows "needs consent", and turning it on shows the new program in the native prompt.
- **Identity form.** Hashing every start of a large server (a 50 MB binary) on the owner thread is too costly, so programs over 4 MiB are identified by size and modification time; the record says which. A same-size rewrite that restores the modification time defeats that form (stated below).
- **Adapters serve only their own extension's languages.** This gives built-in precedence without a special case: a user extension cannot register a built-in language id, and a capability binding to a compiled-in provider wins over an adapter for the same role.
- **The compatibility matrix row type** is a fixed section of the matrix page ("Unverified by Sorite"), not a per-language data file, because it describes every language an adapter may serve.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Executable only through the toolchain service; never from the package or workspace | `programs_in_the_workspace_or_the_extension_and_missing_ones_are_refused`; manifest: `declared_adapters_are_data_and_refuse_anything_else` (path tool refused); schema negative in `broken_files_get_real_problems` |
| Structured arguments, literal, bounded variables | `options_are_sent_as_data_and_arguments_as_written` (program receives `$(touch pwned)`, `a;b|c && d`, nothing created); `a_declared_language_server_runs_after_consent_with_its_program_shown`; unknown variable, NUL and size cases in the manifest test |
| Explicit consent and workspace trust | `a_declared_language_server_runs_after_consent_with_its_program_shown` (nothing before consent), `a_restricted_workspace_starts_nothing` |
| Prompt discloses program, arguments, privileges | `AdapterDisclosure::text` checked in the first core test; the session host prompt lists every adapter and carries the key |
| Reauthorisation on material change | `any_change_to_the_approved_program_or_launch_asks_again` (program replaced, tool resolving elsewhere, arguments changed, permission added); `a_replaced_program_is_not_restarted_after_a_crash` (restart path); `a_declared_debug_adapter_debugs_a_file_after_consent` (replaced adapter refused) |
| Third-party labels | Core test checks the diagnostic source and `language_status().third_party`; Vitest `labels a server an extension declared as third-party` |
| Same registry and header, `Origin::Extension`, supervised policy | `declared` unit tests; `provider_headers()` checked after disabling; crash, restart cap, idle stop in `crash_loops_stop_at_the_restart_limit_and_idle_servers_stop` |
| Hostile server suite reused | `a_hostile_declared_server_is_cut_off_like_any_other` (oversized, bad JSON, truncated frames) |
| Built-in providers unchanged and first | Manifest test refuses an adapter for `rust`; the existing language suites pass unchanged |
| Reference extension with fake server and adapter | The manifest in `crates/ide-core/tests/declared_adapters.rs` (fake LSP and fake DAP installed as user tools) |
| Negative cases typed | `AdapterRefusal` (not declared, not granted, not found, inside workspace, inside package, changed); manifest problems with key paths |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings` (root, `session-host`, `src-tauri`, egui app) | Clean |
| `cargo test -p ide-extensions -p ide-process -p ide-languages -p ide-language-api -p ide-schemas -p ide-contracts` | Passed (new: `declared_lsp` 4, `declared` unit 2, identity unit 2, adapters unit 2, registry 12) |
| `cargo test -p ide-core`, each test target separately, and `--lib` | All passed (new: `declared_adapters` 5; `extensions` updated as described) |
| `cargo test` in `session-host`; `src-tauri` targets `extensions`, `language`, `presentation`, `capabilities` and `--lib` (contract regenerated) | Passed |
| `npx tsc --noEmit`; `npx vitest run` | Clean; 1432 tests |
| `python3 tools/docs/language_matrix.py --check`; `python3 -m unittest` in `tools/ci` | ok |

### Measurements

None taken. Nothing runs at start-up: adapters register providers only for active extensions, and programs start on a document or debug request. Identity hashing costs one read of programs up to 4 MiB per start; larger programs cost one `stat`.

### Limitations and unverified behaviour

- No real third-party server or adapter was run; the mechanism is tested with the fake server and adapter installed as user tools. The matrix marks such languages unverified.
- The size-and-time identity for programs over 4 MiB does not detect a same-size replacement that restores the modification time. Between the final check and the spawn there is a short window in which the file could change.
- The debug adapter path is checked before each session; debug sessions do not restart automatically, so there is no restart path to re-check.
- The consent prompt exists in the WebView frontend's host only; egui shows "needs consent" and points there.
- A declared debug adapter only launches single files; attach and project build artifacts from declared adapters are not supported.
- Tested on Linux only here; Windows and macOS run in extended CI.

## PF-015: AI platform registries and the interoperability seam

Commits `pf(015)` (registries and run table, the core owns the session, the seam, close-out). Environment as in PF-001.

**Earlier extended CI:** run 48693215100 on `5a9d7f1` (PF-012, PF-013): all jobs passed, including the Windows WebView development build that was still running when PF-014 was written.

### What was built

- **Model providers** (`ide-ai/src/providers.rs`): `ModelProviderEntry` (kind, origin, validate, preview body, client, model listing) in a `ModelProviders` registry keyed by `ProviderKindId`. The four built-in kinds are entries wrapping the existing clients; their validation rules moved into the entries unchanged. `ProviderConfig.kind` names an entry, `ResolvedRoute` carries the entry's origin, and the service builds bodies, seals, clients and catalogs through the entry. Settings are unchanged.
- **Workflows** (`workflows.rs`): `Workflow` data (instruction, context recipe of `ContextNeed` items, answer kind, tool allow-list, task kind, origin) in a `Workflows` registry. The eleven commands are the built-in entries; `AiCommand` remains a typed handle for the wire and menus and reads everything from the entry. `Instruction::Workflow` replaces `Instruction::Command`. The session runs any registered workflow by id.
- **Agents** (`agents.rs`): `AgentDescriptor` with an `AgentDriver` (built in, or external through an adapter). Sorite's loop is the built-in entry; an external entry cannot use `sorite.` ids or the built-in driver, and its limits are capped at the built-in agent's.
- **Runs** (`run.rs`): one `Runs` table with typed states (queued, running, awaiting approval, awaiting tool, cancelled, failed, completed), a fixed transition table, final terminal states, per-run limits (turns, tool calls, bytes, wall time), at most eight runs in flight, bounded finished history and observers that receive bounded summaries. The session puts chat, workflow, edit, inline and agent runs in it: previews start in awaiting approval, model jobs map to their run, the built-in agent's own state machine is mirrored into its run.
- **The core owns the session** (`Ide` field `ai`, reason in `ide-fields.txt`): `Ide::poll` drives it, `next_wakeup` includes its deadlines, `Ide::ai` reads it, `Ide::with_ai` and `ai_mut` take intents (marking `Invalidation::Ai` when it changed), `Ide::take_ai_outputs` hands over notices and proposals (bounded at 64). Neither frontend holds or polls a session. Shutdown cancels model jobs and runs.
- **The seam** (`ide-ai/src/interop.rs`, `ide-core/src/ai_interop.rs`): data-only traits for an external tool source and an external agent; a model-provider adapter is a provider entry with origin External, registered with `AiSession::register_model_provider` (the service is rebuilt with it). External agents register as agents; the person starts a run; the host builds `Caller::Agent { run, provider: adapter id, model: "external" }` and its cancel token and deadline. Each turn takes at most 16 requests: tool calls become `call_capability` with that context, proposals go to `submit_proposal`, messages and the summary are bounded progress text. External tool calls run as a content query for the caller (the sharing permission), with bounded arguments; results are framed as attributed data that cannot close their own frame; cancelled calls are stopped and late results dropped.

### Decisions

- **Ownership through lending, not forwarding.** The session acts through the core's checked interfaces (capabilities, proposals, the access check), so `Ide::with_ai` lends it the whole core for one intent. This is one `Ide` field with a reason rather than a `Cx` subsystem, because a `Cx` cannot reach those interfaces; frontends went from 122 call sites on their own session to the same calls through `Ide`.
- **`AiCommand` stays as a handle.** The WebView is feature-frozen and its wire names the eleven commands; the enum now only maps to workflow ids.
- **External runs use the capability registry as their only tool surface.** An external agent never gets Sorite's built-in tool loop or its grants; it gets the registry under its own identity, which is what the access check already governs.
- **External tool calls need sharing, not an agent-only class.** Sending arguments to an outside tool is content leaving the machine, so the check is the content-query rule for the caller.

### Requirement to evidence

| Requirement | Evidence |
|---|---|
| Providers, agents, workflows registered; no fixed lists | `providers.rs` (`built_in_kinds_are_entries_and_adapters_cannot_take_their_names`), `agents.rs`, `workflows.rs`; `default_factory` is `factory_for(ModelProviders::built_in())` |
| Existing workflows identical | `ide-ai/tests/workflows.rs` snapshot (`tests/fixtures/workflows.txt`, recorded from the enum before the change); service and core AI suites unchanged and passing |
| Provider settings unchanged | `config` unit tests including `ai_provider_kinds_capabilities_and_prices_are_configured` (same messages) |
| Run state machine, cancellation from every state, limits, observers | `run.rs` unit tests (5) |
| Core owns and polls the session | `Ide` field `ai`; frontends compile without a session; egui AI and agent tests, session host tests and the src-tauri `ai` target pass |
| Adapter traits and synthetic adapters per role | `ide-core/tests/ai_interop.rs` (agent, tool source), `ide-ai/tests/providers.rs` (model provider) |
| No role reads without sharing | `an_external_agent_reads_only_with_the_sharing_permission`, `external_tools_are_untrusted_data_and_need_the_sharing_permission` |
| No writes outside a reviewed proposal; no processes; cannot approve | `an_external_agent_cannot_write_run_processes_or_approve` (run_task and propose_edit refused as calls, proposal held for the person with the agent as proposer though it claimed the user, approval with the agent's context refused, file unchanged) |
| Identity set by the host only | same test (a `caller` field in arguments is invalid input; the claimed `source` is replaced by the real proposer) |
| Nothing after cancellation | `nothing_is_taken_from_an_agent_after_cancellation`, `a_cancelled_external_tool_call_is_stopped_and_its_late_result_dropped` |
| Network only to the consented endpoint (model provider) | `an_adapter_kind_is_used_only_as_configured_and_only_on_dispatch` (client created on dispatch only, with the configured endpoint and secret; a configuration change makes the route stale) |
| Prompt-injection corpus | `INJECTIONS` (8 cases) inside the read file and as external tool output: framed once, trust and sharing unchanged, approvals still needed |
| Per-run and per-adapter limits | `an_external_agent_is_held_to_its_run_limits_and_one_run_at_a_time` |
| Owner thread under a flooding adapter (I-10) | `a_flooding_agent_gets_a_bounded_share_of_each_turn` (16 requests a turn, edits apply between turns) |
| Idle cost zero | `an_unused_ai_session_costs_no_polling`; `AiSession::new` starts no thread and `Ide::poll` skips an idle session |
| Context budgeting by registered priority, inclusions recorded | Existing since PF-009 (`ContextEngine` over `context_sources`, `omitted` list); `ide-ai/tests/context.rs` |

### Checks run

| Command | Result |
|---|---|
| `cargo fmt --all -- --check`; `cargo clippy --all-targets -- -D warnings` (root workspace incl. the egui app, `session-host`, `src-tauri`) | Clean |
| `npm run build` in `docs`; `python3 -m unittest` in `tools/ci` | Clean; OK |
| `cargo test -p ide-ai` | Passed (new: `workflows` 1, `providers` 2, run unit 5, interop unit 1) |
| `cargo test -p ide-core`, each test target separately, and `--lib` | All passed (lib 122; new `ai_interop` 9; real-toolchain targets ignored as before) |
| `cargo test` in `session-host`; `src-tauri --test ai`; egui AI, agent, inline and debugger tests | Passed (9; 5; 7) |

### Measurements

None taken. The flood test asserts each owner turn stays bounded (16 requests); no timing figure is recorded.

### Limitations and unverified behaviour

- No real adapter or protocol exists; registration is a host API used by tests. When one is chosen, registering it needs the person's consent like an extension with network or process permissions; that prompt does not exist yet.
- External agents see only registered queries as tools (not the built-in agent's proposal and task tools) and propose through `Propose`; running a configured task from an external agent is not offered.
- Workflow `when` triggers and outward exposure of the registry to an external agent are not built.
- Run summaries are not shown by either frontend yet (NF-020 presents them).
- Tested on Linux only here; Windows and macOS run in extended CI.


## PF-016: Phase 3A checkpoint

The checkpoint before Phase 3 018. Phase 3A delivered what the plan asked for, with one finding fixed here, one limitation carried forward as an amendment and two budgets still not met. Nothing critical for correctness, security or data loss is carried past it. **The owner approved the checkpoint on 2026-12-11, subject to green extended CI; see [owner decisions 2026-12-11](#owner-decisions-2026-12-11).**

### Summary for the owner

| Question | Answer |
|---|---|
| Did the foundations do what the plan said? | Yes for PF-001 to PF-015; per-recommendation status is in the [traceability matrix](./phase-3a.md#audit-recommendation-traceability) (26 done, some in mechanism with the rest moved to a named package; 2 partly done; 1 superseded; 5 deferred or open as planned) |
| At the cost allowed? | Typing, owner turns, dispatch and access checks are **faster** than the baseline. Memory is **slightly higher**: +2.2 MiB for the core alone, +3.8 MiB for the whole WebView app with a file open. B-5 (owner turn independent of open documents) is still not met |
| Was anything weakened? | No test was disabled or loosened. The checkpoint added a test for invariants I-1, I-2, I-3 and I-7 and fixed one rule breach found by extended CI |
| Findings | One fixed (F-1), one amendment (F-2), three advisory (F-3 to F-5); see below |
| Decisions for the owner | Listed under "Owner decisions" below |

### Changed files

- `crates/ide-core/tests/foundations.rs` (new, fast tier): I-1, I-2, I-3 and I-7 in one binary so its thread and process counts are its own.
- `b16ad8c`: `crates/ide-toolchains/src/launch.rs` (`LaunchEnvironment::find`), `crates/ide-core/src/declared_adapters.rs`, `crates/ide-core/tests/declared_adapters.rs`, `tools/ci/selection.py` and its tests (F-1).
- `.github/workflows/ci.yml`: cache Maven and Gradle downloads in the real-toolchains job (F-5).
- Status admonitions of every page in `docs/docs/architecture/platform/`, the `interfaces.md` table, the identity table in `security-model.md`, the traceability matrix in `phase-3a.md`, this section, and raw results in [phase-3a-pf016-checkpoint.json](./data/phase-3a-pf016-checkpoint.json).

### Environment

As PF-001: virtual machine (cloud container), 4 vCPU x86-64 (Intel Xeon at 2.10 GHz; the baseline did not record the CPU model, so the host may differ), 15 GiB, Linux 6.18, rustc 1.97.0, Node 22.23.5, Xvfb `:99` 1600x1000x24 (virtual display, scale 1), WebKitGTK software rendering, Wry sandbox on. Release builds of `eee71b9` (PF-015 close-out); `b16ad8c` changes nothing on a measured path. Five runs unless stated; ranges are the lowest and highest run. Nothing else ran during measurements. **Advisory only.**

### Measurements against the baseline

| Budget | Layer | Workload | PF-001 baseline | PF-016 | Change |
|---|---|---|---|---|---|
| B-1 | Core document | Keystroke, 100 KB Rust file (`axiom-perf --json`) | median 0.037 ms (0.035 to 0.039), p95 0.063 ms | median 0.024 ms (0.024 to 0.027), p95 0.036 ms (0.030 to 0.041) | Faster |
| B-1 | Core document | Keystroke, 900 KB Rust file | median 0.048 ms, p95 0.077 ms | median 0.026 ms (0.026 to 0.027), p95 0.036 ms (0.033 to 0.039) | Faster |
| B-1 | Core document | Keystroke through the test target, 200 ms injected latency (`target_latency`, 1 run) | p95 0.005 to 0.008 ms (PF-006A) | p50 0.003 ms, p95 0.004 ms, max 0.06 ms | Same |
| B-2 | Platform | New session plus opening the 500-file sample | median 2.29 ms (2.04 to 2.34), p95 2.54 ms | median 2.12 ms (2.08 to 2.25), p95 2.46 ms | Within spread |
| B-3 | Core document | Core alone, sample folder open, no documents (PSS) | 12.2 MiB (12.1 to 12.3) | 14.4 MiB (13.6 to 14.4) | **+2.2 MiB** (F-4) |
| B-3 | Core document | All sample files open | 28.1 MiB (26.4 to 28.7) | 30.2 MiB (29.7 to 31.0) | +2.1 MiB, the same offset |
| B-3 | Complete workspace | WebView app, `small.rs` open, at startup (PSS, 5 processes) | 263.3 MiB (262.3 to 266.0) | 267.1 MiB (266.6 to 268.8) | **+3.8 MiB** (+1.4%) |
| B-3 | Complete workspace | Same, idle after 5 s | 263.0 MiB | 263.9 MiB | +0.9 MiB |
| B-3 | Complete workspace | WebView app, empty folder | 243.6 MiB (240.6 to 246.3) | 246.8 MiB (242.7 to 250.6) | +3.2 MiB |
| B-4 | Platform | Session with an empty folder and N installed declarative extensions (`--extensions N`) | 0: 11.53, 10: 11.49, 100: 12.32 MiB (all enabled) | 0: 13.60, 10: 13.83, 100: 14.13 MiB (installed, none active) | About 5 KiB per inactive extension (was 8 KiB per enabled one). The base moved with F-4 |
| B-5 | Platform | Owner turn, no-op job, 0 / 10 / 100 documents (`owner_turns --runs 5`) | p50 28 / 19 / 136 µs | p50 22 / 17 / 66 µs (65 to 74), p95 at 100: 79 to 109 µs | Faster; still grows with documents |
| B-5 | Platform | Owner turn, one typed character, 10 / 100 documents | p50 107 / 574 µs, p95 at 100: 897 µs | p50 66 / 216 µs (212 to 224), p95 at 100: 274 to 297 µs | 2.7 times faster at 100; B-5 still not met |
| B-5 | Platform | Bridge round trip, trivial command, no frame wait (`workloads.py --workloads ipc`) | p50 1 ms, p95 1 ms | p50 0 ms, p95 1 ms (1 to 2) | Same |
| B-5 | Platform | Idle bridge traffic, 10 s, file open | 8 `semantic_request` calls, 0 events | 8 `semantic_request` calls, 0 events, every run | Same (F-3) |
| B-6 | Platform | `execute_command(select all)` (`command_dispatch`) | 0.77 µs before PF-007 | 0.60 to 0.84 µs | Same |
| B-6 | Platform | Command lookup, 10 / 1,000 / 10,000 extension commands | 0.12 / 2.9 / 37 µs | 0.05 / 0.05 / 0.05 µs | Constant |
| B-7 | Platform | Access check, user command / agent content query / process step | 0.40 to 0.62 / 0.44 to 0.83 / 0.44 to 0.75 µs (PF-005) | 0.33 to 0.37 / 0.36 to 0.38 / 0.38 µs | Same or faster |
| B-7 | Platform | Capability call `sorite.toolchain_snapshot` against the direct call (`capability_dispatch`) | 5.84 to 5.88 against 3.69 to 3.82 µs (PF-009) | 5.62 to 5.71 against 3.79 to 6.10 µs | Same |
| B-8 | Platform | Events per owner turn under a storm | Capped at 64, overflow becomes one `Resync` (PF-004) | Unchanged: `a_storm_stays_bounded_and_overflow_becomes_one_resync` | Same |
| B-8 | Platform | Events during the bridge workload (`ipc`) | 31 events per run | 35 to 37 per run | +2 `toolchainsChanged`, +2 `tasksChanged`: PF-011's toolchain invalidation, with the matching `toolchain_*` refetches |
| B-9 | Build | Clean and incremental builds | Root 392 s clean, 5.5 to 5.8 s per edit | Root 333 s clean, 5.7 to 6.3 s per edit | See "Build times" below |
| Objective | Complete workspace | Warm start to ready, empty folder (`compare.py`) | 461 ms (430 to 2,060) | 343 ms (322 to 6,120; the first run is cold, the second 562 ms) | Faster |
| Objective | Complete workspace | Typing to next frame, 100 KB file | p95 23 ms (21 to 24), p99 28 ms | p95 17 ms (17 to 17), p99 18 to 21 ms | Faster |
| Objective | Complete workspace | Idle CPU over 10 s, `small.rs` open (`idle_cpu.py --runs 5 --settle 12`) | 0.11 CPU s; without focus 0.01 s | 0.08 CPU s (0.06 to 0.10); without focus 0.01 s | Same or lower |

**Reading the changes.** The faster figures are consistent with PF-004 (no per-turn fingerprints), PF-007 (indexed lookup) and the PF-006 pool, but the whole-app gains (startup, typing to frame) are larger than those packages explain and the host CPU may differ from the baseline's, so **they are recorded, not claimed**. Language services were again not measured; the separate efficiency investigation owns them.

#### F-4: where the extra core memory is

The core's resident set at session start grew by 2.2 MiB, of which 0.4 MiB is already present before `Ide::new` (a larger binary: six ecosystem crates, three more grammars). `valgrind --tool=massif` on `axiom-perf --extensions 0` puts the whole heap peak at 1.6 MB, of which the largest single item is parsing the eight bundled manifests (about 20 KB transient). So the growth is **not retained heap**; it is most likely code and read-only data touched at start-up by the new crates and registries. **Unconfirmed**: a page-level breakdown (`smaps` by mapping) was not made. Whole-app memory grew by 3.8 MiB at startup and 0.9 MiB once idle.

### Build times (B-9)

`tools/perf/build_times.sh <manifest-dir> <empty-target-dir> <label>` as in PF-001: one clean dev build, then a comment appended to one file and `cargo build` again, one run each, the three workspaces one after another with each target deleted before the next. Nothing else ran. The language edit is now in `ide-lang-rust/src/providers.rs` (the code PF-001 edited moved there in 013D).

| Workspace | Clean build | Edit in `ide-text` | Edit in `ide-core` | Edit in the Rust language crate |
|---|---|---|---|---|
| Root (all members, now 21) | 392 s, now **333 s** | 5.7 s, now 6.3 s | 5.8 s, now 5.7 s | 5.5 s, now 5.7 s |
| WebView app | 447 s, now **409 s** | 6.7 s, now 6.1 s | 6.5 s, now 6.3 s | 6.2 s, now 6.0 s |
| Session host | 61 s, now 59 s | 3.9 s, now 3.5 s | 3.9 s, now 3.7 s | 3.8 s, now 3.5 s |

Clean builds are faster despite eight more crates (more of the graph compiles in parallel after the ecosystem split), but one run on a virtual machine whose host may differ from the baseline's is not enough to claim a gain. Incremental edits are unchanged within a second: the core still compiles once per workspace (A-9), as expected.

### Structural counts

`tools/perf/structure_counts.sh` at `eee71b9`.

| Count | PF-001 | PF-016 | Note |
|---|---|---|---|
| Root workspace members | 13 | 21 | `ide-contracts`, `ide-language-api`, six `ide-lang-*` crates (ADR 0042, 0050) |
| Fields on `Ide` | 73 | 75 | 69 after PF-006; added since with a reason each in `tests/fixtures/ide-fields.txt`: `targets`, `proposals`, `capabilities`, `presentation`, `output`, `ai` (`ai` moved from both frontends into the core) |
| Public methods on `Ide` | 396 | 465 | New entry points of PF-005 to PF-015; the core gained subsystems, not a second session object |
| Bridge commands | 190 | 196 | Presentation (4, PF-010) and the development environment view (2, 013D); the WebView has been frozen since 013E |
| Session-host fingerprint reporters | 18, plus the diagnostics and semantic fingerprints in `pump` | 0 fingerprints. 15 `report_*` functions remain, each reading the core's invalidation marks or a subsystem's own change counter | The comparisons are gone; the per-document language status walk remains (B-5, P4-040) |
| Fixed lists and `match` dispatch | Command list in the session, AI tool list in `ide-ai`, presentation in the WebView | Registries with static first-party tables: `command_handlers.rs`, `capability_handlers.rs`, built-in presentation; oracle fixtures keep each unchanged | The session host still dispatches bridge commands with one `match` (R-25, superseded by ADR 0044) |
| `ide-core` lines (src) | 39,258 | 51,192 | Largest: `session.rs` 4,255, `semantics.rs` 3,394, `tasks.rs` 1,930, `ai_session.rs` 1,814 |

### Invariants I-1 to I-10

Every invariant has a test in a CI tier. Fast-tier targets run on every affected branch push on Linux; the extended tier runs the whole workspace on Linux, macOS and Windows.

| Invariant | Tests (tier) | Status |
|---|---|---|
| I-1 Nothing contributed is called from the edit path | `foundations::the_foundations_cost_nothing_until_used_and_leave_nothing_behind` (fast, new): a counting external agent with a run in flight and a counting tool source see no call during 500 `Ide::edit` calls; `targets::latency_delays_replies_but_never_editing` (fast) | Met. Paint and layout belong to the frontends: NF tests own them |
| I-2 Edit path only marks invalidations | Same test: edits mark only `Document`, `Diagnostics` or `Semantics` | Met |
| I-3 No thread or process with nothing active | Same test (Linux): the threads after start are the pre-Phase 3A workers only (file pool, scan pool, watcher, structured and syntax workers) and no child process; `lazy_start::version_control_workers_start_on_first_use`; `ai_interop::an_unused_ai_session_costs_no_polling` (fast) | Met on Linux; thread names are not read on macOS or Windows |
| I-4 Inactive extensions run nothing | `registry::activation_events_and_deactivation_leave_nothing_behind` (ide-extensions, fast); `extensions::activation_events_register_behaviour_and_disabling_removes_everything`; `presentation::many_contributions_cost_nothing_while_hidden` (fast); B-4 above (0 active) | Met |
| I-5 Deadlines, cancellation, a hung handler does not block the owner | `capabilities::cancelling_or_passing_the_deadline_ends_a_call_mid_way`; `ai_interop::a_cancelled_external_tool_call_is_stopped_and_its_late_result_dropped`; `outbound::a_stalled_body_times_out` (ide-process); `transport::a_silent_server_hits_the_bounded_response_timeout` (ide-ai); `lsp_lifecycle::repeated_crashes_give_up` (deep) | **Met for every out-of-process path; not for in-process interop adapters** (F-2) |
| I-6 Every new queue, buffer, feed and cache is bounded | `invalidations::a_storm_stays_bounded_and_overflow_becomes_one_resync` (unit); `capabilities::an_oversized_result_is_cut_and_marked`; `proposals::pending_proposals_are_bounded_per_caller_and_expire`; `presentation::a_declarative_tree_is_lazy_paged_bounded_and_attributed`; `access::the_audit_log_is_bounded_and_has_no_content`; `output::channels_stay_bounded_and_report_gaps` (unit); `outbound::an_oversized_body_is_cut_by_the_reader_limit` | Met |
| I-7 Deactivation and shutdown release what activation took | `foundations` (25 disable and enable cycles: registrations, commands, threads and processes back to their counts); `commands::a_synthetic_registrant_registers_runs_is_denied_and_is_removed`; `subsystems::shutdown_cancels_a_running_version_control_read` | Met |
| I-8 Invalidations carry no content, coalesced and capped | The `Invalidation` enum holds ids only (`ide-contracts`); the storm test above | Met |
| I-9 Late results are dropped | `capabilities::a_late_result_for_an_older_revision_is_stale`; `targets::a_disconnection_interrupts_work_in_flight_and_its_late_reply_is_dropped`; `subsystems::a_read_finishing_after_the_workspace_changed_is_dropped`; the cancelled external tool call above | Met |
| I-10 Background callers cannot starve the person | `capabilities::a_flood_from_a_background_caller_is_limited_and_the_person_is_not`; `ai_interop::a_flooding_agent_gets_a_bounded_share_of_each_turn`; `background::the_persons_scans_run_before_queued_background_scans` (unit) | Met |

### Threat review

Checked against [security-model.md](../architecture/platform/security-model.md). The bypass and hostile suites are the fast-tier targets `access`, `capabilities`, `commands`, `presentation`, `proposals`, `extensions`, `declared_adapters`, `ai_interop` (ide-core), `outbound` (ide-process), `manifest_fuzz` and `registry` (ide-extensions); the extended tier runs them on Linux, macOS and Windows.

| Threat | Control in place | Evidence |
|---|---|---|
| A caller reaching the core around the access check | One check in the registries; static boundary scans | `access` (classification table), `commands::every_handler_kind_dispatches_and_keeps_the_callers_restrictions`, `capabilities::access_matrix_follows_the_registered_class` |
| Confused deputy and escalation through delegation | Host-established identity; delegation narrows | `proposals::only_the_person_approves_and_never_through_a_delegate`, `ai_interop::an_external_agent_cannot_write_run_processes_or_approve` |
| Consent forged by an extension or agent | Consent only through the host's native prompt | `extensions::consent_comes_only_from_the_native_prompt_and_is_per_workspace` |
| A program swapped after approval | Identity of the approved program re-checked | `declared_adapters::any_change_to_the_approved_program_or_launch_asks_again` |
| Programs from the workspace or the extension | Refused | `declared_adapters::programs_in_the_workspace_or_the_extension_and_missing_ones_are_refused` |
| Data exfiltration through outbound requests | One outbound module, no bypass, redirects drop credentials | `outbound::no_request_bypasses_the_module`, `a_redirect_to_another_host_carries_no_credentials` |
| Prompt injection in data | Framed as untrusted, cannot change grants | `ai_interop` corpus of eight injections |
| Hostile manifests and view data | Validation, limits, fuzzing | `manifest_fuzz`, `presentation::hostile_view_data_is_contained` |
| Tool lookup outside the toolchain service | Structural scan | `path_lookups::tools_are_found_only_through_the_toolchain_service` (caught F-1) |

No new threat class was found. Containment for **executable** extensions stays open, as the security model says, because no runtime is selected.

### Findings

| # | Severity | Finding | Disposition |
|---|---|---|---|
| F-1 | P1 (rule breach, no exploit) | PF-014 looked up a declared adapter's program with a direct `PATH` search in the core. Extended CI on `eee71b9` caught it on all three systems; no branch push had run the scan, because it lives in `ide-toolchains` and the change was in `ide-core`. The same run also failed on Windows because a test wrote a backslash path into a TOML basic string | **Fixed in `b16ad8c`**: `LaunchEnvironment::find` searches the `PATH` the toolchain service built (absolute entries only, unit test); CI selection now runs `ide-toolchains` with any Rust change (`REPOSITORY_SCANS`, test added); the test uses a literal string |
| F-2 | P2 (design limit) | The interop seam's traits (`ExternalAgent`, `ExternalToolSource`) are called on the owner thread. Bounded per turn, but a blocking implementation would block it. Only in-process first-party code can implement them today, since no runtime exists | **Amendment** for 036, P4-033 and P4-036: the first real adapter runs out of process (or on a worker) behind a bounded channel, so the trait methods never wait |
| F-3 | P3 | The WebView still makes 8 `semantic_request` calls per idle 10 s (seen at PF-001) | WebView feature freeze: recorded for NF-020 (native semantics); not fixed in the WebView |
| F-4 | P3 | +2.2 MiB core memory at session start, not retained heap | Advisory; page-level attribution left for the efficiency investigation |
| F-5 | P3 (CI) | Java real-toolchain tests failed on Maven Central HTTP 429 (rate limiting of shared runners), not on product code | Maven and Gradle downloads cached in the real-toolchains job |

### Owner decisions

1. **Release Phase 3 018** and the native frontend packages that wait on Phase 3A, or ask for changes.
2. **ADR statuses**: 0050 to 0058 are all recorded as accepted (0050 to 0054 and 0058 on 2026-12-10, 0055 to 0057 at the 013E checkpoint). Confirm that nothing in this checkpoint changes that.
3. **Budgets B-2 to B-4** were provisional until the baseline existed (decision 8). The checkpoint figures above are the first comparison; confirm or change the budgets.
4. **Amendment F-2** to 036, P4-033 and P4-036.
5. Still open and separately gated, unchanged: the executable extension runtime (P4-036), external AI protocols, remote transport, marketplace and signing, SDK licence and the seven licensing questions, database tooling (P4-028, P4-029, P5-011), and the Dependabot alerts in the reference hosts' lockfiles (since 005).

### Owner decisions 2026-12-11

The owner approved the checkpoint on 2026-12-11, subject to successful extended CI, with these decisions and amendments.

1. **Progression.** Phase 3 018 and the following packages, in the approved order, are released once extended CI passes, as are the native frontend packages that depend on Phase 3A. All existing checkpoint and ownership requirements stay.
2. **Architecture.** ADRs 0050 to 0058 remain accepted. No architectural decision is reopened.
3. **Budgets.** B-2 confirmed (no more than 10% relative and 1 ms absolute). B-3 kept (2 MiB whole-tree idle). **B-4 reduced to 64 KiB per installed, inactive declarative extension** (measured here: about 5 KiB). B-5 kept; the remaining work that depends on the number of open documents is addressed in P4-040. All numeric budgets stay advisory, never CI, merge or release gates; structural invariants stay mandatory. Budgets are not relaxed to accommodate measured regressions. The extra core memory (F-4) moves to the dedicated efficiency investigation, which attributes executable mappings, read-only data, allocator overhead and retained heap.
4. **F-2 accepted.** Amended in 036, P4-033 and P4-036: before any real external AI adapter, blocking work runs off the owner thread, communication uses bounded asynchronous channels, cancellation, deadlines, backpressure and late-result rejection are enforced, a stalled or hostile adapter cannot affect editing responsiveness, and regression tests show each property. The in-process traits are an internal seam, never a production boundary that permits blocking callbacks.
5. **Security follow-ups, to be resolved explicitly before production acceptance** (recorded in the [security model](../architecture/platform/security-model.md#follow-ups-before-production-acceptance)): replace the size-and-modification-time executable identity check with stronger identity verification suited to the threat model; whole-package extension provenance verification; review provider compatibility across major contract versions instead of assuming older majors are compatible. Workspace trust, permission and approval boundaries are unchanged.
6. **Outstanding verification** carried to the designated packages: physical-hardware measurements, platform-specific verification, idle semantic polling (F-3, NF-020) and every documented limitation. Figures from the virtual machine are never presented as definitive production performance.
7. **Still separately gated:** executable extension runtimes, external AI protocols, remote transports, marketplace operation, signing, distribution and licensing.

### Amendments still needed in later queues

- 036, P4-033, P4-036: F-2 (adapters never block the owner thread). **Applied 2026-12-11.**
- P4-040: the remaining per-document reporters (B-5), the remaining subsystem migrations (R-13), and the remaining reporters listed under PF-004.
- NF-020: idle semantic requests (F-3) should not be carried into the native workbench.
- Already applied in earlier packages and still current: manifest-declared views (P4-035), new tools, context and workflows (036, P4-033, P4-034), the generated settings view (P5-009), application names (NF-001).

### Pending verification

None of these blocks the checkpoint.

- **Physical hardware**: every frontend and complete-workspace figure (startup, memory, typing to frame, idle CPU). All figures here are from one virtual machine with a virtual display and software rendering.
- **macOS and Windows performance**: not measured; functional suites run there in extended CI.
- **I-3 on macOS and Windows**: the thread check reads `/proc` and runs on Linux only.
- **Extended CI**: run 48712462718 on `6641e8f` failed only on a macOS output test (another channel got a line on a second poll; the test now asserts only the notices channel, `383718c`). Run 48718077579 on `8f36b84` (the checkpoint plus that fix, NF-R7, NF-R8 and the recorded decisions) passed on all jobs, which meets the approval's condition.

### Checks run

- `cargo test -p ide-core --test foundations`, `--test declared_adapters`; `cargo test -p ide-toolchains --lib --test path_lookups`: pass.
- `cargo clippy -p ide-core -p ide-toolchains --tests -D warnings`, `cargo fmt --check`: clean. `python3 -m unittest discover -s tools/ci`: 30 tests OK.
- Extended CI on `eee71b9` (run 48706158021): WebView candidates on three systems, documentation, licences and both .NET jobs passed; Rust on three systems failed on F-1, and real toolchains on F-5.
- Documentation build: see the commit.
