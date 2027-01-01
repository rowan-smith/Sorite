---
title: C# and .NET
---

# C# and .NET

Edit, build, run, test and debug .NET solutions with csharp-ls, the `dotnet` SDK and netcoredbg.

## Install

| Tool | Needed for | How Sorite finds it |
|---|---|---|
| .NET SDK | building, running, testing | the .NET install folders and your `dotnet`; `global.json` (version, `rollForward`, `allowPrerelease`) chooses the SDK |
| csharp-ls (`dotnet tool install -g csharp-ls`) | completion, diagnostics, navigation | .NET tools folder and PATH; its own .NET runtime is resolved separately from the project's SDK |
| netcoredbg | debugging | PATH and install folders |
| ilspycmd | decompiling to C# (optional) | .NET tools folder and PATH |
| coverlet, dotnet-trace | coverage, CPU profiling (optional) | the project's packages and .NET tools |

When the managed `dotnet` source is turned on in settings, Sorite can install .NET SDK 10.0 from Microsoft, with checksum verification, after you confirm.

## Work with a solution

1. Open the folder with the `.sln`, `.slnx` or project files and trust it. Projects and target frameworks are read from the files; properties that MSBuild computes stay unresolved until you run **Evaluate Project Model** from the command palette. It shows what will run, then asks MSBuild, through your SDK, for each project's properties and items (one pass per target framework) without building, restoring or writing anything.
2. Open a `.cs` file: csharp-ls serves the whole solution.
3. **Build** with **Ctrl+Shift+B**; each target framework gets its own task.
4. **Run** with **Ctrl+F5**.
5. **Test** from the Testing view: VSTest and Microsoft.Testing.Platform projects (MSTest.Sdk, xunit.v3, TUnit) report each test from their TRX results.
6. **Debug** with **F9** for breakpoints and **F5** to start.

![A C# file with csharp-ls running: reference counts above members and the CS0219 unused-variable warning in Problems.](/img/docs/languages/csharp/editor-dark.png)

## More

- **Coverage** through coverlet, **CPU profiles** through `dotnet-trace` with hot methods opened through the PDB.
- **Packages:** the dependency view reads the restore lock files and `dotnet list`; NuGet changes are made to a copy of the project file and previewed first; audits come from the restore.
- **IL and decompiled C#:** open a compiled assembly's types ([Compiled artifacts](../guides/artifacts.md)).

## Try the Roslyn language server (experimental)

Sorite can use Microsoft's Roslyn language server instead of csharp-ls. It is off by default.

1. Install it: `dotnet tool install -g roslyn-language-server --prerelease`. It needs the .NET 10 runtime or later.
2. Open **Settings**, choose **Experiments** and turn on **Roslyn language server for C#**, then **Apply**.
3. csharp-ls stops, and the Roslyn server starts for the open solution. Turn the switch off to go back.

What differs from csharp-ls:

- Nothing is answered until the whole solution has loaded.
- It uses more memory and starts slower ([measurements](../adr/0108-dotnet-intelligence-architecture.md#stage-1-results)).
- **Extract Variable**, **Extract Constant** and **Introduce Parameter** ask which form you want (for example *this* occurrence or *all* of them) before the preview. **Fix All** asks for its scope.
- It follows **Select Build Configuration…**. With another target framework selected, errors, completion and navigation are those of that framework's `#if` code, at once. Another configuration, for example Release, restarts the server. With nothing selected, the server picks the framework it loaded first, which can change from one start to the next. csharp-ls follows neither, and results say so.
- A folder with several solutions opens all of its projects, not one of the solutions.
- Sorite turns the server's telemetry off.
- With Sorite's extension the [LINQ Inspector](../guides/linq-inspector.md) shows compiler facts. This is the only code Sorite adds to the server, and it only reads.

## Limits

- The language version in the status bar comes from `LangVersion` or the target framework. A `LangVersion` set in `Directory.Build.props` is seen once you run **Evaluate Project Model**. Sorite's own parser does not know `allows ref struct` (C# 13) and `union` types (C# 15), so colours there can be wrong.
- **Several target frameworks:** csharp-ls answers for one of them. Uses inside `#if` code of another framework are missing from **Find References**, and a rename leaves them as they are. Sorite says so beside the results and in the rename preview. The experimental Roslyn server finds them all.
- The project model has one variant per target framework once you run **Evaluate Project Model**; F# and VB projects are not modelled ([Projects](../architecture/projects.md#evaluated-models)).
- **macOS on Apple silicon: no debugging.** netcoredbg publishes no arm64 macOS build; Sorite says so when you start a .NET debug session there.
- On Windows CI, csharp-ls takes about 13 s to start on its own; under heavy parallel builds it can miss the 60 s start limit ([known limitation](../roadmap/phase-3-acceptance.md#mv-3-limits)).

Detail: [Language compatibility](../roadmap/language-compatibility.md), [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix).
