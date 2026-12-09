# PF-010: Presentation registry and declarative views

**Task identifier:** PF-010. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage B (directly after the 013E checkpoint). **Size:** L (estimate). **Audit recommendations:** R-01, R-09. **Decisions:** ADR 0051 (accepted); coordinates with ADR 0044.

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Move the list of what can be shown into the core. Views, activities and status items are defined today in the WebView page (`apps/desktop-web/src/workbench/dock.ts`, the `VIEWS` registry) and separately in egui. A contribution from anyone else has nowhere to register, and the native workbench would need a third copy. The core says what exists; the workbench model (`ide-workbench`, native frontend queue) says where it is.

## Prerequisites

- PF-004, PF-007 and PF-009 complete.
- Coordination with NF-007: agree the descriptor shapes before coding (rule 2 in the roadmap's coordination section).

## Scope and affected components

- `crates/ide-core` platform layer (new module); `crates/ide-core/src/session.rs` `WorkbenchLayout` (existing, stays the stored layout until NF replaces it).
- `apps/desktop-web/src/workbench/dock.ts`, status bar and rails in `App.tsx`; `apps/desktop-web/session-host/src/workbench.rs`.
- `apps/desktop` panels.
- Docs: extension-platform.md, shared-contracts.md.

## Architectural changes

- Descriptors, data only: view (id, title, icon name, default location hint, enablement, the capability that supplies its data, the invalidation that refreshes it, kind), status item (id, text and tooltip source, command, priority, alignment), activity (group of views), and settings page sections.
- View kinds: built-in (rendered by first-party code in each frontend, identified by id) and declarative (tree, table, list, form, text, Markdown) rendered by host components from capability results.
- The registry holds no layout, focus or visibility. A frontend or `ide-workbench` owns those.
- Removal of a registration marks `Invalidation::Presentation`.

## Implementation requirements

- Register every existing first-party view, activity and status item with its current id; the WebView page and egui read the list from the core and keep their built-in renderers.
- Define the declarative view data model: bounded rows and depth, paging, typed cells (text, number, badge, icon name, path, timestamp), actions as command ids with arguments, and no markup or script from the contributor.
- Implement one declarative kind end to end (recommended: tree) in the WebView page behind a test-only registrant, with keyboard navigation and accessible names, to prove the model. Other kinds are specified and left to the native frontend queue (NF-022) and P4-035.
- Text from contributors is rendered as text, length-bounded, with attribution of the origin shown by the host.
- A view with no visible instance causes no queries (lazy activation, existing invariant).
- Synthetic second registrant test.

## Migration and compatibility

- Existing view ids, default layout and stored layouts keep working; a snapshot of the view list is the oracle.
- WebView and egui receive only what is needed to read the list (fix-level change after the 013E freeze).
- NF-007 and NF-011 read the same registry; P5-005 and P5-013 consume it.

## Security and performance requirements

- Contributed strings can never be interpreted as markup, a link scheme other than an allow-list, or a command without registration.
- Safety-critical chrome (trust state, AI approval, extension attribution) is not contributable or themeable.
- Hidden views cost nothing; the registry holds descriptors only (budget B-3, B-4).
- Declarative data is bounded in rows, depth and bytes.

## Required tests and benchmarks

- Snapshot of registered views and status items; registration, removal and invalidation tests.
- Declarative tree: data limits, paging, keyboard and accessible-name checks (Vitest and the accessibility checks used by the workbench).
- Hostile registrant: oversized data, markup in strings, unknown commands.
- Idle memory with 0, 10 and 100 synthetic contributions.

## Acceptance criteria

- Both frontends build their view lists from the core registry.
- One declarative kind works end to end under test with hostile input contained.
- Shapes agreed with the native frontend queue and recorded in interfaces.md.

## Explicit non-goals

- No custom extension interface, no isolated views (Tier 3). Untrusted extension content needs an enforceable boundary (security model); nothing here weakens containment to fit an embedding limitation.
- No layout engine or docking changes.
- No design-system work (Phase 5).
- No new product views.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, extensions-and-theming, accessibility-testing, rust-engineering.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-010 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(010): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
