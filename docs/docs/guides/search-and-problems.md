---
title: Search and Problems
description: Find and replace across the workspace, and work through errors, warnings and inspections, in the native workbench.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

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
| Scope list | Which files to search (see below). Changing it searches again. |
| **History** | Your recent searches in this workspace. Choosing one fills the fields. **Clear History** forgets them. |
| Filter button | Shows *Files to include* and *Files to exclude* (globs separated by commas, such as `*.rs, src/**`), *Search ignored files*, and saved sets. |
| Chevron before the field | Shows the replace field, **Replace All…** and **Preserve case**. |

Open files are searched as edited, including unsaved changes. Hover over a result to see the lines around it.

### Scopes

| Scope | Searches |
|---|---|
| Workspace | Every open folder (the default). |
| Project | The source folders of the current file's project, without its excluded folders. Other projects' folders are not read. |
| Project and dependencies | The project and the workspace projects it references. |
| Current file | The active editor's file. |
| Selection | Only matches inside the active editor's selection. |
| Open editors | The files open in editors. |
| Changed files | Files version control reports as changed or untracked. The first search after opening a folder may ask you to try again while the repository is read. |
| Dependency sources | Vendored dependency folders in the project (`node_modules`, `.venv`, `venv`, `vendor`) and the packages of dependency files you have opened, for example with Go to Definition. Only when you choose it. |

The project scopes follow the current file. If it belongs to several projects, the project chosen in the status bar is used.

**Saved sets.** Type include and exclude patterns, a name, and choose **Save Set**. **Saved Sets** fills the fields from a set later. Up to 32 sets are kept.

History and sets are kept per workspace in Sorite's configuration folder, never in the workspace itself. Up to 50 searches are kept. A pattern longer than 1 KiB is searched but not remembered.

### Results that keep up

When a file changes after the search, the results update while the Search window is shown. An edit in an open file, or a change on disk the watcher sees, causes only that file to be read again. When more than 256 files change at once, the note offers **Search Again** instead. While the window is hidden, nothing is read.

:::note
The watcher sees changes only in folders Sorite watches: folders open in the Explorer, the folders of open files, and `.sorite`. A file created in a folder you have never expanded joins the results at the next search.
:::

### Faster search in large folders

Turn on **Text search index** in Settings, under *Performance*. Sorite then keeps an index of which files contain which three-letter sequences, and a search reads only the files that can match. Results are the same as without the index. A line under the result count says how many files the index ruled out. While the index is still building, files it has not reached yet are read as usual.

![Find in Files for "basket" with the text index on: 7 matches in 36 files searched, and under it "The text index ruled out 34 files."](/img/docs/guides/search-and-problems/text-index-dark.png)

The index is off by default. It takes disk space about the size of your source or more, and building it keeps a background thread busy for seconds to a minute (see [Indexing](indexing.md)). A pattern without three letters in a row that every match must contain, such as `ab` or `.*`, searches every file. When a folder's machine is disconnected, the view names it: its files may be missing from the results.

### Replace

Type the replacement and choose **Replace All…**, or **Replace in This File…** from a file row's menu (right-click or **Shift+F10**). Nothing changes until you accept the change in the review dialog. A file that changed since the search is refused rather than edited blindly. With a regular expression, `$1` inserts a group.

- **Leave matches out.** With the replace field shown, each match has a tick box. Clear it to keep that match. The button then says how many are left out.
- **Preserve case.** The replacement takes the case of each match: `NEEDLE` becomes `PIN`, `Needle` becomes `Pin`, and `needle` becomes `pin`. Mixed case, such as `nEEdle`, gets the replacement as typed.
- **One step.** The accepted change is one transaction: **Undo Last Multi-File Change** (in the command search) restores every file at once. Files in read-only dependency caches are never changed.

Replacing a phrase in 1,000 files of a 4,700-file workspace took about 0.4 s to apply and 9 ms to undo on the development VM (release build; see the [phase 4 ledger](../roadmap/phase-4-validation.md#p4-018)).

### Structural search

Switch the Search window to **Structural** to find code by its shape rather than its text. Pick the language, type a pattern that is code with `$name` placeholders, and press **Enter**.

| Pattern | Language | Finds |
|---|---|---|
| `foo($a)` | Rust | Every call of `foo` with one argument |
| `$a + $a` | Rust | An addition of something to itself (`x + x`, not `x + y`) |
| `if $c { return $v; }` | Rust | An `if` whose body only returns |
| `$s.unwrap()` | Rust | Every `unwrap` call |
| `console.log($a)` | TypeScript, TSX | A one-argument `console.log` |
| `require($m)` | JavaScript | Every `require` call |
| `$a == None` | Python | A comparison with `None` by `==` |
| `$l.size() == 0` | Java | A size check that could be `isEmpty()` |
| `$e.Count() > 0` | C# | A count check that could be `Any()` |
| `free($p)` | C | Every `free` call |
| `delete $p` | C++ | Every `delete` expression |

- `$name` stands for any one piece of syntax (an expression, a statement, a type). A name used twice must match the same text both times.
- Whitespace and comments are ignored. Every other token must be the same, so `foo($a)` does not find `foo(1, 2)`. Comments and strings that contain the text are never matches.
- Works for Rust, TypeScript, TSX, JavaScript, C#, Python, Java, C and C++. Fragments are read as written, or inside a function body or a class if they need one.
- The scope list applies as in text search. Unsaved changes in open files are searched.
- The status line says **by syntax**: matches follow the shape of the code, not what its names refer to.

**Replace.** Open the replace field with the chevron, type a replacement that uses the same placeholders, such as `$s.expect("checked")`, and choose **Replace All…**. Each row shows what the match becomes. You review the change in the Refactoring preview, which labels it *Structural change (matched by syntax, not by meaning)*, and one undo reverts every file. A match inside another match is left for a second run. A file changed since the search is refused.

<ThemedImage
  alt="Structural search for $a * $b / $c in Rust: two matches, each shown with its replacement ratio(…)."
  sources={{
    light: useBaseUrl('/img/docs/guides/search-and-problems/structural-search-light.png'),
    dark: useBaseUrl('/img/docs/guides/search-and-problems/structural-search-dark.png'),
  }}
/>

**By meaning.** When the active file's language server offers structural search (rust-analyzer does), tick **Use language server**. The server then resolves the names, so `calc::add($a, $b)` also finds `super::add(2, 3)` when that is the same function, and not another function called `add`. The status line says **by meaning** with the server's name. With a replacement, the server's change opens for review. The box is greyed out when the server does not offer it.

**Saved queries.** Type a name in **Query name**, then use the **Saved Queries** menu:

- **Save the Pattern**: the current pattern and replacement.
- **Save Implementations of the Symbol at the Caret** or **Save Callers of the Symbol at the Caret**. When run, they open in the navigation list or the Hierarchy view.
- **Save the Symbol Query**: symbols whose names match **Symbol name**, only of the **Symbol kinds** you list (such as `interface, class`). When run, they are listed in the results; rows found from syntax are marked *(from syntax)*.

Saved queries and recent patterns are kept per workspace in Sorite's private session file, never in the project. A saved Implementations or Callers query remembers where the symbol was. If the code has moved, running it asks you to save it again.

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
