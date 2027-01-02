# 0128: Components of a user interface

- Status: **Proposed**, 2027-01-02. Decisions 1 to 5 are built with package P4E-031, in an extension that is off until it is switched on. Decision 6 is not built. Angular, Vue and Blazor (P4E-066 to 068) are to use the same contract, so it is reviewed before they do.
- Date: 2027-01-02
- Builds on [0042](./0042-ecosystem-language-crates.md) (language crates), [0044](./0044-native-workbench-and-editor.md) (native workbench and previews on demand), [0123](./0123-graph-contract.md) (one form for graphs).

## Context

React, Angular, Vue and Blazor all have components that are given something, use others and are used by others. Each framework writes it in its own way. Four windows with four ways to read and join a project would be four times the same work.

## Decision

1. **The language reads, the core joins, the workbench shows.** A `ComponentReader` of a framework module (`ide_language_api::components` 0.1, provider contract 3.64) reads one file and says what is written there. It opens nothing and asks nothing.
2. **The contract has no word of one framework.** It has components with what they can be given, uses with when and through what, hooks with a title that the framework names, contexts, routes, stories, and names that stand for others. It stays at 0.x until a second framework has a reader and the two were compared.
3. **Names are followed by the core**: imports, files that give on what others have, the settings files of the language, and packages of the workspace. No language server is started. This is a reading of the source and no type check, and it says so.
4. **What is not known is said.** A use is a component of the project, one of a package, or unknown with the reason. A type that is not read is named beside the props. Nothing is guessed from a name.
5. **One scan.** Components are read with the facts of the framework, in the same pass, on a worker, when a person asks. Files beside the source folders are read for components only. Diagrams are those of Sorite Architecture.
6. **Running code is another step** (proposed, not built). A preview or a look into a running application needs all of this:
   - A person starts it, after reading the command and whose code runs, in a folder that may run code.
   - It uses what the project already has, its Storybook or its development server. Sorite brings no bundler and installs nothing.
   - It is shown in the existing preview host, limited to the address that was started, and nothing stays warm.
   - What was observed and what the source says are never mixed in one list.
   - Sorite stops only what it started.

## Alternatives

| | Why not |
|---|---|
| Ask the TypeScript server | It starts a process with hundreds of megabytes for questions that the source answers, and has no question for "which components does this one use". Types of packages could come from it later, when it runs already |
| A reader for each explorer | Four times the same join and window |
| Show the running application first | It runs the code of the project to answer what reading it can |

## Consequences

- It works without `node_modules`, without an installation and in a folder that is not trusted.
- Types that the language computes (`Omit<…>`, types of packages) stay names.
- A project has one reader. A project that mixes two frameworks shows one of them.

## Questions for the owner {#questions}

1. Are decisions 1 to 5 accepted, so that Angular, Vue and Blazor may use the contract?
2. May previews be built as decision 6 says, beginning with the project's own Storybook?
