# 0125: Two measures of code from its syntax

- Status: **Proposed**, 2027-01-02. Built with P4E-004, off until switched on.
- Date: 2027-01-02
- Builds on [0078](./0078-extension-source-layout.md) (source layout of extensions) and the rule that an approximate answer is never shown as an authoritative one.

## Context

[Code Health](../guides/code-health.md) asks which files deserve attention. Sorite already knew what tests ran and which declarations seem unused. It did not know how complex a function is, or whether code is there twice. Both are new analyses, and the package leaves their source to the owner.

Tools of a language can measure complexity: Roslyn for C#, clippy for Rust, radon for Python. Each has its own definition, must be installed, and some need the project to build.

## Proposal

1. **Decisions are counted from the syntax tree** that Sorite already makes for folding and outlines. A function has one, and each `if`, loop, error handler, conditional expression, `&&`, `||` and guard adds one. A `switch` or `match` adds one, whatever its number of cases, since a long list of simple cases is easy to read. A function within a function counts for the outer one.
2. **It is called a number of decisions and approximate**, not "cyclomatic complexity" and not the value of any tool.
3. **Copies are equal sequences of words and signs.** Spaces and comments are left out, names are not. A hash finds candidates, and each is compared word by word before it is shown. So a piece that is shown is a copy; renamed copies are not found.
4. **Measures are taken when a person asks**, in the background, with limits that are told when they are met. Nothing watches, and nothing is stored.
5. **No score.** Files are in the order of their number of reasons, then changes, then decisions. Each reason is shown with its figure.
6. **How often a file changes is asked of version control** by a new question of the provider contract (1.5), which other systems than Git can answer or refuse.

## Alternatives

| | Why not |
|---|---|
| The tools of each language first | Different numbers for the same code, and nothing where they are not installed. They can be added later as a second source that names itself |
| Cognitive complexity | It weighs nesting, which fits reading better. It is a published method of one company with many rules, and a partial one would carry a name that it does not deserve |
| Finding renamed copies | Many more false ones in code with a common pattern. To be judged on real projects first |
| A score from 0 to 100 | Hides why, and the weights would be invented |

## Consequences

- Another language needs a table of its node kinds and a test.
- The numbers change when a grammar is updated. Nothing depends on them but this list.

## Questions for the owner {#questions}

Accept both measures as described? They are also in [the record of the package](../roadmap/phase-4e-validation.md#p4e-004-owner).
