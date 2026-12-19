---
title: Indexing and Power Save Mode
---

# Indexing and Power Save Mode

Sorite keeps indexes of your workspace (file names, and later symbols, projects and tests) so that searches and navigation answer at once, even right after you reopen a folder. Indexing runs in the background, follows your edits and file changes, and slows down on its own when you type, when the computer is busy or on battery. **Power Save Mode** pauses it entirely.

:::info
The first index you can turn on is the **text search index** (Settings, *Performance*, **Text search index**). It makes Find in Files read only the files that can match; see [Search](search-and-problems.md#faster-search-in-large-folders). It is off by default because it takes disk space about the size of your source or more. While no index is on, the indexing status item does not appear. Power Save Mode works today.
:::

## The text search index

With **Text search index** on, Sorite indexes the text of your files in the background:

- **Find in Files** reads only the files that can contain the text. A line under the result count says how many files the index ruled out.
- **Go to File** and the Files tab of Search Everywhere list files from the index once it is complete, instead of walking your folders. The first file row says *from the index*.

Results never change because of the index. A file that changed since it was indexed, an unsaved file, or a file the index has not reached yet is searched as usual. Turning the setting off frees the index's entries; turning it on again rebuilds it.

| | Value |
|---|---|
| Files indexed | Text files up to 2 MiB (UTF-8, no NUL in the first 8 KiB), the same files search reads |
| Disk space | Measured from 1.2 to 5.7 times the source size (on the largest entry measured, the entries themselves were about 60% of the source; the rest is space the storage engine keeps) |
| First build | About 9 s for 2,400 files and 35 s for 5,400 files on a 4-core machine, slower when you type or on battery |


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
| (nothing) | Indexes are up to date. | |
| **Indexing…** | Files are waiting to be indexed. Hover for how many and, when it is slower than usual, why. | Pauses indexing |
| **Indexing paused** | You paused it, Power Save Mode is on, or memory is critically low. | Resumes |
| **Index incomplete** | A limit was reached, so some files are not indexed. Hover for which limit and example files. | Pauses indexing |
| **Index not saved** | The index could not be written (another window holds it, or the disk is full). | |

A run that takes longer than a few seconds also shows its progress in the Notifications tool window. It never pops up over the editor.

**Pause or Resume Indexing** in the command palette does the same as clicking the item, for this session.

## How indexing adapts

Sorite picks how much work to do from what you and the computer are doing. It slows down at once and speeds up only after things stay calm for a while, so it does not flip back and forth.

| Situation | What indexing does |
|---|---|
| You are typing | Only the file you edit and the files on screen; everything else waits until you pause for about 2 seconds. |
| On battery, low memory, a hot computer, or a build, test run or debug session running | One worker, small batches. |
| Normal use | Up to half your cores (at most 4). |
| Nothing happening for 30 seconds | More workers and larger batches. |
| Power Save Mode, paused, or critically low memory | Nothing. |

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
- Power Save Mode lasts for the session; it is off again when Sorite restarts.
- Indexes live in your cache folder, never in the project. To rebuild them, see [Invalidate Caches](../getting-started/troubleshooting.md#indexes-look-wrong-or-out-of-date-invalidate-caches).
- How indexing works inside: [Indexing architecture](../architecture/indexing.md).
