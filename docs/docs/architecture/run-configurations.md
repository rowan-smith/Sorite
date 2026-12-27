---
title: Run configurations
---

# Run configurations

A **run configuration** is a named, saved way to run or debug something: an API with its port and environment, a test suite with a filter, or a compound that starts a backend and then its frontend. The core owns them; frontends only show them and send commands. Design: [ADR 0063](../adr/0063-run-configurations.md) (accepted with amendments).

## Kinds

| Kind | Run | Debug | What it uses |
|---|---|---|---|
| `launch` | The project's run task for the target; a `module` runs by name (`python -m`, P4-026) | Build the target, then debug what the build reported; or debug a source `program` or a `module` directly | Provider tasks and debug plans |
| `test`, `benchmark`, `profile`, `build` | The project's test, test, run or build task | `test` only | Provider tasks |
| `custom` | A program and arguments, in the first folder | No | Tasks (custom command) |
| `attach` | No | Attach to a `process` (019), or to a program listening for a debugger at an `endpoint` on this computer (P4-026; endpoints from shared files need confirming) | Debug plans |
| `page` | No | Open a page of this computer (`browser`) in a browser with a throw-away profile, under the debugger of a JavaScript or TypeScript project; `cwd` is the folder it is served from (P4-037). The person only | Debug plans |
| `compound` | Its components, in order | At most one component under the debugger | Other configurations |
| `provider:<task id>` | One named provider task, such as `provider:script:.:dev` | No | Provider tasks |

Every configuration also takes a description, folder, project, target, toolchain requirement, build configuration, arguments, working folder, environment, steps before (task ids or other configurations), adapter, launch profile, console, browser and per-platform overrides (`[configuration.platform.windows]` and so on).

## Build, debugger, terminal and page {#settings}

| Setting | Used by | What it does |
|---|---|---|
| `build_configuration` | `launch`, `test`, `benchmark`, `build` | Reaches the build system through the provider (`resolve_task_with`, contract 3.37): Cargo's `--profile`, `dotnet`'s `--configuration`, the CMake build folder. Debug builds with it too, and debugs what that build made |
| `adapter` | `launch` and `attach` under Debug | The debug adapter, where a language works with several: `lldb-dap` or `gdb` for C and C++. One that is not installed is refused, not replaced |
| `console` | `launch`, `custom`, under Run | `terminal` runs the program in a terminal of its own, so it can read input |
| `browser` | `launch`, `custom`, `service`, `page` | Opens the page in the person's browser once the program listens. For `page`: the page to debug |

- **Never ignored.** A build system without build configurations refuses one. A setting that a type does not use is a warning in the checks (`unused_settings`), and the form does not offer it.
- **CMake presets** already name their configuration, so they refuse another.
- **In a terminal** the run is still a task: the same trust, limits, environment and masked preview, and **Stop** ends it. Its output stays in the terminal: it is not kept in the Run window or read for problems, secrets are not masked in it, and readiness by output is refused. An agent cannot start one. The debugger keeps using the Debug console, and the preview says so.
- **The page** must be an `http` or `https` address without a user name. For an address on this computer Sorite waits up to a minute until something accepts a connection on that port, so a program that already used the port is taken for yours. Other addresses open when the program starts. Only a start by the person opens a page.
- `console = "none"` of older files reads as `integrated`, which is how it always ran.

## Variables of a project {#project-variables}

`project_env.rs` keeps variables per project (at most 256 projects of a workspace, 128 variables each) in the private file, under the folder and the project's id in it. A damaged entry costs only itself.

- **One place adds them:** the task queue for everything that runs for a project, and the debugger's launch options. What a task or configuration sets itself wins; then the toolchain a configuration asks for; then the project's; then the tools' own.
- **Secrets** are read when something starts. One without a value stops the start and names the variable. Each project has its own entry in the credential store, so two projects' `TOKEN` never meet.
- **Agents** get them as they get a configuration's: names are in the approval, the output is masked, and a change of the variables needs a new approval.
- **Not applied to** language servers, package operations, project evaluation and commands without a project.
- **`.env` files are not read** (P4-037 decision, 2026-12-25): neither values nor names, with or without trust. Names alone tell which services and accounts a project uses, and the file would have to be opened for them. Asking for them would need its own consent, which nothing needs yet.

## Files and precedence

