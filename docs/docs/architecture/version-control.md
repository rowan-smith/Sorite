---
title: Version control (design)
---

# Version control

:::info Design for Phase 3 tasks 006–010
This page describes the agreed shape of the version control subsystem. It is implemented by tasks 006 to 010; until then the `sorite.vcs.*` contracts are listed as Unsupported. See proposed [ADR 0034](../adr/0034-provider-neutral-version-control.md).
:::

Sorite's version control is **provider-neutral**. A shared layer owns repositories, status, diffs, history, annotations, conflicts and operations; **providers** plug in behind versioned contracts. Git is the first provider. Others (Subversion, Mercurial, Perforce) can be added later without changing the core, the UI or other consumers.

```mermaid
flowchart TB
  subgraph Consumers
    E[Explorer and status bar]
    D[Diff view and change gutter]
    H[History and annotations]
    M[Merge editor]
    A[AI context and tools]
    C[Command registry]
  end
  subgraph Shared["Shared VCS layer (core)"]
    R[Repository registry<br/>ownership per path]
    S[Status, diff, history,<br/>annotation, conflict models]
    O[Operation framework<br/>preview, confirm, supervise]
  end
  subgraph Providers
    G[Git provider<br/>staging, refs, graph,<br/>submodules, worktrees]
    T[Synthetic test provider<br/>tests only]
  end
  Consumers --> Shared
  Shared --> G
  Shared --> T
  W[Shared watcher and exclusions] --> R
```

## Shared layer

| Part | What it does |
|---|---|
| **Provider contract** | `sorite.vcs.provider`, `.diff`, `.operations`, `.history`, `.conflicts`, each versioned. A provider declares which it supports and at which version (capability negotiation); consumers hide what is missing. |
| **Repository registry** | Asks every enabled provider to discover repositories in each workspace root. Records the provider and repository that own each path; the deepest repository wins, across providers, so a workspace can mix Git and other systems, even nested. |
| **Status model** | Common states: modified, added, deleted, renamed, untracked, ignored, conflicted. A provider may add its own states with labels (for example Git's staged/unstaged split). |
| **Diff** | A provider returns the base content of a file; the core computes diffs, gutter marks and navigation the same way for every provider. |
| **History and annotation** | Paged revision lists, revision details, content at a revision and per-line annotation, all keyed by opaque provider revision ids. |
| **Conflicts** | Base, ours and theirs with provider-supplied labels, an editable result and a provider call to mark it resolved. |
| **Operations** | Descriptors with target repository, arguments, affected objects and network or destructive impact; preview and confirmation; ownership and trust re-checked at start; supervised processes with cancellation and redaction. |

Lazy activation, watcher-driven refresh, bounded caches and cancellation are part of the shared layer, so every provider gets them.

## Provider-specific concepts stay in the provider

Git's index and staging, HEAD and refs, branches, rebase, stash, reflog, bisect, submodules, linked worktrees and the commit graph belong to the Git provider. They reach the UI as Git capabilities and Git-provider commands in the registry. A provider without staging shows no staging UI; nothing assumes there is a HEAD or an index.

## Validation

A small **synthetic provider** used only in tests proves the contract is not Git-shaped: it discovers repositories, reports status, supplies diff bases, history, annotations and a conflict, and has no staging or branches. Tests run it beside Git in a mixed workspace. No other real VCS is integrated in Phase 3.

## Security

Read-only work never runs hooks, filters, external diff or text conversion, credential or remote helpers, signing or repository-controlled configuration, for any provider. Operations that can run such code need the folder's trust and an explicit confirmation. Hosted services (GitHub, GitLab in task 037) are a separate layer over a provider, not part of the provider contract.
