# 0110: Build selection reaches language servers

- Status: Accepted (owner, 2026-12-23, at the P4-022 checkpoint, subject to the recorded capability limitations); proposed in P4-022
- Date: 2026-12-22
- Builds on: [0103](./0103-logical-project-model.md) (project model), [0105](./0105-workspace-refactoring-transactions.md) (refactoring transactions)

## Context

P4-011 to P4-013 let a person select a project's configuration or variant and required that semantic answers say when the server does not follow the selection, and that changes depending on it are refused. Until P4-022 no provider passed a selection to its server, so every selection was reported as not applied. P4-022 requires that switching Cargo features or the CMake configuration updates inactive-code marking without restarting unrelated services.

Measurement against rust-analyzer 1.97 also showed that it reports its own diagnostics, including inactive code, only when the client pulls them (`textDocument/diagnostic`); the client only received pushed `cargo check` results.

## Decision

1. **Providers translate selections into the launch.** `LanguageProvider::apply_selection(project, selected, &mut ServerConfig) -> Vec<String>` (provider contract 3.21) changes the server's arguments, initialization options or settings and returns the selection keys it honoured. The default honours nothing.
2. **One answer for launch and label.** The core computes the server launch and `semantic_context.applied` from the same call: a project is applied only when every selected key is honoured, so a selection is never claimed without the launch changing. Unhonoured selections keep the P4-013 labels and refusals.
3. **Only the project's service restarts.** A changed selection restarts the language service of that project alone; other projects and servers keep running.
4. **No configuring on the person's behalf.** clangd follows a configuration only when that configuration's compile database already exists; Sorite does not run CMake to make one (evaluation keeps its own consent).
5. **Pull diagnostics per server.** The client offers pull diagnostics only to servers named in a list (rust-analyzer now), keeps at most one pull in flight per document, and merges pulled and pushed diagnostics into one set. Other servers keep pushing until each is measured.
6. **Inactive code is a decoration**, from `Unnecessary`-tagged diagnostics and clangd's `inactiveRegions`, version-checked and moved through edits.
7. **Server extensions are capabilities.** Operations a server offers outside the protocol (macro expansion, header and source switch) are recorded by server name at `initialize` and shown only where available.

## Consequences

- Rust feature variants and C++ configurations change the server's view, with real-server tests (rust-analyzer 1.97, clangd 22) showing inactive code following the selection.
- Python interpreters, .NET configurations and target frameworks, Java profiles and JavaScript conditions are still not honoured and stay labelled.
- The pull list grows only with measurement; a server that answers pulls badly cannot affect others.

## Alternatives considered

- **Restart every server on any selection change.** Rejected: unrelated services lose their state and the acceptance criterion forbids it.
- **Configure CMake automatically for the selected configuration.** Rejected: it runs workspace-controlled build code, which needs execution permission and consent.
- **Offer pull diagnostics to every server.** Rejected for now: servers differ in how they combine pull and push; each needs its own measurement.
