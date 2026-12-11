---
title: Toolbar and Search Everywhere
---

# Toolbar and Search Everywhere

The native workbench (the new interface; the WebView workbench stays the default until it is ready) has one toolbar along the top of the window. Every item on it is a command, so you can also reach each one with its key or from Search Everywhere. Keys below are the Windows and Linux defaults; macOS uses ⌘ for Ctrl.

## The toolbar

| Item | What it does |
|---|---|
| Sorite mark, menu button | The application menu: new file, open folder or workspace, recent projects, save, save all, then the File, Edit, Go, View, Workspace, Run, Code and AI menus, Keyboard Shortcuts, Open Settings File, Restart Sorite and Exit |
| Project selector | The workspace's folders, add a folder, open a folder or workspace file, save the workspace, recent projects |
| Branch selector | The current branch of the repository that holds the open file. Lists the version-control provider's branch and remote operations (for Git: create, switch, rename, delete, merge, rebase, fetch, pull, push); everything else is under **More … Operations** |
| Search Everywhere | Files, symbols and actions in one place (**Ctrl+Shift+A**) |
| Run configuration | The task **Run** starts. Lists the tasks the language support found for your projects, and your own commands; **Configure Tasks** edits them |
| Run, Debug | **Ctrl+F5** runs the selected task; **F5** starts or continues debugging |
| Stop, Restart | Shown while something runs. **Ctrl+F2** stops the debug session or the run; **Ctrl+Shift+F5** restarts the run |
| Settings | Open Settings File, Keyboard Shortcuts, Extensions, theme |

On macOS the same menu also fills the system menu bar, under **Sorite**, **File** and the other menus, with the same keys; it follows your key map and the keyboard focus, and greys out what cannot run yet.

An item only appears when there is something for it to act on: no project selector without an open folder, no branch selector outside a repository. In a narrow window the least-used items move into a **⋯** menu; the menu, Run, Debug and Stop stay longest.

:::note[Interim run controls]

The run selector lists tasks. Saved run and debug configurations, and an editor for them, arrive with a later release; until then **Debug** uses the Debug panel's target, not the run selector's.

:::

## Branch operations

Choosing an operation opens a short form for its arguments, then **Review** shows what it will do and the exact commands it runs. Operations that contact a remote, delete something or rewrite commits say so and need **Confirm and Run**. Restricted folders allow only read-only operations. When an operation ends, a notification says how it went.

## Search Everywhere

| To | Do |
|---|---|
| Search everything | **Ctrl+Shift+A**, or click the search field |
| Run a command | **Ctrl+Shift+P** opens it on **Actions** |
| Open a file | **Ctrl+P** opens it on **Files** |
| Go to a symbol | **Go to Symbol in Workspace** opens it on **Symbols**; in All or Files, type `#` and a name |
| Switch category | **Tab** and **Shift+Tab**, or click a category |
| Search the text of every file | The last row, **Find in Files**, opens workspace search with your query |

**All** shows a few of each kind, labelled File, Symbol or Action. Symbols come from the language servers that are running; while they are still answering, or when they found more than fits, the rows say the list is partial. Without an open folder only Actions is offered.

## Keyboard shortcuts

**Keyboard Shortcuts** (application menu or Settings) lists every command with its key. Filter by name, category or key, focus a key and press the new one; **Delete** unbinds it and **Reset** goes back to the default. Changes are saved in `settings.toml` under `[keybindings]` and apply at once, to the toolbar's tooltips and menus too. A key you give one command is taken from any other. See [Keyboard](./keyboard.md) for the full list of defaults.
