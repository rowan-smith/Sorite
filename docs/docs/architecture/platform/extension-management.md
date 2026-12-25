---
title: Extension management
---

# Extension management

:::info[Status]
**Accepted direction, partly implemented.** Done: manifest format 5 and derived trust (EM-002), categories, the display status and the query (EM-003), and the view model (EM-004); evidence in the [extension management ledger](../../roadmap/extension-management-validation.md). The owner accepted ADRs [0070](../../adr/0070-extension-metadata-classification-and-discovery.md), [0071](../../adr/0071-first-party-functionality-as-bundled-extensions.md) and [0072](../../adr/0072-extension-deactivation-enablement-and-resource-attribution.md) on 2026-12-11 with amendments, which this page includes. [ADR 0073](../../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md) (decoration providers) was accepted the same day with clarifications; [ADR 0074](../../adr/0074-declarative-extension-settings.md) (extension settings) was accepted the same day with clarifications. Plan, audit and placement: [Extension management and modularity](../../roadmap/extension-management.md).
:::

Sorite is the platform; languages, version control systems, services, themes and other specialised capabilities are extensions to it, including Sorite's own. This page defines what an extension tells the manager about itself, what the manager derives from trusted data, how the user finds and filters extensions, what "disabled" guarantees and what the manager can honestly measure.

It builds on the [extension platform](./extension-platform.md) (tiers, format 4, activation, permissions, identity) and changes none of its rules: everything here is data and bookkeeping; no extension code runs.

## Metadata (manifest format 5)

Format 5 adds metadata fields to format 4. Formats 1 to 4 keep loading unchanged; they are upgraded in memory with derived categories and empty optional fields.

```toml
manifest_version = 5
id = "sorite.rust"
name = "Rust"
version = "0.4.0"
publisher = "sorite"
description = "Rust files, Cargo projects, rust-analyzer and lldb-dap."
categories = ["languages", "debuggers", "build-tools"]
tags = ["rust", "cargo", "rust-analyzer"]
license = "AGPL-3.0-or-later"
repository = "https://github.com/rowan-smith/sorite"
homepage = "https://sorite.dev"

[[authors]]
name = "Sorite"
kind = "organisation"   # or "person"
url = "https://sorite.dev"

[compatibility]
platforms = ["linux", "macos", "windows"]   # omitted: all
```

| Field | Rule | Existing equivalent |
|---|---|---|
| `authors` | 0 to 16 entries; `name` ≤ 128 bytes; `kind` person or organisation; optional https `url`. No e-mail addresses. | none |
| `publisher` | unchanged: the id namespace. Never a trust signal on its own. | existing |
| `categories` | 0 to 4 ids from the vocabulary below; unknown id is a warning and ignored | none (command `category` is unrelated and stays) |
| `tags` | 0 to 16; `[a-z0-9-]`, ≤ 32 bytes; deduplicated | none |
| `license` | SPDX expression, ≤ 128 bytes. EM-002 evaluates validation options (an existing maintained crate, or checked display text) before any bespoke parser; `NOASSERTION` allowed | none |
| `repository`, `homepage` | https URLs, ≤ 512 bytes; shown, never fetched | none |
| `[compatibility] platforms` | subset of linux, macos, windows; a mismatch makes the extension Incompatible with the reason | `host.api` covers API compatibility |
| `description`, `version`, `requires`, `conflicts` | unchanged | existing |

**Never in the manifest:** bundled, official, verified, install origin, install time, digest or signer. Those come from the host (below).

## Trusted classification

```mermaid
flowchart LR
  P[Provenance from the host] --> T{Trust}
  B[Build's bundled list] --> T
  S[Signer, once signing exists] -.-> T
  T --> Bundled
  T --> Official
  T --> ThirdParty[Third party]
  T -.-> Verified
```

- **Bundled**: `Provenance::BuiltIn`, i.e. the manifest is in this build's `BUNDLED_EXTENSIONS`.
- **Official**: bundled, or (later) signed by a Sorite trust anchor. Today official = bundled.
- **Verified**: reserved. Requires the signing and registry work the owner has deferred; the filter exists but matches nothing and the UI does not show the badge.
- **Third party**: everything else. A `sorite` publisher in a user folder is refused by the existing id rule.

Origin and provenance shown in details: source (built in, or folder path), content digest, first-seen and last-changed time (new fields on `InstallRecord`), signer (none), grants per workspace.

## Categories

`languages`, `services`, `version-control`, `themes`, `icon-packs`, `databases`, `frameworks`, `build-tools`, `debuggers`, `testing`, `code-quality`, `formatters`, `ai`, `remote-development`, `productivity`, `keymaps`, and `editor` (editor enhancements, approved with ADR 0073), and `other`.

