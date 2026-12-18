# 0035: The Git provider runs the user's Git for status, reads everything else in-process, and never lets a read run repository code

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0031](./0031-shared-watcher-and-ignore-service.md) and [0034](./0034-provider-neutral-version-control.md); Phase 3 task 006

## Context

Task 006 needs Git discovery, status and ignore decisions. Options: the Git command-line program, `gix` (gitoxide, pure Rust, MIT/Apache-2.0), `git2` (libgit2 bindings, GPL-2.0 with linking exception), or a hybrid. Git also runs code a repository controls during ordinary reads: a file system monitor, clean/smudge filters, hooks, submodule summaries.

## Decision

- **Discovery and ignore rules are in-process and read files only**: `.git` folders and pointer files, `commondir`, `HEAD`, `.gitmodules`, bare repository layout, `.gitignore`/`info/exclude`/global excludes with the `ignore` crate's matcher, and the index for tracked paths (already in [ADR 0031](./0031-shared-watcher-and-ignore-service.md); moved into the Git provider).
- **Status runs the user's Git** (`status --porcelain=v2 -z`), found on `PATH` (absolute entries only), supervised, with a deadline, bounded output and cancellation.
- **Trusted invocation policy for every read-only Git run**: no optional locks; monitor, untracked cache, pager, external diff, credential helper, askpass, submodule summary and recursion off; hooks pointed at an empty location; every configured filter overridden with an empty, non-required one after listing them with `git config` (which runs nothing); minimal environment, no prompts. A regression test proves each would run under plain Git and does not under the provider.
- Repositories Git refuses (`safe.directory`) are reported, never overridden.

## Consequences

- Exact Git semantics (index refresh, renames, sparse checkout, every index and object format) without reimplementing them; no new dependency.
- Git must be installed for status; without it the IDE still discovers repositories and applies ignore rules, and says Git is missing.
- One extra short `git config` run per status read (milliseconds).
- New Git versions may add new ways to run code during reads; the sentinel test is the place to add each one.

## Alternatives considered

- **`gix` for everything.** Pure Rust and well licensed, but its status implementation is younger than Git's and would be a large new dependency to audit. Kept as a candidate for in-process reads (content at a revision, history) in tasks 007 and 009, where it would avoid a process per request.
- **`git2`.** C library and its own semantics drift; GPL-2.0-with-exception licensing needs review for commercial relicensing.
- **Plain `git status` without the policy.** Runs repository-controlled code on read; rejected.
