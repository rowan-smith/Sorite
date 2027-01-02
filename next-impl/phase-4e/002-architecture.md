# P4E-002 — Sorite Architecture (`sorite.architecture`)

**Task identifier:** P4E-002. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite Architecture — Extension Specification", supplied by the owner on 2026-12-19 03:28 UTC (project chat). The requirements below are the owner's specification, condensed without dropping any item; wording marked *Proposed* is the planner's.

## State (2027-01-02)

Built in part. What is there and what is left: /docs/docs/roadmap/phase-4e-validation.md#p4e-002 and `#p4e-002-left`. Open decisions are settled as proposed there, until the owner says otherwise: category `code-quality`, rules in the core, graph contract ADR 0123.

## Objective

Provide interactive architecture intelligence and dependency visualisation across supported language ecosystems using Sorite's shared project, indexing and semantic analysis infrastructure.

## Extension identity

- Id: `sorite.architecture`. Display name: Sorite Architecture. Category (ADR 0070): Architecture and Analysis (*Proposed* category id `architecture`; a new category needs the owner's confirmation under ADR 0070). Directory (ADR 0078): `/extensions/architecture/architecture/` (*Proposed*).
- Distribution: bundled first-party extension. Default enablement: **enabled by default, disableable** (owner). Workspace enablement: yes.
- Activation: lazy, on demand (opening the Architecture tool window, a diagram tab or one of the contextual commands).

## Owner requirements

### 1. Language support

Ecosystem-specific relationships through **one common graph contract**:

| Ecosystem | Relationships |
|---|---|
| Rust | Cargo workspaces, crates, package dependencies and features |
| .NET | Solutions, projects, project references, NuGet packages and assemblies |
| Java / Kotlin | Maven projects, Gradle modules and dependencies |
| JavaScript / TypeScript | Workspace packages, package dependencies and module imports |
| Python | Packages, distributions, environments and module imports |
| C / C++ | Build targets, libraries and include relationships |
| Polyglot | Verified cross-language and cross-project relationships |

Expose only relationships the relevant provider supports. Distinguish **declared, resolved, inferred and unavailable** information.

### 2. Dependency visualisation

Interactive graphs with: workspace, project, package and module scopes; direct, transitive and reverse dependencies; dependency path tracing; circular dependency detection; internal and external filtering; grouping and hierarchical expansion; version and dependency conflict indicators; node and edge inspection; navigation to source, manifests and declarations; search, zoom, pan, fit and focus; expandable neighbourhoods around the selection. Ecosystem-specific filters, including Rust features, .NET target frameworks and development or test dependencies.

### 3. Architecture intelligence

Graph projections from existing intelligence services: call hierarchies; type hierarchies and inheritance; interface implementations; layered architecture views; change-impact analysis; affected projects, symbols and tests; public API changes; dependency upgrade impact; historical architecture comparisons between Git revisions; architecture drift detection. Preserve provenance, confidence, completeness and freshness of every result. **Never represent inferred relationships as verified facts.**

### 4. Architecture boundary rules

Version-controlled constraints: allowed and forbidden dependencies; named layers and component groups; circular dependency restrictions; production and test dependency separation; project and module isolation. Violations integrate with existing inspections, the Problems panel, graph views and applicable change previews. **Reuse the authoritative rule evaluation of P4-031**; configuration schema validation and completion. **Rule evaluation stays independent of graphical visualisation.**

### 5. Metrics and overlays

Measurements: fan-in and fan-out; dependency depth; direct and transitive counts; circular dependency groups; version duplication; component change frequency; historical co-change. Optional overlays where supported: test coverage, profiling hotspots, code complexity, recent changes, architecture violations. **No invented composite health scores or unsupported measurements.**

### 6. Workbench integration

- Architecture tool window on the **right navigation rail** through the existing presentation registry.
- Interactive diagrams open as contributed editor-workspace tabs (AW generic tab types).
- Contextual commands from the Project, Dependencies, Search, Git and editor surfaces: Show Dependency Graph, Show Dependents, Trace Dependency Path, Analyse Change Impact, Show Architecture Violations, Compare Architecture.
- Node inspector: relationship details, metrics, provenance and navigation actions.
- Shared design tokens, components, command infrastructure and accessible controls.

### 7. Export

Selected graph scopes as SVG, PNG, JSON graph data and Graphviz DOT. Respect workspace permissions and disclose potentially sensitive exported information before writing.

### 8. Architecture and ownership

- Reuse: P4-007 to P4-009 (logical project models), P4-012 (semantic hierarchies), P4-016 (inspections), P4-024 and P4-025 (tests, coverage, profiling), P4-030 (change impact), P4-031 (architecture relationships and boundary rules), P4-032 (code evolution and historical relationships).
- The extension owns graph layout, rendering, interaction and visualisation-specific state. The shared core and language providers keep authoritative ownership of dependency information, semantic relationships, indexing and rule evaluation.
- **One language-independent graph engine.** No duplicated dependency discovery, semantic indexes or provider state.
- Approved extension architecture and runtime decisions only; **no separate runtime**.

### 9. Performance and resource efficiency

Lazy activation and graph construction; cancellable background layout; incremental updates driven by generation changes; bounded node, edge, cache and layout budgets; viewport culling and large-graph aggregation; progressive expansion instead of eager whole-tree rendering; no continuous polling; nothing while views are hidden; extension-owned resources released when disabled; editor responsiveness preserved. Measure startup overhead, idle memory, graph opening, layout time, interaction latency and resource reclamation on graphs of **100, 1,000, 2,000 and 10,000 nodes**; aggregate or limit gracefully beyond practical rendering budgets. Measurements are advisory (ADR 0098).

### 10. Security and accessibility

Preserve workspace trust, provider permissions and execution restrictions. **Graph queries never implicitly execute workspace code, restore packages or make network requests.** Keyboard navigation, accessible node descriptions, an equivalent tree or list view, colour-independent status indicators, light and dark themes.

## Implementation sequence (owner)

Slices, each its own commit `phase4e(002): …`:

1. Reconcile existing Phase 4 capabilities and extension contracts (see "Reconciliation" below).
2. Shared graph projections and layout infrastructure.
3. Dependency graphs and language-provider integration.
4. Navigation, filtering and dependency tracing.
5. Architecture rules and inspections.
6. Impact analysis, hierarchies and historical comparisons.
7. Metrics, overlays and export.
8. Performance, accessibility, security and extension lifecycle validation.

*Proposed:* an owner review after slice 3 (graph contract and layout engine) before slices 4 to 8 build on them.

## Reconciliation with Phase 4 (to settle in slice 1)

P4-031 (Phase 4, P2) already plans an interactive project and package graph with grouping, filtering, cycle highlighting and navigation, plus boundary rules with schema, completion and inspections. Phase 3 028 delivered a dependency graph view. To avoid building the visualisation twice:

- Rule evaluation, rule schema and violation inspections stay core work in P4-031 and are reused here unchanged.
- Whatever graph view P4-031 and Phase 3 028 deliver is the starting point of this extension's views; slice 1 lists what exists and moves visualisation-only code into `sorite.architecture` rather than duplicating it.
- **Open owner decision:** whether P4-031 limits its view to a minimal graph (and leaves the full visualisation to this package), or builds the view as planned and this package extends it. *Proposed:* P4-031 keeps its rule engine, graph data and a minimal accessible list view, and its interactive graph is built directly in the `sorite.architecture` crate so nothing is thrown away. The Phase 4 queue is not changed until the owner decides.

## Dependencies and prerequisites

P4E-001; P4-007 to P4-009, P4-012, P4-016, P4-024, P4-025, P4-030, P4-031, P4-032 delivered (or recorded as deferred, in which case the matching projection is marked unavailable, never faked); AW generic tab types (AW-001 to AW-003); EM-016.

## Existing implementation to inspect or reuse

Phase 3 028 dependency graph view; P4-007 project model; P4-003 index store and P4-002 fact model (provenance and confidence classes, ADR 0099); P4-031 rule engine; native Dependencies and Project views; docs screenshot harness.

## Contributions (proposed)

| Kind | Id | Notes |
|---|---|---|
| Tool window (right rail) | `sorite.architecture.view` | Graph scopes, rules, violations, node inspector |
| Editor tab type | `sorite.architecture.diagram` | Interactive diagram tabs |
| Commands | `sorite.architecture.showDependencyGraph`, `.showDependents`, `.traceDependencyPath`, `.analyseChangeImpact`, `.showViolations`, `.compareArchitecture`, `.export` | Contributed to Project, Dependencies, Search, Git and editor menus |
| Settings | `sorite.architecture.*` | Node and layout budgets, default scope, overlays |

## Architectural and integration requirements

- Bundled, compiled-in pattern (queue README). Depends only on host contract crates (ADR 0078 boundary test). Any contract the graph needs from the core (graph query, generations, provenance) is added to a shared contract crate by its owner, reviewed at the slice 3 stop.
- Colours and icons from appearance roles and icon packs (ADR 0065); settings declared (ADR 0074).
- Graph layout runs off the UI and session owner threads, cancellable, generation-tagged; stale results dropped.

## Security and data-integrity requirements

- No code execution, package restore or network access from any graph query, open or refresh. Export writes only to a path the person picks, never replacing a file silently, after showing what the export contains (paths, package names, versions).

## Exclusions and scope boundaries (owner)

General-purpose UML editing; diagram-driven code generation; automated architecture restructuring; runtime distributed-service topology discovery; autonomous dependency modifications; new compiler or semantic analysis engines. Record unsupported capabilities and proposed future enhancements for owner review.

## Required automated and manual tests

- Activation, disable-is-dead (visualisation resources released, core intelligence unaffected), workspace enablement, settings round trip.
- Per-ecosystem graph fixtures from the docs example workspaces; declared, resolved, inferred and unavailable labels.
- Cycle detection and rule violation fixtures (appear, then disappear when fixed); incremental update on workspace change without full rebuild.
- Synthetic graphs of 100, 1,000, 2,000 and 10,000 nodes: layout cancellation, aggregation, editing not blocked.
- Keyboard and list/tree equivalence; colour-independent indicators; light and dark.
- Export of each format; sensitive-information disclosure shown.
- No-network, no-execution sentinels on graph queries.

## Measurable acceptance criteria (owner)

- Supported ecosystems expose accurate dependency graphs.
- Graphs reflect workspace changes without unnecessary rebuilding.
- Dependency cycles and architecture violations are correctly identified.
- Large graphs remain navigable without blocking editing.
- All results retain provenance and confidence information.
- Disabling the extension releases visualisation resources without affecting core IDE intelligence.
- No additional startup or background activity attributable to unused visualisation functionality.
- Automated tests, compatibility matrices, documentation, screenshots and benchmark evidence are complete.

## Required documentation and ADR updates

- Product guide "Architecture and dependency graphs" with real screenshots, light and dark, per ecosystem where supported.
- Language compatibility matrices: an architecture column per ecosystem.
- Proposed ADR (next free number) for the graph contract and the core/extension ownership split.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- P4-031 overlap (above).
- New ADR 0070 category "Architecture and Analysis".
- Whether to add a review stop after slice 3.

**Stop for owner acceptance** at the end of this package (owner: "Stop for owner acceptance before proceeding to Phase 5"; this is folded into the P4E-900 checkpoint unless the owner wants a separate stop).

## From P4H-009 (2026-12-28): the rest of change impact maturity

Owner decision of 2026-12-23 (/docs/docs/roadmap/phase-4-validation.md#p4-034-owner), which keeps change impact experimental and off by default until a separate approval. P4H-009 put the likely files first (/docs/docs/roadmap/phase-4h-validation.md#p4h-009-impact-quality). Left:

- Replace names with verified symbol relations and compiler-backed evidence where a server or the symbol index can give them. Distinguish confirmed dependencies, approximate relations and possible effects on behaviour.
- Look into aliases, re-exports, overloads, dynamic dependencies and framework relations.
- Independently reviewed test cases beside the co-change stand-in.
- Precision, recall, latency and resource use for every supported language: so far only Python and Rust have projects with a history.
- The prefilter of the text index for the search for names (P4-030).
