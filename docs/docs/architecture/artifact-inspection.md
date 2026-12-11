---
title: Artifact inspection
---

# Artifact inspection

Sorite can open a compiled artifact, such as a JAR, a NuGet package, a Python wheel or any ZIP-based archive, and show what is inside it without running it:

- a summary and a metadata tree;
- searchable symbols (classes, modules, assemblies);
- read-only **virtual documents**, each labelled with where its text came from;
- navigation from a line or a symbol to another virtual document or to a source file in the workspace;
- a comparison of two versions.

Phase 3 021 built the shared machinery and the archive inspector. The .NET IL viewer and decompiler (022) and other inspectors plug into the same contract.

:::warning Inspected files are untrusted
An artifact can be damaged or built to attack the reader: a zip bomb, `../` paths, millions of entries, nested archives, huge members. Sorite reads it as data within fixed limits. Nothing it inspects is executed, loaded as a library or imported.
:::

## How it fits together

```mermaid
flowchart LR
  UI["Frontend<br/>(artifact.inspect)"] --> Core["ide-core<br/>artifacts subsystem"]
  Core -- "bytes + file name" --> Worker["worker thread<br/>(cancel + deadline)"]
  Worker --> Reg["provider registry<br/>sorite.artifact.provider 1.0"]
  Reg --> Archive["built-in archive inspector"]
  Reg --> Other["other registered inspectors"]
  Core -- "Invalidation::Artifacts" --> UI
```

- **`ide-artifacts`** holds the contract (`ArtifactProvider`: `sniff`, `inspect`, `document`), the limits, the bounded ZIP reader, the archive inspector, search and compare. It never reads files.
- **The `artifacts` subsystem** in `ide-core` owns the registry, the open artifacts, their documents and a cache. It reads the file itself, checks access and runs providers in the background.

A provider is admitted through `ProviderHeader::admit` like every other contract (ADR 0051). The first provider whose `sniff` accepts the first 512 bytes reads the artifact. Built-in inspectors register through the same path, `Ide::register_artifact_provider`, that tests use for synthetic ones.

## Limits

Every bound ends the work with an error, or marks the result as partial. It never leads to more work.

| Bound | Default |
|---|---|
| File size read from disk | 64 MiB |
| Entries in one archive (checked before the directory is read) | 20,000 |
| Archives inside archives | 3 levels |
| Expanded size of one member, and its ratio to its compressed size | 16 MiB, 200:1 |
| Expanded bytes in one inspection | 256 MiB |
| Items in a result, text of one document, mappings | 20,000; 4 MiB; 200,000 |
| Time of one call | 10 s |
| Artifacts open, inspections running, requests waiting | 16, 2, 16 |
| Documents kept per artifact, inspections cached | 32, 8 |

Member names with `..`, absolute paths, backslashes or control characters are shown with a warning and are never opened. Members that are encrypted or that use an unsupported compression are listed but not read.

## Safety in the host

- **Reading.** The file must be inside an open folder. It is opened relative to that folder without following links anywhere on the path, special files are refused, and the size is bounded. A provider receives bytes and a file name, never a path.
- **Access.** Inspection is a content query (`Query(Content)`). It needs no trust because nothing runs. Artifacts of a folder that is closed, or whose access changes, are closed.
- **Providers are checked, not trusted.** A panic, or a result over the limits (too many items, too much text, mappings out of order or past the end), is a failure of that provider. The session goes on.
- **Deadlines.** Each call checks its budget as it goes. A provider that ignores it is cancelled when the deadline passes, and its answer is dropped. Its thread still counts against the two running jobs until it stops.

## Identity and staleness

An inspection belongs to the bytes it read, identified by their length and a content hash. The cache is keyed by provider and content, so the same bytes at two paths, or opened twice, are inspected once.

Once a second, the core compares each open artifact's size and modification time with what it read. When they differ, the artifact is marked **stale** and `Invalidation::Artifacts` (invalidation vocabulary 1.5) is reported. The earlier inspection stays visible with the stale mark. A document opened later re-reads the file and refuses to show text from other bytes. **Inspect again** (`Ide::refresh_artifact`) reads the new version.

## Virtual documents and navigation

A virtual document has a key, a title, an optional language, its text and a **provenance**: stored in the artifact, read from metadata, decompiled (not the original source), disassembled, or generated. There is no operation that edits or saves it.

A document can map lines to another document of the same artifact, or to a source path as the artifact records it. The core looks for a recorded source path inside the open folders: first as given, then under `src/main/java`, `src/main/kotlin`, `src/main/scala` and `src`. Links are never followed. When the source is not found, or a line has no mapping, navigation returns **unmapped** with the reason, so the person sees why.

The archive inspector maps a class to the `.java` or `.kt` member that the archive itself carries, as in a sources JAR. Classes without one are listed as unmapped. Assemblies inside a NuGet package are left to their own inspector (022).

## Commands, progress and AI

- `artifact.inspect` (Explorer context menu, palette) and `artifact.compare` are carried out by a frontend that picks the files. `artifact.cancel` cancels every running inspection.
- Each inspection is reported in the notification service. Cancelling the notification cancels the inspection.
- The AI context source `sorite.context.artifact` shares an inspection's summary, or one open document headed with its provenance (for example `[decompiled: not the original source text from Lib.dll]`). Like every context source, it needs the folder's sharing permission.

## Limitations

- Only ZIP-based archives are read so far. Class files, IL and native binaries are listed, not decoded. Native machine code is never decompiled.
- A provider that never checks its budget keeps its thread until it returns. Only built-in, compiled-in inspectors exist; there is no executable extension runtime.
- Staleness is noticed from metadata. A rewrite that keeps the same size and timestamp is caught when a document is next opened.
- **Unified UI:** the native viewer opens artifacts as read-only tabs in the editor workspace (U8), with the shared read-only indicator. It is built with the native workbench after NF-018. The WebView is not extended.
