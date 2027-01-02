---
title: Tests and coverage
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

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

A failure keeps its message, details and location: select it to open the line. Editing a file marks its tests' results **stale** until they run again.

## History and flaky tests

Sorite remembers the tests it found and their results between sessions. When you reopen a folder, the tree and the last results show straight away, marked *from an earlier session* until the tests run again, and only test files that changed are read again.

Select a test to see its **History**: up to 50 results with their durations and whether the code was the same. A test is marked **flaky** only when it both passed and failed on the same code, never by guessing. "Same code" means the project's source and build files had the same names, sizes and times when each run started and ended. The mark shows that evidence ("switched between passing and failing 2 times in 5 runs on the same code"). A pass followed by a failure after you changed code is a regression, not a flaky test.

[Test Lab](./test-lab.md) helps you find out why a test is flaky, or since when it is slower.

Coverage runs add their totals to the **Coverage History** in the Tests view, so you can see coverage over time.

The history is private to you and kept in Sorite's cache folder (readable only by you on Linux and macOS). `history_days` under `[tests]` sets how long results and coverage totals are kept (30 days by default; `0` keeps none). **Clear Test History** forgets them now; the discovered tests stay.

## Affected tests

**Find Affected Tests** (Tests view, or the palette) suggests the tests likely affected by the files version control lists as changed. Each suggestion says why it was picked, from the most to the least trusted:

| Basis | Meaning |
|---|---|
| test changed | the test's own file changed |
| build file changed | a build file of its project, or of a project it depends on, changed (`Cargo.toml`, `package.json`, `*.csproj`, `pom.xml`, `CMakeLists.txt`, …) |
| names the change | its test file names something the changed file declares, or something declared by a source file that uses the change |
| named after the change | its file is named after the changed file (`cart_test.py` for `cart.py`) |

A name in a test chooses the nearest test above it. A name above every test, such as an import, chooses the whole file. **Run Affected Tests** runs the suggestion, one run per project.

:::warning Not a complete list
Names are matched as words, not resolved, so a test reached through configuration, reflection, data files or an unrelated name can be missed. When you need certainty, run all tests. On Flask, the suggestion missed none of the failing tests from 40 injected faults, but it picked almost every test because Flask's modules all use one another ([measurement](../roadmap/phase-4-validation.md#p4-024-measurement)).
:::

<ThemedImage
  alt="The Tests window after a change to prices.py: one affected test file with the reason it was found, above the test results."
  sources={{
    light: useBaseUrl('/img/docs/guides/testing/affected-tests-light.png'),
    dark: useBaseUrl('/img/docs/guides/testing/affected-tests-dark.png'),
  }}
/>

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

[Coverage Lens](./coverage-lens.md) says at each line what ran, which tests ran it, and what an earlier run still covered.

## Continuous testing (experimental)

Turn on **Toggle Continuous Testing (Experimental)** (or `continuous = true` under `[tests]` in `settings.toml`): after you save, and 1.5 s of quiet, Sorite reruns the suites of a changed test file. For other changes it runs the [affected tests](#affected-tests), or all of the project's tests with `continuous_selection = "all"`. The Tests view says what the last run ran. Nothing runs when no affected test is found.

## Limits

- C and C++ tests need the Debug CMake build configured and built first; CTest does not build.
- Java, C and C++ tests and .NET VSTest projects cannot be debugged yet.
- .NET projects on Microsoft.Testing.Platform cannot collect coverage yet.

Detail: [Test explorer architecture](../architecture/testing.md).
