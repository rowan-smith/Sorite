---
title: Language compatibility
---

# Language compatibility

What Sorite supports for each language, and how well that is known. The first version of this page was written during planning on 2026-12-09 from the [known limitations](./limitations.md) and the validation ledgers. Phase 3 package 013E turns it into a record generated from data files, where every implemented or verified cell links to its evidence.

A language is not "supported" because a language server gives completion and diagnostics. Each row below is judged on its own.

## Status values

| Status | Meaning |
|---|---|
| Verified | Implemented and checked with real tools; the platform is stated |
| Implemented | In the product, tested with fixtures or fakes, not yet checked with real tools on the stated platform |
| Partial | Works with the limits stated |
| Unsupported | Not available and not planned in the current roadmap |
| Planned | Scheduled; the package is named |

Unless a cell says otherwise, "Verified" means Linux x86_64 on a development VM or CI runner. No result comes from a physical machine yet.

## Summary

| Dimension | Rust | C# and .NET | Python | Java | JavaScript and TypeScript | C and C++ |
|---|---|---|---|---|---|---|
| Syntax highlighting | Verified | Verified | Verified | Planned (014) | Partial: TypeScript highlighting only; rest planned (015) | Planned (016) |
| Language versions tracked | Planned (013E) | Planned (013E) | Planned (013E) | Planned (014) | Planned (015) | Planned (016) |
| Toolchain discovery | Verified (013D): cargo, rustc, rust-analyzer and lldb-dap resolved only through the shared service; real-tool suite passes with `PATH` reduced to `/usr/bin:/bin` (Linux) | Implemented (013D): SDK, csharp-ls with its own .NET runtime (`DOTNET_ROOT` for the server only), netcoredbg through the service; real tools in CI (extended tier) | Verified (013D): interpreters, Pyright with its Node runtime, debugpy through the service; Pyright suite passes with `PATH` reduced (Linux, Node found through nvm) | Implemented (013A): SDKMAN, jenv, asdf, mise, `java_home`, registry; used from 014 | Implemented (013A): nvm, fnm, Volta, asdf, mise; used from 015 (Node already serves Pyright) | Implemented (013A): system, Homebrew, `vswhere`, `xcode-select`; used from 016 |
| Version files honoured | Implemented (013B, used by providers and tasks since 013D): `rust-toolchain(.toml)`, `.tool-versions`, `mise.toml` | Implemented (013B): `global.json` (version, `rollForward`, `allowPrerelease`; `paths` refused), declared target frameworks and architecture; conditional ones unresolved | Implemented (013B): `.python-version`, `requires-python`, `.venv/pyvenv.cfg`, conda `environment.yml`, `.tool-versions`, `mise.toml` | Implemented (013B): `.java-version`, `.sdkmanrc`, Maven release and toolchains range, Gradle `JavaLanguageVersion.of` as written | Implemented (013B): `.nvmrc`, `.node-version`, `engines`, `packageManager`; `lts` aliases unresolved | Implemented (013B): `CMakePresets.json` compiler names; toolchain files unresolved |
| Managed installs | Guided (013C): rustup only through its own installer | Implemented (013C): .NET SDK 10.0.405 from Microsoft, verified; off until `dotnet` is enabled as a source | Guided (013C): python.org installers | Discover only (013C): no JDK distribution chosen | Implemented (013C): Node.js 26.15.0 from nodejs.org, verified; off until `nodejs` is enabled | Guided (013C): MSVC Build Tools; others discover only |
| Project and build system | Partial: static Cargo discovery; no `cargo metadata` | Partial: static only; conditions and computed properties unresolved; no multi-targeting model | Partial: conventional layouts; build backends not read | Planned (014, P4-009) | Planned (015, P4-009) | Planned (016, P4-009) |
| Evaluated build model | Planned (017, P4-008) | Planned (017, P4-008) | Planned (P4-009) | Planned (P4-009) | Planned (P4-009) | Planned (P4-009) |
| Completion, hover, diagnostics, definition, references, rename | Verified with rust-analyzer | Verified with csharp-ls | Verified with Pyright | Planned (014) | Planned (015) | Planned (016) |
| Outline, breadcrumbs, occurrences | In progress (012) | In progress (012) | In progress (012) | Planned | Planned | Planned |
| Semantic tokens, inlay hints, code lenses, hierarchies, snippets, format on save | Planned (012) | Planned (012) | Planned (012) | Planned (014) | Planned (015) | Planned (016) |
| Solution-wide navigation | Planned (P4-011, P4-012) | Planned | Planned | Planned | Planned | Planned |
| Refactoring beyond rename | Planned (012, P4-014) | Planned | Planned | Planned | Planned | Planned |
| Inspections and analysers | Planned (012, P4-016) | Planned | Planned | Planned | Planned | Planned |
| Build and run tasks | Verified | Verified | Verified | Planned (014) | Planned (015) | Planned (016) |
| Debugging | Verified with a user-installed `lldb-dap`; one session, no attach or conditional breakpoints | Verified in CI only with netcoredbg; same limits | Verified with debugpy; same limits | Planned (019) | Planned (019) | Planned (019) |
| Predictive debugging | Partial: small subset; overflow settings not read | Partial: small subset | Partial: small subset | Planned (020) | Planned (020) | Planned (020) |
| Tests | Partial: task output | Partial: needs the VSTest TRX logger | Partial: pytest needs its JUnit report | Planned (026) | Planned (026) | Planned (026) |
| Coverage | Planned (027) | Planned (027) | Planned (027) | Planned (027) | Planned (027) | Planned (027) |
| Profiling | Planned (033) | Planned (032) | Planned (033) | Planned (032) | Planned (033) | Planned (033) |
| Package management | Planned (028, 029) | Planned (028, 029) | Planned (028, 029) | Planned (028, 029) | Planned (028, 029) | Planned (028, 029) |
| Artifact inspection | Planned (024) | Planned (022) | Planned (025) | Planned (023) | Planned (025) | Planned (024) |
| Framework intelligence | Planned (P4-022) | Planned (P4-020) | Planned (P4-022) | Planned (P4-021) | Planned (P4-021) | Planned (P4-022) |
| macOS and Windows | Core real-tool tests pass on CI runners; desktop workflows unverified | Same | Same | Planned | Planned | Planned |

