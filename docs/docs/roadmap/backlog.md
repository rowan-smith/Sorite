---
title: Proposed backlog
---

# Proposed backlog

:::tip[Phase 3 accepted (2026-12-18)]

The owner accepted Phase 3 at `29b47db9`. Items carried into Phase 4, 4H and FINAL-000 are listed in the [Phase 4 handoff](./phase-4-handoff.md); nothing below was closed by that acceptance unless it says so.

:::

:::info[Standing owner decisions (2026-12-17)]

Recorded in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

**Verification policy.** No intermediate phase is gated on owner-run, manual hardware or physical-machine verification. Those checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, the owner-run kit) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000). Automated correctness, security, integration and applicable CI verification stay mandatory and are not weakened.

**Frontend roles.** The native frontend is the default desktop IDE. The WebView frontend is the foundation for the future browser and cloud IDE (its desktop host is not assumed cloud-ready). Both stay maintained, buildable and tested on the same shared core and contracts. No public release is authorised.

:::

Prioritised, independently mergeable tickets derived from the MVP's [limitations](./limitations.md) and [measurements](../performance.md). They have **not** been filed as GitHub issues yet; each section is written so it can be copied into the matching issue template.

| Priority | Meaning |
|---|---|
| P0 | Stabilises the MVP or protects data |
| P1 | Core development for daily use |
| P2 | Platform capabilities |
| P3 | Advanced intelligence and ecosystem |

## Groomed status (2026-12-10)

Reviewed when Phase 3A was approved. The ticket texts below are kept as written; this table says where each one stands. "Delivered" cites the record that says so. Items marked *not re-verified* were not checked against the code in this pass.

