# Phase 4E — First-party extensions: execution queue

Requested by the owner on 2026-12-19. Phase 4E is a phase of **extensions Sorite builds and ships itself as first-party support**. It sits between Phase 4H and Phase 5: it starts only after the owner accepts Phase 4H (P4H-017), and Phase 5 starts only after the owner accepts Phase 4E (P4E-900).

The owner sends extension ideas over time. Each idea becomes one package file in this directory, written from the owner's own words and the template in `TEMPLATE.md`. Nothing in this queue is implemented until the phase starts; adding a package is planning, not approval to build it early.

Canonical page: /docs/docs/roadmap/phase-4e.md. Evidence ledger: /docs/docs/roadmap/phase-4e-validation.md (created by P4E-001). Programme order and checkpoint protocol: /next-impl/README.md. This directory is a temporary operational queue; permanent documentation lives under /docs/docs/.

## Purpose

- Deliver focused, optional capabilities as bundled first-party extensions instead of growing the core: each one can be found, enabled, disabled and configured in the Extensions view like any other extension.
- Prove the extension platform from the inside. Every package uses the approved contracts; where a contract is missing, the package records the gap and proposes the smallest contract change rather than reaching into the core.
- Keep the core small and the resource budgets of Phase 4H intact: an extension that is disabled or unused costs nothing measurable.

## How packages build on the approved extension platform

Every package in this queue follows these accepted decisions. A package that cannot meet one stops and asks the owner.

| Decision | What it means here |
|---|---|
| [ADR 0055](/docs/docs/adr/0055-extension-platform.md) and Phase 3A contracts | Extensions talk to the host only through the published contracts, registries, events, access model and presentation registries. No cross-boundary host callbacks or handles, explicit size limits, bounded streams, typed errors |
| [ADR 0070](/docs/docs/adr/0070-extension-metadata-classification-and-discovery.md) | Format 5 manifest with full metadata and categories; trust (bundled, official, verified) is derived from provenance, never declared |
| [ADR 0071](/docs/docs/adr/0071-first-party-functionality-as-bundled-extensions.md) | First-party features are bundled extensions in the one registry, shown in the one Extensions view. No separate manager |
| [ADR 0072](/docs/docs/adr/0072-extension-deactivation-enablement-and-resource-attribution.md) | Disabled means dead: no registrations, processes, watchers, timers, tasks or caches. Global and workspace enablement, honest resource attribution (shared or unavailable rather than a fabricated number) |
| [ADR 0073](/docs/docs/adr/0073-editor-decoration-providers-and-nesting-colour-roles.md) | Editor decorations go through `sorite.decorations` providers and colour roles; omit output when uncertain; shared decoration budget |
| [ADR 0074](/docs/docs/adr/0074-declarative-extension-settings.md) | Settings are declared in the manifest and shown by the shared settings component; no custom extension UI and no second settings framework; no credentials in ordinary settings |
| [ADR 0078](/docs/docs/adr/0078-extension-source-layout.md) | Source lives in `/extensions/<category>/<name>/` (manifest, crate, fixtures, tests); the dependency boundary test applies; one workspace, one lockfile |
| [ADR 0065](/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md) | Colours and icons come from appearance roles and icon packs, never hard-coded |
| Credential store (ADR 0091) and AI isolation (ADR 0092) | Secrets only through the credential service; anything that calls an AI provider follows the AI isolation rules and the AI-off guarantees |

### The bundled, compiled-in pattern

Until the owner approves an executable extension runtime, every Phase 4E extension uses the pattern already proven by `sorite.rainbow-brackets`, `sorite.rainbow-indents` (`/extensions/editor/rainbow/`) and `sorite.ai`:

- a format 5 manifest and a Rust crate under `/extensions/<category>/<name>/`, statically linked into the product and registered at the composition root;
- contributions (commands, views, settings, decorations, providers, tool windows) registered through the host registries, activated lazily on first use, and removed completely on disable;
- views built natively on the unified UI components (ADR 0044, /docs/docs/roadmap/unified-ui.md); the WebView frontend receives what the shared core provides and is never restyled;
- enabled or disabled by default as the package states, with the owner's decision recorded when it is not obvious.

