---
title: LINQ Inspector
---

# LINQ Inspector

See what each LINQ query in a C# file does before you run it: which operators it has, what type passes from one to the next, and whether it runs where it is written or later.

![The LINQ Inspector beside a C# file: five queries with their operators, types and when each runs.](/img/docs/linq-inspector/compiler.png)

## Open it

1. Open a C# file.
2. Run **Inspect LINQ Queries** from the command search or the editor's context menu.
3. Click a query or an operator to go to it. Point at an operator for the method and the reason behind its label.

Nothing is analysed until you ask. After an edit the window says that it is out of date; press **Refresh**.

![The LINQ Inspector after an edit, with a warning that the file changed.](/img/docs/linq-inspector/stale.png)

## Read it

| Label | Meaning |
|---|---|
| **Deferred: nothing runs here** | The line only builds the query. It runs when something iterates the result |
| **Runs here** | An operator such as `ToList` or `Count`, or a loop, runs the query on this line |
| **deferred, streams** | Hands on each element as it reads it |
| **deferred, reads all input first** | Reads a whole input before its first result, as sorting does |
| **runs now, keeps the elements** | Makes a collection |
| **runs now, returns one value** | Makes one value |
| **Not established** | A method whose behaviour nothing states, such as one of your own |

For `IQueryable`, the window adds that a query provider decides what really runs. It does not know the SQL, the number of rows or how often a query runs, and it never runs your code to find out.

## Approximate or from the compiler

By default the list is **approximate**: Sorite reads the names in the file and shows no types. It can miss queries that only use everyday names, such as `orders.Count()`, and can take a method of the same name on another type for LINQ.

![The same file with approximate facts: no types, and a note that the compiler's facts need the Roslyn server.](/img/docs/linq-inspector/approximate.png)

Compiler facts need the experimental Roslyn language server and Sorite's extension for it:

1. Turn on the [Roslyn language server](../languages/csharp.md#try-the-roslyn-language-server-experimental) at version `5.13.0-1.26514.10`. The extension refuses every other version.
2. Build the extension from Sorite's source: `dotnet build extensions/languages/dotnet/roslyn/src -c Release -o <folder>`.
3. Copy `Sorite.Roslyn.dll` to `server-extensions` in Sorite's configuration folder.

The approximate list then appears first, and the compiler's facts replace it. If the versions, the text or the project no longer match, the window keeps the approximate list and says why.

:::warning[The extension runs inside the language server]
Only put a file there that you built or trust. Sorite never loads one from an opened folder, and starts no language server in a folder you have not trusted.
:::

## Limits

- One file at a time, for one target framework: the one you selected for the project, or else the newest. The window names it.
- C# only. Visual Basic and F# queries are not read.
- Query syntax is shown as the operators it stands for.
