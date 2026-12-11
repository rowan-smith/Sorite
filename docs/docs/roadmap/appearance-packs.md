---
title: Appearance packs plan
---

# Appearance packs plan

:::info Accepted with conditions
Requested by the owner on 2026-12-11. The owner accepted [ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md) and decisions D1 to D8 the same day with conditions (section 5). This page holds the audit, the third-party asset evaluation and the order of work in the existing queues. The architecture is in [appearance packs and semantic icons](../architecture/appearance-packs.md). No running package is interrupted; the work enters the queues at the points in section 4.
:::

## Summary

Sorite already has most of the foundations: a declarative extension model (ADR 0055), a presentation registry (ADR 0051), content-free invalidations (ADR 0052), shared tokens and an outline icon set (UI-002), and file-type badges contributed by language modules (NF-R10). What is missing is a contract between **what an item is** and **how it is drawn**, a way to load and validate third-party assets, and the selection and settings around them.

The plan adds no phase and no plugin system. A minimal classification contract and the built-in resolver come first (NF-R11, before NF-023), so the native frontend never builds a second icon system; third-party packs, format 5 and the asset pipeline come in P4-035; language, project and framework packages contribute classifications they already know; the first-party family, coverage and settings finish in P5-002, P5-003 and P5-010.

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
| [Atom Material Icons](https://github.com/AtomMaterialUI/a-file-icon-idea) (JetBrains) | Repository MIT | Rich file, folder and UI icons; colourful Material look; JetBrains plugin format (no declarative theme to import) | Active, single main maintainer | Credits assets from many sources (Atom File Icons, File-Icons, Font Awesome 4.7, Devicons, Octicons, Material Design Icons, The Noun Project, Icongram) without per-asset licences; Noun Project assets usually carry their own terms; many brand logos | **Not bundled wholesale.** Asset-level redistribution rights cannot be established from the repository; an individual asset only with those rights shown. Its JetBrains plugin format cannot be imported. Useful as a reference for which classifications people expect |
| [Material Icon Theme](https://github.com/material-extensions/vscode-material-icon-theme) (VS Code) | MIT | Over a thousand file and folder icons, consistent Material style, VS Code file-icon-theme JSON | Very active, community | Icons derived from [Material Design Icons](https://pictogrammers.com/docs/general/license/) (Apache-2.0, brand icons excluded) and Material Symbols (Apache-2.0); many icons are third-party **logos**, where the MIT licence grants no trademark rights; size; style differs from the Sorite outline set | **Not bundled wholesale** without asset-level rights. A person may import it for personal use with the offline importer (D6); the importer records its licence and never redistributes it |
| [Fluent UI System Icons](https://gitee.com/mirrors/fluentui-system-icons) (Microsoft) | MIT | Large, high-quality regular, filled and colour sets; rounded geometry on 16/20/24 grids | Active, Microsoft | Visual identity close to Microsoft products; no file-type logos (fine) | **Optional source** for an alternative workbench pack later; not needed for version 1 |
| [Lucide](https://lucide.dev/license) | ISC, with a Feather-derived subset under MIT | Outline icons on a 24-unit grid, stroke-based, closest to the Sorite prototype style | Very active, community | Attribution notices must ship; stroke weight differs (2 vs 1.65) and needs adjusting | **Recommended source** for filling gaps in the first-party family, icon by icon, with a provenance record |
| JetBrains IntelliJ Platform icons | Stated by JetBrains staff as Apache-2.0 ([forum answer](https://intellij-support.jetbrains.com/hc/en-us/community/posts/206196969/comments/206371385)) | The reference for semantic symbol icons (class, interface, method…) | Active | Distinctive product identity; copying risks confusion with JetBrains products even where the licence allows it | **Do not copy assets.** Follow the generic conventions (letter in a shape, kind colour) in Sorite's own drawings |
| [Codicons](https://raw.githubusercontent.com/microsoft/vscode-codicons/HEAD/README.md) | Content CC BY 4.0, code MIT | Good product icons in a flat style | Active | Attribution; VS Code identity | Not needed |
| Language and framework logos (Rust, Python, .NET, React…) | Copyright licence and trademark policy per mark | Recognisable | n/a | Each mark has its own usage policy, often with conditions on modification, colour and context | **Evaluated mark by mark** for the optional colourful first-party pack (below). Never assumed redistributable because it is public |

### First-party styles

- **Default: the procedural Sorite family.** Glyphs, badges (`RS`, `C#`) and tones; no files, no logos, no licence questions. It stays the default for every icon slot.
- **Optional: a colourful first-party pack** (P5-002) with recognisable language and framework marks, included only for marks whose licence and trademark policy explicitly permit this use. Marks that do not qualify keep their badge in that pack.
- **Mark register.** Each candidate mark gets an entry in the dependency records (dependencies.md, a "marks" table) before it is added: mark and owner, source URL and version, copyright licence, trademark policy URL and date read, permitted usage and conditions (modification, colours, context), required attribution, and the decision with who made it. A mark whose policy is unclear stays out until the owner or counsel decides.
- **Generic icons** may come from Lucide or Fluent with a per-icon provenance record. Atom Material Icons and Material Icon Theme are not bundled wholesale; an individual asset could be considered only with asset-level redistribution rights established.

### Offline importer

An offline converter from the **VS Code file icon theme** JSON format (`iconDefinitions` with SVG `iconPath`, `file`, `folder`, `folderExpanded`, `rootFolder`, `fileExtensions`, `fileNames`, `folderNames`, `languageIds`, `light`, `highContrast`; [format reference](https://code.visualstudio.com/api/extension-guides/file-icon-theme)) into a Sorite pack would let people bring the packs they use today.

- **Worth it**: the format is small, stable and declarative, and maps almost one to one onto `name.*`, `ext.*`, `folder.*` and `language.*` keys. The precedence of that format (name with parent, name, extension with parent, extension, language) matches section 5 of the specification.
- **Kept narrow**: a command (`sorite pack import`) run by the person, producing an ordinary format 5 package that goes through the same validation. Parent-qualified mappings, compound extensions, expanded folders and light and high-contrast variants are preserved; font icons, PNG assets and unsupported SVG features are dropped and listed in a report, which also gives a coverage count. The importer never claims complete compatibility unless nothing was lost. No VSIX is loaded at run time.
- **Licence**: the output records the source, licence and attribution, and is marked "imported for personal use". Importing does not establish redistribution rights, and Sorite never distributes imported packs.

Approved for P5-010 (D6), after P4-035 has settled the format. The conversion rules and the report are in the specification, section 11.

## 4. Order of work in the queues

No new phase. The minimal classification contract first, then the seam in the native frontend, then third-party packs, then polish. Each step builds on the previous one, so no temporary icon system is built beside the permanent one.

```mermaid
flowchart LR
  R11["NF-R11<br/>classification contract,<br/>built-in resolver"] --> NF23["NF-023<br/>native views use the resolver"]
  R11 --> P4K["P4-002, P4-007,<br/>P4-020..022, P4-028<br/>add keys"]
  NF23 --> P35["P4-035<br/>format 5, third-party packs,<br/>SVG pipeline"]
  P4K --> P35
  P35 --> P502["P5-002<br/>family, high contrast,<br/>optional colour pack"]
  P35 --> P503["P5-003<br/>visual regression"]
  P503 --> P510["P5-010<br/>Appearance page, importer"]
  P502 --> P510
  P510 --> P518["P5-018<br/>verify budgets"]
```

| Step | Package | Delivers | Why here |
|---|---|---|---|
| 1 | **NF-R11** (a core request, like NF-R10, done by the Phase 3 queue owner, who owns the shared crates, at a safe point before NF-023 starts) | `ide-contracts::appearance`: key registry v1, `Classification`, `IconRef`, `Tint`, glyph `AssetRef`. `ide-core::appearance`: the pure `classify` function with today's producers (language, `classify` rules as an additive format 4 language field, target kinds, exclusions, `linguist-generated`, symbol and completion kinds), the tiered resolver with override and built-in layers, the built-in packs as data in the mapping schema (UI-002 glyphs, NF-R10 badges), the `Appearance` subsystem with `[appearance]` settings (colour theme, built-in icon slots, icon size, high-contrast flag) and `Invalidation::Appearance` | The contract must exist before the packages that contribute classifications (P4-002, P4-007, P4-020 to P4-022) and before the native views adopt it. Small and data-only: no SVG, no format 5, no third-party packs |
| 2 | **NF-023** | Native views (explorer, tabs, quick open, search results, structure, completion, toolbar, activity bars) draw icons only through the resolver; the token lint is extended to forbid choosing icons by item kind in view code; the Appearance settings category shows colour theme and icon size | Only the shared resolver seam. The pending UI-008 polish fix for file-type icons should call the NF-R11 resolver if it lands first, or be replaced by it in NF-023 without a second mapping |
| 3 | **P4-002, P4-007, P4-020 to P4-022, P4-028** | Each adds the keys it knows through the contract (registry minor versions): symbol facts, source sets and project groups, frameworks and code roles, database objects if approved | Classification comes from the subsystem that owns the facts |
| 4 | **P4-035** | Manifest format 5 (`icon_packs`, `color_themes` with workbench roles, `typography`, `appearance_bundles`), mapping schema with digests, third-party layers (`selected`, `extends`), overlays, the safe-Rust SVG leaf crate, the icon worker and byte-bounded caches, load-time integrity and validation, recovery, diagnostics, composed-surface contrast validation, fuzz targets and hostile corpus, scene tests in the existing native harness, benchmarks with total resource accounting | Owns contribution points, local packages and validation |
| 5 | **P4-041, P4H-002, P4H-011** | Security review of the pipeline; benchmarks in the regression harness; caches registered with cache sizing | Existing scope |
| 6 | **P5-002** | Complete procedural family for every slot; built-in High Contrast Dark and Light; optional colourful first-party pack with the mark register; Lucide or Fluent glyphs with provenance | Owns the final icon and token pass |
| 7 | **P5-003** | Visual regression infrastructure covering the built-in packs, a test pack, high contrast and three sizes | Queue order puts it before P5-010, so pack management lands on existing infrastructure |
| 8 | **P5-010** | Appearance page: slot selectors with live previews, bundles, install, remove, enable and disable, size and density, restore defaults, attribution and licence, pack diagnostics; the importer; its own golden scenes on P5-003's infrastructure | Owns the theme and extension pages |
| 9 | **P5-018** | Verify the budgets as a whole | Owns UI performance |

Feature-specific tests land with each step (NF-R11 resolver properties, P4-035 scenes and fuzzing, P5-010 page scenes); P5-003 provides the shared visual regression harness, not all the coverage.

## 5. Owner decisions (2026-12-11)

The owner approved all eight decisions with conditions; the full text is in [ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md#owner-decisions-and-conditions-2026-12-11).

| # | Decision | Outcome |
|---|---|---|
| D1 | ADR 0065 | Accepted with amendments |
| D2 | `usvg`, `resvg`, `tiny-skia` in a leaf crate | Approved: default features off, safe Rust only, weight, licences, security review and binary size recorded |
| D3 | Third-party workbench colour themes | Approved: protected security roles, contrast on composed surfaces |
| D4 | Font families only | Approved: installed and bundled families; no font files from extensions in version 1 |
| D5 | Third-party sourcing | Approved conservatively; logos evaluated mark by mark, not prohibited |
| D6 | VS Code file icon theme importer | Approved for P5-010 with explicit loss reports and preserved provenance |
| D7 | User and profile scope only | Approved |
| D8 | Placement | Approved, with the order in section 4 |

Amendments applied: procedural default plus optional colourful pack (section 3); exact-bytes integrity, bounds and cancellation limits (specification sections 8 and 9); roles before extensions, pack-independent classification, unknown keys and memory bounds (specification sections 3 to 5); composed-surface contrast, protected backing and high contrast (specification section 10); importer rules (specification section 11); ordering (section 4); budgets as targets with total resource accounting (specification section 12).
