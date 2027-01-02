---
title: Hex Editor
description: See any file as bytes, whatever its size. Find bytes or text, read them as numbers, go to an offset and compare two files.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Hex Editor

**Hex Editor** shows a file as bytes: a data file that your program writes, an image, a program, or a text with a character that nobody can see. It can look, find and compare. It cannot change a file yet.

<ThemedImage
  alt="A data file in a tab. On the left are offsets, then the bytes as hexadecimal digits, then the same bytes as text. The name Barbara was found and is marked in both. Below are the bytes at the cursor as numbers."
  sources={{
    light: useBaseUrl('/img/docs/guides/hex-editor/bytes-light.png'),
    dark: useBaseUrl('/img/docs/guides/hex-editor/bytes-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Hex Editor** and enable it. Then do one of these:

- In the **Project** window, open the menu of a file and choose **Open as Hex**.
- Run **Open a File as Hex** from the command palette (**Ctrl+Shift+P**) and choose any file on your computer.
- Run **Show the Active File as Hex** to see the bytes of the file in the active tab. These are the bytes that are saved, without the changes that you have not saved.

A file of many gigabytes opens as fast as a small one. Sorite reads only the part that you look at.

## Move and select

Click a byte, on either side. Drag, or hold **Shift**, to select more.

| Keys | What they do |
|---|---|
| Arrow keys | One byte, or one row |
| **Page Up**, **Page Down** | One screen |
| **Home**, **End** | The beginning or end of the row |
| **Ctrl+Home**, **Ctrl+End** | The beginning or end of the file |
| **Ctrl+A** | Select everything |
| **Ctrl+C** | Copy the selection as hexadecimal digits |
| **Ctrl+F** | Go to the find field |
| **Ctrl+G** | Go to the offset field |

The menu of the bytes also copies them as text, as an array for source code, or as an offset. At most 1 MiB is copied at once.

## Go to an offset

Type it into **Go to offset** and press **Enter**. `0x1F`, `1F` and `31` are the same place. `+16` and `-0x10` count from the cursor.

## Find

Choose what you type, and press **Enter** for the next place or **Shift+Enter** for the one before:

- **Hex**: bytes such as `7F 45 4C 46`. A `?` stands for a digit that may be anything, as in `4? ??`.
- **Text (UTF-8)** or **Text (UTF-16)**: the text exactly as you type it. Windows programs often hold UTF-16.

The search goes on at the other end of the file, and says so. In a large file it shows how far it is, and **Cancel** stops it.

## Read numbers

Below the bytes are the ones at the cursor as whole numbers of 8 to 64 bits, with and without a sign, as floating-point numbers, as LEB128 and as a UTF-8 character. **Little-endian** is the usual order. Choose it to read the largest byte first.

## Compare two files

Choose **Compare With…** and pick the other file. What differs is marked in both, and the lower one follows the upper one. The arrows go from one difference to the next.

<ThemedImage
  alt="Today's data file above yesterday's. The marked bytes are a record that is only in today's file, and the line above says so: 3 of 3, 24 bytes only here."
  sources={{
    light: useBaseUrl('/img/docs/guides/hex-editor/compare-light.png'),
    dark: useBaseUrl('/img/docs/guides/hex-editor/compare-dark.png'),
  }}
/>

Files of the same size are compared byte by byte at the same offsets. In files of different sizes, bytes that were put in or taken out do not make everything after them different.

## When the file changes

Sorite notices within a few seconds that a file was written again, and offers **Read Again**. Until then you see what the file was. Bytes of two versions are never shown together.

## Limits

- It changes nothing. Editing bytes is planned.
- Two files of different sizes are matched byte for byte when what lies between their equal beginning and their equal end is at most 16 MiB in each. A larger part is shown as one difference, and Sorite says that it was not narrowed down. The same holds after 10,000 differences.
- A pattern has at most 1,024 bytes.
- At most 32 files are open as bytes at once. Tabs with bytes do not come back when you start Sorite again.
- Links inside an open folder are not followed. Files in a remote folder are not shown.
