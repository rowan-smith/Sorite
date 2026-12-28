---
title: Appearance packs and semantic icons
---

# Appearance packs and semantic icons

:::info Accepted with conditions
This specification goes with [ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md), accepted by the owner on 2026-12-11 with conditions that are written into the sections below. The classification contract, the built-in resolver and the `[appearance]` settings are implemented (NF-R13), and so are icon packs, colour themes, font profiles and bundles from extensions, and the high contrast themes (P4-035); see [Implemented so far](#implemented-so-far). The audit, the third-party evaluation, the order of work in the queues and the decision record are in the [appearance packs plan](../roadmap/appearance-packs.md).
:::

Sorite lets a person choose, independently, how files, projects, workbench actions and code symbols are drawn, which colours the editor and the workbench use, and which typography profile applies. Each choice is an **appearance pack** contributed as data through the existing extension platform (ADR 0055, Tier 0) and the presentation registry (ADR 0051). Built-in and third-party packs use the same contracts. No code from a pack ever runs.

## Implemented so far

| Part | Where | Notes |
|---|---|---|
| Key registry v1, `Classification`, `IconRef`, `Slot`, `Glyph`, `Badge`, `ClassifyRule` | `ide_contracts::appearance` | Process-local values, never serialised |
| `Invalidation::Appearance { slot }` | `ide_contracts` (invalidation version 1.4) | `None` means every slot |
| Language `classify` rules | Format 4 language contributions | Bundled language modules use them |
| `linguist-generated` | Git's ignore rules, through `Exclusions::generated` | Macros and quoted patterns are not read |
| `Appearance` subsystem, resolver, built-in packs, overrides, `[appearance]` | `ide_core::appearance`, `builtin/appearance/*.toml` | Overrides, the selected pack, the one it extends, then the built-in pack, tier by tier |
| `[[contributes.icon_packs]]` | `ide_extensions` (manifest format 6) | Ids are local to the extension; chosen as `publisher.extension/id` |
| Mapping files, loading, offers | `ide_core::icon_packs`, `appearance_packs` | Read on a worker; one mistake refuses the whole pack |
| Checking and drawing SVG | `ide_svg` | Leaf crate without `unsafe` |
| Icon thread, image cache, slow icons | `ide_core::icon_images` | See [as built](#as-built) |
| Textures and drawing | `apps/desktop/src/pack_icons.rs` | Pages of 512 by 512 pixels, two normally and at most eight |
| `Ide::classify_path`, `set_appearance`, `restore_appearance_defaults` | `ide_core` | `set_theme` writes `[appearance] color_theme` |

The built-in file pack maps no roles yet, so items look as they did before (language badges, generic glyphs); P5-002 completes the family.

### As built {#as-built}

Where the implementation differs from the sections below, this list applies.

- **Digests.** A package's listing already has the SHA-256 of every file, so `sha256` keys in the mapping are optional there. An extension folder copied in by hand has no listing: its mapping must give each file's digest, or the pack is refused with a message that says so.
- **Tints.** A built-in glyph is drawn in the text colour unless it says otherwise; an SVG file keeps its own colours unless it says otherwise. The key is `tint`, not `tone`.
- **Protected glyphs.** A pack cannot replace the alert, shield, eye and sparkle glyphs, which mark warnings, trust, sharing and AI.
- **Text.** A label or attribution with control or direction characters is refused instead of cleaned.
- **No cache of parsed trees.** An icon is parsed again for another size. Its image is cached, and sizes change rarely.
- **Slow icons.** An icon that takes more than 50 ms of processor time is tried once more, because one slow run on a busy machine says little. The second time it is given up. The two-second watchdog also counts processor time where the platform tells it (Linux); elsewhere it allows fifteen times as much elapsed time.
- **Priority.** The icon thread lowers its own priority on Linux only. It ends after ten idle seconds.
- **Colour themes.** Ids are local to the extension, as for icon packs. Themes for the editor alone and for the window share one set of ids. The window's `editor`, `current_line` and `gutter_text` roles follow the theme's editor colours. Hints on a hovered or selected row need 3.0, because Sorite Dark itself has 3.5 there. Syntax colours are not checked. The protected areas are listed in [theming](./theming.md#two-theme-layers).
- **Font profiles and bundles.** Choosing a profile clears the person's own font choices, which would hide it. `font_size` stays the editor's text size: its default, 14, leaves the size to the profile. A bundle is applied once and not remembered; Settings shows the bundle whose choices are all in place. **Restore defaults** also puts the packs back, and keeps `[appearance.overrides]`.
- **Not used yet.** No view draws `symbol-icons`, and buttons ask for their glyph's key and not for `command.*` keys. Overlays keep their own colours.

## 1. Model

```mermaid
flowchart LR
  subgraph Producers["Classification producers (existing metadata)"]
    L[Language registry]
    P[Project model]
    F[Framework modules]
    S[Symbols]
    X[Exclusions and attributes]
  end
  Producers --> C["Classification<br/>pack-independent facts"]
  C --> R["Resolver<br/>selected packs, precomputed"]
  Sel[Selection<br/>user settings, profile] --> R
  R --> Ref["IconRef<br/>glyph or asset + tint"]
  Ref --> FE["Frontend icon cache<br/>lazy, bounded"]
```

- **Classification** says *what a thing is*: its kind, its semantic roles, its language, project and framework. It is computed from metadata that already exists and **does not depend on which pack is selected**.
- **A pack** says *how things look*: tables from names, extensions and semantic keys to assets.
- **The resolver** does all pack-specific matching (file names, extensions) at lookup time against the selected packs' precomputed tables.
- **A frontend** draws the result. Asset decoding and rasterisation happen off the paint path into bounded caches.

## 2. Categories (slots)

Each slot is selected independently. A bundle sets several slots at once; the person can then change any slot alone.

| Slot | Selects | Contributed as | Default |
|---|---|---|---|
| `file-icons` | Files and folders in trees, tabs, quick open, search results | Icon pack | Sorite file icons |
| `project-icons` | Project groups, projects, targets, frameworks, build systems | Icon pack | Sorite project icons |
| `workbench-icons` | Toolbar, activity bars, tool-window headers, actions, menus | Icon pack | Sorite workbench icons (the UI-002 set) |
| `symbol-icons` | Symbols in completion, structure, outline, navigation, breadcrumbs | Icon pack | Sorite symbol icons |
| `color-theme` | Editor, syntax and workbench colour roles | Colour theme | Sorite Dark |
| `typography` | Interface and editor font families, sizes, line height, ligatures | Typography profile | Sorite default |
| (bundle) | Any combination of the slots above | Appearance bundle | none |

One icon pack may serve several icon slots. A pack that does not map something falls through to the built-in pack (section 5), so mixing partial packs is always safe.

The **default** for every icon slot is the procedural Sorite family: glyphs, badges and tones, with no files to load. An optional colourful first-party pack with recognisable language and framework marks is planned where each mark's licence and trademark policy permit it (plan, section 3).

## 3. Semantic keys

Keys are lowercase ASCII, dot-separated, at most 64 bytes, from a **documented, versioned registry** in `ide-contracts::appearance` (registry version 1). A published key is never renamed or removed; it can be deprecated with an alias. Adding a key is a minor registry version.

**Closed families** list every key in the registry. **Open families** take a registered identifier as their last segment: the identifier must exist in a host registry (languages, frameworks, project kinds, build systems, commands), which already have their own bounds.

| Family | Keys (registry version 1) | Kind |
|---|---|---|
| Resource | `resource.file`, `resource.folder`, `resource.folder.open`, `resource.root`, `resource.root.open`, `resource.symlink`, `resource.unreadable` | Closed |
| Code role | `role.controller`, `role.service`, `role.model`, `role.entity`, `role.migration`, `role.component`, `role.route`, `role.view-template` | Closed |
| Test and build role | `role.test`, `role.test-fixture`, `role.generated`, `role.build-manifest`, `role.lockfile` | Closed |
| File role | `role.config`, `role.docs`, `role.readme`, `role.license`, `role.changelog`, `role.ignore-file`, `role.env`, `role.secret`, `role.schema`, `role.resource` | Closed |
| Folder role | `folder-role.source`, `folder-role.test`, `folder-role.generated`, `folder-role.resources`, `folder-role.dependencies`, `folder-role.output`, `folder-role.docs`, `folder-role.config` | Closed |
| Language | `language.<language id>` | Open |
| Project | `project.group.<kind>`, `project.<kind>`, `framework.<id>`, `build-system.<id>` | Open |
| Target | `target.library`, `target.binary`, `target.test`, `target.example`, `target.package` | Closed |
| Symbol | `symbol.<kind>` for the 26 LSP symbol kinds, plus `symbol.record`, `symbol.trait`, `symbol.macro`, `symbol.test`, `symbol.keyword`, `symbol.snippet`, `symbol.text` | Closed |
| Modifier | `modifier.static`, `modifier.abstract`, `modifier.deprecated`, `modifier.async`, `modifier.readonly`, `visibility.public`, `visibility.protected`, `visibility.internal`, `visibility.private` | Closed |
| Database | `db.connection`, `db.database`, `db.schema`, `db.table`, `db.view`, `db.column`, `db.key`, `db.index`, `db.procedure`, `db.function`, `db.trigger`, `db.sequence` (used once database tooling is approved, P4-028) | Closed |
| Workbench | `workbench.<icon>` for each icon of the workbench set; `command.<command id>` | Closed; open |
| Safety | `safety.trust`, `safety.untrusted`, `safety.permission`, `safety.warning`, `safety.ai-approval`, `safety.attribution`, `safety.sharing` | Reserved to built-ins |

Names and extensions are **not keys**. A pack matches them in its own tables (section 6), and they are never interned.

### Unknown keys and forward compatibility

| A pack maps… | Result |
|---|---|
| A closed key this host knows | Used |
| A key with a valid family prefix that this host does not know (a newer registry) | Ignored and listed in the pack's diagnostics; the pack loads. A pack declares the registry version it was written for, and Settings says when it targets a newer one |
| An open key whose identifier is not registered now (a language that is not installed) | Kept, cheaply, as a string in the pack's table, and bound when the identifier appears (the map is rebuilt on the registry's invalidation) |
| A key with an unknown family, bad syntax, or a `safety.*` key | Validation error; the pack is invalid |

## 4. Classification

Appearance is one core subsystem (ADR 0054), `Appearance`, which owns the selection, the enabled packs' validated data and the resolver's maps, and marks `Invalidation::Appearance` (ADR 0052) when they change.

Classification is a **pure function** (`ide-core::appearance::classify`) over facts the caller already holds: the code that builds a row passes the language, project and role facts it has from the owning subsystems, so `Appearance` never reaches another subsystem. Its result is a fixed-size value with no strings:

| Field | Content | Bound |
|---|---|---|
| `kind` | File, folder, root, symlink, project group, project, target, symbol, database object, workbench item | One |
| `roles` | Role keys, ordered by the registry's fixed role priority (code roles, then test and build roles, then file roles) | At most 6; extra roles are dropped lowest priority first, deterministically |
| `language` | One language key | 0 or 1 |
| `project` | Project, framework and build-system keys, primary first | At most 4 |
| `modifiers` | Modifier keys | At most 4 |

Keys are `u16` ids into the registry and a bounded interner for open families (at most 8 192 interned identifiers, all from host registries; when full, a new identifier is treated as absent and the item falls back to its generic icon, and a diagnostic is recorded). File names, paths and resource identities are never interned or retained by `Appearance`. A classification is stored inside the row that owns it (explorer rows, tabs, results), so its memory follows those models' existing bounds; `Appearance` keeps no per-item cache.

**Producers reuse existing metadata only**:

- **Language**: the language registry's `detect(path)`.
- **Roles from language modules**: classification rules declared as data on the language contribution (`classify = [{ name = "Cargo.toml", role = "build-manifest" }, { suffix = "_test.go", role = "test" }, { folder = "Migrations", role = "migration" }]`): exact names, suffixes and folder names only, evaluated by the host's bounded matcher. No globs with backtracking and no content inspection.
- **Project facts**: `ProjectDescriptor` and `TargetKind` today (a `Test` target makes its member files `role.test` where the provider reports membership); source sets and project groups from the logical project model later (P4-007).
- **Generated and dependency files**: the shared exclusion service, `linguist-generated` attributes, and generated source sets.
- **Frameworks**: framework modules (P4-020 to P4-022) add `framework.<id>` keys to project rows (P4-035), where `<id>` is the last part of the module's id (`aspnetcore`, `django`). They come from detection, which reads the projects' own files after discovery. Code roles are the name rules of the language modules.
- **Symbols**: the symbol kind, completion kind and modifiers language servers already return; semantic facts later (P4-002).

Facts that need analysis arrive after the first frame: a row first shows its name-and-language icon and updates when the producing subsystem's existing invalidation arrives. Nothing is woken for appearance alone.

## 5. Resolution and precedence

The resolver answers, for a classification, the item's name (borrowed from the row) and a slot: which `IconRef` to draw. It walks **tiers** from most to least specific. Within a tier, the pack layers are tried in order: the person's per-entry overrides, the selected pack, then its `extends` parent (one level). The built-in pack is consulted only after every tier has missed in all pack layers, so a selected pack's look stays consistent, and a semantic role it maps can never be overridden by a generic extension mapping.

| Tier | Matches | Example |
|---|---|---|
| 1. Exact name with parent | The pack's `names` table, `parent/name` form | `.github/dependabot.yml` |
| 2. Exact name | The pack's `names` table | `Cargo.toml`, `Dockerfile` |
| 3. Semantic role | `roles`, in classification order | `role.controller`, `role.migration`, `role.test`, `role.generated` |
| 4. Compound extension with parent, then compound extension | The pack's `extensions` table, longest first | `d.ts`, `spec.ts` |
| 5. Single extension with parent, then single extension | The pack's `extensions` table | `rs`, `cs` |
| 6. Language | `language` | `language.rust` |
| 7. Project, framework, target | `project` keys, then the target key | `framework.aspnetcore` |
| 8. Generic | The `kind`'s resource key | `resource.file` |

```text
for tier in 1..=8:
    for layer in [overrides, selected, extends]:
        if layer matches tier: return entry
for tier in 1..=8:                         # same walk in the built-in pack
    if builtin matches tier: return entry
unreachable: the built-in pack maps every generic key (a test enforces it)
```

Folders use the same tiers with `folders` tables and folder roles; symbols use tiers 3 (`symbol.*`) and 8; workbench items use `command.*` then `workbench.*`.

- **Role as overlay instead of replacement.** A pack may list a role under `[overlays]` instead of `[map]`. That role then does not stop the walk: the base icon is resolved from the following tiers and the role's overlay is drawn on it (for example a Rust icon with a small "generated" mark). Modifier keys only ever resolve to overlays.
- **Within a pack** every name, extension and key maps once (duplicates are a validation error), so there are no ties. The walk does not depend on load order.
- **Variants**: an entry may give `dark`, `light` and `high-contrast` assets. In high-contrast mode an entry without a high-contrast asset is drawn monochrome in the high-contrast text role if its tint is `text` or a tone; a colour (`original`) entry without one falls back to the built-in procedural icon, which always has a high-contrast form.
- **Result**: `IconRef { base: AssetRef, tint: Tint, overlay: Option<AssetRef> }`. `AssetRef` is a built-in glyph (optional badge and tone) or a pack asset handle. `Tint` is `Original`, `Text` or `Tone(IconTone)`.
- **Cost**: tiers 1, 2, 4 and 5 are hash lookups of the case-folded name or its suffixes in the pack's tables, folded into a stack buffer (names over 255 bytes skip name tiers); tiers 3, 6, 7 and 8 are lookups by `u16`. No allocation on any lookup.

## 6. Contribution schema

Appearance contributions need **manifest format 6** (P4-035; format 5 was taken by discovery metadata). Formats 1 to 5 load unchanged; an older manifest using a format 6 kind is refused with the existing "needs format" error. Language `classify` rules (section 4) are an additive field of format 4 language contributions, like `icon` (NF-R10), because the classification contract comes before format 6 (plan, section 4).

```toml
manifest_version = 6

[[contributes.icon_packs]]
id = "acme-files"                      # chosen as acme.icons/acme-files
label = "Acme Files"
slots = ["file-icons", "project-icons"]
mapping = "icons/acme-files.toml"      # relative, inside the package
registry = 1                           # semantic key registry version written for
extends = "sorite.icons/files"         # optional, one level
license = "MIT"                        # SPDX expression, shown in Settings
attribution = "Icons by Acme contributors"

[[contributes.color_themes]]
id = "acme-dark"
label = "Acme Dark"
kind = "dark"                          # dark, light, high-contrast-dark, high-contrast-light
editor = { background = "#1e1f22" }
syntax = { keyword = "#cf8e6d" }
workbench = { panel = "#2b2d30", accent = "#3574f0" }   # themeable roles only

[[contributes.typography]]
id = "acme-compact"
label = "Acme Compact"
interface = { family = "Inter", size = 12 }
editor = { family = "JetBrains Mono", size = 13, line_height = 1.4, ligatures = true }

[[contributes.appearance_bundles]]
id = "acme"
label = "Acme"
file-icons = "acme.icons/acme-files"
color-theme = "acme.icons/acme-dark"
typography = "acme.icons/acme-compact"
```

Mapping file:

```toml
[defaults]                        # generic tier 8 entries
file = "file"
folder = "folder"
folder_open = "folder-open"

[assets]                          # asset name -> source, with its digest
file = { svg = "svg/file.svg", sha256 = "…", tint = "text" }
rust = { svg = "svg/rust.svg", dark = "svg/rust-dark.svg", sha256 = "…", sha256_dark = "…", tint = "original" }
manifest = { glyph = "file", badge = "MF", tint = "orange" }   # built-in glyph, no file

[names]                           # tiers 1 and 2
"Cargo.toml" = "manifest"
".github/dependabot.yml" = "dependabot"

[extensions]                      # tiers 4 and 5
"d.ts" = "typings"
"rs" = "rust"

[folders]
"src" = "folder-src"
"src.open" = "folder-src-open"

[map]                             # semantic keys, tiers 3, 6, 7, 8
"role.migration" = "migration"
"language.rust" = "rust"
"symbol.class" = "class"

[overlays]
"role.generated" = "generated-mark"
```

- Entries are SVG assets in the package or built-in glyphs (glyph name, optional badge of 1 to 3 visible characters, tone), the form the built-in packs use. A pack can be pure data.
- Asset digests are written by the packager or the importer and checked by the validator (section 9).
- Colour themes set token **roles**, never named surfaces, and only themeable roles (section 10).
- Typography profiles name font families available on the system or bundled with Sorite; packs never ship font files. A missing family falls back to the bundled default, reported once.
- Bundles reference contributions by id, including other extensions'. A missing reference leaves that slot unchanged and is reported.
- Ids are namespaced by the extension (ADR 0055); built-ins use `sorite.*`.
- Existing `[[contributes.themes]]` load as colour themes with editor and syntax roles only; language `icon` badges are the built-in file pack's `language.<id>` entries.

## 7. Packaging, lifecycle and selection

- Packs are installed, removed, enabled and disabled through the extension management of P4-035 (local packages, integrity digest, `InstallId`). There is no separate install path.
- **Validation at install** checks the manifest, the mapping file and every asset, and records each asset's digest. A pack that fails is installed as *invalid* with diagnostics and never partly applied. Install-time validation is an early report, not the guarantee: the guarantee is the load-time check in section 9.
- **Enabling** reads the mapping file off the owner thread and builds the resolver tables. Asset files are not read until an icon is first drawn.
- **Selection** lives in user settings under `[appearance]` (`file_icons`, `project_icons`, `workbench_icons`, `symbol_icons`, `color_theme`, `typography`, `icon_size`, `density`, `high_contrast`, optional `[appearance.overrides]`) and in application profiles as defaults. Workspace and project settings cannot set appearance.
- **Live switching** publishes new tables atomically (an `Arc` swap with a new **appearance generation**) and marks `Invalidation::Appearance { slot }`. Frontends redraw; nothing restarts.
- **Recovery**: when a selected pack is removed, disabled, invalid or incompatible, its slot resolves to the built-in pack, the stored selection is kept so the choice returns on re-enable, and one notification says what happened. Failing assets fall through per entry and are counted in the extension diagnostics view.
- **Restore defaults** clears `[appearance]` for the active profile.

## 8. Rendering, scheduling and caches

**The built-in path is procedural and separate.** Built-in packs draw glyph polylines from the workbench set plus badge text and a tone. They never start the icon worker, never touch the SVG crate and never wait for anything; they are also the placeholder for any pending third-party icon.

**Third-party SVG assets** go through one bounded pipeline:

```mermaid
sequenceDiagram
  participant F as Frontend (paint)
  participant C as Icon cache
  participant W as Icon worker (one thread, low priority)
  F->>C: get(asset, px, scale, variant, generation)
  alt cached
    C-->>F: texture
  else miss
    C-->>F: Pending (draw built-in glyph, same size)
    C->>W: job (bounded queue)
    W->>W: read bytes, check digest, validate, parse, raster
    W-->>C: pixels + generation
    C->>C: drop if generation is stale, else upload
  end
```

- **Worker**: one dedicated thread, started only when a third-party SVG pack is selected, at the lowest scheduling priority the platform allows. It does not use the core's background pool, so icon work cannot delay language intelligence, indexing or other interactive work.
- **Queue**: at most 64 pending jobs and 32 new jobs per frame; when full, the oldest job for a row no longer visible is dropped. One raster at a time.
- **Stale results**: every job carries the appearance generation; on a switch, queued jobs of older generations are dropped and finished results of older generations are discarded, never uploaded.
- **Sizes**: `icon_size` `small` 14, `default` 16, `large` 20 points, rasterised at the exact device pixel size (at most 128 pixels square), so no resampling. Density changes row height through the tokens; the icon box is never under 12 points.
- **Caches** (all measured in bytes, all with a ceiling settings cannot exceed):

| Cache | Default | Ceiling | Keyed by |
|---|---|---|---|
| Parsed trees | 1 MiB (estimated from node and segment counts) | 4 MiB | asset digest |
| CPU raster buffers | 2 MiB | 8 MiB | digest, pixel size, variant, generation |
| GPU textures (atlas pages) | 2 MiB | 8 MiB | same; freed with their entries |
| Pending jobs | 64 jobs, each ≤ 64 KiB of source | fixed | |
| Failed assets (negative cache) | 1 024 digests | fixed | digest |

- **Release**: a switch evicts older generations first; the previous pack's tables and parsed trees are dropped when no frame refers to them, and their textures are freed.
- The frozen WebView workbench (NF-028) is not extended.

### Pathological assets and cancellation

The SVG renderer is synchronous and cannot be interrupted once started. Measuring how long a raster took only **detects** a slow asset after the fact; it does not stop it. Protection therefore rests on prevention and containment:

1. **Prevention**: the structural limits of section 9 bound the work before rendering starts, and a cost estimate (path segments after flattening times covered pixels) refuses assets above a fixed ceiling without rendering them.
2. **Detection**: a raster that takes longer than 50 ms marks its digest as failed (negative cache), so it is never tried again in the session, and counts against its pack.
3. **Containment**: if one raster runs past a 2 s watchdog, the scheduler stops sending jobs to that worker, marks the pack *degraded* for the session (its slot shows built-in icons, with one notification) and starts at most one replacement worker per session. The stuck thread cannot be killed; it is left to finish and its result is discarded. Because the worker is separate and low priority, the rest of Sorite keeps working meanwhile.

## 9. Asset security

All third-party manifests, mapping files and assets are untrusted.

**Exact bytes are validated at use (no time-of-check to time-of-use gap).** The worker reads an asset into memory once (at most 64 KiB, refusing anything larger without reading on), checks its SHA-256 against the digest recorded in the validated mapping, runs the full validator on that buffer, and hands **the same buffer** to the parser. The renderer is never given a path. A digest mismatch marks the asset failed and the pack's integrity as broken in diagnostics.

- **Paths**: relative, normalised, inside the package root, no `..`, no absolute paths, no symlinks (refused at install and checked again when opened), at most 256 bytes, `.svg` only.
- **Package limits** (refused, never truncated): mapping file 1 MiB; 8 192 entries across all tables; 2 048 assets; appearance data 16 MiB per package.
- **Document limits**: file 64 KiB; `viewBox` and declared size at most 1 024 units; 4 096 elements; nesting depth 16; 32 768 path commands; a path closed at most 64 times in a row; 65 536 segments after flattening curves; attribute value 16 KiB; 32 gradient stops.
- **Reference expansion**: `href` only to a local `#id` from a gradient (inheriting stops or attributes) or a `clip-path`; chains at most 4 deep, at most 64 references per document, no cycles. `use` and `symbol` are refused, so no element is ever instantiated more than once.
- **Transformed geometry**: transforms must be finite and invertible, with scale factors between 1/1 000 and 1 000; the transformed bounding box of every element must stay within four times the `viewBox`; stroke widths at most the `viewBox` size. Anything outside is refused.
- **Decoded memory**: a raster is at most 128 × 128 pixels (64 KiB RGBA); a parsed tree is accounted for by node and segment counts against the parse cache.
- **Allowed elements**: `svg`, `g`, `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `defs`, `linearGradient`, `radialGradient`, `stop`, `clipPath`, `title`, `desc`, with presentation attributes for fill, stroke, opacity, transforms and `currentColor`.
- **Refused**: `script`, `foreignObject`, `image`, `text`, `tspan`, `style` elements and CSS, `filter`, `mask`, `pattern`, `use`, `symbol`, animation elements, event attributes, external or scheme URLs, DOCTYPE, entity declarations, processing instructions, and compressed SVG.
- The validator uses a strict XML reader with no DTD support, and runs before the parser sees the document.
- **Dependencies** (owner condition D2): `usvg`, `resvg` and `tiny-skia` in one leaf crate with `#![forbid(unsafe_code)]`, default features off (no text rendering, no system font discovery, no font memory-mapping, no embedded raster images, no compressed SVG where the crates allow it). The crate's record in dependencies.md states features used, transitive dependencies, licences, the unsafe code inside the dependencies, the security review and the measured binary-size change.
- **No network, no processes, no callbacks**: packs are data; nothing in them can fetch, start a program, or be called while rendering.
- **Text from packs** (labels, attribution, licence) is plain text, bounded (256 characters, attribution 1 024), with control and bidirectional override characters removed.
- **Fuzzing**: fuzz targets for the manifest, mapping and SVG validators, plus a hostile corpus (scripts, external references, entity expansion, reference cycles, deep nesting, huge or degenerate transforms, path bombs, traversal, symlinks, digest mismatch, files swapped after install).

## 10. Protected chrome, contrast and accessibility

**Protected chrome.** The trust indicator, trust and permission prompts, security warnings, AI approval, sharing state and extension attribution use `safety.*` icons and **safety colour roles** that only built-ins define. They are drawn on their own reserved backing with a fixed border, so no adjacent themeable role (status bar, banner, panel, toolbar or dialog background) can make them blend in or be obscured. They always carry a text label and keep their position. A pack cannot change text, labels, order, position or accessible names of any surface.

**Contrast is checked on composed surfaces.** A colour theme is validated by composing every state the workbench draws: each text and icon role over each surface it appears on, with translucent roles (hover, pressed, selection, current line) composited over their real base, including combined states (selected and hovered, focused and selected), the focus ring against each surface, disabled text, and every safety role against every themeable surface it can sit next to. The pairs and minimums extend the generated contrast table (4.5 for text, 3.0 for icons, large text, focus rings and non-text indicators). A role that fails keeps the base theme's value, together with the roles composed from it, and the theme's diagnostics list each replacement.

**High contrast.** Sorite ships built-in High Contrast Dark and High Contrast Light themes with the same roles, stronger borders and focus rings, and the icon fallback of section 5, so high contrast works without any pack.

**Accessible names and meaning** never come from a pack: a row's name is its item name; an icon-only button's name and tooltip come from its command. Roles such as test or generated are also stated in the tooltip or a column; overlays add to that, never replace it. Icon size scales with the interface scale and hit targets keep their token minimums.

## 11. Offline importer

`sorite pack import <folder or .vsix>` (P5-010) converts a **VS Code file icon theme** into an ordinary format 6 Sorite package, which then goes through the same validation as any package. Nothing from VS Code is loaded or executed at run time.

| VS Code | Sorite |
|---|---|
| `iconDefinitions` with SVG `iconPath` | `[assets]` with digests; each SVG validated, unsupported features reported |
| `file`, `folder`, `folderExpanded`, `rootFolder`, `rootFolderExpanded` | `[defaults]` and `resource.*` keys |
| `fileNames`, `fileExtensions`, including the one-parent-folder form (`system/win.ini`) and compound extensions (`d.ts`) | `[names]` and `[extensions]` with the same parent form; tier order matches VS Code's (name with parent, name, extension with parent, extension, language) |
| `folderNames`, `folderNamesExpanded`, `rootFolderNames`, `rootFolderNamesExpanded` | `[folders]` with `.open` entries |
| `languageIds` | `language.*` keys via a mapping table; unmatched ids reported |
| `light` and `highContrast` sections | `light` and `high-contrast` asset variants per entry |
| Font icons (`fonts`, `fontCharacter`), PNG assets, `hidesExplorerArrows`, `showLanguageModeIcons` | Not supported; reported |

- The importer writes a **report** with every dropped, changed or approximated item and a coverage count, and never describes a result as fully compatible unless the report is empty.
- The package records the **source** (name, version, URL if known), its **licence** and **attribution**, and is marked *imported for personal use*. Importing does not establish redistribution rights; Sorite never redistributes imported packs.

## 12. Performance budgets

Targets, to be verified; none is an established result. Advisory, recorded with environment, never a CI gate (AGENTS.md). Baseline: the implementation before packs, on the reference machine and the CI runners.

| Area | Target |
|---|---|
| Startup with built-in packs | No added I/O and no worker; ready time within noise (≤ 2 ms) |
| Startup with a third-party pack selected | First frame never waits; tables ready ≤ 50 ms after it for 8 192 entries |
| Settled memory, built-in packs | ≤ +256 KiB |
| Settled memory, one third-party pack, 1 000 visible rows drawn | ≤ +2 MiB over built-in, counting all of the items below |
| Installed but unselected pack | ≤ 64 KiB (budget B-4) |
| Resolution | Median ≤ 1 µs per item, no allocation |
| Large tree (100 000 entries, scrolled) | Frame time p95 within 5 % or 0.5 ms of the baseline, whichever is larger |
| Raster | ≤ 2 ms median per first-party-sized asset at 32 px; never on the paint path |
| Live switch | Visible rows redrawn ≤ 250 ms; memory back within 10 % of the single-pack settled value after one minute |

**Total resource accounting.** `Appearance` and the icon cache report, through the existing metrics, the bytes of: resolver tables, interned keys, parsed trees, queued jobs, CPU raster buffers and GPU textures, plus the worker's state. Measurements report the total, not only the process heap.

## 13. Testing

| Requirement | Tests |
|---|---|
| Manifest and asset validation | Unit tests per rule and limit; refusal of format 6 kinds in older formats |
| Precedence and fallback | Property tests of the resolver as a pure function: tier and layer order, roles beating extensions, overlays, `extends`, variants, high-contrast fallback, unknown and forward keys, generic coverage of the built-in pack |
| Classification | Fixture workspaces per ecosystem: roles from `classify` rules, test targets, generated paths, symbols from the fake language server; independence from the selected pack; role overflow order; interner limit |
| Missing, malformed, incompatible | Missing files, broken SVG, newer registry, wrong host range, digest mismatch, file replaced after install: refused or falls through; the IDE starts |
| Install, remove, switch | Enable, select, disable, remove, re-enable restores selection; bundle with a missing member |
| Profile persistence | Settings round-trip; profile defaults; restore defaults; workspace settings cannot set appearance |
| Caches and release | Generation eviction; stale results discarded; byte ceilings; textures freed (counted) |
| Scheduling | Queue bounds; watchdog and degraded pack; core pool and language work unaffected by a pathological pack |
| Frontend consistency | Resolver output for a fixture corpus snapshot-tested in `ide-core`; native scene tests draw what the resolver returns |
| Malicious assets | Hostile corpus and fuzz targets |
| Contrast and accessibility | Composed-surface contrast table for built-in and test themes, including safety roles; accessible names unchanged by packs |
| Visual regression | Golden scenes with built-in and test packs, dark, light, high contrast, three sizes (P5-003 harness) |
| Performance | Resolution, table build, raster, large-tree scroll, live switch and total resource accounting in the existing harness |
