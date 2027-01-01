---
title: TODO Explorer
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# TODO Explorer

`TODO`, `FIXME` and `HACK` in a comment are marked in the editor, and the **TODO Explorer** window lists those of the whole folder. It is on from the start; it is the bundled extension that was called TODO Highlights.

<ThemedImage
  alt="The TODO Explorer under an editor: markers of four files, grouped by file"
  sources={{
    light: useBaseUrl('/img/docs/guides/todo-explorer/window-light.png'),
    dark: useBaseUrl('/img/docs/guides/todo-explorer/window-dark.png'),
  }}
/>

## What counts

Only comments count. `"TODO"` in quotes, or a variable named `TODO`, is not marked. Sorite reads comments in quotes, templates and directives properly for the languages of Rainbow Brackets, and by the language's comment marks for others, such as YAML, HTML and TOML.

A name in brackets belongs to the marker: `TODO(sam)`.

In a file whose language has no comments, such as plain text, a word counts wherever it stands. It is marked more weakly, and the list calls it **a guess**.

## The window

Run **Show TODO Explorer** from the command palette, or open it from the **View** menu. Nothing is read before you do.

- **Filter** by word, text, name or file. Several words must all match.
- Group **By File**, **By Project** or **By Word**.
- **Comments only** leaves out the guesses.
- Click a marker, or press `Enter` on it, to go there. The arrow keys move, fold and unfold.

While the window is shown, the list follows your unsaved edits and files that change in folders you have open. Other folders are read again when you come back to Sorite from another program, or with **Read All Files Again**. It skips what Find in Files skips: ignored folders, and files over 2 MiB. It shows up to 5,000 markers and says so when there are more.

## Change or remove a marker

Open a marker's menu with a right click or `Shift+F10`.

<ThemedImage
  alt="The menu of a marker: open it, change its word, remove its comment"
  sources={{
    light: useBaseUrl('/img/docs/guides/todo-explorer/menu-light.png'),
    dark: useBaseUrl('/img/docs/guides/todo-explorer/menu-dark.png'),
  }}
/>

- **Change to …** puts another of your words in its place.
- **Remove Comment** takes the comment away, and its line when nothing else is on it. It is not offered where a comment continues on other lines.

Both show the change for review first. If the file no longer says what the list shows, nothing is changed. In an open file you can undo it.

**Insert TODO Comment** in the command palette writes a marker at the caret as the file's language writes comments: `// TODO:` in Rust, `# TODO:` in Python, `<!-- TODO: -->` in HTML.

## Settings

Open **Settings**, **Extensions**, **TODO Explorer**.

| Setting | At first | What it does |
|---|---|---|
| Urgent words | `FIXME` | Marked in the error colour |
| Words | `TODO, HACK` | Marked in the warning colour |
| Notes | none | Marked quietly; for words such as `NOTE` |
| Ignore case | off | `todo` counts as well |
| Mark words outside comments | off | Also marks code and text in quotes, as a guess |

A word is made of letters, digits, `-` and `_`. Each setting holds up to 32 words.

## Limits

- Text that goes on in the next line of a comment is not part of the marker, and removing a `//` comment removes one line.
- In a language that is known by its comment marks alone, a comment mark in a text over several lines counts as a comment.
- Sorite creates no tasks or issues from markers.
