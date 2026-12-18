---
title: Prerequisites
---

# Prerequisites

You need a Rust toolchain and Node.js for the IDE (the WebView frontend is built with npm), and Node.js for this documentation site.

| Tool | Version | Why |
|---|---|---|
| Rust (rustup) | pinned by `rust-toolchain.toml` (1.97.0); minimum supported 1.95 | Build the workspace. rustup installs the pinned toolchain automatically. |
| C compiler | any recent `cc`/MSVC | Tree-sitter grammars are C code compiled by `build.rs`. |
| Node.js | 22 LTS | Build the WebView frontend in `apps/desktop-web` and the documentation in `docs/`. |
| rust-analyzer | optional | Semantic features for Rust. Install with `rustup component add rust-analyzer`. |

The language tools Sorite uses at run time (language servers, SDKs, debug adapters) are listed per language in [language setup](../guides/setup-and-capabilities.md). Sorite finds them wherever version managers put them, also when it is started from a desktop launcher; the Development Environment view shows what was found and what is missing.

## Linux system libraries

The default app needs WebKitGTK 4.1 and GTK 3 to build, and bubblewrap and xdg-dbus-proxy for the web content sandbox, which is on by default:

```sh
# Debian/Ubuntu
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libsoup-3.0-dev bubblewrap xdg-dbus-proxy
```

On Ubuntu 24.04 and later, AppArmor restricts unprivileged user namespaces. If `sorite-web` exits with status 78, it prints the small AppArmor profile it needs. It never turns the sandbox off silently. Windows needs the WebView2 runtime (part of Windows 11); macOS uses the system WebKit.

The native workbench uses winit and OpenGL (glow) on Linux, wgpu on Windows and macOS. Some libraries are loaded at runtime, so the build succeeds without them but launching fails.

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
