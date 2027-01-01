---
title: Editor appearance extensions
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Editor appearance extensions

Six bundled extensions change how the editor shows code. **Rainbow Brackets** (`sorite.rainbow-brackets`) and **Rainbow Indents** (`sorite.rainbow-indents`) colour it by nesting. [**Error Lens**](#error-lens) (`sorite.error-lens`) shows problems at the end of their line, [**Colour Preview**](#colour-preview) (`sorite.colour-preview`) shows the colours a file writes, [**Literal Hints**](#literal-hints) (`sorite.literal-hints`) says what numbers mean, and [**Unicode Inspector**](#unicode-inspector) (`sorite.unicode-inspector`) marks characters that are not what they seem. All are off by default, and each is turned on or off on its own in the Extensions view (`@category:editor` lists them).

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

Text in quotes and comments that run over several lines may stand anywhere. In C, C++, C#, Java, JavaScript, TypeScript, JSON, Python and Rust they do not disturb the guides around them, and neither do `#if` and other directives at the margin. Elsewhere, and in files with JSX, indentation alone decides.

| Setting | Default | Effect |
|---|---|---|
| Nesting colours | the theme's | six colours, outermost first |
| Highlight the active scope | off | the guide of the block around the caret is drawn as active |
| Guide style | line | `line` or `band`; per workspace and per language too |
| Band opacity | 40 % | shown when the style is `band` |
| Mark mixed tabs and spaces | off | the blanks at the start of a line are marked where its depth depends on the tab size |

**The active scope** is the block that the parser sees around the caret. On the line that opens a block, or on the one that closes it, it is that block. `if` and `else` are blocks of their own. In a file without a grammar, and for the moment until the parser has read an edit, the indentation around the caret decides.

**Mixed tabs and spaces** are marked in two cases: a tab after a space, and a line whose blanks are not those of the indented lines around it, such as tabs inside a block that is indented with spaces. Spaces after tabs, as used to align text, are not marked. Point at the mark to read what is wrong.

<ThemedImage
  alt="A Rust function whose text in quotes stands at the margin. The caret is on the function's first line, and the guide of the whole body is drawn stronger. Three tabs among lines indented with spaces are marked."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/indents-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/indents-dark.png'),
  }}
/>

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

## Error Lens {#error-lens}

Errors and warnings are written at the end of the line they are on, and the line gets a light tint. You read the message without moving the pointer or opening the Problems window.

<ThemedImage
  alt="A Rust function being written. Two lines are tinted red and end with their problem: a text where a number is expected, with one more problem counted, and a name that cannot be found."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/error-lens-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/error-lens-dark.png'),
  }}
/>

- **One message for a line:** the worst one. `+2 more` at its end says that the line has others. Two tools that report the same words count once.
- **Too long for the window:** the message is cut with `…`. Rest the pointer on it to read it up to its [longest length](#error-lens-settings). The underline in the code and the Problems window have all of it.
- **Click a message** to put the caret at the problem and open its fixes, the same list as **Quick Fix…** (**Ctrl+.**). Nothing is changed until you choose one.

<ThemedImage
  alt="A Dockerfile whose MAINTAINER line ends with the message that it is deprecated. The Quick Fix list over the editor offers to change it to a label."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/error-lens-fix-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/error-lens-fix-dark.png'),
  }}
/>

### Settings {#error-lens-settings}

| Setting | Default | Effect |
|---|---|---|
| Show messages | all | `all` lines, only the line of the `caret`, or `none`; per workspace and per language too |
| Least severity | warning | `error`, `warning`, `information` or `hint`; milder problems are left out here only; per workspace and per language too |
| Longest message | 120 | characters after which a message is cut, 20 to 400 |
| Name the source | on | adds who reported it and the name of the rule, such as `(rustc E0308)` |
| Tint the line | on | a light tint in the colour of the worst problem |
| Mark beside the line number | off | `×` error, `!` warning, `i` the rest |

:::note[Known limits]
Error Lens shows what the language servers and analysers reported, and finds nothing itself: without a running server there is nothing to show. A message never covers code. Where fewer than about 12 characters fit beside the line, it is left out. Places that belong to a problem elsewhere in the code are not named, and a screen reader does not read the messages in the text: both are in the Problems window. When the debugger shows values on a line, the message follows them.
:::

## Colour Preview {#colour-preview}

A sample stands before every colour that a style sheet, a page or your code writes. Click it to change the colour; the file keeps the way it writes colours.

<ThemedImage
  alt="A style sheet with a small sample before each colour: hex, oklch, hsl, hwb and named ones. A colour that lets light through has a chequered sample. The colour in a comment has none."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/colours-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/colours-dark.png'),
  }}
/>

