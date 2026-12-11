---
title: Appearance packs and semantic icons
---

# Appearance packs and semantic icons

:::caution Proposed
This specification goes with [ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md), which is **proposed** and awaits the owner's review. Nothing here is implemented. The audit, the third-party evaluation, the placement in the queues and the open decisions are in the [appearance packs plan](../roadmap/appearance-packs.md).
:::

Sorite lets a person choose, independently, how files, projects, workbench actions and code symbols are drawn, which colours the editor and the workbench use, and which typography profile applies. Each choice is an **appearance pack** contributed as data through the existing extension platform (ADR 0055, Tier 0) and the presentation registry (ADR 0051). Built-in and third-party packs use the same contracts. No code from a pack ever runs.

## 1. Model

```mermaid
flowchart LR
  subgraph Producers["Classification producers (existing metadata)"]
    L[Language registry<br/>detect path → language]
    N[Name rules<br/>manifest data]
    P[Project model<br/>projects, targets, source sets]
    F[Framework modules<br/>roles: controller, migration…]
    S[Symbols<br/>LSP and semantic facts]
    X[Exclusions and attributes<br/>generated, dependencies]
  end
  Producers --> C[Classification<br/>ordered semantic keys]
  C --> R[Resolver<br/>precomputed IconMap per slot]
  Sel[Appearance selection<br/>settings and profile] --> R
  Packs[Enabled packs<br/>validated data] --> R
  R --> Ref[IconRef<br/>glyph or asset + tint]
  Ref --> FE[Frontend icon cache<br/>lazy raster, bounded]
```

- **Classification** says *what a thing is*, as an ordered list of stable semantic keys. It is computed by the core from metadata that already exists. A pack never classifies.
- **A pack** says *how a key looks*: a mapping from semantic keys to visual assets.
- **The resolver** combines the person's selection with the enabled packs into an immutable, precomputed map, and answers "which icon for this classification" with hash lookups.
- **A frontend** draws the resolved icon. Asset decoding and rasterisation happen off the paint path into a bounded cache.

## 2. Categories (slots)

Each slot is selected independently. A bundle sets several slots at once; the person can then change any slot alone.

| Slot | Selects | Contributed as | Default |
|---|---|---|---|
| `file-icons` | Files and folders in trees, tabs, quick open, search results | Icon pack | Sorite file icons |
| `project-icons` | Project groups, projects, targets, frameworks, build systems | Icon pack | Sorite project icons |
| `workbench-icons` | Toolbar, activity bars, tool-window headers, actions, menus | Icon pack | Sorite workbench icons (the UI-002 set) |
| `symbol-icons` | Symbols in completion, structure, outline, navigation, breadcrumbs | Icon pack | Sorite symbol icons |
| `color-theme` | Editor colours, syntax colours and workbench colour roles | Colour theme | Sorite Dark |
| `typography` | Interface and editor font families, sizes, line height, ligatures | Typography profile | Sorite default |
| (bundle) | Any combination of the slots above | Appearance bundle | none |

One icon pack may serve several icon slots (a "complete" pack declares `slots = ["file-icons", "project-icons"]`); the person can still choose a different pack per slot. A pack that does not map a key falls through to the next layer (section 5), so mixing partial packs is always safe.

## 3. Semantic icon identifiers

Keys are lowercase ASCII, dot-separated, at most 96 bytes, from a **documented, versioned registry** (`ide-contracts::appearance::keys`, schema version 1). The registry is the public contract: a key, once published, is never renamed; it can be deprecated with an alias. Pack validation rejects keys outside the registry, except the open families marked *open* below, whose last segment is validated syntactically.

