---
title: Rust
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Rust

Edit, build, run, test and debug Cargo projects with rust-analyzer, Cargo and lldb-dap.

## Install

| Tool | Needed for | How Sorite finds it |
|---|---|---|
| rustup with a toolchain (`rustc`, `cargo`) | everything | rustup's folders and PATH; `rust-toolchain(.toml)`, `.tool-versions` and `mise.toml` choose the channel |
| rust-analyzer (`rustup component add rust-analyzer`) | completion, diagnostics, navigation, rename | the selected toolchain, then PATH |
| lldb-dap (part of LLVM) | debugging | PATH and LLVM install folders |
| cargo-llvm-cov | coverage (optional) | PATH |
| cargo-audit | advisory audit (optional) | PATH |
| Linux `perf` | CPU profiling (optional, Linux) | PATH |

Sorite never runs `rustup` to install anything; the Setup view links to rustup's own installer.

## Work with a project

1. Open the folder that holds `Cargo.toml` and trust it. Sorite reads the workspace's members, targets, features and editions from the files; it does not run `cargo metadata` until you ask for the dependency graph or run **Evaluate Project Model** from the command palette (`cargo metadata --no-deps --offline`: no build, no build script, no download).
2. Open a `.rs` file: rust-analyzer starts for that Cargo workspace (one server per workspace) and diagnostics appear in the editor and in **Problems**.
3. **Build** with **Ctrl+Shift+B**. Each binary, example and test target becomes a run target.
4. **Run** the selected target with **Ctrl+F5**; output and errors go to the run panel, with compiler messages linked to their lines.
5. **Test** from the Testing view: Sorite runs `cargo test` and shows each test's result with its location; a failure opens at its line.
6. **Debug**: set a breakpoint with **F9**, choose the target and press **F5**. Step with **F10**, **F11** and **Shift+F11**; variables and the call stack show in the Debug view. While paused, Sorite predicts the next few statements of the current function from the source and the reported values, without running anything.

<ThemedImage
  alt="A Rust file with rust-analyzer running: an inlay type hint on line 16 and the rustc unused-variable warning in Problems."
  sources={{
    light: useBaseUrl('/img/docs/languages/rust/editor-light.png'),
    dark: useBaseUrl('/img/docs/languages/rust/editor-dark.png'),
  }}
/>

## More

- **Coverage:** run tests with coverage (cargo-llvm-cov); covered and missed lines are marked in the gutter, and results from an older revision are marked stale.
- **Profiling:** on Linux, record a CPU profile with `perf` and open hot functions at their lines.
- **Dependencies:** the dependency view reads `Cargo.lock`; changes are previewed in a copy of the project before they are applied; `cargo-audit` advisories are shown when installed.
- **Compiled output:** view the assembly or LLVM IR of a function ([Compiled artifacts](../guides/artifacts.md)).

## Limits

- Host target only: cross-compilation targets are not modelled.
- Each package's edition and `rust-version` are shown but not checked against the toolchain. The status bar shows the edition of the open file.
- On Windows, debugging Rust programs needs lldb-dap from LLVM 22 or later. LLVM 20's lldb-dap exits when asked for a Rust frame's variables, also without Sorite; 22.1.8 works ([platform limits](../roadmap/phase-3-acceptance.md#mv-3-limits)). Install a current LLVM and make sure its `bin` folder comes first on PATH.

Detail: [Language compatibility](../roadmap/language-compatibility.md), [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix).
