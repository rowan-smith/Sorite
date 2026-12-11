# 0075: Listing providers for tool-made views of source files

- Status: Accepted (2026-12-12) with the owner's clarifications below; proposed at the Phase 3 025 checkpoint.
- Date: 2026-12-12
- Builds on [0042](./0042-ecosystem-language-crates.md) (language crates), [0051](./0051-contribution-registries.md) (contribution registries), [0054](./0054-subsystem-ownership.md) (subsystems) and the artifact contract of Phase 3 021; design: [Artifact inspection, compiler listings](../architecture/artifact-inspection.md#compiler-listings)

## Context

Phase 3 024 and 025 show what a tool makes of a source file: assembly, LLVM IR or Rust MIR from a compiler, and Python bytecode from the interpreter's own compiler. Each needs language knowledge: which files, which tool, which arguments (a Rust edition from `Cargo.toml`, `-emit-llvm`, `python -I -S -B`), and how to read the tool's output into lines and source mappings.

024 first put this knowledge for Rust, C and C++ in the core's artifacts subsystem. Adding Python the same way would grow language-specific code in the shared core, which the engineering rules forbid.

## Decision

1. **A listing provider contract** in `ide-artifacts`, beside `ArtifactProvider` and additive to `sorite.artifact.provider` 1.0: `ListingProvider` with `kinds(file_name)`, `context_files(file_name)`, `plan(input) -> Vec<ListingPlan>` (tool id and arguments, best first) and `read(request, output, limits) -> (Inspection, VirtualDocument)`, plus an optional `compare`.
2. **Providers never run or read anything.** The host checks access and `WorkspaceExecution` trust, resolves the tool through the toolchain service (no tool is chosen when several fit equally), reads at most 4 named context files from the source's folder upwards inside the open folder, runs the tool supervised in a private temporary folder with a deadline, the output limit and cancellation, and keeps the result as an artifact entry (one document, symbols, anchors) so navigation, search and staleness are shared.
3. **The tool writes the listing to its standard output and nothing else.** Plans that need files written are not accepted.
4. **Contributed like artifact providers:** the built-in `sorite.artifacts/compiler` (Rust, C, C++, in `ide-artifacts-native`), and bundled language modules through `ide_languages::provider::bundled_listing_providers` (`sorite.python/bytecode`). There is still no executable extension runtime: providers are compiled in.

## Consequences

- The core has no language knowledge for listings; a new language adds a provider in its module.
- The language's own tool decides what the listing is, so it matches the version that runs the code (Python's `dis`, the selected compiler). The cost is that a listing needs that tool installed and a trusted folder.
- Tools that cannot write to standard output need a separate decision before they are supported.
- Extension-contributed listing providers wait for an approved extension runtime (P4-036).

## Owner decision (2026-12-12)

Accepted, with these clarifications:

- Language-specific listing generation, compiler arguments, output interpretation and source mappings belong to the appropriate providers.
- The shared core owns toolchain resolution, authorisation, supervised execution, cancellation, resource limits, the artifact lifecycle and virtual documents.
- The architecture stays provider-neutral: no language-specific branches in the core.
- A private temporary working folder and standard-output-only execution are **not** security containment, and are never described as such. A listing tool runs with the user's rights, which is why it needs `WorkspaceExecution` trust.
- Explicit execution trust, bounded inputs and outputs, provenance, source revision tracking and stale-result handling are kept.
- Compiled-in providers remain first-party contributions. Third-party executable listing providers stay gated on P4-036.
