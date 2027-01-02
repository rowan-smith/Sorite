---
title: Version control
---

# Version control

:::info Built in stages
Task 006 built the shared layer (provider contract, repository registry, status model, ignore rules) and the Git provider's discovery, status and ignore support. Tasks 007 to 010 added diffs and staging, operations, history and annotations, and conflicts with Git submodules and worktrees. See proposed ADRs [0034](../adr/0034-provider-neutral-version-control.md) to [0039](../adr/0039-shared-conflicts-merge-submodules-worktrees.md).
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
| **Diff** | A provider returns the base content of a file; the core computes diffs, VCS change markers and navigation the same way for every provider. |
| **History and annotation** | Paged revision lists, revision details, content at a revision and per-line annotation, all keyed by opaque provider revision ids. |
| **Conflicts** | Base, ours and theirs with provider-supplied labels, an editable result and a provider call to mark it resolved. |
| **Operations** | Descriptors with target repository, arguments, affected objects and network or destructive impact; preview and confirmation; ownership and trust re-checked at start; supervised processes with cancellation and redaction. |

Lazy activation, watcher-driven refresh, bounded caches and cancellation are part of the shared layer, so every provider gets them.

## How it runs

Code: `crates/ide-vcs` (contract, registry, status, diff, history and merge models; UI-free), the Git provider `ide-vcs-git` in `extensions/version-control/git` (a first-party extension crate, [ADR 0078](../adr/0078-extension-source-layout.md)), and `ide-core`'s `vcs.rs` (activation, refresh, cache, cancellation).

```mermaid
sequenceDiagram
  participant P as Page
  participant C as Core (vcs.rs)
  participant R as Registry
  participant G as Provider (Git)
  P->>C: vcs_state (first call activates)
  C->>R: discover roots (thread, files only)
  R-->>C: repositories, deepest first
  C->>G: status per repository (thread, cancellable)
  G-->>C: StatusReport
  C-->>P: vcsChanged; badges in list_folder
  Note over C: watcher or focus marks a repository dirty;<br/>status is read again after 300 ms
```

- **Lazy.** Nothing is discovered or run until a consumer asks. The page asks once the workbench is idle after start.
- **Discovery** walks each workspace root (bounded: 20,000 folders, depth 24, 512 repositories) and looks above it for an enclosing repository. It reads files only. Every provider probes every folder; the registry orders repositories deepest first, so the deepest one owns a path whatever its provider.
- **Status** is read through the owning provider, two repositories at a time, at most 10,000 changes each (the report says when there were more). Each read has a cancellation flag; a change of folders, permissions or the workspace cancels everything and drops late results.
- **Refresh.** A change in a repository's metadata or working tree (from the [watcher](./files-and-search.md#watching)) marks it dirty; it is read 300 ms later. A steady stream of changes does not push that read back. Folders nobody expanded are not watched, so the window regaining focus marks every repository dirty, at most once every 5 seconds (focus changes in between fold into one refresh at the end). New metadata (`.git`, `.gitmodules`) rediscovers.
- **One read at a time.** A repository has at most one status read in flight; changes during it queue exactly one more. At most two repositories are read at once.
- **Back-off.** After a failed read the failure is shown, and automatic reads of that repository wait 2 seconds, doubling up to 5 minutes. A read that found the configuration changing under it is retried at most 4 times, then reported failed. Refreshing by hand retries at once. Counters (`Ide::vcs_counters`) record reads, folded requests, retries and held-back reads.
- **Bounded workers.** All version-control work runs on three lanes of one pool: status and discovery, reads (diffs, history, annotations, argument values, conflicts) and writes (staging, resolving, operations), each with two workers and a bounded queue. Workers start on first use; a full lane refuses at once and the work stays queued for the next refresh, so a flood of status reads never delays a diff or an operation. Git itself is looked for only when first needed.
- **Views.** Consumers read cached, provider-neutral views: a repository list (provider, labels, revision, capabilities, status), each path's change, and each folder's strongest change below it. A nested repository's files belong to it, not to the outer one.

| Consumer | Uses |
|---|---|
| Explorer | A badge per entry (M, A, D, R, U, !, a dot for a folder with changes); ignored entries dimmed; *Why Is This Ignored?* and *Ignore in Version Control* where the provider offers ignore rules |
| Status bar | The repository owning the active file: revision and number of changes; click to refresh |
| Command registry | *Refresh Version Control*, *Version Control Operations…*, *Open Changes*, *Compare with Revision…*, *Go to Next/Previous Change* |
| Operations dialog | The operations a provider offers for a path (Explorer *Version Control…*), forms built from their parameters, the core's plan, runs with progress, cancel, conflicts and inspection results |
| Editor | VCS change markers in the gutter (added, modified, deleted) against the provider's base, an inline preview with *Revert*, Alt+F5 / Shift+Alt+F5 |
| Diff view | Side by side or unified, the core's hunks, binary and size summaries, provider actions |
| Exclusions | Each provider's ignore rules, bounded by the registry's repositories |
| Watcher | Each repository's metadata folders |