**No executable extension runtime** (WASM, dynamic libraries, supervised subprocess extensions or a JavaScript host) is chosen, prototyped or depended on in this queue without the owner's separate approval after P4-036. A package that would only make sense with such a runtime is written as conditional and waits, as EM-017 and DS-023 do. Marketplace, signing, remote transport and external AI protocols stay separately gated.

## Entry criteria

- The owner has accepted Phase 4H (P4H-017) and authorised Phase 4E.
- Extension management Stages B and C (EM-007 to EM-016) are complete, so format 5, enablement scopes, the disable contract, diagnostics and resource attribution exist.
- At least one owner-supplied package is in this directory besides P4E-001 and P4E-900. If none has arrived when Phase 4H is accepted, the owner decides whether to run 4E or skip to Phase 5.

## Exit criteria

- Every package is complete or explicitly deferred or dropped by the owner.
- Every extension is listed in the Extensions view with complete format 5 metadata, can be enabled and disabled globally and per workspace, and passes the disable-is-dead test (no residual registrations, processes, watchers, timers, tasks or caches).
- The ADR 0078 boundary test passes: no extension depends on the core or on another extension.
- Resource cost of each extension, disabled and enabled, is measured against the Phase 4H baseline with environment recorded; no regression is carried without the owner's acceptance.
- Full CI, including the extended tier on Linux, macOS and Windows, is green at the acceptance commit; automated security review of each extension's data flows is recorded.
- **Product documentation with real screenshots is complete for every extension delivered**, as [Phase-end product documentation](/docs/docs/development/product-documentation.md) requires of every phase: a workflow-organised page per extension (what and why, where, how, shortcuts, configuration, examples, support, limits) with real screenshots of the native app from the automated screenshot harness, light and dark, populated states, nothing fabricated. The acceptance trace says so.
- Owner-run and physical-hardware checks are listed in FINAL-000 (ADR 0098), not waited on.

## Worker protocol

1. Read AGENTS.md, /.skills/README.md, this README and **only the lowest remaining numbered file** in this directory, then the ADRs above and the skills the file names.
2. Check the file's dependencies against the ledgers and the code. The repository is the source of truth: reuse what exists, do not repeat delivered work, and do not assume planned work was delivered.
3. Implement the smallest cohesive slice that meets every requirement in the file, with error paths, tests, the extension's product documentation page and its screenshots. Record significant decisions as proposed ADRs using the next free ADR number at the time of writing.
4. Run the checks below and record exact commands and real outcomes in the ledger. Never invent a result. Never weaken a test or a security control to pass.
5. Commit as `phase4e(NNN): …` and delete the completed file and its line below in the same commit. A blocked package keeps its file with a blocker note; stop work that depends on it and tell the owner.
6. Stop at every checkpoint marked below and wait for the owner. No merge to main, force push, tag, release, signing or publication.

## Checks

- Rust: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates (flags as CI uses them); the ADR 0078 extension boundary test.
- Each extension: activation, deactivation (disable-is-dead), workspace enablement, settings round trip and AI-off tests where relevant.
- Native views: the native UI test harness, light and dark; the docs screenshot harness (/docs/docs/development/product-documentation.md).
- Classify new test targets in `tools/ci/test-tiers.toml`; real tools and other operating systems run in the extended tier at checkpoints.
- Docs: `cd docs && npm ci && npm run build`. Never commit generated output.
- Performance numbers are advisory and are never a CI, merge or release gate. Deterministic resource-safety checks may gate.

## Checkpoint protocol

The programme protocol in /next-impl/README.md applies. In addition, at each checkpoint here record per extension: default enablement, disabled and enabled resource cost against the Phase 4H baseline, the disable-is-dead evidence, any contract gaps found and how they were resolved, and the documentation pages and screenshots delivered. When a package adds or changes a contract in a shared crate, the checkpoint reviews it before another package builds on it. The owner may add a checkpoint after any package when the queue grows.