| Family | Keys (version 1) | Produced by |
|---|---|---|
| Resource | `resource.file`, `resource.folder`, `resource.folder.open`, `resource.root`, `resource.root.open`, `resource.symlink`, `resource.unreadable` | Explorer model |
| Name (*open*) | `name.<file name>` (exact, case-folded), `name.<parent>/<file name>`, `ext.<extension>` (single or compound, such as `ext.d.ts`, `ext.spec.ts`), `folder.<name>`, `folder.<name>.open` | Host matches the pack's tables; nothing else |
| Language (*open*) | `language.<language id>` | Language registry (existing `detect`) |
| File role | `role.test`, `role.generated`, `role.config`, `role.build-manifest`, `role.lockfile`, `role.docs`, `role.readme`, `role.license`, `role.changelog`, `role.ignore-file`, `role.env`, `role.secret`, `role.schema`, `role.resource`, `role.migration`, `role.controller`, `role.service`, `role.model`, `role.entity`, `role.component`, `role.route`, `role.view-template` | Language modules, project model, framework modules (section 4) |
| Folder role | `folder-role.source`, `folder-role.test`, `folder-role.generated`, `folder-role.resources`, `folder-role.dependencies`, `folder-role.output`, `folder-role.docs`, `folder-role.config` | Project model source sets, exclusions |
| Project | `project.group.<kind>` (*open*: `solution`, `cargo-workspace`, `gradle-build`, `npm-workspace`…), `project.<kind>` (*open*: `cargo-crate`, `dotnet-project`, `maven`, `npm-package`, `python-project`, `cmake`…), `target.library`, `target.binary`, `target.test`, `target.example`, `target.package`, `framework.<id>` (*open*), `build-system.<id>` (*open*) | Project providers (existing `ProjectDescriptor`, `TargetKind`), P4-007, framework modules |
| Symbol | `symbol.<kind>` for the 26 LSP symbol kinds (`file`, `module`, `namespace`, `package`, `class`, `method`, `property`, `field`, `constructor`, `enum`, `interface`, `function`, `variable`, `constant`, `string`, `number`, `boolean`, `array`, `object`, `key`, `null`, `enum-member`, `struct`, `event`, `operator`, `type-parameter`), plus `symbol.record`, `symbol.trait`, `symbol.macro`, `symbol.test`, `symbol.keyword`, `symbol.snippet`, `symbol.text` (completion kinds) | Language servers and semantic facts (existing `SymbolKind`, P4-002) |
| Symbol modifier | `modifier.static`, `modifier.abstract`, `modifier.deprecated`, `modifier.async`, `modifier.readonly`, `visibility.public`, `visibility.protected`, `visibility.internal`, `visibility.private` (overlays only) | Same |
| Database | `db.connection`, `db.database`, `db.schema`, `db.table`, `db.view`, `db.column`, `db.key`, `db.index`, `db.procedure`, `db.function`, `db.trigger`, `db.sequence` (reserved until database tooling is approved, P4-028) | Database tooling |
| Workbench | `workbench.<icon>` for every icon of the workbench set (`workbench.play`, `workbench.bug`, `workbench.search`…), `command.<command id>` (*open*, registered commands only) | Workbench, command registry |
| Safety (reserved) | `safety.trust`, `safety.untrusted`, `safety.permission`, `safety.warning`, `safety.ai-approval`, `safety.attribution`, `safety.sharing` | Built-ins only; **no pack may map them** |

Adding a key is a minor registry version; the resolver treats a key it does not know (from a newer pack) as unmapped and the pack still loads. Removing a key is never done; deprecated keys keep an alias.

## 4. Classification

Appearance is one new core subsystem (ADR 0054), `Appearance`, which owns the selection, the enabled packs' validated data and the `IconMap`s, and marks `Invalidation::Appearance` (ADR 0052) when they change. Classification is a **pure function** (`ide-core::appearance::classify`) over facts the caller already holds: the code that builds a row model passes the language, project and role facts it has from the owning subsystems, so the `Appearance` subsystem never reaches another subsystem. It turns an item into a `Classification`: at most 8 keys, most specific first, plus at most 4 modifier keys. It runs where the row models are built (explorer, tabs, quick open, search results, structure, completion) and is cached with the row model; it never touches the file system.

