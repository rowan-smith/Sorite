---
title: Build, run and test
---

# Build, run and test

Tasks run the project's own tools (Cargo, `dotnet`, Python, Maven or Gradle, npm, CMake and the rest; see the [language guides](../languages/index.md)) in a [trusted folder](../architecture/security.md). Sorite finds them by reading project files; it never runs project code to discover them.

## Run something

| To | Do |
|---|---|
| Build the active file's project | **Ctrl+Shift+B** (**Run → Run Build Task**) |
| Test the active file's project | **Run → Run Test Task** |
| Run the toolbar's selected task (native workbench) | **Ctrl+F5**, or **Run** on the [toolbar](./toolbar.md) (pick the task in its run configuration selector) |
| Pick any task | **Run Task…** in the command palette (**Ctrl+Shift+P**; Search Everywhere's Actions in the native workbench) |
| See tasks, output and results | **Ctrl+Shift+U** (Tasks panel; the Run tool window in the native workbench) |
| Stop a run | **Cancel** in the Tasks panel (**Stop Task** in the native Run window), or **Ctrl+F2** in the native workbench (the whole process tree stops) |
| Run the shown run's task again (native workbench) | **Run Task Again** in the Run window |

Build and Test look at the innermost project that contains the active file, and at the folder's own commands. When one task fits, it starts. When several do (a debug and a release build, or several projects and no file open), Sorite asks once and starts your choice from then on. The choice is kept for that project, outside the folder. **Run → Choose Build Task…** and **Choose Test Task…** change it.

![Build in a CMake project with three presets: the list of build tasks to choose from.](/img/docs/guides/tasks/choose-build-task-dark.png)

The WebView workbench does not ask: it starts your earlier choice, or else the first task that fits.

![The Run tab with the task picker on "cargo build" and its toolchain, cargo.](/img/docs/guides/tasks/tasks-dark.png)

## Read the results

The Tasks panel shows each run with four tabs: **Output**, **Errors**, **Problems** and **Tests**.

- **Problems** lists compiler errors and warnings. Click one to open the file at the line.
- **Tests** lists each test as PASS, FAIL or SKIP with its message. Click a failure to open the test.
- Results come only from what the tool printed. Anything Sorite could not read is listed as unreadable, never guessed.

In the native workbench the output is drawn like the editor: select text with the mouse, copy with **Ctrl+C**, and **Ctrl+click** a `path:line` to open it (relative paths are under the open folder) or a web address to open it in the browser. The view follows new output until you scroll up, and follows again once you scroll back to the end. A run's start and outcome appear in [notifications](./notifications.md).

## Choose a toolchain

Each project's interpreter, SDK, JDK, Node.js or compiler is chosen in the [Development Environment view](./setup-and-capabilities.md), from what Sorite found and what the project asks for (`.python-version`, `global.json`, `.nvmrc`, `rust-toolchain.toml` and the others). Builds, tests, runs and debugging of that project all use the same choice. Sorite never creates environments or installs packages on its own; see the [language guides](../languages/index.md).

## Your own commands

**+ Command…** in the Tasks panel (**New Command…** in the native Run window) adds a program with arguments (one per line, no shell), a folder and environment variables. See [tasks and terminal](../architecture/tasks.md) for the safety rules and limits.

## Build in release, read input, open a page {#run-settings}

Open **Run/Debug Configurations** (**Edit Configurations…** in the toolbar's selector) and pick a configuration.

![A configuration's settings: build configuration "release", console "Terminal (reads input)" and the page to open.](/img/docs/guides/tasks/run-settings-dark.png)

- **Build configuration** lists what the project's build system offers, such as `release` for Cargo or `Release` for .NET and CMake. Run and Debug both build with it.
- **Debug adapter** appears for C and C++, where you can choose `lldb-dap` or `gdb`.
- **Console → Terminal** runs the program in its own terminal, so you can type into it. Close the terminal or press **Stop** to end it.
- **Open in browser** opens a web address in your browser once your program listens there. Sorite waits up to a minute.

![A Python program running in a terminal. It asked for a customer and a number of boxes, and printed the total.](/img/docs/guides/tasks/run-in-terminal-dark.png)

Output in a terminal is not searched for problems, and passwords your program prints are not hidden there.

## Find problems in any output {#problems}

A command of your own can report problems too. In its run configuration choose under **Problems in its output** how it writes them:

| Choice | Written by |
|---|---|
| `file:line:column: error: message` | GCC, Clang, ShellCheck with `-f gcc` and many others |
| `file(line,column): error CODE: message` | MSBuild and other tools from Microsoft |

They appear with the run and in **Problems**. A path that exists only inside a container is shown without a link.

## Something in a service {#services}

When an extension offers a service, a run configuration can use it. In **Run/Debug Configurations**, press **+** and choose **Service**. Pick the connection and what it does, and fill in the fields the service asks for.

![The configuration editor with a worker of a test service: service, connection, what it does, and the fields of the service. Below, what Run starts, a password shown as dots, and a sentence to agree to.](/img/docs/guides/tasks/service-configuration-dark.png)

- **What Run starts** shows the exact command. If the service says that it can do more than usual, read that sentence and agree to it first.
- **Stop** also removes what this run created. Whatever was there before stays.
- To start something before your program, add the configuration under **Before launch** of the other one, or combine both in a compound and choose **once its service says it is well**.

The picture shows a test service. For containers and Compose projects, see [Docker](./docker.md#run-configurations). More: [run configurations](../architecture/run-configurations.md#services).
