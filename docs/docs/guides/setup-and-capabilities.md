---
title: Language setup and capabilities
---

# Language setup and capabilities

Sorite edits any text file. For Rust, C#, Python, Java, JavaScript and TypeScript, and C and C++ it also uses tools that run as separate processes: a language server, the build tool and a debug adapter. They start only in a [trusted folder](../architecture/security.md), when a file of that language is open.

## What a folder needs {#folder-needs}

When you open a folder you don't know, Sorite reads its project files and works out what it needs. Run **Show Development Environment** from the command palette, or open the settings under **Build, Execution and Deployment**.

![What this folder needs: a missing Node.js version with the file that asks for it, and the tools of a Python and a Rust project that were found.](/img/docs/guides/setup/folder-needs-dark.png)

- Each language lists its toolchain, the build tools its tasks start, its language service and its debugger, with what was found or why it does not fit.
- If something cannot be built or run, one notice says so in **Notifications**. **Show What It Needs** opens this page. A missing language service or debugger is only listed here.
- Tools Sorite can download show **Install…** once their source is on; you confirm every download.
- A version the files compute, such as a property from another file, is shown as not known. Sorite does not run the build to find out.
- Scripts that belong to no build, for example beside a web page, are listed as single files and never cause a notice.
- A Maven or Gradle wrapper counts as coming with the project.
- **Bun** is recognised but not run: the page says which package manager is used instead.

This works offline and in Restricted Mode. Nothing of the folder is run and nothing is downloaded. Projects deeper than four folders are not looked for.

### Development containers {#dev-containers}

If the folder has a `devcontainer.json`, the same page explains it. Sorite looks for `.devcontainer/devcontainer.json`, `.devcontainer.json` and one folder below `.devcontainer`.

![A development container named Shop: its image, a command it would run on this machine, the rights it asks for, its commands, features, ports and variables.](/img/docs/guides/setup/dev-container-dark.png)

- You see the image, build file or services it is made from, what it runs, adds, mounts and opens.
- Lines in the warning colour reach outside the container: a command on your machine, a mounted folder or socket, or more rights than usual.
- Variables are listed by name only, so a password in the file is not shown.
- **Open Definition** opens the file. Sorite [completes and checks it](../languages/supporting-files.md#schemas).

**Sorite can't build or start the container yet.** It reads the file and runs nothing. Use your container tool to start it.

## The Development Environment view

The settings pages **Build, Execution and Deployment** (projects) and **Languages and Frameworks** (installations) are the place where tools are set up, for every language:

- **Projects.** For each project, the tools its files ask for (`rust-toolchain.toml`, `global.json`, `.python-version`, `requires-python` and the others), what each resolves to (version, where it was found, architecture) and why. A tool that is missing or does not fit is marked, with the fix next to it: choose another installation for this project, **Install…** (when Sorite can download it), or **Override…**.
- **Task environment.** Each project lists what its builds, tests, runs and debug launches get (in the WebView workbench under **Show task environment**): exactly the `PATH` a build, test, run or debug launch of that project gets: the resolved tools' folders first, then the environment Sorite was started with. Nothing runs to compute it.
- **Found on this machine.** Every installation discovery found, by ecosystem, with health (broken, wrong architecture, confined to a folder that may not run programs). **Rediscover** looks again.
- **Overrides.** An override names the executable (or its folder) to use for a tool, before anything discovery finds. **Set override…** opens your system's file picker; the choice is kept in your own configuration (`toolchains.toml` in the config folder), never in the workspace. Overrides written by hand in `settings.toml` (`[[toolchains.override]]`) are listed too and win. A path inside an open folder needs that folder's permission to run programs.
- **Installed by Sorite.** Tools Sorite can download (Node.js, the .NET SDK) and the ones it installed. Every download needs your confirmation in a native dialog, and every download source is off until enabled in `settings.toml`; see [toolchains](../architecture/toolchains.md) for how discovery, resolution and installation work. They are kept in [a folder of this computer](../architecture/toolchains.md#managed-storage). **Repair…** checks a tool and installs it again; **Remove** is refused while a program uses it. Downloads are kept for repairs without the network; **Delete Downloads** frees their space.

![The tools Sorite installed: Node.js with its size, Repair and Remove, and the kept downloads.](/img/docs/guides/setup/managed-tools-dark.png)


The same text appears wherever a tool's state is shown.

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
