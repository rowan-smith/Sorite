---
title: Gitignore Generator
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Gitignore Generator

Write a `.gitignore` for what your project uses, and see which files its rules hide before you add them. This is the bundled extension **Gitignore Generator** (`sorite.gitignore`). It is off at first: switch it on in **Extensions**.

<ThemedImage
  alt="Generate .gitignore: templates chosen for the projects in the folder, the number of rules that are added, a file that they would hide, and one that stays in the repository"
  sources={{
    light: useBaseUrl('/img/docs/guides/gitignore/generate-light.png'),
    dark: useBaseUrl('/img/docs/guides/gitignore/generate-dark.png'),
  }}
/>

## Generate .gitignore

Run the command **Generate .gitignore…**. Sorite looks at the names of your files and chooses the templates that they ask for, such as Rust for a `Cargo.toml`. Add or remove templates as you like. Hold the pointer over one to see its rules and the document they come from.

When folders below have projects of their own, choose above the list which folder's `.gitignore` you mean. The suggestions are then for the files in that folder.

Below the list you see:

- how many rules are added, and which ones your file has already;
- rules that are left out, because your file says the opposite. Yours stay as they are;
- the files that Git shows now and that the new rules hide. A rule such as `bin/` also hides a folder with scripts;
- files that a rule matches but that are in the repository already. Git keeps following them.

**Review Change…** shows the change. Once you apply it, it is an edit in the editor: **Undo** takes it back, and nothing is written until you save.

Sorite adds to the end of your file. Your comments, their order and the line ends stay. A rule counts as there only when it is written the same way: `/target` and `target/` hide different things.

Sorite never removes a file from the repository, deletes one or stages the change.

:::warning[Ignoring does not remove a secret]

A file that was committed once stays in the history. The template **Local environment files** keeps `.env` out of the next commit only. Change a password that was committed.

:::

## Test Ignore Rules

**Test Ignore Rules…** says for each path whether it is ignored, and which rule of which file decides. Write one path a line. The paths need not exist; end the path of a folder with `/`.

<ThemedImage
  alt="Test Ignore Rules: five paths, and for each whether it is ignored, tracked or neither, with the rule and its line"
  sources={{
    light: useBaseUrl('/img/docs/guides/gitignore/test-light.png'),
    dark: useBaseUrl('/img/docs/guides/gitignore/test-dark.png'),
  }}
/>

All of Git's sources count: the `.gitignore` files from the path up to the repository, `.git/info/exclude` and your own global file. A `.gitignore` that is open counts as it is in the editor, saved or not, so you can try a rule out.

For a file in the Project window, the menu has the same answer under **Why Is This Ignored?**. See [Version control](./version-control.md#ignored-files-submodules-and-worktrees).

## Limits

- The list of hidden files has only files that Sorite lists. Folders that Sorite leaves out of searches, such as `node_modules`, are not in it.
- Outside a Git repository, or with the extension **Git** switched off, Sorite adds rules but cannot say what they hide.
- There are no templates for `.dockerignore`, `.gitattributes` or `.editorconfig`. Their rules work differently.
- The templates come with Sorite. They are not fetched from the internet.
