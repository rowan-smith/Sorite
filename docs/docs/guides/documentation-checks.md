---
title: Documentation checks
description: Find broken links, public code without documentation and signatures that changed after it. Write decision records and changelogs.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Documentation checks

**Sorite Documentation** compares documentation with what it is about: links with the files they lead to, comments with the declarations below them, and signatures with their history. It also helps to write decision records and changelogs.

<ThemedImage
  alt="Documentation Checks beside a Python file. Six figures are on top: 3 broken links, 67 % documented, 1 description that does not fit, 2 functions whose signature changed, 3 decision records and 2 changes since v1.0. Below, the function rebate is open and shows its signature before and now, and the revisions that changed its documentation and its signature."
  sources={{
    light: useBaseUrl('/img/docs/guides/documentation-checks/signatures-light.png'),
    dark: useBaseUrl('/img/docs/guides/documentation-checks/signatures-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Sorite Documentation** and enable it.

To read documentation, use [Markdown preview](./editor.md#markdown-preview) and the [documentation viewer](./http-client.md#documentation-viewer). They are not part of this extension.

## Check

Run **Check Documentation** from the command palette (**Ctrl+Shift+P**). The files are read first. Then the history is, which takes longer: the window shows how far it is, and what was found in the files is there already. Nothing is run or built, and no web page is opened. Text that you have not saved counts as you see it.

Press a figure to see what is behind it. Click a line to go to its place.

| Figure | What it lists |
|---|---|
| **Broken links** | Links and images in Markdown files that lead to no file, and anchors that no heading has |
| **Documented** | Folders and files with declarations that others can use and that have no documentation |
| **Do not fit** | Documentation that describes a parameter that is not there, or leaves one out although it describes others |
| **Signature changed** | Functions whose signature changed after their documentation did |
| **Decisions** | Decision records with their state, the newest first |
| **Changes** | Releases by their tags, and what changed in each |

## Broken links

<ThemedImage
  alt="The list of broken links: docs/order.md, #opening-hours and docs/shop.png, each with its line in README.md."
  sources={{
    light: useBaseUrl('/img/docs/guides/documentation-checks/links-light.png'),
    dark: useBaseUrl('/img/docs/guides/documentation-checks/links-dark.png'),
  }}
/>

Links to the web are counted and not tried. A link that begins with `/` and leads to no file is counted apart: a website decides where such a link begins. Anchors can come from headings, from `{#name}` behind a heading, and from HTML such as `<a id="name">`.

## Documented code

Rust, TypeScript, JavaScript, Python, C# and Java are read, each by its own rules for what others can use: `pub` in Rust, what is exported in TypeScript and JavaScript, `public` in C# and Java, and names without a leading `_` in Python. Tests, generated files, dependency folders, and what overrides or implements something are not counted. **Look at tests too** in the settings brings tests in.

Descriptions of parameters are read from JSDoc, Javadoc, C# XML comments, and from Python docstrings in the styles of Sphinx, Google and NumPy. Rust has no such descriptions.

## Signatures that changed {#signatures}

A function is listed when its signature is not the one that its documentation was written for. Open it to see both signatures, and the revisions that changed the documentation and the signature last.

This is a fact and no judgement: **the documentation can still be right.** A new layout of the same signature is not listed. A signature that you are changing and have not committed is.

Files are compared when they changed within 90 days, at most 500 of them, those that change most first. The settings have the number of days. Functions that share a name in one file, such as overloads, are not compared.

## Decision records

Numbered Markdown files in a folder named `adr`, `adrs`, `decisions` or the like are records: `0012-use-sqlite.md`, `adr-12-use-sqlite.md`. Their state is read from a line such as `Status: Accepted`, from a **Status** section or from the front matter. A number that is there twice is pointed out.

<ThemedImage
  alt="The New Decision Record dialog with the title Send tea by bicycle. It says that 0004-send-tea-by-bicycle.md is made and README.md is changed, and shows the text with its heading, state, date and sections."
  sources={{
    light: useBaseUrl('/img/docs/guides/documentation-checks/record-light.png'),
    dark: useBaseUrl('/img/docs/guides/documentation-checks/record-dark.png'),
  }}
/>

**New Decision Record** writes the next one the way that the last ones are written: the same kind of file name, heading, state and sections. When a list in the folder links to the records, it gets a line. Choose a record under **Supersedes**, and its state changes to a link to the new one. Run **Check Documentation** before, so that the records are known.

All of it opens unsaved, as one change that **Undo** takes back.

## Changelog

**Changelog since the Last Release** opens what changed after the last tag as a new text. Under **Changes**, open any release and press **As a new document** for that one. Nothing is written until you save it, and nothing is committed.

First lines that follow [Conventional Commits](https://www.conventionalcommits.org/) are grouped the way that [Keep a Changelog](https://keepachangelog.com/) does: `feat` is **Added**, `fix` is **Fixed**, and so on. Changes to documentation, tests and builds are left out, and the text says how many. A change marked with `!` is **Breaking**. When no first line follows the rules, all are listed with their days.

A release has what its tag reaches and no earlier tag does. Only first lines are read, so a break that is explained further down in a message is not marked.

## Agree on it with others

Put `.sorite/documentation.toml` into the folder. Every line is optional:

```toml
exclude = ["docs/old/**"]
records = ["docs/why"]
```

`records` names folders with decision records that have other names.

## Pass it on

**Documentation Report as Markdown** opens all findings as a new text.

## Limits

- Comments are read from the syntax. What a macro or a generator adds is not seen.
- Only Markdown is checked, not AsciiDoc or reStructuredText.
- At most 10,000 revisions are read for the releases, and it says when there are more.