```mermaid
flowchart LR
  S[".sorite/run.toml<br/>(shared, in the folder)"] --> C[combined list]
  P["run-configurations.toml<br/>(private, per workspace)"] --> C
  X["credential store<br/>(Credential Manager, Keychain, Secret Service)"] -.-> R[at run time]
  C --> R
```

- **Shared:** `.sorite/run.toml` in each folder, `version = 1`, one `[[configuration]]` per entry. It can be committed. It never holds a secret value: an environment entry says `secret = "<name>"`, and a value that looks like a secret gets a warning.
- **Private:** `run-configurations.toml` in the user's configuration folder, per workspace: private configurations, the selected and default ids, favourites and order. A private configuration with the same id overrides the shared one and says so.
- **Secrets:** kept in the operating system's credential store through the core's [credential service](./credentials.md) (Phase 3 036), under `run/<name>`. Values are read only when a run starts. The old `run-secrets.toml` is moved into the store once and deleted.

A damaged entry is shown with its error and skipped; the rest of the file still loads. A file written by a newer Sorite, or one that is not valid TOML, is read-only. Saving to a shared file is refused when that file is open with unsaved changes, is a link, or is read-only. Editing, duplicating, renaming (references follow), deleting, reordering, favourites, the default and importing are core operations with the same rules from every frontend.

## Running

```mermaid
stateDiagram-v2
  [*] --> Waiting
  Waiting --> Before: components it starts after are ready
  Before --> Building: debug a target
  Before --> Started
  Building --> Started: build reported the artifact
  Started --> Ready: readiness rule met
  Ready --> Exited
  Started --> Failed
  Waiting --> Cancelled: Stop, or a component it waits for failed
  Started --> Cancelled: Stop
```

- **Preview first.** `run_configuration_preview` shows each component's program, arguments, folder, resolved toolchain installation and environment, with secrets masked. The same checks run at the boundary when the run starts: unknown or invalid configurations, untrusted folders, a missing secret or toolchain, too many lasting components (more than the task limit) and more than one debugged component are refused with a message saying why.
- **One lifecycle.** Every program runs as a task (the shared task runner: trust, limits, supervision, output parsing) or as a debug session (the shared debugger). Frontends never start commands themselves.
- **Readiness.** A component is ready when it has started, when it has exited successfully, when a line of its output contains a given text, or after a delay (at most a minute). Waiting for output or for an exit is bounded: `timeout` seconds per component, default 300, 1 to 3600. Past it the component fails with "not ready within N s", its run is stopped and what waits for it is cancelled. Components with no ordering start together; the order is checked for loops when the configuration is saved.
- **Partial failure is visible.** A failed component shows its reason; components waiting for it are cancelled and never run; the others keep running until stopped. The session summary says how many are running, ready or failed.
- **Stop** ends only the runs and debug session the run session owns. **Rerun** starts the same configuration again as a new session.
- **Secrets** reach the program's environment only. Every value, whatever its length, is masked as `******` in kept task output and in the lines output parsers see, so it never reaches problems, notifications or logs; a long line kept in parts never cuts a value in two. A very short value may mask ordinary text too.
- **Folders.** A custom command runs in its configuration's folder: the folder its `root` label names, else the folder whose `.sorite/run.toml` holds it, with that folder's trust.

## In a service {#services}

