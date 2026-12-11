---
title: Appearance packs plan
---

# Appearance packs plan

:::caution Planning only
Requested by the owner on 2026-12-11. This page holds the audit, the third-party asset evaluation, the placement in the existing queues and the decisions the owner needs to make. The architecture is in [appearance packs and semantic icons](../architecture/appearance-packs.md) and [ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md) (proposed). Nothing is implemented, and no running package is interrupted.
:::

## Summary

Sorite already has most of the foundations: a declarative extension model (ADR 0055), a presentation registry (ADR 0051), content-free invalidations (ADR 0052), shared tokens and an outline icon set (UI-002), and file-type badges contributed by language modules (NF-R10). What is missing is a contract between **what an item is** and **how it is drawn**, a way to load and validate third-party assets, and the selection and settings around them.

The plan adds no phase and no plugin system. It puts a small seam in NF-023 so the native frontend stops choosing icons itself, does the contracts and asset pipeline in P4-035, has language and framework packages contribute classifications they already know, and finishes the first-party family, settings and coverage in P5-002, P5-010 and P5-003.

## 1. Audit of what exists

Inspected at `claude/project-thread-yyz7ay` 0ab581d and the native frontend branch `claude/project-thread-i1tcbp` d45e850.

| Area | What exists | Where | Reusable for packs |
|---|---|---|---|
| Workbench icons | About 50 outline icons as polylines on a 24-unit grid, one stroke weight, tinted from tokens; origin the owner's prototype | `ide_workbench::model::icons`, `apps/desktop/src/icons.rs` | Yes: the built-in workbench pack and the glyphs of the built-in file, project and symbol packs |
| File-type icons | `LanguageIcon` (badge of 1 to 3 characters) and `IconTone` (eight token roles); manifest format 4 `languages.icon`; built-ins for JSON, YAML, TOML, Markdown, Git files; read via `ide.languages().detect(path).icon` | `ide-contracts/src/wire/icon.rs`, `ide-extensions` manifest, bundled language extensions | Yes: becomes the built-in file pack's `language.<id>` entries, unchanged for authors |
| Explorer drawing | Rows draw `Icon::File` or `Icon::Folder` by kind; the file-type badge adoption is a pending UI-008 polish fix | `apps/desktop/src/explorer.rs` | Becomes the first consumer of the resolver |
| Tokens and themes | Sorite Dark and Light colour roles, sizes, type, spacing, contrast table generated and tested; lint test against literal colours | `ide_workbench::model::tokens`, `docs/development/design-tokens.md` | Yes: colour themes set these roles; tones map to them |
| Core themes | `AppTheme` (built-in only) and `EditorTheme` (extensions may override editor and syntax keys); `settings.theme`, `font_size` | `ide-core/src/theme.rs`, `config.rs` | Yes: colour themes extend `ThemeContribution` |
| Extension themes | `[[contributes.themes]]` with `kind`, `editor`, `syntax`; `extensions/solarized-themes` | `ide-extensions` manifest | Kept, read as colour themes |
| Presentation registry | Views, activities, status items, settings sections; `icon` is a name from the host set; reserved safety ids; bounded plain text; per-origin limits | `ide-core/src/presentation.rs` | Yes: appearance contributions register here; same reserved-id rule |
| Extension platform | Manifest format 4, activation, permissions, `InstallId` and provenance; local packages and diagnostics come in P4-035 | ADR 0055, `ide-extensions`, `ide-core/src/extension_host.rs` | Yes: packs install and enable through it |
| Profiles | Application profiles set defaults (theme, servers, resources) | `ide-core/src/profile.rs` | Yes: generalise the theme default to all slots |
| Classification sources | Language detection; `ProjectDescriptor` with `TargetKind::Test`; target frameworks; exclusions (dependency folders); `linguist-generated` attributes; LSP `SymbolKind` and completion kinds | `ide-language-api`, `ide-core` exclusions, `linefiles`, `symbols` | Yes: the classification inputs, no new analysis |
| Later sources | Source sets (test, generated, resources) and project groups (P4-007); framework modules with controllers, routes, migrations (P4-020 to P4-022); semantic facts (P4-002); database objects (P4-028, gated) | Phase 4 queue | Each adds keys when it lands |
| Settings hub | Native settings dialog with an Appearance category and live theme preview planned in NF-023; Phase 5 polish in P5-009 and P5-010 | Queues | Appearance page lives there |
| SVG and images | No SVG renderer; `image`, `png` and `roxmltree` are in the lock file through other crates | `Cargo.lock` | Needs the dependency decision (D2) |

## 2. Gaps

