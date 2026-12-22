---
title: Search and Problems
description: Find and replace across the workspace, and work through errors, warnings and inspections, in the native workbench.
---

# Search and Problems

**Search** finds text in every file of the workspace and replaces it after you review the change. **Problems** lists what the language servers report and lets you change how loudly each rule is shown. Both are in the native workbench. Workspace symbols are in [Search Everywhere](toolbar.md).

![The search popup on its Actions tab, filtered by "format": Format Document (Alt+Shift+F), Format Embedded Code, Format on save, and Find in Files.](/img/docs/guides/search-and-problems/command-palette-dark.png)

## Find in Files

Open it from the second button of the left bar, or with **Ctrl+Shift+F** (**Alt+3** with the IntelliJ keymap). The keyboard goes to the search field.

1. Type the text and press **Enter**.
2. Results stream in, grouped by file, with the match highlighted and the count per file. **Stop** ends a long search.
3. Choose a result, or press **Enter** on it, to open the file at the match.

| Control | What it does |
|---|---|
| **Aa**, **W**, **.\*** | Match case, whole word, regular expression. Changing one searches again. |
| Filter button | Shows *Files to include* and *Files to exclude* (globs separated by commas, such as `*.rs, src/**`) and *Search ignored files*. |
| Chevron before the field | Shows the replace field and **Replace All…**. |

Open files are searched as edited, including unsaved changes. When a file changes after the search, a note offers **Search Again**.

### Faster search in large folders

Turn on **Text search index** in Settings, under *Performance*. Sorite then keeps an index of which files contain which three-letter sequences, and a search reads only the files that can match. Results are the same as without the index. A line under the result count says how many files the index ruled out. While the index is still building, files it has not reached yet are read as usual.

![Find in Files for "basket" with the text index on: 7 matches in 36 files searched, and under it "The text index ruled out 34 files."](/img/docs/guides/search-and-problems/text-index-dark.png)

The index is off by default. It takes disk space about the size of your source or more, and building it keeps a background thread busy for seconds to a minute (see [Indexing](indexing.md)). A pattern without three letters in a row that every match must contain, such as `ab` or `.*`, searches every file. When a folder's machine is disconnected, the view names it: its files may be missing from the results.

### Replace

Type the replacement and choose **Replace All…**, or **Replace in This File…** from a file row's menu (right-click or **Shift+F10**). Nothing changes until you accept the change in the review dialog. A file that changed since the search is refused rather than edited blindly. With a regular expression, `$1` inserts a group.

### Keys in the results

| Key | Action |
|---|---|
| **Down** in the field | Moves into the results |
| **Up**, **Down** | Previous or next row |
| **Left**, **Right** | Fold or unfold a file (Left on a match goes to its file) |
| **Enter** | Opens the match, or folds the file |

![Find in Files for "basket" in the Search tool window: 7 matches in 3 files, grouped by file, with the matched text highlighted.](/img/docs/guides/search-and-problems/find-in-files-dark.png)

## Problems

Open it from the bottom of the left bar or with **Ctrl+Shift+M**. Errors come first, then warnings, then information and hints.

The Problems entry on the left bar shows how many errors and warnings there are: red when any is an error, yellow for warnings only, nothing when there are none. A screen reader reads it with the entry, for example *Problems (3, errors)*. It changes when the language servers report again; it is never polled.

![The Problems panel open, with the badge on the Problems entry of the left bar.](/img/docs/guides/search-and-problems/problems-badge-dark.png)

- **Errors**, **Warnings**, **Other**: show or hide each kind. The buttons show the counts.
- **Group by File** or **Group by Project** (the project a language module found).
- **Filter**: text in the message, the rule or the path.
- **Profile**: the inspection profile, when the settings define some.

Choose a problem to go to it. Its menu (right-click or **Shift+F10**) offers:

- **Show Quick Fixes**: the language server's fixes at the problem, as in the editor (**Ctrl+.**).
- **Suppress "rule" Here in the Source…**: writes the tool's own suppression (such as `# noqa: E501` or `#[allow(clippy::…)]`) after you review it. Offered for open files whose tool defines one; see [Inspections](inspections.md#suppress-in-the-source).
- **Suppress "rule" in This File** or **in This Folder**.
- **Turn Off "rule"**, **Show as Error**, **Warning**, **Info** or **Hint**, or **Use the Server's Severity**.

These choices are saved in `settings.toml` under `[inspections]` and apply at once. A rule is named `source/code` (such as `clippy/needless_return`), else its code or its source. A finding the tool computes without the compiler is marked **Heuristic** in its row.

The **Inspections** tab next to **Problems** runs the workspace-wide analysis and lists the rules Sorite knows: see [Inspections](inspections.md).

:::note
Language servers run only in a trusted folder. In restricted mode Problems says so instead of listing nothing.
:::

## Keymaps

**Keyboard Shortcuts** (the gear menu) has a **Keymap** picker: *Sorite (default)* or a keymap from an extension, such as the bundled *IntelliJ*. Your own key changes stay on top of the keymap you choose. See [Keyboard](keyboard.md).