Categories are for discovery only and never grant or restrict a capability. The vocabulary is versioned with the host API. When a manifest declares none, the registry derives them from contributions: languages → `languages`, themes → `themes`, `sorite.vcs.*` binding → `version-control`, debug role → `debuggers`, `sorite.files.format` → `formatters`, and so on; else `other`.

## Finding extensions

One pure, bounded query in `ide-extensions` (`ExtensionQuery`): the core parses it, matches records and sorts; frontends only render.

| Term | Matches |
|---|---|
| free text | case-insensitive substring of name, id, description, author, publisher, category or tag |
| `@bundled`, `@official`, `@verified`, `@thirdparty` | trust |
| `@installed`, `@enabled`, `@disabled`, `@active`, `@inactive`, `@failed`, `@incompatible`, `@permissions` | status (below); `@installed` matches every local record and exists for a future catalogue |
| `@category:x`, `@tag:x` | category or tag id; `@tag:` also matches categories, so `@tag:languages` works |
| `@author:x`, `@publisher:x` | substring of an author name or publisher id |

Authors, publishers, categories and tags are searchable and sortable through this one model (`@sort:author`, `@sort:publisher`, `@sort:category`). Both supported frontends send the query text to the core and render its result; neither filters or sorts on its own.
| `@sort:name\|author\|publisher\|category\|status\|version\|memory\|cpu\|activation` | ordering; resource sorts only where measured |

Different keys combine with AND; repeated values of the same key combine with OR (`@category:languages @category:themes`). Unknown terms are reported in the view and ignored. Bounds: 256 bytes, 16 terms. Free words must each match (AND). Double quotes keep a value with spaces together (`@author:"Acme Ltd"`). Keys and values are case-insensitive. An unknown category id is reported and matches nothing. A resource sort is accepted but reported as unavailable until EM-015 measures something, and the result is ordered by name. Ties are ordered by name, then id, and records without the sorted value (no author, no publisher) go last. `ExtensionQuery::to_text` writes the canonical text back, so chips and text stay one state.

Selectable chips in the view write the same terms into the query, so the text and the chips are one state. Clear filters empties both.

## Status

The display status is derived from the existing `ExtensionState` and `Lifecycle`; nothing new is stored.

| Status | Derived from |
|---|---|
| Disabled | `ExtensionState::Disabled` (user, workspace override or profile) |
| Incompatible | `Incompatible` (host API, platform) |
| Failed | `Invalid`, `Conflict`, `MissingDependency`, `Lifecycle::Failed` (reason shown) |
| Awaiting permissions | `NeedsConsent` |
| Inactive | `Enabled` and `Lifecycle::Inactive` (resolved, waiting for an activation event) |
| Active | `Lifecycle::Active` (or Activating/Deactivating, shown as transient) |

"Installed" and "Enabled" are filters over these, not statuses: every record is installed; enabled = Inactive or Active.

### Activation events

Existing: `onStartup`, `onLanguage`, `onCommand`, `onView`, `onWorkspaceContains`, and since EM-007 `onProject:<kind>` (a discovery report holds a project of that language id) and `onServiceKind:<id>` (parsed; Services fires it from DS-002, ADR 0067). The bundled language extensions dropped `onStartup` (EM-007); extensions that decorate every file (TODO highlights, rainbow indents), the theme and the keymap keep it, since their contributions apply from start-up anyway.

Rules (owner amendment 4):

- **Detection is data.** The declarative detection metadata of an enabled but inactive extension (file extensions, file names, root markers, `onWorkspaceContains` paths, project and service kinds, grammar names) stays registered when it is resolved, so language discovery, syntax highlighting, project detection and workspace restoration work exactly as before without activating anything.
- **Expensive initialisation is lazy.** Provider initialisation (servers, toolchain probes, caches) happens on first use, never at registration.
- **No cycles.** Activation events are evaluated by the core from detection data, never by another extension's activation. An activation that would be triggered, directly or through `requires`, by its own consequence is refused and reported; dependency resolution already rejects `requires` cycles.
- **First-use latency is measured** (below): start-up work is not simply moved onto the first interaction.

## Disable contract

Disabling an extension (globally, for a workspace or through a profile) goes through one **disable plan** before anything changes:

1. **Dependents**: enabled extensions that require it are listed; the user disables them too or cancels.
2. **Active operations owned by it**: running tasks, debug sessions, refactorings, Services operations. The user stops them, or disabling waits for them to end. Unsaved documents are never closed; they switch to plain text or a supporting-file language.
3. **Apply** in this order: refuse new activations and new work, cancel outstanding extension-owned operations, terminate exclusively owned subprocesses, remove watchers, release provider caches, unregister contributions and capabilities, mark the invalidations. User configuration and grants are kept.