## Adding a package (for whoever records an owner idea)

1. Copy `TEMPLATE.md` to the next free number (`002-<slug>.md`, `003-<slug>.md`, …; 900 stays last). Numbers follow the order ideas arrive unless the owner orders them.
2. Fill it from the owner's words. Quote or link the owner's message; mark everything you inferred as a proposal. Name the extension id (`sorite.<name>`), category and directory, default enablement, dependencies on other packages, and any open owner decisions.
3. Add a line under "Order" below and a row on /docs/docs/roadmap/phase-4e.md.
4. Planning commits touch only this directory and the roadmap page (`phase4e(plan): …`).

## Order

- 002: Sorite Architecture, `sorite.architecture` (`002-architecture.md`; depends: P4E-001; P4-007 to P4-009, P4-012, P4-016, P4-024, P4-025, P4-030 to P4-032; AW-001 to AW-003)
- 003: Sorite API Studio, `sorite.api` (`003-api-studio.md`; depends: P4E-001; P4-015, P4-020 to P4-023; P4E-017 slice 1; OpenAPI and Generate API Request moved to P4E-017 and P4E-016)
- 004: Sorite Code Health, `sorite.code-health` (`004-code-health.md`; depends: P4E-001; P4-016, P4-017, P4-024, P4-025, P4-032; shares metrics with P4E-002)
- 005: Sorite Security, `sorite.security` (`005-security.md`; depends: P4E-001; Phase 3 029 audits (ADR 0086); P4-016)
- 006: Sorite Dev Environments, `sorite.environments` (`006-dev-environments.md`; depends: P4E-001; run configurations (ADR 0063); DS queue for container services; P4E-003 for the shared environment model)
- 007: Sorite Data Tools, `sorite.data-tools` (`007-data-tools.md`; depends: P4E-001)
- 008: Sorite Documentation, `sorite.documentation` (`008-documentation.md`; depends: P4E-001; P4-016, P4-032; P4E-003 for OpenAPI)
- 009: Sorite Regex playground, extends `sorite.regex` (`009-regex-playground.md`; depends: P4E-001; P4-023 Rust matching)
- 010: Sorite Migrations, `sorite.migrations` (`010-migrations.md`; depends: P4E-001; P4-013, P4-014, P4-019, P4-030; ADR 0086)
- 011: Sorite Observability, `sorite.observability` (`011-observability.md`; depends: P4E-001; DS-009 for container logs; P4E-003 for request correlation)
- 012: Sorite Binary Explorer, `sorite.binary-explorer` (`012-binary-explorer.md`; depends: P4E-001; Phase 3 artifact inspection; P4-025 for hotspot overlay)
- 013: Sorite Diagrams, `sorite.diagrams` (`013-diagrams.md`; depends: P4E-001; NF-021 preview host; P4E-002 rendering components)
- 014: Sorite Test Lab, `sorite.test-lab` (`014-test-lab.md`; depends: P4E-001; P4-024, P4-030; P4E-002 graph components)
- 015: Sorite EF Core, `sorite.dotnet.efcore` (`015-efcore.md`; depends: P4E-001; P4-020, P4-007 to P4-009; P4-028/029 and DS Stage A for database-connected slices; P4E-002 for diagrams)
  - **Checkpoint: stop for owner review** (owner: stop for acceptance after validation).
- 016: Sorite ASP.NET Core, `sorite.dotnet.aspnet` (`016-aspnet.md`; depends: P4E-001; P4-020, P4-016; P4E-017 slice 1)
  - **Checkpoint: stop for owner review** (owner: stop for acceptance after implementation).
- 017: Sorite OpenAPI, `sorite.openapi` (`017-openapi.md`; depends: P4E-001; P4-023; defines the API contract provider interface used by P4E-003 and P4E-016, so it is scheduled before them)
  - **Checkpoint: stop for owner review** (owner: stop for acceptance).
