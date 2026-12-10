# 0059: One shared toolchain discovery service, probes as data

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint, including the precedence amendment of `4e2f69b` (system folders and `PATH` as one tier, in launch-`PATH` order).
- Date: 2026-12-09
- Builds on [0033](./0033-capability-and-command-contracts.md) and [0042](./0042-ecosystem-language-crates.md); Phase 3 task 013A

## Context

Every language provider searched `PATH` on its own (`find_on_path` in the Rust, .NET and Python providers, task program resolution, the Git provider). A desktop launch has a shorter `PATH` than a terminal, so tools installed by rustup, pyenv, nvm, SDKMAN or Homebrew were missed. Java, JavaScript/TypeScript and C/C++ (014 to 016) would have added three more private searches.

## Decision

- **A new crate, `ide-toolchains`, owns the model and the discovery engine.** It knows tool kinds, installations, origins with a fixed precedence (project, workspace and user overrides; Sorite-managed; version manager; package manager or vendor locator; then system locations and `PATH` as one tier in launch-`PATH` order, amended in 013E), versions, architectures, health and one diagnostic shape. It depends on `ide-process` only for supervised runs. It depends on no language crate (amendment (b) of 013A), so ecosystem crates can contribute to it after 013D.
- **Probes are data.** Each ecosystem ships a versioned TOML probe set (format 1): executables, versioned names, locations (roots with `~`, `$VAR` and `*`, or a vendor locator: a registry key or a fixed program such as `java_home`), and version rules (file, path, then command). Today the files live in `ide-languages` `provider/toolchains/` and `ide-vcs` `git/toolchain.toml`. 013D moves them with their ecosystems. The shared crate has no ecosystem-specific code. It does know the package managers' shared command folders (Homebrew, MacPorts, Nix, Snap, Flatpak, Scoop, Chocolatey, WinGet), which hold tools of every language.
- **The core runs it lazily.** `ide-core` `tool_discovery.rs` activates an ecosystem when projects of its languages are found, when version control starts (Git), or when the toolchain listing is asked for. Discovery runs on a worker, with generations and cancellation, into an immutable snapshot. It runs again on request, and when a version file named by an active probe, or an override file, changes. It never runs on a timer.
- **Nothing in the workspace runs without permission.** A binary inside a workspace folder is never run to read its version unless that folder has execution permission. Launchers (rustup proxies, pyenv shims, `.cmd` wrappers) are never run. Version commands are supervised, take at most 3 s and return at most 64 KiB. Workspace and project override files (`.sorite/toolchains.toml`) are applied only to folders allowed to run programs, and are otherwise reported.
- **The login-shell environment is imported only when asked.** It is off by default (`[toolchains] import_login_shell`). When on, Sorite runs the user's own `SHELL` once with the fixed arguments `-l -c /usr/bin/env -0`, with a 5 s limit and a 1 MiB cap. The result is cached for the session and shown in diagnostics. Only its `PATH` is used for discovery. Values are never logged.
- **Bridge:** `toolchain_list` (read-only; activates every ecosystem) and `toolchain_rediscover`, the `toolchainsChanged` event, and the `toolchains` capability. The page receives labels and paths, never environment values.

## Consequences

- One search order for every language, and the same answer from a desktop launch as from a terminal for tools in known locations.
- Version managers change their layouts. Probes are data with tests per manager, so a layout change is a data change.
- Providers still use their own `find_on_path` until 013D migrates them. Until then, behaviour is unchanged.
- Project overrides rank first for the whole snapshot. Choosing per project is project requirement resolution (013B).

## Alternatives considered

- **Extending `ide-core`.** The core would grow another subsystem, and ecosystem crates (ADR 0042) could not contribute probes without depending on the core.
- **Probes as Rust code per ecosystem.** This is more flexible, but every layout change would need code. Data can be checked, versioned and tested uniformly.
- **Always importing the login-shell environment.** This would find everything a terminal finds. But it runs the user's profile on every start, which can be slow or hang, and has side effects. Known locations cover most version managers without it.
- **Running `tool --version` everywhere.** This is simple, but it spawns many processes at start, and it would run workspace binaries.

## Validation

`ide-toolchains` unit and integration tests (synthetic trees, a fake registry, a fake runner, shell import bounds); `ide-languages` `toolchain_probes` (desktop launch: rustup, pyenv, nvm, user dotnet and SDKMAN found, with no process started); `ide-core` `tool_discovery` (laziness, permissions, overrides, version-file rediscovery); `src-tauri` `toolchains` (bridge). Measurements are in the [Phase 3 ledger](../roadmap/phase-3-validation.md).

## Owner decision at the 013E checkpoint (2026-12-10)

Accepted with the precedence correction of `4e2f69b`: system folders and `PATH` are one tier, in launch-`PATH` order, as in a terminal. Version managers, package managers and managed installs still come first.