## Diffs

Providers supply **content**; the core computes every diff with `ide_vcs::diff` ([ADR 0036](../adr/0036-shared-diff-and-git-staging.md)).

```mermaid
flowchart LR
  B[Editor buffer] --> C
  D[File on disk] --> C
  P["Provider revision<br/>(Git: index, HEAD, a commit)"] --> C
  C["Core: bounded line diff<br/>on a thread, cancellable"] --> G[VCS change markers]
  C --> V[Diff view]
  C --> A["Provider actions<br/>(Git: stage, unstage)"]
```

- **Three kinds of content, always labelled**: the editor buffer (which may hold unsaved changes), the file on disk, and a provider revision. A comparison that does not show the buffer says when the editor has unsaved changes.
- **VCS change markers** compare each open editor with the provider's base (Git: the index), 150 ms after typing stops, at most two reads or diffs at a time. Marks move with edits until the core sends new ones; the page draws only marks for the revision the core diffed.
- **Provider-neutral.** A marker's kind comes from the diff (`ide_vcs::diff::Hunk::marker`: added, modified or deleted), never from the provider; the baseline and its label are the provider's. Change actions (Git: stage) are offered only when the provider declares them, so a provider without actions gets markers and *Revert* of the buffer, nothing else. Turning version control off drops every marker.
- **Comparisons** are read on a thread; at most 8 stay open; a later read drops an earlier one. Content over 8 MiB, binary content and missing files are summarised, not diffed. A diff beyond its bounds shows the changed part as one change and says so.
- **Actions** belong to the provider. Each names the two sides it applies to and whether it applies in part. A selection is the changed lines chosen on either side; a cursor picks its whole hunk. The request carries the tokens of what was shown: if the index or the file changed since, it is refused and the view is read again.

:::warning Unsaved changes are never staged
An action that uses the working tree is refused while the editor holds unsaved changes to that file. Save first; staging always uses the file on disk.
:::

## Operations

Providers **declare** operations; the core **plans and enforces** them ([ADR 0037](../adr/0037-shared-vcs-operation-framework.md)).

```mermaid
sequenceDiagram
  participant Page
  participant Host as Host (native)
  participant Core
  participant Provider
  Page->>Core: operations for a path
  Core->>Provider: specs (files only)
  Page->>Core: plan(target, operation, args)
  Core->>Provider: validate and describe
  Core-->>Page: summary, commands, impact
  Page->>Host: run(plan)
  Host->>Host: confirm natively if network,<br/>destructive or rewriting history
  Host->>Core: run(plan, confirmed)
  Core->>Core: recheck repository, plan,<br/>permission, unsaved buffers
  Core->>Provider: run on a thread (cancel, progress)
  Provider-->>Core: outcome or conflicts
  Core->>Core: rediscover, refresh status,<br/>marks and open documents
```

- **Impact** decides the checks: *network*, *destructive* and *rewrites history* need the host's native confirmation; *runs repository code* needs the folder's execution permission; *changes the working tree* is refused while an editor under the repository has unsaved changes.
- **A plan runs once.** It is refused if any repository or folder changed since it was reviewed, or if the provider would now plan something else. One operation runs per repository at a time.
- **Runs** report the latest progress line, end as done (with a message, inspection items, or conflicts and what waits for *Continue* or *Abort*), failed or cancelled; output is bounded to 200 redacted lines. At most 16 runs and 16 plans are kept.
- **Argument values** (branches, remotes, stashes, commits to rebase) are read by the provider on a thread, under the read policy below.

:::danger Never automatic
No provider operation forces a push, resets hard, cleans or discards changes. Git's own refusals (a non-fast-forward push, deleting an unmerged branch) are explained, not bypassed.
:::

## History and annotations

History and annotations are the same for every provider ([ADR 0038](../adr/0038-shared-history-and-annotations.md)); the commit graph appears only when the provider draws one.

```mermaid
flowchart LR
  Page["History view<br/>(slices of a view)"] --> Core["Core: pages of 100,<br/>up to 5,000 per view"]
  Core --> Provider["Provider: page + cursor<br/>(Git: lanes in the cursor)"]
  Editor["Editor gutter"] --> Ann["Core: annotate open<br/>documents on request"]
  Ann --> Provider
```

