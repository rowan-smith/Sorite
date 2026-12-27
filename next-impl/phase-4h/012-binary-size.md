# P4H-012 — Binary and archive size

**Task identifier:** P4H-012. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P2.

## Objective

Reduce executable, archive and distribution size on all platforms without harming runtime performance or the ability to symbolicate crashes.

## Relevant architectural context

Phase 4H spec 5, approved. The Linux binary is 123 MB because the release profile keeps line tables and symbols are not stripped.

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

Cargo profiles; src-tauri bundling; frontend build output; dev-build workflow.

## Functional requirements

- Evaluate symbol stripping with separate debug-symbol artefacts, link-time optimisation, dead-code elimination, Cargo feature pruning, duplicate dependencies, frontend assets and compression methods.
- Measure build time, executable and archive size, startup and runtime performance for each.
- Apply to development archives and define the distribution profile.
- Keep symbol files per build so stack traces can be symbolicated.

## Architectural and integration requirements

- Profiles are documented; no hand-maintained per-platform divergence beyond what is needed.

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

- No installer work.

## Required automated and manual tests

- Symbolication round trip from a stripped build.
- Full suites on the chosen profile.

## Measurable acceptance criteria

- Size before and after per platform recorded; runtime benchmarks unchanged within noise.

## Required documentation and ADR updates

- development/web-dev-builds.md.
- performance.md.

## Known risks and limitations

- Link-time optimisation lengthens builds; may be distribution-only.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: release-engineering, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-012 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(012): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md).

- Owner decision D-2: `tree-sitter-sequel` 0.3.13 adds about 15.3 MB to a stripped release binary (measured in isolation, 2026-12-16). Measure its effect in the product binary if accepted, and evaluate optional grammars or a smaller SQL grammar.

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **D-2 measurements:** for each SQL highlighting option (static grammar, separately packaged lazy grammar, lexical highlighter, smaller grammar), measure separately: installed footprint, executable size, cold and warm start, resident memory before and after first SQL file, first-activation latency, and typing latency in a large `.sql` file.

## Amendment (2026-12-16): SQL parser decision

Source: [Language extensions and engineering inspectors, parser decision](../../docs/docs/roadmap/language-extensions-inspectors.md#parser-decision-2026-12-16). The default SQL support adds about 0.21 MB (the lexer and sqlformat). sqlparser (+6.25 MB) and tree-sitter-sequel (+13.5 MB) are not default dependencies. Any later SQL parser or grammar is measured here as a lazily loaded or separately packaged component, with installed footprint, start-up, idle memory and first-activation latency reported separately. The harness is `tools/perf/sql-analysis/`.

## Amendment 2026-12-16: Phase 3 039 advisory regressions (owner decision)

The owner accepted the 039 findings as accurately reported, and not as acceptable permanent outcomes. Measured on the development VM, CI builds of `sorite-web` at 2.5H (`4afa07d6`) and at the 039 checkpoint (`2bbe6e47`) showed: startup 16–30% slower to ready (482 → 560 ms for an empty folder, 781 → 1,012 ms for a 10 MB file); main-process idle PSS 104 → 128 MiB, with the WebKit processes unchanged; stripped binary 33.5 → 61.9 MB. Typing was unchanged. Data: `docs/docs/roadmap/data/phase-3-039-ab.json`; method: `docs/docs/roadmap/phase-3-acceptance.md#ab`.

Rules for every package named below:

- Keep both builds as comparable baselines (same profile, workloads, run counts and machine class) and report against them, and also against physical hardware.
- Report executable footprint (file size on disk, stripped and unstripped, per section and per crate) separately from resident memory (PSS, RSS and private memory of each process, idle and after workloads). Never use one as evidence for the other.
- Assessment stays advisory: no numerical gate.

**This package:** attribute the growth of the stripped binary from 33.5 to 61.9 MB per crate and section, for example with `cargo bloat` and the linker map. Report the executable footprint separately from resident memory, because a larger file need not mean more resident pages.

## Amendment 2026-12-17: independent binary reproducibility (owner decision, review MV-6)

Approved by the owner on 2026-12-17 after the independent follow-up review of `18d34f33`. Phase 3 verified archive reproducibility only (packaging the same binaries twice gives identical archives). This package adds **independent binary reproducibility**: build the same revision twice on independent runners or machines from a clean checkout, with the pinned toolchain and `SOURCE_DATE_EPOCH`, and compare the binaries per target; record every difference and its cause (paths, timestamps, build IDs, codegen nondeterminism) and fix or justify it. **Acceptance:** identical binaries for each Linux target, or each remaining difference recorded with its cause; the result kept apart from archive reproducibility and from size measurements.

## Amendment 2026-12-25: EM-016 follow-up

EM-015 found matched idle resident Sorite program mappings rising 29.0 to 48.8 MiB (+19.8 MiB), distinct from heap and on-disk binary size. Profile touched code/read-only data, shared generic code, linker/codegen layout and optional dependency reachability. Compare justified release build variants, code size and resident pages under identical cold/warm workloads; report file-backed/reclaimable memory separately. Stripping debug symbols or shrinking the archive alone is not a demonstrated runtime-memory improvement. Preserve supported features, diagnostics/symbolication and correctness; avoid architecture churn without evidence.

## Amendment 2026-12-26: carried from AG-019 and AW-014 (owner)

Source: /docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner, /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.

- Investigate a build without any AI code: what depends on it, what it saves, and what it costs to maintain. An assessment, not a decision to ship one.

## Amendment 2026-12-27: open parts of Phase 4

From /docs/docs/roadmap/phase-4-validation.md#p4-043-assigned.

- Packaged grammars, TextMate among them, keep their own evaluation (P4-035, P4-036A).
- Resident program code and what each dependency adds are a priority of the owner.
