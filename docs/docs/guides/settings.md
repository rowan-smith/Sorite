---
title: Settings and appearance
---

# Settings and appearance

The native workbench has a Settings dialog. Open it with the cog at the right of the toolbar, **Settings…** in Search Everywhere, or the application menu. Everything it changes is written to `settings.toml`, which you can still edit by hand (**Open Settings File**).

:::note
This page describes the native workbench, Sorite's default desktop IDE. The WebView workbench (the foundation for a browser version) edits `settings.toml` with schema completion and has its own theme picker.
:::

## The dialog

Categories are listed on the left and only appear when they have something to show. **Experiments** is always last. Type in the search field above them to filter categories and settings by title and description; the arrow keys move between categories.

- **Apply** writes the changes and keeps the dialog open. **OK** applies and closes. **Cancel** or Escape discards them.
- **Restore Defaults** puts the page's settings back to their defaults; Cancel still undoes it.
- A setting that needs a restart says *takes effect after a restart*.
- If Sorite refuses a value (out of range, wrong type), the reason is shown and the change stays pending, so you can correct it.
- Every setting shows its effective value and where it comes from: the default, the application settings, or a language's settings.

Settings are also found by Search Everywhere: type at least two characters of a setting's name (*tab size*, *colour theme*) and choose it to open the dialog on its page.

### Scopes

