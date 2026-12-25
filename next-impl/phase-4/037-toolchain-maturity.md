# P4-037 — Toolchain and environment maturity

**Task identifier:** P4-037. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Complete the development-environment experience on top of the Phase 3 toolchain service: health checks, environment configuration, build-system discovery and all six ecosystems.

## Relevant architectural context

Phase 4 spec 16. Phase 3 013A–013E deliver discovery, resolution, managed installs, settings and migration; 014–016 add Java, JS/TS and C/C++ on it. This package closes what remains after P4-001's reconciliation.

## Dependencies and prerequisites

Phase 3 013A–013E; P4-008, P4-009.

## Existing implementation to inspect or reuse

The proposed `ide-toolchains` crate as delivered; the Development Environment view; catalogue contents.

## Functional requirements

- Health checks per tool: executable runs, version matches, required components present (for example Rust components and targets, .NET workloads, JDK tools, MSVC components, Python packages for adapters), with repair guidance.
- Environment-variable configuration per project and per configuration with preview and secret handling.
- Build-system discovery (Cargo, MSBuild, Maven, Gradle, npm, pnpm, Yarn, CMake, Meson, Make, Ninja) through the same service.
- "Open unfamiliar repository" flow: detect ecosystems, show requirements, resolve or offer approved installs, start services, all from one summary.
- Catalogue coverage reviewed for every supported ecosystem with current licence checks.

## Architectural and integration requirements

- No ecosystem-specific UI; one summary model.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No container or remote toolchains (P4-038, P4-039).

## Required automated and manual tests

- Clean-machine and existing-environment scenarios per OS in the extended tier or manually, recorded as VM or physical.
- Missing, incompatible and broken tool matrices.
- Offline.

## Measurable acceptance criteria

- For each corpus repository the summary lists correct requirements, compared with a hand-written expectation file.
- No download occurs without approval in any scenario.

## Required documentation and ADR updates

- guides/setup-and-capabilities.md.
- Compatibility matrices: toolchain rows complete for all languages.

## Known risks and limitations

- Component-level checks vary by vendor and version.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, cross-platform-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-037 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(037): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: settings pages under Languages and frameworks and Build, execution and deployment (U16).** Health-check findings are notifications with actions.

## Amendment 2026-12-18: P4-001 reconciliation