- 018: Sorite Kubernetes, `sorite.kubernetes` (`018-kubernetes.md`; depends: P4E-001; DS Stages A to C; P4-023; remote Kubernetes API connections approved by the owner 2026-12-19, no P4-039 prerequisite)
  - **Checkpoint: stop for owner review** (owner: stop for acceptance).
- 019: Reserved for previously proposed Terraform (not yet recorded; no implementation authorised by reservation).
- 020: Sorite Messaging, `sorite.messaging` (`020-messaging.md`; P1; depends: P4E-001; DS Stage A; P4-007–009/012/016; optional P4E-002/007/011/025)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 021: Sorite CI/CD, `sorite.cicd` (`021-cicd.md`; P1; depends: P4E-001; Phase 3 037; P4-023/024/030/032; optional P4E-002/014)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 022: Sorite Localization, `sorite.localization` (`022-localization.md`; P2; depends: P4E-001; P4-007–009/013/014/016/023)
- 023: Sorite Query Profiler, `sorite.query-profiler` (`023-query-profiler.md`; P2; depends: P4E-001; P4-028/029 gated; DS Stage A where applicable; optional P4E-002/015)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 024: Sorite Request Journey, `sorite.request-journey` (`024-request-journey.md`; P2; depends: P4E-001; P4E-002/003/011/016; P4-007–009/012/024/025/030; after 020/023/025 where delivered; P4E-015 optional)
- 025: Sorite Protobuf, `sorite.protobuf` (`025-protobuf.md`; P2; depends: P4E-001; P4-007–009/013/014/023/030; optional P4E-003/020 consumers)
- 026: Sorite Package Publisher, `sorite.package-publisher` (`026-package-publisher.md`; P2; depends: P4E-001; P4-007–009/024/037; ADR 0091; optional P4E-005/008)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 027: Sorite Colour Preview, `sorite.colour-preview` (`027-colour-preview.md`; P1; depends: P4E-001; P4-023; ADR 0073; EM-016; optional P4E-045/046)
- 028: Sorite Debug Insights, `sorite.debug-insights` (`028-debug-insights.md`; P1; depends: P4E-001; P4-025/026/027; AG production gates; ADR 0073; optional P4E-011)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 029: Sorite Gitignore Generator, `sorite.gitignore` (`029-gitignore.md`; P1; depends: P4E-001; P4-007–009/013/023; EM-009)
- 030: Sorite Minecraft Development, `sorite.java.minecraft` (`030-minecraft.md`; P2; depends: P4E-001; P4-009/021/037; P4E-039 scaffolding contract; ADR 0063; optional DS local services)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 031: Sorite React Explorer, `sorite.react` (`031-react.md`; P1; depends: P4E-001; P4-021/023/025/026; P4E-039 scaffolding; optional P4E-002/044/046)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 032: Sorite Icon Preview, `sorite.icon-preview` (`032-icon-preview.md`; P2; depends: P4E-001; P4-023; ADR 0073; NF-021; optional P4E-037)
- 033: Sorite Indent Guides, extends `sorite.rainbow-indents` (`033-indent-guides.md`; P2; depends: P4E-001; ADR 0073; EM-005B/016; P4-023)
- 034: Sorite Git Lens, `sorite.git-lens` (`034-git-lens.md`; P2; depends: P4E-001; EM-009; P4-032; P4-023; ADR 0073)
- 035: Sorite TODO Explorer, extends `sorite.todo-highlights` (`035-todo-explorer.md`; P2; depends: P4E-001; P4-004–006/023; ADR 0073; EM-016)
- 036: Sorite Bookmarks Plus, `sorite.bookmarks-plus` (`036-bookmarks-plus.md`; P2; depends: P4E-001; P4-010/023/032; existing bookmark and session state if delivered)
- 037: Sorite Image Inspector, `sorite.image-inspector` (`037-image-inspector.md`; P2; depends: P4E-001; NF-021; P4-023; shared asset decoder contract)
- 038: Sorite Font Inspector, `sorite.font-inspector` (`038-font-inspector.md`; P2; depends: P4E-001; NF-021; P4-023; shared asset decoder/rendering)
- 039: Sorite Project Scaffolder and File Templates, `sorite.scaffolding` (`039-scaffolding.md`; P1; depends: P4E-001; P4-007–009/013/020–023/037; existing project creation and live templates)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 040: Sorite Literal Hints, `sorite.literal-hints` (`040-literal-hints.md`; P2; depends: P4E-001; P4-002/023; ADR 0073; optional P4E-016/017)
- 041: Sorite Dependency Version Lens, `sorite.dependency-version-lens` (`041-dependency-version-lens.md`; P2; depends: P4E-001; P4-007–009/030; Phase 3 audits ADR 0086; optional P4E-005/010)
- 042: Sorite Resource Monitor Plus, `sorite.resource-monitor` (`042-resource-monitor.md`; P2; depends: P4E-001; Phase 3 030; P4H-010; EM-015; P4-010; DS shared services)
- 043: Sorite Clipboard History, `sorite.clipboard-history` (`043-clipboard-history.md`; P2; depends: P4E-001; P4-023; ADR 0091/0092; native clipboard service)
- 044: Sorite Scratchpad, `sorite.scratchpad` (`044-scratchpad.md`; P2; depends: P4E-001; P4-010/023; NF-021; optional P4E-003/007; P4-028/029 gated for SQL)
- 045: Sorite CSS Explorer, `sorite.css-explorer` (`045-css-explorer.md`; P2; depends: P4E-001; P4-021/023; optional P4E-027/031; existing CSS language services)
- 046: Sorite Accessibility Lens, `sorite.accessibility-lens` (`046-accessibility-lens.md`; P2; depends: P4E-001; P4-016/021/023; optional P4E-027/031/045; existing test/preview services)
- 047: Sorite Game Development Tools, `sorite.game-development` (`047-game-development.md`; P2; depends: P4E-001; P4-007–009/023/026/037; P4E-039; optional P4E-037/038; existing toolchain/run services)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 048: Sorite Error Lens, `sorite.error-lens` (`048-error-lens.md`; P1; depends: P4E-001; P4-016/023; ADR 0073)
- 049: Sorite Coverage Lens, `sorite.coverage-lens` (`049-coverage-lens.md`; P1; depends: P4E-001; P4-024/023; ADR 0073; P4E-014 shared coverage comparison)
- 050: Sorite Unicode Inspector, `sorite.unicode-inspector` (`050-unicode-inspector.md`; P1; depends: P4E-001; P4-023; P4-016; ADR 0073; P4E-007 optional)
- 051: Sorite Smart Paste, `sorite.smart-paste` (`051-smart-paste.md`; P2; depends: P4E-001; P4-023/013; native clipboard; optional P4E-007/043)
- 052: Sorite Rainbow CSV, `sorite.rainbow-csv` (`052-rainbow-csv.md`; P2; depends: P4E-001; P4-023; ADR 0073; P4E-007 CSV parsing contract)
- 053: Sorite Network Detective, `sorite.network-detective` (`053-network-detective.md`; P1; depends: P4E-001; DS Stage A; P4E-042; ADR 0091; existing HTTP client and process supervision)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 054: Sorite Build Detective, `sorite.build-detective` (`054-build-detective.md`; P1; depends: P4E-001; P4-007–009/025/037; P4E-021 optional; existing task/toolchain and artifact services)
- 055: Sorite Crash Lab, `sorite.crash-lab` (`055-crash-lab.md`; P1; depends: P4E-001; P4-012/026; P4E-012; existing debugger/artifact/toolchain services; AG gates unchanged)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 056: Sorite Memory Layout Explorer, `sorite.memory-layout` (`056-memory-layout.md`; P2; depends: P4E-001; P4-002/012/022/025/026; P4E-012 optional; AG-014 evidence)
- 057: Sorite Generated Code Explorer, `sorite.generated-code` (`057-generated-code.md`; P1; depends: P4E-001; P4-012/022/026; AG-014; existing compiler listing and generated source providers)
- 058: Sorite Hex Editor, `sorite.hex-editor` (`058-hex-editor.md`; P2; depends: P4E-001; P4-013/023; existing ide-artifacts; P4E-012; document and diff services)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 059: Sorite JSON Schema Studio, `sorite.json-schema` (`059-json-schema.md`; P1; depends: P4E-001; P4-023 schema engine; P4E-007; P4E-017; P4-013)
- 060: Sorite Cucumber / Gherkin, `sorite.gherkin` (`060-gherkin.md`; P1; depends: P4E-001; P4-011/013/016/024; existing test runners; P4E-039 optional)
- 061: Sorite Dependency Injection Explorer, `sorite.injection` (`061-dependency-injection.md`; P1; depends: P4E-001; P4-020/021; P4E-002/016; optional P4E-066/069 contributions)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 062: Sorite Cron Studio, `sorite.cron` (`062-cron-studio.md`; P2; depends: P4E-001; P4-023/016; P4E-040 optional; existing schema providers)
- 063: Sorite Email Preview, `sorite.email-preview` (`063-email-preview.md`; P2; depends: P4E-001; NF-021; P4E-007/039; DS Stage A; optional P4E-046)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 064: Sorite Service Mocking, `sorite.service-mocking` (`064-service-mocking.md`; P2; depends: P4E-001; DS Stage A; P4E-017 contract provider; P4E-003 HTTP client; P4E-007 fixtures)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 065: Sorite Snapshot Testing, `sorite.snapshot-testing` (`065-snapshot-testing.md`; P2; depends: P4E-001; P4-013/024; P4E-014; optional P4E-007/037)
- 066: Sorite Angular Explorer, `sorite.angular` (`066-angular.md`; P2; depends: P4E-001; P4-021/023; P4E-031 shared preview/component contracts; P4E-039; optional P4E-061/045/046)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 067: Sorite Vue Explorer, `sorite.vue` (`067-vue.md`; P2; depends: P4E-001; P4-021/023; P4E-031 shared preview/component contracts; P4E-039; optional P4E-045/046)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 068: Sorite Blazor Explorer, `sorite.blazor` (`068-blazor.md`; P2; depends: P4E-001; P4-020/023; P4E-031 shared preview/component contracts; P4E-039; optional P4E-016/061)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 069: Sorite Spring Boot, `sorite.java.spring` (`069-spring-boot.md`; P2; depends: P4E-001; P4-021/037; P4E-061 DI projection; P4E-017 API contract; P4E-039; optional P4E-006/024)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 070: Sorite Django, `sorite.python.django` (`070-django.md`; P2; depends: P4E-001; P4-022/037; P4E-039; P4E-017 API contract optional; P4-028/029 gated for DB)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 071: Sorite Aspire, `sorite.dotnet.aspire` (`071-aspire.md`; P2; depends: P4E-001; P4-020/037/038; DS Stage A–C; P4E-011; optional P4E-002/003/016/020/024)
  - **Proposed checkpoint: stop for owner review** (confirm at P4E-001).