- **History views** list a repository's, folder's or file's revisions (author, date, message, id, refs), newest first, a page at a time as the list is scrolled. A message or author filter, or *All branches*, starts the list again. At most 4 views stay open; each keeps 5,000 revisions, then asks for a narrower filter.
- **Details** show the whole message, committer, parents and changed files; a file opens in the diff view against the parent (renames keep their old name), or against the editor (*Compare with current*), or is annotated as it was in that revision.
- **Annotations** (*Toggle Line Annotations*) label each line with the revision that last changed it. Lines changed in the editor say *Unsaved*; saved lines in no revision say *Not committed*. Clicking a label shows that revision. They are computed 400 ms after typing stops and when the repository changes, for at most 8 documents.
- **The graph** (Git) draws branches and merges with lanes that continue across pages; filtered lists have no graph.
- **Head commit** (contract 1.2, AW-012): `StatusReport::head` carries the commit the working tree is on, beside the branch label in `revision`. Agent runs record it to notice a checkout or commit. Git fills it from `git status --porcelain=v2 --branch`; a provider that leaves it empty is treated as unknown.
- **Line-range history** (contract 1.1, P4-032): `HistoryScope::Lines { path, start, end, name }` lists the revisions that changed a range of lines, following the lines through the file's changes. A provider declares it with the `line-history` capability; Git answers with `git log -L` (`--no-patch`, Git 2.43+). The core uses it for a symbol's history and for the **History of the current file** section, which also counts file revisions and co-changed files from ordinary history pages and revision details, so a provider without line history still gets those. Every read is bounded (500 file revisions, 200 line revisions, 100 revision details) and happens on one worker thread only while the section is open.
- **How often files changed** (contract 1.5, P4E-004): capability `change-counts` gives, for a folder and a time, the number of revisions that changed each file under the name that it has now. One question for the whole folder, so nobody reads hundreds of revisions one by one. Merges are not counted, revisions that changed more files than asked for are left out and counted apart, and the answer says when there was more or when the copy has no older history. Git answers with one bounded `log --name-status -M`.

:::tip Keyboard
In the history list, arrows, Page Up/Down, Home and End move between revisions and the details follow; Escape closes the view.
:::

## Conflicts and merge

Conflicts are merged in one editor for every provider ([ADR 0039](../adr/0039-shared-conflicts-merge-submodules-worktrees.md)).

```mermaid
flowchart LR
  Provider["Provider: sides, labels,<br/>token"] --> Core["Core: merge session<br/>(at most 8)"]
  Core --> Pane["Merge pane: ours, base,<br/>theirs (read-only)"]
  Doc["The file's own document<br/>(result, undo, save)"] --> Core
  Core -- "saved, no markers,<br/>disk = buffer, token" --> Resolve["Provider: mark resolved"]
```

- **Open** a conflicted file with *Open in Merge Editor* (palette, Explorer, or the conflicts list in the operations dialog). The pane above the file's tab shows each side with the provider's label, for example the branch names in a merge, *Upstream* and *Your commit* in a rebase, or the picked commit in a cherry-pick, and what kind of conflict it is.
- **The result is the file itself**, in its normal tab: edit it freely, undo works as usual. *Go to Next/Previous Conflict* moves between marker blocks; *Accept* ours, theirs, both or the base replaces the current block in one undoable edit. *Merge Automatically* starts again from the merge of the three sides (conflicting parts keep markers).
- **Mark Resolved** is refused while the file is unsaved or still has marker lines; then the file on disk is checked again and handed to the provider. If the conflict changed in the meantime (resolved elsewhere, the operation moved on) the sides are read again instead.
- **Non-textual conflicts** (binary, or deleted on one side) show what each side holds; save or delete the file as wanted and mark it resolved.

## Submodules and worktrees (Git)

Each initialised submodule and each linked worktree is its own repository: its own status, staging, history and annotations, owned by the deepest repository as usual. Their management lives in the operations dialog as Git operations:

| Area | What you can do |
|---|---|
| Submodules | List (recursive, at most 8 levels): recorded and checked-out commit, initialised, modified, untracked, detached; *Show History* for one; init, update (network; `--init`, optional `--recursive`), sync; add (URL and path validated, the `.gitmodules` entry shown first); remove (destructive, refused while the submodule has changes) |
| Worktrees | List with branch, detached, locked and prunable state, and a note that refs, stashes and configuration are shared while each has its own index and checkout; add (existing or new branch, refused for a branch checked out in another worktree); *Add to Workspace* for a listed worktree only; remove (destructive, never the one you are in); prune |

