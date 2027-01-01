---
title: Editing in the native editor
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Editing in the native editor

This page covers the editing features of the native workbench's editor, Sorite's default. The WebView workbench's editor has the same features. Keys are the Windows and Linux defaults; macOS uses ⌘ for Ctrl and ⌥ for Alt. Every command is also in the command palette (**Ctrl+Shift+P**), and you can rebind it in the key map ([keyboard](./keyboard.md)).

<ThemedImage
  alt="A hover in a Rust file showing the signature of shop::basket_total and its documentation, with inlay type hints in the editor."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor/hover-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor/hover-dark.png'),
  }}
/>

## Several carets and selections

| To | Do |
|---|---|
| Add a caret above or below | **Ctrl+Alt+Up** / **Ctrl+Alt+Down** |
| Add a caret where you click | **Alt+click** |
| Select a column (rectangle) | **Alt+drag**. Each line gets its own selection, clipped to the line; the line under the pointer is the main one |
| Go back to one caret | **Escape** |

Typing, Enter, Backspace, Delete, Tab and paste act at every caret. Each action is one undo step. A caret at the end of a wrapped row, or at a boundary between left-to-right and right-to-left text, keeps its side through undo, redo and edits made elsewhere.

:::note
The core applies its typing rules (auto-indent, closing brackets and quotes, deleting a bracket pair) at every caret, as one undo step. Two cases differ from the WebView editor, which lets the main caret decide for all carets; the [limitations](../roadmap/limitations.md) list them.
:::

![Three carets at the ends of three lines, each typing the same "// in cents" comment.](/img/docs/guides/editor/multi-caret-dark.png)

## Lines

| Command | Key |
|---|---|
| Move Line Up / Down | **Alt+Up** / **Alt+Down** |
| Copy Line Up | **Shift+Alt+Up** |
| Duplicate Line (copy down) | **Shift+Alt+Down** |
| Delete Line | **Ctrl+Shift+K** |

They act on every line that has a caret or a selection, as one undo step. Neighbouring lines move together as one block.

## Comments

| Command | Key |
|---|---|
| Toggle Line Comment | **Ctrl+/** (**⌘/**) |
| Toggle Block Comment | **Shift+Alt+A** (**⌥⇧A**) |

**Toggle Line Comment** comments every line that has a caret or a selection, with the token at the block's least indentation (`// ` in Rust, `# ` in Python, TOML and YAML, `-- ` in SQL). If every non-blank line is already commented it removes the comments instead. Blank lines are left alone. **Toggle Block Comment** wraps each selection in the language's block comment (`/* … */`), or unwraps one that is selected or that the selection sits right inside; with no selection it inserts an empty comment around the caret. A language with only block comments (Markdown's `<!-- -->`) uses them for the line toggle too. Both are one undo step.

The tokens come from the language's contribution: a language that declares none says so, and nothing changes. An extension declares them as `comments = { line = "//", block = ["/*", "*/"] }` on its language.

## Structural selection

| Command | Key |
|---|---|
| Expand Selection | **Ctrl+Alt+Shift+Right** (**⌘⌥⇧→**) |
| Shrink Selection | **Ctrl+Alt+Shift+Left** (**⌘⌥⇧←**) |

**Expand Selection** grows every caret and selection to the smallest piece of code around it: a name, then the expression or declaration that holds it, then the enclosing block, and so on out to the whole file. **Shrink Selection** steps back through those expansions. Move a caret or edit the text and the next expansion starts again from where you are.

The steps come from the file's syntax tree, worked out off the editor thread, and from the language server's selection ranges when it offers them; when both answer, the smaller next step wins. A file with no grammar whose server offers no selection ranges says so, and nothing changes. An answer that arrives after you have edited the file is dropped.

## Folding

The fold markers in the gutter show which blocks can fold: **v** for an open block, **>** for a folded one. Click a marker, or use the keys:

| Command | Key |
|---|---|
| Fold, Unfold | **Ctrl+Shift+[** / **Ctrl+Shift+]** |
| Fold All, Unfold All | **Ctrl+Alt+[** / **Ctrl+Alt+]** |

Blocks come from the language server's folding ranges when it provides them, from the syntax tree, and from indentation otherwise. The syntax tree adds runs of comments (two or more lines), runs of imports (`use`, `import`, `using`, `#include`), and regions between marker comments such as `// region` and `// endregion`, `#region` and `#endregion`, or `#pragma region` and `#pragma endregion`. A fold stays on its block while you edit above or inside it. Folding hides lines only; the text is unchanged.

