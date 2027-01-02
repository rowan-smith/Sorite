---
title: Crash Lab
description: See what a program was doing when it crashed - its threads and their stacks with source lines, from a core file, a minidump or the text of a Rust panic.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Crash Lab

**Crash Lab** shows what a program was doing when it crashed: what ended it, its threads, and the calls that led there, with their source lines. It reads the file that the crash left behind. It starts no debugger and never runs the program.

<ThemedImage
  alt="Crash Lab beside a Rust file. The window says that the program ended itself, as after a panic. The first thread is open, with the calls take, serve and main and their source lines. The line of take is marked in the editor."
  sources={{
    light: useBaseUrl('/img/docs/guides/crash-lab/stack-light.png'),
    dark: useBaseUrl('/img/docs/guides/crash-lab/stack-dark.png'),
  }}
/>

:::caution
A crash file is a picture of the program's memory. It can hold passwords, keys and personal data. Sorite reads it where it is, keeps no copy, sends nothing and shows nothing of it to an AI model. Take the same care when you pass such a file on.
:::

## Switch it on

It is off at first. Open **Extensions**, search for **Crash Lab** and enable it.

## Open a crash

Run **Open a Crash** from the command palette (**Ctrl+Shift+P**). Choose a file in an open folder, or paste what a panic wrote. Files such as `core`, `core.4711` and `shop.dmp` also have **Show Crash** in their menu in the **Project** window.

| What | What you see |
|---|---|
| Core file of a 64-bit x86 program on Linux | What ended it, and every thread with its calls |
| Minidump of such a program on Linux | The same |
| Minidump of a 64-bit x86 program on Windows | What ended it, and for each thread the program or library that it was in. The calls are not read yet |
| Text with panics of Rust, such as a log | What each panic said, and its calls when they were written |

### Get a core file on Linux

Many systems write none unless you ask. In the terminal where you run the program:

```bash
ulimit -c unlimited
./target/debug/teashop
```

Where the file goes depends on the system. `cat /proc/sys/kernel/core_pattern` tells. With a plain name such as `core` it is in the folder where the program ran. With systemd, `coredumpctl dump -o core` writes the last one.

## Read the stack

The thread that ended the program comes first and is open. The newest call is on top. Choose a call to go to its line.

Calls in libraries and in the language itself are kept together as one line. Open it to see them, or clear **Only calls in the open folders** to see everything. A call marked **inlined** was put into the one below it by the compiler.

The text of a panic looks the same, with what the panic said on top:

<ThemedImage
  alt="Crash Lab with a log of the same program. It says: index out of bounds, the len is 3 but the index is 3. The calls take, serve and main are listed with their lines."
  sources={{
    light: useBaseUrl('/img/docs/guides/crash-lab/panic-light.png'),
    dark: useBaseUrl('/img/docs/guides/crash-lab/panic-dark.png'),
  }}
/>

Rust writes the calls only when the program runs with `RUST_BACKTRACE=1`.

## The program must be the same build

The names and lines come from the program itself, so Sorite uses a program only when its build id is the one in the crash file. When you have built it again since, it is not used, and the window says so:

<ThemedImage
  alt="Crash Lab after the program was built again. It says that the stack goes on and that the program of this crash is needed. In the list of programs and libraries, teashop is marked as another build that is not used."
  sources={{
    light: useBaseUrl('/img/docs/guides/crash-lab/rebuilt-light.png'),
    dark: useBaseUrl('/img/docs/guides/crash-lab/rebuilt-dark.png'),
  }}
/>

Sorite looks where the crash file says that the program was, then beside the crash file. If you kept the right build somewhere else, choose it with **Choose Program…**. Open **programs and libraries** at the end of the list to see what was used.

Your source can also be newer than the program. Such calls are marked **changed since**, because the line may be another one now. This goes by the time of the file, so a fresh checkout is marked too.

## Pass it on

**Copy Report** copies the calls of every thread as text. Left out are memory, its addresses, the folders of your computer, and what a panic said. Names of functions, source files, programs and builds are in it. Read it before you send it.

## When something is missing

| It says | What to do |
|---|---|
| The program is needed and not found | Choose it with **Choose Program…** |
| It was built again since | Find the build that crashed. From now on, keep the builds that you hand out |
| Same build, without source lines | Build with debug information: `-g`, or `debug = true` in the Cargo profile |
| The file is not whole | The disk was full, or a limit cut it off. Use `ulimit -c unlimited` |
| No stack (a panic) | Run the program with `RUST_BACKTRACE=1` |

## Limits

- The crash file and the program must be in an open folder. Shared libraries of Linux are also read from the folders of the system, such as `/usr/lib`, when their build id fits.
- Crash files of macOS, of ARM64 and of 32-bit programs are not read.
- Files that systemd or Ubuntu packed must be unpacked first.
- Values of variables are not shown.
- For .NET and Java, a core file shows the calls of their runtime, and not those of your program.
- Symbols are never fetched from a server.
