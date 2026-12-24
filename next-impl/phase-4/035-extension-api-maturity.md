# P4-035 — Extension API maturity

**Task identifier:** P4-035. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Stabilise declarative extensions: versioned manifests and APIs, dependencies, lifecycle, and the full set of contribution points.

## Relevant architectural context

Phase 4 spec 15. Extensions are declarative (ADR 0005), manifest format 3 with capability contracts (ADR 0033); no code runs.

## Dependencies and prerequisites

P4-001.

## Existing implementation to inspect or reuse

crates/ide-extensions; extensions/*; architecture/extensions.md.

## Functional requirements

- API and manifest versioning with compatibility ranges and clear refusal messages.
- Extension dependencies and conflict detection.
- Install from a local package, remove, enable, disable, per workspace or globally, without restart where possible.
- Contribution points: configuration, commands, languages (grammars, queries, server and adapter descriptors resolved through the toolchain service), themes, tool-window descriptors rendered by host components, debugger descriptors, schema associations, toolchain probes and catalogue entries subject to the same verification as built-in ones.
- Extension diagnostics view: load state, errors, contributed items, permissions.
- Extension development documentation and a validation command.

## Architectural and integration requirements

- Declarative contributions are data validated against schemas; no extension data reaches the WebView unescaped.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Installing an extension is an explicit, native-confirmed action that lists what it contributes.
- An extension cannot add download sources without the user approving each host.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No executable extensions (P4-036).
- No marketplace, publication or paid infrastructure.

## Required automated and manual tests

- Manifest compatibility matrix.
- Malformed and hostile packages (traversal, oversized, cyclic dependencies).
- Enable and disable without restart.

## Measurable acceptance criteria

- The bundled language extensions use only public contribution points.
- A broken extension is reported and isolated without affecting others.

## Required documentation and ADR updates

- architecture/extensions.md.
- New extension authoring guide.

## Known risks and limitations

- Freezing an API too early; versioning policy stated in the ADR.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: extensions-and-theming, security, fuzz-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-035 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(035): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Narrowed. Manifest format 4, activation, permissions, dependency resolution and lifecycle come from PF-013 and are not redone here. This package delivers: local package installation and removal, the package format and integrity check, the diagnostics view, the authoring guide and the validation command. Permissions attach to the verified installation identity and provenance defined in ADR 0055 (`InstallId`, source, content digest, signer when signing exists); an update keeps grants only when continuity is verified, and an unrelated package with the same `publisher.name` never inherits grants. Marketplace, distribution, signing and revocation are deferred by the owner: keep room in the formats, build none. The ecosystem objective (open-source and proprietary extensions, a separately usable SDK where legally appropriate) shapes the formats and is not a licensing commitment; no SDK licence is selected.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. The contribution points include, with versioned contracts: activity-bar entries and tool windows (with default and user-configurable visibility), dock tabs, settings pages, status items, notification sources, context-menu groups and run-configuration types (U6, U11, U15, U16). Contributed surfaces use the shared components and tokens and cannot exceed the contributor's grants.

## Amendment 2026-12-11: Docker services and Services foundations

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/docker-services.md; ADRs 0067, 0068, 0069; queue /next-impl/docker-services/). Manifest view contributions must carry what Services needs (ADR 0067): the `[[contributes.services]]` table (service kinds, connection kinds with typed fields, resource kinds, actions with effects, placement, confirmation and node limit, filter facets) is added here or, if Services Stage A has already run, coordinated with DS-007. Declared views stay data drawn by host components.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. **Third-party appearance packs.** Builds on NF-R11 (contract, classification, built-in resolver) and NF-023 (native seam); do not rebuild them. Deliver: manifest format 5 kinds `icon_packs`, `color_themes` (workbench roles except safety roles, composed-surface contrast validation with per-role fallback), `typography` (installed and bundled families only), `appearance_bundles`; the mapping schema with names, extensions, folders, keys, overlays and per-asset SHA-256; the `selected` and `extends` layers; forward-compatible handling of unknown keys; the safe-Rust SVG leaf crate (`#![forbid(unsafe_code)]`; `usvg`, `resvg`, `tiny-skia` with default features off: no text, system fonts, font memory-mapping, raster images or compressed SVG where possible; record weight, licences, the dependencies' unsafe code, security review and binary-size change in dependencies.md); load-time digest check and validation of the exact bytes parsed; the reference, geometry, memory, queue and concurrency bounds; the low-priority icon worker with generation-tagged jobs, stale-result discard, the 50 ms detection and 2 s watchdog containment; byte-bounded caches with total resource accounting; selection, bundles, recovery, diagnostics; install, remove, enable and disable through the local package path. Tests: specification section 13, including fuzz targets, the hostile corpus, scheduling isolation from the core pool, and scenes in the existing native harness. Measure the targets of section 12 (advisory).

## Amendment 2026-12-11: extension management

Approved by the owner on 2026-12-11 (/docs/docs/roadmap/extension-management.md; ADRs 0070, 0071, 0072; queue /next-impl/extension-management/). Narrowed again. EM Stages A to C run before this package and deliver manifest format 5 metadata, provenance-derived trust, the core query, the Extensions view model and native view (NF-022), status and lazy activation, the disable contract, first-party features as bundled extensions, global and workspace enablement and the extension diagnostics view. This package no longer delivers "enable, disable per workspace or globally" or the "extension diagnostics view"; it builds on them. It keeps: local package installation and removal, the package format and integrity check, the authoring guide and the validation command, all using format 5 and the disable contract (removing a package runs the deactivation of ADR 0072 first). Its contribution points use `sorite.decorations` version 2 (ADR 0073, accepted).

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Manifest `[[contributes.views]]` and tab type descriptors use the shapes of ADR 0080 (tab types, badges, subject contexts, step progress); `sorite.ai`'s contributions become ordinary manifest data here. Moving AI code under `/extensions/ai/` is reassessed here (decision D10) and needs its own approval.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- Owner decision D-1 (proposed ADR): a contract for **in-process analysers contributed by bundled extensions** (diagnostics, outline, folding, completion, formatting without a language server), modelled on the core's structured service. Needed by `sorite.sql`. If approved before this package, it is delivered as its own package and this one only documents it.
- A grammar contribution point remains here; SQL is compiled in until then.

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **D-1:** the in-process analyser contract is [ADR 0095](../../docs/docs/adr/0095-in-process-language-analysers.md) (proposed; review before implementation). Migrating the core's structured-language services to it is considered there but not undertaken.
- **D-2:** the SQL grammar is not accepted as a permanent static increase (+15.3 MB). Evaluate separately packaged, lazily loaded grammars (data or a constrained loading mechanism; **no unrestricted native plugin ABI**), lightweight lexical highlighting and smaller grammars. Measure with P4H-012.

## Amendment (2026-12-16): ADR 0095 accepted

ADR 0095 (in-process analysers for trusted, compiled-in bundled extensions) was accepted with amendments and is being implemented ahead of this package, with SQL first ([plan](../../docs/docs/roadmap/language-extensions-inspectors.md)). This package keeps the parts that need a runtime decision: analysers from non-bundled extensions are out of scope until P4-036, and moving the core structured services onto the contract is a separate, measured change.

## Amendment (2026-12-16): SQL parser decision

Source: [Language extensions and engineering inspectors, parser decision](../../docs/docs/roadmap/language-extensions-inspectors.md#parser-decision-2026-12-16).

- **Outstanding requirement: full dialect-aware SQL syntax analysis.** `sorite.sql` ships a lexer, which reports lexical problems only, plus checked sqlformat formatting. Syntax analysis for PostgreSQL, SQL Server, SQLite and MySQL is still required. It comes from an advanced parser behind the same Analysis contract (ADR 0095), loaded lazily or isolated, never a static default dependency. Do not build a bespoke full SQL parser. Before choosing one, measure size, start-up, memory and false positives on the dialect corpus `extensions/languages/sql/tests/fixtures/dialects/` with the harness in `tools/perf/sql-analysis/`. On 2026-12-16, sqlparser 0.64 reported 6 errors in 35 valid statements, and tree-sitter-sequel 22.
- **Lexical highlighting first (D-2).** The first SQL highlighting step uses the lexer's token kinds through the existing decoration architecture (ADR 0073), measured against the shared decoration budget. Grammar-based highlighting stays with the packaged or lazy grammar work above and in P4H-012.
- Lexical diagnostics are always labelled as lexical, and never presented as syntax validation.

## Amendment (2026-12-16): highlighting of embedded SQL and regex (ADR 0096)

Annotated SQL and regex strings are not highlighted yet: they have no grammar. The D-2 lexical highlighting delivered here should also serve these regions, mapped through their source maps as highlighting for grammar languages is (`SyntaxTree::highlights_with_regions`), with the same bounds and measurements.

## Amendment (2026-12-22): carried from P4-020 to P4-022 (framework modules)

The framework module contract (ADR 0109, proposed, with P4-021 and P4-022 addenda) delivers detection, facts, links and findings for .NET, Java, JavaScript, Python and Rust. Not yet contributed, for all languages, and carried here because they are contribution points of the extension API: framework completion sources, run-configuration types, configuration-key relations (for example `appsettings.json`, `application.properties`, Django settings), `framework.*`/`role.*` classification keys, and Angular and Vue template intelligence (needs an HTML or Vue document language and TypeScript server forwarding). Also carried from the 2026-12-16 amendment of P4-020 to P4-022: framework inspectors for Java streams, promise and async chains, serialization contracts and OpenAPI links for endpoints, Python generators, decorators, ORM queries and async, Rust iterator pipelines and trait resolution, and C++ template instantiation, with the certainty labels of P4-020. Build selections are honoured only by clangd and rust-analyzer (ADR 0110, proposed); other providers' `apply_selection` stays to be written as each server's settings are measured.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Implement the owner-requested [contextual extension profiles and recommendations](/docs/docs/architecture/platform/extension-management.md#amendment-2026-12-23-contextual-extension-profiles-and-recommendations) after EM-016. Reuse EM-007/012, P4-002/004/007–010/020–022, provider facts, activation/scopes and the existing manager. Deliver catalogue, composable profiles, bounded static matching, compatibility/evidence, review/apply/import/export/suppression, repository advisory metadata, generated docs and authoring validation. Record a proposed ADR for schema and contribution mechanism. Test the full canonical requirements including Minecraft/EF Core fixtures (planned extensions unavailable until delivered), native/shared-contract UI, security, documentation/screenshots and advisory measurements. Preserve existing defaults, gates and security/runtime policy. No new marketplace, project-scope bypass or early Phase 4E implementation.

## Amendment 2026-12-23: analyser feature ownership and selectable runtimes

Reuse provider capability and declarative settings contracts for per-feature ownership, supported version/platform controls, client-vs-server suppression, dependency scope, dynamic/restart application, effective-state evidence and fallback. Typed common Auto/Prefer external/Native-only/Off controls plus validated advanced provider configuration, preview/reset/inheritance. No setting bypasses host permission/security policy. Follow /docs/docs/architecture/adaptive-hybrid-intelligence.md. Do not automatically promote near-parity features or change defaults without evidence and approval.

## Amendment 2026-12-23: discovery-first optional tools and language-version fallback

Extend existing capability metadata with effective language version/edition, feature flags, compiler/provider/grammar compatibility and verified construct coverage. New/unknown syntax or context invalidates eligibility; retain valid native subsets and safely re-enable/route unsupported features to the selected compatible provider. Label missing grammar-dependent operations and suppress false native syntax diagnostics in unsupported regions; no silent backend switch or duplicate host. Extension tool dependencies use existing toolchain roles/catalogue (optional feature, version/ABI/platform, acquisition/permission), no independent installers. See /docs/docs/architecture/adaptive-hybrid-intelligence.md and toolchains.md.

## Amendment 2026-12-23: carried from ADR 0108 stages 1 and 2 (C# providers)

- **Code-action menus.** The Roslyn server returns Introduce Local, Introduce Parameter and Fix All as one action whose inner actions sit in `data`, meant for a client-side menu. `codeAction/resolve` answers each inner action with an ordinary edit ([evidence](../../docs/docs/adr/0108-dotnet-intelligence-architecture.md#stage-1-capabilities)). Support them in the client for the tested server version: list the inner actions, resolve the chosen one, and pass its edit through the refactoring preview and transaction rules. Refuse an unknown shape.
- **Server extensions.** `ServerExtension` (provider contract 3.27) covers one read-only extension per server, compiled into Sorite's own providers. Contributed extensions stay out of scope until P4-036 decides how third-party code may run.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

Reconcile the P4-034A pilot's existing external-agent seam and registry projection with the public versioned capability/settings contracts. No independent MCP tool catalogue, generic command path, protocol dependency in the core, production adapter-host decision or new extension runtime. New eligible capabilities automatically use the same schemas and access checks; disabled/unregistered capabilities disappear and cached calls are refused. See /docs/docs/architecture/platform/external-agent-dogfooding.md.

## Amendment 2026-12-24: lifecycle maturity carried from EM-013 (owner)

- **Provider-specific AI cancellation.** Disabling one model provider kind cancels only the requests that belong to that provider, instead of dropping and rebuilding the whole AI service (EM-011 limit, ledger extension-management-validation.md#em-013-owner).
- **Workspace switch lifecycle.** The owner kept the EM-012 behaviour. Teardown on a workspace switch cancels only affected owned operations. It keeps unsaved documents, completed results, configuration and shared resources still in use, rejects late results by generation and ownership, and reports understandable reasons and teardown status, with no new prompt for ordinary switching.