| Command | What it folds |
|---|---|
| Fold All Comments | every comment block |
| Fold Imports | every run of imports |
| Fold All Regions | every region, down to its end marker |

These are in **View > Folding** and the command palette. The server's ranges count too when it labels them as comments, imports or regions.

Folds are saved with the folder's session and come back when the tab reopens, but only where the folded line still starts a block (if the file changed while Sorite was closed, a fold that no longer fits is dropped).

<ThemedImage
  alt="Completion in a Rust file after “shop::w”: with_vat, a function fn(i64) -> i64, with its documentation “Adds 20% VAT to a net price in cents.”"
  sources={{
    light: useBaseUrl('/img/docs/guides/editor/completion-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor/completion-dark.png'),
  }}
/>

## Guides, brackets, sticky scroll and minimap

- **Indentation guides:** a thin line at each indentation level. On by default; set `indent_guides = false` under `[editor]` in `settings.toml` to turn them off. With the bundled Rainbow Indents extension on, its guides (coloured by level, as lines or bands, with the scope around the caret drawn stronger) replace these ([editor appearance extensions](./editor-appearance.md)).
- **Rainbow brackets:** brackets coloured by nesting depth, with the bundled Rainbow Brackets extension ([editor appearance extensions](./editor-appearance.md)); off by default. Brackets in strings and comments are not coloured; an unmatched closing bracket is drawn in the error colour.
- **Bracket matching:** the bracket at the caret and its partner are highlighted. A bracket with no partner, or the wrong one, is highlighted in the error colour.
- **Sticky scroll:** the lines that open the blocks around the top of the view stay pinned there. Click one to go to it. **View › Toggle Sticky Scroll** turns it off.
- **Minimap:** a scaled overview of the file beside the text, with the lines on screen shaded. It is marked like the editor: problems in the error and warning colours at the right edge, version control changes at the left edge, find matches, and caret lines. Click or drag it to scroll there. Off by default; set `minimap = true` under `[editor]` to show it. It needs an editor wider than four strips. A long file is sampled, one line per two-point row, so drawing it costs the same at any file size. While it is off nothing is drawn or computed. Native app only.

<ThemedImage
  alt="The minimap to the right of a Rust file, with the visible lines shaded and find matches marked."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor/minimap-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor/minimap-dark.png'),
  }}
/>

## Snippets and templates

When a completion inserts a snippet, or a template expands, its tab stops are highlighted:

- **Tab** moves to the next stop and **Shift+Tab** to the previous one.
- A stop that appears in several places is edited everywhere at once.
- **Escape**, moving the caret out of the stop, or reaching the last stop ends the snippet.

**Live templates.** Type a template's prefix and press **Tab** to expand it. Add your own in `settings.toml`:

```toml
[[template]]
prefix = "todo"
body = "// TODO(${1:who}): $0"
description = "A to-do comment"
languages = ["rust", "typescript"]   # leave out for every language
```

**Templates in the completion list.** Templates (other than surround templates) are in the completion list as soon as it opens, labelled *Template*, while the language server is still working out its suggestions. When the server answers, its items are added above them, and the item you have already selected stays selected. Accepting a template expands it like **Tab** does. In a file with no language server, Ctrl+Space shows the templates that match the word before the caret.

