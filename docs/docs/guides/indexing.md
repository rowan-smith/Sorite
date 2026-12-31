---
title: Indexing and Power Save Mode
---

# Indexing and Power Save Mode

Sorite keeps indexes of your workspace (file names, symbols, and later projects and tests) so that searches and navigation answer at once, even right after you reopen a folder. Indexing runs in the background, follows your edits and file changes, and slows down on its own when you type, when the computer is busy or on battery. **Power Save Mode** pauses it entirely.

:::info
Both indexes are on by default. The **symbol index** lets Search Everywhere find symbols before any language server starts ([below](#the-symbol-index)). The **text search index** makes Find in Files read only the files that can match ([below](#the-text-search-index)). It takes 1.1 to 1.6 times the size of your source on disk, so you can turn it off for everything or for one workspace. With both off, indexing does not run and its status item does not appear.
:::

## The symbol index

With **Symbol index** on (the default), Sorite reads what each source file declares (types, functions, methods, fields, constants) from its syntax, in the background, and keeps it in the index:

- **Symbols** and **Classes** in Search Everywhere answer from it at once, before a language server starts and in folders you have not trusted. Its rows are labelled *approximate (from syntax)*; see [Search Everywhere](toolbar.md#symbols-before-a-language-server-starts).
- Languages: Rust, C#, Python, Java, JavaScript, TypeScript, C and C++. Files up to 1 MiB.
- Turn it off under Settings, *Performance*, **Symbol index**; symbol search then waits for language servers.

| | Value |
|---|---|
| Disk space | About 0.25 KiB per declaration: 9.5 MiB for 40,000 declarations of Rust |
| First build | About 2.4 s for 1,400 Rust files, 5 s for 2,400 files of mixed languages (in the background) |

## The text search index

With **Text search index** on (the default), Sorite indexes the text of your files in the background:

- **Find in Files** reads only the files that can contain the text. A line under the result count says how many files the index ruled out.
- **Go to File** and the Files tab of Search Everywhere list files from the index once it is complete, instead of walking your folders. The first file row says *from the index*.

Results never change because of the index. A file that changed since it was indexed, an unsaved file, or a file the index has not reached yet is searched as usual.

It respects what search respects: excluded and ignored folders are left out, nothing from your workspace runs, and files made to hold secrets, such as `.env` and keys, are never taken into the index. What AI features may see does not change.

| | Value |
|---|---|
| Files indexed | Text files up to 2 MiB (UTF-8, no NUL in the first 8 KiB), the same files search reads |
| Disk space | Measured from 1.1 to 1.6 times the source size in projects of 1,700 to 5,400 files, more in very small ones. While it is first built, the file can grow to twice the source; the unused part is given back when you open the folder the next time, or at once with **Give Back Unused Space** |
| First build | About 10 s for 2,300 files and 15 s for 5,400 files on a 4-core machine, slower when you type or on battery |
| Size limit | At 2 GiB, further files are only noted, and each search reads them |

### Turn it off, or get space back {#index-space}

Open Settings, *Performance*.

![Settings, Performance: the switches for the text search index, everywhere and in this workspace, and below them what the indexes take on disk, with the buttons to give unused space back and to remove the text indexes of other workspaces.](/img/docs/guides/settings/index-space-dark.png)

| You want | Do this |
|---|---|
| No text index in this workspace | Clear **Text search index in this workspace** and choose **Apply**. Its data is removed and the space given back; the symbol index stays |
| No text index anywhere | Clear **Text search index** and choose **Apply**. This workspace's data goes at once, that of another when you open it. **Remove Other Workspaces' Text Indexes** does it now |
| Only the unused space | **Give Back Unused Space**. Every index stays |
| Everything gone and built again | [Invalidate Caches](../getting-started/troubleshooting.md#indexes-look-wrong-or-out-of-date-invalidate-caches) |

Your choice is kept in your own settings, never in the workspace. The index of a folder that you have not opened for 60 days is deleted.

### When the disk is full {#disk-full}

- With less than 1 GiB left, indexing waits until there is more (Linux and macOS). Searches read the files.
- When a write finds no room, Sorite removes this workspace's text index, tells you, and goes on without it. The next session builds it again.
- Editing, saving and searching do not depend on any index.


## Power Save Mode

Turn it on when you want Sorite to use as little CPU and battery as possible.

1. Open the application menu (the **☰** button at the left of the toolbar, or the menu bar on macOS).
2. Choose **Power Save Mode**. A check mark shows it is on, and **Power Save** appears at the right of the status bar.
3. To turn it off, choose the menu entry again, or click **Power Save** in the status bar.

![Power Save Mode on: checked in the application menu and shown in the status bar.](/img/docs/guides/indexing/power-save-dark.png)

While it is on, background indexing stops; nothing already indexed is lost, and indexing continues where it stopped when you turn it off. Editing, language servers, builds and debugging are not affected. You can also run **Power Save Mode** from the command palette (**Ctrl+Shift+P**, **⌘⇧P** on macOS).

## What the status bar shows

The indexing item stays hidden while there is nothing to say.

| Status bar | Meaning | Click |
|---|---|---|
| (nothing) | Indexes are up to date, or a short run (under 3 seconds, such as opening a small folder) is in progress. | |
| **Indexing…** | A run has lasted more than 3 seconds and files are waiting to be indexed. Hover for how many and, when it is slower than usual, why. | Pauses indexing |
| **Indexing paused** | You paused it, Power Save Mode is on, memory is critically low, or the disk is almost full. | Resumes |
| **Index incomplete** | A limit was reached, so some files are not indexed. Hover for which limit and example files. | Pauses indexing |
| **Index not saved** | The index could not be written (another window holds it, or the disk is full). | |

A run that takes longer than 3 seconds also shows its progress in the Notifications tool window. It never pops up over the editor.

**Pause or Resume Indexing** in the command palette does the same as clicking the item, for this session.

## How indexing adapts

Sorite picks how much work to do from what you and the computer are doing. It slows down at once and speeds up only after things stay calm for a while, so it does not flip back and forth.

| Situation | What indexing does |
|---|---|
| You are typing | Only the file you edit and the files on screen; everything else waits until you pause for about 2 seconds. |
| On battery, low memory, a hot computer, or a build, test run or debug session running | One worker, small batches. |
| Normal use | Up to half your cores (at most 4). |
| Nothing happening for 30 seconds | More workers and larger batches. |
| Power Save Mode, paused, critically low memory, or less than 1 GiB left on the disk | Nothing. |

Slower never means skipped: every file is still indexed, and the status bar tooltip says when and why it is slower. The file you work in is always indexed first.

## Limits

| Limit | Value |
|---|---|
| Files per folder you open | 500,000 |
| Folder depth | 64 |
| Entries in one folder | 20,000 |
| File size | set by each index |

When a limit is reached, the status bar shows **Index incomplete** with examples; nothing is cut silently. Symbolic links are not followed, excluded folders are skipped, and indexing never runs code from your workspace.

## Platforms and known limits

- Battery and memory pressure are read on Linux. On Windows and macOS they are not read yet, so indexing does not slow down for them there; typing, Power Save Mode and running builds work on every platform. Thermal pressure is not read anywhere yet.
- The room left on the disk is not read on Windows. Indexing notices there only when a write fails.
- Power Save Mode lasts for the session; it is off again when Sorite restarts.
- Indexes live in your cache folder, never in the project. To rebuild them, see [Invalidate Caches](../getting-started/troubleshooting.md#indexes-look-wrong-or-out-of-date-invalidate-caches).
- How indexing works inside: [Indexing architecture](../architecture/indexing.md).
