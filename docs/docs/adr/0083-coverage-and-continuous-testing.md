# 0083: Coverage through ecosystem tools, and opt-in continuous testing

- Status: Proposed (2026-12-14), implemented in Phase 3 027, for the owner's review at the next checkpoint.
- Date: 2026-12-14
- Builds on [0079](./0079-test-providers.md) (test providers), [0052](./0052-core-invalidation-events.md) (invalidations), [0053](./0053-caller-identity-and-access-classes.md) (access classes) and [0054](./0054-subsystem-ownership.md) (subsystems); design: [Test explorer](../architecture/testing.md#coverage)

## Context

Phase 3 027 asks for line, branch and function coverage across the six ecosystems, shown as editor marks with project and file summaries, run comparison and a stale-source indicator, using each ecosystem's existing coverage tool and its standard reports. It also asks for continuous testing as a P2 feature: opt-in only, debounced, selecting what a change affects, bounded, cancellable, and never running in the background by default. Coverage tools run workspace code, so they need the same trust and supervision as test runs, and the core must stay free of ecosystem knowledge.

## Decision

1. **Coverage in the tests role** (contract 3.4, additive). `TestRequest::Coverage { selection, folder }` asks a provider for a test run that writes coverage into a folder the host made. `TestRequest::CoverageReport { folder }` asks for an optional second step that turns raw data into a report. `LanguageProvider::coverage(project, folder)` returns `CoverageSetup`: up to 4 small files to write first (64 KiB each, for example a Gradle init script), up to 16 report paths to read besides the folder, whether a report step follows, and a sentence saying what coverage needs here. Providers that do not implement it refuse, as before.
2. **Standard reports only.** A new crate, `ide-coverage`, reads LCOV, Cobertura XML and JaCoCo XML into one model (files, lines with hits and branch counts, functions). It has no I/O and no ecosystem knowledge. Bounds: 64 MiB per report, 20,000 files, 5 million line records, 50,000 functions. XML document types with an internal subset are refused; external ones are never fetched. JaCoCo reports instruction-based counts, which are kept but marked as not exact.
3. **A coverage subsystem** in the core owns runs, results and comparisons, marks `Invalidation::Coverage` (vocabulary 1.9), and keeps 4 results. Runs go through the test explorer, so they keep the task's `WorkspaceExecution` trust check, supervision, output limits, secret masking and cancellation. Reports are read on a worker thread. Report paths are matched to files inside the open folders, by exact path first and then by a unique suffix; an ambiguous match is dropped, never guessed.
4. **Stale is shown, not hidden.** A file's coverage is stale when the file was edited after the run, is unsaved, or changed on disk after the run started. Marks stay, labelled stale.
5. **Continuous testing is opt-in.** The setting `tests.continuous` is off by default. When it is on, saves and file events (not hidden or ignored files) start a run after 1.5 s of quiet. The run covers the changed test files' suites, or all tests when a non-test file changed. One continuous run at a time; a newer change cancels the running one and starts again once it has stopped. It can be paused for the session. It needs a trusted workspace. The state is shown through the `sorite.status.tests` status item only while it is on.
6. **Commands with handlers and access classes.** `test.runWithCoverage` (trusted, needs the tests capability), `test.importCoverage` and `test.compareCoverage` (frontend pickers), `test.clearCoverage`, `test.toggleContinuous` and `test.pauseContinuous`.

## Consequences

- Each ecosystem uses the tool its users already have: cargo llvm-cov, coverlet through VSTest, coverage.py, JaCoCo through Maven or a Gradle init script, Jest or Vitest with their own coverage, and gcovr for CTest builds. The core has no knowledge of any of them.
- Some setups are refused with a reason instead of guessed: .NET projects on Microsoft.Testing.Platform, and C or C++ builds not configured with coverage flags (gcovr finds no data and the run says what is needed).
- Imported reports from other machines show only the files that match the open folders.
- Continuous testing never runs unless the setting is turned on, and it is labelled experimental (P2).
- Coverage providers from extensions wait for an approved extension runtime (P4-036).
