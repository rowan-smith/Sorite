# 0065: Declarative appearance packs with semantic icon classification

- Status: Accepted by the owner on 2026-12-11 with the conditions recorded at the end of this record. Before: Proposed (2026-12-11).
- Date: 2026-12-11
- Builds on [0005](./0005-extension-execution-model.md), [0044](./0044-native-workbench-and-editor.md), [0051](./0051-contribution-registries.md), [0052](./0052-core-invalidation-events.md), [0054](./0054-subsystem-ownership.md) and [0055](./0055-extension-platform.md); specification: [appearance packs and semantic icons](../architecture/appearance-packs.md); plan: [appearance packs](../roadmap/appearance-packs.md)

## Context

The owner asked for independently selectable file, project, workbench and symbol icon packs, colour themes, typography profiles and bundles, in the spirit of Atom Material Icons and Material Icon Theme, built on the existing declarative extension model rather than a new plugin system.

Before this record: one built-in outline icon set drawn from polylines (UI-002); file-type badges contributed by language modules (`icon = { badge, tone }`, manifest format 4); editor-only colour themes from extensions; application colours fixed to the built-in tokens; no icon packs, no asset loading, no SVG renderer, no appearance selection beyond the theme id.

## Decision

1. **Appearance is presentation data.** Icon packs, colour themes, typography profiles and appearance bundles are Tier 0 contributions (manifest format 5) registered through the presentation registry. No executable runtime, callback, process, network access or marketplace dependency is added for them.
2. **Separate slots.** File, project, workbench and symbol icons, colour theme and typography are selected independently; bundles only set several slots at once.
3. **Classification is the core's job and does not depend on the pack.** The core classifies items into fixed-size facts (kind, ordered roles, language, project and framework keys, modifiers) from a documented, versioned key registry, using metadata that already exists. Language modules declare classification rules as data. Packs contain only tables; name and extension matching happens at resolution.
4. **Deterministic tiered resolution.** Tiers run from most to least specific: exact name with parent, exact name, semantic role, compound then single extension, language, project, generic. Within a tier the person's overrides, the selected pack and its single `extends` parent are tried; the built-in pack only after all tiers miss. A role a pack maps therefore beats any extension mapping; a pack may instead draw a role as an overlay. The built-in pack maps every generic key, so every item has an icon.
5. **Built-in packs are procedural and independent** of third-party asset loading. Third-party packs may also use restricted SVG, whose exact bytes are digest-checked and validated in memory immediately before parsing, rasterised on one low-priority worker into byte-bounded, generation-keyed caches.
6. **Protected chrome.** `safety.*` icons and safety colour roles are reserved to built-ins and drawn on a reserved backing; packs cannot change text, labels, layout or accessible names.
7. **User scope only.** Appearance is chosen in user settings and application profiles; workspace and project settings cannot set it.
8. **Colour themes may set workbench colour roles** except safety roles, validated against composed surfaces. This amends the rule in [themes and decorations](../architecture/theming.md) that application colours are built-in only.

## Alternatives considered

