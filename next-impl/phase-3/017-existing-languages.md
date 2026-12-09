# 017 — Rust, .NET and Python integration improvements

Priority: P1. Depends: 005, 012, 013, 014, 015, 016.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 017 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): ide-languages provider/rust.rs,dotnet.rs,python.rs; ide-core tasks; debugger contracts.

## Implementation requirements

Rust richer Cargo discovery/targets/features, explicit trusted cargo metadata where justified, dependency/source nav, build target/coverage hooks, assembly/LLVM IR/MIR. .NET solution/project selection, trusted MSBuild model and conditional/computed props, SDK/framework/global.json configuration, VSTest and representative Microsoft.Testing.Platform, NuGet, Source Link/PDB navigation where available; evaluate C# provider without gratuitous replacement. Python interpreter discovery venv/uv/conda/pyenv/Poetry where discoverable, project/package metadata, unittest/pytest, coverage and version-aware bytecode. No automatic env creation, installation or project evaluation. Maintain existing 3 real slices; later tasks complete shared capabilities.

## Acceptance and tests

Real Cargo multi-target/features, .NET multi-solution/conditional project and test runner, Python env variants and tests; static discovery executes nothing, explicit richer evaluation gated, missing tools clear. Run existing real fixtures and regressions.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-09

Rust, .NET and Python discovery was moved to the shared toolchain service in 013D; this package must build on it and not reintroduce provider-private discovery. `global.json`, `rust-toolchain.toml` and Python environment selection are resolved by 013B. The trusted MSBuild evaluation started here is completed and generalised in Phase 4 package P4-008; keep its process protocol versioned so it can be reused. Update the Rust, .NET and Python compatibility data in the same commit.

## Amendment 2026-12-09 (b): ecosystem crates

Rust, .NET and Python now live in `ide-lang-rust`, `ide-lang-dotnet` and `ide-lang-python` (013D, proposed ADR 0042, /docs/docs/adr/0042-ecosystem-language-crates.md). Make the improvements there and keep the dependency rules; anything two ecosystems share goes into `ide-language-api` or shared infrastructure, never into a dependency between provider crates.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Runs after Phase 3A Stage B (the PF-010 checkpoint). Commands and settings added by this package are registered through the command registry (PF-007) and declared in the settings schema, not matched in the session; watched manifest names, lens commands and launch environments are declared by the provider (013D amendment); new state changes are reported as invalidations (PF-004). Shared types come from `ide-contracts`. Otherwise unchanged; core-first as the native frontend amendment says.
