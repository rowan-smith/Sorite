---
sidebar_position: 12
---

# External tools and their licences

Programs Sorite starts but does not contain. Libraries built into Sorite are in [dependencies](dependencies.md). Reviewed 2026-12-25 (P4-037).

**Sorite ships none of these programs.** It uses what is installed. The only two it can download, after a confirmation and with the source turned on, are Node.js and the .NET SDK, from their makers' own servers ([catalogue rules](../architecture/toolchains.md#installation-as-built)). Starting a separate program does not put its licence on Sorite. The licence matters once Sorite downloads, repackages or ships the program.

## Inventory

"Source" says what was read: the package's own metadata at its registry, the licence file of an installed copy, or the project's page.

| Tool | Used for | Licence | Source | Sorite may |
|---|---|---|---|---|
| **.NET** | | | | |
| .NET SDK | build, test, run | MIT on Linux and macOS, .NET Library License on Windows | Microsoft's licence page | download |
| csharp-ls | C# language server (default) | MIT | NuGet 0.30.0 | find |
| roslyn-language-server | C# language server (chosen) | MIT | NuGet 5.13.0 preview | find |
| netcoredbg | debugging | MIT | project page | find |
| ilspycmd | decompiling | MIT | NuGet 11.3.0 | find |
| coverlet | coverage | MIT | NuGet 10.1.1 | find, in the project |
| dotnet-trace, dotnet-counters, dotnet-gcdump | profiles, counters, heap snapshots | MIT | NuGet 11.0 | find |
| **Java** | | | | |
| JDK | build, run, `javap`, `jfr` | GPL-2.0 with Classpath exception for OpenJDK builds; other vendors differ | not re-read | find |
| Maven, Gradle | builds | Apache-2.0 | installed copies | find |
| Eclipse JDT LS | language server | EPL-2.0 | project page | find |
| java-debug | debugging | EPL-1.0 | Maven Central 0.53.1 | find; [refused as published](../languages/java.md) |
| JaCoCo | coverage | EPL-2.0 | Maven Central 0.8.16 | find, in the project |
| Vineflower | decompiling | Apache-2.0 | Maven Central 1.12.0 | find |
| **JavaScript and TypeScript** | | | | |
| Node.js | everything | MIT, bundled parts under their own terms | licence file | download |
| npm | packages | Artistic-2.0 | installed copy | find |
| pnpm | packages | MIT | installed copy | find |
| Yarn 1 | packages | BSD-2-Clause | installed copy | find |
| typescript-language-server, TypeScript | language server, checks | Apache-2.0 | npm 6.1.0, installed copy | find |
| js-debug | debugging | MIT | project index | find |
| Vitest, Jest | tests | MIT | npm 5.1.2, 30.5.2 | find, in the project |
| **Containers** | | | | |
| docker-language-server | Dockerfiles and Bake files, optional | Apache-2.0 | licence file of v0.20.2, read 2026-12-27 | find; asks first, see [what it runs](../guides/docker.md#language-server) |
| **Python** | | | | |
| CPython | everything | Python Software Foundation licence | installed copy | find |
| Pyright | language server | MIT | npm 1.1.414 | find |
| debugpy | debugging | MIT | installed copy 1.8.22 | find |
| pytest | tests | MIT | installed copy 9.1.1 | find |
| Ruff | lint | MIT | PyPI 0.17.8 | find |
| coverage.py | coverage | Apache-2.0 | PyPI 7.18.0 | find |
| py-spy | CPU profiles | MIT | PyPI 0.4.4 | find |
| memray | allocation profiles | Apache-2.0 | PyPI 1.21.0 | find |
| pip-audit | advisories | Apache-2.0 | PyPI 2.10.1 | find |
| uv | environments | MIT or Apache-2.0 | PyPI 0.14.0 | find |
| Poetry | environments | MIT | PyPI 2.5.3 | find |
| **Rust** | | | | |
| rustc, Cargo, rust-analyzer, rustfmt, Clippy | everything | MIT or Apache-2.0 | not re-read | guide to rustup |
| cargo-llvm-cov, cargo-audit | coverage, advisories | Apache-2.0 or MIT | crates.io 0.9.4, 0.23.0 | find |
| **C and C++** | | | | |
| Clang, clangd, clang-format, clang-tidy, lldb-dap | compiler, language server, debugging | Apache-2.0 with LLVM exception | installed copy 18.1 | find |
| GCC | compiler | GPL-3.0-or-later with runtime exception | not re-read | find |
| GDB | debugging | GPL-3.0-or-later | installed copy 15.1 | find |
| MSVC, Windows SDK | compiler | Microsoft's proprietary terms, depending on the edition | not read | guide to the installer |
| CMake | builds | BSD-3-Clause | installed copy | find |
| Ninja, Meson | builds | Apache-2.0 | installed copies | find |
| GNU Make | builds | GPL-3.0-or-later | installed copy 4.3 | find |
| gcovr | coverage | BSD-3-Clause | PyPI 8.9 | find |
| Conan | packages | MIT | PyPI 2.36.0 | find |
| vcpkg | packages | MIT | not re-read | find |
| **All** | | | | |
| Git | version control | GPL-2.0 | installed copy 2.43 | find |
| Linux `perf` | CPU profiles | GPL-2.0 | not re-read | find |
| Valgrind | allocation profiles (Linux) | GPL-2.0-or-later | not re-read | find |

## Coverage

What exists for each kind of help, and where it does not work whatever is installed.

| Language | Language server | Debugger | CPU profiler | Decompiler | Test coverage |
|---|---|---|---|---|---|
| C# | csharp-ls or Roslyn | netcoredbg | dotnet-trace | ilspycmd | coverlet |
| Java | JDT LS | none usable: the published java-debug listens on every network interface | the JDK's Flight Recorder | Vineflower; `javap` for bytecode | JaCoCo |
| JavaScript, TypeScript | typescript-language-server | js-debug | Node.js's own (V8) | not needed | Jest's own; not wired for Vitest |
| Python | Pyright | debugpy | py-spy | not needed | coverage.py |
| Rust | rust-analyzer | lldb-dap | `perf`, Linux only | disassembly built into Sorite | cargo-llvm-cov |
| C, C++ | clangd | lldb-dap or GDB 14+ | `perf`, Linux only | disassembly built into Sorite | gcovr |

Allocation profiles and other limits are in the [compatibility matrix](../roadmap/language-compatibility.md).

Which operating systems and processors each maker publishes builds for was not checked tool by tool. That belongs to the review of a tool Sorite would download.

## Before a tool can be downloaded

A new catalogue entry needs all of these, reviewed by the owner:

1. The licence of the exact file, read from that file or its maker, for each operating system. An SDK can have different terms on Windows.
2. No account, sign-in or licence acceptance. Otherwise Sorite only links to the installer.
3. The maker's own server and a published hash. For a tool published only as a package (npm, NuGet, PyPI), its dependencies are part of the review, because installing it installs them.
4. For EPL and GPL tools: Sorite passes on the maker's file unchanged and shows the licence and where the source is. Shipping one inside Sorite is a legal question for the owner, and is not planned.

No entry was added by this review. The first candidates, by how often their absence leaves a language without help, are netcoredbg, Vineflower and JDT LS: single archives, with no package manager involved.

**Not candidates.** MSVC and the Windows SDK need the person's own agreement with Microsoft. Microsoft's own .NET debugger (`vsdbg`) is not supported.

## Keeping this current

Recheck a row when a tool's major version changes, and the whole page before a release. The licence of a downloadable tool is also in `crates/ide-toolchains/catalogue.toml`, shown in the confirmation and stored with the installation.
