---
title: Inspections
description: Inspection rules, profiles shared with the repository, suppressions written in the source, safe batch fixes and the explicit workspace-wide analysis.
---

# Inspections

Inspections are the findings of the tools your projects already use: compilers, analysers and linters such as rustc and Clippy, the Roslyn analysers, Pyright and Ruff, ESLint and clang-tidy. Sorite does not write its own analyser. It shows their findings in one place, lets you decide how loudly each rule is shown, and applies their fixes and suppressions as changes you review first.

## Where to find it

Open **Problems** (**Ctrl+Shift+M**) and choose the **Inspections** tab. It has:

- **Analyze Workspace**, **Analyze Changed** and **Stop**: the explicit workspace-wide analysis.
- **Export Profile…** and **Import Profile…**: share inspection settings.
- **Findings** of the last analysis, most severe first, 200 per page.
- **Rules**: every rule seen in the current findings or named in your settings, with its kind of tool, whether its findings are confirmed or heuristic, the level that applies, how many findings it has, and a **Docs** link where the tool documents its rules.

## Confirmed and heuristic findings

Each language module says how sure its tools are. Compiler and analyser findings checked on the compiled program are **confirmed**. Findings computed without the compiler (rust-analyzer's own diagnostics, clangd's) are **heuristic** and are marked *Heuristic* in Problems and in the findings list. A tool no module describes is shown without either mark.

## Levels and profiles

A rule's level is **Error**, **Warning**, **Info**, **Hint** or **Off**; without one the tool's own severity is used. Set it from a problem's menu or in `settings.toml`. The most specific setting wins:

1. Rules for a project folder in the folder's `.sorite/inspections.toml`.
2. The folder's profile of the active name.
3. The folder's rules.
4. Your active profile.
5. Your rules.
6. The tool's own severity.

Suppressions from your settings and from the folder both apply. One change alters the editor, the Problems list and the workspace analysis at once.

A folder file is shared with the repository:

```toml title=".sorite/inspections.toml"
[rules]
"clippy/needless_return" = "warning"

[profiles.strict]                 # used when you pick "strict"
"rustc/dead_code" = "error"

[projects."crates/legacy"]        # files under that folder
"clippy/needless_return" = "off"

[[suppress]]
rule = "E501"
path = "generated/**"
```

The file is read when it is first needed and again when it changes. A file larger than 64 KiB, a link, or one with an unknown level is not used; the rules of your own settings still apply.

**Export Profile…** writes your rules, profiles and suppressions in this format to a new file (it never overwrites one). **Import Profile…** reads such a file as a profile named after it; it does not switch to it. Pick it in the **Profile** list of the Problems tab.

## Suppress in the source

**Suppress "rule" Here in the Source…** writes the tool's own suppression next to the finding and shows it for review before anything changes. It is applied as one undoable change.

| Tool | What is written |
| --- | --- |
| Ruff | `  # noqa: CODE` at the end of the line |
| Pyright, basedpyright | `  # pyright: ignore[rule]` |
| mypy | `  # type: ignore[code]` |
| ESLint | `// eslint-disable-next-line rule` on the line before |
| TypeScript | `// @ts-expect-error` on the line before |
| C# (CS, CA, IDE, VSTHRD rules) | `#pragma warning disable` before and `restore` after the line |
| clang-tidy | `  // NOLINT(check)` at the end of the line |
| rustc lints, Clippy | `#[allow(lint)]` on the line before |

Sorite refuses rather than guesses. It does not write a suppression where the line starts or ends inside a string or comment, after a line continuation, in `.jsx` or `.tsx` files (a comment there could become text), for a rule code that is not a plain identifier, or, for Rust, where the finding is not at the start of a statement or item. Tools without a form here (rustc errors, rust-analyzer, clangd, Java) can still be suppressed in your settings.

## Safe fixes for a file

**Apply Safe Fixes** (editor context menu or the command palette) collects every quick fix the language server marks as *preferred* in the open file: the LSP's mark for fixes safe to apply without choosing. They open as one change for review. A fix that overlaps an earlier one, changes other files, or needs a server command is left out, and the review says which.

## Workspace-wide analysis

**Analyze Workspace** runs, for every project, the task that runs its analysers: `cargo check` for Cargo, an MSBuild build (which runs the Roslyn analysers) for .NET, `mvn compile` for Maven, `gradle build` for Gradle (which also runs the tests), the Debug build for CMake, and a package's `lint`, `typecheck` or `check` script (never `format` or `lint:fix`) or `tsc --noEmit` for JavaScript. The runs use the task runner, so they need a [trusted folder](setup-and-capabilities.md) and appear in **Tasks**.

- Nothing runs until you start it, and nothing runs in the background afterwards.
- **Stop** cancels every running task; findings already read stay.
- **Analyze Changed** runs only projects whose files changed since their last run, and projects never analysed. Changes are noticed in folders Sorite watches: open files' folders and folders expanded in the explorer. Use **Analyze Workspace** after changes made elsewhere.
- Each project keeps at most 2,000 findings; the summary says how many were not kept.

:::note
Python has no analysis task yet: Pyright and Ruff report open files through the language server.
:::

## Languages

| Language | Rule details | In-source suppression | Workspace analysis |
| --- | --- | --- | --- |
| Rust | rustc, Clippy (docs), rust-analyzer (heuristic) | rustc lints, Clippy | `cargo check` |
| C# | CS, CA, IDE, VSTHRD (docs) | yes | MSBuild build |
| Python | Pyright, Ruff, mypy | yes | not yet |
| JavaScript, TypeScript | TypeScript, ESLint | yes, not in JSX | `lint`/`typecheck` scripts |
| Java | javac, Error Prone | no | `mvn compile` or `gradle build` |
| C and C++ | clang, clang-tidy, clangd (heuristic) | clang-tidy | the build |

Rust and C# workspace analysis are checked with the real tools; the others share the same path through the task runner but are not yet exercised with real tools.
