---
title: Binary Explorer
description: See what makes a program or library large, by crate or namespace, function and section, and what grew since the build before.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Binary Explorer

**Binary Explorer** shows what a compiled program or library spends its bytes on, and what grew since the build before. It reads the file and never runs it.

<ThemedImage
  alt="Binary Explorer beside a Rust file. Under By crate or namespace it lists the crates of a release build, largest first, each with its size, its share and a bar."
  sources={{
    light: useBaseUrl('/img/docs/guides/binary-explorer/sizes-light.png'),
    dark: useBaseUrl('/img/docs/guides/binary-explorer/sizes-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Binary Explorer** and enable it. Then do one of these:

- In the **Project** window, open the menu of a program or library and choose **Explore Binary Size**.
- Run **Explore a Binary's Size** from the command palette (**Ctrl+Shift+P**) and choose a file in an open folder.

It reads ELF (Linux), PE and COFF (Windows) and Mach-O (macOS) files, whatever computer you are on.

## Read the sizes

- **By crate or namespace** lists the crates of Rust and the namespaces of C++, largest first. Open one to see its functions and data. **Without a name** is what no symbol covers.
- **Largest functions and data** lists them across the whole file.
- **Sections** is how the file is divided. Its parts add up to the size of the file. Debug information is here too, and is often the largest part of a development build.
- **About this file** has its format, the libraries it needs, its build id and its protections.

Type in **Filter by name** to find a function, crate or section. Press **Enter** on a function, or choose **Show Disassembly** in its menu, to see its instructions. With the [Hex Editor](./hex-editor.md) switched on, **Show Bytes** in the menu of a function, a piece of data or a section selects its bytes in the file. **Inspect Artifact** opens the whole file in the [artifact inspector](./artifacts.md).

All sizes are bytes in the file. A line above the list says where they come from:

| It says | What it means |
|---|---|
| Sizes are from the symbol table | The file records the size of each function |
| Sizes are estimates | Mach-O and Windows files record only where a function begins. Sorite counts up to the next one |
| The file has no symbol table | It was stripped. Only exported names are left, or none, and the sections |

Build without removing symbols for the best answer. In Cargo, that is a release profile without `strip`.

## See what grew

Build your program again. Binary Explorer notices it within a few seconds and offers **Read Again and Compare**. What changed then comes first, with the largest change at the top.

<ThemedImage
  alt="The same program after a crate was added. What changed, by crate or namespace has the new crate zones at the top with the number of bytes it added, and lists its table and functions."
  sources={{
    light: useBaseUrl('/img/docs/guides/binary-explorer/grew-light.png'),
    dark: useBaseUrl('/img/docs/guides/binary-explorer/grew-dark.png'),
  }}
/>

To compare with any other build, choose **Compare With…** and pick the older file. Keep a copy of a build before a change that you want to measure. Sorite never starts a build for a comparison.

Functions are matched by their names. Several with the same name count together, because the name does not say which is which.

## Limits

- The file must be in an open folder and at most 8 GiB. Disassembly works for files up to 64 MiB.
- WebAssembly, static libraries and macOS files for several processors are not read. Sorite says so.
- On Windows, names in a separate `.pdb` file are not read, so a program often has only its sections.
- Generic code counts for the crate that its name begins with, which is not always the one that asked for it.
- Texts and tables that the compiler numbers itself are together under **(constants without a name)**. Their numbers change with each build, so they are compared as one.
- C has no namespaces, so its functions are together under **(no crate or namespace)**.
