---
title: Phase 4E — First-party extensions
---

# Sorite — Phase 4E: first-party extensions

Status: **started on 2027-01-01**, when the owner accepted [Phase 4H](./phase-4h.md) ([decision](./phase-4h-validation.md#p4h-017-decided)). Requested on 2026-12-19. Phase 4E runs between Phase 4H and [Phase 5](./phase-5.md); Phase 5 starts after the owner accepts Phase 4E (P4E-900). The work queue is `/next-impl/phase-4e/`.

## Objective

Build focused, optional capabilities as **first-party extensions that Sorite ships itself**, rather than growing the core. Each extension appears in the Extensions view, can be enabled or disabled globally and per workspace, is configured through declared settings, and costs nothing measurable while disabled or unused.

The owner supplies extension ideas over time. Each idea becomes one package in the queue; the table below lists them as they arrive.

## Rules

- Extensions use only the approved platform: [ADR 0055](../adr/0055-extension-platform.md) and the Phase 3A contracts, format 5 metadata ([ADR 0070](../adr/0070-extension-metadata-classification-and-discovery.md)), bundled first-party extensions in the one registry ([ADR 0071](../adr/0071-first-party-functionality-as-bundled-extensions.md)), disable-is-dead and honest attribution ([ADR 0072](../adr/0072-extension-deactivation-enablement-and-resource-attribution.md)), decoration providers ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md)), declarative settings ([ADR 0074](../adr/0074-declarative-extension-settings.md)) and the source layout with its boundary test ([ADR 0078](../adr/0078-extension-source-layout.md)).
- **Bundled, compiled-in pattern only**, as `sorite.rainbow-brackets`, `sorite.rainbow-indents` and `sorite.ai` already do: a format 5 manifest and a Rust crate under `/extensions/<category>/<name>/`, statically linked, registered at the composition root, activated lazily.
- **No executable extension runtime** is chosen or depended on without the owner's separate approval after P4-036. A package that needs one is conditional and waits. Marketplace, signing, remote transport and external AI protocols stay separately gated.
- Views are native, on the unified UI components ([unified UI](./unified-ui.md)).
- A missing contract is recorded and proposed as the smallest change to the shared crate that owns it, never bypassed.
- Measurements against the Phase 4H baseline are advisory and never a CI gate.
- **Product documentation with real screenshots is a completion requirement**, as for every phase ([Phase-end product documentation](../development/product-documentation.md)).
- Owner-run and physical-hardware checks are deferred to FINAL-000 ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).

## Rules for performance and architecture {#performance-rules}

