# P5-006 — Project explorer: Project View, All Files and Open Files

**Task identifier:** P5-006. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Make the explorer project-aware by default, with honest fallbacks and independent, persistent views.

## Relevant architectural context

Phase 5 spec 4. The logical project model (P4-007) is exposed independently of the filesystem for this purpose.

## Dependencies and prerequisites

P5-005; P4-007 to P4-009.

## Existing implementation to inspect or reuse

Explorer components and file-operation commands; project model queries; ignore and generated-file classification.

## Functional requirements

- Toolbar order: Project View (layers), All Files (folder tree), Open Files (files), separator, Follow Active File (crosshair), spacer, Explorer Options (sliders); direct icon buttons, no dropdown; Collapse All and Close stay in the panel header.
- Project View: logical projects with source, tests, dependencies and configuration; polyglot workspaces; a folder-based fallback, labelled as such, where no project model exists.
- All Files: the physical tree with independent filters for hidden, ignored and generated files.
- Open Files: open documents grouped by project where possible.
- Follow Active File: persistent toggle, on by default; expands ancestors and scrolls minimally without taking focus or switching view; when off, the tree position is kept; a separate manual reveal command.
- Expansion, selection and scroll persist per view and workspace.
- Lazy enumeration for large trees.
- The explorer footer is removed.

## Architectural and integration requirements

- One tree component over different data sources; file operations use the existing transactions.

## Performance and resource requirements

- Large trees are virtualised; expanding a node enumerates only that node.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new project-model features.

## Required automated and manual tests

- Each view on the polyglot and large corpus entries.
- Follow behaviour with focus assertions.
- Persistence across restart.
- Screen-reader tree semantics.

## Measurable acceptance criteria

- Opening the large corpus entry shows the Project View without enumerating the whole tree, shown by counters.
- Follow Active File never moves focus, verified by test.

## Required documentation and ADR updates

- architect.md.
- guides.

## Known risks and limitations

- Ecosystems without a project model must fall back plainly.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, accessibility-testing, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-006 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(006): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: the project tool window with focused and all-files views (UI-007) on the logical project model (P4-007 to P4-009). Remaining here: polish and per-ecosystem review on the corpus. The Open Files view of the Architect direction is not part of the unified reference and is not built unless the owner asks for it.
