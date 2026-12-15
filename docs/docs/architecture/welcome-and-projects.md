---
title: Welcome, projects and context menus
description: How Sorite remembers recent projects, decides what opens at startup, makes new projects from templates or a clone, builds context menus and status bar actions from the command registry, and moves settings between machines without secrets.
---

# Welcome, projects and context menus

The welcome page is the editor workspace with no folder open. From it you can make a new project, clone one, open a folder or saved workspace, or reopen a recent project. None of this starts a language server, a build tool or an indexer ([ADR 0090](../adr/0090-welcome-recent-projects-templates.md), Phase 3 035).

The core owns the facts and the rules; the native frontend draws them on the unified shell. The WebView is frozen and gets none of these screens.

## Recent projects

Every folder or saved workspace file you open is remembered in `<config>/recent-projects.toml`, shared by every window:

- **One entry per place.** Entries are keyed by the canonical path (symbolic links resolved; letter case folded on Windows and macOS), so a folder reached two ways is one entry.
- **What is kept.** Name, an optional label, pin, the languages seen, when it was last opened, and the editor tabs to restore. At most 50 entries; pinned ones are never dropped for space.
- **Missing and moved.** Listing checks only whether each path still exists. A missing project is shown as missing and can be pointed at its new place; tabs inside it move with it.
- **Removing is only forgetting.** Remove and clear (which keeps pinned entries) change the list, never a project.

```mermaid
sequenceDiagram
    participant A as Window A
    participant F as recent-projects.toml
    participant B as Window B
    A->>F: lock, read, add "alpha", write, unlock
    B->>F: lock, read (sees alpha), add "beta", write, unlock
    A->>F: reload: alpha and beta
```

Each change takes a short lock, re-reads the file, applies itself and writes atomically, so two windows merge rather than overwrite each other. The lock file holds its holder's token. A lock left by a crashed window is taken over after 10 seconds: it is moved aside under a name only the taker uses and checked there, and a fresh lock moved by mistake is put back with a hard link, which never replaces a file. A holder checks its token again just before writing and releases only its own lock, so a window paused past 10 seconds writes nothing and the window that took over keeps its change. Window layouts in `workbench.toml` are still last-writer-wins (a known limitation). The file carries a version: the old `recent` list of `workbench.toml` is imported once; a file from a newer Sorite is shown but never rewritten; a damaged file is renamed to `recent-projects.toml.damaged` and the list starts again, with a notice.

## What opens at startup

`startup.mode` decides when Sorite starts without a folder named on the command line:

| Mode | Opens |
| --- | --- |
| `welcome` (default) | The welcome page |
| `reopenLast` | The most recently opened project |
| `restoreSession` | That project and its editor tabs |

A folder on the command line always wins. If the last project is gone, the welcome page opens and says why. Only editor tabs whose files still exist are restored. Running tasks, debug sessions, terminals and agents are never restored.

## New projects from templates

Templates come from providers registered through the `sorite.project.templates` 1.0 contract. The built-ins are an empty project, a Rust application and library, a Python application and a Node.js application, each provided by its ecosystem crate as plain data.

:::info Templates only describe files
A provider returns a list of files with relative paths; it never writes, runs a tool or downloads. Templates that need a tool (`cargo new`, `dotnet new`) would run code, so they are not in this contract.
:::

Making a project checks the name (a letter, then letters, digits, `-` and `_`) and every path (relative, inside the new folder on every platform, no reserved Windows names, no duplicates in any letter case, bounded counts and sizes). Files are written into a hidden folder beside the target, which is renamed into place at the end. The target must not exist, so nothing is overwritten or merged. The new folder opens untrusted like any other.

## Cloning into a folder you pick

`vcs_new_project_offers` lists each version control provider's folder operations that name a new folder (Git's clone) for a folder you picked, which need not be open. Only an operation that creates a new folder directly inside the picked folder can be planned there. The plan is reviewed as usual.

No folder trust decides this run, because the repository does not exist yet and none of its code can run; what may run is your own Git configuration (credential helpers, SSH), which the plan lists. The caller rules still apply, so an agent or extension cannot clone for you.

## Context menus and status bar actions

Every context menu is built from the command registry:

- Commands name the menus they appear in (`EditorContext`, `ExplorerContext`, `TabContext`, `RecentProjectContext`) and a group (`open`, `clipboard`, `edit`, `navigate`, `refactor`, `format`, `run`, `vcs`, `ai`, `file`, `path`, `close`, `tabs`, `project`, `other`). A frontend draws a separator or submenu between groups.
- `Ide::context_menu` judges each entry's availability on the core's own facts (folder open, trust, active editor) plus what the frontend reports (selection, Explorer item), exactly as running the command does. Choosing an entry, the palette, a toolbar button or a key runs the same command through one dispatch path.
- Status bar items run registered commands when clicked: trust, branch, line and column, language, language service, indentation, line endings, activity and AI. Encoding is shown only: Sorite does not convert encodings.

## Moving settings between machines

`export_settings` writes the editable settings that differ from their defaults, the map settings and your key bindings as TOML. Settings marked secret, values that look like credentials and addresses with a user name or password are left out and listed at the top of the file.

`import_settings` sets each value through the same validated setter the settings dialog uses. Approvals, download sources, extension enablement and AI sharing are never imported; unknown keys and values that do not validate are skipped and listed.

## Limitations

- The native welcome page, recent-projects menu, context menus and status bar actions are built by the native frontend work; the core API is ready for them.
- Templates are files only; tool-based templates are not offered.
- Window placement, panel sizes and rails stay in `workbench.toml`; they are not yet shared safely between windows.
- Changing a document's encoding is not supported.
