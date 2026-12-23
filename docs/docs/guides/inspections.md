---
title: Inspections
description: Inspection rules, profiles shared with the repository, suppressions written in the source, safe batch fixes, the explicit workspace-wide analysis, unused code and unused dependencies.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Inspections

Inspections are the findings of the tools your projects already use: compilers, analysers and linters such as rustc and Clippy, the Roslyn analysers, Pyright and Ruff, ESLint and clang-tidy. Sorite does not write its own analyser. It shows their findings in one place, lets you decide how loudly each rule is shown, and applies their fixes and suppressions as changes you review first.

## Where to find it

Open **Problems** (**Ctrl+Shift+M**) and choose the **Inspections** tab. It has:

- **Analyze Workspace**, **Analyze Changed** and **Stop**: the explicit workspace-wide analysis.
- **Find Unused Declarations** and **Find Unused Dependencies**: see [Unused code and dependencies](#unused-code-and-dependencies).
- **Export Profile…** and **Import Profile…**: share inspection settings.
- **Findings** of the last analysis, most severe first, 200 per page.
- **Rules**: every rule seen in the current findings or named in your settings, with its kind of tool, whether its findings are confirmed or heuristic, the level that applies, how many findings it has, and a **Docs** link where the tool documents its rules.

<ThemedImage
  alt="The Inspections tab after a workspace analysis: compiler warnings marked heuristic or confirmed, one function with no reference in the workspace, and the analysis buttons above."
  sources={{
    light: useBaseUrl('/img/docs/guides/inspections/inspections-light.png'),
    dark: useBaseUrl('/img/docs/guides/inspections/inspections-dark.png'),
  }}
/>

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

## Unused code and dependencies

Sorite reports unused code three ways, each labelled with what it can know. It never claims more than the tool behind it.

### Compiler findings

Unused imports, locals and private declarations come from the compilers and analysers (rustc `dead_code`, C# `CS0168` and `IDE0051`, Pyright `reportUnusedImport`, TypeScript `6133`, clang `-Wunused-function` and their relatives). A compiler sees one configuration only. When the file uses something it cannot see through, the finding is shown as **Heuristic** with the reason:

| Language | Lowers trust |
| --- | --- |
| Rust | `#[cfg`, `cfg!(`, `#[no_mangle]`, `extern "C"` |
| C# | `#if`, `typeof(`, `BindingFlags`, `Activator.CreateInstance`, `[DllImport`, serializer attributes |
| Python | `getattr(`, `importlib`, `__all__`, `globals()`, platform or version checks |
| JavaScript, TypeScript | `eval(`, `new Function(`, `import(` |
| Java | `Class.forName`, reflection, `@Inject`, `@Autowired`, `@JsonProperty`, `native` |
| C and C++ | `#if`, `dlsym`, `__attribute__((used))`, `extern "C"`, `dllexport` |

Fix them with the tool's own quick fixes (for example **Remove Unused Imports**).

### Unreferenced declarations

**Find Unused Declarations** reads every public or otherwise visible declaration in the workspace and counts where its name appears as a whole word, in every searched file: code, comments, configuration and markup. It reads files only, so it works in an untrusted folder.

- *No reference in the workspace*: the name appears only where it is declared.
- *Used only by tests*: it appears elsewhere only in test files.

Every result is heuristic: code outside the workspace, interfaces and traits, reflection, frameworks and generated code can still use it. Any other occurrence of the name, even of a different symbol, keeps a declaration off the list. Private declarations are left to the compiler. Test files, `main` and your entry points are never reported.

Tell the scan about entry points and your public API in `.sorite/inspections.toml`:

```toml
[unused]
entry_points = ["configure_services", "on_startup"]  # called by a framework
public_api = ["src/api/**"]                            # never reported
```

Safe Delete is not offered yet: no supported language server provides it (see [Refactoring operations](editor.md#refactoring-operations)), and Sorite does not delete by text.

### Unused dependencies

**Find Unused Dependencies** plans each project's analysis tool. Review and run the plans in **Dependencies**, like other package operations. Results appear in the Inspections tab with the tool's limits, and **Plan Removal** plans the package manager's removal, which you review and apply like any change.

| Ecosystem | Tool | Runs project code |
| --- | --- | --- |
| Cargo | cargo-machete (install with `cargo install cargo-machete`) | no |
| Python | deptry, in the selected interpreter if there is one | no |
| npm, pnpm, Yarn | knip from the project or the PATH | yes: it loads tool configuration |
| Maven | `dependency:analyze` | yes: it compiles the project |
| Gradle, NuGet, Conan, vcpkg | not offered, with the reason | — |

:::warning
These tools match imports with declared names. A package used only by a macro, a plugin, a build script, configuration or code loaded at run time can be reported unused. Check before you remove it; the removal is a reviewed change you can undo.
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
