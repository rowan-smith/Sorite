# UI-001 — Audit, feature inventory and baseline measurements

**Task identifier:** UI-001. **Queue:** unified UI integration. **Priority:** P0.

## Objective

Establish what exists, where it is reached today and what it costs, before any interface change. Every later package works from this inventory and compares against this baseline.

## Relevant architectural context

Unified UI U2, U18, U20, U22 step 1. The native application has a shell (NF-011) and whatever NF packages are complete at the start of this package; the WebView workbench is the frozen behavioural reference with the full feature set of the 013E freeze. The line-by-line parity list is in /docs/docs/roadmap/native-frontend-validation.md.

## Dependencies and prerequisites

The NF package in progress when the plan is adopted is complete. NF-009 (measurement harness).

## Existing implementation to inspect or reuse

The parity list and pending-verification table in native-frontend-validation.md; `ide_workbench::model::{views, commands, menus, palette, status}`; apps/desktop/src/*_ui.rs; apps/desktop-web/src/workbench (reference); the core command registry (PF-007) and presentation registry (PF-010); tools/native-frontend and the NF-009 workloads; phase ledgers for Phases 2, 2.5, 3 and 3A.

## Functional requirements

- Create the ledger /docs/docs/roadmap/unified-ui-validation.md and add it to the docs sidebar.
- **Feature inventory**, one line per implemented capability across all delivered phases: the commands behind it, its entry points today in the native application and in the WebView workbench, its state (working, partial, core only, unavailable), its target place in the unified shell (the placement table of unified-ui.md), and the package that moves it there.
- List separately: features with no native entry point yet, disconnected controls, duplicate entry points and duplicate implementations, and controls whose backing does not exist (Power Save Mode, invalidate caches, database, indexing state).
- **Baseline measurements** of the native application at this commit with the NF-009 harness, and of the WebView workbench as the reference: cold and warm start, idle memory, total memory with subprocesses, typing latency, panel switching, large-workspace navigation, search responsiveness, CPU while idle and during the heaviest background work that exists. Record every condition; label virtual-machine figures.
- Record the design reference: the prototype in docs/static/design/ (the owner's chosen reference; no sketches are needed), and every point where the reference and the repository disagree, as a question for the owner.
- From the inventory, draft the content of the settings **Experiments** page (owner decision 2026-12-11): experimental features that have a real switch, and planned features that are not implemented (database tooling, Power Save Mode, cache invalidation and others the audit finds), each with its state and the package that delivers it. NF-023 builds the page.
- Write a proposed ADR (next free number): the unified UI reference replaces the Architect values; the interface is delivered progressively on the native workbench; Phase 5 becomes the polish phase.

## Architectural and integration requirements

- No product code changes in this package except measurement workloads.
- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input (ADR 0044).
- The rules for every package in /docs/docs/roadmap/unified-ui.md#rules apply.
- Shared crates (`ide-core` and below) belong to the Phase 3 queue: write the request in the ledger, agree it with that owner, land it as agreed. Nothing here relaxes a guard test without the owner's approval.
- No new UI framework, rendering engine, plugin runtime or state-management dependency. A new dependency (font, icon set) needs the licence, maintenance and size review of docs/docs/development/dependencies.md and the owner's approval.

## Performance and resource requirements

- A hidden view builds and polls nothing; every list is virtualised; every history, queue and buffer has a stated bound.
- Record the U20 measures the package can affect against the UI-001 baseline, with the full conditions the native frontend specification lists. Numbers are advisory; never invented.

## Security and data-integrity requirements

- Workspace trust, per-root permissions and approvals stay enforced in the core. Trust, approval and extension-attribution chrome is never themeable, contributable or hidden by layout.
- No control invokes anything the command registry and the access classes (ADR 0053) would not allow.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI. Evidence is labelled CI runner, virtual machine or physical machine; missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No visual change.
- The WebView workbench (`apps/desktop-web`) is not changed.
- No mock data, simulated state or placeholder success message; the prototype is a visual reference only.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- A test that fails when a registered command has no line in the inventory, so the inventory cannot silently fall behind (generated list checked in CI, like the keyboard reference).
- The measurement workloads run in the harness on three systems in the deep tier.

## Measurable acceptance criteria

- Every registered command and every view of both frontends appears in the inventory with a target place or a recorded reason for having none.
- Baseline figures exist for every U20 measure, or the measure carries a recorded reason and a pending row.

## Required documentation and ADR updates

- unified-ui-validation.md; the proposed ADR; unified-ui.md corrected where the audit finds it wrong.

## Known risks and limitations

- The inventory is large; generate what can be generated from the registries and review the rest by area.
- Physical hardware is not available: figures are from runners and virtual machines and say so.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the README in this directory, this file, /docs/docs/roadmap/unified-ui.md (the sections this package names) and ADR 0044. Load only the skills named here: architecture, performance, documentation.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality.
- Run the checks of the queue README for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for UI-001 to /docs/docs/roadmap/unified-ui-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with conditions, inventory lines closed, pending verification rows, limitations and unverified behaviour.
- Commit as `ui(001): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
