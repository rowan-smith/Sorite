# 014 — Java bundled vertical slice

Priority: P1. Depends: 005, 012, 013.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 014 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): ide-languages providers/bundled; ide-extensions manifests; shared tasks/debug/test; WebView.

## Implementation requirements

Java standalone, Maven multi-module and Gradle multi-project; JDK discovery/selection/language level, sources/resources/generated files, main classes/targets, dependency navigation. Static discovery first, trusted explicit evaluated build model where needed. Evaluate JDT LS or equivalent, real highlighting/completion/hover/diagnostics/definition/references/format/rename and negotiated advanced features. Maven/Gradle build/run/test, JUnit, structured results, JVM launch/attach plans. Representative Spring Boot recognition/run and available provider intelligence; no full Spring/Jakarta parity. Use contracts for prediction, bytecode/decompile, coverage/packages/profiling in later tasks.

## Acceptance and tests

Real Maven and representative Gradle projects; multi-module completion and definition, build/run/test structured errors, missing JDK/trust/cancel, launch plan. Record provider/version/license and deferred integration package IDs; don't claim real debugger until 019.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-09

JDK discovery, selection and language level come from the shared toolchain service (013A, 013B): contribute probes (JAVA_HOME, `/usr/libexec/java_home`, SDKMAN, jenv, asdf and mise, vendor and package-manager locations, registry) and requirement readers (`.java-version`, `.sdkmanrc`, Maven and Gradle toolchain declarations as declared). The JDK that runs the Java language server is a `service` requirement and must not change the project's JDK or language level. Catalogue entries for a JDK distribution, the language server and the debug adapter need the licence review of 013C. Do not add any private `PATH` search. Update `docs/docs/roadmap/data` compatibility entries for Java in the same commit.

## Amendment 2026-12-09 (b): own ecosystem crate

Implement Java directly in a new `ide-lang-java` crate (proposed ADR 0042, /docs/docs/adr/0042-ecosystem-language-crates.md), not in `ide-languages`. It depends on `ide-language-api` and shared infrastructure only (`ide-toolchains`, `ide-process`, debug and test contracts), never on another `ide-lang-*` crate, `ide-languages`, `ide-core` or UI code; the 013D dependency-rule test must keep passing. Register it in `ide-languages` behind its own default-on Cargo feature, and classify its tests in `tools/ci/test-tiers.toml` and test selection in the same commit. Grammar crates for this ecosystem belong to the ecosystem crate unless the shared syntax service needs them for highlighting before activation; record which. No dynamic loading or plugin ABI.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Runs after Phase 3A Stage B (the PF-010 checkpoint). Commands and settings added by this package are registered through the command registry (PF-007) and declared in the settings schema, not matched in the session; watched manifest names, lens commands and launch environments are declared by the provider (013D amendment); new state changes are reported as invalidations (PF-004). Shared types come from `ide-contracts`. Otherwise unchanged; core-first as the native frontend amendment says.