| Item | Keys, in order |
|---|---|
| File | `name.<parent>/<name>`, `name.<name>`, longest compound `ext.*` down to the single extension, file roles from producers, `language.<id>`, `resource.file` |
| Folder | `folder.<name>` (and `.open`), folder roles, `resource.folder` (and `.open`); roots get `resource.root` first |
| Project node | `project.group.*` or `project.*`, `framework.*` (primary framework first), `build-system.*`, `target.*` |
| Symbol | `symbol.<kind>`; modifiers as overlay keys |
| Workbench item | `command.<id>` when the item is a command, then `workbench.<icon>` |

**Producers reuse existing metadata only:**

- **Names and extensions**: matched against the selected pack's tables (exact name with parent, exact name, longest compound extension, single extension) using the path string the row already has. Case-folded with the same rule as the language registry.
- **Language**: the language registry's existing `detect(path)` (manifest `extensions` and `file_names`, plus the supporting-file formats).
- **File and folder roles from language modules**: a new declarative contribution, `[[contributes.classifications]]`, lets a language module state rules such as "`Cargo.toml` is `role.build-manifest` and marks its folder `project.cargo-crate`", "`*_test.go` is `role.test`", "`Migrations/` holds `role.migration`". Rules are names, suffixes and folder names, evaluated by the host with the same bounded matcher; no globs with backtracking, no content inspection.
- **Project roles**: the existing `ProjectDescriptor` and `TargetKind` (a target of kind `Test` makes its files `role.test` where the provider reports membership), later the logical project model's source sets (main, test, generated, resources) and project groups (P4-007).
- **Generated and dependency files**: the shared exclusion service (dependency folders), `linguist-generated` attributes (`linefiles`), and source sets marked generated.
- **Framework roles**: framework modules (P4-020 to P4-022) contribute `framework.*` keys for projects and `role.controller`, `role.migration` and the other code roles for files, from the facts they already compute.
- **Symbols**: the symbol kind and modifiers already returned by language servers (`lsp_types::SymbolKind`, completion item kinds, semantic token modifiers) and, later, semantic facts (P4-002).

Classifications that depend on analysis arrive later than the first frame: a row first shows its name-and-language icon, and updates when the producing subsystem emits its existing invalidation. No producer is woken for appearance alone.

## 5. Resolution and precedence

For each slot the resolver holds an immutable `IconMap` built when the selection or the set of enabled packs changes. Lookup walks two axes in a fixed order:

1. **Key order**: the classification's keys, most specific first (section 4).
2. **Layers**, for each key: (a) the person's per-key overrides (settings, optional, same schema), (b) the selected pack for the slot, (c) the pack's declared `extends` parent, at most one level, (d) the built-in Sorite pack for the slot.

**Layers are the outer loop**, so a selected pack's look stays consistent: its generic key beats a more specific key that only the built-in pack maps. The order is:

```text
for layer in [overrides, selected, extends, builtin]:
    for key in classification.keys:          # most specific first
        if layer maps key: return it
return builtin generic for the item kind     # always exists
```

So a selected pack that maps `language.rust` but not `name.cargo.toml` shows its Rust icon for `Cargo.toml`, not the built-in pack's manifest icon. The built-in pack is consulted only when the selected pack maps none of the item's keys. This is deterministic, independent of load order, and testable as a pure function.