Editor settings that differ per language (tab size, insert spaces, format on save) have a scope selector: **All languages** writes the application value, and choosing a language writes `[language.<id>]` for that language only. On **Languages and Frameworks** the scope chooses the language whose [features](#who-answers) you set. Other settings have the application scope only.

![The Settings dialog on General: profile, On startup set to Welcome, Splash screen and Notifications shown briefly, with each setting showing where its value comes from.](/img/docs/guides/settings/settings-dialog-dark.png)

## Appearance

| Setting | Effect |
|---|---|
| Look | Sets the colour theme, icons and fonts in one go: **Sorite**, or a [bundle from an extension](./extensions.md#bundles). It shows **Own mix** once you change one of them. |
| Colour theme | Sorite Dark, Sorite Light, their [high contrast](#high-contrast) versions, or a [theme from an extension](./extensions.md#colour-themes). The window previews a theme as soon as you choose it; Cancel puts the previous one back. |
| Font profile | Sorite's fonts, or a profile from an extension. Choosing one clears your own font choices below it. |
| Interface font, Interface text size | The window's font and its size, 11 to 18 points. |
| Editor font, Line height, Ligatures | For the editor and the terminal. The size is **Font size** on the **Editor** page. |
| Icon size | Small (14 points), Medium (16, the default) or Large (20). Rows grow with large icons so that nothing overlaps. |
| High-contrast icons | Icon tones are drawn in the text colour. The high contrast themes do this by themselves. |

The colours of the rainbow extensions are edited in their own settings under **Extensions**, with a contrast check against the editor background ([editor appearance extensions](./editor-appearance.md)).

The workbench's colours come from theme tokens: every view takes its colours, sizes and icons from them, never its own. Every built-in theme is tested for WCAG AA contrast: 4.5:1 for text and 3:1 for icons. Quiet text on a selected or hovered row is held to 3:1 only ([the figures](../development/design-tokens.md#contrast)).

### Fonts {#fonts}

![The Settings dialog on Appearance, scrolled to the fonts: each choice says what the font profile gives, such as DejaVu Sans Mono for the editor.](/img/docs/guides/settings/fonts-dark.png)

- You can choose any font that is installed. For the editor, the list holds only fonts whose letters all have the same width, because the terminal needs even columns.
- Your own choice wins over the font profile, and the profile over Sorite's defaults. **Font size** works the same way, but 14, its default, always means "as the profile says".
- If a font is not installed, Sorite says so once and uses its own.
- Signs a font does not have, such as emoji or Chinese characters, still come from the system's fonts.

### High contrast {#high-contrast}

**Sorite High Contrast Dark** and **Sorite High Contrast Light** use black and white surfaces, visible borders, a wider focus ring and stronger syntax colours. Text has a contrast of at least 7:1. **Toggle Light/Dark Theme** switches between the two. Sorite does not follow the system's high contrast setting: choose the theme yourself.

![Sorite High Contrast Dark: white text on black, clear borders between the tool windows and a strong blue for the selected file.](/img/docs/guides/settings/high-contrast-dark.png)

![Sorite High Contrast Light: black text on white with dark borders.](/img/docs/guides/settings/high-contrast-light.png)

## Languages and frameworks

This page is the development environment:

- **Installations** found on this computer, grouped by ecosystem, with their version and any health problem. **Rediscover** looks again.
- **Overrides**: a tool fixed to one executable. Overrides set from Sorite can be cleared here; overrides written in `settings.toml` say so.
- **Installed by Sorite**: tools Sorite downloaded, with **Remove**, and downloads in progress with **Cancel Download**.
- **Available to install**: tools from Sorite's reviewed catalogue. Installing asks first, naming the source, and downloads only from sources you allowed.
- **File associations**: the explicit language associations (`[files] associations`) and schema associations (`[schemas] associations`) from `settings.toml`. They are listed here and edited in the settings file.

The page reads the environment only while it is shown, and again only when something changed.

### Who answers for a language {#who-answers}

For some features both a language server and Sorite itself can answer. Choose a language in **Scope** to decide per feature.

![Languages and Frameworks with Scope set to Rust: problems, completion, outline, folding and formatting are Automatic and answered by rust-analyzer; inlay hints are Off.](/img/docs/guides/settings/language-features-dark.png)

| Choice | Meaning |
|---|---|
| **Automatic** | The language server where it offers the feature, else Sorite. The default |
| **Language server, else Sorite** | The same for this feature, also when **Who answers in general** says otherwise |
| **Sorite only** | The server is not asked. Where Sorite has nothing for the language, the feature is unavailable |
| **Off** | For inlay hints, colours by meaning, lenses and symbol highlights |

- **Now:** under each choice names who answers at the moment, once a file of the language is open.
- A change applies at once to open files. Nothing restarts.
- **This does not make the server lighter.** Sorite stops asking for or showing something; the server may still compute it. The page says so where it applies.

In `settings.toml` these are `[language.<id>] analysis` and `[language.<id>.features]`; the values are in [language analysers](../architecture/language-analysers.md#precedence).

### Language server mode {#language-server-mode}

**Language server mode** says when language servers work and what they keep in memory. Search the settings for *language server* to find it.

![Settings searched for "language server": Languages and Frameworks shows Language server mode set to Adaptive, with a text that explains Economy, Adaptive and Full.](/img/docs/guides/settings/language-server-mode-dark.png)

| Mode | What changes |
|---|---|
| **Economy** | Servers load less before they are asked, where they can (rust-analyzer). A server stops once none of its open files was on screen for 10 minutes, and starts again when you show one. Unsaved text stays |
| **Adaptive** | The default. Servers start with the first file and stay while one is open. On Linux they give way when memory is short |
| **Full** | Pyright also reports problems in files you have not opened. Every server stays for 30 minutes without an open file |

- **A question gets the same answer in every mode.** What differs is how long you wait and how much memory is used.
- **Coming back from Economy costs a start:** about 1 to 6 s for the projects we measured, 15 s for Java, longer for a very large project ([figures](../roadmap/phase-4e-validation.md#p4e-072)).
- Changing the mode restarts only the servers that start differently in it.

In `settings.toml`: `[language_servers] mode = "economy"`.

### Language versions {#language-versions}

Hover over the language in the status bar to see the version of the open file and where it comes from: the edition in `Cargo.toml` for Rust, `LangVersion` or the target framework for C#. It also names syntax of that version which Sorite's own parser does not understand yet. In such code, colours, folding and the symbol index can be wrong; the language server is not affected.

## Build, execution and deployment

**Project requirements** lists each project's tools, whether a matching installation is present, and lets you choose which installation a project uses.

## Extensions

Lists the extensions that have settings. Whether an extension is on, in all workspaces or only the open one, is set in the Extensions view ([per workspace](./extensions.md#per-workspace)). It is kept in your `settings.toml` (`enabled_extensions`, `disabled_extensions` and `workspace_extensions`), never in the workspace. Choosing one opens its settings inside the dialog, as in the Extensions view, with **Extensions** to go back. If the extension is enabled, disabled or removed elsewhere while its page is open, the page follows.

## Keymap and Experiments

**Keymap** chooses the base keymap. **Experiments** has switches for features that work but are not finished (predictive debugging, continuous testing, the [Roslyn language server for C#](../languages/csharp.md#try-the-roslyn-language-server-experimental)), and lists planned features as unavailable, each with the package that will deliver it.

## Keyboard and screen readers

Every control in the dialog is reachable with Tab and named for a screen reader. Escape cancels.
