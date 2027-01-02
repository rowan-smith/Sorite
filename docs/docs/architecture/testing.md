---
title: Test explorer
---

# Test explorer

Sorite finds the tests of every project in the workspace, shows them as one tree (project, suite, test), and runs, reruns, cancels or debugs any part of it. Results come only from what the test tool reports for each test. Phase 3 026 built it. Design decision: proposed [ADR 0079](../adr/0079-test-providers.md).

| Ecosystem | Runner | Static discovery | Listing by the tool | Debug |
|---|---|---|---|---|
| Rust | Cargo (libtest) | `#[test]` and attributes ending in `::test`, `mod` suites | `cargo test -- --list` | lldb-dap, after a build |
| .NET | VSTest and Microsoft.Testing.Platform (xUnit, NUnit, MSTest) | test attributes in C# | refused (see below) | Testing Platform apps only, after a build |
| Python | pytest, unittest | test functions, `Test*` classes, `TestCase` subclasses | pytest `--collect-only`; unittest refused | debugpy, running the runner as a module |
| Java | Maven Surefire, Gradle | JUnit 4 and Jupiter annotations, nested classes | refused | refused |
| JavaScript and TypeScript | Jest, Vitest | `describe`, `test`, `it` with string titles | refused | js-debug, running the runner script |
| C and C++ | CTest | GoogleTest, Catch2, `add_test` | `ctest --show-only=json-v1` | refused |

## How it fits together

```mermaid
flowchart LR
  UI["Tests view, gutter,<br/>test.* commands"] --> Core["ide-core<br/>test explorer subsystem"]
  Core -- "files, text" --> Scan["scan worker<br/>(static discovery)"]
  Scan --> P["tests provider<br/>sorite.language.tests"]
  Core -- "plan" --> P
  Core --> Tasks["tasks<br/>(trust, supervision)"]
  Tasks -- "output lines" --> Parser["provider's parser"]
  Parser -- "results" --> Core
```

- **Providers** live in the language modules and implement four methods of the language provider contract (3.3): `test_files`, `discover_tests`, `resolve_tests` and `debug_tests`. They never start processes or read files themselves.
- **The core** (`ide-core/src/test_explorer.rs`, a subsystem under [ADR 0054](../adr/0054-subsystem-ownership.md)) owns the trees, results and runs. It marks `Invalidation::Tests` (vocabulary 1.8) whenever they change.
- **Runs are tasks.** A listing or run is planned by the provider and started through the task machinery, so it gets the same trust check, supervision, output limits, secret masking and cancellation as any task. It shows in the Run tool with its output.

## Discovery

**Static discovery** needs no trust. When projects are discovered, a worker asks each provider which files may hold tests, reads them (at most 4,096 files of 1 MiB each, without following links) and asks the provider for the tests each declares, from the text alone. Comments and strings are blanked first with the shared `code_only` helper, so commented-out tests are not found. An edited file is scanned again from the editor's text 400 ms after typing stops.