## Depth notes by language

These notes say what the later packages must establish. They are requirements for the matrices, not claims.

### .NET

The matrix must separate: SDK versions tested; `global.json` resolution including roll-forward and `paths`; target frameworks, including multi-targeting with a model per framework; solution formats (`.sln`, `.slnx`, `.slnf`); MSBuild evaluation of conditions, imports, `Directory.Build.*` and central package management; NuGet restore and navigation; ASP.NET Core, Razor and Blazor; Entity Framework Core. The language server's own runtime is a service requirement and never changes the project's SDK or target framework. The open-source servers differ in depth; Razor tooling in particular may be limited by licence or embedding, and that must be stated if so.

### Rust

Toolchain channels and components from `rust-toolchain.toml`; targets and features; build scripts and procedural macros (which run project code); editions; `cargo metadata` under permission; debugger pretty-printing of Rust types, which the plain LLDB adapter lacks.

### Python

Interpreter and environment kinds (venv, uv, conda, pyenv, Poetry); Python versions tested; type-checker choice and its limits; build backends; pytest and unittest; framework support labelled as static analysis.

### Java

JDK versions and vendors; language level per module; Maven and Gradle versions and import method; annotation processing; Spring.

### JavaScript and TypeScript

Node versions; package managers; TypeScript versions and whether the project's own is used; project references; JSX and TSX; framework language services.

### C and C++

Compilers and versions per platform (GCC, Clang, MSVC); standards; build systems (CMake presets and file API, Meson, Make, compilation databases); cross-compilation; debuggers per platform.
