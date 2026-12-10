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
| PF-002 | The `ide-contracts` crate | Done (limits listed) |
| PF-003 | Executable runtime evaluation, SDK requirements and licensing questions | Done (written; nothing selected). Stage A approved 2026-12-10; the four contract rules are in ADR 0051 |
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