**Listing** asks the test tool. It runs workspace code (build scripts, test modules), so it needs [workspace trust](./security.md#workspace-trust). It adds tests that static discovery cannot see, such as generated or parametrised ones. Providers refuse a listing when the tool cannot list the ids its results carry. For example, `dotnet test --list-tests` prints display names, not the fully qualified names in its results. The refusal ends the run with the reason, and nothing known is lost.

## Results

:::info No guessing
A test's status comes only from a result the tool reported for its id. A test the run covered but the tool said nothing about becomes **unknown**, with that reason, even when the process exited successfully. A failing exit with no results fails the run, not the tests.
:::

- Statuses: passed, failed, skipped, errored (the test could not run, such as a fixture failure) and unknown.
- A result keeps its message, details (such as the stack), failure location and duration.
- Several results for one id, such as parametrised cases, merge: the worst one stands, and history gains one entry. A result can name its case (`TestResult::case`, provider contract 3.61). The test keeps up to 200 cases of its last run, each with its last 10 results.
- A recorded result also has the revision that version control last read, the number of tests that ran with it, and for the newest 10 failures the start of the message.
- `Ide::repeat_tests` runs a selection 2 to 50 times, one ordinary run after the other, with one notification at the end. It stops when a run is cancelled or gives no result.
- Runners report the tests a filter left out as skipped (Jest, Surefire). In a run of selected tests, skipped results for known tests outside the selection are ignored.
- A result for an id discovery did not know adds the test.
- Each test keeps its last 10 statuses. At most 32 runs are kept, and at most 20,000 tests per project.
- Editing a file marks the results of its tests **stale** until they run again.
- A new project discovery keeps the trees and results of projects that remain.

## Running and debugging

| Entry point | What it does |
|---|---|
| `test.runAll` | runs every test of every project with a tests provider |
| `test.rerunFailed` | runs again the tests whose latest result failed or errored |
| `test.discover` | lists tests through each project's tool |
| `test.cancel` | cancels every running test run; its tests end unknown |
| `test.runAtCursor`, `test.debugAtCursor` | the test or suite declared on the cursor's line, else the nearest above it |
| `Ide::run_tests`, `Ide::debug_tests` | any selection of tests and suites, for the Tests view and gutter |

Running needs workspace trust. Debugging takes one of three forms from the provider:

- **Program:** debug a program with arguments (a Jest or Vitest script under js-debug).
- **Module:** debug an interpreter module (`python -m pytest …` under debugpy).
- **After build:** run a build task, then debug the test executable it reported (Cargo, Testing Platform apps). Cancelling during the build stops the build.

The debug session is an ordinary one, with the debugger's own checks.

## Coverage

A coverage run is a test run through the ecosystem's own coverage tool, followed by reading the standard report it writes. Phase 3 027 added it; design decision: proposed [ADR 0083](../adr/0083-coverage-and-continuous-testing.md).

| Ecosystem | Tool | Report |
|---|---|---|
| Rust | `cargo llvm-cov` (needs cargo-llvm-cov and the `llvm-tools` component) | LCOV |
| .NET | coverlet through VSTest (`--collect "XPlat Code Coverage"`) | Cobertura |
| Python | coverage.py (`coverage run --branch`, then `coverage lcov`) | LCOV |
| Java | JaCoCo 0.8.16: Maven goals, or a Gradle init script the host writes | JaCoCo XML |
| JavaScript and TypeScript | Jest or Vitest coverage, `lcovonly` | LCOV |
| C and C++ | gcovr after CTest, on a build configured with `--coverage` | Cobertura |

```mermaid
sequenceDiagram
    participant UI as Frontend
    participant Cov as Coverage subsystem
    participant TE as Test explorer
    participant P as Language provider
    UI->>Cov: test.runWithCoverage
    Cov->>P: coverage(project, folder)
    Cov->>TE: run tests (TestRequest::Coverage)
    TE-->>Cov: run finished
    opt report step
        Cov->>TE: TestRequest::CoverageReport
    end
    Cov->>Cov: read reports on a worker (ide-coverage)
    Cov-->>UI: Invalidation::Coverage
```

- **Reports.** The `ide-coverage` crate reads LCOV, Cobertura and JaCoCo into lines (hits, branches) and functions. A report is bounded (64 MiB, 20,000 files) and malformed reports say why. Any report can also be imported (`test.importCoverage`).
- **Files.** Report paths are matched to files in the open folders, exactly or by a unique path suffix. Ambiguous paths are dropped, not guessed.
- **Marks.** `Ide::coverage_marks(doc)` gives each line covered, partial (some branches missed) or uncovered, plus the file's totals. `Ide::coverage_files(run)` gives the per-file summary.
- **Stale.** A file edited, unsaved, or changed on disk after the run started is marked stale; its marks stay, labelled. Each result keeps a 32-bit hash of every line as it was read, and marks follow their lines through a bounded line diff (`coverage/lines.rs`); a changed line has no mark. When the file had already changed between the run and the reading, its marks are `uncertain`.
- **Comparison.** `Ide::compare_coverage(a, b)` lists per-file changes and up to 1,000 lines that changed state. Lines are matched by their text, so code that moved is not a change.
- **Shown result.** `Ide::choose_coverage` picks the result that the editor shows and `Ide::set_coverage_baseline` one to compare each line with. Both are forgotten when a new result arrives or theirs goes.
- **Tests of a line** (provider contract 3.62). A provider can name a file that its run writes with the tests that ran each line (`CoverageSetup::line_tests`, read by `ide_coverage::line_tests`). The host asks for it only for a run that a person started, while an enabled extension reads coverage and its setting `tests` is on. For pytest a plugin in the run's private folder switches coverage.py's context for each test. Tests are never guessed from coverage without this file.
- **At each line.** `Ide::follow_coverage(doc)` works out `Facts.coverage` of an open document for the decoration provider of [Coverage Lens](../guides/coverage-lens.md); while no provider reads coverage it does nothing.
- **Bounds.** Four results are kept; each run reads at most 32 reports.

:::note
A tool that is missing, or a project it cannot cover, fails the run with a sentence saying what coverage needs there. .NET projects on Microsoft.Testing.Platform are refused for now.
:::

## Continuous testing (experimental)

Continuous testing reruns tests after changes. It is off unless the `[tests] continuous` setting (or `test.toggleContinuous`) turns it on.

- Saves and file events start a run after 1.5 s of quiet. Hidden and ignored files do not count.
- A changed test file reruns its suites; any other change reruns all tests of the project.
- One continuous run at a time: a newer change cancels it and starts again once it has stopped.
- `test.pauseContinuous` pauses it for the session. It needs a trusted workspace; otherwise it shows as blocked.
- `Ide::continuous_tests()` gives the state, which the `sorite.status.tests` status item shows only while it is on.

## Frontends

The Tests view is registered as `tests` in the primary side bar. A frontend offers it when it reports the `tests` capability, that is, when a project has a tests provider. `Ide::test_marks(doc)` gives the gutter marks of a document. Coverage is drawn from `Ide::coverage_marks(doc)` as gutter and line decorations through theme tokens, with the summary in the Tests tool window. The native workbench draws the view, the gutter icons and the results in the Run tool ([unified UI](../roadmap/unified-ui.md)); the WebView workbench is not extended.

## Limits

- C and C++ runs need the Debug CMake folder (`build/`) configured and built; CTest does not build.
- .NET: VSTest projects cannot be debugged yet; only Microsoft.Testing.Platform apps can. An NUnit parametrised case selected on its own reports no result.
- Java and C/C++ tests cannot be debugged yet: the build tools start the test processes themselves.
- Static discovery reads declarations, not types: a test declared through a macro or a helper the provider does not know is found only by a listing or a run.
