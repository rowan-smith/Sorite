# P4E-012 — Sorite Binary Explorer (`sorite.binary-explorer`)

**Task identifier:** P4E-012. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** "Sorite Binary Explorer", supplied by the owner on 2026-12-19 03:34 UTC in the thread "Plan first-party extensions phase". The owner's message reads as if it continues an earlier description ("Also provide…"); the base scope below is the planner's reading and is marked *Proposed*. Particularly useful for systems developers; given Sorite's performance focus, investigating why a binary has suddenly grown is the headline use.

## State (2027-01-02)

First part built: sizes by section, crate or namespace and function, comparison of two builds, and the way to the disassembly. What is there and what is left: /docs/docs/roadmap/phase-4e-validation.md#p4e-012 and `#p4e-012-left`. Category `build-tools`, off by default until the owner says otherwise.

## Objective

Explore native binaries in depth: structure, symbols, size attribution, disassembly and build-to-build differences, using existing tooling where it supports them.

## Extension identity

- Id: `sorite.binary-explorer`. Display name: Sorite Binary Explorer. Category (ADR 0070): *Proposed* an existing tools category. Directory (ADR 0078): `/extensions/tools/binary-explorer/` (*Proposed*).
- Default enablement: *Proposed* enabled. Workspace enablement: yes.
- Activation: lazy, on opening a binary or a Binary Explorer command.

## Owner requirements

- *Proposed base (reading of the message):* a binary explorer for executables and libraries (ELF, PE/COFF, Mach-O, WebAssembly), with a hex view.
- **Symbol tables.**
- **Binary-size attribution** (why is it big, and what grew).
- **Disassembly navigation.**
- **Build-to-build comparisons.**
- "Where existing tooling supports them."

## Relevant architectural context (reuse, never duplicate)

- Phase 3 artifact inspection (crate `ide-artifacts`, guide /docs/docs/guides/artifacts.md) already opens native executables and libraries read-only with summary, contents, symbols, disassembly, follow-to-source and **Compare With…** for two builds. *Proposed:* the Binary Explorer extends this as the deep native view, rather than adding a second inspector; the artifact inspector stays the entry point.
- Debugger disassembly view (Phase 3 019) for live disassembly; profiler (P4-025) for hotspots to overlay.
- Toolchain service for external tools; P4H-012 binary size work (Sorite's own binary) is a first dogfooding case.

## Proposed tooling

| Need | Existing tools (each reviewed for licence and maintenance) |
|---|---|
| Parsing ELF, PE, Mach-O, Wasm | Rust `object`, `goblin` or `wasmparser` in-process (read-only, bounded) |
| Symbol tables, demangling | `object` plus `rustc-demangle`, `cpp_demangle`, MSVC undecoration; `nm`/`dumpbin`/`llvm-nm` via the toolchain service as fallback |
| Size attribution | `cargo-bloat` and `cargo-llvm-lines` for Rust; Bloaty (Apache-2.0) for any binary with debug info; linker map files (`-Map`, `/MAP`); `twiggy` for Wasm |
| Disassembly | the disassembler already used by artifact inspection and the debugger; `llvm-objdump` via the toolchain service |
| Debug info | DWARF via `gimli`, PDB via the `pdb` crate, for symbol-to-source and size per compile unit |

## Functional requirements

- **Overview:** format, architecture, sections and segments with sizes, imports and exports, dependencies (shared libraries), build ids, hardening flags (PIE, RELRO, NX, CFG) where the format records them.
- **Hex view:** virtualised, with section and symbol annotations, go to offset or address.
- **Symbol table:** searchable, sortable by size and address, demangled, with source location from debug info where available; navigation to disassembly and source.
- **Size attribution:** size by section, symbol, compile unit, crate or namespace and source file, as a sortable tree and treemap (*Proposed*); each figure names its tool and method (debug info, symbol sizes or linker map) and labels approximations.
- **Disassembly navigation:** per function, with branch targets as links, calls to symbols navigable, source interleaving from debug info, and profiler hotspot overlay where a profile exists.
- **Build-to-build comparison:** two binaries (or the binary at two Git revisions after the person builds both): size diff by section, symbol and crate or namespace, added and removed symbols, biggest growers first; "what made it chonky" summary listing the top contributors with evidence.
- Open from the Project view, artifact inspector, Run window (built output) and command palette.

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. Built on `ide-artifacts` through its contract; parsing libraries inside the extension crate unless the artifact inspector already owns them (then reuse).
- Native views on the unified UI components; settings declared (ADR 0074).

## Security and data-integrity requirements

- Binaries are untrusted input: parsing is read-only, size-, depth- and time-bounded, fuzzed; nothing in a binary is ever executed or loaded.
- External tools run under the toolchain service with no workspace code execution; no network.
- Builds for comparison are started only by the person through existing tasks.

## Exclusions and scope boundaries

- No binary patching or editing, no decompiler beyond what artifact inspection already offers, no malware analysis features, no dynamic instrumentation.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip.
- Fixture binaries for ELF, PE, Mach-O and Wasm (built in CI from the example workspaces, with and without debug info); malformed binaries fuzzed.
- Size attribution matches the reference tool's output on fixtures; build comparison fixture with a known added dependency shows it as the top grower.
- Disassembly navigation and source interleaving on Rust and C++ examples.

## Measurable acceptance criteria

- On a Rust fixture where a dependency was added, the comparison names that crate as the main contributor to growth, with figures matching `cargo-bloat`.
- Every size figure names its method; no figure is shown without debug info or a map file unless labelled symbol-size-only.

## Required documentation and ADR updates

- Product guide "Binary Explorer" with real screenshots, light and dark, including a build comparison of Sorite's own binary.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- Confirm the base scope (the message seemed to continue an earlier description).
- Bloaty and other external tools in the reviewed catalogue for managed install.

## Integration amendment — Hex Editor, Memory Layout and Crash Lab (2026-12-19)

Owner selected P4E-055, 056 and 058. *Proposed:* preserve existing ide-artifacts and this package's structured executable inspection, size and disassembly views. Share byte viewing/diff contract with generic Hex Editor (058 owns reviewed byte editing, no second artifact parser). Layout and Crash Lab consume compiler/debug-info/artifact identities and mappings, no second debugger or symbol engine. No hard dependency on later UI extensions; structured artifact read-only workflows remain available when Hex Editor is disabled.