1. **No semantic key contract.** Icons are chosen in frontend code by item kind; nothing names "a test file" or "an interface" in a way a pack could map.
2. **No classification beyond language.** Roles (test, generated, manifest, migration), project kinds and frameworks exist in the core's data but are not exposed as classifications.
3. **No asset pipeline.** No package assets, validation, decoding, caching or release.
4. **No selection model.** Only `settings.theme`; no slots, bundles, overrides, profile defaults or recovery.
5. **Workbench colours are not themeable** by extensions (a deliberate earlier rule).
6. **No typography profiles**; fonts are fixed by owner decision (keep existing fonts).
7. **Safety chrome** is protected for views and status items (reserved ids) but has no rule for icons or colour roles yet.
8. **No appearance invalidation**, so live switching has no event.
9. **No measurements** of icon drawing cost in the native harness.

## 3. Third-party asset sources

Licences were checked on 2026-12-11 from the projects' own pages. This is an engineering review, not legal advice; bundling any third-party asset still needs the provenance record the owner required at the Stage B checkpoint (ADR 0055).

| Source | Licence | Quality and fit | Maintenance | Risks | Recommendation |
|---|---|---|---|---|---|
| [Atom Material Icons](https://github.com/AtomMaterialUI/a-file-icon-idea) (JetBrains) | Repository MIT | Rich file, folder and UI icons; colourful Material look; JetBrains plugin format (no declarative theme to import) | Active, single main maintainer | Credits assets from many sources (Atom File Icons, File-Icons, Font Awesome 4.7, Devicons, Octicons, Material Design Icons, The Noun Project, Icongram) without per-asset licences; Noun Project assets usually carry their own terms; many brand logos | **Do not bundle or import.** Provenance per asset cannot be established. Use only as a reference for which classifications people expect |
| [Material Icon Theme](https://github.com/material-extensions/vscode-material-icon-theme) (VS Code) | MIT | Over a thousand file and folder icons, consistent Material style, VS Code file-icon-theme JSON | Very active, community | Icons derived from [Material Design Icons](https://pictogrammers.com/docs/general/license/) (Apache-2.0, brand icons excluded) and Material Symbols (Apache-2.0); many icons are third-party **logos**, where the MIT licence grants no trademark rights; size; style differs from the Sorite outline set | **Do not bundle.** A person may import it for personal use with the offline importer (D6); the importer records its licence and never redistributes it |
| [Fluent UI System Icons](https://gitee.com/mirrors/fluentui-system-icons) (Microsoft) | MIT | Large, high-quality regular, filled and colour sets; rounded geometry on 16/20/24 grids | Active, Microsoft | Visual identity close to Microsoft products; no file-type logos (fine) | **Optional source** for an alternative workbench pack later; not needed for version 1 |
| [Lucide](https://lucide.dev/license) | ISC, with a Feather-derived subset under MIT | Outline icons on a 24-unit grid, stroke-based, closest to the Sorite prototype style | Very active, community | Attribution notices must ship; stroke weight differs (2 vs 1.65) and needs adjusting | **Recommended source** for filling gaps in the first-party family, icon by icon, with a provenance record |
| JetBrains IntelliJ Platform icons | Stated by JetBrains staff as Apache-2.0 ([forum answer](https://intellij-support.jetbrains.com/hc/en-us/community/posts/206196969/comments/206371385)) | The reference for semantic symbol icons (class, interface, method…) | Active | Distinctive product identity; copying risks confusion with JetBrains products even where the licence allows it | **Do not copy assets.** Follow the generic conventions (letter in a shape, kind colour) in Sorite's own drawings |
| [Codicons](https://raw.githubusercontent.com/microsoft/vscode-codicons/HEAD/README.md) | Content CC BY 4.0, code MIT | Good product icons in a flat style | Active | Attribution; VS Code identity | Not needed |
| Language and framework logos (Rust, Python, .NET, React…) | Trademark policies per mark | Recognisable | n/a | Each mark has its own usage policy | **No logos in first-party packs.** Use badges (as NF-R10 already does). Logos only after a per-mark review (D5) |

### Offline importer

An offline converter from the **VS Code file icon theme** JSON format (`iconDefinitions` with SVG `iconPath`, `file`, `folder`, `folderExpanded`, `rootFolder`, `fileExtensions`, `fileNames`, `folderNames`, `languageIds`, `light`, `highContrast`; [format reference](https://code.visualstudio.com/api/extension-guides/file-icon-theme)) into a Sorite pack would let people bring the packs they use today.

- **Worth it**: the format is small, stable and declarative, and maps almost one to one onto `name.*`, `ext.*`, `folder.*` and `language.*` keys. The precedence of that format (name with parent, name, extension with parent, extension, language) matches section 5 of the specification.
- **Kept narrow**: a command (`sorite pack import`) run by the person, producing a normal format 5 package that then goes through the same validation. Font icons, PNG assets and unsupported SVG features are dropped and listed in a report. Language ids are mapped through a table and unmatched ones reported. No VSIX is ever loaded at run time, so there is no compatibility commitment.
- **Licence**: the output records the source licence and attribution, is marked "imported for personal use", and Sorite never distributes it.

Recommendation: build it in P5-010 after the format has settled in P4-035 (D6).

## 4. Placement in the queues

No new phase. One seam early, the platform work in Phase 4, the polish in Phase 5.

```mermaid
flowchart LR
  NF23["NF-023 seam<br/>resolver for built-in packs"] --> P35["P4-035<br/>contracts, format 5, assets, selection"]
  P07["P4-007 source sets"] -.keys.-> P35
  P20["P4-020..022 frameworks"] -.keys.-> P35
  P35 --> P502["P5-002 first-party family"]
  P35 --> P510["P5-010 Appearance page, importer"]
  P502 --> P503["P5-003 visual and a11y coverage"]
  P510 --> P503
  P503 --> P518["P5-018 performance verification"]
```

| Package | Change | Why here |
|---|---|---|
| **NF-023** (native appearance and settings) | Route every native icon through one resolver in `ide-workbench` with the built-in packs as data; `[appearance]` selection model with the colour-theme slot; `Appearance` invalidation. No third-party assets | Stops the native views from hard-coding icon choices before NF-026 parity, so P4-035 adds packs without retrofitting views |
| **P4-035** (extension API maturity) | Semantic key registry v1, classification function and producers that exist (names, language, manifest classification rules, targets, exclusions, generated attributes, symbol kinds), manifest format 5 appearance contributions, mapping schema v1, the `Appearance` subsystem, the SVG validator and raster crate, selection, bundles, recovery, diagnostics, fuzzing, benchmarks | The package that already owns contribution points, local packages, validation and diagnostics |
| **P4-007**, **P4-020 to P4-022**, **P4-028** | One acceptance line each: publish source-set, project-group, framework and role keys (database keys only if P4-028 is approved) | The classification comes from the subsystem that knows it |
| **P4-041** (security review) | Include the asset validator, hostile-pack corpus and protected chrome | Existing review scope |
| **P4H-002**, **P4H-011** | Icon benchmarks in the regression harness; icon caches registered with cache sizing and eviction | Existing performance infrastructure |
| **P5-002** (tokens, themes, components) | Complete the first-party Sorite family (file, folder, project, symbol, workbench) consistent with Sorite Dark and Light, monochrome and colour modes, high-contrast variants, provenance records for Lucide-derived glyphs | Already owns the final icon pass |
| **P5-010** (development settings sections) | Appearance page: slot selectors, live previews, install, remove, enable and disable via extension management, icon size and density, bundles, restore defaults, attribution and licence; the offline importer if approved | Already owns the theme and extension pages |
| **P5-003** (visual regression) | Golden scenes with built-in and test packs, both themes and high contrast, three sizes; accessibility checks | Already owns visual regression |
| **P5-018** (UI performance verification) | Verify the appearance budgets | Already owns UI performance |

The roadmap's naming of the first-party family as "Architect" in P5-002 is superseded by the unified UI plan: the family follows Sorite Dark and Light (the owner's prototype).

## 5. Decisions for the owner

| # | Decision | Recommendation |
|---|---|---|
| D1 | Accept ADR 0065: slots, semantic keys classified by the core, packs as pure mappings, deterministic layered resolution, no runtime | Accept |
| D2 | New dependencies `usvg`, `resvg`, `tiny-skia` (Apache-2.0 OR MIT, pure Rust) in a new leaf crate, from P4-035 only | Approve; the alternative (own tessellator) costs more and is less safe |
| D3 | Let colour themes set **workbench** colour roles, except safety roles, with contrast enforced per role (amends the "application colours are built-in only" rule) | Approve |
| D4 | Typography profiles name font families only; packs never ship font files in version 1 | Approve; consistent with "keep existing fonts" |
| D5 | Third-party assets: bundle none of Atom Material Icons or Material Icon Theme; allow Lucide (and Fluent later) as sources for first-party icons with provenance records; no language or framework logos without a per-mark review | Approve |
| D6 | Build the offline VS Code file icon theme importer (P5-010) | Approve, after P4-035 settles the format |
| D7 | Appearance can be set only in user settings and application profiles, never by a workspace | Approve |
| D8 | Placement: seam in NF-023, platform in P4-035, family and page in P5-002 and P5-010 | Approve; the NF thread picks up the seam only when it reaches NF-023 |
