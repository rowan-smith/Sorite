---
title: Files, watching and search
---

# Files, watching and search

Three shared services in `ide-core` decide what the IDE sees of the file system: the **exclusion service** (what is ignored or excluded), the **watcher** (what changed) and **search** (files, text and symbols). Every frontend and every consumer uses the same instances, so the Explorer, Find in Files, project scans and the watcher never disagree about a file. Design: proposed [ADR 0031](../adr/0031-shared-watcher-and-ignore-service.md).

```mermaid
flowchart LR
  FS[(Files)] -->|native events / polling| W[Watcher]
  W -->|changed folders| T[Explorer trees]
  W -->|changed files| D[Open documents]
  W -->|rule files| X[Exclusion service]
  W -->|manifests| P[Project discovery]
  X --> T
  X --> S[Find in Files]
  X --> A[Scans: projects, AI tools]
  D -->|unsaved text| S
  L[Running language servers] -->|workspace/symbol| Y[Symbol search]
```

## What is ignored

`exclusions.rs` answers three separate questions for a path. They are not merged, because each consumer needs a different combination.

| Question | Source | Used by |
|---|---|---|
| Ignored by version control? | The ignore rules of the provider whose repository contains the path. For Git: `.gitignore` files (root and nested), `.git/info/exclude`, the user's global excludes file, matched in-process with the `ignore` crate's Git matcher, honouring `core.ignorecase` | Explorer (dimmed), search, scans |
| Tracked? | The provider's record of tracked files (Git: the index, versions 2 to 4) | A tracked file that matches a rule is **not** treated as ignored, as in Git |
| Excluded? | Folder names from the profile (`target`, `node_modules`, …) | Explorer and scans skip them; search can include them on request |

The rules live with their provider (`ide_vcs::IgnoreRules`; Git's are in `ide_vcs::git::ignore`), and the service asks the provider whose repository is deepest. Once [version control](./version-control.md) has found the repositories, a nested repository of another provider is a boundary: the outer rules stop there, and a provider without ignore rules ignores nothing. Within Git, a nested repository has its own rules, a worktree reads its common directory, and a parent folder that is ignored cannot have children re-included. Rule files are read with a size limit and never through links. *Why is this ignored?* in the Explorer names the deciding file, line and pattern.

:::warning[Not a security boundary]

Ignore rules decide what is *shown and searched by default*. They do not protect anything. What may be sent to an AI provider is the separate [sharing permission and privacy rules](./security.md), and what may run is [workspace trust](./security.md#permissions). An ignored file can still be opened explicitly from the Explorer.

:::

Consumers ask through `Consumer`: the Explorer lists ignored files (marked), search skips them unless *Search ignored files* is on, and scans (project discovery, AI tools) skip ignored and excluded folders.

## Watching

`watch.rs` owns one watcher (`notify`) for the whole session. It watches **folders, not trees**: one non-recursive watch per folder that something looks at.

- Root folders, the version control metadata folders (Git: `.git` and `.git/info` of each known repository, or of each root before version control is on), folders of open documents, discovered project folders, and every folder loaded in the Explorer.
- Ignored and excluded folders (build output, dependencies) are **polled** at a slow interval instead, and only while they are open in the Explorer.
- Folders reached through a link that leads out of the workspace are not watched at all.
- Budgets: 2048 native folders, 256 polled; beyond that a folder is checked when the window regains focus. Without a platform watcher everything within the polling budget is polled.

Events are coalesced. The first one wakes the owner thread; the batch is applied after 100 ms of quiet:

| Change | Effect |
|---|---|
| A file or folder in a loaded folder | That folder is listed again in the background; unchanged entries keep their place and expansion |
| An open document | A background check; a clean document reloads, a dirty one is marked *changed on disk* and never replaced |
| `.gitignore`, `info/exclude`, Git config | Cached decisions are dropped, the tree is re-marked, the file list is rebuilt |
| A project manifest | Project discovery runs again on its next request |
| Version control metadata (Git: index, `HEAD`, refs) or a working tree file | The owning repository's status is read again after a short pause; a new `.git` or `.gitmodules` looks for repositories again |
| EditorConfig, schemas | A version counter moves for later consumers (supporting files, task 013) |

A folder that has just started being watched is listed once more, because a change between its first listing and the watch produced no event.

A full event queue, too many changed paths, or the platform reporting lost events turns the batch into a **rescan**: every loaded folder is listed again, every open document is checked and every cached decision is dropped. Reads (including the IDE's own) are not events.

## Search

**Go to File** (`Ctrl+P`) ranks the file list, which honours the exclusion service and is rebuilt when the watcher sees a change.

**Find in Files** runs on the scan worker and is cancellable:

- Open documents are searched **as edited**, from a snapshot of their text, and their files on disk are skipped.
- Optional include and exclude globs (`*.rs`, `src/**`; a pattern without `/` matches at any depth), at most 64 patterns.
- *Search ignored files* also searches Git-ignored and excluded folders.
- Hits stream to the page while the search runs and stop at the result limit.

No search index is kept: the walk is fast enough for the workspaces measured so far and an index would add memory and invalidation work. This is revisited only with measurements that justify it.

**Workspace symbols** (`#` in Go to File, or *Go to Symbol in Workspace…*) ask every **running** language server (`workspace/symbol`) and merge answers as they arrive. Nothing is started for it, so it reuses the servers' own indexes, including dependency symbols where a server offers them (shown as outside the workspace). A new query cancels the previous one; a permission change or server restart makes outstanding answers stale. Results are bounded (2000 per server, 5000 in all, 500 sent to the page).
