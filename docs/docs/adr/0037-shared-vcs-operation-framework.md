# 0037: Version control operations are provider-declared, planned and enforced by the core; Git operations are argument vectors for the user's Git

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0034](./0034-provider-neutral-version-control.md), [0035](./0035-git-provider-cli-and-read-policy.md) and [0036](./0036-shared-diff-and-git-staging.md); Phase 3 task 008

## Context

Task 008 needs one operation framework for every provider (descriptors with target, arguments, affected objects and impact; preview and confirmation; ownership, trust and unsaved-buffer checks at start; supervised processes with cancellation, progress, bounded and redacted output; a registry refresh afterwards) and the Git operations: initialise and clone, commit and amend, fetch, pull and push, remotes and tracking, branches, merge, rebase (interactive too), cherry-pick, revert, stash, tags, reflog, bisect, continue and abort. Writes can run code a repository controls (hooks, filters, signing, credential helpers). Nothing may force-push, reset hard, clean or discard automatically.

## Decision

- **Providers declare, the core enforces.** A provider lists `OperationSpec`s for a repository, or for a folder with none (initialise, clone), with typed parameters (text, multiline, flag, a choice or an ordered plan whose values the provider lists, a folder) and an `Impact`: network, destructive, rewrites history, runs repository code, changes the working tree, read-only. Specs are read from files only, so they follow the repository's state (an interrupted merge offers *Continue* and *Abort*).
- **Plan, then run once.** `plan_operation` validates the request and describes it: summary, the exact commands (credentials redacted), affected refs and files, warnings and what repository code may run. The core keeps the plan (16 at most) and runs it at most once. At start it rechecks that the repository is still registered and no folder or repository changed since review, that the provider still plans exactly the same thing, the folder's execution permission when repository code may run, that no open editor under the repository has unsaved changes when the working tree changes, that only one operation runs per repository, and that the host confirmed a plan with network, destructive or history-rewriting impact.
- **Confirmation is native and host-side.** The WebView host asks with a native dialog before it passes `confirmed`; page code has no way to set it. Plans without those impacts run without a dialog.
- **Execution consent is the folder's execution permission.** An operation that may run hooks, filters, signing or credential helpers needs it; the provider refuses again if the core did not grant it. Operations that only write refs or configuration (branch create, rename, delete; tags without a message; remotes; upstream; stash delete; inspections) run under the hardened read policy of ADR 0035 and need no permission.
- **Git operations are argument vectors.** Arguments are validated in Rust before anything runs: ref names by Git's rules (and never starting with `+`), revisions never options, URLs never `ext::`, `fd::` or other helper transports, stash entries by form. Forcing options do not exist and a `force`, `hard` or `discard` argument is refused. Pushes use explicit `refs/heads/x:refs/heads/x` refspecs; branch deletion uses `-d`, so Git refuses unmerged work; renames use `-m`. Git never prompts (`GIT_TERMINAL_PROMPT=0`, no askpass, `GIT_EDITOR=:`); an interactive rebase plan reviewed in the UI is handed to Git through `GIT_SEQUENCE_EDITOR` with shell built-ins only, and must name exactly the commits the rebase replays, so nothing is dropped by omission.
- **Conflicts are an outcome, not an error.** When Git stops with conflicts the provider reports the files and what is in progress; *Continue* and *Abort* are then offered.
- **Afterwards** the registry is discovered again (branch names, new repositories), statuses and change marks are read again, open documents are checked against disk, and Explorer folders under the repository are re-read.

## Consequences

- One path for every provider; the synthetic test provider runs a confirmed operation through it. Consumers need no Git knowledge: the page builds forms from specs.
- The person sees the exact Git command before it runs. Plans become stale on any repository or folder change and must be reviewed again.
- Running a folder's hooks needs that folder trusted, as tasks and terminals already do; a ref-only operation in a restricted folder still works.
- Git's own safety refusals (non-fast-forward push, unmerged branch) are explained, never bypassed.
- Credentials: Sorite never asks for or stores them. HTTPS needs a credential helper and SSH an agent or key; failures say so.

## Alternatives considered

- **A Git library (`gix`, `git2`) for writes.** Would reimplement hooks, filters, signing and credential helpers and diverge from the user's Git; rejected for writes (ADR 0035 keeps `gix` as a read candidate).
- **Let the page decide confirmation.** Page code could skip it; the native host dialog keeps the decision outside the WebView.
- **Run every operation hardened.** Checkout without filters writes wrong content and commits without hooks surprise users; consent is the honest boundary.
- **An editor for interactive rebase in a text buffer.** A structured plan (action per commit, order) is reviewable and checkable; free text would need parsing of Git's todo format and allow `exec` lines.
