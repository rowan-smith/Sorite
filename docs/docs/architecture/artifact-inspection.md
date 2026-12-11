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

Phase 3 021 built the shared machinery and the archive inspector. Phase 3 022 added the [.NET assembly inspector](#net-assemblies) (IL, PDB source lines and decompiled C#), and 023 the [Java class inspector](#java-classes-and-jars) (bytecode, line tables and decompiled Java). Other inspectors plug into the same contract.

:::warning Inspected files are untrusted
An artifact can be damaged or built to attack the reader: a zip bomb, `../` paths, millions of entries, nested archives, huge members. Sorite reads it as data within fixed limits. Nothing it inspects is executed, loaded as a library or imported. The one exception to "nothing runs" is an optional external tool, such as a decompiler. It runs on a private copy, under supervision, only in trusted folders (see [External tools](#external-tools)).
:::

## How it fits together

```mermaid
flowchart LR
  UI["Frontend<br/>(artifact.inspect)"] --> Core["ide-core<br/>artifacts subsystem"]
  Core -- "bytes + file name" --> Worker["worker thread<br/>(cancel + deadline)"]
  Worker --> Reg["provider registry<br/>sorite.artifact.provider 1.0"]
  Reg --> Archive["built-in archive inspector"]
  Reg --> Assembly[".NET assembly inspector<br/>(sorite.csharp)"]
  Reg --> Class["Java class inspector<br/>(sorite.java)"]
  Reg --> Other["other registered inspectors"]
  Core -- "tool documents" --> Tool["external tool<br/>(supervised, private copy)"]
  Core -- "Invalidation::Artifacts" --> UI
```

- **`ide-artifacts`** holds the contract (`ArtifactProvider`: `sniff`, `inspect`, `document`), the limits, the bounded ZIP reader, the archive inspector, search and compare. It never reads files.
- **The `artifacts` subsystem** in `ide-core` owns the registry, the open artifacts, their documents and a cache. It reads the file itself, checks access and runs providers in the background.

A provider is admitted through `ProviderHeader::admit` like every other contract (ADR 0051). The first provider whose `sniff` accepts the first 512 bytes reads the artifact. The bundled language modules' inspectors are asked first, then the generic archive inspector, then any other registered ones. So a JAR goes to the Java inspector, which also shows the archive's members. Built-in inspectors register through the same path, `Ide::register_artifact_provider`, that tests use for synthetic ones. A bundled language module contributes its inspectors under its own id (`ide_languages::provider::bundled_artifact_providers`), so the .NET inspector is `sorite.csharp/assembly` and the Java one `sorite.java/bytecode`.

A provider can also name **companion files** (`ArtifactProvider::companions`), such as the `.pdb` beside a `.dll`. The core reads the ones that exist, bare names in the same folder only, at most 4, under the same rules and limits as the artifact. Their bytes count as part of the artifact's content, so a new `.pdb` beside the same `.dll` is new content.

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
- **Access.** Inspection is a content query (`Query(Content)`). It needs no trust because nothing runs. A document made by an external tool needs `WorkspaceExecution` trust as well. Artifacts of a folder that is closed, or whose access changes, are closed.
- **Providers are checked, not trusted.** A panic, or a result over the limits (too many items, too much text, mappings out of order or past the end), is a failure of that provider. The session goes on.
- **Deadlines.** Each call checks its budget as it goes. A provider that ignores it is cancelled when the deadline passes, and its answer is dropped. Its thread still counts against the two running jobs until it stops.

## Identity and staleness

An inspection belongs to the bytes it read, identified by their length and a content hash. The cache is keyed by provider and content, so the same bytes at two paths, or opened twice, are inspected once.

Once a second, the core compares each open artifact's size and modification time with what it read. When they differ, the artifact is marked **stale** and `Invalidation::Artifacts` (invalidation vocabulary 1.5) is reported. The earlier inspection stays visible with the stale mark. A document opened later re-reads the file and refuses to show text from other bytes. **Inspect again** (`Ide::refresh_artifact`) reads the new version.

## Virtual documents and navigation

A virtual document has a key, a title, an optional language, its text and a **provenance**: stored in the artifact, read from metadata, decompiled (not the original source), disassembled, or generated. There is no operation that edits or saves it.

A document can map lines to another document of the same artifact, or to a source path as the artifact records it. The core looks for a recorded source path inside the open folders: first as given, then by its trailing parts (longest first, at most 8 parts) at the folder root and under `src/main/java`, `src/main/kotlin`, `src/main/scala` and `src`. Build machines record their own absolute paths (`/src/app/Lib.cs`, `C:\build\app\Lib.cs`), and only the trailing parts can match. Links are never followed.

Navigation also goes the other way. An inspection can carry **source anchors** (a recorded source line and the document line made from it). `Ide::artifact_lines_for_source(path, line)` returns the document lines made from a workspace source line: exact matches, or else the nearest earlier line of that file. Only anchors whose recorded path resolves to that same file count, so another file with the same name does not match. `Ide::find_artifact_symbol(name)` finds a symbol by its full or trailing name (`Calculator` finds `Acme.Tools.Calculator`) in every inspected artifact. This is how go-to-definition reaches a compiled dependency. When the source is not found, or a line has no mapping, navigation returns **unmapped** with the reason, so the person sees why.

The archive inspector maps a class to the `.java` or `.kt` member that the archive itself carries, as in a sources JAR. Classes without one are listed as unmapped. Assemblies inside a NuGet package are left to their own inspector (022).

## External tools

An inspector can offer a document that an external tool makes (`DocumentEntry.tool`: a `ToolRequest` naming the tool, its arguments, the output language and what to say when it is missing). The provider never runs anything; the core does:

1. The folder must allow `WorkspaceExecution`. Otherwise the document fails with the reason, and nothing runs.
2. The tool is resolved by id through the shared toolchain service (probes, overrides and selection, `Role::Service`), with the environment its toolchain needs. When it is not found, the document shows the provider's install hint, followed by the resolver's explanation.
3. The artifact and its companions are copied to a new private temporary folder. The tool runs there through `ide_process::Supervisor`, never on the workspace file. It gets the minimal environment plus `DOTNET_` and `JAVA_` variables, its standard output is captured up to the document limit (cut at a line end and marked truncated), and its standard error keeps a short tail.
4. The time limit is 30 s, or the inspection limit if that is longer, because the tool starts a runtime first. Cancelling kills the process tree. Running past the deadline is a time-out, and a failure shows the tool's first error line.

The document has the provenance the inspector gave it (decompiled) and no line mappings: the tool does not say where each line came from.

## .NET assemblies

`ide-lang-dotnet` contributes the assembly inspector (`sorite.csharp/assembly`). It accepts `.dll`, `.exe` and `.winmd` files that start with `MZ`. Its reader is Sorite's own safe, bounded reader of ECMA-335: the PE and CLI headers, the metadata streams and tables (including the portable PDB tables), coded indexes, signatures, method bodies and exception clauses, and CIL opcodes. It never loads the assembly and never runs it.

- **Metadata tree and symbols.** Name, version, runtime and references; then namespaces, types (nested types under their parent), and the fields, methods and properties of each type with their signatures. Types and methods are searchable symbols that lead to their IL.
- **IL documents** (`il/<type>`, disassembled), one per type. Each method has its header, locals, `.maxstack`, and every instruction with its offset, operands resolved to names (tokens, strings, branch targets, switch tables). `try`, `catch`, `finally`, `fault` and `filter` regions are marked.
- **Source lines.** The portable PDB is read from the `.pdb` beside the assembly, or from inside it (embedded, deflate-compressed). It is used only when its id matches the assembly's CodeView record; a PDB from another build is refused with a warning. Sequence points map IL lines to source lines, and source anchors map back. Without a PDB, the IL still shows, unmapped, with the reason.
- **Decompiled C#** (`cs/<type>`) comes from ILSpy's command-line tool, `ilspycmd` (MIT licence), run as an [external tool](#external-tools) with `-t <type>`. The person installs it with `dotnet tool install --global ilspycmd`; Sorite does not bundle or download it. The toolchain probes find it in `~/.dotnet/tools` or on `PATH` (tool kind `decompiler`).

**Choice of tools.** Sorite does not implement a decompiler (the task says not to). For reading metadata and IL, the existing Rust crates were evaluated. `dotscope` (0.8, Apache-2.0) reads metadata and IL, but it is large and also includes emulation and deobfuscation that an IDE has no use for. A small reader of its own, with explicit limits and fuzzed by tests, is easier to bound and review. For C#, ILSpy is the reference open-source decompiler. Its MIT licence allows redistribution, but bundling it would add a .NET runtime dependency to every build. Sorite runs it only when it is installed.

## Java classes and JARs

`ide-lang-java` contributes the class inspector (`sorite.java/bytecode`). It accepts `.class` files (starting with `CAFEBABE`) and `.jar` and `.war` archives. Its class file reader is Sorite's own: the constant pool (including the two slots of `long` and `double`, and modified UTF-8), the class header, fields, methods, and the attributes an IDE shows (`Code`, `LineNumberTable`, `LocalVariableTable`, `SourceFile`, `Signature`, `Exceptions`, `ConstantValue`). It decodes every JVM instruction, including `tableswitch`, `lookupswitch` and `wide`. Classes are never loaded or run.

- **The archive view stays.** For a JAR, the inspection starts from the archive inspector's (members, manifest, text documents and nested archives). The decoded classes replace its class entries. A class that cannot be decoded stays listed as the archive lists it, with a warning.
- **Metadata and symbols.** Each class has its kind (class, interface, enum, record, annotation), Java version, fields with types and methods with signatures. Classes and methods are searchable symbols (`com.acme.shop.Cart.add`), and nested classes are written with a dot.
- **Bytecode documents** (`bytecode/<member>`, disassembled), one per class. Each method has its header, `max_stack` and `max_locals`, its local variables with their ranges, and every instruction at its offset. Operands are resolved through the constant pool (`getfield com/acme/shop/Cart.total:I`, `ldc "text"`), branch targets are shown as offsets, and the exception table is listed with the caught class, or `any (finally)`. A test compares every instruction with the JDK's `javap`.
- **Source lines.** The line table maps instructions to lines of the source the compiler recorded (package folder plus `SourceFile`, such as `com/acme/shop/Cart.java`). When the JAR carries that source, as a sources JAR does, lines map to that member's document instead. Source anchors give the way back. A class compiled without debug data (`-g:none`) shows its bytecode unmapped, with the reason.
- **Decompiled Java** (`java/<member>`, for outer classes; nested classes are decompiled inside them) comes from [Vineflower](https://vineflower.org/) (Apache-2.0), run as an [external tool](#external-tools). It is found as a `vineflower` command: one from a package manager, or a script on PATH that runs `java -jar vineflower.jar "$@"`. For a JAR, Sorite passes `--only=<class path>`, so only that class and its nested classes are printed.

**Choice of tools.** Sorite does not implement a decompiler. Of the maintained open-source Java decompilers, Vineflower (a Fernflower fork, Apache-2.0) follows current Java versions. CFR (MIT) has had no release since 2021. Procyon (Apache-2.0) is updated rarely. JD-Core is GPL. No Rust crate covers class files with the bounds an inspector needs, and the class file format is small, so Sorite reads it itself.

## Commands, progress and AI

- `artifact.inspect` (Explorer context menu, palette) and `artifact.compare` are carried out by a frontend that picks the files. `artifact.cancel` cancels every running inspection.
- Each inspection is reported in the notification service. Cancelling the notification cancels the inspection.
- The AI context source `sorite.context.artifact` shares an inspection's summary, or one open document headed with its provenance (for example `[decompiled: not the original source text from Lib.dll]`). Like every context source, it needs the folder's sharing permission.

## Limitations

- ZIP-based archives, .NET assemblies and Java class files are read so far. Native binaries are listed, not decoded. Native machine code is never decompiled.
- .NET: only portable PDBs are read. A Windows (MSF) PDB is not used, and a warning says that source lines are not shown. Assemblies with uncompressed metadata tables (the `#-` stream of edit-and-continue builds) are refused as unsupported. Decompiled C# has no line mappings, and needs a trusted folder and `ilspycmd`.
- Java: decompiled Java has no line mappings, and needs a trusted folder and a `vineflower` command. `--only` matches by prefix, so `Cart` also prints a sibling class named, for example, `CartItem`. Generic signatures are noted but not applied to field and parameter types. Classes in nested archives (a JAR inside a WAR) stay listed, not decoded.
- Staleness is checked on the artifact itself. A companion (`.pdb`) rewritten on its own is noticed only when the artifact is inspected again.
- A provider that never checks its budget keeps its thread until it returns. Only built-in, compiled-in inspectors exist; there is no executable extension runtime.
- Staleness is noticed from metadata. A rewrite that keeps the same size and timestamp is caught when a document is next opened.
- **Unified UI:** the native viewer opens artifacts as read-only tabs in the editor workspace (U8), with the shared read-only indicator. It is built with the native workbench after NF-018. The WebView is not extended.
