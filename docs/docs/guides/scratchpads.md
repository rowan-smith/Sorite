---
title: Scratchpads
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Scratchpads

Keep notes, queries, requests and pieces of code beside your project without adding them to it. This is the bundled extension **Scratchpad** (`sorite.scratchpad`). It is off at first: switch it on in **Extensions**.

<ThemedImage
  alt="A query in a scratch, and below it the Scratchpads window: scratches of this folder and of every folder, each with its age and first line"
  sources={{
    light: useBaseUrl('/img/docs/guides/scratchpads/window-light.png'),
    dark: useBaseUrl('/img/docs/guides/scratchpads/window-dark.png'),
  }}
/>

## Make a scratch

Press **Ctrl+Alt+Shift+N** (**Cmd+Option+Shift+N** on macOS), or run **New Scratch…**. Choose where it belongs, then a language, and write. **New Scratch from Selection** in the menu of the editor puts the selected text into a scratch of the same language.

<ThemedImage
  alt="New Scratch: a choice between This Folder, Every Folder and Not Kept, and a list of languages to filter"
  sources={{
    light: useBaseUrl('/img/docs/guides/scratchpads/new-light.png'),
    dark: useBaseUrl('/img/docs/guides/scratchpads/new-dark.png'),
  }}
/>

| Where | Means |
|---|---|
| **This Folder** | Goes with the folder you have open. Its first folder, if there are several |
| **Every Folder** | Listed first whatever folder is open |
| **Not Kept** | A new tab without a file. It is not listed, and its text is gone once you close it. While it has unsaved changes, Sorite keeps a copy for [recovery](./editor.md) as for every text |

A scratch saves itself a second after you stop writing, and when you close its tab or Sorite. It is saved as you wrote it: blanks at the ends of lines stay.

## Work in a scratch

A scratch is an ordinary tab. It has the colours of its language, search, several carets, undo and **Save As**, which makes a file of your project from it.

- In a `.http` scratch you send requests as in [any request file](./http-client.md), with the environments of your folder.
- SQL and code are not run from a scratch. Save it to your project for that.
- No language server looks at a scratch. There are no problems, and no completion that needs one.

## The window

Run **Show Scratchpads**.

- **Filter** by name or text. The row shows the line that was found. Of a long scratch, the first 64 KiB are looked at.
- Click a scratch, or press **Enter** on it, to open it.
- Its menu opens, renames, pins or deletes it. Pinned ones come first. With another extension in its name, such as `.json`, it becomes that language.
- The scratches of other folders are folded at first.

If you made scratches in another window of Sorite, use the button for looking again. When two windows change the same scratch, Sorite does not write over the other text. It asks you, as for any file that changed elsewhere.

## Delete and bring back

A deleted scratch goes to **Deleted** in the window. Its menu brings it back or deletes it for good. After 14 days it is removed the next time the window is shown.

## Where they are kept

Scratches are files in the folder `scratchpads` beside your [settings](./settings.md), on this computer only. On Linux and macOS only your account can read them. They are not encrypted, so a password does not belong in one.

They are not part of your project. Version control, project search and the index do not see them, and Sorite does not send them to an AI model. That changes only if you open a folder that holds your Sorite settings, such as your home folder: then they are files of that folder.

When you switch the extension off, your scratches stay where they are. An open one stays open and is then saved by you, like any other file.