Nothing is initialised, updated or fetched when a folder opens.

## The Git provider

Git is the bundled extension `sorite.git` (EM-009): its manifest (`extensions/version-control/git/extension.toml`, data only) binds `sorite.vcs.provider`, `diff`, `operations`, `history` and `conflicts` to the compiled-in provider `sorite.git/git`. The host admits a bound provider only for a bundled extension in its own namespace listed in its table of compiled-in providers (`vcs::BOUND_PROVIDERS`); its header keeps the id `sorite.vcs/git`. The provider is admitted while the extension is enabled, so discovery is unchanged; turning version control on (`onView:sorite.vcs/vcs`) activates the extension. Disabling it rebuilds the registry without Git: its status reads and operations are cancelled, statuses, markers, diffs, history and merges are dropped, repositories become unmanaged folders, Git's ignore rules stop applying, Git's toolchain probes stop, and other providers keep working. Providers a host registers without an extension (tests, the synthetic provider) are always admitted.

| Part | How |
|---|---|
| Discovery | Files only: a `.git` folder or `gitdir:` pointer file; `commondir` for linked worktrees; `HEAD` for the branch or a detached head; `.gitmodules` for submodules never set up (they own their folder but have no status); bare repositories (`HEAD`, `objects/`, `refs/`, `core.bare`), inspection only |
| Labels | `git.submodule`, `git.worktree`, `git.bare`, `git.detached`, `git.uninitialised` |
| Status | The user's Git: `status --porcelain=v2 -z --branch --untracked-files=normal --ignored=no --ignore-submodules=dirty --find-renames`, mapped to the common changes; staged and unstaged become the `git.staged` and `git.unstaged` states, ahead/behind and upstream become details |
| Ignore rules | In-process (no Git process): the rules described in [What is ignored](./files-and-search.md#what-is-ignored); an explanation names the file, line and pattern; a proposal appends an anchored, escaped rule to the repository's `.gitignore` as a reviewed edit |
| Content | `ls-files -s` (index) or `rev-parse` + `ls-tree` (a revision), then `cat-file blob`: stored objects, no filters or text conversion. Revisions are validated (never an option, no whitespace); `:index` is the index. A submodule shows its recorded commit |
| Comparisons | Unstaged (index ↔ working tree), staged (HEAD ↔ index), all (HEAD ↔ working tree), or a typed revision ↔ the file on disk |
| Staging | `git.stage`, `git.unstage`, whole file or selected lines: see [ADR 0036](../adr/0036-shared-diff-and-git-staging.md). Paths a `filter` or `working-tree-encoding` attribute converts are refused |
| Operations | Initialise, clone; commit (with *all* and *amend*); fetch, pull (fast-forward only, merge or rebase), push (with upstream); add, rename, re-point and remove remotes, set upstream; create, switch, rename, delete branches; merge, rebase, interactive rebase (pick, reword, squash, fixup, drop, reorder), cherry-pick, revert; stash push, apply or pop, delete; tags (lightweight or annotated); continue and abort; bisect start, good, bad, skip, end; inspections: stashes, a stash, tags, a tag, the reflog |
| Running operations | The user's Git with argument vectors validated in Rust ([ADR 0037](../adr/0037-shared-vcs-operation-framework.md)). Ref-only operations run under the read policy below; the rest use the repository's configuration (hooks, filters, signing, credential helpers) and need the folder's execution permission. Git never prompts or opens an editor; SSH agent variables are passed on. Local steps time out after 10 minutes, network steps after 30 |
| History | `log --topo-order --parents` a page at a time with the lane state in the cursor (repository and folders); `log --follow --name-status -M` for a file, from the last revision shown; `--grep`/`--author` as literal, case-insensitive filters; `show -s` and `diff-tree -M --name-status` against the first parent for details |
| Annotation | `blame --porcelain --no-textconv`, with the editor's text on standard input (`--contents -`) or at a revision; files never committed are reported as not committed without running blame |
| Conflicts | `ls-files -u` stages give the sides (`cat-file` objects) and the kind; `MERGE_HEAD`, `MERGE_MSG`, `rebase-merge`/`rebase-apply`, `CHERRY_PICK_HEAD` and `REVERT_HEAD` give the operation and labels; the token is the stage entries plus the head in progress. Resolving runs the staging apply (`add`), or records a deletion |
| Submodules and worktrees | `.gitmodules` read as a file (paths validated); `ls-files -s` and `rev-parse` for commits; `worktree list --porcelain -z`; branches checked out per worktree read from files. Operations as above |
| Capabilities | Shared: `status`, `ignore`, `content`, `operations`, `history`, `annotation`, `conflicts`. Git-only: `git.index`, `git.refs`, `git.graph`, `git.submodule`, `git.worktree` |

Git is found on `PATH` (absolute entries only, never a workspace folder). Without Git, discovery and ignore rules still work and the status bar says Git was not found.

## Threat model and trusted invocation policy

A repository is data that anyone may have written, including its configuration, attributes, hooks and `.gitmodules`. **Reading never runs code a repository controls, for any provider**, and so it needs no workspace trust. Discovery and ignore rules read files only. When Git must run, every read-only invocation is hardened:

| Git would run | Prevented by |
|---|---|
| File system monitor (`core.fsmonitor`) | `-c core.fsmonitor=false` |
| Clean/smudge filters and filter processes named by `.gitattributes` | Every filter configured anywhere is listed first (`git config --get-regexp`, which only reads files) and overridden with empty, non-required commands. A name that is not text cannot be overridden, so the read is refused |
| Hooks (`post-index-change` when the index is refreshed, any hook) | `--no-optional-locks` (the index is not rewritten) and `core.hooksPath` pointed at an empty location |
| Hooks named in the configuration (`hook.<name>.command`, Git 2.54 and later) | Listed with the filters and turned off by name; the two events a read can cause are off as well |
| Fetching an object that is missing: its remote's address can be a command (`ext::…`), and `core.sshCommand` and `uploadpack` name one | `GIT_ALLOW_PROTOCOL=none` and `GIT_NO_LAZY_FETCH=1`. Both stand above the repository's own `protocol.<name>.allow`. A missing object is reported as missing |
| The program that checks signatures (`log.showSignature`, `gpg.program`) | `log.showSignature=false` |
| Submodule summaries and recursion | `status.submoduleSummary=false`, `submodule.recurse=false`, `--ignore-submodules=dirty` (each submodule is its own repository) |
| External diff, text conversion, pager | `diff.external=` and `core.pager=cat`; status runs no diff |
| Credential, askpass and remote helpers | `credential.helper=`, `core.askPass=`, `GIT_TERMINAL_PROMPT=0`, `GIT_ALLOW_PROTOCOL=none` |
| Anything else | Supervised process: minimal environment, no stdin, 30 s deadline, 32 MiB output limit, cancellation, killed with its tree on close |

`tests/hostile.rs` of the Git provider configures about 40 settings, each with a program that leaves a marker file, and does every read there. Each has a control: plain Git does run the program. Repositories owned by another user are refused by Git (`safe.directory`) and reported, not overridden. Operations that can run repository code need the folder's execution permission, and risky ones a native confirmation (see [Operations](#operations)).

**Beside another Git.** Another Git holds `index.lock` for a moment while it writes. Staging then waits up to about a second in all, compares the file and the index again before each attempt, and gives up with "another Git process is using the repository" when the lock stays. Nothing was changed then. A lock is never deleted.

**What is left.** For part of a file there is an instant between the last comparison and Git's own lock, in which another program's staging of the same file would be replaced. On Windows the repository's configuration can name files on a network share, which Git reads by itself.

## Provider-specific concepts stay in the provider

Git's index and staging, HEAD and refs, branches, rebase, stash, reflog, bisect, submodules, linked worktrees and the commit graph belong to the Git provider. They reach the UI as Git capabilities and Git-provider commands in the registry. A provider without staging shows no staging UI; nothing assumes there is a HEAD or an index.

## Validation

A small **synthetic provider** used only in tests proves the contract is not Git-shaped. It discovers repositories, reports status, offers no ignore rules and no provider capabilities (so no staging or branch UI), and runs beside Git in a mixed workspace with a synthetic repository inside a Git one and a Git repository inside that. Since 007 it also supplies content: its files get VCS change markers and comparisons through the same path as Git's, with no actions. Since EM-005C a second synthetic provider (`ide-core/tests/vcs_markers.rs`) gets added, modified and deleted markers with Git absent. Since 008 it offers one destructive operation, which runs only after confirmation, through the same plan and run path. Since 009 its linear history and annotations appear in the same views, without a graph. A provider written for a newer contract version is refused with a notice. Since 010 it reports a conflict that is resolved through the same merge editor, with its own labels and no Git concepts. No other real VCS is integrated in Phase 3.

## Hosted services

Hosted services (GitHub, GitLab in task 037) are a separate layer over a provider, not part of the provider contract. Hosting contract 1.1 (P4-032) adds `review_references`: the change requests a revision message names (`#12` on GitHub, `!7` on GitLab), read from the text alone, with nothing fetched.
