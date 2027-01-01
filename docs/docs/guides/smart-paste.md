---
title: Smart Paste
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Smart Paste

Paste a text the way its place needs it: with the indentation there, escaped for a string, or turned into the format of the file. This is the bundled extension **Smart Paste** (`sorite.smart-paste`). It is off at first: switch it on in **Extensions**.

An ordinary paste stays as it is.

## Paste Special

Choose **Paste Special…** in the menu of the editor or in the command palette, or press **Ctrl+Shift+V** (**Cmd+Shift+V** on macOS). Choose a way with the arrow keys, see below it what you will get, and press **Enter**. **Escape** pastes nothing.

<ThemedImage
  alt="Paste Special in a YAML file: JSON from the clipboard is shown as YAML with the indentation of the caret, with a note that its comments are left out"
  sources={{
    light: useBaseUrl('/img/docs/guides/smart-paste/data-light.png'),
    dark: useBaseUrl('/img/docs/guides/smart-paste/data-dark.png'),
  }}
/>

Only the ways that fit the place and change something are listed:

| Way | Where | Does |
|---|---|---|
| Escaped for This String | In a string of Rust, Python, JavaScript, TypeScript, Java, C#, C++ or JSON | Writes quotes, backslashes and line breaks the way that string needs them |
| As a New String | Elsewhere in those languages | Writes the text as a string with its quotes |
| With the Indentation Here | Text of several lines | Moves the block to the indentation of the caret, in the steps that the file uses |
| As JSON, As YAML, As TOML | In a file of that format, when the text is one of the other two | Converts it, and says what is lost |
| Escaped for Markup | HTML, XML, Vue and Svelte | Writes `<`, `>`, `&` and quotes as entities |
| As It Is | Always | An ordinary paste |

With several carets, each gets the text as its own place needs it. One **Undo** takes all of them back.

<ThemedImage
  alt="Paste Special in a Python string: an SQL statement of three lines is shown with its quotes and line breaks escaped"
  sources={{
    light: useBaseUrl('/img/docs/guides/smart-paste/string-light.png'),
    dark: useBaseUrl('/img/docs/guides/smart-paste/string-dark.png'),
  }}
/>

Before a way for strings is offered, Sorite reads the string again with the text in it. It is offered only when the program gets what it had before plus exactly your text. Where a string cannot hold the text, such as a raw string and a quote, the dialog says so.

## Indentation

The shape of the block stays. Tabs become spaces, or the other way around, when the file uses the other kind.

A block is often copied without the blanks of its first line. Sorite then tells from a closing bracket at its end how deep it stood. Without one, as in Python, the block stays in the shape it has.

## Setting

| Setting | At first | Does |
|---|---|---|
| Adapt the indentation of every paste | Off | An ordinary paste of several lines at the beginning of a line takes the indentation of that place. After other text and in strings nothing changes |

## Limits

- When an ordinary paste has as many lines as there are carets, each caret gets one line, as before. The setting does not change that.
- The text can have 1 MiB, and there can be 200 carets. A larger text can only be pasted as it is.
- Data that is converted can have as much as [Data Tools](./data-tools.md) take.
- The clipboard is read only when you paste. The text stays in memory until you choose or press **Escape**, and is never saved, logged or sent.
