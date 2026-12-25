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
3. **Only the project's service restarts.** A changed selection restarts the language service of that project alone; other projects and servers keep running. *Amended by P4-037:* a selection the server takes with each request restarts nothing.
4. **No configuring on the person's behalf.** clangd follows a configuration only when that configuration's compile database already exists; Sorite does not run CMake to make one (evaluation keeps its own consent).
5. **Pull diagnostics per server.** The client offers pull diagnostics only to servers named in a list (rust-analyzer now), keeps at most one pull in flight per document, and merges pulled and pushed diagnostics into one set. Other servers keep pushing until each is measured.
6. **Inactive code is a decoration**, from `Unnecessary`-tagged diagnostics and clangd's `inactiveRegions`, version-checked and moved through edits.
7. **Server extensions are capabilities.** Operations a server offers outside the protocol (macro expansion, header and source switch) are recorded by server name at `initialize` and shown only where available.

## Consequences

- Rust feature variants and C++ configurations change the server's view, with real-server tests (rust-analyzer 1.97, clangd 22) showing inactive code following the selection.
- Java profiles and JavaScript conditions are not honoured and stay labelled, and so do .NET selections with csharp-ls. Since P4-037 the Roslyn server follows them, and the chosen Python interpreter is used everywhere.
- The pull list grows only with measurement; a server that answers pulls badly cannot affect others.

## Alternatives considered

- **Restart every server on any selection change.** Rejected: unrelated services lose their state and the acceptance criterion forbids it.
- **Configure CMake automatically for the selected configuration.** Rejected: it runs workspace-controlled build code, which needs execution permission and consent.
- **Offer pull diagnostics to every server.** Rejected for now: servers differ in how they combine pull and push; each needs its own measurement.

## Addendum: selected, requested, applied and verified (2026-12-23)

Required by the owner's acceptance of this ADR: a selection is reported at one of four states, each including the ones before it (`ide_core::semantics::ContextState`, on `SemanticContext.states` beside each selection).

| State | Meaning | How it is decided |
|---|---|---|
| Selected | The person chose it; the server cannot be told about it | The provider's `apply_selection` does not honour the key |
| Requested | The server's launch would carry it, but the process answering now was not started from that launch | Honoured on a fresh launch, but the service is not starting or running, or its launch configuration lacks it (for example a compile database written after the selection, with the server still running the earlier launch) |
| Applied | The process answering now was launched with it; Sorite changed the launch, the server has not confirmed it | The service is starting or running, and applying the selection to the launch configuration it was started from changes nothing (`apply_selection` is now documented as idempotent) |
| Verified | The server reported evidence that it uses it | The Roslyn server lists the selected target framework for an open file (P4-037). No other server reports its build context; a per-server probe (for example clangd's inactive regions or rust-analyzer's inactive-code diagnostics against the selection) is carried |

This replaces decision 2's single answer: a project is applied only when every selection is at least *applied*, which now also needs the running process to have been started from the launch, not just the launch to follow the selection. Results and refusals keep the P4-013 behaviour and name the lowest state reached ("requested, but its language server has not restarted with it yet; results may still follow its previous configuration"). Stale-generation protection, cancellation and the refusal of code changes on an unapplied context are unchanged. Choosing a build context in the native picker reports where the choice reached. No contract version change: the provider method is unchanged and the idempotency it already had is now stated.
