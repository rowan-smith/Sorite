---
title: Editor appearance extensions
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Editor appearance extensions

Two bundled extensions colour code by nesting: **Rainbow Brackets** (`sorite.rainbow-brackets`) and **Rainbow Indents** (`sorite.rainbow-indents`). Both are off by default, and each is turned on or off on its own in the Extensions view (`@category:editor` lists them).

<ThemedImage
  alt="The Appearance page of Settings: colour theme Sorite Dark, icon size, high-contrast icons, the icon packs and the caret style."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/appearance-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/appearance-dark.png'),
  }}
/>

## Rainbow Brackets

Brackets take the colour of their nesting level, so matching pairs share a colour. Brackets inside comments and strings are skipped. A closing bracket with no opening bracket is drawn in the error colour.

| Setting | Default | Effect |
|---|---|---|
| Nesting colours | the theme's | six colours, outermost first; reorder or change any of them |
| Parentheses, square brackets, braces | on | which pairs are coloured and counted |
| Mark unmatched brackets | on | the error colour for unmatched closing brackets |

Supported languages: Rust, C, C++, C#, Java, JavaScript, TypeScript, JSON and Python. JSX and TSX files are left plain for now, because the brackets inside embedded markup cannot be told apart from text without a parser. Other languages keep plain brackets.

:::note[Known limits]
Brackets are found with each language's comment and string rules, not the full parser. Regular expression literals, template literals and C++ raw strings are skipped like strings. Where the code alone can't say what a `/` means (after `)` in JavaScript, it may divide or start a regular expression), brackets whose colour depends on the answer are left plain rather than guessed, and colouring resumes once the code makes it clear.
:::

## Rainbow Indents

Indentation guides take the colour of their level. Guides follow the visual column, so spaces, tabs and mixed indentation line up; the tab size is the language's (`[language.<id>] tab_size`). A blank line shows the guides of the line above it.

| Setting | Default | Effect |
|---|---|---|
| Nesting colours | the theme's | six colours, outermost first |
| Highlight the active scope | off | the guide of the block around the caret is drawn as active |
| Guide style | line | `line` or `band`; per workspace and per language too |
| Band opacity | 40 % | shown when the style is `band` |

With Rainbow Indents off, the ordinary single-colour guides return if `[editor] indent_guides` is on.

The WebView workbench draws Rainbow Brackets from the same core provider as the native workbench, but not yet Rainbow Indents' coloured guides: it keeps its ordinary guides.

<ThemedImage
  alt="A Rust file with Rainbow Brackets on: nested brackets drawn in different colours."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/rainbow-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/rainbow-dark.png'),
  }}
/>

## Colours

The default colours come from the theme's `editor.bracketNesting.1` to `.6` and `editor.indentNesting.1` to `.6` roles. Changing one in the extension's settings stores an appearance override (`[appearance.overrides.colours]`); **Reset** removes the overrides and the theme's colours return. See [Theming](../architecture/theming.md#computed-decorations-and-nesting-roles).

Each extension's settings page shows a live preview on a fixed sample, also while the extension is off.

## Moving from `rainbow_brackets`

The old `[editor] rainbow_brackets = true` turns Rainbow Brackets on the first time Sorite starts with it, unless you already chose to enable or disable the extension. Your choice is kept in `enabled_extensions` or `disabled_extensions` and always wins. Sorite reads the old key but never writes it.

## VCS change markers

The gutter marks lines added, modified or deleted since the version-control provider's base (for Git, the index). Markers are not a Git feature: any provider that supplies file content gets them, and actions such as staging appear only when the provider offers them. They are core editor functionality, not an extension. See [version control](../architecture/version-control.md).
