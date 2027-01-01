---
title: Themes and decorations
---

# Themes and decorations

:::info Appearance packs (ADR 0065)
[ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md), accepted with conditions on 2026-12-11, adds independently selectable icon packs, colour themes that may set workbench roles other than the protected safety roles, typography profiles and bundles: see [appearance packs and semantic icons](./appearance-packs.md). The rules below describe what is built today; format 6 colour themes for the whole window are part of it (P4-035).
:::

## Two theme layers

| Layer | Styles | Who can change it |
|---|---|---|
| Application theme (`AppTheme`) and design tokens | Panels, tabs, menus, status bar, banners, icons | Built-ins; format 6 colour themes for the roles in `ide_contracts::colour_roles::WORKBENCH_ROLES` |
| Editor theme (`EditorTheme`) | Text background, foreground, gutter, current line, selection, caret, syntax classes, decoration styles | Built-ins and extensions |

A theme in `[[contributes.themes]]` declares a `kind` (light or dark) and overrides editor colours on top of the matching built-in. Unknown keys are reported, not fatal.

A theme in `[[contributes.color_themes]]` (format 6) may also set workbench roles, and may be of a high contrast kind:

- `ide_core::theme::from_color_theme` keeps what the theme itself sets in `Theme::own`. Names that mean nothing and see-through surfaces are reported.
- `ide_workbench::model::tokens::for_theme` puts those colours over the built-in tokens and checks every pair of `TEXT_PAIRS`. In a pair that fails, the text's colour gives way if the theme set it, else the surface's, until all pass. The built-in themes pass every pair, so this ends. Borders outside high contrast themes never cost a theme its surface.
- `tokens::theme_notes` words what was replaced, for the extension's diagnostics and `sorite --check-extension`.
- `apps/desktop/src/style.rs::protected` draws with the built-in tokens whatever the theme: every dialog that goes through `dialogs` or `components::dialog`, banners, the trust and sharing items, agent approvals and session controls, and an extension's provenance. Inside a view, `components::protected_area` adds a backing and a border that contrasts with that backing, so an edge is visible on any colour around it.

Editor keys: `background`, `foreground`, `gutter_background`, `gutter_foreground`, `line_highlight`, `selection`, `caret`, `info`, `warning`, `error`, `highlight`, and the nesting roles `bracketNesting.1` to `.6` and `indentNesting.1` to `.6` (quoted in TOML, as in `"bracketNesting.1" = "#b58900"`). Syntax keys: `attribute`, `comment`, `constant`, `constructor`, `function`, `keyword`, `label`, `number`, `operator`, `property`, `punctuation`, `string`, `escape`, `tag`, `type`, `variable`, `variable.builtin`, `macro`, `module`. Colours are `#rrggbb` or `#rrggbbaa`.

The choice is saved in `settings.toml`; **Toggle Light/Dark Theme** switches between the built-ins of the same contrast.

### Theme and keymap packs (EM-010) {#theme-and-keymap-packs-em-010}

Sorite Light, Sorite Dark and their high contrast versions are core and always available. Other first-party themes ship as bundled, data-only packs (today `sorite.solarized`), and so do keymaps other than Sorite's own (`sorite.keymap-intellij`); both can be disabled in the Extensions view. Disabling the pack that holds the selected theme or keymap makes Sorite use the core one at once, with one appearance invalidation and no restart, and keeps the choice in `settings.toml` so it returns when the pack is enabled again. The built-in icon packs stay core as the fallback of every slot; other icon packs come from extensions ([ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md), P4-035).

## Fonts {#fonts}

`ide_core::fonts::Fonts::resolve` gives one answer for each of family, size, line height and ligatures: the person's own `[appearance]` choice, else the chosen font profile's, else Sorite's. The core knows names and numbers only; it cannot tell whether a family is installed.

`apps/desktop/src/fonts_ui.rs` follows that answer and feeds both text engines:

- **The editor view's layout** (Parley) draws the editor, the terminal and the shell's user text. The chosen family goes before Sorite's own list, so font fallback still covers what it lacks.
- **egui** draws controls and needs the font file itself. It gets a copy of the family's regular face, up to 8 MiB; for a larger file, controls keep the bundled font.

A family for the editor must have a fixed width. That is measured on five letters, because the flag in font files is unreliable. The list for Settings is read once, on a thread of its own, when the Appearance page first opens. `tokens::with_text_size` scales the type sizes together and grows rows; `every_interface_text_size_has_room` checks each size from 11 to 18.

## Design tokens (native workbench)

The native workbench draws its chrome from design tokens (UI-002): `ide_workbench::model::tokens`, toolkit-free data with colour roles, type sizes, spacing, default sizes, shape and motion. The full list is on the [design tokens](../development/design-tokens.md) page.

