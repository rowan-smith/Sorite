# 0065: Declarative appearance packs with semantic icon classification

- Status: Proposed (2026-12-11), awaiting the owner's review
- Date: 2026-12-11
- Builds on [0005](./0005-extension-execution-model.md), [0044](./0044-native-workbench-and-editor.md), [0051](./0051-contribution-registries.md), [0052](./0052-core-invalidation-events.md), [0054](./0054-subsystem-ownership.md) and [0055](./0055-extension-platform.md); specification: [appearance packs and semantic icons](../architecture/appearance-packs.md); plan: [appearance packs](../roadmap/appearance-packs.md)

## Context

The owner asked for independently selectable file, project, workbench and symbol icon packs, colour themes, typography profiles and bundles, in the spirit of Atom Material Icons and Material Icon Theme, built on the existing declarative extension model rather than a new plugin system.

Today: one built-in outline icon set drawn from polylines (UI-002); file-type badges contributed by language modules (`icon = { badge, tone }`, manifest format 4); editor-only colour themes from extensions; the application colours fixed to the built-in tokens; no icon packs, no asset loading, no SVG renderer, no appearance selection beyond the theme id.

## Decision

1. **Appearance is presentation data.** Icon packs, colour themes, typography profiles and appearance bundles are Tier 0 contributions (manifest format 5) registered through the presentation registry. No executable runtime, callback, process or network access is added for them.
2. **Separate slots.** File, project, workbench and symbol icons, colour theme and typography are selected independently; bundles only set several slots at once.
3. **Classification is the core's job; packs only map.** The core classifies items into ordered **semantic keys** from a documented, versioned registry, using metadata that already exists (language registry, manifest name rules, project model, framework modules, symbol kinds, exclusions). Language modules contribute classification rules as data. Packs map keys to assets and contain no matching logic beyond names and extensions, which the host evaluates.
4. **Deterministic resolution.** Layers (person's overrides, selected pack, its single `extends` parent, built-in pack) are tried in order; within a layer the item's keys are tried most specific first. The built-in pack always resolves, so every item has an icon. Resolution is a pure function over an immutable precomputed map, published atomically on change with an `Appearance` invalidation.
5. **Built-in packs are procedural** (glyph plus badge plus tone, the existing UI-002 and NF-R10 forms, expressed in the public mapping schema). Third-party packs may also use **restricted SVG**: validated at install against an element allow-list and hard limits, rasterised lazily off the paint path into a bounded, generation-keyed cache in a leaf crate.
6. **Protected chrome.** `safety.*` keys and safety colour roles are reserved to built-ins; packs cannot change text, labels, layout or accessible names.
7. **User scope only.** Appearance is chosen in user settings and application profiles; workspace and project settings cannot set it.
8. **Colour themes may set workbench colour roles** (not only editor colours), excluding safety roles, with contrast minimums enforced per role. This amends the rule in [themes and decorations](../architecture/theming.md) that application colours are built-in only, and needs the owner's approval.

## Alternatives considered

- **A dedicated icon-theme plugin system or VS Code-compatible loader.** Fast ecosystem access, but adds a second contribution path and commits Sorite to another product's format and semantics (fonts, PNG, language ids). Rejected; an optional offline importer covers migration without a runtime commitment.
- **Packs that match by glob or content.** More expressive, but puts classification logic in untrusted data, invites backtracking patterns and duplicates language knowledge. Rejected: language modules classify; packs map.
- **One complete theme per selection.** Simpler settings; fails the mix-and-match requirement.
- **Own SVG subset tessellated into egui meshes.** No dependency, but egui fills only convex shapes; filled colour icons would need a tessellator anyway. Rejected in favour of a maintained parser and rasteriser behind an allow-list.
- **Raster (PNG) assets.** Simple to decode but blurry across scales and a second decoder surface. Not in version 1.
- **Pre-rasterising whole packs at install.** Predictable but multiplies storage per size and scale and loads everything; lazy raster with a bounded cache meets the memory budget.

## Consequences

- One new core subsystem (`Appearance`), one contract module (keys, `IconRef`, tints) in `ide-contracts`, manifest format 5, and one leaf crate for SVG validation and raster (new dependencies to approve: `usvg`, `resvg`, `tiny-skia`, Apache-2.0 OR MIT).
- Language and framework packages gain one acceptance line: contribute classification rules or keys for what they already know.
- Icon-drawing code in the native frontend goes through the resolver instead of choosing icons itself; the frozen WebView workbench is not extended.
- The semantic key registry becomes a public contract with a compatibility policy.
- Third-party assets in the repository need provenance and licence records; logos and trademarks are avoided in first-party packs.

## Validation

The specification's test table: validator unit and fuzz tests with a hostile corpus, resolver property tests, classification fixtures per ecosystem, lifecycle and recovery tests, golden scenes for visual regression and accessibility, and the advisory performance budgets recorded in the existing harness. Delivered by the packages listed in the plan (NF-023 seam, P4-035, P5-002, P5-003, P5-010 and amendments).
