---
title: First steps
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# First steps

Start Sorite with a folder or a file, or with nothing to see the welcome page:

```sh
sorite path/to/folder          # open a folder
sorite path/to/file.rs         # open a file and its project folder
sorite --profile rust .        # pick a profile
```

(From a dev-build archive the program is `sorite-native`; built from source it is `target/release/sorite`.) Opening a file opens the nearest folder above it that holds `.git`, `Cargo.toml`, `package.json`, `tsconfig.json`, `pyproject.toml` or `go.mod` (up to eight levels), else the file's own folder.

<ThemedImage
  alt="The Sorite welcome page with New Project, Clone, Open Folder and Open Workspace, an empty Recent Projects list, and the Local History panel on the left."
  sources={{
    light: useBaseUrl('/img/docs/getting-started/running/welcome-light.png'),
    dark: useBaseUrl('/img/docs/getting-started/running/welcome-dark.png'),
  }}
/>

## A first session

1. Open a folder (**Ctrl+O**, or from the [welcome page](../guides/welcome-and-projects.md)). It opens in **restricted mode**: everything is editable, but no language server, build or debugger runs.
2. Open files from the Project tool window; a dot on a tab marks unsaved changes. Save with **Ctrl+S**; undo and redo with **Ctrl+Z** and **Ctrl+Shift+Z**.
3. When you have checked the folder, **trust** it from the status bar's trust item (**Workspace Trust…**). Language servers then start for the files you open, and problems appear as squiggles and in **Problems** (**Ctrl+Shift+M**).
4. Put the caret on a symbol and press **F12** (or **Ctrl+click**) to go to its definition; **Shift+F12** finds references.
5. Build with **Ctrl+Shift+B**, run with **Ctrl+F5**, debug with **F5**; see the [language guide](../languages/index.md) for your language.
6. Open the **Development Environment** view to see which tools Sorite found ([setup](../guides/setup-and-capabilities.md)).

The status bar shows the language, the syntax and language-service state, trust, the branch and, if you turn it on, Sorite's memory use.

The WebView workbench (`sorite-web`), the foundation for a future browser version, takes the same paths.

![A folder opened in Restricted mode: the banner says files are editable but language servers and other tools that can run code are off, with a Trust this folder button.](/img/docs/getting-started/running/trust-dark.png)

## Keyboard shortcuts

The main ones are below; every default shortcut is in the [keyboard shortcuts reference](../guides/keyboard.md).

