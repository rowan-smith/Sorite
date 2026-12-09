# 013D — Development-environment settings and migration of existing providers

**Task identifier:** 013D. **Phase:** Phase 3 (amendment). **Priority:** P0.

## Objective

Put one development-environment page in front of the user and move Rust, .NET, Python, Git and the debug adapters onto the shared toolchain service, removing their private discovery.

## Relevant architectural context

After 013A–013C the service exists but nothing uses it. Three real language slices and the Git provider each carry their own lookup and their own "not found on PATH" messages. Java, JS/TS and C/C++ (014–016) must start on the shared service.

## Dependencies and prerequisites

013A, 013B, 013C, 011 (docked views and commands).

## Existing implementation to inspect or reuse

ide-languages provider/{rust,dotnet,python}.rs discovery and adapter lookup; ide-core toolchains.rs and tasks.rs; ide-vcs git command discovery; session-host commands and wire types; apps/desktop-web settings and status bar; guides/setup-and-capabilities.md.

## Functional requirements

- A unified Development Environment view: per project and per ecosystem the required tools, the resolved installation, origin, version, architecture, health and the explanation; actions to select another installation, set an override, install, update, repair, remove and rediscover.
- Missing or incompatible tools appear as actionable notifications and in the Problems view with the same text and the same actions.
- Rust (cargo, rustc, rust-analyzer, lldb-dap), .NET (SDK, C# server and its own runtime, netcoredbg), Python (interpreters and environments, Pyright or its runtime, debugpy) and Git are resolved only through the service.
- Tasks, run and debug launches receive an explicit, previewable environment built from the resolved installations.
- Old settings that name executables are migrated to overrides.
- The egui fallback gets the shared-core behaviour and a plain list only (ADR 0029).

## Architectural and integration requirements

- Delete provider-private `PATH` searches; keep one implementation. A grep test in CI forbids new direct `PATH` reads outside `ide-toolchains` and ide-process.
- The UI is one data-driven view for all ecosystems; no per-language panels.
- Bridge commands are typed and bounded; install and removal are confirmed natively.

## Performance and resource requirements

- Opening a Rust-only workspace performs no .NET, Python or Node discovery.
- Compare warm startup and time to first diagnostics with the 010 checkpoint numbers and record the difference.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Overrides that point inside a workspace folder need that folder's execution permission and are stored user-locally, never in shareable settings.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new language support.
- No visual redesign (Phase 5 008 refines the page).

## Required automated and manual tests

- Existing real-tool suites for Rust, .NET and Python pass with `PATH` reduced to system directories.
- Vitest and in-page tests for the view, including keyboard use.
- Migration tests for old settings.
- Real-app script: missing tool, install from the local fixture, tool becomes healthy, language service starts without restart.

## Measurable acceptance criteria

- No `find_on_path` call remains outside the shared service and ide-process.
- The .NET 8 project and .NET 10 server fixture works end to end with real tools in the extended tier.
- A desktop-launched build on each OS runs the Rust fixture without terminal environment (recorded as CI-runner or physical evidence).

## Required documentation and ADR updates

- guides/setup-and-capabilities.md rewritten around the page.
- getting-started/prerequisites.md and troubleshooting.md.
- Limitations: remove the `PATH` caveats that no longer hold.
- Compatibility matrices: toolchain rows for Rust, .NET, Python.

## Known risks and limitations

- Behaviour change for users who relied on `PATH` order; precedence is documented and an override restores any choice.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-3.md. Load only the skills named here: language-intelligence, end-to-end-testing, accessibility-testing, documentation.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for 013D to the ledger /docs/docs/roadmap/phase-3-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase3(013D): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-09 (b): extract the provider API and the existing ecosystems into crates

The owner endorsed ecosystem-specific crates before 014 (proposed ADR 0042, /docs/docs/adr/0042-ecosystem-language-crates.md). This package now also extracts them. It is an **architectural extraction, not a rewrite**: move code and tests, keep behaviour, provider ids, manifests, settings and `PROVIDER_CONTRACT_VERSION` unchanged.

Order of work (separate `phase3(013D): …` commits; the task file is deleted only with the last one):

1. **Extract `ide-language-api`.** Move the provider contract and its models out of `ide-languages`: `LanguageId` and definitions, `capability`, `provider/mod.rs` types (`ProviderId`, `CancelToken`, roles and their descriptors), `snapshot`, `task`, the prediction input and output types from `predict.rs`, and the server launch description now in `lsp::ServerConfig` (plain data; the LSP client keeps using it). `ide-languages` re-exports every moved public item so `ide-core`, `ide-schemas`, session-host and the egui app compile with import changes only. Validate the shared types currently coupled to LSP and syntax infrastructure and record what moved and why.
2. **Move Rust, .NET and Python into `ide-lang-rust`, `ide-lang-dotnet`, `ide-lang-python`**, each with its project system, toolchain probes and requirement readers, semantic config, tasks and parsers, debug launch plans, prediction (`*_predict.rs`) and their tests. `ide-languages` keeps the registry and `bundled_providers` composition, with one Cargo feature per ecosystem, all on by default.
3. **Then migrate discovery** to the shared toolchain service as the rest of this package requires, inside the new crates.
4. **Decide `ide-structured`.** Once `ide-languages` depends on the provider crates, `ide-schemas` (which only uses `structured`) pulls them all in. Either extract `ide-structured` or accept the dependency; record the reason and the build-time effect. Do not extract `ide-lsp` or `ide-syntax` unless a provider crate needs the LSP client or syntax internals; record the decision either way.

Dependency rules (ADR 0042): `ide-language-api` depends on no Sorite crate except possibly `ide-text`; an `ide-lang-*` crate depends only on `ide-language-api` and shared infrastructure (`ide-toolchains`, `ide-process`, debug contracts), never on another `ide-lang-*`, `ide-languages`, `ide-core` or UI code; `ide-toolchains` depends on no language crate. Add a CI-run test over `cargo metadata` that fails on a violation.

Not allowed: DLL or shared-library loading, a custom Rust plugin ABI, runtime unloading, or redesigning the contract while moving it. Splitting does not lower memory or startup by itself; keep lazy provider activation and bounded caches as they are.

Additional tests and evidence: the full existing test suite passes unchanged after steps 1 and 2 (same counts, moved paths noted); `tools/ci/test-tiers.toml` and test selection updated so each new crate is classified and a change to one ecosystem selects that crate and its dependants; the fake language server still builds and is found by the lifecycle tests; advisory before/after for clean and incremental build time, binary size, warm startup and idle memory, recorded with environment. Docs: architecture/languages.md (crate layout, "Adding a language"), architecture/components.md if it lists crates, and ADR 0042 updated with what was actually extracted. Load the architecture and rust-engineering skills in addition to those named above.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Requires PF-001 (baseline) and PF-002 (`ide-contracts`) complete before this package starts. `ide-language-api` depends on `ide-contracts` for cancellation, identifiers and the provider header, and defines none of its own; this replaces the rule above that `ide-language-api` depends on no Sorite crate except possibly `ide-text` (it may also depend on `ide-contracts`), and the `cargo metadata` test is written accordingly. Named `ServerConfig` constructors move to their ecosystem crates. The provider contract gains: manifest file names to watch, client-side lens command names, and whether a single file can be debugged; the matching hard-coded lists in `ide-core/src/watch.rs`, `ide-core/src/semantics.rs` and both frontends are removed. Launch environments come from `ide-toolchains`; ecosystem-specific prefixes leave `ide-process`. Record clean and incremental build times for the root workspace and both WebView workspaces before and after, in the same form as the PF-001 baseline (budget B-9). Load the platform-contracts skill.