```mermaid
stateDiagram-v2
  Active --> Deactivating: disable (generation g ends)
  Deactivating --> Deactivating: disable again (no-op)
  Deactivating --> Disabled: all exclusively owned work ended
  Deactivating --> DisableFailed: bound exceeded or teardown error
  DisableFailed --> Deactivating: retry
  Disabled --> Activating: enable (generation g+1)
```

**Correctness under asynchrony** (owner amendment 2):

- Every activation has a **generation**. Work started by an extension carries its generation; when deactivation begins, the generation ends and the core rejects new work from it.
- A result that arrives from a cancelled operation or an ended generation is **dropped at the boundary**: it cannot publish diagnostics, register capabilities, change workspace state or fill a cache. The check is in the core, not in the provider.
- Deactivation is **idempotent** (a second disable while deactivating is a no-op), **bounded** (each step has a timeout; a subprocess that ignores cancellation is terminated after its grace period) and **safe under rapid cycles** (enable during deactivation waits for it to finish, then starts a new generation).
- The extension is reported **Disabled only when its exclusively owned work has ended**. If a step fails or a bound is exceeded, it is reported as *disable failed* with the reason and the work still running, and it stays prevented from activating.
- Tests: cancellation, timeouts, partial teardown failure, stale results of an older generation, and 100 rapid enable and disable cycles with no leaked process, watcher, task or cache entry.

**Shared resources** (owner amendment 3):

| Kind | Example | On disable |
|---|---|---|
| Extension-owned runtime state | provider caches, decoration caches, a language server only it uses, its watchers | released |
| Shared infrastructure ownership | a server or watcher several extensions use; the index coordinator | its ownership is released; the resource stays while another active extension owns it |
| Persisted data | indexes, toolchain snapshots, local history | kept, unless it is useless without the extension and the user asks to clear it |
| User configuration and grants | settings, credentials, approvals | kept |
| Things the user owns outside Sorite | containers, external services, processes Sorite did not start | never touched |

Every core subsystem that holds per-extension state implements the deactivation step for what it owns (ADR 0054); the registry knows owners by the qualified provider id prefix (`sorite.rust/…`) already carried by `ide-process` `Owner.provider`.

:::info[Implemented in EM-008]

`Ide::extension_disable_plan` and `Ide::disable_extension` (module `extension_disable`). Owned work today: task, test and analysis runs of the extension's providers (their later output is dropped by the core), debug sessions of its languages, and a refactoring preview from its language server (closed, never applied). Agent-held runs and sessions are among them, so agent cleanup is not a separate path. Generations: `ExtensionRecord::generation` ends whenever the record leaves the enabled state; `ExtensionRegistry::lease`/`lease_live` check it, and discovery, analysers, embedded regions and artifact inspections drop stale results. The bound is `TEARDOWN_BOUND` (10 s); enabling while a teardown is recorded is refused rather than queued. Services operations join when Services exists (DS packages).

:::

**Fallbacks** that cannot be disabled: plain text, supporting-file languages (ADR 0043), the minimal core theme, the procedural icon family, the default keymap.

**Compiled in is not loaded.** A disabled bundled extension leaves its code in the binary and nothing else: no registrations, no state, no work. Removing code is a build option (Cargo features); unloading code exists only with a runtime (Stage D).

## Enablement scopes

Two kinds of input decide whether an extension runs: **preferences** (what the user wants) and **restrictions** (what is allowed). Preferences are layered; restrictions are not preferences and nothing overrides them.

| Layer | Stored in | Kind |
|---|---|---|
| 1. Profile default | profile extension defaults (existing) | preference, lowest |
| 2. Global user preference | user settings `disabled_extensions` (existing) | preference |
| 3. Workspace user preference | user-owned configuration keyed by workspace identity; never read from the workspace's files | preference, highest |
| Restrictions | security policy, compatibility (host API, platform), permissions not granted, workspace trust, invalid or conflicting packages | restriction |

```mermaid
flowchart LR
  P[Profile default] --> G[Global preference] --> W[Workspace preference] --> R{Restrictions allow?}
  R -->|yes| D[Dependencies resolve] --> E[Enabled]
  R -->|no| X[Not enabled, reason shown]
```

- The highest layer that states a preference wins among preferences. A workspace preference may therefore enable what is globally disabled, or disable what is globally enabled.
- Restrictions are applied after preferences and always win: a workspace preference can never override a security restriction, a compatibility requirement, a missing permission or workspace trust. An extension enabled by preference but blocked by a restriction shows why (Incompatible, Awaiting permissions, or not trusted here).
- Dependencies resolve last; an extension whose required extension ends up disabled is Failed with the reason.
- The view shows the effective state and which layer decided it, and lets the user change the global or the workspace preference.

### Implementation (EM-012) {#scopes-implementation}

