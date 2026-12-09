# 013A — Shared toolchain model, discovery and launch environment

**Task identifier:** 013A. **Phase:** Phase 3 (amendment). **Priority:** P0.

## Objective

Give Sorite one language-independent service that finds SDKs, compilers, runtimes, language servers, debug adapters and supporting tools, so that the IDE works when launched from the desktop and no language module searches `PATH` by itself.

## Relevant architectural context

Today every provider calls `find_on_path` and reads the process `PATH` (ide-languages `provider/bundled.rs`, `rust.rs`, `dotnet.rs`, `python.rs`; ide-core `toolchains.rs`, `tasks.rs`; ide-vcs `provider.rs`; `lsp/client.rs`). A desktop launch has a shorter `PATH` than a terminal, so tools installed by rustup, pyenv, nvm, SDKMAN or Homebrew are missed. This package is brought forward ahead of 014–017 so that Java, JS/TS and C/C++ never grow their own discovery.

## Dependencies and prerequisites

005 (capability contracts), 013. Blocks 013B–013E and 014–017.

## Existing implementation to inspect or reuse

crates/ide-core/src/toolchains.rs (existing interpreter listing); crates/ide-languages/src/provider/{mod.rs,bundled.rs,rust.rs,dotnet.rs,python.rs}; crates/ide-core/src/tasks.rs program resolution; crates/ide-vcs/src/provider.rs; crates/ide-process (spawn, environment, redaction); docs/docs/architecture/toolchains.md (proposed design).

## Functional requirements

- A typed model: tool kind (SDK, compiler, runtime, language server, debug adapter, build tool, package manager, formatter or linter, profiler, VCS client), installation (identity, version, architecture, root, executables, origin, health) and origin (explicit override, Sorite-managed, version manager, package manager, system location, `PATH`).
- Declarative discovery probes contributed per ecosystem: standard OS locations, package-manager locations (Homebrew, apt and dnf prefixes, Scoop, winget, Chocolatey), version managers (rustup, pyenv, conda, uv, nvm, fnm, Volta, SDKMAN, jenv, asdf, mise), vendor locators (Windows registry, `vswhere`, `xcode-select`, `/usr/libexec/java_home`, the dotnet install locations).
- Explicit executable and installation-directory overrides per user, workspace and project, validated and shown with their source.
- Several versions and architectures of one tool are all listed; nothing is silently picked when two fit equally.
- Launch-environment resolution: record how Sorite was started, and offer an opt-in, cached, time-limited import of the login-shell environment with its result visible in diagnostics.
- Version identification by reading metadata files first; running `tool --version` only for binaries outside the workspace, supervised and time-limited.
- Rediscovery on request and on relevant watcher events (version files, managed install directory), never on a timer.
- One diagnostic shape for missing, broken, wrong-architecture and inaccessible tools, with the locations that were searched.

## Architectural and integration requirements

- Proposed new crate `ide-toolchains` with no dependency on ide-languages; justify it against extending ide-core in the ADR.
- Providers contribute probes and requirements as data through the capability contracts of 005; no provider-specific code in the shared crate.
- Discovery runs on a worker with generations and cancellation, like ide-core `vcs.rs`; results are immutable snapshots.
- `find_on_path` stays as one probe (origin `PATH`), lowest in precedence after explicit overrides, managed and version-manager installs.
- Bridge: read-only commands for listing and diagnostics, one event for change; contract digest updated.

## Performance and resource requirements

- Cold discovery for one ecosystem is lazy: it starts when a project of that ecosystem is detected or the settings page is opened.
- Results are cached in memory per session and the non-secret snapshot may be persisted with a version; the cache is bounded per tool kind.
- Record discovery wall time and spawned-process count on the development VM for an empty and a fully provisioned machine.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- A binary inside a workspace folder is never executed for identification without that folder's execution permission.
- Shell-environment import never runs workspace files; it runs the user's own login shell with a fixed command, a timeout and bounded output, and is off until the user enables it.
- Environment values are treated as secrets in logs and AI context.
- Sorite never edits the user's `PATH`, shell profile or registry.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Windows: registry and `vswhere` probes, `.cmd` and `.bat` shims, per-user and machine installs, x64 and arm64.
- macOS: Homebrew on both prefixes, Xcode command-line tools, universal and single-architecture binaries, Rosetta.
- Linux: distribution prefixes, Snap and Flatpak-exported tools are reported as found but possibly confined.
- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No downloads or installation (013C).
- No project requirement resolution (013B).
- No settings UI beyond what the bridge self-test needs (013D).
- No migration of existing providers yet (013D).

## Required automated and manual tests

- Unit tests for every probe against synthetic directory trees and fake registries.
- Property test for precedence ordering.
- Integration test: a fake tool tree outside `PATH` is found; a workspace-local binary is not run without permission.
- Shell import: timeout, oversized output, failing shell, non-interactive shell.
- Windows cross-check with the gnu target; real macOS and Windows runs in the extended tier.
- Manual: desktop launch on each OS lists the same tools as a terminal launch.

## Measurable acceptance criteria

- With `PATH` reduced to system directories, rustup, a pyenv Python, an nvm Node and a user-local dotnet are still found on Linux in an automated test.
- Every diagnostic names the tool, the reason and the searched locations.
- No provider is changed in behaviour yet; all existing tests pass.
- Discovery spawns no process for an ecosystem the workspace does not use.

## Required documentation and ADR updates

- Proposed ADR (next free number): shared toolchain service, crate boundary and shell-environment policy.
- docs/docs/architecture/toolchains.md moved from proposal to described behaviour for the parts delivered.
- docs/docs/roadmap/limitations.md.
- Phase 3 spec section 013A status.

## Known risks and limitations

- Version managers change layouts; probes must be data, versioned and tested per manager.
- Shell import is slow or hangs with heavy profiles; hence opt-in, cached and time-limited.
- Sandboxed package formats may hide tools from Sorite.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-3.md. Load only the skills named here: architecture, rust-engineering, security, cross-platform-testing, unit-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for 013A to the ledger /docs/docs/roadmap/phase-3-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase3(013A): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-09 (b): ecosystem language crates

The owner endorsed splitting language implementations into ecosystem crates (proposed ADR 0042, /docs/docs/adr/0042-ecosystem-language-crates.md); the split itself happens in 013D. For this package: `ide-toolchains` must not depend on `ide-languages`, a future `ide-language-api` or any `ide-lang-*` crate. Define probes and requirement readers so that ecosystem crates can contribute them through `ide-toolchains`' own types, without the toolchain crate knowing any ecosystem. Ecosystem-specific probe code written here may live in `ide-languages` provider modules for now; 013D moves it with its ecosystem.
