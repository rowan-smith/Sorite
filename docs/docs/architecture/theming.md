---
title: Themes and decorations
---

# Themes and decorations

:::info Appearance packs (ADR 0065)
[ADR 0065](../adr/0065-appearance-packs-and-semantic-icons.md), accepted with conditions on 2026-12-11, adds independently selectable icon packs, colour themes that may set workbench roles other than the protected safety roles, typography profiles and bundles: see [appearance packs and semantic icons](./appearance-packs.md). The rules below describe what is built today; the "built-in only" rule for application colours changes when P4-035 delivers format 5 colour themes.
:::

## Two theme layers

| Layer | Styles | Who can change it |
|---|---|---|
| Application theme (`AppTheme`) | Panels, tabs, menus, status bar, banners | Built-in light and dark only |
| Editor theme (`EditorTheme`) | Text background, foreground, gutter, current line, selection, caret, syntax classes, decoration styles | Built-ins and extensions |

An extension theme declares a `kind` (light or dark) and overrides editor colours on top of the matching built-in. It cannot restyle IDE chrome, so it cannot hide trust or conflict banners. Unknown keys are reported, not fatal.

Editor keys: `background`, `foreground`, `gutter_background`, `gutter_foreground`, `line_highlight`, `selection`, `caret`, `info`, `warning`, `error`, `highlight`, and the nesting roles `bracketNesting.1` to `.6` and `indentNesting.1` to `.6` (quoted in TOML, as in `"bracketNesting.1" = "#b58900"`). Syntax keys: `attribute`, `comment`, `constant`, `constructor`, `function`, `keyword`, `label`, `number`, `operator`, `property`, `punctuation`, `string`, `escape`, `tag`, `type`, `variable`, `variable.builtin`, `macro`, `module`. Colours are `#rrggbb` or `#rrggbbaa`.

The choice is saved in `settings.toml`; **Toggle Light/Dark Theme** switches between the built-ins.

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

Today the providers are extension pattern rules (`sorite.decorations` 1), LSP diagnostics, and computed providers (`sorite.decorations` 2).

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

**Nesting roles.** Colours are theme roles in role sequences (`ide_contracts::colour_roles`): `editor.bracketNesting.1` to `.6` and `editor.indentNesting.1` to `.6`. Every bundled theme defines all twelve. `Ide::colour_role(role)` resolves a role: the user's override in `[appearance.overrides.colours]`, then the active theme, then the sequence's light or dark fallback. Only roles in the table can be overridden, never `safety.*`. No high-contrast colour theme is bundled yet; the high-contrast appearance switch affects icons only.