| Ticket | Status | Where |
|---|---|---|
| P0-1 CI on three platforms | Delivered | CI runs Linux, macOS and Windows; extended tier at checkpoints ([Phase 3 ledger](./phase-3-validation.md)) |
| P0-2 File watcher | Delivered | Phase 3 003 (`ide-core/src/watch.rs`) |
| P0-3 Background syntax parsing | Delivered, *not re-verified* | `ide-languages/src/syntax_service.rs` |
| P0-4 Accessible editor surface | Open, moved | egui editor text is still not exposed; the WebView editor is. Now NF-005 (accessibility foundation) |
| P0-5 UI test harness | Delivered for egui | `apps/desktop/src/ui_tests.rs`; native frontend harness is NF-009 |
| P1-1 Find and replace | Delivered, *not re-verified* | Phase 2 |
| P1-2, P1-5, P2-2, P3-1, P3-2 | Delivered | [Phase 2 validation](./phase-2-validation.md) |
| P1-3 Explorer file operations and dialogs | Delivered | Phase 3 004 (file transactions), native dialogs in the WebView host |
| P1-4 Grapheme-aware movement | Delivered, *not re-verified* | `ide-text/src/grapheme.rs` |
| P1-6 TypeScript language server | Queued | Phase 3 015 |
| P1-7 Real tools on macOS and Windows | Done (2026-12-17) | Core real-tool slices and native desktop workflows on macOS and Windows CI ([MV-3](./phase-3-acceptance.md#mv-3-matrix)) |
| P1-8 Fonts for CJK and emoji | Open, moved | Native frontend text stack (NF-002, NF-004); not needed by the WebView workbench |
| P1-9 Open a Cargo workspace member at its root | Open | Unscheduled; fits Phase 3 017 |
| P1-10 Asynchronous AI host reads and review preview | Open, placed | PF-015 moves run ownership into a core subsystem; PF-009 gives background callers snapshot reads |
| P1-11 Validation on real macOS and Windows machines | Open | Hardware is unavailable; by owner decision this never blocks implementation and is recorded as pending verification. Mandatory before the default frontend switch (NF-027) |
| P1-12 macOS terminal jobs; live revocation across windows | Open, *not re-verified* | Unscheduled; fits P4-040 |
| P2-1 Out-of-process extension runtime | Replaced | Written evaluation PF-003, measured prototypes and owner decision P4-036. No runtime is selected without separate approval, and JSON-RPC is one candidate, not the plan |
| P2-3 Read-only Git status | Delivered and exceeded | Phase 3 006 to 010 (provider-neutral version control) |
| P2-4 Packaging and notices | Queued, gated | Phase 3 038; signing and publication need separate approval |
| P2-5 Language-server context for AI | Queued | Phase 3 036 and P4-033, as registry entries (PF-009) |
| P2-6 Migrate internal identifiers | Placed | Contract and extension ids in PF-013; application crate and binary names in NF-001 |
| P1-13 Recoverable deletion and complete rollback | Open, required (2026-12-11) | Before destructive extension proposals or mature cross-project refactoring (ADR 0058) |
| P2-7 Third-party component records | Open, required (2026-12-11) | Provenance, licence, integrity and redistribution records for every bundled component (ADR 0055); with P2-4 and Phase 3 038 |

## P0

### P0-1 Verify CI on Linux, macOS and Windows

- **Outcome:** every pull request proves the workspace builds, lints and tests on all three platforms.
- **Scope:** fix any platform-specific failures from the first CI runs; add a smoke launch (`--perf-startup` under Xvfb) on Linux.
- **Acceptance:** all jobs green on `main`; failures block merges.
- **Components:** `.github/workflows`, all crates. **Depends on:** none.
- **Tests:** existing suites. **Excludes:** packaging, signing.

### P0-2 File watcher for open documents and the explorer

- **Outcome:** external changes are noticed immediately, and same-size edits are not missed.
- **Scope:** watch open files and expanded directories (e.g. the `notify` crate) behind a bounded, debounced channel; keep focus-based checking as fallback; add a content hash for clean files under 1 MiB.
- **Acceptance:** an external write shows the reload or conflict state within 1 s without user action; explorer updates new or deleted files in expanded directories.
- **Components:** `ide-core` documents and workspace, desktop. **Depends on:** none.
- **Tests:** temp-dir tests for modify, delete, rename and same-size write. **Perf/Security:** bound watched paths; never follow symlinks out of the workspace. **Excludes:** watching the whole tree recursively.

### P0-3 Background syntax parsing

- **Outcome:** opening and editing files near the syntax limit never blocks the UI, and the 1 MiB limit can be raised.
- **Scope:** move initial parses and over-budget reparses to a worker with snapshot (rope clone) + revision; apply results only if the revision still matches; cancel stale work.
- **Acceptance:** opening a 900 KB Rust file draws its first frame in < 50 ms; typing p95 unchanged or better; memory per document unchanged.
- **Components:** `ide-languages::syntax`, `ide-core` session. **Depends on:** none.
- **Tests:** stale-result rejection, cancellation; benchmark before and after. **Excludes:** viewport-only parsing (separate ticket).

### P0-4 Accessible editor surface

- **Outcome:** screen readers can read and navigate the editor text.
- **Scope:** expose the visible text, caret and selection through AccessKit from the custom editor widget.
- **Acceptance:** Orca (Linux) and NVDA/VoiceOver read the current line and announce caret moves.
- **Components:** `apps/desktop/src/editor.rs`. **Tests:** manual protocol documented. **Excludes:** full accessibility audit.

### P0-5 UI test harness

- **Outcome:** regressions in tabs, dialogs and the editor widget are caught automatically.
- **Scope:** drive the app with `egui_kittest` (or equivalent) for open, edit, save, close-with-unsaved and theme switch.
- **Acceptance:** tests run headless in CI in under a minute.
- **Components:** `apps/desktop`. **Excludes:** pixel-perfect screenshot comparison.

## P1

### P1-1 Find and replace in the current document

- **Outcome:** Ctrl+F/Ctrl+H with case, whole-word and regex options; matches as a decoration layer.
- **Acceptance:** works on a 64 MiB file without freezing (search off the UI thread beyond 1 MiB); replace-all is one undo step.
- **Components:** `ide-text` (search), `ide-core` (decoration layer), desktop. **Security:** linear-time regex only.

### P1-2 Completion and hover from language servers

- **Outcome:** completion popup and hover tooltip in trusted folders.
- **Scope:** request on trigger characters and explicit shortcut; cancel outdated requests; render markdown as plain text first.
- **Acceptance:** fake-server tests for cancellation and stale results; manual check with rust-analyzer.
- **Components:** `ide-languages::lsp`, `ide-core`, desktop. **Excludes:** snippets, resolve, signature help.

### P1-3 Explorer file operations and native dialogs

- **Outcome:** create, rename and delete files and folders; native folder picker.
- **Scope:** operations through the core with confirmation for delete; `rfd` (or portal) for dialogs with the typed-path dialog as fallback.
- **Acceptance:** open documents follow renames; deleting a file with unsaved edits asks first.
- **Security:** never act outside the workspace root without confirmation.

### P1-4 Grapheme-aware caret movement and deletion

- **Outcome:** one keypress moves over an emoji, flag or combining sequence.
- **Scope:** grapheme segmentation in `ide-text` movement and backspace; columns stay scalar-based in LSP conversions.
- **Tests:** ZWJ sequences, flags, combining marks.

### P1-5 Workspace diagnostics panel and status

- **Outcome:** problems from all files the server reports, not only open ones; next/previous problem navigation.
- **Components:** `ide-core` diagnostic store, desktop. **Perf:** bounded store per workspace.

### P1-6 TypeScript language server

- **Outcome:** diagnostics and go-to-definition for TypeScript via a configurable server (e.g. typescript-language-server).
- **Scope:** registry entry, profile defaults, documentation; no new client code expected.
- **Acceptance:** works when installed; clear message when not.

## P2

### P2-1 Out-of-process extension runtime (design and prototype)

- **Outcome:** an RFC and prototype for code-executing extensions per [ADR 0005](../adr/0005-extension-execution-model.md): versioned JSON-RPC protocol, permissions in the manifest, user approval, supervision, resource limits.
- **Acceptance:** one example extension providing a command and a decoration provider runs out of process; killing it does not affect the IDE.
- **Security:** documented as not sandboxed until OS sandboxing lands.

### P2-2 Workspace search

- **Outcome:** search across files with include/exclude globs, streamed results, cancellation.
- **Perf:** bounded threads and memory; respects exclusions and `.gitignore`.

### P2-3 Read-only Git status

- **Outcome:** explorer and gutter markers for modified, added and deleted lines.
- **Scope:** decoration layer fed by a background Git reader (`gix` or the `git` CLI after a trust check).

### P2-4 Packaging and third-party notices

- **Outcome:** downloadable builds for Linux, macOS and Windows including licence notices (fonts: OFL/UFL).
- **Excludes:** auto-update.

## P3

### P3-1 Agentic AI changes with reviewable diffs

- **Outcome:** AI proposes edits shown as a diff and applied as an undoable transaction only after approval.
- **Depends on:** P1-2 patterns for cancellation; trust and permission model for workspace context.

### P3-2 Additional language modules (.NET, Python)

- **Outcome:** grammars and servers added through the same capability contract and profiles.

## After Phase 2

Phase 2 delivered P1-2, P1-5, P2-2, P3-1 and P3-2 on the development branch (see [Phase 2 validation](./phase-2-validation.md)). Follow-ups it found:

### P1-7 Real language tools on macOS and Windows

- **Outcome:** the polyglot acceptance tests run in CI on macOS and Windows runners with the real servers, build tools and adapters.
- **Status:** done on 2026-12-17. The manual CI jobs `Real tools (os, slice, manual)` and `Native workflows (os, manual)` (dispatch input `real_tools_other_os`) run the core suites and the native desktop workflows (`cargo test -p sorite-desktop acceptance_tools -- --ignored`) on macOS and Windows; results and limits are in the [MV-3 matrix](./phase-3-acceptance.md#mv-3-matrix). Earlier: [hardening task 010](./phase-2-hardening.md#010--real-platform-and-net-sdk-validation).

### P1-8 Fonts for CJK and emoji

- **Outcome:** CJK and emoji are drawn instead of boxes, with a bundled or system fallback font whose licence fits AGPL and commercial relicensing.

### P1-9 Open a Cargo workspace member at the workspace root

- **Outcome:** opening `member/src/main.rs` from the command line opens the Cargo workspace root when the member belongs to one.

### P2-5 Language-server context for AI

- **Outcome:** Explain Symbol and the agent share the symbol's definition from the language server, not only the enclosing syntax node or nearby lines.

## After the hardening pass

Follow-ups recorded by the [Phase 2 hardening](./phase-2-hardening.md) pass:

### P1-10 Asynchronous AI host reads and review preview

- **Outcome:** AI context preparation, the agent's `read_range`, the transaction preview of closed files and the recovery listing run on background workers, with the same bounds.
- **Why:** they are bounded but still block the UI thread on a slow disk or network share.

### P1-11 Desktop validation on real macOS and Windows machines

- **Outcome:** native launch, editing, IME, fonts and screen readers checked on real hardware; a software-rendering fallback where OpenGL 2 is missing (Windows CI runners have none).

### P1-12 Terminal sessions on macOS and live revocation across windows

- **Outcome:** terminal background jobs that leave the shell's group are removed on macOS; revoking trust in one window stops services in other windows on the same folder at once.

### P2-6 Migrate internal identifiers to Sorite

- **Done 2026-12-17 (owner decision: hard rename before final Phase 3 acceptance).** Every project-owned name now uses Sorite, with no aliases or migration; see [Names and identifiers](../development/naming.md) and [ADR 0097](../adr/0097-distribution-and-first-launch.md#hard-rename). The plan below is kept as it was decided.
- **Outcome:** config directory, environment variables and ids renamed with the migration in [Names and identifiers](../development/naming.md), if and when the name is final.
- **Owner decision, 2026-12-16:** a dedicated branding cleanup before the first public release, scheduled in Phase 5 final readiness. The settings folder already moved in Phase 3 038.
  - Rename the remaining internal executable (`axiom`) and application identifiers where appropriate.
  - Change these together: command-line help, packaging, CI, benchmark scripts, preview-host discovery (`axiom-preview-host`) and the owner-run tooling.
  - Keep existing configuration folders and environment variables working (`AXIOM_CONFIG_DIR` and the copied `axiom` folder).
  - Don't rename internal Rust types or modules only for branding.
  - The internal `axiom` executable stays unchanged during NF-027 verification. Distributed archives already call it `sorite-native`.


## From the platform foundations plan

Items the [Phase 3A plan](./phase-3a.md) deferred, superseded or left for a separate decision. None is scheduled beyond the package named.

| Item | Status | Where |
|---|---|---|
| Generic bridge calls (audit R-25) | Superseded by ADR 0044 | Revisit only if NF-028 keeps the WebView workbench |
| Third-party grammars (R-28) | Deferred | Evaluated in PF-003; decided with P4-035 and P4-036 |
| Chrome theming, icons, typography (R-29) | Deferred | P5-002, on the presentation registry |
| Extension identity verification beyond local provenance, signing, updates, revocation, marketplace (R-32) | Deferred by the owner | P4H-015 may assess; building needs separate approval |
| `ide-lsp`, `ide-syntax`, `ide-structured` crates (R-33) | Deferred | 013D decides `ide-structured` by measurement; others when a consumer needs them |
| Debug visualisers and database drivers as provider contracts (R-34) | Deferred | P4-026; P4-028 and P4-029 (gated) |
| Executable extension runtime | Needs separate approval | PF-003 evaluates, P4-036 measures |
| First real external AI agent or tool protocol adapter | Needs separate approval and its own ADR | The seam is PF-015 |
| Remote transport and remote development | Needs separate approval | P4-039 decides the architecture; pending local edits are already settled (ADR 0057); the frontend side of the boundary and the list of local-workspace assumptions are in [native frontend](../architecture/native-frontend.md#local-workspace-assumptions) (NF-008) |
| SDK and its licence; the seven licensing questions | For the owner or counsel | [Security model](../architecture/platform/security-model.md#licensing-questions-for-the-owner-or-counsel); design objective only |
| AI control of the debugger | Excluded until the AG-006 access-policy decision; replacement model approved in principle 2026-12-12 ([plan](./agentic-operation.md), ADRs 0076, 0077); normal sessions only after AG-012 | Owner decisions 2026-12-10 and 2026-12-12 |
| Migrating the remaining core subsystems to the ownership rule | Deferred | Each when next changed; P4-040 finishes |
| Declarative view kinds beyond the first | Deferred | NF-022, P4-035 |
| Language-service memory, persistent semantic intelligence, indexing, background resource coordination, allocation efficiency | Separate investigation, not superseded by Phase 3A | Phase 4 indexing and project-model packages; Phase 4H measurement and efficiency packages |
| Physical-hardware measurements for the Phase 3A baseline and budgets | Pending verification | Recorded by PF-001 and PF-016; mandatory before the default frontend switch |
| Dependabot findings in the reference hosts' lockfiles | Open owner decision since Phase 3 001 | Any time |
| Removing a managed tool that an active task or debug session is using | Tracked (owner, 013E checkpoint) | Toolchain follow-up; today removal is refused only for the running language services |
| Vendor signature verification for managed downloads (GPG checksum lists, Authenticode) | Tracked (owner, 013E checkpoint) | Pinned hashes are the trust anchor today; catalogue signing waits for release signing |
| Toolchain behaviour on physical Windows and macOS machines | Pending verification (owner, 013E checkpoint) | Recorded by each checkpoint; never blocks a package |

## From the frontend feasibility experiment

Backend improvement candidates found by the [frontend feasibility experiment](./frontend-feasibility-ledger.md). They are independent of any frontend decision and none is scheduled.

| Item | Why it matters |
|---|---|
| Core typing rules for several carets | Implemented in Phase 3 (NF-R12): `Document::execute_each_with` and `Ide::edit` apply the typing rules at every selection as one undo step; see [text architecture](../architecture/text.md#edits-undo-and-dirty-state). The core is checked against the WebView's multi-caret vectors with two listed differences. |

## After Phase 5

Deliberately deferred by the [remaining roadmap](./remaining-roadmap.md). The final acceptance (FINAL-001) turns these into tickets. None is scheduled.

| Item | Why it is deferred |
|---|---|
| Embedding-based natural-language code search | Needs a vector index and model choice; assessed in writing in P4-019 |
| Remote core agent (remote file editing over SSH, containers, WSL) | Changes the process, filesystem and trust model; P4-039 produces the contract and a decision first |
| Cloud resource tooling (Kubernetes moved to [Phase 4E](./phase-4e.md) package P4E-018 on 2026-12-19) | Outside the daily-driver core |
| More version control providers (Subversion, Mercurial, Perforce) | The provider contract exists; each provider is its own project |
| Extension marketplace, publication and paid infrastructure | Needs separate approval |
| General availability of executable extensions | Depends on the owner's decision after P4-036 |
| Collaborative editing | No foundation in the current architecture |
| Visual designers, notebooks | Large, separate products |
| Web and mobile targets | Not a desktop daily-driver need |
| Team analytics over repository history | Privacy and scope concerns; P4-032 stays local and per user |
| Automatic updates and crash-report upload | Distribution decisions after P4H-015 |
| Additional languages (for example Go, Kotlin, Swift, PHP, Ruby) | After the six ecosystems are verified |
| More database engines, data editing grids, schema migration tools | After the gated database capability proves useful |
| A dedicated performance-inspection feature tied to profiles | The overlay in P4-032 comes first |
| Context-aware development workflows | Not yet concrete enough to plan |
| Structural search by natural language, automatic architectural refactoring | Speculative |

### P1-13 Recoverable deletion and complete rollback

- **Outcome:** a file deleted by a committed proposal or file operation can be recovered (contents, not only an open buffer), and every step of a committed proposal, deletions included, can be rolled back.
- **Why:** owner requirement at the Phase 3A Stage B checkpoint (2026-12-11, ADR 0058). Required before destructive extension proposals or mature cross-project refactoring are offered.

### P2-7 Third-party component records

- **Outcome:** each bundled third-party component (crates, npm packages, fonts, grammars, schemas, downloaded toolchains in the catalogue) has a record of provenance, licence, integrity (digest) and redistribution terms, checked in CI.
- **Why:** owner requirement at the Phase 3A Stage B checkpoint (2026-12-11, ADR 0055). Builds on the existing third-party notices artefact and licence checks.


### P2-8 Intermittent macOS IPC fuzz timeout (moved to P4H-014)

- **Outcome:** the cause of the one-off timeout in `ipc_fuzz::every_command_answers_malformed_and_hostile_payloads` (WebView session host, `apps/desktop-web/src-tauri/tests/ipc_fuzz.rs`) is found and fixed, or shown to be the runner, with evidence (for example the slow command named and timed over repeated macOS runs).
- **Why:** owner requirement at the 036 final approval (2026-12-16). Extended run 49671778867 waited 20 s for one request on macOS; the re-run passed, which does not show the timeout cannot recur. Owner: Phase 3 queue; destination P4H-014 (reliability) if not resolved in Phase 3.
- **039 (2026-12-16):** not reproduced. macOS runner runs took 1.5–4.1 s for the whole binary. On Linux the slowest answer was 8–16 ms, or 28–40 ms on one CPU shared with three busy loops. A request without an answer now names its command, payload and wait. Evidence: [acceptance trace, P2-8](./phase-3-acceptance.md#p2-8). **P4H-014 (2026-12-29):** 200 passes on a macOS runner, none failed, 2.0 to 5.7 s each ([run](./phase-4h-validation.md#p4h-014-once)). Not reproduced, so still open and not explained. **Moved to P4H-014 by the owner (2026-12-16)**: still unresolved and intermittent; the instrumentation, the 20 s limit and the assertions stay as they are.

### P2-9 Intermittent ilspycmd decompile timeout under load

- **Outcome:** decompiling a small assembly with `ilspycmd` finishes within the artifact tool limit (`TOOL_TIME`, 30 s in `crates/ide-core/src/artifacts.rs`) on a loaded machine, or the limit is changed with measured evidence and owner agreement; the test `dotnet_real::ilspycmd_decompiles_an_inspected_assembly` is never relaxed to pass.
- **Why:** extended run 49744105375 (native branch, job ".NET SDK 11.0 (opt-in tests)") failed it with "took too long": the decompile ran past 30 s while the other eight tests in the binary were building with MSBuild on the same runner. In passing runs the same test finishes 13 to 21 s after the binary starts (49689703705, 49696490218, 49700886506), so the margin under CPU contention is small. Next steps: time `ilspycmd` cold and warm on the runner and locally, and decide between a longer limit for decompilers (as compilers already have 60 s) or measuring the limit from the process start rather than the job start. Owner: Phase 3 queue; destination P4H-014 (reliability) if not resolved in Phase 3.

### P2-10 Rust tasks use the newest installed toolchain, not rustup's default

- **Outcome:** without a toolchain file or a choice in Sorite, a Rust project's tasks use the toolchain rustup would use, or Sorite says why it takes another.
- **Why:** found on 2026-12-28 with AG-020. With 1.101 installed beside a default of 1.97, Sorite's tasks ran 1.101 while `cargo` in a terminal and rust-analyzer's checks ran 1.97, because real installations are preferred to launchers and the newest one wins (`crates/ide-toolchains/src/requirements.rs`). Results can differ between the two. A toolchain that the project's own file names is followed by Cargo as well since AG-020's second review; before, only the compiler was. Two cases are left where the newest one is taken although the file asks for another: nothing fits, and several fit equally (`1.97` with `stable` and `1.97.0` installed). Sorite says so among the project's problems, and an agent's build is refused.

### P3-3 Natural-language code search with embeddings (assessed, not planned)

- **Outcome:** a decision, with measurements, on whether to search code by meaning in plain words ("where do we retry failed uploads?") through vector embeddings, and how it would respect AI privacy and resource limits.
- **Why:** P4-019 asked for a written assessment only; no vector database or embedding index was built.
- **Assessment (2026-12-22, P4-019):**
  - **What it needs.** An embedding model, chunks of every source file (by declaration, from the syntax trees and symbol index Sorite already has), a vector index, and re-embedding as files change. A local model in the 20–100 MB range embeds on the CPU at roughly hundreds of chunks a second, so a 5,000-file workspace (about 60,000 declarations) takes minutes to index and its vectors (384 dimensions as f32) take about 90 MB before compression (estimates from published model sizes and arithmetic, not measured here). A hosted model is faster but sends the code to a provider.
  - **Privacy.** Embedding with a hosted model shares workspace content, so it falls under the AI privacy rules (exclusions, per-workspace consent, AI off means nothing runs). A local model avoids sharing but adds a download and a process to supervise.
  - **Resources.** Indexing would compete with the symbol and text indexes and must follow the adaptive indexing governor (P4-004): pause under pressure, never block typing, and report incomplete coverage.
  - **Value against what exists.** Symbol search, structural search, references by name and the agent's own tools already answer most "where is X" questions precisely. Embeddings help with vague questions and with code whose names do not say what it does, and they are approximate. Results would be labelled approximate, like the symbol index.
  - **Recommendation.** Do not build it in Phase 4. Reconsider when a local model can be shipped as a lazily installed component, after P4H-009 settles index storage, measuring indexing time, memory and disk on the corpus, and precision on a set of questions against the existing searches.