- **A dedicated icon-theme plugin system or VS Code-compatible loader.** Fast ecosystem access, but a second contribution path and a commitment to another product's format. Rejected; an offline importer covers migration.
- **Packs that match by glob or content.** Puts classification logic in untrusted data and duplicates language knowledge. Rejected.
- **Extension mappings before roles** (VS Code's order). Lets a generic `.cs` mapping hide controllers and migrations. Rejected at the owner's review.
- **One complete theme per selection.** Fails the mix-and-match requirement.
- **Own SVG subset tessellated into egui meshes.** egui fills only convex shapes; filled icons need a tessellator anyway. Rejected for a maintained parser and rasteriser behind an allow-list.
- **Raster (PNG) assets; pre-rasterising whole packs at install.** Blurry across scales, more storage and loading. Not in version 1.

## Consequences

- One core subsystem (`Appearance`), one contract module in `ide-contracts`, manifest format 5, and one safe-Rust leaf crate for SVG validation and raster (`usvg`, `resvg`, `tiny-skia`).
- The minimal classification contract lands before the packages that contribute classifications (plan, section 4).
- Native icon drawing goes through one resolver; no temporary icon system is built beside it. The frozen WebView workbench is not extended.
- The key registry is a public contract with a compatibility policy.
- Each third-party asset or mark in a first-party pack needs a provenance record.

## Validation

The specification's test table, the advisory budgets in its performance section measured with total resource accounting, and the packages listed in the plan.

## Owner decisions and conditions (2026-12-11)

The owner approved the direction and decisions D1 to D8 with the following conditions. They are part of the decision.

- **D1** Accepted with the amendments below.
- **D2** `usvg`, `resvg` and `tiny-skia` approved in the leaf crate. Disable unnecessary default features (text rendering, system font discovery, embedded raster images, compressed SVG) wherever possible. Record dependency weight, licensing, security review and binary-size impact. The crate is entirely safe Rust.
- **D3** Third-party workbench colour themes approved, with protected security roles and contrast validation against actual composed surfaces.
- **D4** Installed and bundled font families only in version 1; no extension-distributed font files.
- **D5** Conservative sourcing approved. Atom Material Icons and Material Icon Theme are not bundled wholesale without asset-level redistribution rights. Lucide and Fluent are candidate sources for generic icons with provenance records. Language and framework logos are **not** prohibited: each is evaluated individually (provenance, copyright licence, trademark policy, permitted usage, attribution).
- **D6** The offline VS Code file icon theme importer is approved for P5-010: an ordinary validated package, no compatibility layer, supported semantics preserved (parent-qualified mappings, compound extensions, expanded folders, light and high-contrast variants), lossy conversions reported explicitly, provenance and licence preserved, and importing never treated as establishing redistribution rights.
- **D7** Appearance selection through user settings and application profiles only.
- **D8** Placement approved, with dependency ordering clarified (plan, section 4).

Amendments:

1. **First-party styles.** Keep the lightweight procedural Sorite family as the default. Plan an optional colourful first-party pack with recognisable language and framework marks where licensing and trademark policies explicitly permit.
2. **Asset security.** Validate and integrity-check the exact bytes given to the renderer (no time-of-check to time-of-use gap). Bound reference expansion, transformed geometry, decoded memory, total cache memory, pending jobs and concurrent rasters. Timeout detection is not interruption: document the cancellation limits and protect the scheduler from pathological assets. Discard stale raster results after changes; icon work must not starve interactive or language-intelligence work.
3. **Semantic resolution.** Roles must not be overridden by generic extension mappings. Classification is independent of the selected pack. Unknown keys, forward compatibility, classification size and fallback guarantees are defined. Interned keys and classification memory are bounded; no unbounded file names or resource identities are retained.
4. **Accessibility and protected chrome.** Contrast is validated on composed surfaces including hover, selection, focus and security states. Security indicators cannot be obscured by adjacent theme roles. A usable built-in high-contrast mode with icon fallbacks. Accessible names and meaning are independent of icons.
5. **Importer** as in D6.
6. **Dependency ordering.** The minimal stable classification contract exists before language, project and framework packages contribute classifications. NF-023 does only the shared resolver seam. No overlapping temporary and permanent icon systems. Visual regression infrastructure (P5-003) exists before pack management (P5-010), with feature coverage added as functionality lands.
7. **Performance.** Keep the advisory budgets and benchmark policy. Measure total resource use: parsed SVG, queued jobs, CPU raster buffers, GPU textures, map storage and interned keys. Budgets are targets to verify, not results. The built-in path stays procedural and independent of third-party asset loading.

No further development phase, executable extension runtime, marketplace dependency or unnecessary abstraction is introduced.

## Note: bundled packs (EM-010, 2026-12-24)

The core themes (Sorite Light and Dark), the built-in icon packs and the default keymap stay core. Solarized and the IntelliJ keymap are bundled, data-only packs that can be disabled; the fallback rules are in [themes and decorations](../architecture/theming.md#theme-and-keymap-packs-em-010).
