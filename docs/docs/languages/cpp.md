---
title: C and C++
---

# C and C++

Edit, build, run, test and debug CMake, Meson, Make and single-file projects with clangd, your compiler and lldb-dap.

## Install

| Tool | Needed for | How Sorite finds it |
|---|---|---|
| A compiler: GCC, Clang or MSVC | building | PATH, Homebrew, `xcode-select` on macOS, and the Visual Studio and Windows SDK install folders on Windows |
| CMake, Ninja, Meson or Make | project builds | PATH; on Windows, the CMake and Ninja that Visual Studio installs |
| clangd | completion, diagnostics, navigation, rename, formatting | PATH and LLVM install folders |
| lldb-dap (or GDB 14+) | debugging | PATH and LLVM install folders |
| clang-format, clang-tidy | formatting, checks (optional) | PATH |
| gcovr, Linux `perf` | coverage, CPU profiling (optional) | PATH |

On Windows Sorite gives MSVC builds the environment a Developer Command Prompt would (`INCLUDE`, `LIB`, the Windows SDK, `rc` and `mt`), found from the installed files without running `vcvarsall`.

## Work with a project

1. Open the folder and trust it. CMake (listfiles, presets, File API), Meson, explicit Make targets, compile databases and loose source files are recognised. **Evaluate Project Model** in the command palette configures CMake or Meson into a private folder outside the project and reads each target's folders, defines, include folders and dependencies; nothing is built and your build folders are untouched.
2. Choose the compiler per project if more than one is found; the choice is passed to CMake, Meson, Make (`CC` and `CXX`; a makefile that sets them itself wins) and single files. After a change, configure again: CMake and Meson then set the build folder up from the start with the new compiler, and everything is rebuilt.
3. **Configure and build** with **Ctrl+Shift+B** in Debug, Release or ASan; CMake writes `compile_commands.json`, which clangd reads (one server for a project's C and C++ files).
4. **Run** a built executable, or compile and run a single file, with **Ctrl+F5**.
5. **Test** from the Testing view: GoogleTest, CTest and Meson results, with failures at their lines.
6. **Debug** a built executable with **F9** and **F5**.

![A C++ file in a CMake project with clangd running: an inlay type hint and the clang -Wunused-variable warning in Problems.](/img/docs/languages/cpp/editor-dark.png)

## More

- **Sanitizers:** an ASan build's report points at the first frame in your project.
- **Coverage** with gcovr (builds configured with `--coverage`); **CPU profiles** with Linux `perf`.
- **Dependencies:** Conan graphs from `conan.lock`; vcpkg ports added with vcpkg's own command.
- **Compiled output:** assembly and disassembly per function, with C++ names demangled, including MSVC names ([Compiled artifacts](../guides/artifacts.md)).

## Limits

- Evaluation configures with the first CMake preset (or none) and reads the first configuration; Meson evaluation is unit-tested only so far. Make and compile-database projects have static facts only.
- On Windows, MSVC has AddressSanitizer but no UndefinedBehaviorSanitizer.
- MSVC errors from Meson builds show the line but not the column (`cl`'s default); CMake and single-file builds ask `cl` for columns.
- clang-tidy fixes are offered only for checks the project's `.clang-tidy` enables.

Detail: [Language compatibility](../roadmap/language-compatibility.md), [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix).
