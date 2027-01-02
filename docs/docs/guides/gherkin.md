---
title: Cucumber and Gherkin
description: Write feature files with colours, outline, tables and checks, go from a step to its definition and back, and write the ones that are missing.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Cucumber and Gherkin

**Sorite Cucumber / Gherkin** reads `.feature` files and the step definitions behind them. It shows which function a step means, which steps have none, and which definitions nobody uses. It reads source only: no step runs, and it works in a folder that you have not trusted.

<ThemedImage
  alt="The feature file of a tea shop with a mark at a step, and the Steps window below it: the step “it is packed as a gift” has no definition, with a button to write one."
  sources={{
    light: useBaseUrl('/img/docs/guides/gherkin/missing-light.png'),
    dark: useBaseUrl('/img/docs/guides/gherkin/missing-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Sorite Cucumber / Gherkin** and enable it.

## Feature files

- Colours, folding and the outline show features, rules, backgrounds, scenarios, steps and examples.
- Keywords are read in all 80 languages of Cucumber. A file says its language with `# language: de` in its first line. For files that do not, choose the language in the settings of the extension.
- **Format Document** puts the columns of tables under each other. Nothing else is moved.
- Lines that are no Gherkin are marked, and the rest of the file is still read.
- A column of the examples that no step uses, and a `<name>` that no column has, are marked. **Go to Definition** on `<name>` goes to its column.
- While you write, keywords, tags, columns and the steps that exist are offered. Steps come with a value in place of each parameter.
- Type `sc` and press **Tab** for a scenario, or `sco` for one with examples.

## From a step to its definition, and back {#definitions}

Put the caret in a step and use **Go to Definition** (**F12**). In the program, put the caret in the pattern of a step definition and use **Find References** to list the steps that mean it.

| Language | Read from |
|---|---|
| JavaScript, TypeScript | Cucumber.js: `Given(…)`, `When(…)`, `Then(…)`, `defineStep(…)` and `defineParameterType(…)` |
| Java | Cucumber-JVM: annotations such as `@Given("…")` and `@ParameterType` |
| C# | Reqnroll and SpecFlow: `[Given("…")]`, `[StepDefinition("…")]` and `[StepArgumentTransformation]` |
| Python | behave, with the step matcher that `environment.py` or the file itself chooses, and pytest-bdd with its parsers |

Cucumber expressions, regular expressions and the patterns of Python's `parse` are understood. The extension of the language has to be on. Kotlin, Ruby, Go, Rust and PHP are not read yet.

The steps of a scenario with examples are tried with the values of each row. When only one row does not fit, you are told which.

### No step definition fits this step {#missing-step}

`missing-step`. Nobody wrote a function for this step, or its words changed. Press **Ctrl+.** and choose **Write Step Definition**, or **Write All Missing Step Definitions** for the whole file. Sorite adds them where the other steps of the file are defined, and you see the change before it is made. In the Steps window you can choose another file. Each new definition says itself that it is still to be written, so that the test does not pass by mistake.

A project needs one file with a step definition before Sorite can add others. Write the first by hand.

### Several step definitions fit this step {#ambiguous-step}

`ambiguous-step`. Cucumber and Reqnroll stop at such a step. Change one of the patterns. Python's tools take one of them, so there is no mark there.

To switch these marks off or make them errors, use the [inspection settings](./inspections.md) with the names `Cucumber/missing-step` and `Cucumber/ambiguous-step`.

## The Steps window {#window}

Run **Show Steps** from the command palette (**Ctrl+Shift+P**). It lists all feature files and step definitions of the open folders and stays up to date while it is open.

<ThemedImage
  alt="The Steps window lists the step definitions of a file with how many steps mean each. One is chosen, with buttons that lead to it and to its steps."
  sources={{
    light: useBaseUrl('/img/docs/guides/gherkin/definitions-light.png'),
    dark: useBaseUrl('/img/docs/guides/gherkin/definitions-dark.png'),
  }}
/>

- **To Do**: steps without a definition, or with several.
- **Not Known**: steps of which it cannot be told, and why.
- **Features**: every file with its scenarios, and how often they run with their examples.
- **Definitions**: every step definition, and how many steps mean it.
- **Unused**: definitions that no step of the open folders means.
- **Tags**: every tag and where it stands.

## When Sorite does not say that a step is missing {#limits}

- A step is called missing only when the project has step definitions and every one could be read. A pattern that a program puts together while it runs, such as `Given(name, …)`, cannot be.
- Step definitions that come from a package are not seen.
- When only a definition of another project of the folder fits, **Go to Definition** leads there, and the step is listed under **Not Known**: whether the project uses it is not read.
- A kind of parameter that nobody defines in the source, such as `{flight}`, may stand for anything.
- Regular expressions that look ahead or behind, or that refer back to a group, are not tried.
- Which folders Cucumber is told to take its steps from is not read. All of a project count.
- Scopes of Reqnroll, such as `[Scope(Tag = "web")]`, are not worked out. A definition with a scope counts as one that may fit, and is never called one too many.

Files that your version control ignores, packages and files over 2 MiB are not read.

## Running scenarios

Sorite does not run feature files by itself. Tools such as Reqnroll and pytest-bdd make ordinary tests of them, which you run like all other [tests](./testing.md). Going from a result to the line of its step is not there yet.
