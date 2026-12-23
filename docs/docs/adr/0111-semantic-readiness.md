# 0111: Semantic readiness before refactoring plans

- Status: Proposed (P4-027 checkpoint correction, 2026-12-23)
- Date: 2026-12-23
- Builds on: [0105](./0105-workspace-refactoring-transactions.md) (refactoring transactions), [0106](./0106-refactoring-operations-by-provider-capability.md) (refactoring operations), [0110](./0110-build-selection-reaches-language-servers.md) (build selection)

## Context

At the P4-027 checkpoint a rename run as soon as rust-analyzer reported "running" proposed 1 change in 1 file. After indexing, the same rename proposed 3 changes in 2 files. Nothing warned that the first answer was incomplete. A server's process being ready (it answers requests) says nothing about whether its index covers the project.

The owner required, before further feature packages: separate process readiness from semantic readiness; never treat incomplete or unverified results as complete refactoring plans; refuse, or restrict to a verified scope, where readiness cannot be established; no arbitrary delays or raised timeouts; regression tests for indexing, project loading, context changes and restarts; one shared solution across providers.

Probes of the real servers on the development VM showed what each says while loading:

| Server | Signal |
| --- | --- |
| rust-analyzer 1.97 | `experimental/serverStatus` with `quiescent`, sent only to clients announcing `serverStatusNotification`; work-done progress for fetching, indexing and `cargo check` |
| csharp-ls 0.28 | one work-done progress "Loading workspace folder …" that begins about 1 s after `initialized` |
| clangd 22 | work-done progress "indexing" while the background index runs |
| Pyright 1.1.414, typescript-language-server | none: they load what a request needs before answering it |
| Roslyn language server | `workspace/projectInitializationComplete` (already a start gate, ADR 0108) |

## Decision

1. **Providers declare how readiness is known.** `ServerConfig::readiness: ServerReadiness` (provider contract 3.29): `Running` (answers are complete once the process runs), `Status` (a notification, a JSON pointer, ready and busy values, an optional client capability), `Progress` (busy while work-done progress with given titles runs; with `first`, also until one such progress has ended), or `Unknown`, the default.
2. **The manager tracks it per process.** The client announces `window.workDoneProgress` and the declared capability. A tracker per connection turns the signals into `Ready`, `Loading(what)` or `Unverified(why)`, with an epoch that grows each time the server stops being ready. A restart, including the relaunch after a context change, starts a new tracker. `ManagerEvent::Readiness` reports changes. The tracker never waits or times out.
3. **The core plans only from ready answers.** Rename, move with references, structural replace, allowlisted refactoring commands and the catalogue operations whose edit depends on uses across the project (`RefactorOp::project_wide`) are refused unless the server is ready. Their answers are dropped, with the reason, unless the server stayed ready in the same epoch until the answer arrived. A code action chosen from the light bulb is refused only while the server says it is busy. Extracting inside the open document is not gated.
4. **Unknown means refused.** A server whose readiness cannot be established gets no project-wide refactoring (the owner's rule). Every compiled-in provider declares a signal; declared (manifest) servers stay `Unknown`.
5. **The person sees why.** The refusal names what the server is doing. The language badge in the status bar reads "indexing" with the same reason.

## Consequences

- The checkpoint case is refused while rust-analyzer indexes, and the first rename proposed covers every use (real test `rust_analyzer_rename_while_indexing_is_refused_never_partial`).
- Navigation results (references, hierarchies) are not gated or labelled yet; they are not plans. Broader readiness work (labels on navigation, startup optimisation) stays in P4H-004.
- clangd answers from its partial index in the moment between `initialized` and the start of its first background index; a compile database it never indexes cannot be told apart from one not yet started.
- Manifest-declared servers lose rename until manifests can declare readiness.

## Alternatives considered

- **Wait or retry with a delay** after "running": rejected by the owner; no delay is long enough for every project.
- **Hold the request until ready**, as start-up does: rejected for indexing that can take minutes; an invisible wait is worse than a clear refusal.
- **"Any progress running" for every server:** rust-analyzer's `cargo check` progress would block renames for no reason, and servers that report nothing would look ready.
- **A rust-analyzer-specific check:** rejected; the owner asked for one solution across providers.
