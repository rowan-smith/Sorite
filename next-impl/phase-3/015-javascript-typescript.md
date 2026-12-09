# 015 — JavaScript and TypeScript bundled vertical slice

Priority: P1. Depends: 005, 012, 013.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 015 and global invariants. Skills: language-intelligence,security,integration-testing. Inspect starting points (not exhaustive): ide-languages JS/TS grammar/provider; ide-extensions; shared task/debug services; WebView.

## Implementation requirements

JS/JSX/TS/TSX, package.json, tsconfig/jsconfig references, monorepo workspaces; Node runtime selection, npm/pnpm/Yarn scripts, development servers, imports/module resolution/dependency declarations; TypeScript language service or adapter evaluated; formatting/lint diagnostics, negotiated semantic features. Build/run/test with Jest/Vitest, structured outputs. Node launch/attach and representative browser debug workflow, source maps and generated output. Recognise React/Angular/Vue and representative run/debug using providers; no bespoke full framework engines. Prediction later must respect coercion/getters/proxies/dynamic dispatch/mutation.

## Acceptance and tests

Real TS monorepo plus representative JS/JSX/TSX; completion and cross-project navigation, build/run/test, npm/pnpm/Yarn invocation fixtures, missing runtime and trust, source-map launch plan; framework workflow acceptance and real debugging 019.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-09

Node runtime selection and package-manager discovery come from the shared toolchain service: probes for nvm, fnm, Volta, asdf and mise, system and package-manager installs; requirement readers for `.nvmrc`, `.node-version`, `package.json` `engines` and `packageManager`. The Node that hosts the TypeScript service is a `service` requirement separate from the project's Node; the project's own `typescript` version is preferred for semantics where present and the choice is shown. No private `PATH` search. Update the JS and TS compatibility data in the same commit.

## Amendment 2026-12-09 (b): own ecosystem crate

Implement JavaScript and TypeScript directly in a new `ide-lang-javascript` crate (proposed ADR 0042, /docs/docs/adr/0042-ecosystem-language-crates.md), not in `ide-languages`. It depends on `ide-language-api` and shared infrastructure only (`ide-toolchains`, `ide-process`, debug and test contracts), never on another `ide-lang-*` crate, `ide-languages`, `ide-core` or UI code; the 013D dependency-rule test must keep passing. Register it in `ide-languages` behind its own default-on Cargo feature, and classify its tests in `tools/ci/test-tiers.toml` and test selection in the same commit. Grammar crates for this ecosystem belong to the ecosystem crate unless the shared syntax service needs them for highlighting before activation; record which. No dynamic loading or plugin ABI.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Runs after Phase 3A Stage B (the PF-010 checkpoint). Commands and settings added by this package are registered through the command registry (PF-007) and declared in the settings schema, not matched in the session; watched manifest names, lens commands and launch environments are declared by the provider (013D amendment); new state changes are reported as invalidations (PF-004). Shared types come from `ide-contracts`. Otherwise unchanged; core-first as the native frontend amendment says.
