---
title: Welcome and projects
---

# Welcome and projects

The welcome page opens projects you used before, makes new ones from templates and clones repositories.

## Open a project

- **Open Folder…** (**Ctrl+O**) or **Open Recent…**. A folder opens **untrusted**: you can read and edit everything, but no tool runs until you trust it.
- The welcome page lists recent projects with their languages. Each can be pinned, labelled (**Set Label…**), opened in a new window, revealed or removed; **Locate…** points a moved project at its new place. Removing only forgets the entry.
- **Add Folder to Workspace…** makes a multi-root workspace; **Open Workspace…** opens a saved one.

## What opens at startup

`startup.mode` in the settings decides what Sorite opens when it starts without a folder:

| Value | Opens |
|---|---|
| `welcome` (default) | the welcome page |
| `reopenLast` | the last project |
| `restoreSession` | the last project and its editor tabs |

A folder on the command line always wins. Running tasks, debug sessions and terminals are never restored. The splash screen (`startup.splash`) appears only when starting takes longer than a quarter of a second.

## New projects

**New Project…** offers these kinds of template:

- **File templates** write a small project (empty, Rust application or library, Python application, Node.js application).
- **Templates with questions**, such as a Maven or CMake project, ask for a version or a package first. They come with the extension [Project and File Templates](./file-templates.md).
- **Tool templates** run the ecosystem's own generator, such as `cargo new` or `dotnet new`. Sorite first shows exactly what will run (program, arguments, folder) and runs it only after you agree; Cargo runs offline and `dotnet new` without restore. Nothing is installed, built or trusted.

The new folder opens untrusted, like any other.

## Clone a repository

**Clone Repository…** plans a Git clone into a folder you pick and shows what will run, including your own Git configuration (credential helpers, SSH), before it starts.

## Move settings between machines

**Export Settings…** writes the settings that differ from the defaults and your key bindings to a TOML file; secrets and credential-like values are left out and listed. **Import Settings…** applies a file through the same checks as the settings dialog; approvals, download sources, extension enablement and AI sharing are never imported.

Detail: [Welcome, projects and context menus](../architecture/welcome-and-projects.md), [Startup and first launch](../architecture/startup-and-first-launch.md).
