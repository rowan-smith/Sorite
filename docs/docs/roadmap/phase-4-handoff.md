---
title: Phase 4 handoff
---

# Phase 4 handoff

The owner accepted Phase 3 on 2026-12-18 ([acceptance trace](./phase-3-acceptance.md#owner-final-acceptance)). This page collects everything Phase 4 inherits: the accepted revision, the standing rules, every carried requirement and approved deferral, known limitations and defects, and the architectural findings. P4-001 (Phase 3 reconciliation) starts from it.

Phase 4 has **not** started. It needs the owner's separate authorisation, as do a merge into `main`, tags, signing and any release.

## Accepted revision

| Item | Value |
|---|---|
| Final Phase 3 engineering acceptance revision | `29b47db9` on `claude/project-thread-yyz7ay` |
| Extended verification | `6890acc9`, run [50169233574](https://github.com/rowan-smith/Sorite/actions/runs/50169233574): every test and check job on Linux, Windows and macOS, the macOS and Windows real-tool slices and native workflows, all eight dev builds ([archives](./phase-3-acceptance.md#archives)) |
| Corrective run | `29b47db9`, run [50190652552](https://github.com/rowan-smith/Sorite/actions/runs/50190652552): Rust on all three systems, documentation build |
| Independent review | [Final sequence](./phase-3-independent-review.md#final-sequence): no blocker; FS-1, FS-2 and A-1 to A-6 corrected in `29b47db9` |
| History | Rewritten once on 2026-12-17 to the owner's identity ([record](./phase-3-acceptance.md#history-rewrite)); hashes in earlier evidence name pre-rewrite commits, mapped in `/evidence/history-rewrite-2026-12-17.txt` |
| Branches | `main` (unchanged at `77b2f939`) and `claude/project-thread-yyz7ay`. No tags |

Accepted scope: the Phase 3 features (001 to 039), Phase 3A platform foundations, the unified UI, the native frontend migration, cross-platform real-tool verification (MV-3), architectural isolation enforcement (ADR 0054 check over every subsystem), the Sorite rename, product documentation with real screenshots, the history rewrite, and the independent review with its corrections.

## Standing rules for every later phase

- **Verification policy ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).** No intermediate phase is gated on owner-run, hardware or physical-machine checks; they are deferred, not waived, to FINAL-000 at the end of Phase 5. Automated CI verification stays mandatory and is never weakened to get a pass.
- **Frontend roles.** The native workbench is the default desktop IDE. The WebView is the foundation for the browser and cloud IDE. Both stay buildable and tested on the shared core.
- **Product documentation ([requirement](../development/product-documentation.md)).** Every phase ends with updated usage guides and real screenshots of the application, and its acceptance trace has a Documentation row.
- **Names.** Sorite names only; `tools/ci/legacy_branding.py` fails CI on the earlier working name outside recorded history ([naming](../development/naming.md)).
- **Commits.** Owner identity (Rono) for every commit and merge; no AI attribution.
- **Real tools.** Mandatory real-tool suites fail when a tool is missing; macOS and Windows real tools run in the manual CI jobs (`real_tools_other_os`).

## Carried requirements and approved deferrals

| Item | Destination | Source |
|---|---|---|
| Production qualification: hardware performance, screen readers and accessibility, input methods, GPU, scaling and multi-monitor, physical install and launch, the owner-run kit, `x86_64-apple-darwin` on Intel (MV-5), Linux Secret Service unlock flows, the physical Windows console check | FINAL-000, end of Phase 5 | [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md), [hardware deferral](./phase-3-acceptance.md#hardware-deferral) |
| Real Java debugging and stepped Java prediction (java-debug listens on every interface; Sorite refuses it) | P4-026 | Review D2 |
| Independent binary reproducibility (MV-6) | P4H-012 | Owner decision 2026-12-17 |
| Performance attribution and hardening: startup, idle memory, binary size, per-subsystem attribution, advisory measurements (MV-7) | P4H-001, P4H-004, P4H-007, P4H-009, P4H-010, P4H-011 | [Owner decisions](./phase-3-acceptance.md#decision), [performance](./phase-3-acceptance.md#performance) |
| .NET language-server start under contention (Windows csharp-ls test runs on its own; 60 s limit unchanged) | P4H-010 (startup priority, adaptive initialisation, editing never blocked, contention benchmark), P4H-009 (bounded background concurrency) | [MV-3 limits](./phase-3-acceptance.md#mv-3-limits) |
| macOS IPC fuzz timeout (P2-8), intermittent | P4H-014 | [P2-8](./phase-3-acceptance.md#p2-8) |
| Extension web-panel containment on Windows and macOS (PV-13; panels refused there) | P4-036 | [ADR 0084 amendment](../adr/0084-preview-host-arrangement-per-platform.md) |
| JS/TS tests in the mixed workspace, and the subsystem-isolation allowances SI-1 to SI-7 | P4-040 | Review D1, RC-4 |
| SQL connections, introspection, execution, cancellation and results | P4-028, P4-029 (database approval) | MV-3 SQL decision |
| Documentation and screenshot improvements: light variants for 31 dark-only states; pictures for Artifacts, Project tool window, Setup and capabilities, Toolbar and Welcome; coverage, pull requests and a profiling run | Phase 4 documentation pass (P4-043 Documentation row) | Review A-5 |

## Platform-specific unsupported combinations

- .NET debugging on arm64 macOS: no netcoredbg build exists; Sorite reports the adapter as missing.
- UBSan with MSVC: MSVC has no UBSan; AddressSanitizer works.
- Rust debugging on Windows needs lldb-dap from LLVM 22 or later; LLVM 20.1.8 crashes on `scopes` for Rust frames.
- `x86_64-apple-darwin` builds are built on arm64 runners and never executed.

Full matrix: [MV-3](./phase-3-acceptance.md#mv-3-matrix). User-facing list: [limitations](./limitations.md).

## Known defects and findings not yet fixed

For P4-001 to triage into packages:

- Build and Test commands pick the first task of a kind (for example CMake's ASan configuration, or the npm `test` script) rather than asking or remembering a choice.
- jdtls 1.64 on JDK 21 writes an incubator warning to stdout, which breaks the LSP header; JDK 25 works.
- The Version Control window's "Refreshing the status…" note moves the change list under the pointer.
- On Linux without `libxkbcommon-x11`, the native build prints a raw panic before its own message (Phase 4H packaging).
- The status bar shows "Spaces: 4" on a two-space TypeScript file; macOS ⌘⇥ for Next Editor collides with the app switcher; the narrow HTTP panel hides the Preview tab; the merge editor's marker count needs checking ([limitations](./limitations.md#found-while-documenting-2026-12-17)).

## Architectural findings

- The ADR 0054 isolation check covers every `ide-core` subsystem, and new subsystems cannot escape it; seven cross-subsystem type uses are allowed with reasons and should move to neutral modules (SI-1 to SI-7, P4-040).
- Background work competes with language-server start on busy machines (the csharp-ls finding): startup priority and bounded concurrency are P4H-009 and P4H-010.
- Hosted CI capacity: macOS runners are often unavailable for 20 minutes or more, and Maven Central intermittently returns 429 or fails to resolve artifacts. Such failures are recorded as infrastructure, never as proof against intermittency.
- The other-OS real-tool jobs install their tools through `.github/actions/real-tools`, pinned by version and SHA-256, including LLVM 22.1.8 on Windows.