- **Within a pack** every key maps to one entry (duplicates are a validation error), so there are no ties.
- **Variants**: an entry may give `dark`, `light` and `high-contrast` assets. Choice: the exact variant for the active theme kind; else the entry's default asset. High contrast falls back to the theme kind's variant.
- **Overlays**: modifier keys resolve in the same way to small overlay assets drawn at a fixed corner. A pack without overlays shows none; modifiers are never the only carrier of meaning (the name, tooltip or column shows them too).
- **Result**: `IconRef { asset: AssetRef, tint: Tint, overlay: Option<AssetRef> }`, where `AssetRef` is a built-in glyph (with optional badge text) or an asset handle, and `Tint` is `Original` (a colour icon, drawn as authored), `Role(IconTone)` (a monochrome icon tinted with a theme role, like today's `IconTone`) or `Text` (follows the text colour of the surface, for workbench icons).

Lookups allocate nothing on a hit: keys are interned at classification time, and the map is a `HashMap<KeyId, Entry>` plus name and extension tables keyed by case-folded strings.

## 6. Contribution schema

Appearance contributions are new kinds in the extension manifest. They need **manifest format 5** (the next format; formats 1 to 4 load unchanged, and a format 4 manifest that uses them is refused with the existing "needs format" error). Large mapping data lives in separate files inside the package, referenced by relative path, so the manifest limits of ADR 0055 (256 KiB, 64 contributions per kind) still hold.

```toml
format = 5

[[contributes.icon_packs]]
id = "acme.icons/acme-files"          # namespaced by the extension
label = "Acme Files"
slots = ["file-icons", "project-icons"]
mapping = "icons/acme-files.toml"      # relative, inside the package
schema = 1                             # mapping schema version
extends = "sorite.icons/files"         # optional, one level
license = "MIT"                        # SPDX expression, shown in Settings
attribution = "Icons by Acme contributors"   # plain text, bounded

[[contributes.color_themes]]           # format 5 successor of [[contributes.themes]]
id = "acme.icons/acme-dark"
label = "Acme Dark"
kind = "dark"
editor = { background = "#1e1f22" }
syntax = { keyword = "#cf8e6d" }
workbench = { panel = "#2b2d30", accent = "#3574f0" }   # non-safety roles only

[[contributes.typography]]
id = "acme.icons/acme-compact"
label = "Acme Compact"
interface = { family = "Inter", size = 12 }
editor = { family = "JetBrains Mono", size = 13, line_height = 1.4, ligatures = true }

[[contributes.appearance_bundles]]
id = "acme.icons/acme"
label = "Acme"
file-icons = "acme.icons/acme-files"
color-theme = "acme.icons/acme-dark"
typography = "acme.icons/acme-compact"

[[contributes.classifications]]        # language modules
language = "rust"
rules = [
  { name = "Cargo.toml", role = "build-manifest", folder_project = "cargo-crate" },
  { name = "Cargo.lock", role = "lockfile" },
  { folder = "benches", folder_role = "test" },
]
```

Mapping file (`schema = 1`):

```toml
[defaults]
file = "file"                     # asset or glyph name below
folder = "folder"
folder_open = "folder-open"

[assets]                          # name -> file in the package
file = { svg = "svg/file.svg", tint = "text" }
rust = { svg = "svg/rust.svg", dark = "svg/rust-dark.svg", tint = "original" }
manifest = { glyph = "file", badge = "MF", tone = "orange" }   # built-in glyph, no file

[map]                             # semantic key -> asset name
"language.rust" = "rust"
"role.build-manifest" = "manifest"
"ext.d.ts" = "typings"
"folder.src" = "folder-src"
"symbol.class" = "class"
```

Rules:

- A pack's entries are either **SVG assets** in the package or **built-in glyphs** (a workbench glyph name, an optional badge of 1 to 3 visible characters, a tone), the form the built-in Sorite packs use. A pack can therefore be pure data with no asset files at all.
- `tint`: `original` (colour, drawn as authored), `text` (monochrome, follows the surface's text colour), or a tone (`green`, `blue`, … `muted`, the existing `IconTone` roles).
- Colour themes set token **roles**, never named surfaces; workbench roles exclude the safety roles (section 9). A theme that fails a contrast minimum keeps the base theme's value for the failing role and reports it.
- Typography profiles name font families; they never ship font files (section 9). A family that is not available falls back to the bundled default, reported once.
- Bundles reference other contributions by id, including other extensions' ids. A missing reference leaves that slot unchanged and is reported.
- Every id is namespaced by the extension (ADR 0055, section 8). Built-in packs use `sorite.*` ids.
- Existing `[[contributes.themes]]` (formats 1 to 4) keep loading as colour themes with editor and syntax keys only.
- Language `icon = { badge, tone }` (format 4, NF-R10) keeps working: the built-in file pack reads it as the entry for `language.<id>`.

## 7. Packaging, lifecycle and selection

- Packs are installed, removed, enabled and disabled through the extension management of P4-035 (local packages, integrity digest, `InstallId`). There is no separate install path.
- **Validation runs at install and again when a package's digest changes**: the manifest, the mapping file and every referenced asset (section 9). A pack that fails is installed as *invalid* with its diagnostics, never partly applied. The validated result is cached per `(InstallId, digest)`.
- **Enabling** reads the mapping file (already validated) off the owner thread and builds the `IconMap`. Asset files are not read until an icon is first drawn.
- **Selection** lives in user settings under `[appearance]` (`file_icons`, `project_icons`, `workbench_icons`, `symbol_icons`, `color_theme`, `typography`, `icon_size`, `density`, optional `[appearance.overrides]`) and in application profiles as defaults (the existing `profile.rs` theme default generalises to all slots). Workspace and project settings cannot set appearance, so a repository can never restyle the person's IDE.
- **Live switching**: a change publishes the new `IconMap` atomically (an `Arc` swap with a generation) and emits a content-free `Invalidation::Appearance { slot }` (contract minor version). Frontends redraw; nothing restarts.
- **Recovery**: when a selected pack is removed, disabled, becomes invalid or incompatible (schema or host range), its slot resolves to the built-in pack, the stored selection is kept so the choice comes back on re-enable, and one notification says what happened. Missing or failing assets fall through to the next layer per entry and are counted in the extension diagnostics view.
- **Restore defaults** clears `[appearance]` for the active profile.

## 8. Rendering and caches

- **Built-in packs are procedural**: glyph polylines from the workbench set (`ide_workbench::model::icons`) plus badge text and a tone. They need no I/O, no decoding and no texture memory beyond what the UI-002 set uses today.
- **SVG assets** are parsed and rasterised by a leaf crate (proposed `ide-icons`) with no dependency on the core or a toolkit. A frontend asks its icon cache for `(AssetRef, pixel size, scale, variant)`:
  - hit: a texture handle, drawn at once;
  - miss: a raster job is queued on the existing background pool and the row draws the generic glyph of its item kind at the same size (no layout shift); the frame is repainted when the job completes.
- **Bounds**: parse cache 256 entries; raster cache 4 MiB of RGBA by default (an LRU keyed by pack generation), at most 8 raster jobs in flight, coalesced per frame. Settings can lower these; they cannot be raised above 16 MiB.
- **Release**: a pack switch bumps the generation; entries of older generations are evicted first and the previous pack's parsed trees are dropped when the old `IconMap` is released. Textures are freed with their entries.
- **Sizes**: `icon_size` `small` 14, `default` 16, `large` 20 logical points, rasterised at the exact device pixel size, so no resampling. Density (compact, default, comfortable) changes row height via the tokens; the icon box is never smaller than 12 points.
- The WebView workbench (frozen, NF-028) is not extended; it keeps its current icons.

## 9. Security

All third-party manifests, mapping files and assets are untrusted.

- **Paths**: relative, normalised, inside the package root, no `..`, no absolute paths, no symlinks (refused at install), at most 256 bytes, extension `.svg` only.
- **Limits** (refused, never truncated): mapping file 1 MiB; 8 192 map entries; 2 048 assets; SVG file 64 KiB; package appearance data 16 MiB in total; `viewBox` and declared size at most 1 024 units; 4 096 elements; nesting depth 16; 32 768 path commands; 32 gradient stops; 8 clip paths; attribute value 16 KiB.
- **SVG feature allow-list**: `svg`, `g`, `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `defs`, `linearGradient`, `radialGradient`, `stop`, `clipPath`, `title`, `desc`, with presentation attributes for fill, stroke, opacity, transforms and `currentColor`. **Refused**: `script`, `foreignObject`, `image`, `text`/`tspan` (fonts), `style` elements and CSS, `filter`, `mask`, `pattern`, `use`, `symbol`, `animate*`, `set`, event attributes (`on*`), any `href` that is not a local `#id` reference inside gradients or clip paths, any URL scheme, DOCTYPE, entity declarations and processing instructions.
- The validator parses with a strict XML reader (no DTD, no external entities), checks the allow-list and limits itself before handing the document to the renderer, and the renderer runs only on validated input. A per-asset raster time budget (50 ms) marks slow assets as failed.
- **No network, no processes, no callbacks**: packs are data; nothing in them can request a remote resource, start a program, or be called while rendering.
- **Safety-critical chrome**: the trust indicator, workspace-trust and permission prompts, security warnings, AI approval and extension attribution use the `safety.*` keys and reserved colour roles. Packs cannot map those keys, colour themes cannot set those roles, and the surfaces always carry a text label. A pack cannot change text, labels, order or position of any surface.
- **Text from packs** (labels, attribution, licence) is plain text, bounded (256 characters, attribution 1 024), with control and bidirectional override characters removed, as for presentation contributions.
- **Fuzzing**: the manifest, mapping and SVG validators get fuzz targets and a corpus of hostile packs (the existing `fuzz-testing` skill).

## 10. Accessibility

- Icons are decorative: a row's accessible name is its item name; an icon-only button's name and tooltip come from its command, never from a pack.
- Meaning is never carried by an icon or colour alone: roles such as test or generated are also shown in the tooltip or a column; overlays are supplementary.
- High-contrast variants are used when the high-contrast theme is active; monochrome tints follow the theme's contrast-checked roles. A colour (`original`) icon is drawn on a backing that keeps a 3:1 contrast where the theme requires it.
- Icon size settings scale with the interface scale; hit targets keep their token minimums.

## 11. Performance budgets

Advisory budgets, recorded with environment as AGENTS.md requires; no numeric CI gate. Measured against the implementation before packs exist (the "baseline") on the reference machine and the CI runners.

| Area | Budget |
|---|---|
| Startup with built-in packs | No added I/O; ready time within noise of the baseline (≤ 2 ms) |
| Startup with a third-party pack selected | First frame never waits; the pack's map is ready ≤ 50 ms after the first frame for 8 192 entries |
| Settled memory, built-in packs | ≤ +256 KiB over the baseline |
| Settled memory, one third-party pack, 1 000 visible rows drawn | ≤ +2 MiB over built-in (map, parse cache, raster cache in use) |
| Installed but unselected pack | ≤ 64 KiB (metadata only; budget B-4) |
| Resolution | Median ≤ 1 µs per item, no allocation on a hit |
| Large tree (100 000 entries, scroll through) | Frame time p95 within 5 % or 0.5 ms of the baseline, whichever is larger |
| Raster | ≤ 2 ms median per first-party-sized asset at 32 px; never on the paint path |
| Live switch | Visible rows redrawn with the new pack ≤ 250 ms; memory back within 10 % of the single-pack settled value after one minute |

## 12. Testing

| Requirement | Tests |
|---|---|
| Manifest and asset validation | Unit tests per rule and limit; schema round-trip; format 4 refusal of format 5 kinds |
| Precedence and fallback | Property tests of the resolver as a pure function: layer and key order, `extends`, variants, unknown keys, missing entries |
| Context-aware classification | Fixture workspaces per ecosystem (existing language fixtures): names, compound extensions, roles from manifests, test targets, generated paths, symbols from the fake language server |
| Missing, malformed, incompatible | Packs with missing files, broken SVG, unknown keys, newer schema, wrong host range: the pack is refused or falls through per entry; the IDE starts |
| Install, remove, switch | Install, enable, select, disable, remove, re-enable restores selection; bundle with a missing member |
| Profile persistence | Settings round-trip; profile defaults; restore defaults; workspace settings cannot set appearance |
| Cache invalidation and release | Generation eviction; memory after switch; no leaked textures (counted) |
| Frontend consistency | The resolver's output for a fixture corpus is snapshot-tested in `ide-core`; the native frontend draws what the resolver returns (scene tests) |
| Malicious assets | Hostile corpus (scripts, external references, entity expansion, deep nesting, huge viewBox, path bombs, traversal, symlinks) plus fuzzing |
| Visual regression and accessibility | Golden scenes of explorer, tabs, completion and structure with the built-in packs and a test pack, dark, light and high contrast, three sizes; accessible names unchanged by packs |
| Performance | Benchmarks for resolution, map build, raster, large-tree scroll and live switch in the existing harness (`tools/bench`, P4H-002) |