- The built-in themes are shown as **Sorite Dark** (the default) and **Sorite Light**. Their chrome and their editor surfaces and syntax colours come from the owner's reference (unified UI U3 and the prototype in `docs/static/design/`), adjusted where a contrast check failed.
- A theme of the editor alone shares the chrome tokens of its kind and is drawn with its own editor surfaces. A colour theme of the whole window may change the chrome except the protected areas (see [two theme layers](#two-theme-layers)).
- `apps/desktop/src/style.rs` turns the tokens into egui visuals, text sizes and spacing when a theme is applied, so a switch takes effect on the next frame without a restart. Views ask for roles (`style::colors`, `style::sizes`, `style::spacing`); the test `views_use_tokens_only` fails on a colour literal, a font size or a dimension written in view code. A number that is not a size (a tint, a percentile, a unit conversion) carries a `// not a size: why` comment.
- Icons are the prototype's outline set as SVG path data in `ide_workbench::model::icons`, parsed once into polylines and stroked by `apps/desktop/src/icons.rs` at the token stroke, tinted from the token colours. They never depend on a font having a glyph. Every icon-only button has an accessible name and a tooltip.
- Which icon a file, folder, project, target or breadcrumb shows is decided by the core's appearance resolver (`IconRef`, NF-R11), through `ide_workbench::model::file_icons`; no view picks an icon from an item's kind (the `views_use_tokens_only` lint refuses a line that matches on a kind and names an icon). The `[appearance] icon_size` setting (small, medium, large) sets the icon token to 14, 16 or 20 points and grows rows to fit (`tokens::with_icon_size`). An `Invalidation::Appearance` redraws the window.
- Contrast is checked twice: on the tokens of all four built-in themes (`every_built_in_theme_passes_contrast_for_every_pair`: every text role on every surface it is drawn on, 4.5:1, icons 3:1) and in Sorite Dark and Sorite Light on the egui visuals `style.rs` produces (`the_dialog_colours_pass_contrast_in_both_themes`: text, muted text, links, warnings and errors on the dialog fill, and each control's text on its fill at rest, hovered and pressed). The Settings dialog has scenes in both themes (`settings-{dark,light}-appearance.scene`).

## Decoration layers

Decorations are styled ranges the editor paints around the text. Providers return data; only the editor draws.

```mermaid
flowchart BT
  T[Text with syntax colours] --> E["Extension layer (10)<br/>backgrounds, e.g. TODO markers"]
  E --> Dg["Diagnostics layer (20)<br/>squiggles with hover messages"]
```

- Layers are painted in ascending order, so diagnostics remain visible over extension highlights.
- A provider implements `DecorationProvider` (`id`, `layer`, `applies_to(language)`, `decorate(document, visible_lines, out)`).
- Providers see only the visible lines, are capped at 2 000 decorations per call and skip lines over 4 096 chars.
- Decorations are `Background(style)`, `Underline(style)` or `Computed(kind)`, with an optional tooltip.

Today the providers are extension pattern rules (`sorite.decorations` 1), LSP diagnostics, computed providers (`sorite.decorations` 2) and line providers (`sorite.decorations` 3: [a note after a line, a tint, a mark](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md#version-3)).

## Computed decorations and nesting roles

`sorite.decorations` version 2 ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md)) lets a bundled extension bind a compiled-in provider from `ide-editor-decorations`. A provider is a pure line scanner (`ide_contracts::decorations::ScanProvider`): given the state before a line, it returns the state after it and, when asked, the line's decorations. It draws nothing and names no colour.

| Kind | Draws |
|---|---|
| `Foreground(role)` | the range's text in the role's colour |
| `Error` | the range's text in the theme's error colour (an unmatched bracket) |
| `Guide { column, level, role, active, style, opacity }` | an indentation guide segment, `line` or `band`, 10 to 100 % opacity |

The core's decorations subsystem keeps the scan state every 256 lines per document and provider. A request scans at most a checkpoint gap plus the visible lines. An edit keeps the checkpoints before it and drops the rest. When no checkpoint is near the visible lines, the provider's decorations are **left out**, and the next owner turns fill checkpoints, at most 8 192 lines and about 2 ms a turn, and mark `Invalidation::Decorations { doc }` when they can be drawn. A line the provider cannot resolve (too deep, an over-long line) ends its decorations there. At most 128 document and provider caches are kept, 4 096 checkpoints each; the least recently used is dropped. A provider and its caches exist only while its extension is active.

:::note[Text, not syntax spans]
Providers scan the text with their own lexical rules. Syntax highlighting is computed for a window around the view and arrives asynchronously, so checkpoints built on it would not be a pure function of the text.
:::

**Bundled providers.** `ide-editor-decorations` has two, each bound by its own bundled extension, both off by default ([guide](../guides/editor-appearance.md)):

| Provider | State per checkpoint | Unresolved when |
|---|---|---|
| `sorite.rainbow-brackets/brackets` | lexical mode (comment, string, raw string) and the stack of open bracket kinds | more than 254 brackets open |
| `sorite.rainbow-indents/indents` | the indentation columns of the enclosing lines | more than 128 levels, or a column past 65 535 |

A provider that answers `marks_active` (Rainbow Indents, when its `active_scope` setting is on) has the host mark the innermost guide run through the caret's line as active. The host follows the run only over lines it scanned, at most 512 lines (`ACTIVE_REACH`) from the caret, so a run is never extended by guessing; a caret move marks `Invalidation::Decorations { doc }`. `Ide::decoration_preview(extension)` decorates the provider's fixed sample with the extension's current settings, without activating it.

**Nesting roles.** Colours are theme roles in role sequences (`ide_contracts::colour_roles`): `editor.bracketNesting.1` to `.6` and `editor.indentNesting.1` to `.6`. Every bundled theme defines all twelve. `Ide::colour_role(role)` resolves a role: the user's override in `[appearance.overrides.colours]`, then the active theme, then the sequence's light or dark fallback. Only roles in the table can be overridden, never `safety.*`. The high-contrast appearance switch affects icons only; a high contrast theme turns it on for itself.
