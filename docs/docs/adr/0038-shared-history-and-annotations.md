# 0038: History and annotations are paged by the core for every provider; the commit graph is drawn from lanes a provider may supply

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0034](./0034-provider-neutral-version-control.md), [0035](./0035-git-provider-cli-and-read-policy.md) and [0036](./0036-shared-diff-and-git-staging.md); Phase 3 task 009

## Context

Task 009 needs history and per-line annotation for every provider: paged revision lists for a repository, folder or file with author, date, message and id; a revision's details and changed files; comparisons and older content; switching repositories; annotations in the editor that tell committed, saved-but-uncommitted and unsaved lines apart, computed lazily, cancellable and bounded. Git adds the commit graph (branches, merges, refs, tags) with filtering, without loading the whole history, and with lanes that continue across pages. Other providers must not be forced to have a graph.

## Decision

- **Two shared capabilities** of contract `sorite.vcs.history`: `history` (`VcsProvider::history` returns one page and an opaque cursor; `revision` returns a revision with its changed files and the parent it is compared with) and `annotation` (`annotate` names the revision that last changed each line of the working copy, given the editor's text, or of a file in a revision). Read-only: Git runs `log`, `show -s`, `diff-tree` and `blame` under the read policy of ADR 0035 (blame with `--no-textconv`).
- **The core pages.** A history view reads 100 revisions at a time on a thread, keeps at most 5,000 (then asks for a narrower filter) and at most 4 views; a new filter starts again and drops late pages. Revision details are cached (32). The page asks for slices of a view, never the whole of it.
- **The graph is optional data, not a contract for everyone.** A page may carry `GraphRow`s (a revision's column and the lanes into it, out of it and past it). The Git provider lays them out with `history::Lanes` and keeps the lane state in its cursor, so lanes continue on the next page exactly as if read at once. A provider with linear history returns none and is shown as a list; a filtered list (message or author) has gaps and gets no graph.
- **Annotations follow the editor.** Only documents someone annotates are annotated (8 at most), 400 ms after edits stop and again when the repository changes. The editor's text goes to the provider (Git: `blame --contents -`); lines the provider cannot attribute are *unsaved* where the buffer differs from the file on disk, otherwise *uncommitted*. The page draws an annotation only for the buffer revision the core annotated; edited lines lose their label until then.
- **Comparisons reuse the shared diff.** A changed file of a revision opens in the diff view against the parent it was compared with (`:empty` before the first revision), naming the old path for renames.

## Consequences

- One path for every provider; the synthetic test provider shows linear history and annotations through the same views, with no graph.
- Paging with `--skip` reads from the newest revision each time: older pages cost more in very long histories (Git's commit-graph file helps). A followed file pages from the last revision shown, because Git's rename following does not survive `--skip`.
- Annotating sends the buffer to the user's Git on every recompute; large files (over 8 MiB or 200,000 lines) are refused rather than annotated slowly.

## Alternatives considered

- **Load the whole history and lay out the graph in the page.** Unbounded memory and IPC for large repositories; rejected.
- **Graph layout in the core for every provider.** Imposes branch/merge structure on providers that have none; lanes stay provider data.
- **`git log --graph` text.** Its ASCII layout cannot continue across pages or be drawn accessibly; rejected.
- **A Git library (`gix`) for history and blame.** Faster on huge repositories but another implementation to keep in step with the user's Git; ADR 0035 keeps it as a later read candidate.
