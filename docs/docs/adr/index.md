---
title: Decision records
sidebar_position: 0
---

# Architecture decision records

Each ADR records one significant decision: context, decision, alternatives, consequences and status.

| Status | Meaning |
|---|---|
| Proposed | Written and (where noted) implemented, awaiting the project owner's review |
| Accepted | Approved by the owner |
| Superseded | Replaced by a later ADR, which links back |

Since the Phase 3 013E checkpoint (2026-12-10) every ADR listed here is accepted, except those created after it that say "Proposed". The MVP implemented the proposed decisions so they can be evaluated against working code; changing one means writing a new ADR that supersedes it, not editing history.

| ADR | Decision | Status |
|---|---|---|
| [0001](./0001-rust-workspace-boundaries.md) | Rust workspace with five library crates | Accepted 2026-12-10 |
| [0002](./0002-ui-framework.md) | egui/eframe with a custom editor widget | Accepted 2026-12-10 as amended by 0029 and 0044 |
| [0003](./0003-text-storage.md) | Rope text storage with char offsets as the canonical unit | Accepted 2026-12-10 |
| [0004](./0004-language-service-integration.md) | Tree-sitter for syntax, LSP for semantics, threads without an async runtime | Accepted 2026-12-10 |
| [0005](./0005-extension-execution-model.md) | Declarative extensions now; out-of-process code later | Accepted 2026-12-10 (declarative part; runtime superseded by 0055) |
| [0006](./0006-profiles-and-service-lifecycle.md) | Profiles as defaults; lazy shared services with idle grace | Accepted 2026-12-10 |
| [0007](./0007-workspace-trust.md) | Per-folder trust gating code execution | Accepted 2026-12-10 |
| [0008](./0008-ai-boundary.md) | Separate AI crate, previewed user-initiated requests; core hosts AI through a trait (amended) | Accepted 2026-12-10 |
| [0009](./0009-syntax-budgets.md) | 1 MiB syntax limit and per-keystroke parse budget | Accepted 2026-12-10 |
| [0010](./0010-safe-document-persistence.md) | Pinned targets, bounded reads and content-checked atomic saves | Accepted 2026-12-10 |
| [0011](./0011-trust-decisions-and-permission-epochs.md) | Nearest explicit trust decision, separate sharing permission, permission epochs | Accepted 2026-12-10 |
| [0012](./0012-process-supervision.md) | `ide-process` supervisor owning process trees | Accepted 2026-12-10 |
| [0013](./0013-bounded-transports.md) | Bounded LSP and AI transports | Accepted 2026-12-10 |
| [0014](./0014-revision-safe-async-core.md) | Revision-safe asynchronous core | Accepted 2026-12-10 |
| [0015](./0015-language-provider-contracts.md) | Versioned language provider contracts | Accepted 2026-12-10 |
| [0016](./0016-shared-edit-transactions.md) | One transaction engine for user, language-server and AI edits | Accepted 2026-12-10 |
| [0017](./0017-semantic-editor-features.md) | Semantic editor features over checked, negotiated LSP requests | Accepted 2026-12-10 |
| [0018](./0018-tasks-and-terminal.md) | Supervised argv tasks with provider parsers, and a PTY terminal | Accepted 2026-12-10 |
| [0019](./0019-rust-vertical-slice.md) | Static Cargo discovery, one rust-analyzer per Cargo workspace, artifacts from Cargo | Accepted 2026-12-10 |
| [0020](./0020-dotnet-vertical-slice.md) | Static .NET discovery, SDK selection from disk, csharp-ls, TRX results | Accepted 2026-12-10 |
| [0021](./0021-python-vertical-slice.md) | Python interpreters chosen by the user, Pyright, pytest JUnit results | Accepted 2026-12-10 |
| [0022](./0022-debug-adapter-client.md) | A UI-free DAP client crate with suspend generations | Accepted 2026-12-10 |
| [0023](./0023-predictive-debugging.md) | Deterministic predictive debugging per language provider | Accepted 2026-12-10 |
| [0024](./0024-ai-adapters-and-context-engine.md) | Provider adapters, typed streams and a shared context engine | Accepted 2026-12-10 |
| [0025](./0025-ai-editor-workflows.md) | Previewed AI requests, strict edit proposals and a scoped inline opt-in | Accepted 2026-12-10 |
| [0026](./0026-ai-tools-and-agent.md) | Typed AI tools, a bounded agent and debugger assistance | Accepted 2026-12-10 |
| [0027](./0027-webview-frontend-candidate.md) | Tauri 2, React and CodeMirror 6 frontend over the Rust core (incremental migration; egui stays default until 014) | Accepted |
| [0028](./0028-rendering-runtime-independence.md) | Rendering runtime independence; Wry as the WebView runtime, Servo deferred | Accepted |
| [0029](./0029-frontend-roles-after-phase-2-5h.md) | Frontend roles after Phase 2.5H: WebView is the default frontend, egui a lightweight fallback | Accepted; superseded in part by 0044 |
| [0030](./0030-multi-root-workspaces.md) | Multi-root workspaces: ordered roots, one owner per path, per-root authority | Accepted 2026-12-10 |
| [0031](./0031-shared-watcher-and-ignore-service.md) | One file watcher and one ignore service for every consumer | Accepted 2026-12-10 |
| [0032](./0032-local-history-and-resource-transactions.md) | Local history and checked resource transactions | Accepted 2026-12-10 |
| [0033](./0033-capability-and-command-contracts.md) | Versioned capability contracts and one command path | Accepted 2026-12-10 |
| [0034](./0034-provider-neutral-version-control.md) | Provider-neutral version control with Git as the first provider | Accepted 2026-12-10 |
| [0035](./0035-git-provider-cli-and-read-policy.md) | Git provider: the user's Git for status, in-process reads, no repository code on read | Accepted 2026-12-10 |
| [0036](./0036-shared-diff-and-git-staging.md) | Diffs computed once in the shared layer; Git staging as a provider action on previewed content | Accepted 2026-12-10 |
| [0037](./0037-shared-vcs-operation-framework.md) | Version control operations declared by providers, planned and enforced by the core; Git operations as argument vectors | Accepted 2026-12-10 |
| [0038](./0038-shared-history-and-annotations.md) | History and annotations paged by the core for every provider; commit graph lanes supplied by the provider | Accepted 2026-12-10 |
| [0039](./0039-shared-conflicts-merge-submodules-worktrees.md) | One shared three-way merge editor for every provider; Git submodules and worktrees stay Git operations | Accepted 2026-12-10 |
| [0040](./0040-docked-views-and-workspace-layout.md) | Views in three docks by a page-side model; layout stored by the core per workspace | Accepted 2026-12-10 |
| [0041](./0041-advanced-semantic-intelligence.md) | Advanced language features stay server-backed, revision-bound and reviewed | Accepted 2026-12-10 |
| [0042](./0042-ecosystem-language-crates.md) | Language ecosystems move into their own crates, statically linked | Accepted 2026-12-10 |
| [0043](./0043-supporting-files-in-the-core.md) | Supporting files are understood in the core, without servers | Accepted 2026-12-10 |
| [0044](./0044-native-workbench-and-editor.md) | Native workbench (egui first) and host-independent editor, with WebViews on demand | Accepted in direction with amendments 2026-12-10; migration approved as a coordinated parallel track at the 013E checkpoint |
| [0045](./0045-initial-renderer-and-caret.md) | Native application: glow on Linux, wgpu on Windows and macOS; mesh presenter, retained surface as reference; caret steady in software | Accepted provisionally 2026-12-11 (checkpoint A; until hardware verification) |
| [0050](./0050-platform-contracts-crate.md) | One leaf crate (`ide-contracts`) for shared platform contract types | Accepted 2026-12-10 with clarifications |
| [0051](./0051-contribution-registries.md) | Typed contribution registries with first-party registration | Accepted 2026-12-10 with clarifications |
| [0052](./0052-core-invalidation-events.md) | The core emits typed, content-free invalidation events | Accepted 2026-12-10 with clarifications |
| [0053](./0053-caller-identity-and-access-classes.md) | Caller identity and one access classification | Accepted 2026-12-10 with clarifications |
| [0054](./0054-subsystem-ownership.md) | Subsystems own their state inside `ide-core`; no crate split | Accepted 2026-12-10 with clarifications |
| [0055](./0055-extension-platform.md) | Extension platform: tiers, manifest format 4, activation, permissions; runtime undecided | Accepted 2026-12-10 |
| [0056](./0056-ai-platform-and-interoperability.md) | AI as a platform capability; interoperability as a requirement, protocol undecided | Accepted 2026-12-10 |
| [0057](./0057-execution-targets-and-remote-boundaries.md) | Execution targets and boundaries that keep remote development possible | Accepted 2026-12-10 |
| [0058](./0058-unified-proposals.md) | One plain-data proposal model for text and file changes | Accepted 2026-12-10 with clarifications |
| [0059](./0059-shared-toolchain-discovery.md) | One shared toolchain discovery service, probes as data | Accepted 2026-12-10 |
| [0060](./0060-requirement-roles-and-resolution.md) | Requirement roles and pure resolution | Accepted 2026-12-10 |
| [0061](./0061-managed-tool-installations.md) | Managed tool installations: catalogue, verification, consent | Accepted 2026-12-10 |
| [0062](./0062-unified-ui-reference-and-progressive-delivery.md) | Unified UI: the owner's specification and prototype replace the Architect values; built progressively on the native workbench; Phase 5 becomes polish | Accepted 2026-12-11 (UI-008 checkpoint) |
| [0063](./0063-run-configurations.md) | Run configurations owned by the core, stored shared, private and secret | Accepted 2026-12-11 with amendments |
| [0064](./0064-unsafe-rust-exception-policy.md) | Unsafe Rust only as narrow, registered, CI-enforced exceptions | Accepted 2026-12-11 with amendments |
| [0065](./0065-appearance-packs-and-semantic-icons.md) | Declarative appearance packs with semantic icon classification | Accepted 2026-12-11 with conditions |
| [0066](./0066-debug-adapter-transports-and-child-sessions.md) | Debug adapters as loopback servers, through language servers, and their child sessions | Accepted 2026-12-11 with amendments |
| [0067](./0067-services-contribution-contracts.md) | Services contribution contracts: lazy resource trees, actions, details, streams, metrics | Accepted 2026-12-11 with amendments |
| [0068](./0068-service-connections-and-privileged-service-permissions.md) | Service connections and effect-based service permissions (Inspect, Operate, Destroy, Execute) | Accepted 2026-12-11 with amendments |
| [0069](./0069-hosting-first-party-executable-providers.md) | Interim hosting of a first-party executable provider before a runtime exists | Accepted 2026-12-11 with amendments (interim; no runtime selected) |
| [0070](./0070-extension-metadata-classification-and-discovery.md) | Extension metadata (manifest format 5), provenance-derived trust and one query model | Accepted 2026-12-11 with amendments |
| [0071](./0071-first-party-functionality-as-bundled-extensions.md) | First-party functionality as bundled extensions; the core owns shared infrastructure | Accepted 2026-12-11 with amendments |
| [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md) | Genuine deactivation, enablement scopes and honest resource attribution | Accepted 2026-12-11 with amendments |
| [0073](./0073-editor-decoration-providers-and-nesting-colour-roles.md) | Editor decoration providers (contract version 2) and nesting colour roles | Accepted 2026-12-11 with clarifications |
| [0074](./0074-declarative-extension-settings.md) | Declarative extension settings: values, groups, richer controls and navigation | Accepted 2026-12-11 with clarifications |
| [0075](./0075-listing-providers.md) | Listing providers for tool-made views of source files | Accepted |
| [0076](./0076-bounded-agent-sessions.md) | Bounded agent sessions for IDE operation | Accepted 2026-12-18 (AG-006) |
| [0077](./0077-controlled-agentic-debugging.md) | Controlled agentic debugging (replacement for the AI debugger-control exclusion) | Accepted 2026-12-18 (AG-006); normal sessions on Linux and Windows since 2026-12-22 (macOS off) |
| [0078](./0078-extension-source-layout.md) | Source layout for first-party extensions | Accepted 2026-12-12 |
| [0079](./0079-test-providers.md) | Test providers and the shared test explorer | Proposed |
| [0080](./0080-workbench-tab-types-and-generic-surface-contributions.md) | Workspace tab types and generic workbench surface contributions | Accepted in principle 2026-12-12; formal at AW-010 |
| [0081](./0081-conversations-agent-runs-and-execution-authority.md) | Conversations, agent runs and execution authority | Accepted in principle 2026-12-12; formal at AW-010 |
| [0082](./0082-sorite-ai-bundled-extension.md) | Sorite AI as a bundled first-party extension | Accepted in principle 2026-12-12; formal at AW-010 |
| [0083](./0083-coverage-and-continuous-testing.md) | Coverage through ecosystem tools, and opt-in continuous testing | Proposed |
| [0084](./0084-preview-host-arrangement-per-platform.md) | Preview host arrangement per platform | Proposed (NF-021) |
| [0085](./0085-dependency-graphs.md) | Dependency graphs with labelled facts, resolved only on request | Proposed |
| [0086](./0086-package-operations.md) | Package operations planned by providers, run with consent, changes previewed in a copy | Accepted with amendments |
| [0087](./0087-resource-monitor.md) | Resource monitor attributes process trees to their owners and samples only while shown | Accepted (with amendments) |
| [0088](./0088-profiling.md) | Profiles through each ecosystem's profiler, read and kept privately by the core | Accepted 2026-12-15 |
| [0089](./0089-http-client-documentation.md) | An HTTP client that sends only what the person asks, and a documentation viewer that runs nothing | Accepted 2026-12-15 (final after two reviews) |
| [0090](./0090-welcome-recent-projects-templates.md) | Recent projects shared by windows, file-only project templates, and context menus from the command registry | Accepted with amendments 2026-12-15 |
| [0091](./0091-credential-store.md) | One credential service over the operating system's store | Accepted with amendments 2026-12-16 |
| [0092](./0092-ai-adapter-isolation-and-workflows.md) | AI adapters on their own threads; core-run workflows and checked tool schemas | Accepted with amendments 2026-12-16 |
| [0093](./0093-out-of-process-ai-adapter-host.md) | An out-of-process host for production AI adapters (proposal; no implementation, no protocol selected) | Proposed 2026-12-16 |
| [0094](./0094-hosted-git-services.md) | Hosted Git services (GitHub, GitLab) as a layer above version control providers; comments only, previewed | Accepted with decisions 2026-12-16 |
| [0095](./0095-in-process-language-analysers.md) | In-process language analysers for trusted bundled extensions (analysis provider role, host-owned worker, budgets, LSP precedence) | Accepted with amendments 2026-12-16 |
| [0096](./0096-embedded-languages.md) | Embedded languages: regions from annotations, semantic facts and host rules; virtual documents and source mappings | Accepted with amendments 2026-12-16 |
| [0097](./0097-distribution-and-first-launch.md) | Preview distribution, build identity, settings folder migration and first launch | Accepted with decisions 2026-12-16 |
| [0098](./0098-verification-policy-and-frontend-roles.md) | Verification policy and frontend roles (standing owner decisions) | Accepted 2026-12-17 |
| [0099](./0099-semantic-fact-model-and-provider-tiers.md) | Semantic fact model and provider tiers: relations, confidence, provenance, freshness; analysis host protocol | Accepted 2026-12-19 |
| [0100](./0100-index-store-engine-and-layout.md) | Index store engine and layout: redb, one store per workspace in the cache folder, families with schema versions, one writer | Accepted 2026-12-19 |
| [0101](./0101-indexing-coordinator-and-adaptive-budget.md) | Indexing coordinator, invalidation model and adaptive budget: one coordinator, declared inputs, stamps as checkpoints, priority classes with fairness, hysteretic resource modes | Accepted 2026-12-19 |
| [0102](./0102-agent-process-containment.md) | Agent process containment: supervisor per agent-held tree (subreaper and verified cgroups on Linux, best effort on macOS), E-02 for every Windows spawn with fail-closed agent launches, tiered limits, one cleanup and transfer protocol; not a sandbox | Accepted 2026-12-21 (containment); normal sessions authorised on Linux and Windows 2026-12-22 under ADR 0077 |
| [0103](./0103-logical-project-model.md) | Logical project model and workspace graph: provider-filled facts (groups, source sets, references, static or evaluated origin), membership with an explicit active context, generations, one model for every consumer | Accepted 2026-12-20 |
| [0104](./0104-project-model-evaluation-host.md) | Evaluated project models: provider-driven steps run one-shot under supervision (MSBuild `-getProperty`/`-getItem` per target framework, `cargo metadata --no-deps --offline`), execution permission and consent, staleness from the files read | Accepted 2026-12-20 |
| [0105](./0105-workspace-refactoring-transactions.md) | Workspace refactoring transactions: semantic and textual change kinds, refusal under an unapplied project selection, host-enforced approvals, redo, journalled multi-file saves recovered by one action | Accepted |
| [0106](./0106-refactoring-operations-by-provider-capability.md) | Refactoring operations by provider capability: one catalogue, a table per provider, availability from live capabilities, allowlisted server commands whose edits come back for review, `willRenameFiles` moves, analysis hosts deferred | Accepted |
| [0107](./0107-cross-language-relations-from-provider-anchors.md) | Cross-language relations from provider anchors: pure per-file providers, host join in the index, exact and approximate classes, a separate usages group, automation only for build references measured on the corpus, no cross-boundary rename | Accepted |
| [0108](./0108-dotnet-intelligence-architecture.md) | .NET intelligence architecture: one shared Roslyn host (Microsoft's Roslyn language server with a Sorite extension) serving LSP and compiler facts, staged behind measurement against csharp-ls; edits returned as data through ADR 0105. Stage 1 (the unmodified server as an experiment, off by default, measured) is accepted; stage 2 is approved as a bounded experiment | Proposed |
| [0109](./0109-framework-module-contract.md) | Framework module contract: modules from language providers, detection from project files, pure per-file facts with a basis, host-resolved links preferring the own unit, findings per unit, lazy and bounded scans | Accepted |
| [0110](./0110-build-selection-reaches-language-servers.md) | Build selection reaches language servers: providers translate selected configurations and variants into the launch and report what they honoured, one answer for launch and label, only that project's service restarts, pull diagnostics per measured server | Accepted |
| [0111](./0111-semantic-readiness.md) | Semantic readiness before refactoring plans: providers declare how a server says its index is complete, the manager tracks it per process with an epoch, project-wide refactorings are refused unless the server is ready when asked and answered, unknown readiness refuses | Proposed |
| [0112](./0112-external-agent-mcp-dogfooding.md) | Optional development MCP adapter through existing external-agent seam, one registry and charter; no production host approval | Proposed |
| [0113](./0113-local-extension-packages.md) | Local extension packages: listed and hashed ZIP, person-confirmed install and removal after the disable contract, crash-safe files, no permissions inherited by name; versioning policy for manifest, API and package formats | Proposed |
| [0114](./0114-extension-profiles.md) | Extension profiles: a bounded data catalogue matched against project facts, suggestions a person applies as ordinary preferences, repository advice that only names extensions | Proposed |
| [0115](./0115-agent-skill-capability-management.md) | Agent, skill and capability management: scoped data catalogue, reviewed selection and truthful capability/connection projections; no new authority | Accepted |
| [0116](./0116-executable-extension-runtime.md) | Executable extension runtime: WebAssembly components in a process of their own for third-party code, Wasmtime preferred; exceptions and adoption still to be approved | Accepted as the direction |
| [0117](./0117-remote-development.md) | Remote development: the workspace runs where its files are, reached through the person's own `wsl` or `ssh`; an experimental WSL slice is approved | Accepted |
| [0118](./0118-agent-builds-of-an-approved-program.md) | An agent rebuilds an approved program: its own permission bound to the resolved build plan, no installation of dependencies, programs told apart as current, outdated or unverifiable; on for Linux and Windows since 2026-12-29 | Accepted |
| [0119](./0119-jemalloc-on-linux.md) | jemalloc for all memory of the Linux programs, freed memory back after a second, settings compiled in, the system allocator as a build option; Windows and macOS unchanged | Accepted, subject to long verification |
| [0120](./0120-distribution-architecture.md) | How Sorite is distributed: a form and a signature for each system, updates only as a signed notice, crash reports that stay on the computer, origin of files; eleven decisions with costs | Accepted 2027-01-01 as an architecture; purchases, signing and publishing need their own approval |
| [0121](./0121-regex-engines-of-other-languages.md) | Regular expressions tried by the program's own engine: a fixed helper in Python, Node, Java or .NET, started for one question, ended after two seconds | Proposed 2027-01-01; nothing is built |
| [0122](./0122-api-contract.md) | One form for what an API offers, for OpenAPI documents and for endpoints found in code: a versioned contract that says what a source does not know; category `api` | Proposed 2027-01-01; built with P4E-017, off by default |
| [0123](./0123-graph-contract.md) | One form for graphs of projects, packages and symbols that says where each relation comes from; facts and rules stay in the core, the extension computes, the host draws | Proposed 2027-01-02; built with P4E-002 |
| [0124](./0124-byte-documents.md) | Editing the bytes of a file: a list of pieces with its own undo, a reviewed save that replaces the file at once, limits, and nothing for agents | Proposed 2027-01-02; nothing of it is built |
| [0125](./0125-code-measures.md) | Two measures of code from its syntax: decisions of a function, approximate, and exact copies; no score | Proposed 2027-01-02; built with P4E-004 |
| [0126](./0126-diagram-renderers.md) | How Mermaid, PlantUML and Graphviz are drawn: a Rust library after a trial, and the programs that the person has | Proposed 2027-01-02; nothing of it is built |
| [0127](./0127-migration-providers.md) | How schema migrations of a framework are read and its tool is run, and what has to hold before a database may be changed | Proposed 2027-01-02, built with P4E-015 in an extension that is off; the operations on databases are not built |
| [0128](./0128-components-of-a-user-interface.md) | How the components of React, and later of Angular, Vue and Blazor, are read, joined and shown, and what has to hold before one is run | Proposed 2027-01-02, built with P4E-031 in an extension that is off; previews are not built |

## Template

```md
# NNNN: Title

- Status: Proposed | Accepted | Superseded by NNNN
- Date: YYYY-MM-DD

## Context
## Decision
## Alternatives considered
## Consequences
## Validation
```
