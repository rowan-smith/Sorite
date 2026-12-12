# 0079: Test providers and the shared test explorer

- Status: Proposed (2026-12-12), implemented in Phase 3 026, for the owner's review at the next checkpoint.
- Date: 2026-12-12
- Builds on [0042](./0042-ecosystem-language-crates.md) (ecosystem crates), [0051](./0051-contribution-registries.md) (contribution registries), [0052](./0052-core-invalidation-events.md) (invalidations), [0053](./0053-caller-identity-and-access-classes.md) (access classes) and [0054](./0054-subsystem-ownership.md) (subsystems); design: [Test explorer](../architecture/testing.md)

## Context

Phase 3 026 asks for one test tree across Cargo, .NET, pytest and unittest, JUnit, Jest and Vitest, and GoogleTest, Catch2 and CTest, with run, rerun, cancel and debug, and results taken from what the tools report rather than inferred from exit status. Each ecosystem names, filters and reports tests differently. The core must stay free of that knowledge, and test runs execute workspace code, so they must keep the task machinery's trust and supervision.

## Decision

1. **A tests role in the language provider contract** (version 3.3, additive): `ProviderRole::Tests`, manifest key `tests`, contract `sorite.language.tests`. Four methods:
   - `test_files(project, snapshot)` lists files that may declare tests. It reads nothing.
   - `discover_tests(project, source)` returns the tests one file declares, from its text alone. It is pure.
   - `resolve_tests(project, request)` returns a task plan (command and output parser) for a listing or a run of a selection.
   - `debug_tests(project, selection)` says how to debug: a program, an interpreter module, or a build task followed by the test executable it reports.
2. **Providers never run or read anything.** The host reads files for static discovery within fixed bounds, and runs every listing and run as a task, with the task's `WorkspaceExecution` trust check, supervision, output limits, secret masking and cancellation. Debugging goes through the debugger's own launch checks.
3. **Results only from reports.** A test's status changes only when the tool reports a result for its id. Covered tests without a result become unknown, with the reason. Several results for one id merge to the worst. Skipped results for known tests outside a narrowed selection are ignored.
4. **A test explorer subsystem** owns trees, results, history and runs, marks `Invalidation::Tests` (vocabulary 1.8), and exposes reads and the `test.*` commands. Bounds: 20,000 tests per project, 4,096 scanned files of 1 MiB each, ids of 1 KiB, 10 history entries per test and 32 kept runs.
5. **Contributed like other language roles**: each bundled language module implements the role and declares it in its manifest. There is still no executable extension runtime.

## Consequences

- The core has no test-framework knowledge. A new framework adds code to its language module only.
- Results are honest: a crashed or filtered run never shows tests as passed.
- Listings are refused where the tool cannot list the ids its results carry (.NET display names, Java, JavaScript, unittest). Static discovery covers those, and runs add tests discovery missed.
- Debugging is uneven for now: Java, C and C++, and VSTest projects are refused with a reason until their tools can be attached to safely.
- Extension-contributed test providers wait for an approved extension runtime (P4-036).
