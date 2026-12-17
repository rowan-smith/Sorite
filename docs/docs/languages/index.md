---
title: Languages
---

# Languages

Sorite ships support for six ecosystems and SQL. Each one uses the tools you install (compilers, SDKs, language servers, debuggers); Sorite finds them, never installs them silently, and tells you what is missing.

| Language | Editing and diagnostics | Build and run | Tests | Debugging | Guide |
|---|---|---|---|---|---|
| Rust | rust-analyzer | Cargo | `cargo test` | lldb-dap | [Rust](rust.md) |
| C# and .NET | csharp-ls | `dotnet` | VSTest, Microsoft.Testing.Platform | netcoredbg | [C# and .NET](csharp.md) |
| Python | Pyright, Ruff | interpreter or environment you choose | pytest, unittest | debugpy | [Python](python.md) |
| Java | Eclipse JDT LS | Maven, Gradle | JUnit | not yet (planned) | [Java](java.md) |
| JavaScript and TypeScript | typescript-language-server | npm, pnpm, Yarn, `tsc` | Vitest, Jest | js-debug (Node.js) | [JavaScript and TypeScript](javascript.md) |
| C and C++ | clangd | CMake, Meson, Make, single files | GoogleTest, CTest, Meson | lldb-dap, GDB | [C and C++](cpp.md) |
| SQL | built-in analyser | no database connections yet | | | [SQL](sql.md) |

Configuration, data and build files (JSON, YAML, TOML, XML, EditorConfig and others) are covered in [Supporting files](supporting-files.md).

:::info[Before you start]

Language servers, builds, tests and debuggers run only in a **trusted** folder. Open the folder, check it, then choose **Trust** ([first steps](../getting-started/running.md)). Which tools were found is shown in **Setup and capabilities** ([guide](../guides/setup-and-capabilities.md)).

:::

## Platforms

Every ecosystem is verified with its real tools on Linux, macOS (Apple silicon) and Windows (x64) CI runners. The cell-by-cell results, including what is unsupported on a platform, are in the [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix). The detailed capability matrix per language is [Language compatibility](../roadmap/language-compatibility.md).
