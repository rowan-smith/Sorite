---
title: Toolchain management (proposed)
---

# Toolchain management

:::info[Status: proposed design]

Nothing on this page is implemented. It is the design that Phase 3 packages 013A to 013E will build and record as ADRs. Today each language provider searches `PATH` on its own.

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

## Two kinds of requirement

A **project** requirement is what builds, runs, tests and debugs the user's code. A **service** requirement is what a tool on the IDE's side needs in order to run. They are resolved separately.

For example, a C# language server that needs .NET 10 gets .NET 10 in its own process environment. A project that targets .NET 8 keeps building with the SDK its `global.json` selects. The same rule covers a Node-hosted language server beside the project's Node, and the JDK that runs a Java language server beside the project's JDK.

## Safety rules

- Sorite never edits the global `PATH`, shell profiles, the registry or system configuration, and never installs system-wide.
- Nothing is downloaded without consent that names the source. Downloads use HTTPS from hosts listed in the catalogue, and are checked against a pinned SHA-256 and the vendor's signature where one exists. A failed check has no override.
- Archives are unpacked, never executed. Installer scripts are not run. A workspace file can state a version; it can never supply a URL, a script or a trusted path.
- A binary inside a workspace folder is not executed, even to read its version, without that folder's execution permission.
- Installs are staged and renamed into place, journalled, cancellable and recoverable after a crash.
- Everything already installed works offline.

## Launch environment

By default Sorite probes known locations, which covers most version managers without running a shell. Importing the login-shell environment is proposed as an opt-in: it runs the user's own shell once with a fixed command and a timeout, caches the result, and shows it in diagnostics. Whether it should be on by default is an owner decision.

## Provisioning classes

Each tool in the catalogue has a class. The classes below are a first assessment from general knowledge of each ecosystem. Package 013C must verify every entry against the vendor's current terms before it is enabled.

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

One Development Environment view shows, for every project and ecosystem, what is required, what was resolved, where it came from and whether it is healthy, with the same actions everywhere: select, override, install, update, repair, remove, rediscover. Missing or incompatible tools appear as diagnostics that name the tool, the reason and the locations searched.

## Related

- Packages: `/next-impl/phase-3/013A` to `013E`; maturity in Phase 4 package P4-037; hub integration in Phase 5 package P5-010.
- [Language compatibility](../roadmap/language-compatibility.md)
- [Security](./security.md)
