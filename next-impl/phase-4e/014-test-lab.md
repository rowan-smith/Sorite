# P4E-014 — Sorite Test Lab (`sorite.test-lab`)

**Task identifier:** P4E-014. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite Test Lab", supplied by the owner on 2026-12-19 03:34 UTC in the thread "Plan first-party extensions phase". Everything marked *Proposed* is the planner's.

> **State (2027-01-02):** the first part is done: flaky investigation with repeated runs, tests that broke or became slower, and cases of parameterised tests, in `extensions/testing/test-lab`. Left: mutation tools, per-test coverage with the dependency view, coverage between revisions, how exact affected tests are over time, one case alone, other orders. See the ledger, `#p4e-014-left`.

## Objective

An advanced testing investigation experience built over the existing testing infrastructure.

## Extension identity

- Id: `sorite.test-lab`. Display name: Sorite Test Lab. Category (ADR 0070): *Proposed* the existing testing category. Directory (ADR 0078): `/extensions/testing/test-lab/` (*Proposed*).
- Default enablement: *Proposed* enabled. Workspace enablement: yes.
- Activation: lazy, on opening Test Lab or one of its commands from the test explorer.

## Owner requirements

- Flaky-test investigation.
- Historical performance comparisons.
- Coverage comparisons.
- Test dependency visualisation.
- Parameterised test exploration.
- Mutation-testing integrations.
- Test impact analysis.
- **The underlying test runner and discovery system remain shared IDE functionality.** Test Lab provides the more advanced investigation experience.

## Relevant architectural context (reuse, never duplicate)

- Test providers and explorer (Phase 3 026, ADR 0079); P4-024 testing maturity: persistent discovery, bounded result history with durations, a flaky indicator computed only from recorded flips on unchanged code, coverage history and comparison; P4-030 change impact with affected tests. **Test Lab presents and investigates this data; it does not run, discover, store history or compute impact itself.**
- P4E-002 graph components for dependency visualisation; profiler (P4-025) for slow tests.

## Functional requirements

- **Flaky investigation:** per test, the recorded history of outcomes with revision, duration, environment and failure messages; flips on unchanged code highlighted (from P4-024's evidence); compare a passing and a failing run (output, timing, order, environment); re-run a test N times on request through the shared runner, bounded, to gather evidence; *Proposed* detect order dependence by re-running in isolation and in suite order.
- **Historical performance:** duration trends per test and suite across runs and revisions; regressions flagged against a configurable threshold with noise shown; compare two runs side by side.
- **Coverage comparison:** between two runs, branches or revisions: lines and branches gained or lost, by file and by test where the provider records per-test coverage; overlays in the editor.
- **Test dependency visualisation:** which production code, fixtures and other tests a test depends on (from coverage-per-test, fact model and project model), and the reverse (which tests cover a symbol); rendered with P4E-002 graph components.
- **Parameterised tests:** expand parameterised and data-driven tests (xUnit theories, JUnit parameterized, pytest parametrize, Rust `rstest`/`test-case`) into their cases with values, per-case history, and run a single case where the framework supports it.
- **Mutation testing:** integrate existing tools (cargo-mutants, Stryker.NET, Stryker JS, PIT for Java, mutmut or cosmic-ray for Python), run on request on a selection, show surviving mutants inline with the mutation and the tests that should have caught it; runs are supervised, bounded and cancellable.
- **Test impact analysis:** from P4-030, for the working changes or a commit range, show impacted tests with confidence and the reason, and run them; compare against the full run to measure precision over time.

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. Runs go through the shared test runner and task system; history and coverage through the P4-024 contracts. Any new data need (for example per-test coverage, case-level ids) is added to the shared test contract by its owner.
- Native views on the unified UI components; settings declared (ADR 0074).

## Security and data-integrity requirements

- Running tests or mutation tools runs project code: trusted folder and execution permission as for normal test runs; mutation runs work in a bounded copy or with the tool's own isolation and never leave mutated files in the workspace.
- History and coverage remain private local data with the retention controls of P4-024.

## Exclusions and scope boundaries

- No second test runner, discovery, history store or impact engine. No remote or CI result ingestion in the first delivery (*Proposed* later: importing JUnit XML or TRX from CI).

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip.
- Fixture projects with a deliberately flaky test, a slowed test across revisions, parameterised tests per framework, and mutation tool runs per ecosystem (extended tier with real tools); workspace untouched after mutation runs.
- Impact fixture: changed symbol shows the expected tests.

## Measurable acceptance criteria

- Every flaky mark and performance regression shows its recorded evidence.
- Surviving mutants from the real tools appear at the right lines with the tool named; the workspace is unchanged afterwards.
- Disabling Test Lab leaves the test explorer, runner and history fully working.

## Required documentation and ADR updates

- Product guide "Test Lab" with real screenshots, light and dark; testing guide cross-links.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- Mutation tools in the first delivery (proposed: cargo-mutants, Stryker.NET, PIT).
- CI result import as a later package.

## Integration amendment — Coverage Lens (2026-12-19)

Owner selected Coverage Lens (P4E-049) and requested consolidation. *Proposed ownership:* Test Lab retains test coverage comparison, investigation and run selection; the shared coverage editor decoration projection is delivered by 049 using P4-024 facts, not a duplicate overlay engine. Test Lab may request that projection through the host; when Lens disabled, comparison remains available without its decoration. No direct extension dependency. Schedule required common coverage contract before either consumer; review at P4E-001.
