# P4E-004 — Sorite Code Health (`sorite.code-health`)

**Task identifier:** P4E-004. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** "Sorite Code Health", supplied by the owner on 2026-12-19 03:30 UTC in the thread "Plan first-party extensions phase", with an illustrative dashboard mock (numbers in it are illustrative, not targets). Everything marked *Proposed* is the planner's.

## Objective

A dedicated dashboard for understanding codebase quality: combine existing inspections, coverage, complexity measurements and Git history to identify code that genuinely deserves attention. Particularly useful for legacy enterprise applications.

## Extension identity

- Id: `sorite.code-health`. Display name: Sorite Code Health. Category (ADR 0070): *Proposed* the same Architecture and Analysis category as `sorite.architecture` (P4E-002). Directory (ADR 0078): `/extensions/architecture/code-health/` (*Proposed*).
- Default enablement: *Proposed* enabled, disableable. Workspace enablement: yes.
- Activation: lazy, on opening the dashboard or a Code Health command. No background analysis while the dashboard has never been opened in the workspace.

## Owner requirements (from the mock and text)

- A dashboard for the workspace with summary tiles: **unused declarations**, **complex methods**, **duplicate code groups**, **recorded test coverage**.
- A **maintenance hotspots** list of files, each with its reasons, for example "High complexity · Frequent changes", "Low coverage · Frequent changes", "High complexity", "Duplicate logic".
- Combine **existing** inspections, coverage, complexity measurements and Git history.
- Identify code that **genuinely** deserves attention (signal over noise).

## Relevant architectural context and sources

| Signal | Source | State |
|---|---|---|
| Unused declarations | P4-017 dead code and unused dependencies; P4-016 inspection framework | Planned in Phase 4 |
| Recorded test coverage | P4-024 testing maturity and the Phase 3 coverage import | Delivered in part; "recorded" means the last imported coverage run, with its date, never estimated |
| Change frequency, co-change | P4-032 code evolution (includes an optional change-frequency overlay with profiler hotspots or coverage) | Planned in Phase 4 |
| Profiling hotspots | P4-025 | Planned in Phase 4 |
| Complex methods | No planned source. *Proposed:* provider-supplied metrics where the ecosystem's tool exposes them (for example Roslyn code metrics, clippy cognitive complexity, radon), otherwise a syntax-tree cyclomatic count labelled approximate | **Gap**, owner decision |
| Duplicate code groups | No planned source. *Proposed:* token-based clone detection over the index, bounded, labelled with its method | **Gap**, owner decision |

Shares the measurement and overlay code of `sorite.architecture` (P4E-002) where both need it; neither owns a second copy (*Proposed:* the shared part is a host contract, not an extension-to-extension dependency, per ADR 0078).

## Dependencies and prerequisites

P4E-001; P4-016, P4-017, P4-024, P4-025, P4-032; P4E-002 for shared metrics if it lands first. Missing sources make their tile "unavailable", never zero.

## Functional requirements

- Dashboard (native editor tab or tool window, unified UI components) with tiles for each signal, each linking to the full filtered list (inspections in the Problems panel, coverage view, history).
- Hotspots: files (and, where supported, methods or types) ranked by combining signals; every entry shows **which signals** put it there and their values, with provenance and freshness (for example "coverage from run on 2026-12-18"). *Proposed:* ranking is a transparent, documented ordering (for example number of independent signals above their thresholds, then change frequency), shown to the person; **no opaque composite health score** (consistent with the owner's rule for P4E-002).
- Thresholds configurable per workspace in a version-controlled file and through declared settings; sensible defaults.
- Scope filters: workspace, project, folder; exclude generated, vendored and test code by default (configurable).
- Trend over time where Git history allows (*Proposed:* compare with an earlier revision on request, read-only).
- Export the hotspot list as Markdown or CSV (*Proposed*).

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. Reads signals through published contracts (inspections, coverage, history, metrics); computes nothing the core already computes.
- Analysis runs off the UI and session owner threads, cancellable, generation-tagged, bounded; incremental on change; nothing while hidden.

## Security and data-integrity requirements

- No code execution, test runs, coverage runs, package restore or network access from opening or refreshing the dashboard; it uses recorded results only. Running a coverage or metrics tool is an explicit action under the existing execution permission.

## Exclusions and scope boundaries

- No automatic fixes or refactorings. No team or per-author analytics (backlog "After Phase 5" excludes team analytics). No invented scores.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip.
- Fixture workspace with known unused declarations, complex methods, duplicated blocks, coverage file and a scripted Git history: tiles and hotspots match expectations, each reason explained.
- Unavailable sources shown as unavailable; generated and vendored code excluded.
- Large repository bounds (dogfooding corpus): editing not blocked, cancellation works.

## Measurable acceptance criteria

- Every number on the dashboard traces to its source and date.
- Hotspots on the fixture are exactly the expected files with the expected reasons.
- Disabled or never opened: no background work attributable to the extension.

## Required documentation and ADR updates

- Product guide "Code Health" with real screenshots, light and dark, of a populated dashboard from the example workspaces (no illustrative numbers).
- ADR (next free number) only if complexity or duplicate detection adds a new analysis.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- Source for complexity (provider tools vs an approximate syntax-tree count).
- Whether duplicate-code detection is in scope (it is new analysis, not an existing service).
- Hotspot ranking: transparent ordering as proposed.
