---
title: Language capabilities
---

# Language capabilities

Every language goes through the same contract, whether built in or contributed by an extension. Nothing in the editor is specific to Rust or TypeScript.

## Identification

The `LanguageRegistry` maps exact file names and extensions to a `LanguageDefinition`:

| Field | Meaning |
|---|---|
| `id`, `name` | e.g. `rust`, "Rust" |
| `extensions`, `file_names` | e.g. `rs`; `Cargo.lock`. A language may have neither only when it names an analysis provider: it is then reached only as embedded code, such as `regex` |
| `grammar` | Built-in Tree-sitter grammar, if any |
| `server` | Language server command, if any (from the semantic provider) |
| `providers` | Provider ids by role, from the contributing manifest |
| `source` | Built-in or the contributing extension |

Detection looks only at the path, never at contents, and falls back to plain text. Registrations that would steal an existing extension or id are rejected, so an extension cannot silently take over `.rs`.

Built in: plain text and the supporting formats (JSON, YAML, TOML, Markdown, Git files and others). Rust (`rs`), C# (`cs`, `csx`, plus `.sln`, `.slnx`, `.csproj`, `.props` and `.targets` as plain text), Python (`py`, `pyi`, `pyw`), Java (`java`), TypeScript (`ts`, `mts`, `cts`), TypeScript JSX (`tsx`) and JavaScript (`js`, `mjs`, `cjs`, `jsx`), and C (`c`) and C++ (`cpp`, `cc`, `cxx`, `c++`, `h`, `hpp`, `hh`, `hxx`, `ipp`, `ixx`, `cppm`) are bundled extensions, so each can be turned off on its own. (JavaScript and TypeScript were built in until task 015.)

## Providers

Language-specific behaviour lives in **providers**: trusted code compiled into the IDE, named by qualified id and chosen by a language's manifest ([ADR 0015](../adr/0015-language-provider-contracts.md)). Each provider answers one role through a small UI-free interface in `ide_languages::provider`.

