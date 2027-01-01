---
title: Project tool window
---

# Project tool window

The **Project** tool window is the first entry on the left bar of the native workbench. It shows the open folders in three views; the buttons at the top of the tool window switch between them.

| View | What it shows |
|---|---|
| **Project** (the default) | The projects Sorite's language support found in each folder: a Rust package or workspace, a .NET project or solution, a Maven or Gradle build, a JavaScript or TypeScript package, a CMake, Meson or Make build, a Python project. Each project lists its **Targets** (packages, libraries, binaries, tests, examples), what each target references, and then the project's files. |
| **All Files** | Every file and folder of every open folder, as on disk. |
| **Open Files** | The files open in the editor, grouped by the project that contains them, or else by folder. Files that are not saved yet are in their own group. |

The view you choose, and whether Follow Active File is on, are kept for each workspace and come back when you open it again.

## Toolbar and menu

- **Follow Active File** (the target button) selects the file of the active editor in the tree, opening only the folders above it. Keyboard focus stays in the editor. It is on by default; its button shows when it is on.
- **Reveal Active File** does the same once, even with following off, and moves keyboard focus to the file's row.
- **Collapse All** closes every folder, project and group.
- The **…** menu has every toolbar command, plus **New File…**, **New Folder…** and **Close Side Bar**. When the tool window is too narrow for the whole toolbar, the menu still has everything.

## Rows

- In every view, **Enter** opens a file or expands a row, the arrow keys move and expand or collapse, **Home** and **End** jump to the ends, and **Shift+F10** opens the row's menu.
- A file's menu has the usual file operations (new, rename, duplicate, move, copy, delete, copy path). A project's menu creates files in its folder, copies its path, or shows its folder in All Files.
- In Open Files, each row has the tab's menu (**Pin**, **Split Right**, **Close**) and a close button. Rows show when a file has unsaved changes and when it is pinned.

## Breadcrumbs

The row under the editor tabs names where the active file is, from its folder down; a folder that is a project has the project icon. Click a place to show it in the Project tool window.

## What the project view can and cannot know

The project view is built from what each language's project support reads **without building or running anything** (for example `Cargo.toml`, a `.csproj`, a `pom.xml`, `package.json` or `CMakeLists.txt`). Until Sorite's full project model arrives, it shows what that support reports and no more:

- Depth differs by ecosystem. Some report packages and their references; some report targets without references; facts that need a build to be known (for example a conditional property) are listed as *not known without building* rather than guessed.
- Dependencies from package registries (crates, NuGet, Maven, npm packages) are not listed yet.
- A folder no project support describes says so, and the view shows its files.
- Each file is listed once, with the nearest project. A project inside another project has its own row at the top level, and its folder is not repeated among the outer project's files. When two projects share a folder, the first lists the files and the second says so. **All Files** shows the folders as they are.
- Projects are found once a folder opens and again when the folders change; a large folder can hit the discovery limits, and the view then says some projects may be missing.