- **Layers.** `ide_core::extension_scopes` resolves Default (bundled off-by-default list) < Profile (`[extensions] disabled`) < Global (`enabled_extensions` / `disabled_extensions`) < Workspace (`[workspace_extensions."<key>"] enabled / disabled` in the user's `settings.toml`). The key is `Ide::extension_workspace_key`, the same key grants use (the workspace definition file, else the first folder). A global enable now wins over a profile disable, also at start-up; before, the profile list was added after the global choice.
- **Bounds.** At most 256 workspaces (`MAX_WORKSPACE_PREFERENCES`) and 512 ids per workspace (`MAX_WORKSPACE_EXTENSION_IDS`). A new entry past either bound is refused with a message, and nothing is evicted. With no workspace open, a workspace preference is refused.
- **Restrictions.** The preference only sets the registry's `wanted`. `resolve` still applies invalid, incompatible, conflict, consent and dependency states after it. A preference to enable an invalid or incompatible package is refused and not stored. `ExtensionEnablement.restriction` reports why a wanted extension is not running.
- **Applying.** `Ide::set_extension_preference(id, scope, value, DisableChoice)` turns an extension off through the EM-008 disable plan. It returns `NeedsConfirmation` with the plan when the change would disable dependents or stop work that `choice` does not confirm, and nothing changes. Confirmed dependents get the same preference in the same scope. When the workspace changes, `extensions_roots_changed` calls `apply_enablement_scopes`. That compares each record's `wanted` with the layered preference, disables through `apply_disable` without recording a preference, and enables the rest. The cost is bounded by the number of records. `record_enablement` (the Enable/Disable buttons) writes to the scope that decides now.
- **Frontend.** The native Extensions details pane has an *Enablement* section with the deciding layer, any restriction, and one choice each for *All workspaces* and *This workspace* (Not set / Enabled / Disabled). A change that would disable dependents or stop work opens the existing disable prompt. `workspace_extensions` is in the settings schema (bounded); settings import skips it as not importable.

## Diagnostics and resources

| Measure | Source | Honesty rule |
|---|---|---|
| Activation reason and duration | registry, timed around registration | exact |
| Errors and failures | registry notes, provider errors | exact |
| Permission grants | `Grants` | exact |
| Owned subprocesses, memory, CPU | `ide-process` owners + OS (Linux `/proc`; macOS and Windows when implemented in safe code) | per process; a process shared by several extensions is marked **shared** with its owners listed |
| Background tasks and operations | owner-tagged jobs | count and kind |
| In-process memory | bounded caches that report their size | otherwise **shared** (core) or **unavailable**; never estimated |
| In-process CPU | none | **unavailable** until a runtime accounts it |

### Implementation (EM-014) {#diagnostics-implementation}

- **History.** Each registry record has a `History` of at most 16 events (`ide_extensions::history`), written by the registry's own transitions. Reasons are cut at 300 characters. An event repeated in a row is kept once and counted, and dropped events are counted. The history lives in memory only.
- **Start-up.** `finish_loading` keeps only what each record ended up as, because records are resolved again as each one is added.
- **Activation time.** The host times the pass that registers behaviour and calls `time_activations`. When a pass registers several extensions, each event carries the whole time and the number registered together; it is never divided.
- **Errors.** A language server that crashes or cannot run is an error of every extension whose languages use it. The first line of its message is redacted as for logs.
- **Now.** `Ide::extension_diagnostics(id)` reads owned operations (the disable plan's), processes and launch counts when a details page asks. `OwnedProcess.extensions` names the owners from the core's records: the provider of a run, the languages of a server, the owner of a debug session. Nothing is computed while the view is closed, and there is no new thread.

Resource sampling runs only while the Extensions view or a details page shows it, at most once a second, and stops when it closes.

### Implementation (EM-015) {#resources-implementation}

- **One sampler.** The Extensions view uses the resource monitor's sampler ([ADR 0087](../../adr/0087-resource-monitor.md)) and its 2 second interval. `Ide::set_extension_resources_visible` is a second reason to run it; it stops when neither the Resources view, the Extensions view nor `resources.sample_when_hidden` needs it.
- **When.** The view asks for samples only while it is shown and the selected extension has processes, or while the list is sorted by memory or CPU.
- **Owners.** `ResourceRow.extensions` comes from `OwnedProcess.extensions`, so memory and CPU follow the same ownership as diagnostics. A row with several owners is reported to each with the others named, and is in nobody's total.
- **Totals.** An extension's total is the sum over the processes only it uses. It is absent when one of them lacks the measure, or when the measure cannot be summed (RSS, working set, footprint). No figure is ever filled in with zero.
- **Inside the process.** No in-process cache reports its size for each extension today, so in-process memory and CPU are stated as not measured for each extension.

## Performance validation

Measured before (EM-001 baseline) and after each stage (owner amendment 5), with environment, on the corpus:

- cold and warm start;
- total process-tree memory, idle and with a workspace open;
- idle CPU;
- first-use activation latency (opening the first file of a language, the first VCS action), so start-up work is not hidden in interaction;
- Extensions view opening and filtering;
- deactivation of a language extension, Git and a decoration extension;
- 100 repeated enable and disable cycles (time, and memory before and after);
- workspace switching.

Improvements are reported only where measured. The numbers are advisory and never a CI gate.

## Frontends

The core owns lifecycle, enablement, the query, filtering, sorting and details. The native view (built in NF-022, as agreed) and the WebView list both use the same core contracts; neither implements its own lifecycle or filtering.

The contract (EM-004) is two calls, both built on request and never kept, so nothing is computed while no view is open:

- `Ide::extensions_view(query)` returns `ExtensionsView`: rows in the query's order, chip counts over every installed record, the parsed query, its problems and whether its sort is measured. A row has the name, id, version, authors, publisher, categories, tags, trust, status with its reason, and `has_settings`.
- `Ide::extension_details(id)` returns `ExtensionDetails`: the description, authors, licence, links and platforms. It also lists dependencies (each marked satisfied or not), reverse dependents, conflicts, contributions by kind, requested permissions with their reasons, grants per workspace (the open one first), origin (built in, or folder with digest and times), the signer (always none) and activation events.

A frontend refetches both on `Invalidation::Extensions`. To come back from an extension's settings, it keeps a `ListState` (query, selection, scroll anchor) and passes it to `ExtensionsView::restore`.

:::note[WebView]
The WebView workbench has been feature-frozen since Phase 3 013E (fixes only), and the owner confirmed the freeze at NF-018. Its list shows the registry's records as they are and does no filtering or sorting of its own, so the rule above holds. It does not get the query (no bridge addition) unless the owner asks for one before its disposition at NF-028.
:::

## Editor enhancement extensions

Rainbow brackets (`sorite.rainbow-brackets`) and rainbow indentation guides (`sorite.rainbow-indents`) are bundled extensions on the compiled-in first-party model, through `sorite.decorations` version 2 ([ADR 0073](../../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md), accepted with clarifications). Both are **disabled by default** and independent of each other.

| | Rainbow Brackets | Rainbow Indents |
|---|---|---|
| Colours | brackets by nesting depth, skipping strings and comments (the provider's lexical rules) | guides by indentation depth |
| Default | disabled | disabled |
| Roles | `editor.bracketNesting.1-6` | `editor.indentNesting.1-6`, user-customisable in appearance settings |
| Input | the document text, scanned from checkpoints with the provider's lexical rules | the document text and the language's tab size; guides at the indentation columns of the enclosing lines, so mixed and irregular indentation need no indent unit |
| Options | bracket pairs, unmatched brackets in the error colour | highlight the active indentation scope (off by default), line or band style, band opacity |
| When disabled | brackets use the base text style; generic bracket matching is unaffected | ordinary guides return if `editor.indent_guides` is on |
| Migration | `editor.rainbow_brackets` initialises enablement only if no explicit extension preference exists; idempotent; never overrides a later choice; the old key is read as a deprecated alias, never written | new |

Both compute only visible lines from valid incremental checkpoints (the contract and the cache are described in [themes and decorations](../theming.md#computed-decorations-and-nesting-roles); EM-005A); where the correct depth is not known yet, they omit the affected colouring rather than guess. Each keeps one generation-checked cache that is dropped on disable, and does no work while disabled. Colours follow theme roles, user overrides and high-contrast themes (ADR 0065 layering) and never carry meaning on their own. The Rust providers are authoritative; a frozen WebView TypeScript copy may remain only as a documented transitional exception.

**Implementation (EM-005B).** Manifests `extensions/editor/rainbow/brackets` and `extensions/editor/rainbow/indents` (format 5, category `editor`, tags `editor` and `appearance`) bind the providers in `ide-editor-decorations`. "Off by default" is a host table (`config::DEFAULT_DISABLED_EXTENSIONS`); turning one on is stored in `enabled_extensions`, which with `disabled_extensions` is the explicit preference the migration respects (`Settings::migrate_legacy`). `editor.rainbow_brackets` is read, never written, and reads as the extension's enablement, so the WebView's TypeScript copy is now gated by enablement: that copy is the documented transitional exception, not maintained or extended, removed at NF-028. Settings previews come from `Ide::decoration_preview`. Native rendering of the computed kinds and retiring `rainbow_spans` belong to the native frontend thread. User guide: [editor appearance extensions](../../guides/editor-appearance.md).

Markdown preview is a bundled extension enabled by default; future spell checking is an independently manageable bundled extension. Ordinary guides, bracket matching, folding and the minimap stay core settings.

## Extension settings

:::note[Accepted]
This section follows [ADR 0074](../../adr/0074-declarative-extension-settings.md), accepted on 2026-12-11 with clarifications (included here). Out of scope: custom extension UI, an executable runtime, a replacement settings framework.
:::

Extension settings extend the existing `SettingContribution`, `SettingValue`, `SettingControl` and generated view. The host validates, stores, resolves and renders them; no extension ships frontend code for ordinary settings.

| Topic | Rule |
|---|---|
| Storage | `[extensions."<id>".settings]` in user settings; workspace and language values in user-owned tables keyed by workspace identity and language id; never from workspace files |
| Effective value | most specific first: workspace-specific language value, workspace value, language value, user value, default; only the declared scopes are offered; the view shows the effective value and its source layer |
| Disabled extensions | declarations of every resolved extension are shown; editing stores values and activates nothing |
| Groups | `[[contributes.setting_groups]]` with order; `group` and `order` on settings |
| Visibility | `visible_when = { setting, equals }`, one equality within the same extension |
| New controls | slider and step on bounded integers; reorderable lists; `colour`; `colour_sequence` (generic, bounded 2 to 12; when role-bound, one entry per contributed role: six for the rainbow extensions) |
| Appearance | a colour setting with `role = "<prefix>"` edits the ADR 0065 user override of a role the extension contributes; default = theme; reset removes the override (never stores a copy of the theme colour); user scope only; no second colour store |
| Validation | typed error per field on write; removed settings' stored values kept but ignored; invalid stored values fall back to default with a visible note |
| Reset | removes the selected scope's override, restoring the inherited value; reset all affects only that extension's settings and owned appearance roles |
| Persistence | existing safe (atomic) configuration writes; runtime applies a change only after it is persisted; a refused or failed write changes neither file nor runtime |
| Sensitive values | ordinary settings never hold passwords, keys, tokens or credentials; such declarations are refused; the credential store is used instead; sensitive values never reach diagnostics, logs or the search index |
| Disabled extensions | readable and editable without activation, providers or background work; host previews work without activation; the cog depends on visible settings, not enablement |
| Accessibility | keyboard navigation throughout, accessible colour controls (names, text entry, contrast information), keyboard reordering of colours |
| Changes | one `ExtensionSettings { extension, keys }` invalidation (vocabulary 1.6; named so it is not confused with the core settings); providers re-read only their keys; no restart |
| Permissions | settings never change grants, trust or access |

**Implementation (EM-004A).**

- **Manifest.** Format 5 adds `setting_groups`, `group`, `order`, `visible_when`, `scopes` (a list, instead of format 4's single `scope`; `workspace` and `language` together also offer the workspace's value per language), integer `step` and `slider`, list `reorderable`, and the `colour` and `colour_sequence` value types. Formats 1 to 4 refuse them.
- **Role ownership.** Which extension owns a role sequence is decided by the host, never by a manifest. The built-in table is `ide_contracts::colour_roles`: `editor.bracketNesting` belongs to `sorite.rainbow-brackets`, `editor.indentNesting` to `sorite.rainbow-indents`, six roles each, with dark and light fallbacks until themes define the roles (EM-005A). A setting may bind only roles its own extension owns, and never `safety.*`.
- **Credentials.** A text or list setting whose id or title names a password, passphrase, secret, token, API key, access key, private key or credential is refused at validation.
- **Model.** `ide_extensions::settings` holds the value store (`ExtensionSettingValues`), validation (`validate`, typed `SettingError`), resolution (`effective`, with the source `SettingLayer` and a note for an ignored value) and `ExtensionSettingsView` (groups in order, fields with value, default, source, writable layers, stored layers, visibility, note, roles and colour preview; search over titles, descriptions and ids).
- **Host.** `Ide::extension_settings_view`, `extension_setting` (the read API for providers), `set_extension_setting`, `reset_extension_setting` and `reset_extension_settings`. Writes change a copy of the settings, save it atomically, and only then replace the running settings and mark the invalidation. Values stored under an old extension id are read for the new id and moved on the next write. Role-bound colours write `[appearance.overrides.colours]`; `Ide::set_appearance` refuses unknown and `safety.*` roles there.

**Navigation.** A cog beside Enable/Disable, only for extensions with a visible setting, replaces the Extensions tool window's frame with that extension's settings. The frame header shows *Extensions > [name] > Settings*; choosing *Extensions* restores the list with its query, filters, sort, selection and scroll position. The tool window keeps its size; the settings view scrolls independently; changes apply immediately where supported. Settings > Extensions > [name] embeds the same component and model. Quick settings may use anchored popovers. The frame-replacement navigation is a shared workbench component.

```mermaid
flowchart LR
  L[Extensions list] -- cog --> S[Extension settings]
  S -- breadcrumb Extensions --> L
  D[Settings dialog: Extensions > name] --> S2[Same settings component]
```

**First users.**

| Rainbow Brackets | Rainbow Indents |
|---|---|
| Colour sequence bound to `editor.bracketNesting` (reorder, per-colour override, reset to theme) | Colour sequence bound to `editor.indentNesting` (reorder, per-colour override, reset to theme) |
| Bracket pairs coloured: `()`, `[]`, `{}` (toggles) | Highlight active indentation scope (toggle) |
| Unmatched brackets in the error role (toggle) | Guide style `line` or `band`, opacity slider (ADR 0073 addition) |
| Live preview on a fixed nested sample | Live preview on a fixed indented sample |

## VCS change markers

The gutter marks for added, modified and deleted lines are named **VCS change markers** in editor features, settings and documentation. `Ide::vcs_document_changes()` is unchanged. Markers are provider-neutral; the provider chooses the baseline (Git: the index) and declares change actions. Revert, annotations, staging and navigation are offered only when the provider declares the capability; no Git-style index or staging is assumed. Disabling a VCS provider removes its markers and contributions. Synthetic-provider tests prove independence from Git (EM-005C); the regression test for disabling the real Git extension is in EM-009 and the Stage B checkpoint.

**Implementation (EM-005C).** `ide_vcs::diff::Hunk::marker()` gives the marker kind (`ChangeMarker::Added`, `Modified`, `Deleted`) from the diff alone. The AI context source is `ContextRequest::VcsChanges` / `SourceKind::VcsChanges` (label `vcs-changes`); neither type is stored or serialised, so no alias is needed. Per-provider disabling does not exist before the disable contract (EM-008) and Git as a bundled extension (EM-009): until then the tests prove markers without Git and that turning version control off drops them.

## Amendment 2026-12-23: contextual extension profiles and recommendations

**Planned, owner-requested 2026-12-23.** Provide documented extension sets for every supported language and contextual suggestions for frameworks, dependencies and ecosystems (Minecraft plugins, EF Core). P4-035 owns the shared mechanism after EM-016; Phase 4E populates it. What exists is under [Implementation](#profiles-implementation).

### Implementation (P4-035) {#profiles-implementation}

**Existing** since P4-035 ([ADR 0114](../../adr/0114-extension-profiles.md), proposed). The rest of this section is the plan it was built from.

- **Catalogue.** `/extensions/profiles.toml`, read by `ide_extensions::profiles` (strict, bounded: 256 KiB, 256 profiles, 64 extensions and 32 conditions a list, includes 8 deep and acyclic). It names only extensions that are part of Sorite; CI checks that and that the [published table](../../reference/extension-profiles.md) is current.
- **Facts.** `ide_core::extension_suggestions` reads on its own thread after project discovery, and again when discovery, a manifest, a lockfile or a profile file changes. It uses the project model, the framework modules' detection and the providers' manifest readers. It runs no tool, uses no network and does not poll. At most 64 projects; the page says when there were more.
- **Unknown is not absent.** Each source is *all*, *partial* or *unknown*. A profile that could not be decided is listed with why.
- **Choice.** `Ide::turn_on_extensions` records ordinary preferences through `set_extension_preference`, one by one. Needs, conflicts, permissions, trust and compatibility decide as always.
- **Kept.** What was put away and announced is in `extension-suggestions.toml`, by workspace key, in the person's configuration.
- **Not delivered.** Profiles in third-party manifests (ADR 0114, decision 7), advice about unused extensions, a page in the WebView frontend (frozen; it lists and toggles extensions as before), and persisted detection results: they are read again at each open.

### Catalogue and profile composition

Keep application profiles (theme, language-service and resource defaults) intact. Add a versioned declarative catalogue of composable extension recommendation profiles: language, build system, framework, dependency, ecosystem, infrastructure, workflow and user-defined. Application profiles can refer to these sets as defaults; multiple projects can match different profiles in one workspace. Distinguish baseline/core capabilities, recommended and optional extensions; recommendations are not hard extension dependencies. Resolve inheritance deterministically, reject cycles, bound size/depth, deduplicate by canonical ID and retain reasons. Use the registry for alias, version, platform, host compatibility, conflicts, permissions and dependency resolution. Mark missing, gated, unsupported and incompatible entries honestly.

Generate published language/framework matrices from this catalogue and validate consistency in CI. Cover Rust, C#, Java, JS/TS, Python and C/C++ initially, and every later supported language. Record purpose, supported versions/platforms (unknown where unverified), baseline, recommendations, optional companions and activation conditions. Offer review/select/apply, comparison and import/export in the existing manager. Applying a profile is explicit user-owned enablement, with preview of dependency/conflict/permission changes and reported failures; never reset unrelated preferences or automatically disable previous choices.

### Detection and evidence

Consume existing logical project model (ADR 0103), dependency graphs and framework facts (P4-020–022), static-first. Prefer exact dependency/plugin identities and resolved versions when available; distinguish declared/partial/stale facts, project kind and weak file markers. No new ecosystem parser in the core, no per-extension recursive scans, tool execution or network requests for recommendations. Detection must not depend on activating the recommended extension. Use bounded declarative any/all predicates over language, project type, dependency/plugin identity/version and file markers, not executable expressions. Incrementally recompute affected projects on existing invalidations; retain evidence, origin and revision, invalidate stale/removed matches and never equate unknown with absent. Persist reusable schema-versioned bounded metadata where useful.

### UX and safety

One core-owned recommendation model through shared contracts, native Extensions view by default and maintained WebView frontend. Persistent Recommended for this workspace section grouped by project/profile; show why suggested, evidence/freshness, compatibility, availability, installed/enabled/active status and permission/dependency requirements. Offer Review, Enable selected, Dismiss, Don't recommend again for this workspace and reset. Coalesce quiet notifications, deduplicate, never interrupt typing or repeat every open. Detect dependency changes; remove stale suggestions without disabling extensions. Optional unused-extension advice uses bounded local evidence and explicit confirmation, never automatic disable. Detection and recommendation are derived metadata, not new lifecycle states.

Reuse ADR 0072 and EM-012: profile defaults < global user preferences < workspace user preferences; policy, compatibility, trust and permissions always win; dependencies resolve last. Project relevance routes activation but does not create a new enablement/security scope; project-specific enablement would need a separate ADR. Preserve approved bundled defaults, including EF Core; show relevant capabilities even if enabled. No service starts merely because a recommendation exists.

A proposed repository file (e.g. `.sorite/extensions.toml`) may declare profile IDs, recommendations and recommendation exclusions only. Treat it as untrusted advisory data: no automatic install, enablement, execution, permission grants, network access or override of user preferences/security. User/imported profiles are data-only and previewed before applying. Installed third-party manifests may eventually contribute bounded validated detection/profile metadata with provenance visible, never claiming first-party trust. P4-035 records a proposed ADR for schema/contribution mechanism, retains format 5 compatibility and never silently accepts unknown fields. No marketplace or executable runtime decision.

### Initial coverage

| Context | Candidate recommendations (only if delivered and compatible) |
|---|---|
| Rust/Cargo | Coverage Lens, Build Detective, Generated Code Explorer, Memory Layout Explorer |
| C#/.NET | Coverage Lens, Dependency Injection Explorer, Generated Code Explorer; ASP.NET Core, EF Core, Blazor and Aspire when detected |
| Java/Maven/Gradle | Coverage Lens, Build Detective, Spring Boot, Gherkin, Minecraft when detected |
| JS/TS | React, Angular, Vue, CSS Explorer, Colour Preview, Accessibility Lens, Snapshot Testing as applicable |
| Python | Coverage Lens, Django and applicable framework/template features |
| C/C++ | Build Detective, Crash Lab, Binary Explorer, Memory Layout Explorer, Coverage Lens where supported |
| Cross-language | Error Lens, Gitignore Generator, Docker, Kubernetes, OpenAPI, Protobuf, JSON Schema Studio, Data Tools as appropriate |

Minecraft: Paper/Spigot/Bukkit dependencies or descriptors, Fabric Loom or NeoForge build facts recommend `sorite.java.minecraft` (P4E-030), covering project support and run configurations in one extension; suggest supported version/workflow and supporting-file tooling. EF Core: package/provider facts recommend `sorite.dotnet.efcore` (P4E-015), covering model and migration workflows; offer compatible SQL, injection and database tooling where available and separately approved. ASP.NET Core, Spring Boot, React, Angular, Vue, Blazor, Django, Aspire and all future official integrations publish their own detection/compatibility entries. Also cover Dockerfile/Compose, Kubernetes manifests, OpenAPI, proto and Cucumber signals. File names alone are not proof. Gated Terraform/database capabilities are not presented as usable. These are candidates, not invented extension IDs or delivered functionality.

### Performance and acceptance

Off startup critical path; reuse progressive facts, bounded event-driven work/output/cache/UI updates, cancellation, existing invalidations and teardown. No polling, second registry or lifecycle/settings engine. P4H measures cold/warm first frame, first edit, recommendation readiness, manager latency, idle CPU, process-tree memory, activation/reclamation, workspace switches and dependency churn; P4E repeats with expanded catalogue. Numbers advisory only.

Tests: malformed/oversized/cyclic profiles, compatibility and alias resolution, deterministic composition, positive/negative/partial/stale detection (Minecraft and EF Core fixtures), version/platform constraints, user precedence/trust, hostile metadata/no automatic external effects, suppression/reset, dependency invalidation, polyglot/multi-root, cancellation/teardown/no idle polling, native/shared contract UX and generated documentation consistency. Provide product docs and real native screenshots of recommendation/review/suppression; do not claim unavailable integrations.