| Files | Where colours are looked for |
|---|---|
| CSS, SCSS, Less | values, not selectors such as `#add` |
| HTML, SVG, XML, Vue | attributes, and values in `style` |
| JavaScript, TypeScript, JSX, TSX, JSON | whole texts in quotes |

Colours in comments have no sample. Sorite reads hex with 3, 4, 6 or 8 digits, `rgb()`, `hsl()`, `hwb()`, `lab()`, `lch()`, `oklab()`, `oklch()` and the names of CSS, old and new spelling.

### Change a colour {#colour-change}

Click a sample, or put the caret on a colour and choose **Change Colour…** from the editor's menu or the command palette.

<ThemedImage
  alt="The Change Colour popup on a price's colour: the colour as text, a field of saturation and brightness, a bar of hues, opacity, how it is written, its contrast with white, black and the rule's background, and the file's other colours."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/colours-change-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/colours-change-dark.png'),
  }}
/>

- **Colour** takes any colour Sorite reads and writes it as you typed it. **Enter** changes the file, **Escape** leaves it.
- **The field and the bar** work with the mouse, and with the arrow keys once they have the focus.
- **Written as** changes the notation. A name is offered only for a colour that has one.
- **Contrast** compares it with white, with black and, in the same rule, text with its background. 4.5 is what [WCAG 2](https://www.w3.org/TR/WCAG22/#contrast-minimum) asks for ordinary text. Where a rule leaves open which colour lies under the text, only white and black are shown.
- **The small squares** are the other colours of the file, up to 24. Click one to use it.

The change is one step: **Undo** brings the old colour back. If the text changed meanwhile, nothing is written and Sorite says so.

### Settings {#colour-settings}

| Setting | Default | Effect |
|---|---|---|
| Where samples are shown | text | before the `text`, in the `gutter` beside the line number (the first colour of a line), or `both`; per workspace and per language too |
| Show colours written as a name | on | such as `red`; per workspace and per language too |

:::note[Known limits]
Colours that only a tool can work out have no sample: variables such as `var(--brand)`, Tailwind classes, `color()`, `color-mix()` and texts put together in code. Other languages are not read yet. A colour outside what ordinary screens show (sRGB) is shown as the nearest one, and the popup says so. `lab()` and `lch()` are read, but a changed one is written as `oklab()` or `oklch()` unless you type it. A breakpoint or another mark in the same place beside the line number hides the sample there. The WebView workbench shows no samples.
:::

## Icon Preview {#icon-preview}

The SVG icon that a line names or writes is drawn beside it, so you see which icon it is without opening the file.

<ThemedImage
  alt="A page that names three SVG files and writes a fourth icon itself. A small leaf, basket and heart stand before the files' names, and a magnifying glass before the svg element."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/icons-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/icons-dark.png'),
  }}
/>

| Shown | Where it is looked for |
|---|---|
| A file that a text names, such as `./icons/home.svg` | beside the file you have open, then in the folder's root |
| One that starts with `/`, as web projects write it | `public`, `static` and the folder itself, from the open file's folder upwards |
| One in an installed package, such as `bootstrap-icons/icons/house.svg` | `node_modules`, from the open file's folder upwards |
| An `<svg>` in HTML, Markdown, JSX, Vue and Svelte | the file itself, as you type it |

Files are read only inside the folder you opened, and nothing is fetched. When an icon changes on disk, its drawing follows.

### See it larger {#icon-larger}

Click an icon, or put the caret on its line and choose **Show Icon at Caret** from the editor's menu or the command palette.

<ThemedImage
  alt="The popup of basket.svg: the icon on a light and on a dark ground, its box, its two colours, its file, and a button that opens the file."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/icons-larger-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/icons-larger-dark.png'),
  }}
/>

The popup shows the icon on a light and on a dark ground, its box and its colours. **Open File** goes to the file. Where an icon cannot be drawn, the popup says why. An icon without colours of its own takes the colour of the text around it, as it does in a page.

### Settings {#icon-preview-settings}

| Setting | Default | Effect |
|---|---|---|
| Where icons are shown | text | before the `text`, in the `gutter` beside the line number (the first of a line), or `both` |
| Show SVG files that a line names | on | files that are there |
| Show SVG that a file writes | on | `<svg>` elements |

Each can differ per workspace and per language.

:::note[Known limits]
Only SVG is drawn, not PNG or icon fonts. Icons that a library gives as components, such as `<Home />` from lucide-react, have no file to show, and short forms of paths such as `@/icons/home.svg` are not followed. An `<svg>` whose shape a program puts together is not drawn; where a program decides only its colour, it has the colour of the text. SVGs with scripts, style sheets, pictures or anything from outside the file are refused. Plain text files show none. The WebView workbench shows no icons.
:::

## Literal Hints {#literal-hints}

After a number, the editor says what it means: `90_000` milliseconds are `1 min 30 s`, status `429` is `Too Many Requests`.