| Role | Interface | Bundled providers |
|---|---|---|
| Project | Bounded workspace snapshot → `ProjectDescriptor` (id, root, language, targets) | `sorite.rust/project` (Cargo workspaces, see [Rust](#rust)), `sorite.csharp/project` (solutions, see [C#](#c-and-net)), `sorite.python/project` (packages and tests, see [Python](#python)) |
| Toolchain | → `ToolchainStatus`: found (path, version) or missing (setup guidance); optionally candidates the user can choose from, validation of a choice, and language-server settings for it | `cargo` (with the `rust-toolchain` selection), `dotnet` (with the SDK `global.json` selects), `sorite.python/toolchain` (the interpreter chosen per project), without running them |
| Semantic | → `SemanticConfig` (server, capabilities) | `sorite.rust/rust-analyzer`, `sorite.csharp/csharp-ls`, `sorite.python/pyright` |
| Tasks | Project → `TaskDescriptor` (action: build, check, restore, run, test) → `TaskPlan`: typed `Invocation` (program, args, cwd, env) and an `OutputParser` ([tasks](./tasks.md)) | `sorite.rust/cargo`, `sorite.csharp/dotnet`, `sorite.python/tasks` |
| Debug | `DebugConfig` → `LaunchPlan` (adapter invocation, `adapterID`, the adapter's own launch arguments, and its transport: stdio, a loopback server, or started by the language server) | `sorite.rust/lldb-dap`, `sorite.csharp/netcoredbg`, `sorite.python/debugpy`, `sorite.cpp/native-debug`, `sorite.java/debug`, `sorite.javascript/debug` ([debugging](./debugging.md)) |
| Prediction | Stop (source, paused line, typed locals, limits) → `PredictResult` (values, conditions, unreachable branches, return or failure, or where and why it stops); validates the debugger's values per adapter | `sorite.rust/predict`, `sorite.csharp/predict`, `sorite.python/predict`, `sorite.java/predict`, `sorite.javascript/predict`, `sorite.cpp/predict` ([predictive debugging](./prediction.md)) |
| AI context | id reserved | none yet (tasks 008/019) |

Rules every provider follows:

- **No project code runs.** Discovery reads file names and small manifest files (`Cargo.toml`, `pyproject.toml`, at most 256 KiB). `setup.py` is recognised by name and never executed.
- **Bounded and cancellable.** The workspace snapshot defaults to 4 levels and 20,000 entries, skips build and dependency folders, lists links without following them, and reports when it was truncated. Every call takes a `CancelToken`.
- **Isolated.** An error or panic in one provider is reported for that provider; others still report.
- **Explicit absence.** A role a provider does not offer returns `Unsupported`, which callers show as "not available", not as a failure.
- **Lazy.** `Ide::request_projects` starts discovery on a background worker; opening a workspace does not. Discovery never starts a language service. Changing which languages are enabled re-runs it.

- **Versioned.** Each registration carries a provider header with contract `sorite.language.provider` at the provider's version (`LanguageProvider::contract`, default the current version). A provider written for a newer version is refused with `ProviderError::Contract`.

`PATH` lookups ignore relative entries, so a program inside the workspace is never picked up by accident.

Language servers run under the shared supervision policy (`ide_process::supervision::ServicePolicy::LANGUAGE_SERVER`): at most 3 restarts, waiting 2 s times the restart number (at most 60 s), and a run of 2 minutes resets the count. A server's `window/logMessage` lines and its stderr go to its output channel, `language/<server id>`.

Each document's language server is rooted at the deepest discovered project of its language (or of a language with the same project provider, such as a C file in a C++ project) that contains it, else at the workspace root. Documents of one project share one server ([ADR 0019](../adr/0019-rust-vertical-slice.md)).

When a file is opened from the command line, the folder to open is the nearest ancestor (at most 8 levels) with a marker from an active project provider or a generic marker (`.git`, `package.json`, `tsconfig.json`, `go.mod`).

## Rust

Rust is the first complete slice. You install the tools; Sorite finds them on `PATH` and never downloads anything.

| Feature | How | Needs |
|---|---|---|
| Projects | Static read of `Cargo.toml` files: one project per Cargo workspace, with library, binary, test and example targets per package. Each package also gets a package entry with its edition (inherited from `[workspace.package]` when set there), `rust-version`, whether it has a build script, and its features (declared ones, plus the implicit feature of each optional dependency; the defaults are marked) | Nothing (works before trust) |
| Toolchain | `cargo` on `PATH`; the channel from `rust-toolchain.toml` or `rust-toolchain` is shown, and a missing one gets `rustup toolchain install <channel>` guidance | — |
| Tasks | `cargo build`, `check`, `test`, `fetch` for the workspace; `check --all-features` and `check --no-default-features` when a package has features; each feature checked alone (`check -p <pkg> --no-default-features --features <f>`); build and test per package; run per binary and per example; test per integration test. Task names are checked against the discovered packages, targets and features. Compiler errors, artifacts and test outcomes are parsed from Cargo's JSON and libtest's output | Trust, `cargo` |
| Semantic | rust-analyzer: completion, hover, signature help, diagnostics, definition, references, rename, formatting, code actions ([LSP](./lsp.md)) | Trust, `rust-analyzer` |
| Symbol index | Modules, structs, unions, enums and variants, traits, type aliases, functions and methods (container from `impl` blocks), constants and statics, `macro_rules!` macros, fields; `pub` and `pub(…)` shown. Missing: items macros generate ([symbol index](#symbol-index)) | Nothing (works before trust) |
| Debug | Debugging an executable a Cargo task reported building, with `lldb-dap` (LLVM 18 or newer; `lldb-vscode` before that) | Trust, `lldb-dap` ([debugging](./debugging.md)) |

`cargo metadata` is not run. The static model already gives members, targets, features, editions and build scripts, and `cargo metadata` would run Cargo (reading `.cargo/config.toml`, and resolving dependencies unless `--no-deps`) when a folder opens. rust-analyzer runs it itself in trusted folders, which is what navigation into dependencies and the standard library uses. Generated assembly, LLVM IR and MIR come in [Phase 3 package 024](../roadmap/phase-3.md); coverage in 027.

Set up: install Rust with [rustup](https://rustup.rs), then `rustup component add rust-analyzer`. Through rustup, rust-analyzer follows the project's toolchain selection, so add the component to the toolchain the project pins; otherwise the server stops with rustup's message in the status bar. Cargo tasks set `RUSTUP_AUTO_INSTALL=0`, so a project that selects a toolchain you do not have fails with a message instead of starting a download.

:::info Tested versions
Cargo, rustc and rust-analyzer 1.97.0 (July 2026), on Linux. CI installs the toolchain pinned in `rust-toolchain.toml` plus rust-analyzer for the real-toolchain tests.
:::

## C# and .NET

Modern, cross-platform C# on the .NET SDK. .NET Framework, Unity, MAUI, advanced Razor and F# are out of scope.

| Feature | How | Needs |
|---|---|---|
| Syntax | Tree-sitter C# grammar (`tree-sitter-c-sharp` 0.24, MIT) | Nothing |
| Projects | Static read of `.sln` (text) and `.slnx`, `.csproj` (XML, DTDs refused): one project per folder with solutions, its C# projects as targets with kind (executable, library, test), target frameworks and project references. Project files no solution lists get their own folder's project | Nothing (works before trust) |
| Toolchain | `dotnet` on `PATH`; installed SDKs listed from the `sdk` folder beside it (what `dotnet --list-sdks` prints, without running it); the nearest `global.json` and its `rollForward` policy pick one; a project targeting a newer `netX.Y` than the picked SDK is reported | — |
| Tasks | `dotnet build`, `test`, `restore` for the solution; build per project; `run` per executable; `test` per test project; one task per target framework when a project has several; **Evaluate with MSBuild** for a project with unresolved properties. Microsoft.Testing.Platform test projects run as programs. MSBuild diagnostics, built assemblies (`Name -> path`) and TRX test results (named `Namespace.Class.Method`) are parsed | Trust, the SDK |
| Semantic | [csharp-ls](https://github.com/razzmatazz/csharp-language-server) (MIT, Roslyn-based): completion, hover, diagnostics, definition and the rest of the [LSP features](./lsp.md) | Trust, `csharp-ls` |
| Symbol index | Namespaces, classes, records, structs, interfaces, enums and members, delegates, methods, constructors, properties, events, fields; access modifiers shown. Missing: source-generated members ([symbol index](#symbol-index)) | Nothing (works before trust) |
| Debug | Debugging an assembly a build reported, with [netcoredbg](https://github.com/Samsung/netcoredbg) (MIT) | Trust, `netcoredbg` ([debugging](./debugging.md)) |

Set up: install the [.NET SDK](https://dotnet.microsoft.com/download), then `dotnet tool install --global csharp-ls` and put `~/.dotnet/tools` on `PATH`. Opening a folder never restores packages. `build`, `run` and `test` restore implicitly, as `dotnet` does; `restore` is also its own task. Tasks turn off .NET telemetry and the banner.

Discovery never evaluates MSBuild. A property set under a `Condition`, built from another property, or possibly changed by `Directory.Build.props` is listed as **unresolved** on its target instead of being guessed. Such a project gets an **Evaluate with MSBuild** task. It runs, only when you start it in a trusted folder, `dotnet msbuild <project> -getProperty:… -getResultOutputFile:obj/sorite-evaluation-v1.json` for `TargetFramework(s)`, `OutputType`, `AssemblyName`, `IsTestProject`, `IsTestingPlatformApplication` and `TargetPath`. Evaluation runs the project's MSBuild logic (props and targets files) but builds nothing. When it succeeds the folder is discovered again, and the evaluated values replace the unresolved ones while the result file is newer than the project file; after an edit the target says to evaluate again. The file name carries the protocol version, so a later version (Phase 4 package P4-008 generalises it) can ask for more without misreading this one. Choose a configuration such as Release by adding `-c Release` to a task's extra arguments; adjustments survive rediscovery.

**Microsoft.Testing.Platform.** MSTest.Sdk projects, projects referencing xunit.v3 or TUnit, and projects that set `EnableMSTestRunner` or `UseMicrosoftTestingPlatformRunner` are test applications. From .NET 10, `dotnet test` in its default VSTest mode refuses them, so their test task runs `dotnet run --project <file> -- --report-trx --results-directory <temp>` (`--report-xunit-trx` for xunit.v3; no TRX for TUnit without the TrxReport extension, when results come from the exit status and output). A whole-solution test task that would include one says which projects and how to opt in instead of failing inside MSBuild. When `global.json` sets `"test": {"runner": "Microsoft.Testing.Platform"}`, `dotnet test --solution|--project` is used, with TRX when every test project here writes it with `--report-trx`.

:::info Tested versions
.NET SDK 10.0.115 (Ubuntu package), MSTest.Sdk 4.0.2 (Microsoft.Testing.Platform 2.0.2) and csharp-ls 0.28.0, on Linux. csharp-ls 0.29.0 could not be installed with that SDK ("DotnetToolSettings.xml was not found"). CI installs .NET 10 and csharp-ls 0.28.0 for the real-toolchain tests.
:::

## Python

Python 3 projects with `pyproject.toml`, `setup.py` or `setup.cfg`. Nothing runs when a folder opens: Sorite does not run the interpreter, create environments or install packages.

| Feature | How | Needs |
|---|---|---|
| Syntax | Tree-sitter Python grammar (`tree-sitter-python` 0.25, MIT) for `.py`, `.pyi` and `.pyw` | Nothing |
| Projects | Static read: the distribution from `[project]` (or Poetry 1's `[tool.poetry]`) with `requires-python`, version, build backend, lock files present (`uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile.lock`, `pylock.toml`) and its dependencies (up to 32 listed), import packages (flat or `src` layout), runnable packages (`__main__.py`) and a `tests` or `test` folder. Dynamic metadata, `setup.py` and `setup.cfg` are shown as unresolved | Nothing (works before trust) |
| Interpreter | Chosen per project in the Tasks panel (**Use:**). Offered: `.venv`, `venv` and `env` in the project and up to two parent folders; the environment `UV_PROJECT_ENVIRONMENT` names; the project's Poetry environments; the conda environment `environment.yml` names; then every interpreter the toolchain service found (pyenv, uv, conda, asdf, mise, Homebrew, system, `PATH`). A broken environment (its base interpreter is gone) is shown and cannot be chosen. Without a choice, `PATH` is used | — |
| Tasks | `python -m <package>` per runnable package, `pytest` (results from its JUnit report) and `unittest discover` (results from its verbose output) for the tests folder, all with the chosen interpreter. Tracebacks become problems | Trust, the interpreter; pytest installed in it for the pytest task |
| Semantic | [Pyright](https://github.com/microsoft/pyright) (MIT): completion, hover, diagnostics, definition and the rest of the [LSP features](./lsp.md), with the chosen interpreter's packages | Trust, `pyright-langserver` (Node.js) |
| Symbol index | Classes, functions and methods, module-level assignments. Visibility is not shown (Python has no modifier). Missing: names made at run time ([symbol index](#symbol-index)) | Nothing (works before trust) |
| Debug | Debugging a `.py` file with debugpy's adapter, run by the chosen interpreter. A module inside a `src`-layout package gets `src` on `PYTHONPATH`, as tasks do, so it can import its package | Trust, `debugpy` in the environment ([debugging](./debugging.md)) |

Set up: install Python 3, create an environment yourself (`python3 -m venv .venv`, then install what the project needs), and install Pyright (`npm install --global pyright` or `pipx install pyright`). Open the Tasks panel, pick a Python task and choose the environment under **Use:**. Changing it restarts only the Python server of that project; other servers keep running.

A Poetry environment lives outside the project, in `POETRY_VIRTUALENVS_PATH` or `virtualenvs` in Poetry's cache folder (`POETRY_CACHE_DIR`, else `~/.cache/pypoetry`, `~/Library/Caches/pypoetry` on macOS, `%LOCALAPPDATA%\pypoetry\Cache` on Windows). Sorite finds it the way Poetry 2 names it: the normalised project name, then the first 8 characters of the URL-safe base64 SHA-256 of the project's real folder path, then `-py<version>`. Poetry is not run, and a `virtualenvs.path` set only in Poetry's own `config.toml` is not read. Pipenv and PDM environments outside the project are not found; select their interpreter by path.

The choice is saved in your configuration folder (`toolchains.toml`), per folder and project, never in the workspace. Tasks set `PYTHONDONTWRITEBYTECODE` and turn off pytest's cache, so running tests leaves no files in the project; the `src` folder is put on `PYTHONPATH` for the `src` layout.

Python is dynamic: Pyright cannot see attributes created at run time, and imports that depend on `sys.path` changes or editable installs it does not know about can show as unresolved.

:::info Tested versions
Python 3.13 (with `venv` and pytest 9.1.1), Poetry 2.4.3 and Pyright 1.1.414 on Node.js 22, on Linux. CI installs Python 3.13, pytest 9.1.1, Poetry 2.4.3 and Pyright 1.1.414 for the real-toolchain tests. Version-aware bytecode comes in [Phase 3 package 025](../roadmap/phase-3.md); coverage in 027.
:::

## Java

Maven reactors, Gradle builds and loose `.java` files (crate `ide-lang-java`). Nothing runs when a folder opens: `pom.xml`, Gradle scripts and sources are read as text, so Maven and Gradle never run to discover anything.

| Feature | How | Needs |
|---|---|---|
| Syntax | Tree-sitter Java grammar (`tree-sitter-java` 0.23.5, MIT), in the shared syntax service | Nothing |
| Projects | One project per build: the top `pom.xml` and its `<modules>` (or Maven 4 `<subprojects>`); a Gradle settings script and its `include`d projects, or a lone build script; loose sources outside any build. Targets: each module, each class with a `main` method (Spring Boot applications marked), the Gradle `application` main class, and each module's test sources. Properties, profiles and script-computed values are shown as unresolved | Nothing (works before trust) |
| JDK | Found by the shared probes (`JAVA_HOME`, `/usr/lib/jvm`, SDKMAN, jenv, asdf, mise, `java_home`, the registry). Chosen per project as a `java` program or a JDK folder; a runtime without `javac` is refused. `.java-version`, `.sdkmanrc`, `maven.compiler.release`, the Maven toolchains declaration and Gradle's `JavaLanguageVersion.of(..)` are requirements | — |
| Tasks | Maven `compile`, `test` (also per module), `package`, `exec:java` and `spring-boot:run`; Gradle `build`, `test` (also per project), `run` and `bootRun`; loose files with `javac` (classes go to a temporary folder) and the source launcher. A project's `mvnw` or `gradlew` is preferred. Each task gets `JAVA_HOME` for the JDK the project resolved. Compiler problems, uncaught exceptions and JUnit reports (Surefire and Gradle) become problems and test results with locations | Trust, the JDK, Maven or Gradle |
| Semantic | [Eclipse JDT LS](https://github.com/eclipse-jdtls/eclipse.jdt.ls) (EPL-2.0): diagnostics, completion, hover, definition, references, formatting, rename and code actions across modules. It compiles the project with the project's JDK; its own Java runtime is resolved separately. Its index is kept under the configuration folder (`server-data/jdtls/`), never in the workspace | Trust, `jdtls` (its launcher needs Python 3 and, for 1.64, Java 25) |
| Symbol index | Packages, classes, records, interfaces, annotation types, enums and constants, methods, constructors, fields; access modifiers shown. Missing: annotation-processor output ([symbol index](#symbol-index)) | Nothing (works before trust) |
| Debug | Debugging a class with a `main` method through Microsoft's java-debug plugin (EPL-1.0) inside JDT LS: the server resolves the class path and starts the adapter on a loopback port. Needs a plugin newer than 0.53.1, which listens on every network interface and is refused. Attach is not offered yet; JVM launch and attach plans (JDWP on loopback only) also exist as data | Trust, JDT LS, the java-debug plugin ([debugging](./debugging.md)) |

Set up: install a JDK (for example Eclipse Temurin), Maven or Gradle (or keep the project's wrapper), and JDT LS (unpack its archive into `~/.local/share/jdtls`, `/opt/jdtls`, or a folder named by `JDTLS_HOME`). Choose a JDK in the Development Environment view if the project should not use the one found.

Limits: running one module of a Maven reactor resolves its sibling modules from the local repository, so run `mvn install` once first (the task says so when it fails). Gradle runs only main classes the build names (`application`, Spring Boot). JDT's rename leaves out files with syntax errors.

:::info Tested versions
OpenJDK 21 and 25, Maven 3.9.11, Gradle 8.14.3 and 9.2.0 and JDT LS 1.64.0 on Linux. Gradle must support the JDK it runs on: Gradle 8 does not run on JDK 25. CI installs Temurin 17 and 25, Gradle 9.2.0 and JDT LS 1.64.0 (checksum pinned) for the real-toolchain tests.
:::

## JavaScript and TypeScript

npm, pnpm and Yarn workspaces, lone packages and loose files (crate `ide-lang-javascript`). Nothing runs when a folder opens: `package.json`, `pnpm-workspace.yaml` and `tsconfig.json` are read as text, so no package manager or compiler runs to discover anything.

| Feature | How | Needs |
|---|---|---|
| Syntax | Tree-sitter JavaScript (with JSX), TypeScript and TSX grammars, in the shared syntax service | Nothing |
| Projects | One project per workspace (a `package.json` with `workspaces`, or a `pnpm-workspace.yaml`, and its member packages), per lone package, or per folder of loose files. Targets: each package (with recognised frameworks and the TypeScript it uses), its `main` entry, its development-server scripts (`dev`, `start`, `serve`, `preview`) and its tests (Vitest, Jest or a `test` script). Workspace dependencies and `tsconfig` references link packages. A `tsconfig` that extends a package's configuration is shown as unresolved | Nothing (works before trust) |
| Node.js | Found by the shared probes (nvm, fnm, Volta, asdf, mise, Homebrew, system installs). Chosen per project as a `node` program or a Node folder. `.nvmrc`, `.node-version`, `engines` and `packageManager` are requirements. The package manager is the one `packageManager` names, else the one whose lock file is present, else npm | — |
| Tasks | `install` and every `package.json` script through the workspace's package manager; `tsc -b` and `tsc --noEmit` with the project's own TypeScript (never a global one); Vitest and Jest with their JUnit or JSON reports; single files with `node` (TypeScript through the project's `tsx`, else Node's type stripping). Problems from `tsc`, ESLint's default output and uncaught errors (mapped through source maps to the TypeScript line); test results with failure locations; a development server's address is noted | Trust, Node.js, the package manager, installed packages |
| Semantic | [typescript-language-server](https://github.com/typescript-language-server/typescript-language-server) (Apache-2.0): diagnostics, completion, hover, definition, references, formatting, rename and code actions. It uses the workspace's own TypeScript when installed; its Node is resolved separately from the project's | Trust, `typescript-language-server` |
| Symbol index | TypeScript and TSX: namespaces, classes, interfaces, enums, type aliases, functions, methods and signatures, fields, top-level variables; JavaScript: classes, functions, methods, fields, top-level variables. `export` and accessibility modifiers shown ([symbol index](#symbol-index)) | Nothing (works before trust) |
| Debug | Debugging a JavaScript or TypeScript file with js-debug (MIT) as a DAP server on a loopback port, run by the project's Node; each Node process is a child session. Attach and browser debugging are not offered yet: browser plans for a development server (debugging port on loopback, a temporary profile) and source-map reading exist | Trust, Node.js, js-debug ([debugging](./debugging.md)) |

Set up: install Node.js and the package manager the project uses, run its install (the `install` task does it once the folder is trusted), and install `typescript-language-server` globally (`npm install --global typescript-language-server typescript`).

Limits: Sorite never installs packages by itself. Yarn Plug'n'Play and Bun are not recognised (Bun projects with a `package.json` are treated as npm). Running a TypeScript file without `tsx` needs a Node with type stripping (22.6 or newer).

:::info Tested versions
Node.js 22, pnpm 10, TypeScript 5.9.3, Vitest 3.2.4, Jest 30.2.0 and typescript-language-server 5.3.0 on Linux. CI installs pnpm 10.34.10, TypeScript 5.9.3 and typescript-language-server 5.3.0 for the real-toolchain tests.
:::

## C and C++

CMake, Meson and Make projects, compile databases and loose sources (crate `ide-lang-cpp`). Discovery never runs CMake, Meson, Make or a compiler: build files are read as text, and the exact build model comes only from files a configure wrote.

| Feature | How | Needs |
|---|---|---|
| Syntax | Tree-sitter C and C++ grammars, in the shared syntax service. `.h` is C++ (one extension for both languages; clangd reads either from the compile database) | Nothing |
| Projects | A CMake project (a `CMakeLists.txt` that no other listfile adds), a Meson project (a `meson.build` calling `project()`), a folder with a Makefile and C or C++ sources, a folder with only `compile_commands.json`, or loose sources (each with a `main` is runnable). Before a configure, targets come from the listfiles as written: names built from variables, targets inside `if()` and `find_package`/FetchContent dependencies are shown as unresolved. After a configure, targets, artifacts, include folders and defines come from CMake's File API codemodel or Meson's introspection files. Presets (with architecture) and the compile database (files, standards, compilers, generated sources) are shown | Nothing (works before trust) |
| Compilers | GCC, Clang and MSVC (through `vswhere`), Xcode command line tools, CMake, Ninja, Meson, Make, clangd, clang-format and clang-tidy from the shared probes; LLDB and GDB from the shared native-debug probes. Default: GCC first on Linux, Clang on macOS, MSVC on Windows. A selected compiler is passed to CMake (`CMAKE_C_COMPILER`, `CMAKE_CXX_COMPILER`, its C++ driver beside it) and Meson (`CC`, `CXX`) | — |
| Tasks | CMake configure, build, CTest and run for Debug (`build/`), Release (`build-release/`) and ASan (`build-asan/`, AddressSanitizer and UndefinedBehaviorSanitizer), per target, and per configure/build/test preset; Meson set up, compile, test and run; each explicit Make target; compile, compile with sanitizers and run for loose sources (outputs go to the temporary folder). Problems from GCC, Clang and MSVC; sanitizer reports at the first frame in the project; GoogleTest output and CTest or Meson JUnit results with failure locations; executables from the File API or introspection, never guessed | Trust, a compiler, the build tool |
| Semantic | [clangd](https://clangd.llvm.org) (Apache-2.0 with LLVM exception) with `--clang-tidy`: diagnostics, completion, hover, definition, references, rename, clang-format formatting and code actions (clang-tidy fixes are reviewed like any code action). clangd finds `build/compile_commands.json`, which the Debug configure writes, and keeps its index in `.cache/clangd` | Trust, `clangd` |
| Symbol index | C: functions and prototypes, structs, unions, enums and enumerators, typedefs, macros. C++ adds namespaces, classes, aliases, methods (in-class and out-of-line), constructors and fields. Access sections are not shown. Missing: what the preprocessor or templates produce ([symbol index](#symbol-index)) | Nothing (works before trust) |
| Debug | lldb-dap first, else GDB 14 or newer through its own DAP interpreter (`gdb -i=dap`), launched on an executable a build reported | lldb-dap or GDB 14+ |

Set up: install a compiler, CMake or Meson (with Ninja) and clangd from your system packages, the Xcode command line tools on macOS, or Visual Studio Build Tools with the C++ workload on Windows. Run the Debug configure once so clangd and discovery get the exact model; a successful configure makes discovery run again.

Limits: Conan and vcpkg come later (028, 029). MSVC builds use CMake's Visual Studio generator; Sorite does not create a Developer Command Prompt environment, so Ninja with `cl` needs one started by the user. Make targets are offered as written; what they build is known only to Make, so they report no artifacts. Native register and assembly views come in 024; C and C++ prediction reports undefined and implementation-defined behaviour as unknown ([predictive debugging](./prediction.md)).

:::info Tested versions
GCC 13.3, Clang 18, CMake 3.28, Ninja, Meson 1.3, GoogleTest 1.14, clangd 18 and lldb-dap 18 on Linux. The GDB plan, MSVC and macOS paths are unit-tested only.
:::

## The capability contract

```rust
enum Capability { SyntaxHighlighting, Diagnostics, Completion, Hover, Definition,
                  References, Rename, Formatting, CodeActions }
enum ProviderKind { Syntax, Semantic }
```

`DocumentCapabilities` lists what a document can do right now, split by provider kind. Syntax providers are in process and fast; semantic providers are language servers, gated by trust and profile. When both offer a capability, the semantic provider wins. The status bar shows both separately.

| Capability | MVP status |
|---|---|
| Syntax highlighting | Implemented (Tree-sitter) |
| Diagnostics | Implemented (LSP) |
| Go to definition | Implemented (LSP) |
| Completion, hover, references, rename, formatting, code actions | Reported when a server advertises them; **no UI yet** |

## Semantic facts

What Sorite knows about code is one contract, whoever answers ([ADR 0099](../adr/0099-semantic-fact-model-and-provider-tiers.md), proposed). Language servers are one source among several.

| Confidence | Comes from | Example |
|---|---|---|
| Authoritative | the compiler's own model | a compiler-backed analysis host |
| Derived | a semantic analysis that may be incomplete | a language server's references |
| Approximate | syntax only | a Tree-sitter outline, a manifest parse |
| Textual | text matching | a search hit that may be a comment |

- **Provider tiers.** Each provider declares, per relation, how far it goes: none, live query, indexable export or compiler model. The tier caps the confidence it may claim.
- **Identity.** A symbol keeps a provider's stable id where there is one. Otherwise its id is made from where it was found and holds for one provider generation only; most language servers give no stable id.
- **Freshness.** A fact holds for one file revision and one pair of generations (project model, provider). When either moves, the fact is stale and consumers show the stale state until a new answer arrives.
- **Existing features.** Definitions, references, implementations, call and type hierarchies, outlines, occurrences and workspace symbols map onto facts (`ide_core::facts`) without changing what they show. Results outside every root (dependencies, the standard library) are counted, not expressed.
- **Analysis hosts.** A language whose tools know more than LSP can later export facts through an out-of-process analysis host (`sorite.language.analysisHost` 1.0). This build has the contract and a fake host only.

## Symbol index

Each grammar for a programming language has a **declaration query** (`crates/ide-languages/queries/declarations/<grammar>.scm`): Tree-sitter patterns that capture `@definition.<kind>` on a declaration and `@name` on its name, and `@scope` on a block that only names a container (a Rust `impl`). The queries are data next to the grammar, so an extension's language that names one of these grammars gets its declarations without code. Golden tests (`ide-languages/tests/declarations.rs`) list what each query finds in a sample file.

| Grammar | Declaration query | Visibility from |
|---|---|---|
| Rust | Yes | `pub`, `pub(…)` |
| C# | Yes | `public`, `private`, `protected`, `internal` |
| Python | Yes | — |
| Java | Yes | `public`, `private`, `protected` |
| TypeScript, TSX | Yes (shared) | `export`, accessibility modifiers |
| JavaScript | Yes | `export` |
| C, C++ | Yes (one each) | — |
| JSON, YAML, TOML, Markdown | No | — |

Results are approximate: names are not resolved, and declarations that macros, generators or the preprocessor produce are missing. How the index is kept and merged with language servers is on the [Indexing](./indexing.md#the-symbol-index) page.

## Solution-wide navigation

Usages and implementations are answered across projects by one navigation service in the core (`crates/ide-core/src/navigation.rs`, P4-011). The request goes to the document's own server as before. The project graph (P4-007) then names the projects that depend on the document's project, transitively and bounded (`MAX_FANOUT_PROJECTS` 32). The same request goes to those projects' servers when they are running or starting (`MAX_FANOUT_SERVERS` 8). A server that is not running is never started for a query, and its project is listed as not searched. Answers are merged and de-duplicated by position, bounded by `MAX_RESULTS` (10,000; past that the title says the list is cut), sorted by project, class and file, and published as they arrive. The list carries:

- `searching`: answers still expected;
- `partial`: projects not searched, servers that restarted or failed, or a search stopped early;
- `context`: projects whose explicitly selected configuration or variant (`project.configuration`, `project.variant`) the answering server does not apply. `Ide::semantic_context` reports this per project: a project is applied when its semantic provider honours every selected key (see [Build selection](#build-selection)). Operations that change code on the strength of answers from a project that is not applied refuse (P4-013).

Each result has a class (`Exact` from a language server, or `Approximate` or `Textual`), the project it belongs to (the build target inside a solution with several, such as a .NET solution's projects), and read or write access where the provider reports it. A newer query, an edit of the document or a permission change cancels the outstanding requests. The list it was filling then says that not every project answered. An answer for an older revision is dropped. A file with unsaved changes is not sent to the other projects' servers, which read files from disk; the list says so. A server per project multiplies memory, which is why only servers that are already running are asked; idle unloading (P4-010) applies to them as usual.

Navigation history is a frontend model (`ide_workbench::model::navigation`): places (a file position or a contributed tab, with its group), bounded at 100 and saved in the workspace session (`EditorSession.history`). It follows renames, and places in deleted files are skipped.

## Hierarchies and related navigation

Call and type hierarchies are trees in the core (`crates/ide-core/src/hierarchy.rs`, P4-012). `Ide::open_hierarchy` asks the document's server for the item at the caret (`prepareCallHierarchy` or `prepareTypeHierarchy`), then its first level. Deeper levels are asked only by `Ide::expand_hierarchy_node`, with the node's own server item sent back unchanged. Nothing is inferred from text. The tree keeps its own request tags (as the solution-wide fan-out does), so several expansions can be in flight, bounded by `MAX_IN_FLIGHT` (8; a further expansion is refused, not queued). Bounds: `MAX_NODES` 2,000 per tree, `MAX_CHILDREN` 200 per node (the node is marked cut), `MAX_HIERARCHY_ITEMS` 1,000 per decoded answer. A node whose item (URI, position, name) is one of its ancestors is marked recursive and never expanded. An answer from a server whose generation changed, or after a permission change, is dropped and the node says why. A folder, trust or server reset closes the tree. `reverse_hierarchy` turns the tree round from the same root item.

The location-list commands (`show_hierarchy`, used by the WebView workbench) still work: the decoder now returns the items (`SemanticResponse::CallEdges`, `TypeItems`) and `hierarchy_locations` flattens them for a list. The native window opens the tree instead (`ide_workbench::model::hierarchy`, the right-dock `hierarchy` view, offered only while a tree is open).

**Source origins** (`crates/ide-core/src/source_origin.rs`): `Ide::source_origin(path)` classifies a path by the open roots, the project model's generated source sets, and known dependency locations (Cargo registry and git checkouts, rustup toolchains, Maven, Gradle and NuGet caches, the Go module cache, `node_modules`, `site-packages`, `dist-packages`, `.venv`). It reads no files. A dependency outside every root is read-only: `Ide::edit`, `Ide::sync_replica` (`ReplicaError::ReadOnly`) and `Ide::save` refuse. Vendored dependencies inside a root and generated sources stay editable and are labelled. `Ide::generator_input` reads the first 20 lines of an open generated document for a named input (`source: x.proto`, `Generated from x`) and returns it only when that file exists inside a root.

**Source and test** (`crates/ide-core/src/related.rs`): `Ide::go_to_test_or_source` pairs files by name conventions over the folder listing that Quick Open uses (waiting for it if needed, never walking again), with the same extension, at most 200 results. Results are `Approximate`; tests the test index knows in those files, or in the file itself, are added as `Exact` at their lines. `Ide::show_related_symbols` looks up the exact name at the caret in the symbol index on a worker thread and lists every declaration as `Approximate`.

## Refactoring operations

The catalogue (`ide_language_api::refactoring`, P4-014, ADR 0106) names thirteen operations (`RefactorOp`). Each provider declares a table (`LanguageProvider::refactorings`, or `ServerProvider::with_refactorings`) mapping an operation to a `Mechanism` (`Rename`, `FileRename` through `workspace/willRenameFiles`, `CodeAction { kinds, titles }` matched by prefix, or `None`) with a `Support` level and a note. The tables live in `extensions/languages/*/src/refactorings.rs`, and the compatibility matrix dimension `refactoring-operations` states the same per operation.

`Ide::refactor_availability(doc, op)` (`crates/ide-core/src/refactor_ops.rs`) combines the table, the running server's advertised capabilities (rename provider, code action kinds, file-operation filters) and the selected-context check of P4-013, and returns a reason when disabled. `Ide::refactor` sends rename through `prepareRename`, and every other operation as a code action request scoped to the operation (`ActionScope::Operation`): only the operation's kinds are asked, actions are kept when their kind or title matches the table, and a single match is proposed at once.

**Server commands.** `LanguageProvider::refactor_commands` lists the commands a provider allows, with the server name and minimum version from `serverInfo` (or `LanguageProvider::server_version` when a server reports none; the TypeScript provider reads its installed `package.json`). An action whose only effect is a non-allowlisted command is refused. The client advertises `applyEdit` and answers every `workspace/applyEdit` with `applied: false`; the manager forwards it as `ManagerEvent::ApplyEdit`. The core proposes it for review only while an allowlisted command for that server key and generation is running (60 s, 2 s after the command's answer); anything else is dropped and counted (`Ide::refactor_unrequested_edits`).

**Moves.** `Ide::move_with_references(from, to)` sends `willRenameFiles` to each running server whose filters match the path (globs with literal separators, file or folder), merges the edits, appends a `ResourceOp::Move`, and proposes one semantic change. `didRenameFiles` is not sent after the commit yet.

**Semantic readiness** (contract 3.29, [ADR 0111](../adr/0111-semantic-readiness.md)). A running process is not a complete index. Each provider declares `ServerConfig::readiness`: rust-analyzer a `Status` (`experimental/serverStatus`, `quiescent`), csharp-ls, clangd and typescript-language-server a `Progress` that must end once ("Loading workspace folder", "indexing", "Initializing JS/TS language features"), JDT LS a `Status` (`language/status`, `ServiceReady`), Pyright a `Message` (contract 3.30: the log line "Found N source files"), the Roslyn server `Running` behind its start gate; declared servers `Unknown`. Without a compile database or tsconfig project, clangd and TypeScript never load a project, so project-wide refactoring stays refused there. A further project that opens in a running server is awaited where the provider names it (`ProjectOf`, contract 3.49: the nearest compile database for clangd). Lists of references say when their server was still loading. `lsp/readiness.rs` tracks it per process (`Ready`, `Loading`, `Unverified`, plus an epoch that grows each time the server stops being ready); `LanguageServiceManager::semantic_readiness` reads it and `ManagerEvent::Readiness` reports changes. `crates/ide-core/src/semantic_readiness.rs` refuses project-wide plans unless the server is ready, records the epoch with the request, and drops an answer that arrives in another epoch.

```mermaid
stateDiagram-v2
  [*] --> Starting
  Starting --> Loading: initialised, no ready signal yet
  Starting --> Ready: declared Running
  Loading --> Ready: quiescent / load progress ended
  Ready --> Loading: busy again (epoch + 1)
  Ready --> [*]: restart or context change (new process, new tracker)
```

**Grouped code actions** (contract 3.33). A server may send several actions as one entry with a client-side menu command. A provider declares the commands it knows and how to read them (`LanguageProvider::action_groups`). The core lists the inner actions, resolves the chosen one and proposes its edit for review like any other. An entry of another shape is refused with the reason, never run. Only the Roslyn server's provider has them, for Introduce Local, Introduce Parameter and Fix All.

**Language versions** (contract 3.34). `LanguageProvider::language_version` reports the version a file is written in and where that comes from. Rust reads the package's edition. C# uses the project's `LangVersion` (the evaluated model wins over the project file), else the default of its target framework. The other languages report nothing yet, which is shown as unknown.

`ide_languages::syntax_versions` records for each grammar the newest version whose new constructs were tried, and the constructs it does not understand. Each gap is a snippet the tests parse, so an updated grammar that closes one fails the test until the entry goes. The status bar's language item shows both. Sorite never reports a parser's error as a problem in the code, and structural replace refuses files with such errors, so a gap cannot raise a false problem.

Analysis hosts (Roslyn or JDT workspaces outside their language servers) are not adopted; ADR 0106 records the evaluation and leaves the first slice to an owner decision.

## Cross-language relations

A relation links places on two sides of a language boundary (P4-015, ADR 0107). Providers implement `ide_language_api::relations::RelationProvider`: given one file (its relative path, text and, on demand, the declarations the syntax index finds), they report **anchors**. An anchor is one end of a relation: a kind, an end (`Source` refers, `Target` is referred to), an ecosystem-prefixed key, the text and position of the name, and the evidence in words. Providers are pure: they read only the file they are given, run nothing, resolve no variables, and skip what they cannot resolve (`$(...)`, `${...}`, globs, absolute paths, paths leaving the folder). Output is bounded (4,096 anchors per file, 512 bytes per text).

Kinds and providers:

| Kind | Providers | Joined on | Class |
|---|---|---|---|
| Build reference | Cargo path dependencies and workspace members (`sorite.relations.cargo`, Rust extension), MSBuild `ProjectReference` (`.msbuild`, .NET), Maven `<module>` (`.maven`, Java), CMake `add_subdirectory` (`.cmake`, C++), npm `file:`, `link:` and `workspace:` dependencies (`.npm`, JavaScript) | The referenced folder or file, inside the same open folder; npm `workspace:` by package name | Exact; ambiguous when a key has several targets |
| Generator input | `sorite.relations.generated` (`ide_languages::contracts`): a generated file names its input (protoc's `source:` line, flatc's `x_generated.*` with `x.fbs` beside it, Thrift's `x_types` and `x_constants`) | The contract file | Exact |
| Contract binding | The same provider plus the protobuf, FlatBuffers and Thrift contract providers: declarations in a generated file whose names derive from a contract declaration (exact, nested `Outer_Inner` for protobuf, and the generators' suffixes such as `Builder`, `Client`, `Stub`) | Contract file and declaration name | Approximate |
| Configuration binding | None yet: no framework provider reports typed binding sites | | |

Heuristic providers (`RelationSpec::heuristic`) are excluded from the index; none ship.

**Index.** `crate::indexing::relations::RelationIndexer` stores each file's anchors (family `sorite.index.relations`, schema 1) through the indexing coordinator, under the same switch as the symbol index (`search.symbol_index`). Files over 2 MiB are skipped. Lookups (`RelationLookup`) run on a worker thread and read every stored anchor (at most 500,000) plus the unsaved text of the file asked about, then join anchors with the same kind and key at opposite ends (at most 2,000 edges). Ambiguous targets are sorted nearest folder first.

**Navigation.** `Ide::cross_language_relations` (command `language.showCrossLanguageRelations`) lists the relations of the anchor at the caret, or of the whole file when nothing is anchored there. `find_references` starts the same lookup for the name at the caret and adds the answer to the References list as a separate group (`LocationItem::relation`), sorted after the server's results; a group that arrives before the list waits up to 60 s for it.

**Automation.** `Ide::move_with_references` also asks the index for build references whose target lies in the moved file or folder (`RelationLookup::references_into`, on a worker), and rewrites each one with `rewrite_reference`, keeping its separator style, leading `./`, trailing separator and `file:`-style scheme. A reference is rewritten only when its provider is in `AUTOMATED_PROVIDERS` (measured on the corpus: Cargo, CMake, Maven, MSBuild), it is not ambiguous, its file has no unsaved changes, and its text has no quotes, escapes or entities. Each edit carries the written text as `expected`, so a file that changed since indexing fails the preflight instead of being overwritten. Everything left alone is listed in the proposal's evidence with the reason. A folder move, or a move of a build file a provider reads, is offered when the relation index is on even if no language server takes part. Contract bindings are never edited.

**Rename propagation.** Renaming across a boundary is not automated. Generated code is rewritten by its generator, so a rename belongs in the contract and is followed by regeneration, which Sorite does not run (it would execute workspace tooling). Contract bindings are name matches with derived suffixes, approximate by construction. Build references carry no symbol names. Find References lists the cross-language group so a person can review those places; any rename there is their own reviewed edit.

## Framework modules

Framework intelligence plugs in through language providers (P4-020, [ADR 0109](../adr/0109-framework-module-contract.md), proposed). `LanguageProvider::framework_modules()` returns `ide_language_api::frameworks::FrameworkModule`s; the core (`crates/ide-core/src/frameworks.rs`) holds no framework knowledge.

```mermaid
sequenceDiagram
  participant P as Person
  participant C as Core (owner thread)
  participant W as Worker
  P->>C: Show Frameworks (project)
  C->>W: project files, file listing, unsaved texts
  W->>W: detect per project file
  W->>W: facts per file the detected modules read
  W->>W: resolve links, inspect per unit
  W-->>C: report (marks Search)
```

- **Detection** reads each of the project's project files (its targets' packages, at most 256 KiB each) with the target frameworks and project facts. A package that is a folder (a Maven module, an npm workspace package) is read through the build files modules name in `FrameworkSpec::project_files` (`pom.xml`, `build.gradle.kts`, `build.gradle`, `package.json`). A module answers with a version and evidence, or nothing; a module found in several packages is kept once, with every package's folder as one of its units.
- **Reading by unit**: a detected module reads only the files of the units it was detected in, so a workspace's Vue module does not read its Angular package. Files of other units still give declarations for links.
- **Facts** are read per file by pure modules (no other files, no execution, at most 2,048 facts per file). Each carries a basis: `Convention` (syntax read by the framework's conventions) or `Compiler`. .NET facts are all `Convention` until the ADR 0108 host exists.
- **Links** are resolved by the host from the same files' declarations: type, member and symbol names (`Symbol` takes any declaration, preferring types and callables) and root-relative files (`File`; `..` and absolute paths are refused), preferring the fact's unit (its project file's folder) and, for a bare member name, the same file. Several candidates make an ambiguous link (at most 20 kept); none, an unresolved one with a reason.
- **Findings** come from `inspect`, called once per module and unit.
- **Bounds**: one scan at a time, cancellable; 20,000 files, 1 MiB each, 10,000 facts, 200,000 link declarations. Nothing runs until the person asks. State lives in `SemanticState.frameworks`; the native Frameworks view (`ide_workbench::model::frameworks`) is generic over fact kinds.

.NET modules (`extensions/languages/dotnet/src/frameworks/`): ASP.NET Core (controllers, conventional routes, minimal APIs with groups and API versions, DI registrations, options bindings, launch profiles; finding `aspnetcore/duplicate-route`), Entity Framework Core (contexts, entities, migrations, context registrations) and Razor components and pages (`@page` routes). Each states the versions it was checked with (8 to 11).

Java modules (`extensions/languages/java/src/frameworks/`, P4-021): Spring Boot 3 and 4 (request mappings, beans, injection points, configuration properties and placeholders; finding `spring/duplicate-mapping`) and Jakarta Persistence 3 (entities, relationships, Spring Data repositories). JavaScript and TypeScript modules (`extensions/languages/javascript/src/frameworks/`, P4-021): Node.js packages (scripts and entry points), Express 5, React 19, Angular 22 and Vue 3, each checked against a real fixture. Angular and Vue template intelligence is not provided (their language services need client-side TypeScript forwarding and an HTML language). The user guide is [Frameworks](../guides/frameworks.md).

Python modules (`extensions/languages/python/src/frameworks/`, P4-022): Django 6, Flask 3, FastAPI 0.168 and SQLAlchemy 2, read from tree-sitter syntax; detection reads `pyproject.toml`, `requirements.txt`, `setup.cfg`, `Pipfile` and `setup.py` as text. Rust module (`extensions/languages/rust/src/frameworks/`): Axum 0.8. A package folder is a unit of its own only when it holds a build file a module reads, so a Python import package belongs to the distribution around it.

## Build selection {#build-selection}

A project's explicit selections (`project.configuration`, `project.variant`, chosen with **Select Build Configuration…**) reach its language server through `LanguageProvider::apply_selection(project, selected, &mut ServerConfig) -> Vec<String>` (provider contract 3.21, P4-022, [ADR 0110](../adr/0110-build-selection-reaches-language-servers.md)). The provider changes the launch and returns the keys it honoured; the core uses the same answer for `semantic_context`, so a selection is never reported as applied without the launch changing. A changed selection reaches only that project's service (`selection_changed`), which restarts when its launch changed.

| Provider | Honours | How |
| --- | --- | --- |
| clangd (C/C++) | `project.configuration` | `--compile-commands-dir` set to the preset's `binaryDir` (inherits and `${sourceDir}`-style macros expanded; other macros not guessed) or the built-in `build`, `build-release`, `build-asan`, only when `compile_commands.json` exists there |
| rust-analyzer | `project.variant` | `cargo.features` set to the selected feature (in initialization options and `workspace/configuration`) |
| Roslyn (C#, experimental) | `project.variant` | Every request about a file names the server's own context for that target framework. Nothing restarts |
| Roslyn (C#, experimental) | `project.configuration` | The `Configuration` environment variable at launch, so a change restarts the server |

**What is offered.** A variant is a choice only when its target has more than one, such as two target frameworks. A Gradle module, a Maven module or a TypeScript project reference is its target's only variant: it describes a part of the project and no server can follow it, so it is not listed. An earlier choice stays listed until it is cleared.

**Compilers and runtimes** are chosen as the project's [toolchain](./toolchains.md#project-toolchain), not as a build selection:

| Language | What the choice reaches |
| --- | --- |
| Rust | `cargo`, `rustc` and `rustfmt` of tasks; `RUSTC` and `CARGO` of rust-analyzer |
| C and C++ | CMake, Meson, Make (`CC`, `CXX`), single files and the evaluated model. A build folder made with another compiler is set up again with the settings of the task, because CMake drops them when the compiler changes and Meson keeps the old compiler |
| Java | Programs, Maven and Gradle (`JAVA_HOME`), and the evaluated Gradle model, which reports the JDK it ran on |
| JavaScript and TypeScript | Files and package scripts. The TypeScript service runs on its own Node.js and takes the nearest `tsconfig.json`, so it has nothing to select |

Everything else is not honoured and labelled so. Inactive code reaches the editor two ways: diagnostics tagged `Unnecessary` (`DocumentDiagnostic.unnecessary`) and clangd's `textDocument/inactiveRegions` notification (the client capability is offered at `initialize`; `ManagerEvent::InactiveRegions`, kept as `OpenDocument.inactive`, version-checked and moved through edits). Both draw as `DecorationKind::Inactive` on decoration layer 5.

**Several builds of one file** (contract 3.38, `ServerStartup::context`, `crates/ide-languages/src/lsp/contexts.rs`). A provider can name the server's request that lists a file's builds, and the build that is wanted. The host asks once for each open file, and again after the server reloads its projects. Requests about the file wait for that answer and then carry the server's own entry unchanged. A file that is not in the wanted build is answered with the server's default.

Only the Roslyn server reports *verified*, and only for the target framework: at least one open file is in the selected build according to the server ([measurements](../adr/0108-dotnet-intelligence-architecture.md#stage-1-context)). csharp-ls has no way to select either, so both stay labelled there.

**Pull diagnostics.** rust-analyzer reports its own diagnostics (type errors, inactive code) only on `textDocument/diagnostic`, and the Roslyn language server reports all of its diagnostics that way. For servers in `PULL_DIAGNOSTICS_SERVERS` (these two) the client offers pull diagnostics, pulls after each open and change and on `workspace/diagnostic/refresh`, keeps at most one pull in flight per document (a change meanwhile asks again on the answer; a pull unanswered after 30 s is given up) and merges the pulled report with the server's pushed diagnostics (`cargo check`) into one event, so neither replaces the other. Other servers keep pushing; offering pull to them is a separate change.

**Server extensions.** `rust-analyzer/expandMacro`, clangd's `textDocument/switchSourceHeader` and `textDocument/documentLink` are semantic operations (`ExpandMacro`, `SwitchSourceHeader`, `DocumentLinks`). The first two are not advertised, so the client marks them under `experimental` by the `serverInfo` name at `initialize`; menus list them only where `Ide::server_extension_available` says the server answers.

## Syntax analysis

- Grammars are compiled into the binary. A grammar's highlight query is compiled the first time a file of that language opens, then cached.
- One background syntax worker owns every parser and tree. The UI posts a rope snapshot (a cheap, structure-sharing clone) and the coordinates of each edit; the worker applies edits only when they continue its tree's revision exactly, otherwise it parses from scratch. Results are tagged with the revision they describe.
- Highlights are queried only for the window around the lines being drawn and reduced to non-overlapping spans of theme-independent classes (`keyword`, `function`, `type`, `string`, …). Themes map classes to colours.
- Limits protect responsiveness and memory; see [lazy loading and resources](./lazy-loading.md#syntax-analysis-limits).

## SQL and in-process analysers

SQL has no language server. Its diagnostics, outline, folding, keyword completion and formatting come from an in-process analyser in the bundled `sorite.sql` extension, under limits the core enforces. The bundled `sorite.regex` extension checks regular expressions inside annotated strings of other languages, for the Rust engine only, and has a [playground](../guides/regex-playground.md). See [language analysers](./language-analysers.md).

## Crate layout

Since Phase 3 task 013D ([ADR 0042](../adr/0042-ecosystem-language-crates.md)):

- `ide-language-api` holds the contracts: language ids, capabilities, the provider roles and their models, `ServerConfig`, `ResolvedTools`, and small support helpers. It depends only on `ide-contracts`.
- One crate per ecosystem holds its providers, prediction interpreter, probe file, requirement readers and named server configuration: `ide-lang-rust`, `ide-lang-dotnet`, `ide-lang-python`, `ide-lang-java` (014), `ide-lang-javascript` (015) and `ide-lang-cpp` (016). They depend on the contracts and shared infrastructure (`ide-toolchains`), never on each other, `ide-languages`, the core or UI code; `crates/ide-extensions/tests/source_layout.rs` enforces this ([ADR 0078](../adr/0078-extension-source-layout.md)).
- `ide-languages` keeps the registry, grammars, the LSP client, structured formats and the composition of the bundled providers, one Cargo feature per ecosystem (`rust`, `dotnet`, `python`, `java`, `javascript`, `cpp`, all on by default). `ide-schemas` uses it without any ecosystem feature, so the structured-format code was not split into its own crate.
- Providers never search `PATH`: the host passes the installations the toolchain service resolved (`ResolvedTools`); see [toolchains](./toolchains.md#consumers-as-built-013d).

All crates are statically linked; there is no dynamic loading of language modules. Lower memory and faster startup still come from lazy activation and bounded caches, not from the split.

## Adding a language

- **Declaratively** (no code): an extension can map file extensions to a new language id and reuse a built-in grammar. See [extensions](./extensions.md).
- **With a new grammar**: add the grammar crate to `ide-languages`, a `GrammarId` variant and a registry entry. Grammars are C code; review licence and maintenance first.
- **With providers**: create an `ide-lang-*` crate against `ide-language-api` (its `prelude` has what a provider needs), give it a `probes.toml` for its tools, requirement readers for its version files and the named `ServerConfig` (with the runtimes and variable prefixes the server needs), add it as an optional dependency and feature of `ide-languages`, register it in `bundled_providers` and `PROBE_FILES`, and name the providers from a bundled manifest. Add the crate to `tools/ci/test-tiers.toml` and the test selection. A language server is a semantic provider. [Profiles](./profiles.md) can still limit which servers start.

## Experimental language servers

A semantic provider may declare itself an alternative to another one (`LanguageProvider::experimental`, provider contract 3.25): its id, the provider it replaces, and the title and description shown under **Experiments**. It is off until the person turns it on (`experiments.language_servers` in the user settings; a workspace cannot set it).

- The registry gives a language one semantic provider at a time, so a project never has both servers.
- When the choice changes, running servers of the old kind stop first. The new server starts only after the old process has ended, also when the old one ignores shutdown.
- Everything else is unchanged: trust, supervision, limits, idle shutdown and the stale-answer rules apply to both.

The only one today is Microsoft's Roslyn language server for C# (`extensions/languages/dotnet/src/roslyn.rs`). `open_project` turns the project model into the message it needs: `solution/open` for one solution, or `project/open` with every project (at most 500) when the folder has none or several.

### Server extensions and query facts {#server-extensions}

Provider contract 3.27 lets a provider name one read-only extension of its server (`ServerExtension` in `ServerStartup`). The only one is `Sorite.Roslyn.dll` (`extensions/languages/dotnet/roslyn`), which gives the [LINQ Inspector](../guides/linq-inspector.md) its compiler facts ([ADR 0108 stage 2](../adr/0108-dotnet-intelligence-architecture.md#stage-2-results)).

```mermaid
sequenceDiagram
    participant P as Person
    participant C as Core
    participant S as Syntax worker
    participant L as Language server
    P->>C: Inspect LINQ Queries
    C->>S: read the text
    S-->>C: names (approximate)
    C->>L: load the extension (first use only)
    C->>L: hello
    L-->>C: extension, contract and compiler versions
    Note over C: refuse unless all are the tested ones
    C->>L: queries of this document
    L-->>C: facts, target framework, checksum of the text
    Note over C: drop unless revision, generation and checksum match
    C-->>P: facts replace the approximate list
```

- **Where the file comes from:** `server-extensions` in the configuration folder or beside the application. A path inside an open folder is refused, also through a link.
- **Failure:** a version that was not tested, a missing handler, an exception, an answer over 4 MiB or a place outside the text gives no compiler facts and a reason. The server and its other answers go on.
- **Bounds:** 500 queries a file, 100 operators a query, one request at a time, and 60 s because the first one loads the extension.
- **Facts:** `QueryFact` belongs to the semantic fact model (ADR 0099). A bound operator is a `References` fact with its documentation id as the symbol. Facts read from names carry no symbol and no type, which `QueryFact::claims_fit_confidence` enforces.
- **When an operator runs** is not compiler knowledge. It comes from the documented contract of the standard operators, kept in one table (`Operators.cs`) that `roslyn/behaviour` checks by calling every operator of the installed .NET. A method of your own is "not established" unless its source is an iterator.
