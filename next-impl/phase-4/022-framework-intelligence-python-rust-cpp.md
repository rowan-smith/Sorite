# P4-022 — Framework and build intelligence: Python, Rust, C and C++

**Task identifier:** P4-022. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Deliver framework modules for Django, Flask and FastAPI, and build-aware intelligence for Rust and C or C++.

## Relevant architectural context

Phase 4 spec 8.

## Dependencies and prerequisites

P4-020, P4-008, P4-009.

## Existing implementation to inspect or reuse

Python, Rust and C/C++ providers and project models.

## Functional requirements

- Python: routes and views, models and their relationships, settings, for Django, Flask and FastAPI, from static analysis labelled accordingly.
- Rust: feature and cfg awareness in the editor (inactive code, feature selection), proc-macro expansion navigation through the provider, one representative web framework's routes.
- C and C++: CMake target awareness, active configuration and defines, include graph navigation, header and source pairing per target.

## Architectural and integration requirements

- Same contract; build-aware context comes from the project model.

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

- No runtime introspection of user applications.

## Required automated and manual tests

- Real fixtures per item.

## Measurable acceptance criteria

- Switching Cargo features or CMake configuration updates inactive-code marking without restarting unrelated services.
- Matrix rows updated with evidence.

## Required documentation and ADR updates

- Compatibility matrices.

## Known risks and limitations

- Dynamic Python frameworks limit static certainty; labelled approximate.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-022 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(022): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Inspections, search and framework intelligence (016–022): compatibility matrices fully refreshed and capability claims audited against evidence. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: contributions through the language module.** Framework views, node kinds, run-configuration types, inspections and settings pages (under Languages and frameworks, U16) register through the contribution mechanisms; no framework-specific control or label in the shared shell (U15, U18).

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Framework modules publish `framework.*` keys and code roles as in P4-020's amendment, from facts they already compute.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- Equivalent inspectors in the Python, Rust and C/C++ modules: Rust iterator pipelines and trait resolution (MIR listings already delivered), Python generators, decorators, ORM (SQLAlchemy, Django) and async, C++ template instantiation. Same certainty labels as P4-020.

## Amendment (2026-12-22): carried from P4-021

The contract gained `FrameworkSpec::project_files` (build files read when a package is a folder: `Cargo.toml`, `pyproject.toml`, `CMakeLists.txt` here), `FactKind::Injection`, `FactLink::Symbol` and `FactLink::File` (module specifiers resolved by the host) in P4-021 (ADR 0109 addendum). Detection is per package; a module reads only the packages it was detected in. State only the versions each fixture is built with. Still carried for all languages: framework completion sources, run-configuration types, configuration-key relations, `framework.*`/`role.*` classification keys (P4-035), Angular and Vue template intelligence (needs an HTML or Vue document language and TypeScript server forwarding), and the 2026-12-16 inspector amendments.

