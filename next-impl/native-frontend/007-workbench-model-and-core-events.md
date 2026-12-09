# NF-007 — Workbench model: views, docks, tabs, commands, menus, focus, core events

**Task identifier:** NF-007. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Complete the toolkit-free workbench model that every view is built on, with the behaviour of the WebView workbench's pure models and their tests.

## Relevant architectural context

The WebView workbench keeps its shell logic in pure TypeScript models (dock.ts, tabsModel.ts, commandModel.ts, keys.ts, roots.ts) over the core's `WorkbenchLayout`. The experiment has a small Rust model (docking through the core's layout, menus, focus, popup). The foundational architecture review recommends that the core emits typed change events (R-02), a registration rule for contribution points (R-01), one home for contract types (R-05), command handlers (R-07) and view and status contributions in the core (R-09); those decisions belong to the owner.

## Dependencies and prerequisites

NF-001.

## Existing implementation to inspect or reuse

`ide-workbench` workbench.rs; apps/desktop-web/src/workbench/dock.ts, tabsModel.ts, commandModel.ts, roots.ts and their tests; ADR 0033, ADR 0040; `ide_core::config::WorkbenchState`; docs/audits/platform/04-platform-contracts.md and 07-recommendations.md.

## Functional requirements

- View registry with ids, default docks and lazy construction; three docks; move, reorder, hide, reset, distraction-free; layout per workspace through the core.
- Editor groups and tabs: pin, reorder, drag between groups, reopen closed, splits.
- One command path with metadata, when-contexts and availability from the core; palette, menus, context menus, toolbar and keys all run it.
- Menus and popups as model state (open menu, highlighted item, anchor, placement), with keyboard walking.
- Focus regions and focus history; modal states (menu, dialog) trap focus.
- Views learn of changes through typed events from the core. Where the core does not yet emit an event the model needs, use an adapter inside `ide-workbench`, list it in the ledger as debt, and request the event.

## Architectural and integration requirements

- No toolkit types in the model.
- Do not pre-empt the foundational review: consume its decisions where made; where open, stay behind an adapter that can be removed.
- No change to shared crates without the ownership rule of the specification.

## Ownership and coordination

These touch code owned outside this queue. Follow the ownership table of the specification: write the request in the ledger, agree it, and do not change shared crates unilaterally.

- Core events (R-02), registration (R-01), contract types (R-05), command handlers (R-07), view and status contributions (R-09): owner decision on the review, implementation by the Phase 3 queue.

## Performance and resource requirements

- Every queue, cache, job and buffer has a stated bound and overload behaviour.
- Nothing runs or polls while a view is hidden or the feature is unused; a hidden view builds nothing (assert with the model's counters).
- The editor never waits synchronously on a workspace service; every service call is asynchronous with cancellation, a pending state and a timeout.
- Measurements are advisory, recorded with the full conditions the specification lists (display resolution, scale, refresh rate, renderer, workload, physical or virtual); no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust, per-root permissions, sharing rules and approvals stay enforced in the core; this package adds no path around them and keeps every prompt the WebView workbench has.
- Confirmations are first-party modal dialogs: worded by the asking code, Cancel by default, one at a time, refused in unattended runs.
- Untrusted input (file content, tool output, provider replies) is size-, depth- and time-bounded; fonts are never loaded from a workspace.
- No workspace-controlled code or configuration is executed without the execution permission.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI from this package on.
- Record which evidence comes from CI runners, virtual machines and physical machines; never claim a platform that was not exercised.
- Where physical hardware, a platform, assistive technology or a tester is unavailable, add a row to the pending verification table in the ledger and continue; do not block and do not claim.

## Exclusions and scope boundaries

- No general-purpose toolkit work: a widget the workbench needs is in scope; layout engines, styling systems and widget sets for their own sake are not. Stop and ask the owner if the package seems to need one.
- No change to the WebView workbench (`apps/desktop-web`) except fixes agreed with the Phase 3 owner; it stays the default, buildable and tested.
- No stand-alone feasibility investigation; a concrete blocker is investigated inside this package and reported.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Port every test case of the listed TypeScript models.
- Model tests run without a window; counters prove hidden views build nothing.
- Layout survives restart and is per workspace.

## Measurable acceptance criteria

- The three experiment slices' behaviours and the ported cases pass against one model.
- A list of adapters and requested core events is in the ledger.

## Required documentation and ADR updates

- Architecture page: workbench model.
- Note on ADR 0040 that its page-side model has a Rust successor (0040 itself is amended in NF-011).
- Ledger section for NF-007.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Open review decisions may change event and registration shapes; the adapter contains that.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: architecture, rust-engineering, unit-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-007 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(007): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Shared contracts are defined by Phase 3A and built by the Phase 3 queue owner; this package consumes them and defines none. Consumes core invalidations (PF-004), the command registry (PF-007) and the presentation registry (PF-010): the core says what exists, the workbench model says where it is. Delivery is bounded; on `Resync` the model pulls the area again. Until a PF package exists, use a local adapter marked for removal that names the PF package replacing it.