<ThemedImage
  alt="A Rust file with hints after its numbers: a timeout of 1 min 30 s, a limit of 10 MiB, a date in 2023 and the name of an HTTP status."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/numbers-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/numbers-dark.png'),
  }}
/>

The name that the number is given to decides, never the number alone:

| Hint | The name | Examples |
|---|---|---|
| HTTP status | says status or status code | `status_code == 404`, `res.status(201)`, `StatusCode::from_u16(404)` |
| Point in time, in UTC | says a time and its unit | `created_at_ms`, `expiresAtSeconds`, `iat`, `exp` and `nbf` in JSON, `new Date(…)` |
| Duration | ends with its unit | `timeoutMs`, `RETRY_SECONDS`, `Duration::from_secs(…)`, Python's `time.sleep(…)` |
| Size | ends with bytes, KiB, MiB or GiB | `max_bytes`, `cacheMiB` |

Products such as `10 * 1024 * 1024` count as one number. Languages: Rust, C, C++, C#, Java, JavaScript, TypeScript, Python and JSON.

A size is exact in units of 1,024 (`MiB`) or of 1,000 (`MB`), whichever fits. `≈` marks a rounded one.

### Explain Number {#explain-number}

Click a hint, or put the caret on any whole number or on a date with a time and choose **Explain Number** from the editor's menu or the command palette. It lists what the number can mean, and each line can be copied. Nothing in the file changes.

<ThemedImage
  alt="Explain Number on a number without a unit: its date as seconds since 1970, as a duration in seconds and in milliseconds, as a size in both kinds of units, and in hexadecimal, each with a Copy button."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/numbers-explain-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/numbers-explain-dark.png'),
  }}
/>

### Settings {#literal-hints-settings}

**HTTP statuses**, **Points in time**, **Durations** and **Sizes in bytes** are each on at first, and each can be turned off on its own, per workspace and per language too.

:::note[Known limits]
Times are shown in UTC, not in your own time zone. A name that could mean two things has no hint: `timestamp` without a unit, `time_ms`, `size`, `bytes_per_second`, `kb`. The second part of a call is not read, as in `setTimeout(run, 90000)`, and neither are numbers in lists, numbers with a point and those in a longer calculation. A status that is not registered has no hint. A screen reader does not read the hints in the text; Explain Number has names for everything. The WebView workbench shows no hints.
:::

## Unicode Inspector {#unicode-inspector}

Some characters cannot be seen, and some look like others. In code either can hide what a line does. The editor marks them where they stand.

<ThemedImage
  alt="A Rust file with marked characters: NBSP in a comment, ZWSP after a name, RLO and LRI in a comment that reorders its text, and a letter that is marked as not being an a."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/characters-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/characters-dark.png'),
  }}
/>

| Marked | Examples | How |
|---|---|---|
| Hidden characters | no width (`ZWSP`), control characters (`ESC`), marks that change the direction of text (`RLO`) | its abbreviation, before it |
| Unusual spaces | `NBSP`, an ideographic space after code | its abbreviation, before it |
| Look-alike letters | a Cyrillic `а` in `admin` | `≠ a`, after it |

Ordinary writing is left alone: words of any one language, accents, quotation marks and dashes, emoji made of several characters, the joiners of Persian and Hindi, and direction marks beside Hebrew or Arabic. In Markdown and plain text, spaces that keep words together are ordinary too.

### Inspect Characters {#inspect-characters}

Click a mark, or put the caret at any character, or select some, and choose **Inspect Characters** from the editor's menu or the command palette. For each character you see its number, name, category and script, and how the file's language writes it.

<ThemedImage
  alt="Inspect Characters on a Cyrillic letter in the word admin: its name, a warning that it looks like a, buttons to replace it or to write it by its number, and the list of the file's other places."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor-appearance/characters-inspect-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor-appearance/characters-inspect-dark.png'),
  }}
/>

- **Changes** are offered, never made by themselves: remove the character, replace it, or write it by its number. Each is one step to undo. Writing it by its number is right inside a text in quotes.
- **Use composed characters (NFC)** appears when the selection has letters and their accents as separate characters, which looks the same but does not compare as equal.
- **In this file** lists every such place, whatever the settings leave unmarked. Choose one to go there.

### Settings {#unicode-inspector-settings}

**Hidden characters**, **Unusual spaces** and **Look-alike letters** are each on at first, and each can be turned off on its own, per workspace and per language too.

:::note[Known limits]
Look-alikes are letters in a word with letters from A to Z, and the Greek question mark that looks like a semicolon. A word written in another script altogether is not marked, even if it could be read as an English one, and neither are dashes and quotation marks. Sorite opens files in UTF-8 only; for any other it says where the first wrong byte is. A screen reader does not read the marks in the text; Inspect Characters has names for everything. The WebView workbench shows no marks. The facts are those of Unicode 17.0.
:::
