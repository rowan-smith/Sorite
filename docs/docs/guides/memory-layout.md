---
title: Memory Layout
description: See how the types of a program lie in memory, as its compiler recorded it - size, alignment, the place of each field, unused bytes, and what changed since the build before.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Memory Layout

**Memory Layout** shows how the structs, classes, unions and enums of a compiled program lie in memory. It reads what the compiler wrote into the debug information of the program. It works nothing out from your source, and never runs the program.

<ThemedImage
  alt="Memory Layout beside a Rust file with the caret on the struct Label. The struct has 24 bytes, 10 of them unused. A map shows its bytes eight in a line, with the unused ones outlined and struck through, and a list under it has each field with its place, size and type."
  sources={{
    light: useBaseUrl('/img/docs/guides/memory-layout/type-light.png'),
    dark: useBaseUrl('/img/docs/guides/memory-layout/type-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Memory Layout** and enable it.

## Look at a type

1. Build your program with debug information. A development build of Cargo has it. For C and C++, compile with `-g`.
2. Put the caret on the name of a type and run **Show Memory Layout of the Type at the Caret** from the command palette (**Ctrl+Shift+P**).
3. The first time, Sorite asks which program to read. Choose one in an open folder.

You can also start from the program: choose **Show Memory Layouts** in its menu in the **Project** window. All its types are listed, those with the most unused bytes first. Type in **Filter by name** to find yours.

For the type that you choose, the window has:

- **Its size and alignment**, and how many bytes nothing uses. C and C++ compilers record an alignment only where the source asks for one. Otherwise the window says that it is not recorded.
- **A map of its bytes.** The number in front of a line is the place of its first byte. Bytes that nothing uses are outlined and struck through.
- **A list of its fields**, in the order in which they lie. In Rust this is often not the order in which they are written. Open a field to see what is inside it.

The parts of a **union** begin at the same place, so each has a line of its own on the map. **Bit fields** have their place to the bit. For a **virtual base class**, the window says that its place is found at run time.

### Enums that hold values

A Rust enum has a tag and variants. Choose a variant to see its bytes on the map.

<ThemedImage
  alt="The enum Payment with its tag and three variants. Invoice is chosen: the map shows the field label, with the unused bytes inside it, and the field due."
  sources={{
    light: useBaseUrl('/img/docs/guides/memory-layout/variants-light.png'),
    dark: useBaseUrl('/img/docs/guides/memory-layout/variants-dark.png'),
  }}
/>

A variant with **any other tag** has no number of its own. The compiler uses values that cannot occur in it to stand for the others. Here the tag is the first byte of `label`, a `bool` that is only ever 0 or 1, so 2 and 3 are free for the other variants. For the same reason `Option<&str>` is no larger than `&str`.

## See what a change did

Change the type and build again. The window notices it within a few seconds and offers **Read Again and Compare**. The list then has only the types that changed, and the one you were looking at is shown as it is and as it was.

<ThemedImage
  alt="The same struct after its fields were put in another order. It has 16 bytes and was 24. Both maps are shown, one under the other."
  sources={{
    light: useBaseUrl('/img/docs/guides/memory-layout/before-light.png'),
    dark: useBaseUrl('/img/docs/guides/memory-layout/before-dark.png'),
  }}
/>

The build before is gone by then, so its fields are known only for the types that you looked at.

With **Compare With…** you compare with another program: an older copy, or a build for another system. Any program will do, also one for a computer that you do not have. A type that other programs or files rely on must not change, and here you see whether it did.

:::caution
Another order of fields changes what other code sees. In C, C++ and `#[repr(C)]` types, libraries, files and network messages can depend on it. Sorite never changes the order for you.
:::

## When nothing is shown

<ThemedImage
  alt="A release build without debug information. The window says that it has none, and how to build with it."
  sources={{
    light: useBaseUrl('/img/docs/guides/memory-layout/nothing-light.png'),
    dark: useBaseUrl('/img/docs/guides/memory-layout/nothing-dark.png'),
  }}
/>

| It says | What to do |
|---|---|
| It has no debug information | Build with `-g`, or in Cargo with `debug = true` in the profile |
| It has no debug information that is read (Windows) | Visual C++ and Rust's `msvc` targets keep it in a `.pdb` file, which is not read yet. Builds with MinGW or Rust's `gnu` targets work |
| On macOS it is beside the program | Run `dsymutil` on the program. Sorite reads the `.dSYM` beside it, when it is of the same build |
| Its debug information is compressed | Build without `-gz` |
| The types of some source files are in `.dwo` files | Build without `-gsplit-dwarf` |
| The program records no type with this name | Compilers leave out types that the program does not use |

## Limits

- The program must be in an open folder and at most 8 GiB. Object files (`.o`) and static libraries are not read.
- Types of .NET, Java and other languages with a runtime are not shown.
- Bits that C and C++ reserve without a name, as in `int : 4`, count as unused. Compilers do not record them.
- Unused bytes are counted where they are. Those inside a field count for the type of that field, and the map shows them there too.
- For a few types compilers record a size and no fields. The window says so.
- Sizes are of the type itself. What it points to, such as the items of a `Vec`, is not in them.
