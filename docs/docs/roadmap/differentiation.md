---
title: Differentiation assessment
---

# Differentiation assessment

The owner asked which capabilities could usefully distinguish Sorite, beyond predictive debugging. This page assesses each candidate and says where it sits in the plan.

:::info[Comparisons checked on 2026-12-18 (P4-001)]

The "comparable features elsewhere" column was written from general knowledge at planning time. P4-001 checked the entries against current public documentation on 2026-12-18; the results are in [verification](#verification) below. No candidate is claimed to be unique. Whether packages P4-030 to P4-032 stay, change scope or move to the backlog is the owner's decision at the first Phase 4 checkpoint.

:::

## Assessment

Ratings are low, medium or high. Cost is implementation cost on top of the foundations the roadmap already builds.

| Candidate | Comparable features elsewhere (to verify) | User value | Feasibility | Cost | Runtime cost | Decision |
|---|---|---|---|---|---|---|
| Transparent resource use and language-service control | Process and extension monitors exist in several editors; per-service budgets and unloading are less common | High | High | Low | Low when the view is closed | Phase 3 030; governance in P4H-010 |
| Evidence labels on every semantic result (authoritative, approximate, textual) | Most IDEs mix exact and textual results with limited labelling | High | High | Low | None | P4-002; applies everywhere |
| Impacted tests for a change | Commercial IDE editions and build systems offer test impact analysis, often for one ecosystem | High | Medium: good with per-test coverage, approximate otherwise | Medium | On demand | P4-024 |
| Change-impact analysis before commit or refactoring | Dependency and usage views are common; a combined pre-commit impact summary across languages is less so | High | Medium | Medium | On demand | P4-030: delivered as an experiment, measured precision about 8 % and recall about 50 % against co-changed files ([ledger](./phase-4-validation.md#p4-030-measurements)) |
| API and contract change analysis | Ecosystem tools exist (semver and API-compatibility checkers, OpenAPI and protobuf diff tools); IDE integration is uneven | Medium | Medium: host existing tools | Medium | On demand | P4-030 |
| Dependency upgrade impact | Update assistants and advisory views exist; usage-aware upgrade previews are less common | Medium | Medium | Medium | On demand | P4-030: delivered (experimental): versions and advisories from package answers, registry links, importing files; no API comparison between versions |
| Cross-language relationship navigation | Strong in some commercial IDEs for specific pairs (for example web frameworks, injected languages) | High for polyglot work | Medium to low per relation kind | High | Index cost | P4-015, limited to kinds with measured precision; [outcome](#outcome-p4-015) |
| Architecture and dependency visualisation with boundary rules | Diagram and architecture-rule tools exist, some as commercial editions or separate products | Medium | High for project level, medium for module level | Medium | Lazy | P4-031: delivered at project and package level (diagram, list, cycles, boundary rules as inspections); no module view |
| Code evolution and historical context | History, annotations and hotspot tools exist as extensions and separate services | Medium | High | Low to medium | On demand | P4-032: delivered (file and symbol history, frequency, co-change, review links; hosted review operations through bound previews); no coverage or profiler overlay |
| Performance-aware inspections | Analyser rules exist per language; linking profiler evidence to code is less common | Medium | Medium: needs profiles | Medium | On demand | Overlay in P4-032; analyser rules through P4-016; a dedicated feature is deferred |
| Evidence-driven AI tied to deterministic intelligence | AI assistants are widespread; strict separation of proven facts from model hypotheses, with citations that resolve, is a design stance rather than a feature others lack | High | High given P4-033 and P4-034 | Medium | Network and tokens, opt-in | P4-033: delivered (index-first context, confidence classes on every item, index tools for agents, injection corpus). P4-034: delivered (citation checks that flag fabricated files and names, evidence list per answer, review with evidence and hypothesis labels) |
| Context-aware development workflows | Vague as stated; overlaps task, run configuration and AI features | Unclear | Unclear | Unknown | Unknown | Deferred to the backlog until a concrete workflow is named |
| Predictive debugging (existing) | Time-travel and predictive debuggers exist for particular runtimes | High | Demonstrated in a small subset | Ongoing | Bounded worker | Phase 3 020; extended in P4-027 |

## Where Sorite can honestly differ

The strongest position is not one feature. It is a combination that the architecture already favours:

1. **Honesty of results.** Every answer says how it is known.
2. **Low, visible resource use.** Lazy services, budgets, and a monitor that shows the whole process tree.
3. **Change awareness.** Impact, affected tests and history at the moment of commit or refactoring, across languages.
4. **Deterministic first, AI second.** AI consumes the same evidence and cannot act outside reviewed transactions.

## Not pursued

Natural-language code search over embeddings, team analytics, and automatic architectural refactoring are left to the [backlog](./backlog.md#after-phase-5): each needs new infrastructure, and none is required for a dependable daily driver.

## Outcome: cross-language relationships (P4-015) {#outcome-p4-015}

Delivered (2026-12-21) as navigation with stated evidence, and automation only where measured. Build references (Cargo, MSBuild, Maven, CMake, npm) link projects both ways; generated code links to its protobuf, FlatBuffers or Thrift contract. On the dogfooding corpus (14 repositories) every reviewed build-reference edge was correct (Cargo: 122 of 124 confirmed by `cargo metadata`, the other 2 reviewed by hand), as were the 139 contract bindings found in Apache Arrow's generated code. Only build references are rewritten automatically, and only on a reviewed move; contract bindings stay approximate and navigation-only, and npm references stay review-only until the corpus has samples. Configuration-key bindings and FFI or P/Invoke declarations are not covered: no provider reports them reliably yet. This is narrower than the injected-language support of commercial IDEs, and is not claimed as unique; what Sorite adds is that every link says how it is known, and none is applied without evidence. Details: [validation ledger](./phase-4-validation.md#p4-015).

## Verification (2026-12-18) {#verification}

Checked against vendor documentation on 2026-12-18. "Page read" means the page was opened and read; "listing" means only that the vendor's documentation index lists such a page, so the detail is unconfirmed. Products change often; recheck before relying on any row.

| Candidate | What current documentation shows | Source | Effect on the plan |
|---|---|---|---|
| Resource use and service control | IntelliJ IDEA 2026.3 has an experimental Activity Monitor showing CPU per subsystem and plugin; it does not mention memory or external processes such as language servers. VS Code documents a Process Explorer for its own processes. | [Activity Monitor](https://jetbrains.com/help/idea/activity-monitor.html) (page read); [VS Code performance issues wiki](https://www.github.com/microsoft/vscode/wiki/Performance-Issues) (listing) | Confirmed: per-service budgets with the whole process tree, including language servers, are less common. Phase 3 030 stands; P4H-010 unchanged |
| Impacted tests | Visual Studio Live Unit Testing "automatically executes all impacted tests as you edit"; Enterprise edition only, .NET only (page updated 2025-10-30). | [Live Unit Testing](https://learn.microsoft.com/visualstudio/test/live-unit-testing-intro) (page read) | Confirmed as "exists for one ecosystem in a commercial edition". P4-024 stays, cross-ecosystem and labelled by basis |
| Predictive debugging | Rider 2026.3 and ReSharper have a predictive debugger: C# only, Unity not supported, 3,000 ms analysis limit by default. Time-travel debuggers exist for particular runtimes. | [Rider predictive debugger](https://jetbrains.com/help/rider/Predictive_Debugger.html) (page read); [ReSharper](https://jetbrains.com/help/resharper/Predictive_Debugger.html) (listing) | Confirmed. Sorite's six-ecosystem prediction (Phase 3 020) is broader, not unique. P4-027 stays |
| Architecture views and boundary rules | Visual Studio dependency diagrams validate code against layers, for C# and Visual Basic (page updated 2026-04-16; edition support on a separate page). IntelliJ IDEA documents module dependency diagrams, UML class diagrams and a Dependency Structure Matrix (2026.3). | [VS dependency diagrams](https://learn.microsoft.com/en-us/visualstudio/modeling/create-layer-diagrams-from-your-code) (page read); IntelliJ [module diagrams](https://www.jetbrains.com/help/idea/2026.3/project-module-dependencies-diagram.html), [DSM](https://www.jetbrains.com/help/idea/2026.3/dsm-analysis.html) (listing) | Confirmed: comparable features exist per ecosystem. P4-031 stays P2; recommend keeping it to project and package level unless the owner wants more |
| Cross-language relationships | IntelliJ IDEA 2026.2 documents language and reference injections (code in string literals, navigation into injected fragments). | [Language injections](https://www.jetbrains.com/help/idea/2026.2/using-language-injections.html) (listing) | Confirmed as strong for injected languages. P4-015 stays limited to relation kinds with measured precision |
| Code evolution and history | CodeScene offers IDE extensions for code health with hotspots and change coupling from version-control history; GitLens-style annotations are common. | [CodeScene IDE extension](https://codescene.com/product/integrations/ide-extension) (listing) | Confirmed as available through extensions and separate services. P4-032 stays P2 |
| Dependency upgrade and vulnerability impact | IntelliJ IDEA 2026.3 documents finding vulnerable and malicious dependencies (Package Checker). | [Package analysis](https://www.jetbrains.com/help/idea/2026.3/package-analysis.html) (listing) | Advisory views exist; usage-aware upgrade previews remain uncommon. P4-030 upgrade impact stays experimental |
| API and contract change analysis | Ecosystem checkers exist, for example cargo-semver-checks for Rust. | [cargo-semver-checks](https://github.com/obi1kenobi/cargo-semver-checks) (listing) | Confirmed: host existing tools (P4-030) |
| Evidence labels; evidence-driven AI; combined pre-commit impact summary | No vendor documentation was found that offers these as described; absence of evidence is not evidence of absence. | Search, 2026-12-18 | Kept as design stances, not claims of uniqueness |
