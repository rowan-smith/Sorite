# 0036: Diffs are computed once, in the shared layer; providers supply content; Git staging is a provider action on the previewed content

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0034](./0034-provider-neutral-version-control.md) and [0035](./0035-git-provider-cli-and-read-policy.md); Phase 3 task 007

## Context

Task 007 needs diffs, editor change marks and change navigation for every provider, side-by-side and unified views, and Git staging of files, hunks and single lines. Staging must not use unsaved editor text and must refuse a hunk that no longer matches the index or the file.

## Decision

- **Providers supply content, the shared layer diffs.** `VcsProvider::content(repo, path, revision)` returns a snapshot (text, binary, missing or too large) and a token that changes whenever the content does (Git: mode and object id). `ide_vcs::diff` computes line diffs with a bounded Myers search (edit cost 2,000, 50 million steps, 400,000 lines; beyond that the changed middle is one coarse hunk) and cancellation. The core uses it for the gutter, comparisons and actions alike, so every view agrees on what a change is.
- **Three kinds of content stay apart**: the editor buffer, the file on disk, and provider revisions. Each comparison side is labelled; the page never diffs.
- **Actions are provider-declared.** A provider lists `ChangeAction`s for a pair of sides (Git: `git.stage` for index ↔ working tree, `git.unstage` for HEAD ↔ index) and whether they apply in part. The shared layer applies a selection of a diff's lines (`apply_selection`); it has no staging concept. Without actions, no staging UI appears.
- **Git staging of part of a file is built in-process** from the index and the file on disk as previewed: both tokens and the hunks must still match, or the request is refused as stale. The result is written with `hash-object --no-filters` and `update-index --index-info` under the trusted invocation policy, so no hook or filter runs. A path a filter or encoding attribute converts is refused. Whole-file staging uses `git add` with filters off, unstaging `git reset` (`git rm --cached` before the first commit).
- **Unsaved editor text is never staged**: an action that uses the working tree is refused while the editor holds unsaved changes to the file.

## Consequences

- One diff implementation to test and bound; no new dependency (Myers is about 100 lines; `similar` and `imara-diff` were considered and would add a crate for little gain).
- Line-ending-only differences are not marked (lines are compared without terminators); the view says when line endings differ. Moved lines take the target's line ending, which matches `core.autocrlf` behaviour.
- A small window remains between the final index check and the index write; Git's index lock prevents a torn write, and the next status read shows the result.

## Alternatives considered

- **`git apply --cached` with a generated patch.** Needs a patch round trip and context matching; the token check plus in-process construction is simpler and exact.
- **Let `@codemirror/merge` compute diffs.** Then the page, the gutter and staging could disagree; it now draws the core's hunks (`diffConfig.override`).
- **Make staging a shared capability.** Rejected: no other planned provider has an index.