- 072: Language servers, modes, provider choice and memory (`072-language-server-optimisation.md`; P0; depends: P4E-001; **before the first extension that depends on a language server**; owner request 2027-01-01)
- 900: Phase 4E acceptance (`900-acceptance.md`; depends: every other Phase 4E package complete or deferred by the owner)
  - **Checkpoint: stop for owner review.** End of Phase 4E. Phase 5 does not start without the owner's approval.

## Execution order

Numbers record the order ideas arrived. **The execution order is the one of P4E-001** (/docs/docs/roadmap/phase-4e-validation.md#p4e-001-order, with what each package needs and which shared addition it builds first):

1. Foundations: 072
2. Small editor tools, after one shared addition to decorations: 048, 027, 040, 050, 033, 035, 034, 041, 032
3. Small local tools: 007, 052, 036, 009, 062, 051, 044, 043, 029, 037, 038
4. Common contracts and the tools for building and testing: 039, 017, 016, 003, 002, 061, 014, 049, 012, 058, 059, 065, 054, 057, 056, 055, 004, 013, 008
5. Frameworks: 015, 031, 045, 046, 068, 067, 066, 060, 022, 025, 069, 070, 010
6. Services, investigation and effects outside the computer: 006, 042, 005, 011, 071, 026, 021, 018, 028, 063, 064, 053, 020, 024, 030, 047, 023

The editor/productivity batch P4E-027–047 covers all 25 owner-selected ideas. React includes Render Inspector; Project Scaffolder includes File Templates; Literal Hints includes HTTP, timestamp and unit hints. P4E-033 and P4E-035 extend existing extension identities. Schedule shared scaffolding contract (039) before dependent framework slices (030, 031, 047); optional cross-extension integrations never create circular hard prerequisites. P4E-001 should prioritise low-risk vertical slices early, confirm proposed checkpoints, and resolve remaining contract gaps.

The P4E-048–071 batch covers the 24 owner-selected extensions. P4E-049 is the shared editor coverage projection (P4E-014 remains the comparison/investigation surface); P4E-052 uses P4E-007's CSV parser via a shared contract; P4E-058 extends the existing byte/artifact viewer, not a separate binary parser. P4E-059 uses the existing schema engine. P4E-061 projects Phase 4 DI facts and P4E-002 graph components; framework-specific providers remain authoritative. P4E-064 owns local mock runtime lifecycle; P4E-017 retains API contracts and fixtures. Existing live mock-server approval remains required. P4E-031 establishes shared preview/component presentation contracts for 066–068; 039 provides scaffolding; 061 consumes optional framework facts without circular prerequisites. Schedule contract slices before consumers. P4E-001 should propose staged delivery (small editor/local tools, common contracts, framework tooling, advanced investigation and effectful services), confirm checkpoints and preserve all existing acceptance gates.

## Amendment 2027-01-01: performance and architecture (owner)

The owner accepted Phase 4H and authorised Phase 4E on 2027-01-01 (/docs/docs/roadmap/phase-4h-validation.md#p4h-017-decided). Binding for every package, in full in /docs/docs/roadmap/phase-4e.md#performance-rules:

- The workloads of P4H-017 are regression baselines throughout the phase.
- Each language or framework extension demonstrates: negligible inactive startup and memory; lazy activation and bounded resources; correct disablement and reclamation; reuse of shared parsing, indexing, project models, execution and semantic providers; no unnecessary background process, duplicate index or continuously running worker; correct behaviour in polyglot workspaces; correctness verified for each capability.
- Measure the overhead of each extension **and** the cumulative overhead of many installed but inactive ones. For active language services measure the complete process tree.
- No correctness is traded for memory. No language-specific IDE architecture, no duplicated shared subsystem.
- The open terminal defect on macOS (#p4h-019-terminal there) and all outstanding physical, accessibility, reliability, security and distribution checks stay required.

## Identifiers

Prefix P4E, unique across queues. Owner extension packages take 002 to 899 in arrival order; 900 is always the acceptance package.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Standing requirement for every package: populate the P4-035 catalogue with canonical extension IDs, supported languages, project/framework/dependency/version/platform signals, activation conditions, optional companions and provenance. If no project signal makes sense (e.g. themes), document user-selected/optional rather than inventing one. Supply positive/negative detection and compatibility fixtures where relevant, generated profile docs and product documentation; record actual resource/teardown evidence. P4E-001 verifies conventions; P4E-900 verifies every delivered entry and all supported languages. No hard extension dependencies merely for recommendations; no gated capabilities shown as available or changed approved defaults. Canonical specification: /docs/docs/architecture/platform/extension-management.md (2026-12-23 amendment).
