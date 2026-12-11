---
title: Language setup and capabilities
---

# Language setup and capabilities

Sorite edits any text file. For Rust, C# and Python it also uses tools that run as separate processes: a language server, the build tool and a debug adapter. They start only in a [trusted folder](../architecture/security.md), when a file of that language is open.

## The Development Environment view

Open it from the command palette (**Show Development Environment**) or the activity rail. It is the one place where tools are set up, for every language:

- **Projects.** For each project, the tools its files ask for (`rust-toolchain.toml`, `global.json`, `.python-version`, `requires-python` and the others), what each resolves to (version, where it was found, architecture) and why. A tool that is missing or does not fit is marked, with the fix next to it: choose another installation for this project, **Install…** (when Sorite can download it), or **Override…**.
- **Task environment.** **Show task environment** lists exactly the `PATH` a build, test, run or debug launch of that project gets: the resolved tools' folders first, then the environment Sorite was started with. Nothing runs to compute it.
- **Found on this machine.** Every installation discovery found, by ecosystem, with health (broken, wrong architecture, confined to a folder that may not run programs). **Rediscover** looks again.
- **Overrides.** An override names the executable (or its folder) to use for a tool, before anything discovery finds. **Set override…** opens your system's file picker; the choice is kept in your own configuration (`toolchains.toml` in the config folder), never in the workspace. Overrides written by hand in `settings.toml` (`[[toolchains.override]]`) are listed too and win. A path inside an open folder needs that folder's permission to run programs.
- **Installed by Sorite.** Tools Sorite can download (Node.js, the .NET SDK) and the ones it installed. Every download needs your confirmation in a native dialog, and every download source is off until enabled in `settings.toml`; see [toolchains](../architecture/toolchains.md) for how discovery, resolution and installation work.

A missing or incompatible tool also appears in the **Problems** view and as a notice, with the same text and the same actions.

Sorite finds tools in version managers (rustup, pyenv, uv, conda, asdf, mise, nvm, fnm, Volta), package managers, system locations, `PATH` and the folders it installed itself, also when it was started from a desktop launcher rather than a terminal. Providers, tasks, language servers and Git get their tools only from this discovery; nothing else searches `PATH`. A language server's own runtime (Node.js for Pyright, the .NET runtime for csharp-ls) is resolved the same way and is given only to that server. When a missing tool is installed or found later, a language server that could not start starts by itself, without restarting Sorite.

## What to install

These are the versions Sorite is tested with. Newer versions usually work but are not verified.

| Language | Language server | Build and test | Debug adapter |
|---|---|---|---|
| Rust | rust-analyzer (`rustup component add rust-analyzer`; tested with 1.97.0) | Cargo (Rust 1.97.0) | `lldb-dap` from LLVM 18 or later (`lldb-dap-18` is found too) |
| C# | csharp-ls 0.28.0 (`dotnet tool install -g csharp-ls --version 0.28.0`) | .NET SDK 10 (`dotnet`), or one Sorite installs | netcoredbg 3.1.3 |
| Python | Pyright 1.1.414 (`pyright-langserver`; needs Node.js, which Sorite can install) | Python 3.13 with pytest 9.1.1, or `unittest` | debugpy 1.8.22, installed in the interpreter you run |

All of these are free software under permissive licences (MIT, Apache-2.0, or Apache-2.0 with LLVM exception for LLDB). None is linked into Sorite.

## What works

| Capability | Rust | C# | Python | Other text |
|---|---|---|---|---|
| Syntax highlighting (Tree-sitter) | ✓ | ✓ | ✓ | JavaScript, TypeScript; other files as plain text |
| Diagnostics, hover, completion, definition, references, rename, formatting, quick fixes | ✓ rust-analyzer | ✓ csharp-ls | ✓ Pyright | – |
| Project discovery (no project code is run) | Cargo workspaces | `.sln`, `.slnx`, `.csproj` | `pyproject.toml`, `setup.cfg`, `setup.py` | – |
| Build, test, run tasks with problems and test results | ✓ | ✓ | test and run (no build step) | your own commands |
| Interpreter / SDK selection | `rust-toolchain.toml` and rustup toolchains | `global.json` honoured, SDKs Sorite installs | interpreters from version managers and environment folders; chosen per project in the Development Environment view | – |
| Debugging: breakpoints, step, variables, watch, console | ✓ lldb-dap | ✓ netcoredbg | ✓ debugpy | – |
| [Predictions while paused](./debugging.md#predictions) | ✓ | ✓ | ✓ | – |
| [AI](./ai.md) chat, commands, edit proposals, agent | ✓ | ✓ | ✓ | ✓ (no language context) |

Unsupported features are not shown as available: a missing server means no squiggles and an explanation in the status bar, a missing adapter means **Start Debugging** reports why, and AI commands without a configured provider explain how to set one up. See the [known limitations](../roadmap/limitations.md) for what each language does not do yet.

## Verified platforms

The three languages are tested end to end through the desktop application on **Linux x86_64** (local and CI). C# debugging is verified in CI only. macOS and Windows build and pass the unit and UI tests in CI, but the real language tools have not been run there.

## A mixed folder

One folder can hold all three languages. Each project gets its own server, started with its first open file and stopped about 30 seconds after its last file closes (the [profile](../architecture/profiles.md) sets this). **Run Build Task** (Ctrl+Shift+B) and **Run Test Task** (Run menu or command palette) run the task of the project that contains the active file. Disabling a language's extension in the [Extensions](extensions.md) tool window (**Manage Extensions**) stops only its server.
