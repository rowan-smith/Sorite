---
title: Code Health
description: Find the files of a project that deserve attention, with the reasons - functions with many decisions, copied code, little test coverage and frequent changes.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Code Health

**Code Health** lists the files of a project that deserve attention, and says why. It puts together four things: functions with many decisions, code that is there more than once, how much of a file the tests ran, and how often it changes. It gives no score.

<ThemedImage
  alt="Code Health beside a Python file. Five figures are on top: 3 files to look at, 1 function with many decisions, 1 piece of copied code, tests ran 24 % of lines, and unused declarations that were not looked for. Below, prices.py is open and shows that price takes 16 decisions and that the file changed in 14 revisions."
  sources={{
    light: useBaseUrl('/img/docs/guides/code-health/files-light.png'),
    dark: useBaseUrl('/img/docs/guides/code-health/files-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Code Health** and enable it.

## Measure

Run **Measure Code Health** from the command palette (**Ctrl+Shift+P**). Files are read then, and only then. Nothing is run, built or fetched. Text that you have not saved counts as you see it. Press **Measure Again** after you changed something, or **Cancel** to stop.

## The figures

Each figure says where it is from. Press it to see what is behind it.

| Figure | Where it is from | Leads to |
|---|---|---|
| **Files to look at** | The four reasons below | The files |
| **Many decisions** | The syntax of your files | The functions |
| **Copied code** | The same | The pieces, with their places |
| **Tests ran** | The coverage that the editor shows, with the day of that run. **Not recorded** when there is none | The **Tests** window |
| **Seem unused** | The last **Find Unused Declarations**. **Not looked for** when there was none; press it to start one | The **Problems** window |

What is not known is never shown as zero or as good.

## Files to look at

A file with more reasons comes first. Then come those that change more often, then those with the larger function. Open a file to see its functions, copies and figures. Click one to go there.

| Reason | When |
|---|---|
| **many decisions** | A function takes 15 or more. Each `if`, loop, condition, `&&` and `\|\|` is one, and the function itself is one. A `switch` or `match` is one, however many cases it has |
| **little coverage** | The tests ran less than 50 % of its lines. A file with fewer than 10 such lines, or that changed since that run, is left out |
| **copied code** | 100 or more words and signs in a row are also in another place. Spaces and comments do not matter. Names do |
| **changes often** | 10 or more revisions changed it within a year. Merges, and revisions that changed more than 50 files, do not count. **This is no reason by itself**: it only adds to another |

Decisions are counted from the syntax. Tools of a language can count differently, so take the number as approximate. It is counted in Rust, TypeScript, JavaScript, Python, C#, Java, C and C++.

<ThemedImage
  alt="The list of copied code. 12 lines are in two places, offer.py and receipt.py, each with its lines. offer.py is open in the editor at the first of them."
  sources={{
    light: useBaseUrl('/img/docs/guides/code-health/copies-light.png'),
    dark: useBaseUrl('/img/docs/guides/code-health/copies-dark.png'),
  }}
/>

**Filter by path** keeps the files of a folder or with a name.

## What is left out

Tests, generated files, dependency folders, files that version control ignores, and files over 1 MiB. **Look at tests too** in the settings brings tests in.

## Agree on it with others

The settings of **Code Health** say what counts. To have the same for everybody, put `.sorite/code-health.toml` into the folder. It wins over the settings. Every line is optional:

```toml
decisions = 20
copied = 150
coverage = 60
changes = 15
days = 180
tests = false
exclude = ["src/legacy/**"]
```

When something in it is wrong, the window says what, and uses the settings.

## Pass the list on

**Code Health as Markdown** and **Code Health as CSV** open the list as a new text. It is not saved until you save it.

## Limits

- Copies are found only when they are the same word for word. A copy with other names is not found.
- A short history counts less: the window says when a clone has only a part of it, and when a folder has none.
- There is no comparison with an earlier state.
- At most 2,000 pieces of copied code and 5,000 lines are listed, and it says when there are more.