A configuration of type `service` uses a [service connection](./platform/services.md#runs). It starts something the service declares, or carries out an action on resources that are there:

```toml
[[configuration]]
id = "worker"
name = "Mail worker"
type = "service"
env = [{ name = "MAIL_PASSWORD", secret = "mail" }]

[configuration.service]
service = "example.farm/farm"
connection = "Build farm"      # a name; without one, the only connection
run = "worker"
settings = { queue = "queue-1", size = "large" }

[[configuration]]
id = "store"
name = "Start the store"
type = "service"

[configuration.service]
service = "example.farm/farm"
action = "start"
resources = ["stores/1"]
until = "healthy"              # or "done", the default
```

| | Starts something (`run`) | Carries out an action (`action`) |
|---|---|---|
| Runs as | A task: output, limits and masking as for every other | An operation, listed in Services |
| Ready | By its component's rule. `ready = "healthy"` waits until the service says that what it created is well | Once it is done, or once its resources are well |
| Stop | Ends the task, then removes what this run created | Cancels what is still going on. What was done stays |
| Cannot be used | Without Execute, unless its type needs less | When it asks each time (removing, running code) |

- **Before launch.** Another configuration can name one in `before`. For an action that is a step which has to succeed; when it fails, what depends on it never starts. A step gets at most 300 seconds.
- **Checked twice:** in the editor against what the service declares, and again when it starts, together with the folder's trust and the connection's permission.
- **A shared file names a connection, never defines one.** On a computer without that connection the configuration says so.
- **Values stay here.** The provider learns the names of the variables, not what they hold.
- **Something can come first.** A service may have to download, build or start something before the command. That is an operation of its own, asked for once and never repeated. When it fails, or nobody knows how it ended, the command does not start.
- **`problems`** (`"colons"` or `"parentheses"`), also for `custom`, names how the command writes problems. A service says which folder inside is which one here; a path that leads nowhere known gets no file.
- **What a run leaves** when Sorite itself ends while it runs is not removed afterwards. It carries a mark that starts with `sorite-`.

## Commands and presentation

All six are in the Run category, in the palette, main menu and toolbar. Every one has access class `Command`.

| Command | Default key | Handled by | Needs |
|---|---|---|---|
| `run.run` (Run the selected configuration, no debugger) | Ctrl+F5 | Core | A trusted folder |
| `run.debug` | None (F5 stays `debug.startOrContinue`) | Core | A trusted folder |
| `run.rerun` | Ctrl+Shift+F5 | Core | A trusted folder |
| `run.stop` | Ctrl+F2 | Core | Something running |
| `run.selectConfiguration`, `run.editConfigurations` | None | The frontend (selector and dialog) | A workspace |

The status item `sorite.status.run` shows the selected configuration and how many sessions run. Changes are reported as the `RunConfigurations` invalidation. The native workbench builds the selector, the dialog and the status item over these APIs (`ide_workbench::model::run_configs`); the WebView is not extended.

## In the native workbench

- **Toolbar.** With configurations, the selector lists them (favourites first) and ends with **Edit Run Configurations…**; Run and Debug start the selected one, and a disabled button's tooltip says why (`Ide::run_selection`). Without any, the selector lists tasks as before and offers the editor. F5 debugs the selected configuration when nothing is being debugged.
- **Editor dialog (U15).** The list on the left with add (a type, or a suggestion from your projects), copy, delete and favourite; the form on the right shows only the fields of the configuration's type, its problems as you type (the core's `runconfig::check`), and what Run and Debug start (the core's preview). Changes stay in the form until **Apply** or **OK**; leaving a changed form asks first. A new configuration is private unless you choose the project's shared file.
- **Secrets.** A secret variable names an entry of the secrets file. Its value is never shown or kept in the form; typing one stores it on Apply, and leaving it empty keeps the stored one.
- **Status item.** The selected configuration and how many sessions run; its tooltip says why it cannot run. Why a configuration cannot start involves trust and toolchain checks, so the workbench works it out again only when the core reports `RunConfigurations`, `Tasks`, `Toolchains`, `Roots` or `Permissions`, not on every frame.

## Limitations

- Debug sessions take the configuration's arguments, variables (secrets masked in the debug console) and working folder, as Run does; a debugger written before provider contract 3.1, or an attach (which joins a running process), refuses what it cannot take before anything starts. Up to four debug sessions run at once (a compound can debug several components); attach joins only your own processes and detaching leaves the process running (019).
- Import reads only Sorite's own format; importers for other tools would read into the same import API.
- A toolchain is `tool` or `tool>=version`; it is resolved to an installation, never a path.
- The limit of four running tasks is provisional (reviewed in P4H-010).
- The WebView lists the new commands but has no selector or dialog (frozen).
- The native dialog sets where a configuration is kept only when it is created; to move one, copy it and delete the other. Per-platform values are kept but edited in the file.

## Amendment 2026-12-23: launched application monitoring and profiler integration

P4-037A projects the actual final resolved launch plan (safe metadata only) and owned run identity into the existing resource sampler and Application Monitor. Include project/runtime/configuration, compound component, elapsed/state, resolved executable, redacted args/cwd and launch environment provenance; never expose credential values or claim wrapper/child changes are observed. Run/Debug/Profile share the monitor, stop/restart through current owners; compatible explicit attached profiling preserves target lifetime. See [resource monitor](./resource-monitor.md#amendment-2026-12-23-launched-application-monitoring-and-profiler-integration). No new run-config owner or implicit attachment.
