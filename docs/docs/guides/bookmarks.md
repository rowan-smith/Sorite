---
title: Bookmarks
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Bookmarks

Mark lines that you want to come back to, and give them names, groups, numbers and notes. This is the bundled extension **Bookmarks Plus** (`sorite.bookmarks-plus`). It is off at first. Turn it on in **Extensions**.

<ThemedImage
  alt="The Bookmarks window under an editor: bookmarks in groups, the name, group, number and note of one beside them, and marks left of the marked lines"
  sources={{
    light: useBaseUrl('/img/docs/guides/bookmarks/window-light.png'),
    dark: useBaseUrl('/img/docs/guides/bookmarks/window-dark.png'),
  }}
/>

## Mark a line

Put the caret on a line and press `Ctrl+Alt+K` (**Toggle Bookmark**). The same key takes the mark off. The line has a ribbon on its left, or its number if you give it one. A breakpoint on the same line stays where it is, with the bookmark beside it.

**Name Bookmark** in the command palette marks the line, if it is not marked, and lets you write its name at once.

A bookmark belongs to a saved file and to the folder you have open.

## Go to a bookmark

| Command | Goes to |
|---|---|
| **Go to Next Bookmark** (`Ctrl+Alt+N`) | The next one in the file, then those of other files, round and round |
| **Go to Previous Bookmark** (`Ctrl+Alt+P`) | The one before |
| **Go to Bookmark 0** to **9** | The one with that number |

The ten **Go to Bookmark** commands have no keys at first. Give them some in **Keyboard Shortcuts**.

## The window

Run **Show Bookmarks**, or open it from the **View** menu.

- **Filter** by name, group, note, text or file. Several words must all match.
- Group **By Group** or **By File**.
- Click a bookmark, or press `Enter` on it, to go there. The arrow keys move, fold and unfold.
- Write the name, group, number and note of the chosen bookmark beside the list. They are kept when you leave a field. Only one bookmark has a number: giving it to another takes it from the first.
- The menu of a bookmark opens, names or removes it. The menu of a group removes its bookmarks.

## When the file changes

A bookmark stays with its line while you edit, also when you undo, and when you rename or move the file in Sorite.

If a file changed while it was closed, Sorite looks for the line by what it said. When that is not there any more, or several lines say the same and none of them is where the bookmark was, the bookmark says **line not found**. Choosing it opens the file and tells you what the line said. Sorite does not guess another line.

## Share bookmarks

**Export Bookmarks to New File** writes them as text in a new file, which you can save and send. When a group is chosen in the window, only its bookmarks are written. The text has the lines' own words, your names, groups and notes, and paths inside the folder. It has no numbers.

To take in such a list, open it and run **Import Bookmarks from Open File**. Bookmarks on lines that you have marked already stay as they are. If one entry is wrong, nothing is added, and Sorite says which entry it is.

## Where they are kept

In `bookmarks.toml` in Sorite's configuration folder, for each workspace, not in your project. A workspace can have 2,000. Turning the extension off hides them and keeps them.
