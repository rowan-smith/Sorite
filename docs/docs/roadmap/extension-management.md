---
title: Extension management and modularity
---

# Extension management and platform modularity: assessment and plan

Status: **plan, decisions D1 to D9 and ADRs 0070 to 0072 approved by the owner on 2026-12-11 with amendments ([owner decision](#owner-decision-2026-12-11)), for staged implementation at the agreed checkpoints. ADR 0073 and the [amendment after NF-013](#amendment-after-nf-013) were approved the same day with clarifications. Nothing is implemented yet, and current Phase 3 work is not interrupted.** Requested by the owner on 2026-12-11 ("Sorite: Extension Management and Platform Modularity"), which asked for an audit of the current extension implementation, the features that bypass the registry, a gap assessment, the required changes, reconciliation with P4-035, P4-036, the Docker services plan and the existing ADRs, a staged queue, and ADRs where a significant decision is needed. Immediately achievable work (metadata, filtering) is kept apart from work that needs an executable runtime.

Deliverables:

| Deliverable | Where |
|---|---|
| Audit, gap assessment, reconciliation, placement, owner decisions | this page |
| Specification (metadata, classification, categories, query language, status model, disable contract, diagnostics) | [Extension management](../architecture/platform/extension-management.md) |
| ADR 0070: extension metadata, trusted classification and discovery (manifest format 5) | [0070](../adr/0070-extension-metadata-classification-and-discovery.md) (accepted with amendments) |
| ADR 0071: first-party functionality as bundled extensions | [0071](../adr/0071-first-party-functionality-as-bundled-extensions.md) (accepted with amendments) |
| ADR 0072: extension deactivation, enablement scopes and resource attribution | [0072](../adr/0072-extension-deactivation-enablement-and-resource-attribution.md) (accepted with amendments) |
| ADR 0073: editor decoration providers and nesting colour roles | [0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md) (accepted with clarifications) |
| ADR 0074: declarative extension settings | [0074](../adr/0074-declarative-extension-settings.md) (accepted with clarifications) |
| Queue EM-001 to EM-018, plus EM-005A to EM-005C (amendment after NF-013) and EM-004A (extension settings) | `/next-impl/extension-management/` |

Repository state audited: `claude/project-thread-yyz7ay` at 0739726 (re-checked at 2ca4ba4 by EM-001; corrections marked *Corrected* or *Verified* or *Added in EM-001*) (Phase 3, after 019), and `claude/project-thread-i1tcbp` at be11049 (native frontend, NF-013) for the native views. Names below marked *existing* were read in the code; everything else is a proposal.

The owner's sections are referred to as R1 (metadata) to R9 (planning and delivery).

## 1. What exists today

The extension platform is further along than the proposal assumes. The parts to build on:

| Area | Existing implementation |
|---|---|
| Manifest | `crates/ide-extensions/src/manifest.rs`: formats 1 to 4 read into one model (`Manifest`), `deny_unknown_fields`, bounded (256 KiB, 64 contributions per kind, depth 16), every problem reported with its key path. Fields: `id`, `name`, `version` (semver), `description`, `publisher`, `[host] api` and `runs_on`, `requires` with ranges, `conflicts`, `permissions` with reasons, `activation`, `[limits]`, `contributes` (themes, languages, decorations, commands, settings, capabilities, adapters), `renamed`. |
| Identity and provenance | `install.rs`: `Provenance::BuiltIn` or `Folder { location, digest, signer: None }`; `Installations` (host-assigned installation keys, content digest, permissions asked); `Grants` per installation and workspace, stored in user configuration, never the workspace. `sorite.*` ids reserved for built-ins (`BUILT_IN_PUBLISHER`). Aliases for renamed ids (`aliases.rs`). |
| Resolution and lifecycle | `lib.rs` `ExtensionRegistry`: `ExtensionState` (Enabled, Disabled, MissingDependency, Incompatible, Invalid, NeedsConsent, Conflict) and `lifecycle.rs` `Lifecycle` (Installed, Resolved, Inactive, Activating, Active, Deactivating, Failed, Disabled) with typed transitions. Dependencies acyclic, depth 8. |
| Activation | `activation.rs`: `onStartup`, `onLanguage`, `onCommand`, `onView`, `onWorkspaceContains`; format 4 activates only on declared and implicit events. `ide-core/src/extension_host.rs` activates on document open, root change, command or view request, never on the typing path. |
| Enable and disable | `Ide::set_extension_enabled` (`ide-core/src/session.rs`) writes `settings.disabled_extensions` (global, user configuration), rebuilds contributions and stops language work no active language owns. Profiles (`profile.rs`) carry extension defaults. |
| Capability contracts | `contracts.rs`: versioned `sorite.<area>.<name>` contracts (language project, toolchain, semantic, tasks, debug, prediction, AI context and tools, semantic advanced/inspections/refactor, templates, execution suggestions, testing coverage, files format/embedded/schema, VCS provider/diff/operations/history/conflicts). A manifest binds a contract to a provider compiled into the IDE. |
| First-party languages | Bundled manifests `extensions/{rust,csharp,python,java,javascript,cpp}-language/extension.toml` (format 4, `sorite.*`), included by `BUNDLED_EXTENSIONS` in `session.rs`; their providers live in `ide-lang-*` crates compiled in by Cargo features (`ide-languages/src/provider/bundled.rs`, ADR 0042) and are only bound when the extension is active. |
| Tier 1 adapters | `adapters.rs` (PF-014): user language servers and debug adapters by tool name, consent and per-program approval. |
| Process ownership | `ide-process` `Owner { workspace, provider, operation }` on every supervised process; `LaunchStats` / `ProviderCounts`. `ide-core/src/metrics.rs` measures process-tree RSS/PSS on Linux only. |
| Frontends | Native: an `Extensions` dialog in `apps/desktop/src/app.rs` (a checkbox list with state text; consent must be given in the WebView frontend). WebView: `apps/desktop-web/src/workbench/Extensions.tsx` and `session-host/src/extensions.rs`. NF-022 plans the native Extensions view. |

## 2. What participates in the extension lifecycle

| Functionality | Participates? | Notes |
|---|---|---|
| Rust, C#, Python, Java, JavaScript/TypeScript, C++ language support | **Yes** | Bundled format 4 manifests; disabling removes the language, its providers, servers, tasks, debug launch plans and prediction. Grammars stay linked (they are in `ide-languages`), providers stay compiled in. |
| Solarized themes, TODO highlights | **Yes** | Bundled Tier 0 data. |
| User extensions (Tier 0) and declared adapters (Tier 1) | **Yes** | Folder installs with provenance, consent and grants. |
| Capability bindings (format 3/4) | **Yes** | Through `contributes.capabilities`. |

## 3. What bypasses the registry

| Functionality | How it is wired today | Consequence |
|---|---|---|
| **Git** | `GitProvider` constructed directly in `Ide::new` (`session.rs`); the VCS registry (`ide-vcs/src/registry.rs`) admits it under the fixed header `sorite.vcs/git`. No manifest. | Cannot be disabled or listed; contradicts "Git = first provider" being one provider among several. *Closed in EM-009:* the bundled extension `sorite.git` binds it; disabling it leaves unmanaged folders. |
| **AI model providers** | `ide-ai` `ModelProviders::built_in()` registers four kinds (OpenAI, Anthropic, OpenAI-compatible, local) unconditionally. | Not listed in Extensions; cannot be turned off individually (only by configuration). |
| **Built-in agent and workflows** | `BUILT_IN_AGENT`, `built_in_workflows()` in `ide-ai`. | Same. |
| **Built-in colour themes** | `theme.rs` `builtin_light` / `builtin_dark`; unified UI themes on the native branch. | Correctly core as the fallback; the additional first-party themes are not separately manageable. |
| **Keymap** | *Corrected in EM-001:* a format 4 `contributes.keymaps` point now exists (brought forward from EM-010 at the owner's request, 2026-12-11), and the IntelliJ keymap is the bundled extension `sorite.keymap-intellij`. The default keymap stays core. | Keymaps participate; EM-002 reconciles the contribution with format 5. |
| **Supporting-file languages** (JSON, TOML, YAML, Markdown, ...) | `LanguageRegistry::with_builtins()` (ADR 0043). | Intentionally core: plain-text and supporting-file editing is the fallback. Stays core. |
| **Toolchain probes** | `tool_discovery.rs` runs the probes of the ecosystems that project discovery needs. | *Verified in EM-001:* discovery only finds projects of active languages, so a disabled language's probes do not run from discovery. Two gaps remained: opening the toolchain list probed every compiled-in ecosystem, and an ecosystem activated before a disable stayed active. *Closed in EM-008:* the listing probes only ecosystems of registered languages, and a disable stops ecosystems no remaining language uses. |
| **Artifact inspectors and listing providers** (Phase 3 021 to 025) | *Added in EM-001:* `sorite.csharp/assembly`, `sorite.java/bytecode`, `sorite.javascript/generated` and `sorite.python/bytecode` are registered from the bundled language modules at session start, and stay registered when their language extension is disabled. `sorite.artifacts/*` (archive, native, compiler) are core built-ins. | *Closed in EM-008:* a disabled module's inspectors and listing providers are unregistered, its open inspections become inert with the reason, and late results are dropped; enabling registers them again. |
| **Debug adapter catalogue, test and coverage providers** | Through language extensions' provider roles and `sorite.testing.coverage`. | Participate indirectly; no separate identity per adapter or framework. |
| **Built-in commands, views, run-configuration importers** | Core registries with native handlers (ADR 0051). | Core features; correct, not extension candidates. |

Planned, not built: icon packs and appearance bundles (ADR 0065, Tier 0 packs), `sorite.docker` (DS-007, ADR 0069), database drivers (P4-028, gated), remote development (P4-039, gated).

## 4. Gap assessment

| Requirement | Today | Gap | Package |
|---|---|---|---|
| R1 authors, categories, tags, licence, repository, homepage | `publisher`, `description`, `version` only | New fields; `deny_unknown_fields` means a new format (5) | EM-002 |
| R1 dependencies and compatibility | `requires`, `conflicts`, `host.api` | Platform compatibility; reverse dependencies in the view model | EM-002, EM-004 |
| R1 installation origin and provenance | `Provenance`, `InstallRecord` | Shown nowhere; no install time; `ExtensionSource` and `Provenance` overlap | EM-002, EM-004 |
| R1 bundled / official / verified from trusted metadata | `Provenance::BuiltIn`; `signer` always `None` | A derived `Trust` classification; "verified" has no anchor until signing exists | EM-002 (ADR 0070) |
| R1 schema versioning and migration | Formats 1-4 upgraded in memory | Format 5, upgrade of 1-4 with derived categories | EM-002 |
| R2 standard categories, multiple, plus tags | None (command `category` is a different thing) | Closed vocabulary, derived categories from contributions | EM-003 |
| R3 search, filters, `@` expressions, sorting, details | Checkbox list (native), list (WebView) | Query model in the core; native view with chips and toolbar | EM-003 to EM-005 |
| R4 first-party features as extensions | Languages only | Git, AI providers, themes, keymaps, icon packs (with ADR 0065), Docker (DS-007) | EM-009 to EM-011 |
| R5 core ownership | Largely aligned (ADR 0054) | Record the rule; move nothing out of the core | ADR 0071 |
| R6 status model | `ExtensionState` × `Lifecycle` | One derived display status, no new stored state | EM-007 |
| R6 lazy activation (workspace, file types, commands, project detection, actions) | `onStartup`, `onLanguage`, `onCommand`, `onView`, `onWorkspaceContains` | `onProject` (project model kind), `onServiceKind`; bundled languages still use `onStartup` | EM-007 |
| R6 disabling genuinely disables | Contributions removed, language servers stopped | No uniform teardown for non-declarative resources (tasks, watchers, caches, debug sessions, outbound calls); no "disabled is dead" test | EM-008 (done: see the validation ledger) |
| R6 dependents, unsaved work | MissingDependency after the fact | Disable plan listing dependents and active operations before acting | EM-008 (done) |
| R6 global and workspace enablement | Global only | Workspace overrides in user configuration | EM-012 |
| R7 diagnostics and resources | Validation diagnostics, `ProviderCounts`, Linux tree memory | Activation records, attribution by `Owner.provider`, honest "shared / unavailable" | EM-014, EM-015 |
| R8 no premature runtime | Respected (ADR 0055) | Unloading code needs a runtime: Stage D only | EM-017 |

## 5. Required changes, by layer

- **Manifest** (`ide-extensions`): format 5 adds `authors`, `categories`, `tags`, `license`, `repository`, `homepage`, `[compatibility] platforms`; formats 1 to 4 load unchanged with categories derived from contributions. No field duplicates an existing one.
- **Registry** (`ide-extensions`): derived `Trust` (bundled, official, third party; verified reserved), derived display `Status`, reverse dependency index, a pure bounded `ExtensionQuery` (parse, match, sort).
- **Contracts and provider registration**: VCS providers and AI model provider kinds bound through capability contracts (`sorite.vcs.provider` exists; `sorite.ai.models` is new) so the registry decides what is enabled; `bundled.rs` stays the list of what is compiled in.
- **Lifecycle** (`ide-core`): a `Deactivation` step that every subsystem holding extension-owned state implements (ADR 0072), a disable plan, `onProject` activation.
- **Settings**: `disabled_extensions` stays; workspace overrides keyed by the workspace identity in user configuration; preserved configuration of disabled extensions.
- **UI**: one core view model (`ExtensionsView`) consumed by the native view (NF-022) and, minimally, by the WebView list.

## 6. Reconciliation

| Item | Reconciliation |
|---|---|
| **P4-035** (extension API maturity) | Keeps local package install and removal, package format and integrity, authoring guide and validation command. Its "enable and disable per workspace or globally" moves to EM-012 and its "diagnostics view" to EM-004/EM-014; P4-035 builds on format 5 (EM-002) rather than adding its own metadata. Amendment text in [owner decisions](#7-owner-decisions). |
| **P4-036** (runtime evaluation) | Gains evaluation criteria from ADR 0072: per-extension memory and CPU accounting, real unload, cancellation and lifecycle hooks. EM-017 is conditional on its outcome. |
| **Docker services** (ADRs 0067-0069, DS-001..023) | `sorite.docker` is a bundled extension (DS-007) and uses category `services`; it gets the same disable contract (EM-008): cancel Sorite's own operations and streams, end owned CLI processes, drop sensitive caches, never touch the user's containers. Services stays a core subsystem; P4-028 database drivers will be bundled extensions under `databases`. No second manager. |
| **ADR 0005, 0033, 0051, 0055** | Unchanged: Tier 0/1 only, data contributions, no runtime. Format 5 is metadata only and runs nothing. |
| **ADR 0042** (ecosystem crates) | Three levels stay distinct: compiled in (Cargo feature), enabled (registry), active (activated). Disabling never claims to unload code. |
| **ADR 0043** (supporting files) | Stays core: plain-text and supporting-file editing is the fallback. |
| **ADR 0053, 0058** (access, proposals) | Grants, trust and access checks unchanged; disabling revokes nothing and loses no configuration. |
| **ADR 0054** (subsystem ownership) | Each subsystem implements deactivation for what it owns. |
| **ADR 0056** (AI) | Model provider kinds become bundled extensions; credentials stay in the credential store and survive disable. |
| **ADR 0057, P4-039** (remote) | `remote-development` is a category only; nothing remote is built. |
| **ADR 0064** (unsafe) | No `unsafe` needed. Per-process CPU on Windows and macOS uses existing safe crates or stays "unavailable" (EM-015). |
| **ADR 0065** (appearance packs) | Colour themes and icon packs are Tier 0 packs; first-party ones become individual bundled extensions; the minimal core theme and the procedural icon family stay as the fallback and cannot be disabled. |
| **Unified UI** (ADR 0062, UI-001..008) | The view is built natively with shared tokens and components (chips, toolbar, list, details pane); the Settings "Extensions" page links to it. |
| **NF-022** | The native Extensions view is built there, from the EM-004 view model; EM-005 is the amendment it implements. |

## 7. Owner decisions

| # | Decision | Recommendation |
|---|---|---|
| D1 | New fields as manifest format 5 or as optional format 4 fields | **Format 5.** Format 4 rejects unknown fields, so an older Sorite would refuse a format 4 file with new fields anyway; format 5 states the requirement. |
| D2 | Meaning of bundled, official, verified | **Bundled** = compiled into this build. **Official** = bundled, or published by Sorite through a trust anchor (none exists, so today official = bundled). **Verified** = reserved for signing; never shown until signing is approved. None is self-declared. |
| D3 | Which first-party features become bundled extensions in this plan | Git, each AI model provider kind, first-party colour theme families, icon packs (with ADR 0065), keymaps (new contribution point), plus Docker (DS-007) when it lands. Supporting languages, plain text, the minimal theme, terminal, tasks, search, indexing and Services/VCS/database infrastructure stay core. |
| D4 | Workspace-specific enablement | Allowed, stored in user configuration keyed by workspace, never read from the workspace. A workspace may disable anything and may enable only what is installed and permitted globally; dependencies and trust apply. |
| D5 | Disabling compiled-in code | Disabled means no registrations, no runtime state and no work; the code stays in the binary. Physical removal is a build option (Cargo features). Unloading is only possible with a runtime (Stage D). |
| D6 | Resource attribution | Show only what is measured: activation time and reason, owned subprocesses with OS memory/CPU, owned tasks and operations, errors, grants. In-process memory and CPU are "shared" unless a bounded cache reports its size. Linux first; other platforms "unavailable" until measured. |
| D7 | Categories | Closed, versioned vocabulary of 16 (R2) plus `other`; tags free, bounded, lower-case. |
| D8 | Placement | Stage A after the current Phase 3 checkpoint, by the Phase 3 queue owner (who owns `ide-extensions`/`ide-core`), with EM-005 folded into NF-022. Stage B and C in Phase 4 before P4-035. Stage D after the P4-036 decision. |
| D9 | P4-035 and P4-036 amendments | Apply the reconciliation above to both files on approval. |

## 8. Stages and placement

| Stage | Packages | Needs a runtime decision? | Placement (D8) |
|---|---|---|---|
| A: metadata, classification, discovery; editor enhancement extensions; VCS change markers | EM-001 to EM-006 with EM-005A to EM-005C (checkpoint) | No | After the owner clears the next Phase 3 checkpoint (after package 025), before 026; native view in NF-022 |
| B: first-party modularity and disable contract | EM-007 to EM-013 (checkpoint) | No | Phase 4, before P4-035 |
| C: diagnostics and resources | EM-014 to EM-016 (checkpoint) | No | Phase 4, before P4-035 |
| D: runtime-hosted extensions | EM-017, EM-018 (checkpoint) | **Yes** (P4-036) | After the owner's runtime decision |

Each stage ends with an owner review stop. The queue never interrupts Phase 3 or the native frontend queue.

## 9. Performance

- No new start-up work: format 5 fields are parsed with the manifest that is already read; the query index is built when the view opens and dropped when it closes.
- Bundled language extensions move from `onStartup` to `onLanguage`/`onWorkspaceContains`/`onProject` (EM-007), which removes start-up registration work.
- Disabled extensions: zero activations, processes, watchers, timers, tasks and cache entries, asserted by a test per subsystem (EM-008).
- Diagnostics sample resources only while the view is open, at a bounded interval; nothing polls otherwise.
- Advisory targets, recorded with environment: manager open with 256 extensions < 16 ms on the owner thread, query < 2 ms, disable of a language extension completes teardown < 250 ms (excluding a subprocess's own exit grace).

## Owner decision (2026-12-11)

The owner approved the plan, decisions D1 to D9 and ADRs 0070, 0071 and 0072, with these amendments (recorded in the ADRs, the specification and the packages):

1. **Enablement scopes:** explicit precedence of profile defaults, global preferences, workspace overrides and restrictions; a workspace preference never overrides security restrictions, compatibility, permissions or trust; overrides stay in user-owned configuration (EM-012).
2. **Deactivation correctness:** reject new work once deactivation begins; late results of cancelled work or older generations cannot publish diagnostics, register capabilities, change workspace state or fill caches; idempotent, bounded, safe under rapid cycles; never reported disabled while exclusive work runs; tests for cancellation, timeouts, partial teardown and stale results (EM-008).
3. **Shared resource ownership:** release ownership without disturbing other extensions; keep persisted indexes and configuration; never terminate user-owned containers, unrelated processes or external services (EM-008, DS packages).
4. **Lazy activation:** no circular activation; declarative detection metadata stays available for inactive extensions; expensive initialisation only when required; discovery, highlighting, project detection and restoration unchanged (EM-007).
5. **Performance validation:** before and after measurements of cold and warm start, process-tree memory, idle CPU, first-use activation latency, manager opening and filtering, deactivation, repeated enable and disable cycles and workspace switching; no shifting of start-up cost into interaction (EM-001, every checkpoint).
6. **Metadata validation:** evaluate SPDX options before a bespoke parser; authors, publishers, categories and tags searchable and sortable in the core query; trust provenance-derived (EM-002, EM-003).
7. **Frontend compatibility:** NF-022 integration as agreed; both frontends use the same authoritative contracts, no separate lifecycle or filtering (EM-004, EM-005).
8. **Runtime boundary:** Stage D only after an explicit P4-036 runtime decision; no runtime is approved or required by this plan.

Scheduling approved: Stage A after the current Phase 3 checkpoint, coordinated with NF-022 (read as: after the owner clears the Phase 3 stop that follows package 025, before 026); Stages B and C in Phase 4 before P4-035; Stage D only after the P4-036 decision; an owner stop at the end of every stage.

## Amendment after NF-013

Requested by the owner on 2026-12-11. **Approved the same day with clarifications** (ADR 0073 "Owner decisions"): both rainbow extensions disabled by default and independent; legacy preference only initialises enablement when no explicit preference exists; no guessed nesting depth; Rust providers authoritative, a frozen WebView copy only as a transitional exception; real-Git disable test in EM-009 and EM-013, not Stage A; `editor` category approved; measurements with neither, either and both extensions.

### What NF-013 left

- Rainbow brackets are computed in both frontends (`ide-workbench` `rainbow_spans`, WebView `guides.ts`), gated by the core setting `editor.rainbow_brackets`, with six literal tones.
- Indentation guides are drawn by the frontends in one colour from `Ide::indent_unit_of`; there is no rainbow variant.
- The decoration contract `sorite.decorations` 1 supports manifest patterns only: no compiled-in provider binding, no foreground or guide kind, no colour roles. **This is the gap**; ADR 0073 proposes the minimum reusable contract (version 2) rather than another mechanism.
- Change markers are already provider-neutral in the core: `Ide::vcs_document_changes()` returns provider hunks, the baseline comes from the provider's `base_revision`, actions from `change_actions`, and `ide-core/tests/vcs_diff.rs` already computes marks for a synthetic provider. What remains is naming ("change marks", AI context `GitChanges`), capability negotiation in the views still to be built (NF-019), and removal of markers when a provider is disabled (EM-009). No setting exists for them today; none is added.

### Assignment

| Work | Package | Owner |
|---|---|---|
| `sorite.decorations` 2, colour roles, decoration cache with generations, `ide-editor-decorations` crate | EM-005A | Phase 3 queue owner (core) |
| `sorite.rainbow-brackets`, `sorite.rainbow-indents` (both disabled by default), setting migration; frontends render core decorations and retire their copies | EM-005B | Phase 3 owner (core, crate, manifests); native frontend owner (rendering, appearance settings page in NF-023) |
| VCS change markers: naming in core, settings and docs; `GitChanges` renamed `VcsChanges` with a serde alias; synthetic-provider tests incl. disabled provider | EM-005C | Phase 3 owner (core, docs); native frontend owner (UI strings, guides) |
| Revert, annotations, staging and navigation negotiate provider capabilities | NF-019 amendment | native frontend owner |
| Disabling the real Git extension removes its markers (regression test) | EM-009 (done: `tests/extension_git.rs`) and checkpoint EM-013 | Phase 4 owner |

None of this changes the approved order: EM-005A to EM-005C run inside Stage A after the Phase 3 checkpoint; the native parts join NF packages the native thread already plans (NF-019, NF-022, NF-023).

### Which optional editor features should be extensions

A feature becomes a bundled extension when at least two hold: it is specialised to a technology, integration or taste; it owns resources worth releasing (processes, caches, watchers, computation on scroll or edit); it has its own settings or contributions; a third party could plausibly provide an alternative. A small toggle on shared infrastructure stays a setting.

| Feature | Verdict | Why / where |
|---|---|---|
| Rainbow brackets, rainbow indents | **Bundled extension** | Taste, per-scroll computation, own cache (EM-005B) |
| TODO highlights | **Bundled extension** (already) | Pattern decorations (`todo-highlights`) |
| Markdown preview | **Bundled extension, enabled by default** (owner decision) | Owns a preview host process (NF-021); categories `languages` and `productivity` |
| Language support, Git, AI provider kinds, themes, icon packs, keymaps, Docker, database drivers | **Bundled extensions** | ADR 0071 (EM-009 to EM-011, DS-007, P4-028) |
| Debugger prediction, code lenses, inlay hints, semantic tokens | **Part of the language extension** | They are provider roles; disabled with the language |
| Live templates and snippet sets | **Data in language or pack extensions** | Contributed data; the template engine stays core |
| Spell checking (future) | **Independently manageable bundled extension** when built (owner decision) | Dictionaries, background work |
| Bracket matching, auto-close, indentation guides, folding, multi-caret, find and replace, sticky scroll, word wrap, whitespace rendering, minimap, line numbers, breadcrumbs | **Core setting** | Essential editor infrastructure or a cheap toggle |
| Local history, search, indexing, terminal, tasks, run configurations, notifications | **Core** | Shared infrastructure (ADR 0071) |

## Amendment: extension-specific settings

Requested by the owner on 2026-12-11, with an addendum on navigation. **Approved the same day with clarifications** ([ADR 0074](../adr/0074-declarative-extension-settings.md) "Owner decisions": colour sequences reconciled with the six nesting roles, scope precedence including workspace-specific language values, no credentials in ordinary settings, reset semantics and safe persistence, disabled extensions configurable without activation, accessible navigation, EM-004A before the settings part of EM-005, one format 5 schema). Specification: [extension settings](../architecture/platform/extension-management.md#extension-settings).

### What exists and what is missing

The manifest already declares settings (`SettingContribution`, `SettingValue`, `SettingScope`) and `ide_extensions::setting_fields` generates `SettingField`s with a `SettingControl`. But the core has **no value store, no effective-value resolution, no change notification and no read API** for extension settings; declarations come from **active** extensions only (`Ide::contributed_settings`); and **no frontend draws** the generated fields. There are no groups, colours, sequences, sliders, reorderable lists, conditional visibility, validation messages, reset or search.

### Is a new ADR or package needed?

Yes to both. The value store, scope resolution, schema additions and the appearance binding are architectural, so ADR 0074 (now accepted); ADR 0073 gets a small addition (guide `style` and `opacity`, accepted with ADR 0074). One new package, **EM-004A** (core settings model), sits between EM-004 and EM-005 so the views have a model to render; nothing in the approved order moves.

### Reconciliation

| Item | Change |
|---|---|
| EM-002 | Format 5 reserves the settings additions; one schema change shared with ADR 0065 and ADR 0070 |
| EM-004 | `ExtensionsView` rows say whether an extension has visible settings (for the cog) |
| **EM-004A (new)** | Value store, scopes, effective values, schema additions, validation, upgrades, invalidation, `ExtensionSettingsView` with groups, search and reset; declarations of disabled extensions |
| EM-005 / NF-022 | Cog beside Enable/Disable; frame replacement with breadcrumb in the tool window header; state restored on return; shared navigation component |
| NF-023 | Settings > Extensions > [name] embeds the same settings component |
| EM-005A | Guide `style` and `opacity` (ADR 0073 addition); providers read settings through the core API |
| EM-005B | Rainbow Brackets and Rainbow Indents settings and live previews, as in the specification |
| EM-012 | Enablement scopes and setting scopes are separate; both are user-owned and never read from workspace files |

The order stays: Stage A after the Phase 3 stop following 025, owner stop at EM-006. No runtime is involved.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Owner-requested [contextual profiles and recommendations](../architecture/platform/extension-management.md#amendment-2026-12-23-contextual-extension-profiles-and-recommendations): EM-007/012 supply lifecycle and preference foundations; P4-035 owns catalogue, matching, recommendation UI and profile review/application after EM-016. Phase 4H measures it; Phase 4E populates it. No separate manager, marketplace, runtime or security scope.
