---
title: Toolchain management
---

# Toolchain management

:::info[Status: discovery implemented; the rest proposed]

Discovery (013A, [ADR 0059](../adr/0059-shared-toolchain-discovery.md)) and requirements with resolution (013B, [ADR 0060](../adr/0060-requirement-roles-and-resolution.md)) are implemented; see [Discovery as built](#discovery-as-built) and [Resolution as built](#resolution-as-built). Managed installs (013C, [ADR 0061](../adr/0061-managed-tool-installations.md)) and the Development Environment view with the provider migration (013D) are implemented too; see [Consumers as built](#consumers-as-built-013d).

:::

## What it is for

Open a project, see what it needs, see what is installed, approve any downloads, and start working. This must hold when Sorite is started from the desktop, where `PATH` is shorter than in a terminal.

## Parts

```mermaid
flowchart LR
  P[Probes<br/>per ecosystem, data] --> D[Discovery]
  D --> S[Installed snapshot]
  V[Version files<br/>in the project] --> Q[Requirements]
  S --> R[Resolution]
  Q --> R
  O[Overrides] --> R
  R --> U[Providers, tasks, debug]
  C[Verified catalogue] --> I[Managed installs]
  I --> S
```

- **Discovery** lists installations of SDKs, compilers, runtimes, language servers, debug adapters, build tools and package managers. It looks in explicit overrides, Sorite-managed installs, version managers, package-manager and operating-system locations, and lastly `PATH`. Several versions and architectures are all listed.
- **Requirements** are read statically from files such as `rust-toolchain.toml`, `global.json`, `.python-version`, `.nvmrc`, `.java-version` and `.tool-versions`.
- **Resolution** picks an installation for each requirement and explains the choice, or explains why none fits.
- **Managed installs** are user-local, verified downloads that the user approves.

## Discovery as built

- **Crate.** `ide-toolchains` holds the model (`model.rs`), the probe format (`probe.rs`), discovery (`discover.rs`), architecture detection from file headers (`arch.rs`: ELF, Mach-O including universal, PE; Rosetta and Windows on Arm emulation), the machine description (`host.rs`), launch environment and shell import (`launch.rs`), and override files (`overrides.rs`). It depends on no language crate.
- **Probes.** One TOML file per ecosystem: `rust`, `python`, `dotnet`, `javascript`, `java`, `cpp` and `native-debug` in `ide-languages` `provider/toolchains/`, and `git` in `ide-vcs`. They cover rustup, pyenv and pyenv-win, conda, uv, nvm, fnm, Volta, SDKMAN, jenv, asdf, mise, Homebrew, the Windows registry, `vswhere`, `xcode-select`, `/usr/libexec/java_home` and the .NET install folders. Package managers' shared command folders (Homebrew, MacPorts, Nix, Snap, Flatpak, Scoop, Chocolatey, WinGet) and the system's `/usr/bin` are searched for every tool that may be on `PATH`, before `PATH` itself.
- **Precedence.** Project, workspace and user overrides, then Sorite-managed, version manager, package manager or vendor, then system folders and `PATH` together. Within that last tier the launch `PATH` order decides, as in a terminal: a folder the user put before `/usr/bin` wins over the system copy, and system folders missing from `PATH` (a desktop launch) come after it (changed in 013E: CI showed a `setup-python` interpreter losing to `/usr/bin/python3`). Otherwise a newer version comes before an older one. If two installations are equal, nothing is picked silently (`Choice::Ambiguous`); an exact version picks the one installation named for it (rustup's `1.97.0-…` toolchain beside `stable` at the same version).
- **Versions.** Read from a metadata file first (`release`, `multirust-channel-manifest.toml`, `pyvenv.cfg`…), then from the installation path, and only then by running the tool. A run is supervised, takes at most 3 s, reads at most 64 KiB, and is never done for launchers or for binaries inside a workspace folder without execution permission.
- **Health.** `ok`, `confined` (Snap or Flatpak), `broken` (not executable, dangling link), `wrong architecture`, `inaccessible`. Missing tools get a diagnostic that names the tool, the reason and up to 12 places searched.
- **Components (P4-037).** A probe can list what an installation has beyond its executable (`[[tool.component]]`): an id or a family (`target:*`), what it is for, paths that prove it, the systems it applies to, whether every project needs it, and advice. `components.rs` looks at those paths and nothing runs. A path that depends on an unknown version or an unset variable claims nothing. Launchers are not checked. `judge` adds what a project's chosen installation lacks to its problems; advice is text, and a name from a project file enters it only when it is plain letters, digits, `-`, `_` and `.`.
- **A tool that runs and fails** at telling its version is `broken`. One that timed out or could not be started is not, because that can pass.
- **When it runs.** An ecosystem activates when projects of its languages are found, when version control starts (Git), or when the toolchain listing is opened. It runs again on request and when a probe's version file (`.python-version`, `rust-toolchain.toml`, `global.json`, `.nvmrc`…) or an override file changes. It never runs on a timer. A newer run cancels an older one; results are immutable snapshots.
- **Remembered reads.** What a program printed (a `--version`, a `reg.exe query`, the login-shell import) is reused by later runs while the program file is unchanged (size and modification time), so activating another ecosystem or changing a version file does not start the same programs again. A failed or timed-out read is reused for 5 minutes, so a broken tool is not started on every run. Rediscovering on request (the toolchain view's button) and a finished installation forget everything and run every probe. A registry change made outside Sorite (a new Python installed) is therefore seen after rediscovering on request or restarting.
- **Bounds.** 512 roots per tool, 1,024 entries per folder, 4,096 installations, 16 commands per run, 1 MiB per metadata file, 64 KiB per override file and 64 overrides per file, 256 folders with override files. When a bound is hit, the snapshot is marked truncated.
- **Overrides.** User overrides are set in settings (`[[toolchains.override]] tool, path`). Workspace and project overrides are set in `.sorite/toolchains.toml` (`[[override]] tool, path`, relative to that folder). Folder files are applied only where programs may run, and are reported otherwise. An override that does not point at the tool is a diagnostic, never a silent fallback.
- **Launch environment.** Sorite records whether it was started from a terminal or the desktop. The login-shell import is off by default (`[toolchains] import_login_shell = true` turns it on). It runs `SHELL -l -c /usr/bin/env -0` once, for at most 5 s and 1 MiB, and only its `PATH` is used. Sorite never edits `PATH`, profiles or the registry.
- **Bridge.** `toolchain_list` and `toolchain_rediscover`, and the `toolchainsChanged` event.

## Two kinds of requirement

A **project** requirement is what builds, runs, tests and debugs the user's code. A **service** requirement is what a tool on the IDE's side needs in order to run. They are resolved separately.

For example, a C# language server that needs .NET 10 gets .NET 10 in its own process environment. A project that targets .NET 8 keeps building with the SDK its `global.json` selects. The same rule covers a Node-hosted language server beside the project's Node, and the JDK that runs a Java language server beside the project's JDK.

## Resolution as built

```mermaid
flowchart LR
  F[Version files<br/>read statically] --> Q[Requirements<br/>per project]
  S[Snapshot<br/>from discovery] --> R[resolve: pure]
  C[Saved choice<br/>user config] --> R
  Q --> R
  R --> E[Choice + explanation<br/>+ problems]
```

- **Readers.** These files are read on a worker, at most 256 KiB each:
  - Rust: `rust-toolchain(.toml)`.
  - .NET: `global.json`, and `TargetFramework(s)`, `PlatformTarget` and `RuntimeIdentifier` as declared.
  - Python: `.python-version`, `requires-python`, a literal `python_requires` in `setup.py` (never run), `.venv/pyvenv.cfg`, conda `environment.yml`.
  - Node: `.nvmrc`, `.node-version`, `package.json` `engines` and `packageManager`.
  - Java: `.java-version`, `.sdkmanrc`, Maven `maven.compiler.release` and the toolchains `<jdk><version>` range, Gradle `JavaLanguageVersion.of(…)` as written.
  - Shared and C/C++: `.tool-versions`, `mise.toml`, and the `CMakePresets.json` compiler names.

  Version files are looked for from the project folder up to its workspace folder, never above it. Conditional or computed values are *unresolved* and explained.
- **Constraints.** Exact, prefix, ranges (npm, PEP 440 and Maven syntaxes become the same comparisons), channel (`stable`, `nightly`), and .NET roll-forward (`disable`, `patch`, `feature`, `minor`, `major` and their `latest` forms, with the 100-wide feature band).
- **Order.** An override, then the user's choice for that project and tool, then the best fit: the newest version that fits, or what roll-forward picks. Launchers come last. Two equally good candidates are shown as ambiguous, never picked silently.
- **Deciding file.** Per tool, a dedicated version file decides before `.tool-versions` or `mise.toml`, which decide before manifest ranges. The rest are checked against the choice, and disagreements are listed as problems.
- **Compatibility.** A choice built for another architecture than the project's declared target is reported.
- **When.** Files are read the first time the requirements are asked for, and again when one of them changes. Resolution is computed on request from the latest snapshot.
- **The host that runs decides (.NET).** An SDK or runtime counts only if it belongs to the `dotnet` a terminal would run: the first on the task `PATH`, symlinks followed (so `/usr/bin/dotnet` is `/usr/lib/dotnet/dotnet`). A newer SDK under another .NET root (`~/.dotnet` that is not on `PATH`) is listed as a problem that names both hosts, never chosen. Then, in trusted folders only, that host is asked: `dotnet --version` runs once in each project folder (bounded: 32 at a time, 20 seconds each, 256 remembered), keyed by the host's file stamp and the chain of `global.json` files up to the root of the file system. Its answer confirms or replaces the static choice; if it refuses (an SDK pin it cannot meet), its own text becomes the problem, redacted and at most 24 lines. Untrusted folders show the static choice marked as not confirmed.
- **Services.** `Ide::resolve_service` resolves an IDE-side tool's need without looking at any project's choice. `Ide::service_environment` gives only that process the installation's folder on `PATH` and the probe's variables (`DOTNET_ROOT`, `JAVA_HOME`).
- **Bridge.** `toolchain_requirements` lists each project's requirements with the constraint in words, the choice, the explanation, problems and the candidates. `toolchain_select` chooses a listed candidate by index, and refuses a stale list.

## Safety rules

- Sorite never edits the global `PATH`, shell profiles, the registry or system configuration, and never installs system-wide.
- Nothing is downloaded without consent that names the source. Downloads use HTTPS from hosts listed in the catalogue, and are checked against a pinned SHA-256 (and the vendor's own published checksums where the catalogue asks). A failed check has no override.
- Archives are unpacked, never executed. Installer scripts are not run. A workspace file can state a version; it can never supply a URL, a script or a trusted path.
- A binary inside a workspace folder is not executed, even to read its version, without that folder's execution permission.
- Installs are staged and renamed into place, journalled, cancellable and recoverable after a crash.
- Everything already installed works offline.

## Installation as built

Package 013C ships the installer in `ide_toolchains::install` and runs it from the session. Decisions are in [ADR 0061](../adr/0061-managed-tool-installations.md).

```mermaid
flowchart LR
  P[Plan] --> C{Native confirmation<br/>or remembered source}
  C --> D[Download to cache<br/>resume, 2 at a time]
  D --> V[Verify SHA-256<br/>and vendor list]
  V --> U[Unpack to staging<br/>bounded, no links out]
  U --> M[Write manifest]
  M --> R[Rename into place]
  R --> F[Rediscover]
```

- **Catalogue.** `crates/ide-toolchains/catalogue.toml` is data shipped with Sorite: tool, versions, platforms, URL, SHA-256 (and the vendor's SHA-512 for .NET), size, licence and a dated licence review. A workspace can never add entries or URLs. Updates arrive with Sorite releases; there is no network refresh yet.
- **Sources are off by default.** `[toolchains] sources = ["nodejs", "dotnet"]` in the user's settings turns a source on. Which sources are on by default is an owner decision. Each download is still confirmed natively, naming the host, size, licence, destination and verification, unless the user ticked "Don't ask again" for that source. That choice is kept in `<config>/toolchain-consent.toml` and can be revoked in the Toolchains view.
- **Layout.** Tools go to `<data>/toolchains/<tool>/<version>-<arch>[-libc]/`, downloads to `<cache>/downloads/<sha256>`. Staging, trash, journal and lock folders sit beside the tools. Nothing else is written. [Where these folders are](#managed-storage).
- **Discovery.** Probes reach managed tools through `$SORITE_TOOLCHAINS` with `origin = "managed"`. A folder counts only if its manifest is there. The manifest is written before the folder is renamed into place, so an interrupted install never appears.
- **Jobs.** Install, repair (re-verify and replace) and remove run on worker threads, with progress, cancellation and at most four jobs. Removal is refused while a program runs from the tool, whichever window or terminal started it. Linux tells this from the running programs' open files. On Windows the move fails. On macOS only this window's language services are checked.

| Tool | Class | Source | Verified |
|---|---|---|---|
| Node.js 26.15.0 | Download | nodejs.org | MIT. SHA-256 pinned from `SHASUMS256.txt` and checked against it at install time |
| .NET SDK 10.0.405 | Download | builds.dotnet.microsoft.com | MIT on Linux and macOS, .NET Library License on Windows. SHA-512 from the vendor's `releases.json` and a pinned SHA-256 |
| Python | Guided | python.org | The vendor ships installers that change the system |
| rustup | Guided | rustup.rs | Installs through a script that edits shell profiles |
| MSVC (`cl`) | Guided | Visual Studio Build Tools | Needs licence acceptance, which Sorite never automates |
| Java | Discover only | — | No distribution chosen yet (owner decision) |

Licences were read on 2026-12-09. Every other tool stays discover-only until it is catalogued and reviewed.

### Where managed tools are kept {#managed-storage}

Changed in P4-037. Tools and downloads were first kept beside the settings, which follow a person to other machines on Windows and are often backed up on Linux.

| System | Tools | Downloads |
|---|---|---|
| Linux | `$XDG_DATA_HOME/sorite/toolchains` (`~/.local/share/…`) | `$XDG_CACHE_HOME/sorite/downloads` (`~/.cache/…`) |
| Windows | `%LOCALAPPDATA%\sorite\toolchains` | `%LOCALAPPDATA%\sorite\downloads` |
| macOS | `~/Library/Application Support/sorite/toolchains` (unchanged) | `~/Library/Caches/sorite/downloads` |

With a chosen configuration folder (`SORITE_CONFIG_DIR`), everything stays in that folder.

**Moving earlier installations** (`install::relocate`):

- It happens when Sorite starts, before anything can run from the old place. Each installation is moved with one rename, so it is always complete and in one place. Nothing is copied, unpacked or downloaded.
- An installation stays where it is while a program runs from it, while another window changes it, when the new folder is on another disk, when the folder is a link the person made, or when the version is in both. The settings say why. Discovery, repair and removal work there, and the next start tries again.
- Choices of a tool, and overrides set in Sorite, are changed to the new path. An override written by hand in `settings.toml` is followed where it is used; the file is not changed.
- One notice names the new folder, because a program of the person's own may use the old one.
- A kept download is taken over when a repair needs it, and checked against its hash as always.
- An earlier Sorite does not look in the new folder. Going back to one means installing the tools again.

**Kept downloads** let a tool be repaired without the network. Those of an installed tool are never deleted on their own. One that no installed tool came from, such as that of a removed version or half a download, goes after 30 days, the next time a tool is installed or removed. The settings show their size and **Delete Downloads**. Files another window is downloading are spared.

## Launch environment

Discovery probes known locations, which covers most version managers without running a shell. Importing the login-shell environment is opt-in (`[toolchains] import_login_shell`, Unix): it runs the user's own shell once with a fixed command and a timeout, caches the result, and shows it in diagnostics.

## Consumers as built (013D)

Nothing outside `ide-toolchains` (discovery) and `ide-process` (which builds a child's environment) reads or searches `PATH`; `crates/ide-toolchains/tests/path_lookups.rs` fails on a new lookup and names two exceptions with reasons (the WebKit sandbox preflight, and a task's own command looked up on the `PATH` the service built for it).

- **Providers** receive `ResolvedTools` in `ToolchainRequest` and `DebugConfig`: every usable installation of the language's ecosystems, best first, with the project's resolved choice (version files, selections, overrides) in front. When the discovery snapshot does not cover the ecosystem yet, a quick discovery that only lists folders and reads files (nothing runs) stands in.
- **Tasks, run and debug launches** get a `TaskEnvironment`: the resolved tools' folders, then the launch environment's `PATH`. The page previews it (`toolchain_environment`) before anything runs.
- **Language servers.** A server named by its program is resolved by tool id. Its own runtimes (`ServerConfig.runtimes`: `node` for Pyright, `dotnet-runtime` for csharp-ls) are resolved as service requirements, independent of any project's choice; `PATH` and the probe's service variables (`DOTNET_ROOT`) go to that server only. Ecosystem variable prefixes a server needs (`CARGO_`, `RUSTUP_`, `DOTNET_`…) are declared by its ecosystem crate (`ServerConfig.inherit_env`), not listed in `ide-process`. When a newer snapshot changes a failed or crashed server's launch, it starts again without a restart of the IDE. A server follows the same precedence as any tool, so version managers come before `PATH`: with rustup's `rust-analyzer` component installed, a different `rust-analyzer` earlier on `PATH` is not used unless it is an override (`[[toolchains.override]]` or the view's Choose file). Before 013D the first one on `PATH` was used.
- **Git** is found through the Git probes (`ide_vcs_git::command::find_git`), with the user's overrides.
- **Overrides** come from `[[toolchains.override]]` in `settings.toml` and from the Development Environment view, which keeps its own in the user's `toolchains.toml` so the IDE never rewrites the hand-edited settings file. A path inside an open folder needs that folder's execution permission, checked when it is set and again by discovery.
- **Migration.** A Python interpreter chosen before the service (the `[[project]]` entries of `toolchains.toml`) becomes the service's per-project selection of `python` once discovery lists it (`LanguageProvider::selection_tool`; since P4-037 both lists always hold one choice); one discovery does not list (an environment outside the probes) stays the provider-validated choice it was.

### One toolchain per project {#project-toolchain}

Built in P4-037. A language whose toolchain provider has a `selection_tool` (`python`, `java`, `node`, `rustc`) has one choice per project, whichever page it is made on; `select_toolchain` and `select_project_tool` write the same choice to both lists of `toolchains.toml`.

- **One rule.** `effective_toolchain` is the person's choice, else `default_toolchain` (contract 3.38: what the project's own files give, such as `.venv`), else nothing, which leaves it to the resolved tools. It comes first in `ResolvedTools`, so `PATH`, home variables (`JAVA_HOME`) and providers follow it. `toolchain_folders` adds what activation would put on `PATH`; activation scripts never run.
- **No silent replacement.** Every launch goes through `launch_toolchain`. A choice that is missing or broken is an error that asks for another one, even where the project has a healthy environment of its own.
- **Tools of one installation.** `LanguageProvider::toolchain_tools` (contract 3.39) names the tools that come with a chosen toolchain. For Rust these are `cargo` and `rustfmt`: they are taken from the chosen compiler's folder, unless the person chose them separately.
- **A change** marks the evaluated model and a resolved dependency graph out of date, stops an evaluation in progress, drops previewed package plans, and restarts only that project's language service when its launch differs.
- **States** (`toolchain_use`): not used, from the next start, out of date, applied (the process was started with it), verified (the tool itself reported it, `REPORTED_TOOLCHAIN`). Whether a language service follows the toolchain is asked of its launch, not assumed: Node.js for the TypeScript service is the service's own.

### What a folder needs {#folder-needs}

Built in P4-037. `Ide::workspace_setup` summarises the open folders by language: toolchain, build tools, language service and debugger, each with a state (missing, a problem, ambiguous, undecided, ready). `project_setup.rs` knows no ecosystem; it combines what others already answer:

| Need | From |
|---|---|
| Toolchain | The projects' requirement files; without any, the language's toolchain provider |
| Build tools | The programs the project's own tasks would start, resolved but never run |
| Language service, debugger | The language's server and debug provider, with the probes |
| Notes | Files that could not be read, and `LanguageProvider::build_limits` (contract 3.40), such as Bun |

- **When files are read.** Once projects are found, on a worker, without a page being open. Discovery then looks only for these projects' ecosystems. Asking for the summary starts no program of the folder and downloads nothing; the notice asks no tool for its version.
- **Projects with members.** The manifests of a solution's projects or a build's modules are read too (at most 256). Of several minimum versions the highest decides. .NET runtimes install side by side, so each one is a need of its own.
- **Undecided is not missing.** A version the files compute is reported as unknown and causes no notice.
- **Loose files.** A project without a manifest or a task asks for nothing.
- **One notice** for each set of open folders, and only for toolchains and build tools.
- **While files are read again** the page keeps what it listed, so the controls below do not move.

`tools/perf/corpus.py setup` compares the summary with expectations written by hand ([corpus](../development/dogfooding.md#running-it)).

## Provisioning classes

Each tool in the catalogue has a class. The table below is the first assessment from general knowledge of each ecosystem. The verified entries are in [Installation as built](#installation-as-built); the rest must be reviewed against the vendor's current terms before they are catalogued.

| Class | Meaning |
|---|---|
| Managed | Sorite may download it from the vendor and install it user-locally after approval |
| Guided | The vendor's own installer or licence acceptance is required; Sorite links to it and rediscovers afterwards |
| Discover only | Sorite finds and uses an existing installation; it cannot provide one |

| Ecosystem | Tool | Expected class | Notes to verify |
|---|---|---|---|
| Rust | Toolchains, rust-analyzer | Managed through rustup's distribution channels | rustup itself ships as an installer script; prefer its static binaries |
| Rust and native | LLDB debug adapter | Discover only or managed from LLVM releases | Platform packaging differs |
| .NET | SDK and runtimes | Managed from official release metadata with hashes | Do not run the install script |
| .NET | Open-source C# language server and debugger | Managed | Microsoft's proprietary debugger and C# Dev Kit components are licensed for Microsoft products only and are not usable |
| Python | Interpreters | Managed from standalone builds, or discover | Environments are created only on request |
| Python | Type checker, debug adapter | Managed | Pylance is proprietary and not usable; the Node runtime for a Node-based checker is a service requirement |
| Node | Runtime, TypeScript service | Managed | Prefer the project's own TypeScript where present |
| Java | JDK | Managed from an open distribution | Some vendor JDKs restrict use; discover only |
| Java | Language server, debug adapter | Managed | Licence is copyleft-compatible; confirm notices |
| C and C++ | clangd, clang-format, clang-tidy | Managed from LLVM releases | |
| C and C++ | GCC, GDB | Discover only | System packages |
| C and C++ | MSVC, Windows SDK | Discover only, guided install | Proprietary; found with `vswhere` |
| C and C++ | Xcode command-line tools | Discover only, guided install | Apple licence |
| All | Git | Discover only, guided install | |

## Interface

One data-driven Development Environment view (`apps/desktop-web/src/workbench/Toolchains.tsx`) shows, for every project and ecosystem, what is required, what was resolved, where it came from and whether it is healthy, with the same actions everywhere: select, override, install, repair, remove, rediscover, and the task environment preview. Missing or incompatible tools appear in the Problems view and as notices with the same text and actions. The native workbench, the default desktop IDE, shows the same data in Settings → Build → Development Environment, including the override picker. User guide: [language setup](../guides/setup-and-capabilities.md).

## Related

- Packages: `/next-impl/phase-3/013A` to `013E`; maturity in Phase 4 package P4-037; hub integration in Phase 5 package P5-010.
- [Language compatibility](../roadmap/language-compatibility.md)
- [Security](./security.md)

## Amendment 2026-12-23: analyser feature ownership and selectable runtimes

Extend existing per-project selection, not a second interpreter manager. Distinguish implementation (CPython/PyPy), actual version (e.g. 3.12/3.13/3.14), environment/manager (Conda, uv, Poetry, pyenv, venv), executable identity and service-host runtime. P4-037 makes project evaluation, analysis, run/debug/test and other consumers honour selected context, with explicit overrides labelled and verified application. Preserve lexical venv path and safe approved environment activation; no implicit installs/hooks or silent fallback. See [adaptive hybrid intelligence](./adaptive-hybrid-intelligence.md#analyser-feature-ownership-and-selectable-runtimes).

## Amendment 2026-12-23: discovery-first optional tools and language-version fallback

Owner-approved distribution/provisioning direction: **bundle the integration, not every external tool**. Ship the shared editor, native intelligence and supported provider adapters/contracts, UI, bounded readers and minimal essential runtime dependencies. Do not bundle SDKs, compilers, language servers, debugger executables or profiler collectors by default. A bundled exception requires demonstrated necessity, licence/redistribution/security/size review and owner approval. Preserve current bundled core/extension roles; do not remove working features or require network for basic editing.

Extend existing ADRs 0059/0060/0061, discovery, pure resolver, catalogue, installations and Development Environment. For each provider dependency declare role (project or IDE service), tool id, feature, required/optional status, supported versions and ABI/OS/arch, service-host runtime, provenance, acquisition class (bundle/download/guided/discover-only), licence review and evidence. Dependencies activated only when their feature is requested or an authorised readiness policy needs them. Opening a repository performs bounded lazy discovery and presents required, detected, selected, missing, incompatible, optional and unsupported tools with reasons; start editing immediately. Offer a reviewed installation plan, individual or grouped selection and skip; never provision the entire language ecosystem automatically. Profiler tools are optional until profiling is explicitly requested; discover runtime built-ins first (e.g. compatible JDK JFR, Python cProfile, Node CPU/heap facilities), then compatible existing tools, then managed/guided availability. Do not claim every backend works on every OS.

Resolution refinement: retain explicit valid override/saved selection, project version/roll-forward constraints, provider-specific compatibility pins and separate service runtime before origin preference. Among otherwise compatible eligible installations prefer developer-installed/project-declared tools over downloading or choosing another managed copy, then existing managed installation; do not defeat version requirements, workspace trust, environment identity or existing dedicated toolchain selection. For IDE services choose reviewed/pinned compatible versions, not arbitrary newest binaries. Explain origin, compatibility and ambiguity; never silently replace a user's selected tool or use workspace binaries without execution permission. Provider and project versions are independently selectable. A missing incompatible server/collector leaves native editing ready and affected feature unavailable with remediation. Respect disabled providers.

Extend the reviewed catalogue and probes for analysers, debug adapters, profilers, converters and their service-host dependencies, first the six existing ecosystems. Inventory actual distribution artifacts and platform support, licences (including transitive/runtime payloads), checksums and supported acquisition classes. No unsupported claim, implicit package-manager execution, remote install script, global PATH/registry mutation, system-wide install or privilege elevation. Preserve opt-in sources, per-source remembered consent/revocation, reviewed repository catalogue, pinned hashes, atomic staged extraction and offline use (ADR 0061). Catalogue network refresh, installer publication, signing and redistribution remain gated. Existing installed versions usable offline; optional pre-provisioned/offline packs assessed at P4H-015, not built here.

Durable machine-local, user-scoped managed store, separate from roaming preferences and disposable temp: target Windows %LOCALAPPDATA%/Sorite/toolchains, Linux XDG_DATA_HOME/sorite/toolchains (default ~/.local/share), macOS ~/Library/Application Support/Sorite/toolchains; resolve through existing platform-directory service, not hard-coded paths. Cache archives in platform cache root; staging on same filesystem as destination; private temporary captures separate. Existing implementation under &lt;config&gt;/toolchains remains until a reviewed recoverable migration is delivered. Preserve valid old manifests, selections, hashes, offline availability, locks and rollback; do not duplicate payloads or remove old data before verified success. Version/platform/architecture/libc key and content-addressed downloads; share immutable installs across workspaces, never per-project copies by default. User-visible disk usage, repair, update/pin/rollback, remove and cleanup only managed files, leases for language services, running apps/tasks/debug/profile/conversion and other active users across windows; never evict a pinned/leased version or delete external installs. Cache quota/age/retention and explicit cleanup; incomplete installs recover safely. No new package manager or updater.

P4-037 owns discovery/provisioning maturity, version selection and storage migration design/implementation with tests; P4-037A consumes optional profiler dependencies; P4H-010/011 measure lifecycle, disk/cache and cleanup; P4H-015 minimal distribution/offline design, P4E-001/900 extension dependency conventions, P5-010 unified UX. See [adaptive hybrid intelligence](./adaptive-hybrid-intelligence.md) for language-version fallback. This is an approved planning amendment; current catalogue coverage/layout and redistribution rights still require verification.

## Amendment 2026-12-24: probes follow their extensions (EM-011)

An ecosystem's probes run only while an enabled extension provides one of its languages (`languages` in the probe set), and Git's only while the Git extension is enabled (EM-008, EM-009). Every bundled probe set names its languages, so no ecosystem is probed for a disabled extension; a disabled extension's ecosystem stops being probed at once and its findings leave the listing at the next discovery (tests `extension_disable` and `extension_git`).
