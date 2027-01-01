# 0121: Regular expressions tried by the program's own engine

- Status: **Proposed**, 2027-01-01. Nothing of it is built. It needs the owner's approval, because it starts programs for a new purpose.
- Date: 2027-01-01
- Builds on decision D-6 of the [inspectors plan](../roadmap/language-extensions-inspectors.md) (matching by each language's own runtime, bounded, isolated, and named), [0012](./0012-process-supervision.md) (supervised processes), [0061](./0061-managed-tool-installations.md) (tools) and package P4E-009.

## Context

The [Regex Playground](../guides/regex-playground.md) tries patterns with Rust's engine, which is inside Sorite. For Rust code that is the truth. For Python, JavaScript, Java and C# it is another engine: Sorite says so and lists common differences, but cannot show what the program will do. Patterns with look-around or back references cannot be tried at all.

D-6 rules out showing one engine's answer as another's. What is left is to ask the real one.

## Options

| | What it is | For | Against |
|---|---|---|---|
| A | Only Rust's engine, as now | No new process | Never the truth for other languages |
| B | Ports of the other engines as libraries | No process, fast | Each port has its own differences, so it stays "approximate"; new dependencies |
| **C** | **The language's own runtime, started for one question** | The real engine, in the version the project uses | Starts a program; needs the runtime |
| D | As C, but the program stays and answers many questions | Saves the start | A process without work, against the performance rules of Phase 4E |

## Proposal: C {#proposal}

1. **One fixed helper for each language**, a few lines, shipped in Sorite and reviewed like the rest of its code. It reads the pattern, the flags and the text from its input and writes the places of the matches. It is never taken from the workspace, and the pattern and the text are never part of a command line or of code.
2. **Started for one question and then gone.** A question is asked when typing stops. The last one counts: the one before is ended with everything it started.
3. **Limits**: two seconds, then the process is ended and the window says "stopped after two seconds", never "no match"; the same sizes as for Rust's engine; 1 MiB of output; little memory where the runtime has a switch for it.
4. **Only when asked.** The person chooses the engine in the window. Opening a pattern from Python code starts nothing. This keeps the rule that a cheap answer comes first.
5. **The runtime is a tool that Sorite already knows**, by its own path. An interpreter **inside the workspace**, such as `.venv/bin/python`, is code of the workspace: it runs only in a trusted folder. Otherwise the interpreter that the environment was made from is used, or nothing.
6. **The answer names the engine and its version**, as the runtime itself gives it.
7. **Not for AI agents.** This adds no agent tool.

The helper is a program with the person's rights. Its input is a pattern and a text, and the worst that is known of these is time and memory, which the limits take care of. **These limits are not a sandbox**, and the window does not call them one.

### Language by language

| Language | How | Time for a small question, here | Open |
|---|---|---|---|
| Python | `python -I -S` with the helper: no workspace modules, no site packages | 14 ms | Group places are in characters, as Python counts |
| JavaScript | `node --permission`, which refuses files, programs and workers | 19 ms | Places are in UTF-16 units and are converted |
| Java | `java -Xmx64m` with the helper as one source file | 0.36 s | Needs a JDK. A compiled helper would be faster, but is a program to ship |
| C# | A compiled helper: .NET has no way to run source without building it | about 30 ms, after a build of 7 s | Ship a small compiled file, or build it once on the person's computer |

Measured on 2027-01-01 on one Linux machine, medians of 3 to 7 starts, with Python 3.13, Node 22 and the .NET 11 SDK. A pattern that doubles its time with each character ran in Python and in Node until it was ended from outside after two seconds. .NET can also stop such a pattern by itself.

## Questions for the owner {#questions}

1. May Sorite start these helpers, as proposed?
2. Which first? **Recommended: Python and JavaScript.** They start quickly and need nothing that is compiled. Java comes next, for people with a JDK. C# waits for a separate decision about shipping a compiled helper.

## Consequences

- If approved: tests compare each engine's answer with the runtime on a fixed list of patterns where engines differ, in the extended tier, where the runtimes are installed.
- C and C++ stay without an engine: `std::regex`, Boost, PCRE2 and RE2 are all in use, and the code does not say reliably which one it is.
- If not approved: the playground stays as it is, which is honest but incomplete.