**Template sets.** To keep templates in groups, put each group in its own file in the `templates` folder next to `settings.toml`, such as `templates/rust.toml`. A set file has the same `[[template]]` tables, plus an optional `description`, and `enabled = false` keeps a set without using it. Sets come after the templates in `settings.toml`, in file-name order, and all user templates together are limited to 256. Sorite reads the folder the first time a template is used and keeps it until it restarts. It reads up to 32 files of 256 KiB each, and skips a file that is not valid TOML.

**Templates of extensions.** Extensions can bring templates for their files, for example `stages` in a Dockerfile and `service` in a Compose file. Yours come first when the prefix is the same, and disabling the extension removes its templates.

**Postfix completion** comes from the language server where it offers it. For example, rust-analyzer turns `ready.if` into `if ready { }` when you pick its `if` item.

**Surround With Template…** (Edit menu) wraps the selection with a template that uses `$TM_SELECTED_TEXT`. Brackets and quotes are built in.

## Large files

Large files open and edit normally, but some features turn off as a file grows, so that typing stays quick:

| Size | What changes |
|---|---|
| Over 1 MiB | No syntax tree: no syntax colouring, structural selection or syntax-tree folds. The status bar shows "Syntax: off (file over 1 MiB)". |
| Over 8 MiB or 200,000 lines (a *large file*) | The language server is not given the file, so completion, navigation, diagnostics and the other language features are off for it. The status bar shows the server as "off (large file)", and a language command says why. Indented blocks do not fold. This is decided when the file is given to its server: a file that grows past the limit while open keeps its server until it is closed. |
| Over 64 MiB | The file is not opened. |

Local history keeps files up to 2 MiB (`max_file_kib` under `[history]`), and unsaved-change recovery keeps unsaved files up to 16 MiB.

## Find and replace

**Ctrl+F** opens the find bar, and **Ctrl+H** opens it with the replace field.

- **Enter** and **Shift+Enter** go to the next and previous match.
- The bar offers match case, whole word and regular expression.
- Every match in the file is highlighted, and the bar shows which one is selected, such as *2 of 12*.
- **Escape** closes the bar and returns to the editor.

## Formatting

**Indentation** (what Tab, Enter and the formatter insert, shown in the status bar as "Spaces: 2" or "Tab") comes first from the file's `.editorconfig` (`indent_style`, `indent_size`), then from a language's own `tab_size` or `insert_spaces` in `settings.toml`, then from the file itself, and last from `[editor]`. To read the file, the editor looks at its first 10,000 lines when it opens and again when it reloads: tabs if more lines start with a tab than with spaces, otherwise the most common step between neighbouring indented lines, from 2 to 8 spaces. A file with fewer than two indented lines keeps the editor's setting. Set `detect_indentation = false` under `[editor]` to always use the setting.

