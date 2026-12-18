---
title: Testing
sidebar_position: 1
---

# Testing

Use fast deterministic tests for routine changes, targeted integration tests for subsystem boundaries and a small set of end-to-end tests for important user workflows. Add broader checks as the IDE develops.

Read the [CI strategy](./ci-strategy.md) for when checks run and [performance guidance](../performance.md) for measurement. The repository's testing skills describe implementation-specific workflows.

:::tip

A passing unit suite is not proof that the application launches. Validate critical user workflows through the real application when they exist.

:::

## Polyglot acceptance

`fixtures/polyglot` is a small committed workspace: a Cargo workspace (library, binary, unit and integration tests), a .NET solution (`Shop.slnx`: library, console app, xunit tests, SDK pinned by `global.json`), a `src`-layout Python package with `unittest` tests, and plain text with non-Latin characters. Each language has the same functions, so the same workflows apply to all three. Nothing generated is committed; the Python environment is created by the test that needs it.

The acceptance tests drive the whole desktop application (`SoriteApp` in the headless egui harness) through its commands, keys, panels and dialogs against that fixture, with the **real** language servers, build tools and debug adapters. Only the AI provider is a loopback stand-in, so no paid service is called.

| Test | Covers |
|---|---|
| `rust_through_the_desktop_app`, `csharp_…`, `python_…` | Open and discover; hover and definition; a type error in Problems and from the real compiler, both navigable; completion insert and one-step undo; AI explanation with an exact preview; an AI edit reviewed, applied and undone as one change; a failing test reported and opened, then passing; breakpoints with F9; real launch, inspection and stepping; predictions (assignment, branch, return, failure, unknown call) compared with the real steps, with nothing advanced by predicting; debugger state shared with AI only after its own permission; AI turned off with editing, language features and builds unchanged |
| `the_mixed_workspace_through_the_desktop_app` | No eager servers, debugger or model; one server per language started by its first file and rooted at its own project; Build/Test follow the active file; a killed server restarts alone; disabling and re-enabling a language; idle shutdown and reactivation; Unicode editing; Find in Files across languages; an agent run that reads both languages, is refused a traversal and a secret, proposes one reviewed change, runs the real tests after approval and is undone as one; an AI outage; revoking trust stops servers and the debugger |

```sh
cargo test -p sorite-desktop acceptance -- --ignored --test-threads=1
```

They need the tools listed in [setup](../guides/setup-and-capabilities.md) and access to nuget.org for the .NET restore. CI runs them in the real-toolchains job of the extended tier.
