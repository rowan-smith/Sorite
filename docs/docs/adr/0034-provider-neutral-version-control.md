# 0034: Provider-neutral version control with Git as the first provider

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint. Before: Proposed (direction requested by the owner on 2026-12-09)
- Date: 2026-12-09
- Builds on [0030](./0030-multi-root-workspaces.md), [0031](./0031-shared-watcher-and-ignore-service.md) and [0033](./0033-capability-and-command-contracts.md); Phase 3 tasks 006–010, 036, 037

## Context

Phase 3 brings version control into the IDE, starting with Git. Building it as "the Git subsystem" would spread Git ideas (index, HEAD, branches, commit graph) through the Explorer, editor, commands, watcher, exclusions and AI, making Subversion, Mercurial or Perforce support a rewrite. Workspaces can also hold repositories of different systems side by side or nested.

## Decision

Version control is a **shared, provider-neutral layer with versioned provider contracts** (`sorite.vcs.provider`, `.diff`, `.operations`, `.history`, `.conflicts`). The layer owns the repository registry and path ownership (mixed-VCS workspaces, deepest owner wins), common status, diff, history, annotation and conflict models, and an operation framework with preview, confirmation, trust checks and supervised processes. Providers declare the contracts and versions they support; consumers negotiate and hide what is missing.

**Git is the first provider.** Staging, refs, branches, rebase, stash, reflog, bisect, submodules, worktrees and the commit graph stay inside it and reach the UI as Git capabilities and Git-provider commands.

**Consumers use only the shared interfaces**: core, WebView, command registry, watcher, exclusions and AI context and tools.

**Extensibility is proven by a synthetic provider in tests**, used beside Git in a mixed workspace. No other real VCS is integrated, and the contracts cover only what Git and that provider need: no speculative methods for systems not yet supported.

## Consequences

- Adding a new VCS means writing a provider, not changing consumers.
- Some Git-only features need a capability check in the UI rather than being assumed.
- The synthetic provider is test code that must be maintained with the contracts.
- Hosted services (GitHub, GitLab) are a separate layer over a provider.

## Alternatives considered

- **Git-only subsystem, abstract later.** Faster for Git, but every consumer would need changing to add a second system.
- **Lowest-common-denominator model for all systems.** Would hide Git's staging and graph, or force fake staging onto systems that lack it.
- **Full plugin protocol for external VCS providers now.** Speculative; the extension execution model ([ADR 0005](./0005-extension-execution-model.md)) is still proposed.
