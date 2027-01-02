# 0123: One form for graphs, and who draws them

- Status: **Proposed**, 2027-01-02. It is built with package P4E-002 and waits for the owner's acceptance with it.
- Date: 2027-01-02
- Builds on [0070](./0070-extension-metadata-classification-and-discovery.md) (categories), [0078](./0078-extension-source-layout.md) (no extension depends on another), [0099](./0099-semantic-fact-model-and-provider-tiers.md) (how sure a fact is).

## Context

Sorite knows several graphs: projects and their references, the packages of a project, callers, types. Each had its own form, and only the first could be drawn. Diagrams, database relations, injection and test impact are planned and will need to draw graphs too. The rules about layers belong to the core and have to work without any picture.

## Decision

1. **One form, `ide_contracts::graph` 1.0.** Nodes have a key, a name, a kind, a group and a version. Edges have a relation and a basis: declared, locked, resolved or inferred. It is data, and knows no language, file or window.
2. **A graph says what is missing**: sentences about what its source could not tell, and whether a limit cut it.
3. **Facts stay where they are.** The core makes the form from the project model, the dependency graphs and the open hierarchy. Nothing is found or read a second time.
4. **The extension computes.** `ide-architecture` has neighbours, ways, cycles, folding, comparison, places of boxes and lines, and export, for any graph of this form. It reads no file and starts nothing.
5. **The host draws**, with its own components. An extension that has a graph needs no drawing of its own.
6. **Rules stay in the core.** They are checked and reported with the extension off. That a cycle is not allowed is such a rule as well.

## Alternatives

| | Why not |
|---|---|
| The package graph as the common form | It has words for package managers that callers and types do not have |
| A graph library (`petgraph`) or Graphviz | A new dependency, or a program to start, for a few hundred lines. Neither knows about the basis of a relation. |
| The picture in a WebView | A process for each diagram, and no keyboard and screen reader support of the native window |

## Consequences

- A new source of edges, such as imports between modules, appears in the diagram without a change there.
- The places are computed for layers, which suits "who uses whom". Undirected graphs need another arrangement.
- Adding a kind or a relation is a minor version.

## Questions for the owner {#questions}

1. Is the form accepted as version 1.0?
