---
title: Generated code
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Generated code

Some of the code that runs in your program is in none of your files: a build script, a source generator, an annotation processor or a macro wrote it. Sorite shows that code, says who wrote it and from what, and leads from a generated line to yours and back. This is the bundled extension **Generated Code Explorer** (`sorite.generated-code`). It is off at first: switch it on in **Extensions**.

## Find the files

Run **Show Generated Code** from the Command Palette, or open the **Generated Code** window and choose **Look for Files**. Sorite looks in the build folders of the projects that are open. Nothing is run or built for that, and it happens only when you ask.

| Written by | Found in | Known about it |
|---|---|---|
| Cargo build scripts | `target/*/build/*/out`, the newest run of each script | The package, and the files that the script said it depends on |
| .NET source generators | `obj/**/generated` | The generator's name, and for Razor the page with its checksum |
| MSBuild | `obj` | That MSBuild wrote it |
| Java annotation processors | `target/generated-sources`, `build/generated` | The processor and version, when the file has a `@Generated` note |
| Bison, protoc and others | The same folders | What the first lines of the file say |

<ThemedImage
  alt="The Generated Code window with four files of four generators. prices.rs of the build script of shop is chosen. Its details say that it is out of date, because prices.txt changed"
  sources={{
    light: useBaseUrl('/img/docs/guides/generated-code/files-light.png'),
    dark: useBaseUrl('/img/docs/guides/generated-code/files-dark.png'),
  }}
/>

Choose a file to see what it was made from. Press **Enter** or double-click to open it.

**Out of date** means that a file it was made from changed after it was written. Build again to bring it up to date, then choose **Look Again**. Sorite compares checksums where the generator recorded one, and times otherwise. Many generators do not write down what they read. Then the state is **Not known**, and the window says why.

While a file is in this list it cannot be edited here, and a bar above it says so: the next build would undo your change.

### .NET source generators

The .NET compiler keeps what its source generators make in memory. **Build and Keep .NET Sources** runs your build task and asks the compiler to write it into `obj`. It builds everything again, because the compiler does not run for a project that is up to date. The folder has to be trusted, as for every build. The saved task is not changed.

## Go from a generated line to yours

Some generators record which line each of theirs came from, with `#line`. Put the caret on a line and run one of these:

| Command | Goes to |
|---|---|
| **Go to Origin of Generated Line** | The line of your file that this one came from |
| **Go to Code Generated from Line** | The generated line that came from this one. With several, choose one |

Razor, Bison, Flex and the C and C++ preprocessor record this. Rust build scripts and Java annotation processors do not. A line that the generator wrote itself came from nowhere, and Sorite says so.

<ThemedImage
  alt="A file generated from a Razor page, with the caret on a line of the generator. A message says that this line was written by the generator itself"
  sources={{
    light: useBaseUrl('/img/docs/guides/generated-code/origin-light.png'),
    dark: useBaseUrl('/img/docs/guides/generated-code/origin-dark.png'),
  }}
/>

## Expand a macro

Put the caret on the name of a Rust macro call and run **Show Macro Expansion**. The language server, rust-analyzer, expands it, with all macros that are called inside it. The result opens in a tab beside your file. It is made from the text as it is in the editor now, so it can be a change ahead of your last build.

<ThemedImage
  alt="A tab with the expansion of a prices macro: two functions, tea and coffee, that were written by the macro"
  sources={{
    light: useBaseUrl('/img/docs/guides/generated-code/expansion-light.png'),
    dark: useBaseUrl('/img/docs/guides/generated-code/expansion-dark.png'),
  }}
/>

An expansion is cut at 256 KiB. rust-analyzer does not say which line of it came from where.

## See C and C++ after the preprocessor

In a C or C++ file, run **Show Preprocessed Source**. Clang or GCC runs with `-E`, and the result opens in a tab. What came from system headers is one comment for each header, so that your own code is easy to find. Each line leads to the line that it came from.

<ThemedImage
  alt="A tab with main.c after the preprocessor. The system headers are folded, and the macro TOTAL is replaced by its text"
  sources={{
    light: useBaseUrl('/img/docs/guides/generated-code/preprocessed-light.png'),
    dark: useBaseUrl('/img/docs/guides/generated-code/preprocessed-dark.png'),
  }}
/>

The compiler gets no flags of your project here. If your code needs include folders or definitions from CMake, the result can differ from your build, or stop at a header that is not found.

## Limits

- At most 5,000 files are listed, and 4 MiB of a file is read for its lines. The window says when something is left out.
- A target folder outside the open folder is not looked in.
- A file whose generator was removed stays in the list until you clean the build folder.
- AI agents cannot ask for preprocessed source: it can hold text of files outside the folders that they may read.
- For JavaScript and TypeScript bundles, use [Inspect Artifact](artifacts.md), which reads source maps.
