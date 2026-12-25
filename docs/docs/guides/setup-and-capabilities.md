---
title: Language setup and capabilities
---

# Language setup and capabilities

Sorite edits any text file. For Rust, C#, Python, Java, JavaScript and TypeScript, and C and C++ it also uses tools that run as separate processes: a language server, the build tool and a debug adapter. They start only in a [trusted folder](../architecture/security.md), when a file of that language is open.

## The Development Environment view

Open it from the command palette (**Show Development Environment**) or the activity rail. It is the one place where tools are set up, for every language:

- **Projects.** For each project, the tools its files ask for (`rust-toolchain.toml`, `global.json`, `.python-version`, `requires-python` and the others), what each resolves to (version, where it was found, architecture) and why. A tool that is missing or does not fit is marked, with the fix next to it: choose another installation for this project, **Install…** (when Sorite can download it), or **Override…**.
- **Task environment.** Each project lists what its builds, tests, runs and debug launches get (in the WebView workbench under **Show task environment**): exactly the `PATH` a build, test, run or debug launch of that project gets: the resolved tools' folders first, then the environment Sorite was started with. Nothing runs to compute it.
- **Found on this machine.** Every installation discovery found, by ecosystem, with health (broken, wrong architecture, confined to a folder that may not run programs). **Rediscover** looks again.
- **Overrides.** An override names the executable (or its folder) to use for a tool, before anything discovery finds. **Set override…** opens your system's file picker; the choice is kept in your own configuration (`toolchains.toml` in the config folder), never in the workspace. Overrides written by hand in `settings.toml` (`[[toolchains.override]]`) are listed too and win. A path inside an open folder needs that folder's permission to run programs.
- **Installed by Sorite.** Tools Sorite can download (Node.js, the .NET SDK) and the ones it installed. Every download needs your confirmation in a native dialog, and every download source is off until enabled in `settings.toml`; see [toolchains](../architecture/toolchains.md) for how discovery, resolution and installation work.

A missing or incompatible tool also appears in the **Problems** view and as a notice, with the same text and the same actions.

### Variables of a project {#project-variables}

In the settings under **Build, Execution and Deployment**, each project shows the environment it gets. **Edit Variables…** adds your own, for example a region or an access key.

![A project's environment: the folders of its tools in PATH, two variables and a masked secret.](/img/docs/guides/setup/project-variables-dark.png)

- They reach builds, tests, runs, debugging and profiling of that project, whoever starts them. A [run configuration's](./tasks.md#run-settings) variable of the same name wins.
- Press **Secret** for passwords and keys. The value goes to your system's credential store and is hidden in output.
- They stay on this computer. To share a variable with your team, put it in a shared run configuration.
- `PATH` is not set here: choose the project's tools instead.
- Language servers do not get them.

![Editing the variables: name, value, Secret and a button to remove each.](/img/docs/guides/setup/project-variables-edit-dark.png)

**`.env` files.** Sorite does not read them, not even the names in them, because they usually hold passwords. If your program loads its `.env` file itself, that keeps working.

### What a tool lacks

A tool can be installed and still miss something your project needs. Sorite checks this by looking at files; it runs nothing for it:

| Tool | Checked |
|---|---|
| Rust | Clippy, rustfmt, the standard library's source, the LLVM tools, every compilation target |
| Java | The compiler (a runtime alone cannot build), Java Flight Recorder's tool |
| .NET SDK | Workloads such as `android` and `ios` (Linux and macOS; a Windows installer records them elsewhere, so nothing is claimed there) |
| Python | debugpy, pytest and coverage.py in that installation |
| Node.js | npm |
| C and C++ | g++ beside gcc; the MSVC libraries and the Windows SDK |

What your project's files ask for is compared with this: `components` and `targets` in `rust-toolchain.toml`, and the platforms of a .NET project's target frameworks. A missing part is a problem of that project, with the command that adds it. Sorite does not run the command. Press **Rediscover** afterwards.

![Project requirements: the stable Rust toolchain lacks the LLVM tools and a target, each with the rustup command that adds it.](/img/docs/guides/setup/missing-components-dark.png)

A tool that fails when asked for its version counts as broken and is not chosen. When a language server fails and the machine lacks the runtime it needs, the message says which one, for example that the Java server needs Java 25 whatever your project uses.

Sorite finds tools in version managers (rustup, pyenv, uv, conda, asdf, mise, nvm, fnm, Volta), package managers, system locations, `PATH` and the folders it installed itself, also when it was started from a desktop launcher rather than a terminal. Providers, tasks, language servers and Git get their tools only from this discovery; nothing else searches `PATH`. A language server's own runtime (Node.js for Pyright, the .NET runtime for csharp-ls) is resolved the same way and is given only to that server. When a missing tool is installed or found later, a language server that could not start starts by itself, without restarting Sorite.

## What to install

Each [language guide](../languages/index.md) lists the tools for that ecosystem, how Sorite finds them and what each one enables. All of them are separate programs you install; none is linked into Sorite.

## What works

The [languages overview](../languages/index.md) summarises editing, build, tests and debugging per language; the full capability matrix is [Language compatibility](../roadmap/language-compatibility.md). Unsupported features are not shown as available: a missing server means no squiggles and an explanation in the status bar, a missing adapter means **Start Debugging** reports why, and AI commands without a configured provider explain how to set one up.

## Verified platforms

All six ecosystems are verified with their real tools on Linux, macOS (Apple silicon) and Windows (x64) CI runners, through the core and the native workbench. What is unsupported or failing on a platform is listed in the [platform matrix](../roadmap/phase-3-acceptance.md#mv-3-matrix) and its [limits](../roadmap/phase-3-acceptance.md#mv-3-limits). Physical machines are checked at the end of Phase 5.

## A mixed folder

One folder can hold projects of every language. Each project gets its own server, started with its first open file and stopped about 30 seconds after its last file closes (the [profile](../architecture/profiles.md) sets this). **Run Build Task** (Ctrl+Shift+B) and **Run Test Task** (Run menu or command palette) run the task of the project that contains the active file. Disabling a language's extension in the [Extensions](extensions.md) tool window (**Manage Extensions**) stops only its server.
