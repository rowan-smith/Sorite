# NF-023 — Appearance, settings, supporting files, development-environment settings

**Task identifier:** NF-023. **Queue:** native frontend migration. **Priority:** P1.

## Objective

Themes and settings natively, including the development-environment (toolchain) settings that exist at the 013E freeze.

## Relevant architectural context

theme.ts maps core themes to CSS variables; settings are edited as files with schema support; Phase 3 013A to 013E add toolchain discovery, requirements, managed installations and their settings views. The Architect design artefacts are not in the repository.

## Dependencies and prerequisites

NF-018.

## Existing implementation to inspect or reuse

apps/desktop-web/src/workbench/theme.ts, src/editor/decorations.ts; session-host appearance.rs; apps/desktop/src/style.rs; `ide-core` appearance and config; crates/ide-toolchains and whatever views 013D delivers; `ide-workbench` tokens.

## Functional requirements

- Theme tokens as data consumed by every native view and by the editor view's colours; light and dark; contrast rules.
- Token names chosen so that Phase 5 (P5-002) can replace values without renaming; if the Architect artefacts are still missing, keep neutral names and record the dependency.
- Settings: open, edit with schema completion and validation, apply without restart where the core allows.
- Development-environment settings and diagnostics as delivered by 013D at the freeze.
- Supporting-file features that have views (schema status, associations).

## Architectural and integration requirements

- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input. No view keeps state in egui memory that the model does not own.
- Views reach workspace services only through the core's interfaces and typed events: no local paths, `std::fs`, process handles or polling in the model or views (ADR 0044 section 7).
- Any text that can contain user content is shaped by the editor view's layout, not the toolkit's text engine.
- Every control is keyboard reachable and present in the accessibility tree with a role and a name.
- Shared crates (`ide-core` and below) are not changed unilaterally: write the request in the ledger and follow the ownership rules of the specification.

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

- Port the test cases of the appearance tests to the Rust model; a case that no longer applies is removed with a reason in the ledger.
- UI tests without a display (kittest) for the main flows, including keyboard-only operation and the accessibility tree of the view.
- Scene or picture snapshots in both themes.
- Run against the synthetic slow and disconnecting workspace of NF-008: the view shows pending, stale and disconnected states and never blocks input.
- Real-window check on three systems in the deep tier.
- Contrast check for both themes.

## Measurable acceptance criteria

- Every line of the parity list for appearance and settings is marked done with evidence, or carries an owner-accepted gap.
- The WebView workbench is unchanged and its tests still pass.
- No new warning, no skipped or weakened test.

## Required documentation and ADR updates

- Theming page.
- Ledger section for NF-023.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Token names fixed before the design artefacts arrive.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: rust-engineering, extensions-and-theming, visual-testing, accessibility-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-023 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(023): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. Depends additionally on UI-008. **Place: the settings dialog of U16, opened from the toolbar.** A searchable modal with the category list on the left and the page on the right: General; Appearance; Editor; Languages and frameworks; Extensions; Keymap; Build, execution and deployment; Debugger; Version control; Database; Terminal; AI assistance; Security and workspace trust; Performance; Advanced. A category appears only when settings exist for it. Scopes application, workspace, project and language, with the effective value and its origin shown. Validation, apply, cancel and reset; changes that need a restart say so. Language modules and extensions contribute pages through the configuration infrastructure; the development-environment settings are pages under Languages and frameworks and Build, execution and deployment. Settings appear in Search Everywhere. Theme changes preview live through the tokens of UI-002.

**Experiments page (owner decision 2026-12-11).** The last category of the settings dialog is Experiments. It lists experimental features, each with a real switch bound to real configuration and a statement of its state and known limits, and planned features that are not implemented yet, shown as unavailable with the package that delivers them and no control that pretends to work. Its content comes from the inventory of UI-001 and is updated by each package that delivers or adds such a feature. Trust, approval and security settings are never experiments.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. **Resolver seam only.** Depends on NF-R11 (the classification contract and built-in resolver, delivered by the Phase 3 queue owner before this package starts; ask for it as for NF-R10). Every native icon (explorer, tabs, quick open, search results, structure, completion, toolbar, activity bars) is drawn from the `IconRef` the resolver returns; extend the token lint so no view chooses an icon by item kind; the Appearance category shows colour theme and icon size from `[appearance]`. Build no mapping of your own: if the UI-008 file-type icon fix exists, replace it with the resolver here. No third-party packs, SVG or format 5 (P4-035). Acceptance: scenes unchanged apart from intended icons; no added I/O at startup; redraw on `Invalidation::Appearance`.

## Amendment 2026-12-11: rainbow extensions

Owner request after NF-013 (/docs/docs/roadmap/extension-management.md#amendment-after-nf-013; ADR 0073 accepted with clarifications; package EM-005B; both rainbow extensions disabled by default). Once EM-005B has landed, the appearance settings page lets the user customise the colour sequence of Rainbow Indents (`editor.indentNesting.1-6`, and the bracket roles if the owner wants them editable), within ADR 0065 layering and contrast checks. The editor renders the core's `Foreground` and `Guide` decorations; the frontend copy of the rainbow bracket algorithm (`ide-workbench` `rainbow_spans`) is retired in EM-005B.

## Amendment 2026-12-11: extension-specific settings (ADR 0074, accepted 2026-12-11)

Settings > Extensions > [name] embeds the same extension settings component and `ExtensionSettingsView` model as the Extensions tool window (NF-022, EM-005): groups, search, scopes, reset one, reset all with confirmation, validation messages, colour and colour-sequence controls bound to appearance roles (ADR 0065 overrides, not a second store) and host previews. The Settings > Extensions page lists extensions with visible settings.

## Amendment 2026-12-11: owner clarifications (ADR 0074 accepted)

ADR 0074 accepted with clarifications: EM-004A is the prerequisite for the settings view; scope precedence with source shown and only declared scopes offered; reset removes overrides (theme-bound colours: the appearance override); no credentials in ordinary settings and none in search or diagnostics; disabled extensions configurable and previewable without activation; keyboard navigation, accessible colour controls and keyboard colour reordering; return to the Extensions list restores query, filters, sort, selection and scroll; frame replacement and breadcrumb stay a reusable component. No custom extension UI, runtime or replacement settings framework.
