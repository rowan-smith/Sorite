---
title: WSL experiment
---

# WSL experiment (P4-039A)

:::warning[Experiment]

This is in no released build and is not ready for daily work. It shows that Sorite's core can work where the files are ([ADR 0117](../adr/0117-remote-development.md)).

:::

A folder stays in a WSL distribution. A program without a window, the **workspace host**, runs Sorite's core there. The window, the text you have not saved, settings, credentials and AI stay on your computer.

## Try it

1. In the distribution, in a checkout of Sorite: `cargo build -p sorite-workspace-host`
2. Still there: `install -D target/debug/sorite-workspace-host ~/.local/share/sorite/sorite-workspace-host`
3. On Windows, from the same commit: `cargo run -p sorite-desktop --features remote-experiment -- --remote`
4. In **WSL Folder (experiment)**, choose the distribution, type the folder, such as `~/project`, and press **Connect…**.
5. Answer whether you trust the folder. **Open Restricted** reads and edits files only. **Trust and Open** also lets its tasks and language servers run in the distribution.

Both programs must be of the same version. Otherwise the connection is refused and both versions are named.

## What it does

| | |
|---|---|
| Files | List, open, edit and save. Up to 64 files of 4 MiB each |
| A file that changed there | Text you did not change follows. Otherwise you choose **Overwrite with Mine**, **Keep Mine** or **Take Theirs**; Undo brings your text back |
| Connection lost | Go on editing. **Reconnect** compares every open file with the one there. Nothing is replaced without asking |
| Language server | Problems of the text as you type it, also unsaved |
| Tasks | One at a time, with its output and **Stop** |

Everything else, such as search, version control, completion, debugging and tests, does not work on such a file. It does not run on Windows instead.

**Disconnect** ends the host and all it started. Open files stay as text without a file; **Save As** keeps them on your computer.

## How it is built

- `crates/ide-remote`: the protocol (`protocol.rs`), the connection (`link.rs`) and how WSL starts a program (`wsl.rs`). Only the last one knows of WSL.
- `apps/workspace-host`: the host, a program over the core.
- `crates/ide-workbench/src/remote.rs`: the person's side, without a window toolkit.
- `crates/ide-core/src/elsewhere.rs`: documents whose file is elsewhere. To the core they have no file, so nothing here reads, runs or analyses them.
- `apps/desktop/src/elsewhere_ui.rs`: the window.
- `tools/ci/release_features.py` fails if a product build contains any of it.

What arrives from the host is not trusted. Messages have limits on length, depth, number and rate, names cannot lead out of a folder, and an unknown or unasked message ends the connection. There is no listener and no password: Sorite talks to a program it started.

## Tests

- `cargo test -p sorite-workspace-host`: the real host program on this computer.
- `cargo test -p sorite-desktop --features remote-experiment --bin sorite elsewhere`: the window.
- The manual CI job `wsl_experiment`: a real distribution on Windows, with Cargo and rust-analyzer.

Results and limits: [P4-039A](../roadmap/phase-4-validation.md#p4-039a).
