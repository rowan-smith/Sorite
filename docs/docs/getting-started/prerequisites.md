---
title: Prerequisites
---

# Prerequisites

You need a Rust toolchain for the IDE and Node.js only for this documentation site.

| Tool | Version | Why |
|---|---|---|
| Rust (rustup) | pinned by `rust-toolchain.toml` (1.97.0); minimum supported 1.95 | Build the workspace. rustup installs the pinned toolchain automatically. |
| C compiler | any recent `cc`/MSVC | Tree-sitter grammars are C code compiled by `build.rs`. |
| Node.js | 22 LTS | Build the documentation in `docs/`. |
| rust-analyzer | optional | Semantic features for Rust. Install with `rustup component add rust-analyzer`. |

## Linux system libraries

The desktop app uses winit and OpenGL (glow). Some libraries are loaded at runtime, so the build succeeds without them but launching fails.

```sh
# Debian/Ubuntu
sudo apt-get install libxkbcommon-x11-0 libx11-6 libgl1 libegl1 fontconfig
```

Wayland sessions additionally need `libwayland-client0` and `libxkbcommon0` (usually present).

:::tip

If the app exits with a panic mentioning `xkbcommon`, the first library above is missing. The app prints this hint too.

:::

## macOS and Windows

No extra libraries are needed. CI compiles both platforms, but nobody has run the app on them yet; see [known limitations](../roadmap/limitations.md).