Set by the owner on 2027-01-01, when Phase 4H was [accepted](./phase-4h-validation.md#p4h-017-decided). What Phase 4H gained is kept, and the workloads of [its report](./phase-4h-validation.md#p4h-017) are the baselines throughout Phase 4E.

**Every extension for a language or framework shows that it:**

- costs next to nothing in start time and memory while inactive;
- starts only when needed, and has a limit on what it uses;
- ends correctly when it is turned off, and gives back what it held;
- uses the shared parsing, indexes, project models, execution and semantic providers;
- leaves no needless background process, second index or worker that runs all the time;
- behaves correctly in a workspace with several languages;
- is correct in each ability it offers, checked ability by ability.

**Measured:** the cost of each extension alone, and the cost of all of them together when many are installed and inactive. With an active language service the whole process tree counts, not only Sorite's own process.

**Limits:** no correctness is given up for less memory. No language gets an IDE architecture of its own, and no shared subsystem is built twice. The figures stay advisory; a regression is not carried on without the owner's acceptance.

## Conventions for an extension {#conventions}

Set by [P4E-001](./phase-4e-validation.md#p4e-001). `next-impl/phase-4e/README.md` holds the longer rules for the work itself.

| Subject | Rule |
|---|---|
| Place | `extensions/<category>/<name>/`: `extension.toml`, a crate if data alone is not enough, fixtures and tests |
| Id | `sorite.<name>`, and `sorite.<language>.<name>` for a framework of one language. It never changes afterwards. An extension that grows keeps its id |
| Category | An existing one. A new one is proposed when three extensions would use it |
| Crate | Depends on `ide-contracts` and `ide-language-api` only. A view with its own drawing is a built-in view of the desktop under the extension's id, its model in `ide-workbench` |
| Activation | On first use. `onStartup` only for data that the first screen needs |
| On at first | What shows local facts when asked. **Off** at first: what draws into the editor all the time, connects elsewhere, watches, or starts a tool. It is suggested for projects that fit |
| Tools | Declared with their role, versions, systems, feature and permissions. Missing ones are explained, never installed without asking |
| Answers about code | Asked from the host with the certainty and the scope that are needed. Labels such as approximate, partial and old are shown. No server, index or query of its own beside the shared ones |
| AI | Nothing of an extension reaches a model except through the existing context sources and their consent |

**Tests:** the manifest loads; every ability is checked against a known answer; turned off, nothing of it remains (`extension_disable`); the boundary tests; a workspace with several languages; an untrusted workspace; a file too large, damaged or cancelled midway; for meaning that a compiler decides, a comparison with the compiler on the shared fixtures.

**Figures:** inactive, active and turned off again, alone and with all others (`tools/perf/inactive_extensions.py`), against the [baseline](./phase-4e-validation.md#p4e-001-baseline). With a language server, its whole process tree.

**Documentation:** a page or section in the guides with real screenshots, limits and how to turn it off; settings in the reference; the matrix of languages; the catalogue of suggestions; a section in the [ledger](./phase-4e-validation.md).

## Packages

| Package | Extension | Owner idea | Status |
|---|---|---|---|
| P4E-001 | Baseline, contract gap review, conventions | Queue scaffolding | **Done** 2027-01-01 ([ledger](./phase-4e-validation.md#p4e-001)) |
| P4E-002 | Sorite Architecture (`sorite.architecture`): dependency graphs, architecture intelligence, boundary rules, metrics, export | 2026-12-19 | [Built in part](./phase-4e-validation.md#p4e-002); [what is left](./phase-4e-validation.md#p4e-002-left) |
| P4E-003 | Sorite API Studio (`sorite.api`): REST, GraphQL, gRPC and WebSocket clients, collections, environments, response comparison, contract-test runs (OpenAPI moved to P4E-017, Generate API Request to P4E-016) | 2026-12-19 | Planned; open decisions: fold in the HTTP client, private-network HTTP |
| P4E-004 | Sorite Code Health (`sorite.code-health`): dashboard of unused code, complexity, duplication, coverage and hotspots from Git history | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-004), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-004-left); [ADR 0125](../adr/0125-code-measures.md) proposed |
| P4E-005 | Sorite Security (`sorite.security`): security and supply-chain analysis built on established scanners and the existing dependency audits | 2026-12-19 | Planned; open decisions: first areas, tool catalogue |
| P4E-006 | Sorite Dev Environments (`sorite.environments`): environments, `.env` and configuration hierarchies, comparison, missing variables, credential references, run configuration integration | 2026-12-19 | Planned; open decisions: shared model with API Studio |
| P4E-007 | Sorite Data Tools (`sorite.data-tools`): JSON, XML, YAML/TOML, CSV, JWT, encoding, data diff and fixture generation, all local | 2026-12-19 | [Done but for XML](./phase-4e-validation.md#p4e-007-left); off until the owner decides |
| P4E-008 | Sorite Documentation (`sorite.documentation`): previews, broken links, outdated API docs, doc-to-symbol navigation, ADRs, changelogs, coverage | 2026-12-19 | [Built in part](./phase-4e-validation.md#p4e-008), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-008-left) |
| P4E-009 | Sorite Regex playground (extends `sorite.regex`): real engines per language, live matches, captures, substitutions, explanations, backtracking limits | 2026-12-19 | [Rust's engine done](./phase-4e-validation.md#p4e-009); the engines of other languages wait for [ADR 0121](../adr/0121-regex-engines-of-other-languages.md) |
| P4E-010 | Sorite Migrations (`sorite.migrations`): impact, preview, review and verify migrations with ecosystem tools and transactional refactoring; no autonomous mass refactoring | 2026-12-19 | Planned; open decision: first ecosystems |
| P4E-011 | Sorite Observability (`sorite.observability`): structured logs, OpenTelemetry traces, correlation, stack traces, exception grouping, debugger and container integration | 2026-12-19 | Planned; open decision: local OTLP receiver |
| P4E-012 | Sorite Binary Explorer (`sorite.binary-explorer`): symbols, size attribution, disassembly navigation, build-to-build comparison | 2026-12-19 | [First part built](./phase-4e-validation.md#p4e-012), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-012-left) |
| P4E-013 | Sorite Diagrams (`sorite.diagrams`): authored Mermaid, PlantUML, Graphviz, sequence, ER and C4 diagrams with live preview and export | 2026-12-19 | Waits for the owner: every way to draw needs a library or starts a program ([ADR 0126](../adr/0126-diagram-renderers.md)) |
| P4E-014 | Sorite Test Lab (`sorite.test-lab`): flaky tests, performance and coverage comparisons, dependencies, parameterised tests, mutation testing, impact | 2026-12-19 | [First part built](./phase-4e-validation.md#p4e-014), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-014-left) |
| P4E-015 | Sorite EF Core (`sorite.dotnet.efcore`): discovery, Migration Manager, safe migration operations with SQL preview, model explorer, ER diagrams, schema comparison, scaffolding (checkpoint) | 2026-12-19 | [Built without its database parts](./phase-4e-validation.md#p4e-015), off; **stops for the owner** |
| P4E-016 | Sorite ASP.NET Core (`sorite.dotnet.aspnet`): endpoint discovery and explorer, request generation, framework intelligence, OpenAPI association, approved runtime discovery (checkpoint) | 2026-12-19 | Planned |
| P4E-017 | Sorite OpenAPI (`sorite.openapi`): OpenAPI 3.0 to 3.2 intelligence, API Explorer, request generation, contract comparison, framework provider interface, code generation, contract validation (checkpoint) | 2026-12-19 | [Built, waits for the owner](./phase-4e-validation.md#p4e-017); left: code generation, example files, mock servers |
| P4E-018 | Sorite Kubernetes (`sorite.kubernetes`): connections, resource explorer, manifest intelligence, logs, terminals, port forwarding, reviewed operations, Helm and Kustomize (checkpoint) | 2026-12-19 | Planned; remote cluster connections approved 2026-12-19 (below) |
| P4E-020 | Sorite Messaging (`sorite.messaging`): Broker and Zenoh exploration, safe inspection, reviewed publishing/query/replay, message-flow and source navigation (P1) | 2026-12-19 | Planned; proposed scope; see package for open decisions; proposed checkpoint |
| P4E-021 | Sorite CI/CD (`sorite.cicd`): Pipeline intelligence, run/job graphs, logs/artifacts, failure-to-source navigation and reviewed actions (P1) | 2026-12-19 | Planned; proposed scope; see package for open decisions; proposed checkpoint |
| P4E-022 | Sorite Localization (`sorite.localization`): Translation tables, locale/fallback comparison, placeholder validation, navigation and reviewed key refactoring (P2) | 2026-12-19 | [Built](./phase-4e-validation.md#p4e-022), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-022-left) |
| P4E-023 | Sorite Query Profiler (`sorite.query-profiler`): Execution plans, operator metrics, comparisons, evidence-based tuning hints and optional ORM correlation (P2) | 2026-12-19 | Planned; proposed scope; see package for open decisions; proposed checkpoint |
| P4E-024 | Sorite Request Journey (`sorite.request-journey`): Evidence-aware static/observed request graphs, spans, database/message links and latency/source navigation (P2) | 2026-12-19 | Planned; proposed scope; see package for open decisions |
| P4E-025 | Sorite Protobuf (`sorite.protobuf`): Proto schema intelligence, descriptor navigation, compatibility and reviewed protoc/Buf code generation (P2) | 2026-12-19 | Planned; proposed scope; see package for open decisions |
| P4E-026 | Sorite Package Publisher (`sorite.package-publisher`): Package metadata, build/pack, artifact review and explicitly approved exact-artifact registry publication (P2) | 2026-12-19 | Planned; proposed scope; see package for open decisions; proposed checkpoint |
| P4E-027 | Sorite Colour Preview (`sorite.colour-preview`): Gutter and inline colour swatches, picker, palette and contrast (P1) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-027); on or off at first waits for the owner |
| P4E-028 | Sorite Debug Insights (`sorite.debug-insights`): Inline recorded execution timings, counts, branches and allocations (P1) | 2026-12-19 | [Built for what the source says](./phase-4e-validation.md#p4e-031), off; previews and the runtime inspector wait for the owner |
| P4E-029 | Sorite Gitignore Generator (`sorite.gitignore`): Project-aware ignore files and pattern explanations (P1) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-029); companion formats are a question |
| P4E-030 | Sorite Minecraft Development (`sorite.java.minecraft`): Version-aware Minecraft Java plugin/mod project setup and local test servers (P2) | 2026-12-19 | Planned; proposed scope; see package for decisions; proposed checkpoint |
| P4E-031 | Sorite React Explorer (`sorite.react`): Component explorer, isolated preview and runtime render inspector (P1) | 2026-12-19 | Planned; proposed scope; see package for decisions; proposed checkpoint |
| P4E-032 | Sorite Icon Preview (`sorite.icon-preview`): Inline SVG and supported icon-library previews (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-032); off until the owner decides |
| P4E-033 | Sorite Indent Guides (`sorite.rainbow-indents`): Extend Rainbow Indents with semantic scope-aware guides (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-033); off by default, as before |
| P4E-034 | Sorite Git Lens (`sorite.git-lens`): Inline blame, revision context and symbol history (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-034); off until the owner decides |
| P4E-035 | Sorite TODO Explorer (`sorite.todo-highlights`): Extend existing TODO Highlights into comment and task explorer (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-035); on by default, as before |
| P4E-036 | Sorite Bookmarks Plus (`sorite.bookmarks-plus`): Named bookmarks, groups and workspace navigation (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-036); off until the owner decides |
| P4E-037 | Sorite Image Inspector (`sorite.image-inspector`): Image dimensions, metadata, transparency and asset previews (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-037) for PNG, BMP, icons and SVG; drawing JPEG, GIF and WebP waits for a decision |
| P4E-038 | Sorite Font Inspector (`sorite.font-inspector`): Font previews, glyph exploration and missing-glyph diagnostics (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-038) for TTF, OTF, collections and WOFF; WOFF2 waits for a decision |
| P4E-039 | Sorite Project Scaffolder and File Templates (`sorite.scaffolding`): Framework-aware project wizard and contextual file templates (P1) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-039) for C#, Java, TypeScript, Python, Rust, C and C++; frameworks add theirs with their own packages |
| P4E-040 | Sorite Literal Hints (`sorite.literal-hints`): HTTP status, timestamp and unit hints (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-040); on or off at first waits for the owner |
| P4E-041 | Sorite Dependency Version Lens (`sorite.dependency-version-lens`): Inline declared/resolved/latest and advisory hints (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-041); off until the owner decides |
| P4E-042 | Sorite Resource Monitor Plus (`sorite.resource-monitor`): Detailed developer process, CPU/RAM, socket and port diagnostics (P2) | 2026-12-19 | Planned; proposed scope; see package for decisions |
| P4E-043 | Sorite Clipboard History (`sorite.clipboard-history`): Local bounded clipboard history and reviewed paste (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-043) |
| P4E-044 | Sorite Scratchpad (`sorite.scratchpad`): Temporary code, JSON, SQL and HTTP documents (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-044) |
| P4E-045 | Sorite CSS Explorer (`sorite.css-explorer`): Selectors, variables, design tokens and stylesheet relationships (P2) | 2026-12-19 | [Built](./phase-4e-validation.md#p4e-045), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-045-left) |
| P4E-046 | Sorite Accessibility Lens (`sorite.accessibility-lens`): Inline accessibility and contrast inspections (P2) | 2026-12-19 | [Built](./phase-4e-validation.md#p4e-046) for the source, off until the owner decides; [what is left](./phase-4e-validation.md#p4e-046-left) |
| P4E-047 | Sorite Game Development Tools (`sorite.game-development`): Game project and asset inspection, local run/debug workflows (P2) | 2026-12-19 | Planned; proposed scope; see package for decisions; proposed checkpoint |
| P4E-048 | Sorite Error Lens (`sorite.error-lens`): Inline diagnostic messages, severity and quick fixes (P1, proposed) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-048); on or off at first waits for the owner |
| P4E-049 | Sorite Coverage Lens (`sorite.coverage-lens`): Line and branch coverage overlays and associated tests (P1, proposed) | 2026-12-19 | [Built](./phase-4e-validation.md#p4e-049), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-049-left) |
| P4E-050 | Sorite Unicode Inspector (`sorite.unicode-inspector`): Invisible characters, suspicious code points and encoding inspection (P1, proposed) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-050); on or off at first waits for the owner |
| P4E-051 | Sorite Smart Paste (`sorite.smart-paste`): Context-aware indentation, escaping and format transformations (P2) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-051) |
| P4E-052 | Sorite Rainbow CSV (`sorite.rainbow-csv`): Column colours, CSV navigation, alignment and validation (P2, proposed) | 2026-12-19 | [Done but for alignment in the editor](./phase-4e-validation.md#p4e-052); off until the owner decides |
| P4E-053 | Sorite Network Detective (`sorite.network-detective`): DNS, TCP, TLS, proxy, port and connection diagnostics (P1, proposed) | 2026-12-19 | Planned; see package for decisions; proposed checkpoint |
| P4E-054 | Sorite Build Detective (`sorite.build-detective`): Build reports, timing, cache and incremental rebuild investigation (P1, proposed) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-054) for Cargo and MSBuild, off until the owner decides; [what is left](./phase-4e-validation.md#p4e-054-left) |
| P4E-055 | Sorite Crash Lab (`sorite.crash-lab`): Post-mortem dumps, symbol matching and source navigation (P1, proposed) | 2026-12-19 | [Done as a reader](./phase-4e-validation.md#p4e-055), off until the owner decides; no external debugger; [what is left](./phase-4e-validation.md#p4e-055-left) |
| P4E-056 | Sorite Memory Layout Explorer (`sorite.memory-layout`): Compiler-backed size, alignment, padding and ABI layouts (P2, proposed) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-056), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-056-left) |
| P4E-057 | Sorite Generated Code Explorer (`sorite.generated-code`): Macro expansions, source-generator output and origin navigation (P1, proposed) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-057), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-057-left) |
| P4E-058 | Sorite Hex Editor (`sorite.hex-editor`): Generic byte editing, search, offsets and binary diff (P2, proposed) | 2026-12-19 | [The part that reads is built](./phase-4e-validation.md#p4e-058), off until the owner decides; editing waits for the [owner's review](../adr/0124-byte-documents.md#questions) |
| P4E-059 | Sorite JSON Schema Studio (`sorite.json-schema`): Schema authoring, references, validation and sample generation (P1, proposed) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-059), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-059-left) |
| P4E-060 | Sorite Cucumber / Gherkin (`sorite.gherkin`): Feature files, step definitions, examples and BDD testing (P1) | 2026-12-19 | [Built](./phase-4e-validation.md#p4e-060) but for running scenarios, off until the owner decides; [what is left](./phase-4e-validation.md#p4e-060-left) |
| P4E-061 | Sorite Dependency Injection Explorer (`sorite.injection`): Cross-framework registrations, lifetimes and dependency graphs (P1, proposed) | 2026-12-19 | [Built](./phase-4e-validation.md#p4e-061), off until the owner decides |
| P4E-062 | Sorite Cron Studio (`sorite.cron`): Dialect-aware schedule validation and timezone-aware previews (P2) | 2026-12-19 | [Done in UTC](./phase-4e-validation.md#p4e-062); time zones wait for the owner's answer on a library |
| P4E-063 | Sorite Email Preview (`sorite.email-preview`): HTML/text email templates and local SMTP capture (P2, proposed) | 2026-12-19 | Planned; see package for decisions; proposed checkpoint |
| P4E-064 | Sorite Service Mocking (`sorite.service-mocking`): Local HTTP mocks, scenarios and contract-derived fixtures (P2, proposed) | 2026-12-19 | Planned; see package for decisions; proposed checkpoint |
| P4E-065 | Sorite Snapshot Testing (`sorite.snapshot-testing`): Golden-file, structured and visual snapshot review (P2, proposed) | 2026-12-19 | [Done](./phase-4e-validation.md#p4e-065), off until the owner decides; [what is left](./phase-4e-validation.md#p4e-065-left) |
| P4E-066 | Sorite Angular Explorer (`sorite.angular`): Components, templates, directives, services, routes and schematics (P2, proposed) | 2026-12-19 | Planned; see package for decisions; proposed checkpoint |
| P4E-067 | Sorite Vue Explorer (`sorite.vue`): Single-file components, props, emits, composables, slots and previews (P2, proposed) | 2026-12-19 | Planned; see package for decisions; proposed checkpoint |
| P4E-068 | Sorite Blazor Explorer (`sorite.blazor`): Razor components, parameters, routes and component relationships (P2, proposed) | 2026-12-19 | Planned; see package for decisions; proposed checkpoint |
| P4E-069 | Sorite Spring Boot (`sorite.java.spring`): Beans, injection, endpoints, configuration and application workflows (P2, proposed) | 2026-12-19 | Planned; see package for decisions; proposed checkpoint |
| P4E-070 | Sorite Django (`sorite.python.django`): Models, URL routing, templates, migrations and management commands (P2, proposed) | 2026-12-19 | Planned; see package for decisions; proposed checkpoint |
| P4E-071 | Sorite Aspire (`sorite.dotnet.aspire`): Distributed application topology, resources, health, traces and local orchestration (P2, proposed) | 2026-12-19 | Planned; see package for decisions; proposed checkpoint |
| P4E-072 | Language servers: Economy, Adaptive and Full modes, choice of provider for each ability, memory and idle life, C# across target frameworks. Shared parts, not an extension | 2027-01-01 | [First part done](./phase-4e-validation.md#p4e-072); runs before the first extension that needs a server |
| P4E-900 | Phase 4E acceptance (checkpoint) | Queue scaffolding | Planned |

P4E-019 is reserved for the previously proposed Terraform package; not counted as a planned extension until its specification is recorded.

## Checkpoints

| After package | Reviewed |
|---|---|
| P4E-015 | EF Core extension after validation (owner request) |
| P4E-016 | ASP.NET Core extension after implementation (owner request) |
| P4E-017 | OpenAPI extension (owner request) |
| P4E-018 | Kubernetes extension (owner request) |
| P4E-020 | Messaging: proposed external effects/security/contract review (confirm at P4E-001) |
| P4E-021 | CI/CD: proposed external effects/security/contract review (confirm at P4E-001) |
| P4E-023 | Query Profiler: proposed external effects/security/contract review (confirm at P4E-001) |
| P4E-026 | Package Publisher: proposed external effects/security/contract review (confirm at P4E-001) |
| P4E-028 | Debug Insights: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-030 | Minecraft Development: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-031 | React Explorer: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-039 | Project Scaffolder and File Templates: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-047 | Game Development Tools: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-053 | Network Detective: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-055 | Crash Lab: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-058 | Hex Editor: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-061 | Dependency Injection Explorer: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-063 | Email Preview: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-064 | Service Mocking: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-066 | Angular Explorer: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-067 | Vue Explorer: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-068 | Blazor Explorer: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-069 | Spring Boot: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-070 | Django: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-071 | Aspire: proposed contract/execution and validation review (confirm at P4E-001) |
| P4E-900 | Every extension against the exit criteria in `/next-impl/phase-4e/README.md`; end of Phase 4E |

The owner may add checkpoints as the queue grows; P4E-001 proposes them once the packages are known.

## Owner decisions

**2026-12-19: remote Kubernetes API connections (P4E-018).** The owner approved remote Kubernetes cluster connections through explicitly selected and authorised kubeconfig configurations, for local, remote, self-hosted and managed clusters. Connecting to a Kubernetes API is remote *service connectivity*, not remote *development*: it does not host a remote workspace, run remote language services or provide a general-purpose remote transport. Required: explicit connection approval and effective cluster identity verification; kubeconfig provenance validation and separate approval for credential plugins; TLS validation and RBAC enforcement; separate permissions for inspection, logs, terminals, port forwarding and mutations; extra safeguards for production and unclassified clusters; no automatic connections, credential execution or deployments; bounded watches, connection limits, cancellation and reclamation; reuse of Services and credential contracts; no agent-driven mutations. P4-039 is no longer a prerequisite for ordinary Kubernetes API connections; it still gates remote development, remote workspace hosting, SSH infrastructure and remote Docker connections. P4E-018 keeps its owner acceptance checkpoint.

## Open owner decisions

| Decision | Needed by |
|---|---|
| Default enablement of each extension where the package leaves it open | each package |

## Amendment 2026-12-23: contextual extension profiles and recommendations

Each first-party extension package adds or updates entries in the shared P4-035 [recommendation catalogue](../architecture/platform/extension-management.md#amendment-2026-12-23-contextual-extension-profiles-and-recommendations). P4E-001 establishes conventions; P4E-900 verifies generated matrices, coverage, UX, trust and catalogue-scale performance. Preserve canonical IDs and defaults; Minecraft project/run configuration and EF Core model/migration tools remain consolidated in P4E-030 and P4E-015 respectively. Recommendations are contextual, not mandatory installs. No phase order change.

## Amendment 2026-12-23: verified hybrid intelligence

P4E-001/900 apply [verified hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md#verified-hybrid-intelligence-differential-verification-and-capability-promotion) to intelligence-consuming extensions: shared eligible capability routing, authority/provenance/freshness, honest partial/unsupported state, no independent indexes or provider startup for cheap sufficient queries. Exercise disabled/unavailable and stale cases. Recommendation profiles are separate from resource modes.

## Amendment 2026-12-23: optional tooling and launched application monitor

P4E-001/900 require extension tool dependencies to use shared discovery-first provider/toolchain contracts, optional feature-scoped activation, approved catalogue provisioning and compatibility/version fallback. No extension-local installers or bundled external executables by default. P4E-042 Resource Monitor Plus extends P4-037A's run view and shared sampler, P4E-028 debug insights reuses run identity/timing/captures; no parallel telemetry. See [toolchains](../architecture/toolchains.md) and [resource monitor](../architecture/resource-monitor.md).
