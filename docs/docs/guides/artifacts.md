---
title: Inspecting build outputs
---

# Inspecting build outputs

Sorite opens compiled files (JARs and class files, .NET assemblies, native executables and libraries, Python bytecode, generated JavaScript, ZIP archives) as **read-only tabs** in the editor area. Nothing in the file is run: Sorite reads it. How each format is read is in [artifact inspection](../architecture/artifact-inspection.md).

## Opening one

- Right-click a file in the Project tool window and choose **Inspect Artifact**, or run **Inspect Artifact** from the command palette and give the path.
- The tab shows a progress line while the file is read. **Cancel** in the tab (or **Cancel Artifact Inspection** in the palette) stops it.
- If the file changes on disk, the tab says so; **Inspect Again** reads it again.

## Reading it

The left column has the **summary** (kind, entries, versions), any **warnings**, the **contents** tree and the **symbols**. Type in **Filter** to narrow the tree and the symbols; a match keeps the rows above it, so you see where it is.

Click a row to see its document on the right: a stored file, bytecode, IL, disassembly, decompiled source or a generated file. The line under the title says where the text comes from. Decompiled text is marked as such: it is not the original source.

Lines with a bar in the gutter lead somewhere: to the source line they were compiled from, or to another document of the same file. **Double-click** such a line, or put the caret on it and choose **Follow Line**. A source file in your workspace opens in an editor; a source stored in the artifact (a JAR with sources) opens in the same tab.

## Comparing two builds

Inspect both files, then choose **Compare With…** in one tab (or **Compare Artifacts…** in the palette) and pick the other. The differences (entries added, removed or changed, and summary values) appear above the columns; **Close Comparison** hides them.

## Compiler listings

In a trusted folder, right-click a Rust, C, C++ or Python source file and choose **Show Compiler Listing…** to see its assembly, LLVM IR, MIR or bytecode. Pick the kind, and debug or release where they differ. The listing opens in its own tab. If no compiler is found, or more than one fits equally well, the reason is shown: select a toolchain in the Toolchains tool window.