**Format Document** and **Format Selection** ask the language server to format. With `format_on_save = true` under `[editor]` (or under a language's own section, such as `[language.rust]`), **Ctrl+S** formats first and then saves. The file is saved even if the server does not answer.

**Format Embedded Code** formats the embedded code at the caret, such as SQL in a string under a `// language=sql` comment, with that language's own formatter. The result is written back through the string's escaping, checked, and applied as one undo step. A notification says how it went, including any part that was left unchanged.

## Gutter

From left to right, the gutter shows:

1. Breakpoints.
2. The debugger's position and predictions.
3. Fold markers.
4. Line numbers.
5. Change marks: a bar beside lines added (green) or changed (the theme's information colour), and a small wedge where lines were deleted, all against the version control base (for Git, the index). The marks follow your edits until the next comparison.

Clicking the breakpoint column sets or clears a breakpoint. Clicking a change mark shows the lines it replaced, with **Revert**; **Alt+F5** and **Shift+Alt+F5** move between changes ([version control](version-control.md#change-marks-in-the-editor)).

## Language features

What the language server knows is drawn in the text. Every result belongs to one revision of the file. While you type, the editor keeps showing the last results moved along with your edits, then asks again after a short pause.

- **Semantic colours** replace the syntax colours where the server classifies a word. Deprecated symbols are struck through.
- **Inlay hints** (types, parameter names) are drawn as small labels in the text. They are not part of the file: the caret steps over them, and copying never includes them.
- **Occurrences**: when the caret rests on a symbol, its other uses in the file are tinted, more strongly where it is written.
- **Inactive code** is drawn faded, halfway to the background colour: code the server reports as unnecessary (an unused variable, code behind a disabled Cargo feature) and preprocessor branches the active C or C++ configuration skips. Hover shows why. Faded text is still editable.
- **Code lenses** (such as *3 references* or *Run*) are drawn at the end of their line, after the text. A lens Sorite can carry out is drawn as a link: click it, or use **Code Lens Actions…** on its line. Lenses that would run a server command are shown but cannot be clicked.

### Structure

The **Structure** tool window on the right lists the file's symbols. Type in **Filter symbols** to narrow the list. With **Follow caret** on, the symbol you are in is selected as you move. Click a symbol to move the caret to its name, or use the arrow keys and press **Enter** to go there and return to the editor. **Show Structure** in the palette opens it.

The breadcrumbs under the tabs end with the symbols around the caret, such as *impl Stock > total*. Click one to go to it.

### References across projects

**Find References** (Shift+F12) and **Go to Implementations** look further than the file's own project. When other projects depend on it, their language servers are asked too, as long as they are already running. A server is never started just to answer the question. The **References** tool window lists the results grouped by project and by file, as they arrive. The summary line says how many projects are still being searched. Results stay put while more arrive, so you can start reading straight away.

The first search for a widely used name in a large project can take half a minute, because the language server has to read the whole project. Sorite waits for it. After ten seconds a notification says that it still runs, with **Cancel**. Asking again does not start it over. You can go on typing: if you edit the file meanwhile, the list still comes, with a note that places in it may have moved.

Beside the results, the window tells you what the list does not cover:

- a project that was not searched because its language server is not running (open one of its files to start it);
- a project you chose a build configuration or feature for (see [Build configuration](#build-configuration)) whose language server cannot apply that choice, so its results follow the server's default.

Exact results from a language server are listed apart from approximate or textual matches, which are labelled and dimmed. A result never appears without its kind.

### Build configuration

**Select Build Configuration…** (palette) chooses which configuration or variant of the current file's project the language server follows. The list shows the project's configurations (CMake presets, or Debug, Release and ASan) and variants where there are several to choose from (each target framework, or each Cargo feature after the project model is evaluated), plus **server default**. Choosing one restarts only that project's language server.

| Server | What it follows |
| --- | --- |
| clangd | The configuration's compile database: the preset's `binaryDir`, or `build`, `build-release` or `build-asan`. It needs `compile_commands.json` there, so configure that build first. |
| rust-analyzer | The selected Cargo feature (`<crate>: feature <name>`), on top of the default features. |

Other servers do not follow a selection yet. While one does not (or the compile database is missing), results say they follow the server's default, and refactorings that depend on them are refused.

After you choose, a notification says how far the choice got: *not applied* (the server cannot follow it), *requested* (the server's launch would follow it, but the running server started before it, for example because the compile database was written afterwards: choose it again to restart the server), or *applied* (the running server was started with it). No server confirms which configuration it uses yet, so *applied* means Sorite launched it that way.

### Macros, headers and includes

- **Expand Macro** shows the expansion of the Rust macro call at the caret beside it, read-only, from rust-analyzer.
- **Switch Header/Source** (Go menu) opens the header of a C or C++ source file, or the source of a header, as clangd pairs them.
- **Show Includes** (Go menu) lists the files the current C or C++ file includes, as clangd resolves them for the active configuration, in the **References** window.

These commands are listed in the context menu only when the file's language server offers them. Files that include the current header are not listed: clangd does not report them.

### Back and Forward

**Back** (Ctrl+Alt+Left, ⌘⌥← on macOS) returns to where you were before a jump, such as Go to Definition, a reference, a problem or a search result. **Forward** (Ctrl+Alt+Right) goes the other way. Both are in the **Go** menu and the palette. The history spans files, editor groups and tabs such as previews. Jumps within a few lines of each other count as one stop. The history keeps 100 places and is saved with the folder's session, so it is still there after a restart. When you rename a file, its places follow it. Places in files that have been deleted are skipped.

### Hierarchies

**Show Incoming Calls**, **Show Outgoing Calls**, **Show Supertypes** and **Show Subtypes** (in the **Go** menu, the palette and the editor's context menu) open the **Hierarchy** tool window on the right. It shows the symbol at the caret with its first level of callers, callees or types. Expand a row (click its arrow, or press **Right**) to ask the language server for the next level; nothing deeper is fetched until you open it. Double-click a row, or press **Enter**, to go to it. **Show Callees** or **Show Callers** (**Show Subtypes** or **Show Supertypes** for types) turns the same tree around without asking for the symbol again.

Each row shows the symbol's kind, its file and line, and how many calls it makes when there are several. A function that calls itself is marked *recursive* and is not expanded again. A row in a library or generated file says so. The window is listed only while a hierarchy is open; **Close Hierarchy** removes it.

Every level comes from the language server: Sorite does not guess calls or inheritance from the text. Where a server does not offer a hierarchy, the command says so by name. See the [language matrix](../roadmap/language-compatibility.md) for which servers offer which.

:::info Limits
A tree keeps up to 2,000 rows and 200 children per row (the row says when more were cut). Up to 8 expansions can wait for the server at once.
:::

<ThemedImage
  alt="The Hierarchy window: the callers of with_vat, with basket_total opened to show its own callers."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor/call-hierarchy-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor/call-hierarchy-dark.png'),
  }}
/>

### Go to Test or Source

**Go to Test or Source** (Ctrl+Shift+T) goes from a file to its tests, or from a test file to the file it tests. Files are paired by name: `cart.go` and `cart_test.go`, `Cart.cs` and `CartTests.cs`, `cart.py` and `test_cart.py`, `cart.ts` and `cart.spec.ts`, with the same extension. One match opens; several are listed in the **References** window. Name pairs are a convention, so they are marked approximate. Tests the [test explorer](./testing.md) has found in those files, or in the file itself (such as a Rust `mod tests`), are listed too, at their lines.

### Related symbols

**Show Related Symbols** lists every declaration in the folder with the name at the caret: overloads, partial definitions, and the same name in other types. It reads the [symbol index](./indexing.md), matches by name, and marks every result approximate. **Find References** lists the usages.

### Library and generated files

Go to Definition, a hierarchy or a reference can open a file that is not your own source. A bar above the editor says what it is:

- **A library outside the folder** (a Rust crate or the Rust standard library, a NuGet, Maven or Gradle package, a Python or npm package, a Go module) is **read-only**: typing does nothing and saving is refused.
- **A package inside the folder** (`node_modules`, `.venv`) can be edited, but the bar reminds you that installing again replaces it.
- **A generated file** (in a folder the project marks as generated) can be edited, but the bar says changes are lost when it is generated again. When the file names its input in its first lines (`// source: api.proto`), **Open Input** opens it.

A language server that answers with a document of its own rather than a file (decompiled library code, for example) is not opened yet; the result list says how many such results it left out.

### Refactoring preview

**Rename Symbol** (F2), a quick fix or refactoring, and **Replace All…** in Find in Files never change files straight away. They open the **Refactoring Preview** in the bottom dock:

1. The header says what kind of change it is: a *semantic refactoring* from the language server, or a *textual change* matched by text (check comments and strings). It counts the files and changes and lists renamed symbols (`old to fresh`).
2. Untick a file or a single change to leave it out. **Open Diff** shows a file next to its proposed text in the editor area.
3. **Apply Changes** edits the open editors only; nothing is saved. Edits into ignored, excluded (`node_modules`) or generated files, deletions, and textual changes across several files first ask for **Apply Anyway**.
4. **Edit > Save Last Multi-File Change** writes every file as one change. If any file cannot be written, the files already written are put back and the editors keep the change. **Cancel Saving Multi-File Change** stops it the same way.
5. **Edit > Undo Last Multi-File Change** and **Redo Last Multi-File Change** undo and redo the change in every file, as long as you did not edit them since. Folders and files that were made, moved or renamed with the change go back too. Such a change cannot be redone.

If Sorite stops while saving, the next start says so. **Edit > Review Interrupted Changes…** lets you **Roll Back** (every file as it was), **Complete** (every file with the change) or **Keep as Is**. A file someone changed since is never touched.

:::note
When a project has a selected configuration, target or interpreter (in its project settings) that its language server does not apply yet, Rename and code actions are not available in it: a change computed for the server's default could break your selection. Clear the selection to use them.
:::

**While a language server is still loading or indexing**, Rename, Move With References and the other refactorings that depend on every use in the project are not available: the server would answer from the files it has read so far and leave the rest out. The status bar's language badge reads, for example, *rust-analyzer: indexing*, and its tooltip says what the server is doing. Try again when it has finished; nothing waits on its own. A rename whose server starts indexing again before it answers is dropped with the reason, never shown for review. Extracting a variable or function inside the open file is not affected. Servers that give no sign of when they have finished (servers you declare yourself) get no project-wide refactoring at all.

<ThemedImage
  alt="Rename asked for right after opening a Rust file: a notice says Cannot rename yet, rust-analyzer is loading the project, and the status bar reads rust-analyzer: indexing."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor/rename-while-indexing-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor/rename-while-indexing-dark.png'),
  }}
/>

Limits: up to 1000 files and 50 000 changes in one refactoring; a save copies at most 256 MiB into its journal (save larger changes file by file).

<ThemedImage
  alt="The Refactoring Preview of a rename by rust-analyzer: three changes in two files, each with a tick box, and Open Diff, Apply Changes and Cancel."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor/refactoring-preview-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor/refactoring-preview-dark.png'),
  }}
/>

### Refactoring operations

The **Refactor** group in the editor's context menu, and these commands, name each refactoring: **Extract Variable**, **Extract Constant**, **Extract Function**, **Extract Type**, **Introduce Parameter**, **Inline**, **Change Signature**, **Safe Delete**, **Convert…**, **Rename Symbol** and **Organize Imports**. **Move With References…** (in the explorer's context menu, or for the active file) moves or renames a file or folder and updates the imports and module declarations that refer to it.

Each one is shown only where the language's server can do it semantically; Sorite never guesses with text. Select the code first for extract and introduce operations. When the server offers exactly one matching change it opens straight away in the **Refactoring Preview**; when it offers several, pick one. Every result, including edits a server sends back from its own refactoring command, is reviewed in the preview before anything changes.

Which operations each language supports, and with which server, is listed in the [compatibility matrix](../roadmap/language-compatibility.md) under *Refactoring operations*. Today: Rust (rust-analyzer), C# (csharp-ls) and TypeScript or JavaScript (typescript-language-server) support rename, extract and inline; Rust and TypeScript also update references when you move a file. Python (Pyright) supports rename only. Java and C++ are declared but not yet tested against their servers. **Change Signature** and **Safe Delete** are not available in any language yet.

A refactoring that a server shows as a dialog (for example *Extract interface* in C#) runs with the server's default choices.

### Cross-language relations

**Go > Show Cross-Language Relations** lists the places linked to the name at the caret across a language boundary, or to the whole file when the caret is on nothing linked:

- **Project references in build files**: a Cargo path dependency or workspace member, an MSBuild `ProjectReference`, a Maven module, a CMake `add_subdirectory`, an npm `file:`, `link:` or `workspace:` dependency, and the project each one names.
- **Generated code and its contract**: a file generated by protoc, flatc or Thrift and the `.proto`, `.fbs` or `.thrift` file it came from, and the declarations in it that come from a contract declaration (a message, table, struct or service).
- **Configuration keys**: the code that reads a key and every file that sets it. C# (`Configuration["Smtp:Host"]`, `GetSection`, `GetValue`, `GetConnectionString`) with `appsettings.json` and its variants; Spring (`@Value("${…}")`, `@ConfigurationProperties`, `Environment.getProperty`) with `application.properties` and `application.yml`, whose relaxed spellings match (`mail-host` and `mailHost`); Django (`settings.NAME`) with `settings.py` or a `settings` package. A program's own settings files come first; a library that several programs use links to all of them. Only keys are read into the index, never their values.

Each result says what links it and why (for example `ProjectReference`, or the generator's `source:` line). Project references and generator inputs are exact. Declarations matched by name in generated code, and anything that several files could match, are marked approximate. **Find References** adds the same results for the name at the caret as a separate cross-language group after the language server's.

Relations come from the [symbol index](./indexing.md), so they need it on (it is by default). Nothing is run to find them: paths built from variables, globs, and Gradle or setup scripts are not followed.

**Completing a key.** Where C# or Java names a configuration key, completion offers the keys your settings files set, with the files that set each one:

<ThemedImage
  alt="Completion inside builder.Configuration[Smtp:]: Smtp:Host, set in appsettings.Development.json and appsettings.json, then Smtp:Port and Smtp:Password, each with its file and no value."
  sources={{
    light: useBaseUrl('/img/docs/guides/editor/configuration-keys-light.png'),
    dark: useBaseUrl('/img/docs/guides/editor/configuration-keys-dark.png'),
  }}
/>

Django settings are ordinary Python names, so the Python server completes them. Environment files (`.env`) and `process.env` are not read.

**Moving a project.** When you move a project folder or a project file with **Move With References…**, the Cargo, CMake, Maven and MSBuild references to it are updated in the same reviewed change, in the style they were written. References that are ambiguous, in a file with unsaved changes, from npm, or written with escapes are not changed; the preview lists each one with the reason. Renaming a contract declaration does not rename the generated code: regenerate it.

### Context menu

Right-click in the editor, or press **Shift+F10** or the menu key, for the language commands (Go to Definition, Find References, Go to Implementations, the call and type hierarchies, Expand Macro, Switch Header/Source and Show Includes where the server offers them, Rename Symbol, the refactorings, Quick Fix, Organize Imports and the other source actions, Format Document, Format Selection and Format Embedded Code), the AI commands, and Cut, Copy, Paste, Surround With Template… and Code Lens Actions…. A right-click outside the selection moves the caret there first. The keyboard opens the menu below the caret. Commands that extensions add to the editor's context menu appear here too.

### Links and schemas

**Go to Definition** (**F12**, or Ctrl+click) on a Markdown link opens its target. In Dockerfiles and Compose files it goes to the stage, variable, service, network, volume or file that is named there ([details](../languages/supporting-files.md#dockerfiles)). A JSON or YAML file that names a remote schema shows **Schema: download** in the status bar. Clicking it, or **Download Schema** in the palette, asks before anything is downloaded.

## Markdown preview

With a Markdown file open, run **Open Markdown Preview** (palette, or **View** menu). The preview opens in a tab beside the file and follows it:

- Moving the caret marks and scrolls to the block under it; clicking a block in the preview puts the caret there.
- Edits show after a short pause.
- A link to a file in the folder opens that file (at its heading, if the link names one); a web link is not opened, only noted.
- **Tab** moves the keyboard into the preview and **Escape** returns it to the editor. **Reload** restarts a preview that stopped.

Scripts in the file never run, and images show a placeholder. The preview runs in a separate, sandboxed process that ends when you close the tab, so it gives its memory back. It is available on Linux only for now; elsewhere the tab says so ([preview host](../architecture/preview-host.md)).
