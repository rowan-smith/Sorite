---
title: Toolbar and Search Everywhere
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Toolbar and Search Everywhere

The native workbench, Sorite's default desktop IDE, has one toolbar along the top of the window. Every item on it is a command, so you can also reach each one with its key or from Search Everywhere. Keys below are the Windows and Linux defaults; macOS uses ⌘ for Ctrl.

## The toolbar

| Item | What it does |
|---|---|
| Sorite mark, menu button | The application menu: new file, open folder or workspace, recent projects, save, save all, then the File, Edit, Go, View, Workspace, Run, Code and AI menus, Keyboard Shortcuts, Open Settings File, Restart Sorite and Exit |
| Project selector | The workspace's folders, add a folder, open a folder or workspace file, save the workspace, recent projects |
| Branch selector | The current branch of the repository that holds the open file. Lists the version-control provider's branch and remote operations (for Git: create, switch, rename, delete, merge, rebase, fetch, pull, push); everything else is under **More … Operations** |
| Search Everywhere | Files, symbols and actions in one place (**Ctrl+Shift+A**) |
| Run configuration | What **Run** and **Debug** start. Lists your run configurations, favourites first, and **Edit Run Configurations…**. In a folder without configurations it lists the tasks the language support found and your own commands (**Configure Tasks** edits them) |
| Run, Debug | **Ctrl+F5** runs the selected configuration (or task); **F5** debugs it, or continues the paused debug session. A greyed-out button's tooltip says why it cannot start |
| Stop, Restart | Shown while something runs. **Ctrl+F2** stops the debug session or the run; **Ctrl+Shift+F5** restarts the run |
| Settings | Open Settings File, Keyboard Shortcuts, Extensions, theme |

On macOS the same menu also fills the system menu bar, under **Sorite**, **File** and the other menus, with the same keys; it follows your key map and the keyboard focus, and greys out what cannot run yet.

An item only appears when there is something for it to act on: no project selector without an open folder, no branch selector outside a repository. In a narrow window the least-used items move into a **⋯** menu; the menu, Run, Debug and Stop stay longest.

## Your own toolbar items

Add commands you use often as buttons after the toolbar's own items: **View › Customize Toolbar…** (or the command palette).

1. Type part of a command's name in **Find a command to add**, then click **Add** beside it.
2. Use **Up**, **Down** and **Remove** beside each of your items to reorder or drop them.
3. **Reset to Default** removes all of them; **Reset Layout** does too.

Your items are saved with the window layout, up to 12. When they do not fit, they share one **Your Toolbar Items** menu. A button runs its command exactly as the palette would, so a command from an extension still needs that extension's permissions. If a command is no longer available (its extension was removed or turned off), its button is removed and a notification names it. Native app only.

<ThemedImage
  alt="Customize Toolbar: Analyze Workspace and Run Affected Tests added to the toolbar, and the commands that match &quot;rename&quot; to add."
  sources={{
    light: useBaseUrl('/img/docs/guides/toolbar/customize-light.png'),
    dark: useBaseUrl('/img/docs/guides/toolbar/customize-dark.png'),
  }}
/>

## Run configurations

**Edit Run Configurations…** opens the editor: your configurations on the left, the selected one's settings on the right.

- **+** adds a configuration of a type (Launch, Test, Build, Command, Attach to Process, Compound…), or one from what the language support found in your projects.
- Each type shows only the settings it uses: project and target, program or command, arguments (one per line, passed exactly as written), working folder, environment, runtime or SDK, console and the steps to run before.
- Problems show as you type; **What Run starts** shows the exact command once the changes are applied.
- A new configuration is kept on this computer unless you choose the project's shared file (`.sorite/run.toml`), which you can commit.
- Mark a variable **Secret** to keep its value in your private secrets file: it is never shown again or written to the shared file. Leave it empty to keep the stored value.

The status bar shows the selected configuration; click it to choose another.

## Branch operations

Choosing an operation opens a short form for its arguments, then **Review** shows what it will do and the exact commands it runs. Operations that contact a remote, delete something or rewrite commits say so and need **Confirm and Run**. Restricted folders allow only read-only operations. When an operation ends, a notification says how it went.

## Search Everywhere

| To | Do |
|---|---|
| Search everything | **Ctrl+Shift+A**, or click the search field |
| Run a command | **Ctrl+Shift+P** opens it on **Actions** |
| Open a file | **Ctrl+P** opens it on **Files** |
| Go to a symbol | **Go to Symbol in Workspace** opens it on **Symbols**; in All or Files, type `#` and a name |
| Go to a class or type | Switch to **Classes**: classes, structs, enums, interfaces and type aliases only |
| Switch category | **Tab** and **Shift+Tab**, or click a category |
| Search the text of every file | The last row, **Find in Files**, opens workspace search with your query |

**All** shows a few of each kind, labelled File, Symbol or Action. Symbols come from the language servers that are running and from the symbol index; while either is still answering, or when they found more than fits, the rows say the list is partial. Without an open folder only Actions is offered.

### Symbols before a language server starts

Sorite keeps an index of what your source files declare, read from their syntax, so **Symbols** and **Classes** answer as soon as a folder is indexed: before a language server starts, in a folder you have not trusted, and for languages whose server is not installed. Searching never starts a server.

![Search Everywhere on Classes for "Item" in a folder that is not trusted, so no language server runs: Item from C#, Java, Python and TypeScript, each labelled approximate (from syntax).](/img/docs/guides/toolbar/symbol-index-dark.png)

- **Approximate results are labelled.** A row from the index says *approximate (from syntax)*: the name and place are right, but nothing checked what it resolves to. When a running language server reports the same symbol, its row replaces the approximate one.
- **Unsaved changes count.** A file you are editing is read from the editor, not from disk.
- **Languages.** Rust, C#, Python, Java, JavaScript, TypeScript, C and C++ (what each finds: [Languages](../architecture/languages.md#symbol-index)).
- **Turn it off** with *Symbol index* in Settings, under Performance (`search.symbol_index`, on by default). Symbol search then waits for language servers, as before.

:::note What the index cannot see
Declarations that macros, source generators, annotation processors or the C preprocessor produce are missing until a language server answers, and the container shown is what the syntax says (an out-of-line C++ method shows its namespace, not its class).
:::

## Keyboard shortcuts

**Keyboard Shortcuts** (application menu or Settings) lists every command with its key. Filter by name, category or key, focus a key and press the new one; **Delete** unbinds it and **Reset** goes back to the default. Changes are saved in `settings.toml` under `[keybindings]` and apply at once, to the toolbar's tooltips and menus too. A key you give one command is taken from any other. See [Keyboard](./keyboard.md) for the full list of defaults.
