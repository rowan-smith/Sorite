# NF-022 — Extensions view, declarative contributions, web panels

**Task identifier:** NF-022. **Queue:** native frontend migration. **Priority:** P1.

## Objective

Extension user interface under ADR 0044 section 6: declarative contributions rendered natively, custom pages only in bounded web panels.

## Relevant architectural context

Extensions today are declarative (manifest format 3: commands, menus, keys, capabilities). The foundational review's recommendations on registration and view contributions are owner decisions. No executable extension runtime is chosen by this package.

## Dependencies and prerequisites

NF-021.

## Existing implementation to inspect or reuse

apps/desktop-web/src/workbench/Extensions.tsx; session-host extensions.rs; crates/ide-extensions (manifest, contracts.rs); docs/docs/architecture/extensions.md; docs/audits/platform/02-extension-architecture.md.

## Functional requirements

- Extensions view: list, enable, disable, details, contributed commands and capabilities.
- Contributed commands, menus and key bindings appear through the one command path.
- A fixed vocabulary for declared views (tree, list, table, form, status item, badge) only as far as the contracts in force define it; do not invent manifest fields ahead of the review.
- Web panels for extension pages on the preview host with: sandboxed content process, typed channel only, own data store, one process per extension at most, never a page shared with the workbench, first-party previews or another extension.
- The macOS arrangement for extension panels (in-process control with separate configuration, or isolated host in its own window) decided with a written security review.

## Architectural and integration requirements

- No in-process native extension user interface: no dynamic libraries, plugin ABI or contributed drawing code.
- Contributions cannot draw into or over a confirmation.

## Ownership and coordination

These touch code owned outside this queue. Follow the ownership table of the specification: write the request in the ledger, agree it, and do not change shared crates unilaterally.

- Manifest fields and contribution registration: foundational review (R-01, R-09, R-10) and the Phase 3 and Phase 4 extension packages (P4-035, P4-036).

## Performance and resource requirements

- Every queue, cache, job and buffer has a stated bound and overload behaviour.
- Nothing runs or polls while a view is hidden or the feature is unused; a hidden view builds nothing (assert with the model's counters).
- The editor never waits synchronously on a workspace service; every service call is asynchronous with cancellation, a pending state and a timeout.
- Measurements are advisory, recorded with the full conditions the specification lists (display resolution, scale, refresh rate, renderer, workload, physical or virtual); no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Untrusted extension content has an enforceable boundary on every platform; a platform where it cannot be established does not load extension pages.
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

- Port the test cases of the extensions tests to the Rust model; a case that no longer applies is removed with a reason in the ledger.
- UI tests without a display (kittest) for the main flows, including keyboard-only operation and the accessibility tree of the view.
- Scene or picture snapshots in both themes.
- Run against the synthetic slow and disconnecting workspace of NF-008: the view shows pending, stale and disconnected states and never blocks input.
- Real-window check on three systems in the deep tier.
- A hostile test page cannot reach the core, another panel's data or the file system on each platform.

## Measurable acceptance criteria

- Every line of the parity list for extensions is marked done with evidence, or carries an owner-accepted gap.
- The WebView workbench is unchanged and its tests still pass.
- No new warning, no skipped or weakened test.
- The per-platform boundary for extension content is documented with its evidence.

## Required documentation and ADR updates

- Extensions architecture page: where extension pixels come from.
- Ledger section for NF-022.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- macOS boundary adequacy is an open uncertainty; escalate rather than assume.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: architecture, extensions-and-theming, security, testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-022 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(022): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Shared contracts are defined by Phase 3A and built by the Phase 3 queue owner; this package consumes them and defines none. One security model with /docs/docs/architecture/platform/security-model.md (custom content and preview surfaces): an in-process WebView control, a browser subprocess, an isolated preview host and an enforceable sandbox are different things, and each surface states which it is. Untrusted executable extension content must have an enforceable boundary on every platform. Containment is never weakened to accommodate an embedding limitation: a separate window is an acceptable presentation fallback, and where containment cannot be enforced the feature is unavailable on that platform. Contributions rendered here come from the presentation registry and manifest format 4 (PF-010, PF-013); grants attach to the installation identity.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Depends additionally on UI-008. **Place: extension management is the Extensions page of the settings dialog (U16), with a registered tool window only if the parity list requires one; contributed views register on the activity bars.** Contributions (activity-bar entries, tool windows, settings pages, status items, notification sources) go through the presentation registry with default-hidden or contextual visibility so they never clutter the bars (U6, U11), carry extension attribution, and cannot exceed the contributor's grants. Capability status text closes the NF-011 gap.

## Amendment 2026-12-11: extension management

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/extension-management.md; ADRs 0070 to 0072; package EM-005). The Extensions view is built here, as agreed, from the core `ExtensionsView` contract (EM-004): compact toolbar with the query field, filter chips (trust, status, categories, tags), author and publisher pickers, sort menu and clear filters; list with trust badge and status; details with dependencies, dependents, permissions, provenance and enable/disable for the global and the workspace preference; consent given natively. The frontend renders only: lifecycle, enablement, filtering and sorting come from the core, as they do for the WebView list. Diagnostics columns arrive with EM-014 and EM-015.

## Amendment 2026-12-11: extension-specific settings (ADR 0074, accepted 2026-12-11)

Per EM-005 as amended: settings cog beside Enable/Disable only for extensions with visible settings; selecting it replaces the Extensions tool window's frame with that extension's settings, breadcrumb *Extensions > [name] > Settings* in the frame header, return restores query, filters, sort, selection and scroll; size and layout unchanged; independent scrolling; immediate apply; disabled extensions configurable without activation. Frame replacement and breadcrumb are a shared workbench navigation component; no modal; anchored popovers only for quick settings. The settings component and model (EM-004A) are shared with NF-023.

## Amendment 2026-12-11: owner clarifications (ADR 0074 accepted)

ADR 0074 accepted with clarifications: EM-004A is the prerequisite for the settings view; scope precedence with source shown and only declared scopes offered; reset removes overrides (theme-bound colours: the appearance override); no credentials in ordinary settings and none in search or diagnostics; disabled extensions configurable and previewable without activation; keyboard navigation, accessible colour controls and keyboard colour reordering; return to the Extensions list restores query, filters, sort, selection and scroll; frame replacement and breadcrumb stay a reusable component. No custom extension UI, runtime or replacement settings framework.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Note only, no change of scope: tab type descriptors, subject contexts, view badges and step progress arrive with ADR 0080 in Phase 4 (AW-002, AW-003). Views moved onto the presentation registry here should keep their placement free of per-view special cases so that AW-002 can extend the same path.
