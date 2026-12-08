# 014 — Java bundled vertical slice

Priority: P1. Depends: 005, 012, 013.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 014 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): ide-languages providers/bundled; ide-extensions manifests; shared tasks/debug/test; WebView.

## Implementation requirements

Java standalone, Maven multi-module and Gradle multi-project; JDK discovery/selection/language level, sources/resources/generated files, main classes/targets, dependency navigation. Static discovery first, trusted explicit evaluated build model where needed. Evaluate JDT LS or equivalent, real highlighting/completion/hover/diagnostics/definition/references/format/rename and negotiated advanced features. Maven/Gradle build/run/test, JUnit, structured results, JVM launch/attach plans. Representative Spring Boot recognition/run and available provider intelligence; no full Spring/Jakarta parity. Use contracts for prediction, bytecode/decompile, coverage/packages/profiling in later tasks.

## Acceptance and tests

Real Maven and representative Gradle projects; multi-module completion and definition, build/run/test structured errors, missing JDK/trust/cancel, launch plan. Record provider/version/license and deferred integration package IDs; don't claim real debugger until 019.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