| Action | Shortcut | Command id |
|---|---|---|
| New file (untitled) | Ctrl+N | `file.new` |
| Open folder | Ctrl+O | `file.openFolder` |
| Save / Save all / Save As | Ctrl+S / Ctrl+Alt+S / Ctrl+Shift+S | `file.save`, `file.saveAll`, `file.saveAs` |
| Close editor | Ctrl+W | `file.close` |
| Undo / redo | Ctrl+Z / Ctrl+Shift+Z | `edit.undo`, `edit.redo` |
| Find / replace in file | Ctrl+F / Ctrl+H | `edit.find`, `edit.replace` |
| Find in files | Ctrl+Shift+F | `search.findInFiles` |
| Quick open file | Ctrl+P | `go.quickOpen` |
| Go to line (`line` or `line:column`) | Ctrl+G | `go.toLine` |
| Next / previous tab | Ctrl+Tab / Ctrl+Shift+Tab | `app.nextTab`, `app.previousTab` |
| Command palette | Ctrl+Shift+P | `view.commandPalette` |
| Problems | Ctrl+Shift+M | `view.toggleProblems` |
| Go to definition | F12, Ctrl+click | `language.gotoDefinition` |
| Suggestions / parameter hints | Ctrl+Space / Ctrl+Shift+Space | `editor.triggerSuggest`, `editor.signatureHelp` |
| Show hover at the caret | Ctrl+K | `editor.showHover` |
| Find references | Shift+F12 | `language.findReferences` |
| Rename symbol | F2 | `language.renameSymbol` |
| Format document | Shift+Alt+F | `language.formatDocument` |
| Quick fix | Ctrl+. | `language.quickFix` |
| Run build task / run a task | Ctrl+Shift+B / palette **Run Task…** | `tasks.build`, `tasks.runTask` |
| Tasks panel | Ctrl+Shift+U | `view.toggleTasks` |
| New terminal / back to the editor | Ctrl+Shift+` / Ctrl+1 | `terminal.new`, `view.focusEditor` |
| AI chat panel | Ctrl+Shift+I | `ai.toggleChat` |
| AI inline suggestion (accept **Tab**, dismiss **Escape**) | Alt+\ | `ai.inlineSuggest` |
| AI agent panel | palette **AI: Toggle Agent** | `ai.toggleAgent` |
| Word movement / deletion | Ctrl+←/→, Ctrl+Backspace | |

On macOS, Cmd replaces Ctrl. In the find bar, **Enter** and **Shift+Enter** go to the next and previous match and **Escape** closes it. Quick open and the command palette use the arrow keys, **Enter** and **Escape**. In the suggestion list, **Up**/**Down** and **PageUp**/**PageDown** move, **Enter** or **Tab** accepts and **Escape** closes; moving the caret also closes it. Suggestions appear by themselves 150 ms after you stop typing a word, and at once after a trigger character such as `.`; set `auto_completion = false` or `completion_delay_ms` under `[editor]` to change that.

Every shortcut can be changed in `settings.toml` (see below). An empty string removes one. A shortcut you set takes its chord away from any default command that used it. Unknown commands and malformed chords are reported as warnings and ignored, and a chord you set for two commands keeps only one of them, with a warning naming both.

## Files, search and recovery

- Right-click in the explorer for **New File…**, **New Folder…**, **Rename…**, **Duplicate**, **Move To…**, **Copy To…** and **Delete…**. Renaming and moving keep open files and their unsaved changes; deleting asks first; nothing is ever overwritten. **File Operations** in the Local History side bar lists recent operations with **Undo**.
- **Local History** (clock icon in the activity bar) keeps private copies of a folder's files when they are opened, saved, reloaded or deleted, once you tick *Keep local copies*. Compare a copy with the editor or **Restore…** it through a review; deleted files are listed too. See [local history](../architecture/history-and-file-operations.md).
- **Open Folder** and **Save As** have a **Browse…** button for the system picker.
- **Find in Files** shows results by file and line; click one to open it there. **Replace All…** opens a review where you choose files and single changes. Accepted changes go into the editors unsaved; **Edit → Undo Last Multi-File Change** reverts them while nothing else was edited.
- If Sorite quits without saving (a crash, a power cut), unsaved changes are offered back the next time the folder opens. Recovery never overwrites a file; see [recovery](../architecture/lifecycle.md#unsaved-change-recovery).

## Tasks and terminal

These need a trusted folder.

- **Run → Tasks Panel**: pick a task and press **Start**. Output and errors have separate tabs; problems and failed tests open the file at the reported line; **Cancel** stops the whole process tree.
- **+ Command…** adds your own command: a program and its arguments, one per line, passed exactly as written (no shell). You can set a folder and environment variables; mark secrets so they are hidden.
- **Run → New Terminal** opens your shell in the folder. Ctrl+C and other Ctrl+letter keys go to the shell while it has focus.

See [tasks and terminal](../architecture/tasks.md) for the limits and safety rules.

## Configuration

Settings live in the user config directory (`~/.config/sorite` on Linux; override with `SORITE_CONFIG_DIR`):

| File | Purpose |
|---|---|
| `settings.toml` | Profile, theme, font size, disabled extensions, editor options, shortcuts, AI provider. |
| `recovery/` | Copies of unsaved changes, kept until saved or discarded (private). |
| `history/` | [Local history](../architecture/history-and-file-operations.md) copies, for folders where you turned it on (private). |
| `trust.toml` | Folders you trusted. |
| `profiles/*.toml` | Your own [profiles](../architecture/profiles.md). |
| `extensions/<name>/extension.toml` | Your [extensions](../architecture/extensions.md). |

```toml
# settings.toml
profile = "generic"
theme = "sorite.solarized/dark"
font_size = 14.0
disabled_extensions = []
enabled_extensions = []     # bundled extensions that are off by default, turned on

[editor]
auto_indent = true          # indent after an opener on Enter
auto_close_brackets = true  # pair (), [], {} and ""
auto_completion = true      # suggestions while typing (Ctrl+Space always works)
completion_delay_ms = 150   # pause before automatic suggestions (max 2000)
indent_guides = true        # single-colour indentation guides
# rainbow_brackets is deprecated: enable the Rainbow Brackets extension
# (see guides/editor-appearance). An old `true` enables it once; never written.

[history]                   # local history, for folders where it is on
max_age_days = 30
max_entries_per_file = 50
max_file_kib = 2048
max_total_mib = 256
exclude = ["*.log"]         # never copied (secrets are never copied anyway)

[prediction]
enabled = true              # predict the next steps while paused
languages = { python = false }  # per-language override

# Optional base keymap; your [keybindings] still win.
keymap = "sorite.keymap-intellij/intellij"

[keybindings]
"search.findInFiles" = "Ctrl+Alt+F"
"go.toLine" = ""            # remove the shortcut

# Optional: enables the AI menu (chat, contextual commands, edit proposals,
# inline suggestions). The key itself is read from the named environment
# variable and never stored here.
[ai]
base_url = "http://localhost:11434/v1"
model = "qwen2.5-coder"
# api_key_env = "OPENAI_API_KEY"
```

Nothing in the opened folder can change these settings. For OpenAI, Anthropic and local providers, model capabilities, prices, per-purpose routes and history, see [AI](../architecture/ai.md#providers-and-routing). How the chat panel, edit proposals and inline suggestions work, and what each sends, is in [Using AI in the editor](../architecture/ai.md#using-ai-in-the-editor).