Defects carried from Phase 3 to triage here: Build and Test pick the first task of a kind (for example CMake's ASan configuration or the npm `test` script) instead of asking or remembering a choice; jdtls 1.64 on JDK 21 writes an incubator warning to stdout, which breaks the LSP header (JDK 25 works), so IDE-service JDK selection or output filtering belongs to the health checks.

## Amendment 2026-12-23: analyser feature ownership and selectable runtimes

Complete per-project runtime/environment selection using existing toolchains. Python first: discovered CPython 3.12/3.13/3.14 and other installed versions, compatible PyPy, system/venv/Conda/uv/Poetry/pyenv, explicit path; distinguish implementation, version, manager, identity and architecture. Preserve existing supported discovery, fix documented Python evaluated-model first-environment mismatch so evaluation, Pyright, run/debug/test/profile/REPL/package operations use chosen context where applicable. Explicit run overrides labelled; no silent fallback from explicit selection. Verify bounded approved interpreter/import-path probes, safe Conda environment plan (including Windows), lexical venv path, missing/moved env, selected/requested/applied/verified, context invalidation and affected service restart preserving unsaved text. Test two different versions/environments and mismatch/revocation on supported OSes; record actual compatibility, no unsupported claim. Extend shared selection to Rust/.NET/Java/Node/TS/C/C++ contexts and separate service host runtime. No automatic install/activation hook/network or global PATH change. See /docs/docs/architecture/adaptive-hybrid-intelligence.md.

## Amendment 2026-12-23: carried from P4-026 (debug adapters)

P4-026 delivered tracepoints, Python module launch, loopback endpoint attach and source labels ([ledger](../../docs/docs/roadmap/phase-4-validation.md#p4-026-carried)). The remainder needs debug adapters that are not available, so it moves here, where adapter health checks and provisioning live. The requirements and acceptance of the P4-026 amendments (2026-12-11, 2026-12-16 D2, 2026-12-16 hot reload) apply unchanged:

- **Real Java debugging and stepped Java prediction:** a java-debug release after 0.53.1 with the token handshake, a reviewed pinned source build, or an alternative adapter with verified containment. Loopback only and adapter authentication are never weakened.
- **Hot reload and hot swap** per runtime (.NET Hot Reload, JVM HotSwap, JavaScript live editing), capability-negotiated, never an invented universal request; unsupported runtimes say so, and a refused or partial apply is reported as such.
- **Java attach** (JDWP on loopback) and **Node.js attach** under `ide_core::attach`; **browser debugging** through js-debug; child-process following beyond the existing `startDebugging` children.
- **Visualisers contributed as data** and the runtime **Async and Concurrency Inspectors**: placement and design are for the owner at the 023 to 027 checkpoint; listed here until decided.

## Amendment 2026-12-23: discovery-first optional tools and language-version fallback

Implement the discovery-first optional dependency policy in /docs/docs/architecture/toolchains.md. Inventory and review analyser/debugger/profiler/converter dependency coverage and licences per supported ecosystem/OS/arch, use compatible existing tools ahead of otherwise equivalent managed copies (explicit selections/constraints/pins win), separate project/service runtimes. Guided first-open missing-tool plan, skip/offline flow, optional profile backends only on request, no background downloads or privilege changes. Extend existing catalogue/probes and leases; assess and safely migrate existing managed store to durable machine-local versioned storage with atomic rollback, cache separation and no loss of offline installs/choices. If migration unsafe, retain existing layout and record blocker. Verify clean/existing/missing/incompatible installations, consent refusal, repair/remove, cross-window active consumers, partial downloads, cancellation, upgrade/recovery, offline and platform-specific compatibility. Preserve ADR 0061 and release gates. P4-037A consumes the resulting dependency contracts; no wholesale external tool bundling.

## Amendment 2026-12-23: carried from ADR 0108 stages 1 and 2 (.NET build context)

**Done 2026-12-25** ([evidence](../../docs/docs/roadmap/phase-4-validation.md#p4-037-dotnet)).

The Roslyn server can follow a selected target framework for each request (`_vs_projectContext`, checked with `textDocument/_vs_getProjectContexts`), and a configuration at launch through the `Configuration` environment variable ([evidence](../../docs/docs/adr/0108-dotnet-intelligence-architecture.md#stage-1-context)). Only the LINQ Inspector uses a selected framework so far, and it verifies the one that answered. For everything else a selection is still labelled as not followed. Wire it with this package's selected, requested, applied and verified states, pinned to tested server versions. csharp-ls has no equivalent, so there the label stays.

## Amendment 2026-12-23: carried from ADR 0108 stage 2 (extension provisioning)

`Sorite.Roslyn.dll` is built from source and copied by hand, and it accepts exactly one Roslyn server version. Under the discovery-first dependency policy, plan how it could be built, checked and offered, and how a server version it was not tested with is reported. It stays experimental and opt-in, with csharp-ls as the default. ADR 0108 stage 3 needs separate approval.

## Amendment (owner, 2026-12-23): data visualisers and runtime inspectors

Placed here by the owner at the 023–027 checkpoint, beside debugger provisioning and capability verification, integrated with P4-037A (Application Monitor) and the existing debugger and profiler contracts.

- Progressive support where the runtime and debugger permit: collections and structured objects; JSON, XML and tabular data; tasks, futures and asynchronous operations; threads and thread states; locks, contention and synchronisation; async call chains; runtime-supported deadlock and blocked-task evidence.
- Language-specific providers behind shared presentation and inspection contracts.
- Distinguish observed runtime state, compiler-derived information and speculative findings.
- Automatic visualisation uses only verified non-side-effecting inspection: never automatically invoke property getters, user formatting methods, lazy enumerators, expressions or anything that may run application code.
- Unsupported capabilities stay explicitly unavailable.
- No new process sampler, debugger, profiler or runtime-inspection backend where existing infrastructure can be extended.

## Amendment 2026-12-25: carried from P4-035 (part F)

- **Build selections for the other language servers.** Only clangd, rust-analyzer and (since 2026-12-25) the Roslyn server apply a selected build context (ADR 0110). Write `apply_selection` for each other server once its settings are measured, with this package's selected, requested, applied and verified states. **Done 2026-12-25:** the other servers have nothing to select; compilers and runtimes follow the project's toolchain ([record](../../docs/docs/roadmap/phase-4-validation.md#p4-037-other-languages)).
- **Environment files as configuration.** `.env` files and `process.env` names are not configuration keys in Sorite, because `.env` files usually hold secrets. Decide with this package's environment work whether their names (never values) may be read, and under which consent. **Decided 2026-12-25: neither names nor values are read** ([record](../../docs/docs/architecture/run-configurations.md#project-variables)).
- **Typed settings of a provider** with a preview, for example an analyser's own options.
- **Run configuration settings that do nothing.** `build_configuration`, `adapter`, `console` and `browser` are saved and checked, but Run and Debug ignore them (found 2026-12-25). Make each work, or remove it from the format with a migration: the build configuration through the provider's tasks and debug plans; the adapter from those a provider offers; a terminal for programs that read input, with `runInTerminal` still refused; the page opened in the person's browser by their own start only, never by an agent. Then drop the setting from `RunConfiguration::unused_settings` and offer it in the form again.

## Amendment 2026-12-25: part 5 done

The summary of what an unfamiliar repository needs, its notice and the expectation files are delivered ([evidence](../../docs/docs/roadmap/phase-4-validation.md#p4-037-folder)). Part 6: the managed store ([evidence](../../docs/docs/roadmap/phase-4-validation.md#p4-037-storage)), the [licence inventory](../../docs/docs/development/external-tools.md) and the [plan for `Sorite.Roslyn`](../../docs/docs/adr/0108-dotnet-intelligence-architecture.md#provisioning) (waits for the owner) are done. The debugger items above remain.
