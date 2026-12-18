---
title: Tests and coverage
---

# Tests and coverage

The **Tests** view lists every test Sorite finds in your projects, runs and debugs them, and shows coverage in the editor. It works for all six ecosystems with their own test tools ([language guides](../languages/index.md)).

## Find and run tests

1. Open the **Tests** view from the side bar. Tests are found by reading the source; **Discover Tests** asks each project's tool for the full list.
2. Run everything (**Run All Tests**), one suite or test (its row, or the gutter mark beside it), or the test at the cursor (**Run Test at Cursor**).
3. **Rerun Failed Tests** runs only what failed or errored last time. **Cancel Test Runs** stops every running test run.

Running tests needs a [trusted folder](../architecture/security.md).

![The Run tool window after cargo test: failed (exit code 101), with the Tests tab showing 2 passed and 1 failed.](/img/docs/guides/testing/test-results-dark.png)

A test's row has a menu (right-click): **Run**, **Debug** and **Run with Coverage** for that test, suite or project. In a restricted folder they are shown unavailable, with the reason.

## Read the results

| Status | Meaning |
|---|---|
| Passed, failed, skipped | as the tool reported |
| Errored | the test could not run (for example a fixture failed) |
| Unknown | the run covered the test but the tool reported nothing for it; Sorite never guesses a result |

A failure keeps its message, details and location: select it to open the line. Editing a file marks its tests' results **stale** until they run again. Each test keeps its last 10 results.

## Debug a test

**Debug Test at Cursor**, or **Debug** on a test's row, starts an ordinary debug session: Jest and Vitest under js-debug, pytest under debugpy, Cargo and Microsoft.Testing.Platform tests after their build.

## Coverage

**Run All Tests with Coverage** runs the tests through the ecosystem's coverage tool:

| Ecosystem | Tool |
|---|---|
| Rust | cargo-llvm-cov (with the `llvm-tools` component) |
| .NET | coverlet through VSTest |
| Python | coverage.py |
| Java | JaCoCo (Maven or Gradle) |
| JavaScript and TypeScript | Jest or Vitest coverage |
| C and C++ | gcovr, on a build configured with `--coverage` |

Lines are marked covered, partly covered (a branch missed) or not covered in the gutter, with per-file totals in the Tests view. A file changed after the run is marked stale. **Import Coverage Report…** reads an LCOV, Cobertura or JaCoCo report made elsewhere; **Compare Coverage…** shows what changed between two runs.

## Continuous testing (experimental)

Turn on **Toggle Continuous Testing (Experimental)** (or `continuous = true` under `[tests]` in `settings.toml`): after you save, and 1.5 s of quiet, Sorite reruns the suites of a changed test file, or all of the project's tests for other changes. The status bar shows it while it is on.

## Limits

- C and C++ tests need the Debug CMake build configured and built first; CTest does not build.
- Java, C and C++ tests and .NET VSTest projects cannot be debugged yet.
- .NET projects on Microsoft.Testing.Platform cannot collect coverage yet.

Detail: [Test explorer architecture](../architecture/testing.md).
