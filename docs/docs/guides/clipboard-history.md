---
title: Clipboard History
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Clipboard History

Paste something again that you copied before. This is the bundled extension **Clipboard History** (`sorite.clipboard-history`). It is off at first: switch it on in **Extensions**.

<ThemedImage
  alt="Paste from History: one pinned text and three others with the files they were copied from, a look at the chosen one, and a note that the last copy looks like a secret"
  sources={{
    light: useBaseUrl('/img/docs/guides/clipboard-history/list-light.png'),
    dark: useBaseUrl('/img/docs/guides/clipboard-history/list-dark.png'),
  }}
/>

## Paste from History

Press **Ctrl+Alt+V** (**Cmd+Option+V** on macOS), or choose **Paste from History…** in the menu of the editor. Write a part of the text to find it, choose with the arrow keys and press **Enter**. It is pasted like any other text, in one step for **Undo**. The clipboard of your system stays as it is.

| Key | Does |
|---|---|
| **Ctrl+D** (**Cmd+D**) | Pins the text, or unpins it. Pinned texts come first and are not pushed out by new ones |
| **Shift+Delete** | Removes the text from the list |

**Clear All**, or the command **Clear Clipboard History**, forgets every text, also the pinned ones.

## What is kept

Only what you copy or cut in an editor of Sorite. Sorite does not watch the clipboard of your system. Copies from other programs, the terminal and the other windows of Sorite are not listed.

The list is in memory only. It is gone when you close Sorite or switch the extension off, and it is never sent to an AI model. It holds up to 50 texts, 20 of them pinned, and 4 MiB in all. One text has up to 256 KiB. When the list is full, the oldest text that is not pinned goes.

These copies are left out, and the list says so:

- texts that look like a secret: private keys, known kinds of tokens, passwords in addresses, and values of names such as `password`;
- everything from files that usually hold secrets, such as `.env` or `*.pem`;
- everything from the files you name in the settings.

:::warning[Not every secret is found]

Sorite recognises common forms only. A password that is a plain word looks like any other text. Remove it from the list, or leave its file out.

:::

## Settings

| Setting | Does |
|---|---|
| **Hide the texts** | Shows only the file and length of each text. The texts are there while you hold **Alt** |
| **Files that are left out** | Names or paths, such as `*.sqlite` or `docs/internal` |
