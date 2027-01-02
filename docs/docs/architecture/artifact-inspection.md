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

Phase 3 021 built the shared machinery and the archive inspector. Phase 3 022 added the [.NET assembly inspector](#net-assemblies) (IL, PDB source lines and decompiled C#), and 023 the [Java class inspector](#java-classes-and-jars) (bytecode, line tables and decompiled Java). 024 added the [native binary inspector](#native-binaries) (disassembly with DWARF source lines) and [compiler listings](#compiler-listings) (assembly, LLVM IR and Rust MIR made from a source file). 025 added [Python bytecode](#python-bytecode) and [generated JavaScript](#generated-javascript-and-source-maps) with its source map. The `sorite.sql` extension added [saved SQL execution plans](#saved-sql-execution-plans) (2026-12-16), `sorite.image-inspector` [images](#images) and `sorite.font-inspector` [fonts](#fonts) (2027-01-01). Other inspectors and listing providers plug into the same contracts.

:::warning Inspected files are untrusted
An artifact can be damaged or built to attack the reader: a zip bomb, `../` paths, millions of entries, nested archives, huge members. Sorite reads it as data within fixed limits. Nothing it inspects is executed, loaded as a library or imported. The one exception to "nothing runs" is an optional external tool, such as a decompiler. It runs on a private copy, under supervision, only in trusted folders (see [External tools](#external-tools)).
:::

## How it fits together

```mermaid
flowchart LR
  UI["Frontend<br/>(artifact.inspect)"] --> Core["ide-core<br/>artifacts subsystem"]
  Core -- "bytes + file name" --> Worker["worker thread<br/>(cancel + deadline)"]
  Worker --> Reg["provider registry<br/>sorite.artifact.provider 1.2"]
  Reg --> Archive["built-in archive inspector"]
  Reg --> Assembly[".NET assembly inspector<br/>(sorite.csharp)"]
  Reg --> Class["Java class inspector<br/>(sorite.java)"]
  Reg --> Native["built-in native inspector"]
  Reg --> Gen["generated JavaScript<br/>(sorite.javascript)"]
  Reg --> Sql["SQL execution plans<br/>(sorite.sql)"]
  Reg --> Other["other registered inspectors"]
  Core -- "tool documents" --> Tool["external tool<br/>(supervised, private copy)"]
  Core -- "listings" --> LP["listing providers<br/>(compiler, sorite.python)"]
  LP -. "plan" .-> Compiler["compiler or interpreter<br/>(trusted, output to stdout)"]
  Core -- "Invalidation::Artifacts" --> UI
```

- **`ide-artifacts`** holds the contract (`ArtifactProvider`: `sniff`, `inspect`, `document`, `picture`, `font_file`), the limits, the bounded ZIP reader, the archive inspector, search and compare. It never reads files.
- **The `artifacts` subsystem** in `ide-core` owns the registry, the open artifacts, their documents and a cache. It reads the file itself, checks access and runs providers in the background.

A provider is admitted through `ProviderHeader::admit` like every other contract (ADR 0051). The first provider whose `sniff` accepts the first 512 bytes reads the artifact. The bundled language modules' inspectors are asked first, then the generic archive inspector, then the native inspector, then any other registered ones. So a JAR goes to the Java inspector, which also shows the archive's members. Built-in inspectors register through the same path, `Ide::register_artifact_provider`, that tests use for synthetic ones. A bundled language module contributes its inspectors under its own id (`ide_languages::provider::bundled_artifact_providers`), so the .NET inspector is `sorite.csharp/assembly` and the Java one `sorite.java/bytecode`.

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
3. The artifact and its companions are copied to a new [private folder](./security.md#shared-temporary-folder) in Sorite's cache. The tool runs there through `ide_process::Supervisor`, never on the workspace file. It gets the minimal environment plus `DOTNET_` and `JAVA_` variables, its standard output is captured up to the document limit (cut at a line end and marked truncated), and its standard error keeps a short tail. The temporary folder keeps the workspace file untouched; it is not security containment. The tool runs with the user's rights, which is why it needs `WorkspaceExecution` trust.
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
- **Decompiled Java** (`java/<member>`, for outer classes; nested classes are decompiled inside them) comes from [Vineflower](https://vineflower.org/) (Apache-2.0), run as an [external tool](#external-tools). It is found as a `vineflower` command: one from a package manager, or a script on PATH that runs `"$JAVA_HOME/bin/java" -jar vineflower.jar "$@"`. Tools run with a minimal environment that keeps `JAVA_` variables, so a script should find Java through `JAVA_HOME` rather than `PATH`. For a JAR, Sorite passes `--only=<class path>`, so only that class and its nested classes are printed.

**Choice of tools.** Sorite does not implement a decompiler. Of the maintained open-source Java decompilers, Vineflower (a Fernflower fork, Apache-2.0) follows current Java versions. CFR (MIT) has had no release since 2021. Procyon (Apache-2.0) is updated rarely. JD-Core is GPL. No Rust crate covers class files with the bounds an inspector needs, and the class file format is small, so Sorite reads it itself.

## Native binaries

The built-in native inspector (`sorite.artifacts/native`, crate `ide-artifacts-native`) reads ELF, PE/COFF and Mach-O executables, shared libraries and object files, and static libraries (`.a`, `.lib`, `.rlib`; at most 512 members). It parses them with the `object` crate. Nothing is loaded or run.

- **Metadata.** Format, architecture, kind (executable, library, object), endianness, entry point and whether debug information is present; the sections with their addresses and sizes.
- **Functions** are the symbols (demangled Rust and C++ names), then the dynamic symbols. A stripped binary has neither, so each executable section is listed as a whole, with a note that it is stripped.
- **Assembly documents** (`asm/<section>/<address>`, disassembled), one per function, at most 1 MiB of code each. Every line has the address, the bytes and the instruction, decoded by `iced-x86` for x86 and x86-64 (Intel syntax) and by `yaxpeax-arm` for AArch64. Other architectures (RISC-V, for example) show `.byte` lines and say so. A test compares every instruction with `llvm-objdump`.
- **Source lines.** For linked executables and libraries, DWARF line tables (`gimli` and `addr2line`) map each instruction to its source line, and source anchors map back. Relocatable objects are shown without lines, because their addresses are not final. A binary without DWARF is shown unmapped, with the reason.
- **Debugger addresses.** The inspection lists each function's address range. `Ide::artifact_address(id, address)` gives the document and line that show an address, so a debugger's current instruction (its address minus the module's load bias) can be shown in the artifact's view.

**Choice of tools.** `object`, `gimli` and `addr2line` are the standard Rust readers for these formats, maintained by the gimli-rs project and used by the Rust standard library's backtraces. `iced-x86` is a complete, maintained x86 decoder; `yaxpeax-arm` covers AArch64. Each is used with default features off and is safe Rust in the paths Sorite calls. Native machine code is never decompiled to source.

## Compiler listings

Listings come from **listing providers** (`ide_artifacts::ListingProvider`), so the language knowledge stays in the language modules and the core stays generic. A provider says which listings a file can have (`kinds`), how to ask a tool for one (`plan`: tool id and arguments, best first), and how to read the tool's output (`read`). It never runs anything or reads files: the host resolves the tool, checks trust, reads the nearest context files the provider names (such as `Cargo.toml`, at most 4), runs the tool and keeps the result. The built-in provider `sorite.artifacts/compiler` covers Rust, C and C++; `sorite.python/bytecode` covers Python.

A listing is what a compiler makes of one source file: assembly, LLVM IR or Rust MIR, in a debug (`-O0`, full debug information) or release (`-O2`/`opt-level=3`, line tables) profile. `Ide::generate_listing(source, request)` makes one and opens it like an artifact, with one document (`listing`), the functions as symbols and source anchors. So search, navigation in both directions, staleness and cancelling work the same as for an artifact.

```mermaid
sequenceDiagram
  participant UI as Frontend
  participant Core as artifacts subsystem
  participant C as rustc / clang / gcc
  UI->>Core: generate_listing(file, kind, profile)
  Core->>Core: trust? compiler resolved?
  Core->>C: compile, listing to stdout (private working folder)
  C-->>Core: assembly / IR / MIR
  Core-->>UI: Invalidation::Artifacts (listing ready)
```

- **Explicit and trusted.** Making a listing runs the compiler, so it needs the folder's `WorkspaceExecution` trust, like a task. The compiler is found by the toolchain service (`rustc`, then `clang` or `gcc`). When several fit equally well, none is picked until the person selects one (for example with a tool override).
- **Nothing else is written.** The compiler reads the source where it is and writes only the listing, to its standard output. It works in a private folder of its own and runs supervised, within 60 s, the document size limit and the cancel token. Nothing compiled is run. Neither the temporary folder nor standard-output-only output is security containment: the compiler runs with the user's rights, so a listing needs `WorkspaceExecution` trust (ADR 0075).
- **Rust** files are compiled alone with `rustc` (one codegen unit). The edition comes from the nearest `Cargo.toml` (otherwise 2021), and the file is a binary crate when it has `fn main(`, otherwise a library. **C and C++** use `clang`, or `gcc` for assembly. GCC writes no LLVM IR, and only Rust has MIR.
- **Source lines** come from the compiler's own markers: `.file` and `.loc` directives in assembly (DWARF), `.cv_file` and `.cv_loc` for MSVC targets (CodeView), and `!dbg` locations in LLVM IR. MIR has none.
- **Debug against release.** `Ide::compare_listings(before, after)` lists the functions whose instruction counts differ, and the ones present in only one listing (inlined or removed).

## Python bytecode

`ide-lang-python` contributes the listing provider `sorite.python/bytecode` for `.py`, `.pyw` and `.pyc` files. The selected interpreter lists its own bytecode, so the opcodes are right for its version and implementation:

- It runs as `python -I -S -B -c <script> <file>`: in Python's isolated mode (no environment variables, user site or script folder on the path; this is not a security boundary), without `site`, and writing no `.pyc`. Its working folder is private and temporary.
- The script **compiles** the source with `compile()`. Nothing is imported and no module code runs; a test proves it with a module that imports a missing module and writes a sentinel file at import time.
- A **`.pyc`** is read with `marshal` only when its magic number is the interpreter's own. Another version's file is refused with both versions named, and Python older than 3.8 is refused.
- The listing has every code object (module, classes, functions, nested functions) with its flags, arguments, locals, stack size, constants, names and variables, and every instruction with its offset, operation, resolved argument and jump-target mark. Instructions map to their source lines and back.

:::note Why the interpreter, and not a Rust reader
Python's bytecode and its line tables change with every minor version and differ between implementations. A reader in Sorite would always lag behind and could disagree with the interpreter that actually runs the code. `dis` cannot disagree with its own interpreter.
:::

## Generated JavaScript and source maps

`ide-lang-javascript` contributes the inspector `sorite.javascript/generated` for `.js`, `.mjs` and `.cjs` files that a build wrote (TypeScript, a bundler or a minifier). It reads the source map (version 3) inline as a `data:` URL, or as `<name>.map` beside the file. Nothing is fetched or run.

- **The generated text**, each line mapped to the original line of its first mapping segment. The map's relative paths (`../src/cart.ts`) are resolved from the generated file's folder first.
- **Embedded sources** (`sourcesContent`) as their own documents, each line mapped to the first generated line made from it.
- **Source anchors**, so an original file in the workspace leads to the generated lines.
- **Metadata:** where the map came from, its `file`, the sources (embedded or not), segments and names. Two builds compare like any two artifacts.

A generated line without a segment of its own stays unmapped and says so: nothing is inferred. A malformed, oversized or unsupported map (another version, an indexed map with `sections`) becomes a warning, and the generated text is still shown. Segments are bounded by the mapping limit.

## Saved SQL execution plans

`ide-lang-sql` (`extensions/languages/sql`) contributes `sorite.sql/plan`. It reads a plan someone saved, with no database connection:

- PostgreSQL `EXPLAIN (FORMAT JSON)` output, with or without `ANALYZE`, including a `[{"QUERY PLAN": [...]}]` export row. Save it with `psql -XqAt -c "EXPLAIN (ANALYZE, FORMAT JSON) ..." > plan.json`.
- SQL Server showplan XML (`.sqlplan`, `SET STATISTICS XML`, `SET SHOWPLAN_XML`), estimated or actual, UTF-8 or UTF-16 as SSMS saves it. A DTD is refused.

The inspection shows the operator tree (relation, index, estimated and actual rows, executions, cost, elapsed time), a **Plan** document with one line per operator and its recorded properties, each statement's SQL when the plan records it, and a **Findings** document. Findings come from the plan's own figures only: the operators with the most self time (PostgreSQL with `ANALYZE`) or self cost (otherwise, and always for SQL Server), row estimates 10 times or more away from the actual rows, and warnings and missing-index suggestions the engine recorded. Each finding links to its operator's line.

:::note Times, costs and derived values
Four different quantities are kept apart. **Wall-clock time** is a statement fact (PostgreSQL execution time, SQL Server elapsed time). **Operator time** is shown with what it covers: `incl.` for the operator and everything below it (PostgreSQL, SQL Server row mode) or `own` for the operator alone (SQL Server batch mode). **Self time** is derived, an inclusive figure minus its children's, and a materialised CTE's time is taken from the scans that read it rather than the operator it hangs under. **Worker time** is summed over parallel processes or threads and can exceed the wall-clock time. Below a PostgreSQL `Gather` the operator time is the average per process, and SQL Server shows its slowest thread. When any operator ran in parallel, findings list self times without shares of the statement, because parallel work overlaps. An estimated plan has no times at all: its costs are in the engine's own unit and are never shown as milliseconds. SQL Server compares estimated rows with the rows of all threads of a parallel branch, because the estimate covers the whole branch. None of this is tuning advice, and missing-index suggestions are labelled advisory and never applied.
:::

MySQL and SQLite plan formats, graphical plans and live plans from a connection are not built ([plan](../roadmap/language-extensions-inspectors.md)). Disabling `sorite.sql` does not yet remove the inspector, the same gap as the other bundled inspectors (EM-008, EM-011).

## Images

`sorite.image-inspector` (crate `ide-images`, and `ide_core::image_files` for SVG) reads PNG, JPEG, GIF, WebP, BMP, ICO, CUR and SVG files. It is off until it is switched on.

- **Pictures** (contract 1.1). An inspection lists what can be drawn (`Inspection.pictures`, at most 256). `ArtifactProvider::picture` draws one of them for a size that the host names. A picture over that size is made smaller by a whole number, each pixel being the mean of those it stands for. A format that is not drawn says why.
- **Who keeps pixels.** They are not part of the inspection or its cache. `Ide::open_artifact_picture` asks for one picture of an artifact, at most 8 Mi pixels, and it is checked against the content that was inspected. `Ide::release_artifact_picture` lets go of it and cancels the work. The native tab calls it when it is no longer in front.
- **Comparing.** `Ide::compare_artifact_pictures` compares two pictures of one size that are drawn already, channel by channel, and returns a mask. Two fully transparent pixels are equal.
- **Private metadata.** Places, persons and serial numbers are in a virtual document that is made when it is opened. The metadata tree has only their number, so searching, copying and comparing do not show them.
- **Bounds.** At most 100 million pixels are read. The drawing takes memory for the size that was asked for, not for the size that the file claims. Rows that the file does not have stay clear, and the tab says how many there were.
- **SVG** is checked and drawn by `ide-svg`, the code that draws [icon packs](../guides/extension-authoring.md): no scripts, no other files, no addresses.

## Fonts

`sorite.font-inspector` (crate `ide-fonts`) reads TrueType, OpenType, collections and WOFF. It is off until it is switched on.

- **Fonts** (contract 1.2). An inspection lists the fonts of a file (`Inspection.fonts`, at most 64): names, heights, axes, named styles, features, and the characters as runs. `ArtifactProvider::font_file` gives one of them as a plain TrueType or OpenType file with one font, unpacked and taken out of its collection.
- **Who draws.** Not the provider. `ide_editor_view::specimen` sets and draws text in that file with the editor's text engine, and with no other font. Nothing is installed or shared with the editor's own fonts.
- **Away from the window.** `ide_editor_view::specimen_thread` has one thread for each font in sight. What is wanted now replaces what was wanted before. A panic in the text engine, or a drawing of more than 10 s, ends that font's picture with a reason.
- **Who keeps the file.** `Ide::open_artifact_font` asks for it, checked against the content that was inspected. `Ide::release_artifact_picture` lets go of it. The native tab calls it when it is no longer in front, and its threads end.
- **Bounds.** Texts have at most 4,000 characters, sizes at most 512 pixels, and a drawing at most 8 Mi pixels. A character table that claims more than it has is read up to a limit.

## Sizes {#sizes}

`sorite.binary-explorer` (module `size` of `ide-artifacts-native`, and `ide_core::binary_explorer`) says what a native file spends its bytes on. It is off until it is switched on. [Guide](../guides/binary-explorer.md).

- **Not an inspection.** An inspection holds a whole file in memory, up to 64 MiB. Programs with debug information are larger, so this reads the parts it needs through 8 MiB of blocks, up to a file of 8 GiB. It opens the file by the same rules, and needs the same permission.
- **Bytes of the file**, not of memory. Sections, and what is in none, add up to the file. Crates and namespaces, and what no symbol covers, add up to the code and data. Symbols that overlap share no byte twice.
- **Where sizes come from** is part of the result: the symbol table, where the next symbol begins, or exported names only.
- **Comparing** is by demangled name. Names that occur more than once count together.
- **One file at a time**, with at most one comparison. Nothing is read by itself: a new build is noticed by its size and time while the window is shown, every 2 seconds.
- **Bounds.** 2 million symbols, 4,096 sections, 256 MiB of names. A result that reached one says so. A reader that panics on a damaged file is a file that cannot be read.
- **Disassembly** is a document of the inspector, by the key that `Sizes::disassembly` gives.

## Memory layouts {#layouts}

`sorite.memory-layout` (module `layout` of `ide-artifacts-native`, and `ide_core::memory_layout`) says how the types of a program lie in memory. It is off until it is switched on. [Guide](../guides/memory-layout.md).

- **The compiler's own record.** Sizes, places and alignments are those in the DWARF debug information. What is not recorded is said to be unknown. Nothing is worked out from source, and nothing is compiled or run.
- **In bits**, so that bit fields need no second form. Both ways to record them are read: `DW_AT_data_bit_offset`, and `DW_AT_bit_offset` of DWARF 2 and 3.
- **Two steps.** `index` lists the types with their size and unused bits. `details` reads the fields of one again, by its place. So a list of many types stays small.
- **Unused** is what no field covers. In an enum of Rust it is what no variant covers, and each variant has its own. It is unknown where a part has no fixed place, as with virtual base classes.
- **Same types of many source files** are listed once. Two that share only the name are both listed.
- **macOS.** The `.dSYM` beside a program is read when its build id is the same, and refused otherwise.
- **Comparing** is by name, language, size, alignment and parts. The build before is gone when a new one is there, so the core keeps the fields of at most 256 types that a person looked at.
- **Bounds.** 400,000 types, 128 MiB of names, 4,096 fields of a type, 4,000 lines of a type with what is inside it, 64 levels. It opens files by the rules of [Sizes](#sizes), and needs the same permission.
- **Not read**: compressed sections, object files, split DWARF, `.pdb` files. Each has its own answer.

## Crashes {#crashes}

`sorite.crash-lab` (module `crash` of `ide-artifacts-native`, and `ide_core::crash_lab`) says what a program was doing when it crashed. It is off until it is switched on. [Guide](../guides/crash-lab.md).

- **One reader for three forms.** Core files of Linux and minidumps give the same things: threads with registers, parts of memory, and files that were loaded. So both are followed by the same code. The text of a Rust panic gives a stack as it stands.
- **No debugger.** None is started, so no start-up script or command of a file can run. A debugger from outside needs a decision of the owner first.
- **Stacks by tables.** From one call to the one before it by `.eh_frame`, which programs carry for exceptions. Where the tables, the program or the memory end, the stack ends and says why. No memory is searched for what looks like an address.
- **The same build only.** The build id comes from the first page of each program in the crash file, or from a minidump's list of modules. A program with another id is never used.
- **Which files are opened.** The crash file, a program that was chosen, and sources are opened inside the open folders by the rules of [Sizes](#sizes). The names in a crash file are not trusted: a program is opened only inside an open folder, or as a regular file in a library folder of Linux after links are followed, and used only when its id fits.
- **Memory stays out.** What leaves the reader has no memory, no registers and no arguments of the program. The core stores and logs nothing of it. There is no access for agents or models.
- **Source files** are found by their whole path in an open folder, by a path relative to it, or by the end of the path with at least two parts. The last is said to the person. A file newer than the program is marked.
- **Bounds.** 8 GiB for a file, 1,024 threads, 256 frames of one thread and 20,000 of all, 4,096 files, 2 GiB of tables of one program, 8 files tried for one. Text: 4 MiB and 256 panics.
- **Not read**: stacks through programs of Windows, `.ips` files of macOS, ARM64, 32-bit programs, separate debug files of Linux distributions. Each has its own answer.

## Commands, progress and AI

- `artifact.inspect` (Explorer context menu, palette) and `artifact.compare` are carried out by a frontend that picks the files. `artifact.cancel` cancels every running inspection. The native workbench cancels the active tab's artifact when one is shown.
- `artifact.showListing` (editor context menu, palette; trusted folders only) is carried out by a frontend that picks the kind and profile from `Ide::listing_kinds`.
- Each inspection is reported in the notification service. Cancelling the notification cancels the inspection.
- The AI context source `sorite.context.artifact` shares an inspection's summary, or one open document headed with its provenance (for example `[decompiled: not the original source text from Lib.dll]`). Like every context source, it needs the folder's sharing permission.

## Limitations

- ZIP-based archives, .NET assemblies, Java class files and native binaries are read so far. Native machine code is never decompiled.
- Native: DWARF only. A Windows PE built by MSVC has its lines in a PDB, which is not read, so it is shown unmapped. Compressed debug sections (`SHF_COMPRESSED`) are refused with a warning. Relocatable objects have no line mappings. Only x86, x86-64 and AArch64 are disassembled. Mapping a debugger's address needs the module's load bias, which the debugger knows; the native Debugger does not show the artifact view yet.
- Listings: a Rust file is compiled alone, not as part of its Cargo package, so a module that needs its crate's dependencies does not compile (the compiler's error is shown). A release library listing can be empty when nothing is public. Listings are made for Rust, C, C++ and Python only.
- Python: `.pyc` files of another version need an interpreter of that version. `marshal` is not hardened against crafted input, so a damaged `.pyc` can crash the interpreter; it runs supervised and the failure is shown. Code objects from `marshal` are never executed.
- JavaScript: only inline maps and `<name>.map` beside the file are read; a map at another path or URL is named but not read. Indexed source maps (`sections`) are not supported. TypeScript is not transpiled on demand: the inspector reads what a build wrote.
- .NET: only portable PDBs are read. A Windows (MSF) PDB is not used, and a warning says that source lines are not shown. Assemblies with uncompressed metadata tables (the `#-` stream of edit-and-continue builds) are refused as unsupported. Decompiled C# has no line mappings, and needs a trusted folder and `ilspycmd`.
- Java: decompiled Java has no line mappings, and needs a trusted folder and a `vineflower` command. `--only` matches by prefix, so `Cart` also prints a sibling class named, for example, `CartItem`. Generic signatures are noted but not applied to field and parameter types. Classes in nested archives (a JAR inside a WAR) stay listed, not decoded.
- Staleness is checked on the artifact itself. A companion (`.pdb`) rewritten on its own is noticed only when the artifact is inspected again.
- A provider that never checks its budget keeps its thread until it returns. Only built-in, compiled-in inspectors exist; there is no executable extension runtime.
- Staleness is noticed from metadata. A rewrite that keeps the same size and timestamp is caught when a document is next opened.
- **Unified UI:** the native workbench opens artifacts and listings as read-only tabs in the editor workspace (U8): [user guide](../guides/artifacts.md). The WebView is not extended.
