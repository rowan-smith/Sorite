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

The rules live with their provider (`ide_vcs::IgnoreRules`; Git's are in `ide_vcs_git::ignore`), and the service asks the provider whose repository is deepest. Once [version control](./version-control.md) has found the repositories, a nested repository of another provider is a boundary: the outer rules stop there, and a provider without ignore rules ignores nothing. Within Git, a nested repository has its own rules, a worktree reads its common directory, and a parent folder that is ignored cannot have children re-included. Rule files are read with a size limit and never through links. *Why is this ignored?* in the Explorer names the deciding file, line and pattern.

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

Events are coalesced. The first one wakes the owner thread; the batch is applied after 100 ms of quiet, and at the latest one second after its first event, so a file that is written all the time holds nothing up. While that goes on, later batches wait up to four seconds. Many new folders are watched 64 in each turn of the main thread:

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

**Go to File** (`Ctrl+P`) ranks the file list, which honours the exclusion service and is rebuilt when the watcher sees a change. When the [indexing coordinator](./indexing.md) runs and has marked every root's folder listings complete, the list is read from those listings instead of walking the folders (P4-005). The current ignore rules and include/exclude patterns still filter it as it is read. Otherwise the folders are walked, as before. Search Everywhere says *from the index* on the first file row when the list came from the index.

**Find in Files** runs on the scan worker and is cancellable:

- Open documents are searched **as edited**, from a snapshot of their text, and their files on disk are skipped.
- Optional include and exclude globs (`*.rs`, `src/**`; a pattern without `/` matches at any depth), at most 64 patterns.
- *Search ignored files* also searches Git-ignored and excluded folders.
- Hits stream to the page while the search runs and stop at the result limit.

### Scopes, freshness and replace (P4-018)

Every scope goes through one entry point, `Ide::search_in(query, target, limits)`. A `SearchTarget` resolves, on the owner thread and from state the core already holds, to a walk plan: the folders to walk, files to read as named, and dependency folders. The walk itself runs on the scan worker as before.

| Target | Plan |
|---|---|
| Workspace | Every root (the ignore rules apply) |
| Project, project and dependencies | The project model's source folders (references followed transitively), with exclusions and nested default-layout projects added to the exclude patterns unless they are searched too. The walk starts at those folders, so other projects are never read. |
| File, selection | One file; a selection keeps only matches wholly inside it |
| Open editors | The open documents' files |
| Changed files | Version-control status (untracked folders are walked); refused, with status started, until it is known |
| Dependency sources | Vendored folders in the project's root and the package folders of open dependency files (at most 64), walked without the ignore rules. Read-only caches stay read-only: replace skips them. |

**Freshness.** While results are shown, the core keeps bookkeeping only: paths the watcher reports (at most 256, beyond that a full search is needed) and the open documents' revisions. `search_freshness` reports what changed. `refresh_search`, called by the Search view while it is shown, re-reads only those files on the worker, through the original plan and patterns, and splices their hits in place. A reported folder is listed one level deep. Nothing runs while the view is hidden.

**History and sets.** Up to 50 searches and 32 named include/exclude sets are kept per set of roots, in the session file in the configuration folder (written by the session writer thread, never in the workspace).

**Replace** builds one proposal from the hits: each edit carries the matched text, so a file changed since the search is refused. Hits can be left out by path, line and column, and *preserve case* maps all-upper, all-lower and capitalised matches. Applied, the proposal is one transaction and one undo step.

**Context.** Each hit carries the lines before and after it, trimmed to 200 characters, so previews need no extra reads.

### Structural search (P4-019)

Structural search finds code by shape. There is no new parser: a pattern is parsed by the grammar's own Tree-sitter parser and confirmed by comparing trees.

```mermaid
flowchart LR
  P["Pattern with $placeholders"] --> C["Compile: parse with the grammar, alone or in a function or class wrapper"]
  C --> Q["Tree-sitter query (kind of the pattern's root)"]
  L["Walk plan of the scope (Find in Files rules)"] --> W["Worker: parse each file of the grammar"]
  Q --> W
  W --> M["Confirm each candidate by tree comparison; bind placeholders"]
  M --> R["Results, labelled by syntax"]
```

- **Compile** (`ide_languages::structural`). `$name` becomes an identifier, the pattern is parsed as written or inside a wrapper (function body, class, statement or value position), and the node that spans exactly the pattern becomes the query `(kind) @match`. The pattern must parse without errors. Bounds: 4 KiB pattern, depth 64, 32 placeholders.
- **Match.** Each candidate is compared node by node: kinds and named-ness must agree, comments and other extras are skipped, leaves compare by text, and a placeholder binds any one node. A placeholder used twice must bind the same text. Per file: 1 MiB, 2,000 matches, 500 ms.
- **Search** runs on its own worker over the scope's walk plan (the same listing as Find in Files), with unsaved open documents read from their text. At most 50,000 files and 5,000 matches. Cancelling drops the results. Nothing runs unless asked.
- **Replace** expands the template with the captures. Outermost matches only, and each edit carries the matched text (refused if the file changed). The proposal's kind is `ChangeKind::Syntactic`, so the refactoring preview labels it and confirms multi-file changes as it does textual ones. One transaction, one undo step.
- **By meaning.** When the server advertises `experimental.ssr` (rust-analyzer), the rule `pattern ==>> template` is sent with `experimental/ssr` from the caret. A search sends the pattern as its own template and reads the places of the returned edits. A replace goes to the reviewed proposal path as a semantic change. Servers that do not advertise it are never asked.
- **Saved queries** (patterns, implementations or callers of a symbol, symbols of kinds) and the last 20 patterns live in the per-roots session file beside search history, at most 32 queries.

### The text index {#the-text-index}

With **Text search index** on (`search.text_index`, on by default since 2026-12-31), the coordinator keeps a trigram index of file text, and Find in Files reads only the files that can match. The index only speeds the search up. The matcher still checks every file it reads, so results are always exactly those of a full scan.

```mermaid
flowchart LR
  Q[Pattern] -->|literal runs every match contains| T[Trigrams]
  T --> P[Postings: files with all of them]
  P --> F{For each file walked}
  F -->|"candidate, not covered, changed or unsaved"| R[Read and match]
  F -->|covered, unchanged, not a candidate| K[Skip]
```

- **Trigrams of the pattern.** The parsed pattern gives the literal runs that every match must contain. Alternations and optional parts break a run, and so does a class with more than one letter in its two cases. Bytes are folded to ASCII lower case, and the Kelvin sign and long s are read as `k` and `s` in files and patterns alike. At most 24 trigrams are used. A pattern without a three-byte run (`ab`, `.*`) reads every file.
- **Trigrams of a file.** A file of up to 2 MiB that is UTF-8 and has no NUL byte in its first 8 KiB is indexed, the same rules as search. A file with more than 40,000 distinct trigrams is a candidate for every query instead.
- **When a file is skipped.** All of these must hold: the file is not a candidate; its stamp names the text indexer at its current schema; its forward entry and its posting slot agree with its path; its size and modification time on disk equal the stamp; and the stamp is not *racy* (written within 2 s of the file's last change). Unsaved buffers are always searched, and names that are not UTF-8 are always read.
- **Racy files.** A file that changed moments before it was indexed could change again within the same timestamp. Its stamp is trusted only after the coordinator reads it again, after the 2 s window, and finds the same bytes (by hash). This does not run the indexers again.
- **Switching it.** It can be off everywhere (`search.text_index`) or for one workspace (`search.text_index_off`, in the person's settings only). Either way the coordinator stops, the store's worker takes the text index out and gives the space back, and a new coordinator goes on with the other indexes without reading a file again. Turned off while a workspace was closed, its text index goes when it is opened. Turned on, it starts clean.
- **No room.** Below 1 GiB of free space the coordinator pauses (not on Windows, where the reading is missing). A write that finds the disk full ends all writing until the store is opened again; its worker then removes the text index, or the whole store if even that fails, and the session goes on without a text index. An index of all text is never kept in memory: a cache folder that cannot be used means no text index.
- **Size.** From 2 GiB on, further files get the term *all*: every search reads them, none is missed.

The postings are an inverted index in the coordinator: each root's files get dense slots; a posting is keyed by trigram, root and a block of 4096 slots, and holds a slot list or a bitset.

Measured on the corpus (release build, 4-core VM):

| Entry | Files | Source | Index file | Build | Search, scan vs index |
|---|---|---|---|---|---|
| rust-small | 25 | 0.3 MiB | 1.6 MiB | 0.07 s | 2 ms vs 1 ms |
| rust-medium | 230 | 3.2 MiB | 6.5 MiB | 0.62 s | 15 ms vs 2–6 ms |
| rust-large | 2,400 | 21 MiB | 26 MiB | 8.9 s | 134–147 ms vs 19–68 ms |
| polyglot-monorepo | 5,384 | 64 MiB | 104 MiB | 35 s | 291–326 ms vs 42–89 ms |

P4H-009 made the build three times as fast and a search with the index four to five times as fast as before it ([measured](../roadmap/phase-4h-validation.md#p4h-009-text-index)). The index file is 1.1 to 1.6 times the source of a larger project, and free space in it is given back when the folder is opened the next time.

**Workspace symbols** (`#` in Go to File, or *Go to Symbol in Workspace…*) ask every **running** language server (`workspace/symbol`) and merge answers as they arrive. Nothing is started for it, so it reuses the servers' own indexes, including dependency symbols where a server offers them (shown as outside the workspace). A new query cancels the previous one; a permission change or server restart makes outstanding answers stale. Results are bounded (2000 per server, 5000 in all, 500 sent to the page).
