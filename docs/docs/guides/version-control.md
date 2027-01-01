---
title: Version control
description: See changes, compare, stage and commit, read history and line annotations, merge conflicts and run repository operations in the native workbench.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Version control

Sorite shows the version control of every repository in your workspace folders. **Git** is the first provider. Everything here comes from the provider: a provider offers only what it supports, and Sorite shows only what it offers. A repository nested in another (a submodule, or a folder of another provider) owns its own files.

:::tip[Turning Git off]

Git is the bundled extension **Git** in the [Extensions view](./extensions.md). Disable it to treat repositories as plain folders: no Git process runs, change marks and statuses go, `.gitignore` no longer hides files from search, and other version control providers keep working. Enable it again to bring everything back.

:::

## The Version Control tool window

Open it from the third button of the left bar. With several repositories, pick one in the list at the top. Otherwise it shows the repository that holds the workspace folder.

- The **header** names the repository and its branch or revision, with the number of changed files. Click it, or the refresh button, to read the status again. While a newer status is read, the list stays and says it may be out of date. If the status cannot be read (Git is missing, or the connection to a remote folder is lost), the window says why and offers **Try Again**.
- **Changes** are grouped the way the provider groups them (for Git: staged, changed in the working tree, untracked, conflicts). Each row shows the file and its change. Right-click a row, or press the menu key, for its actions: **Stage**, **Unstage**, **Discard**, **Show Changes**, **Open File**, **Show History**, and **Open in Merge Editor** for a conflict. A group's title runs its action on every file in it.
- Write the commit **message** in the box below the list. The buttons beside it run the provider's operations that take a message, such as **Commit…**. Each opens its form, so you can review it before it runs.
- The **operation menus** (Remote, Branches, Stash, Tags and so on) list the rest of the provider's operations. Running operations are listed with their progress and a stop button.
- **History** opens the repository's history in the editor area.

The status bar shows the same repository summary. The Project tool window marks changed files and folders.

![The Version Control tool window on branch main: one changed file (src/lib.rs) and one untracked file, with a change mark in the editor gutter at line 5.](/img/docs/guides/version-control/changes-dark.png)

## Operations: plan, review and run

Every operation, whether from the tool window, the branch selector in the toolbar, or **Version Control Operations…** in the command palette, opens one form:

1. Fill in its arguments. Lists (branches, remotes, revisions) come from the provider. A required argument that is still empty keeps **Review** disabled, and its tooltip names the argument.
2. **Review** asks the provider what it will do: a one-line summary, then the notes that matter most first. These say whether it deletes something that cannot be recovered, rewrites commits, contacts a remote, may run repository code (hooks, filters, signing) or changes files in the working tree. The commands it will run are listed too.
3. **Run**, or **Confirm and Run** when the provider asks for confirmation. Progress shows in the tool window. When it finishes, a notification says how it went. If it listed something (submodules, worktrees, stash entries, conflicts), a results dialog opens. Each row leads on: the history of a submodule, **Add Folder** for a worktree, or the merge editor for a conflict.

An operation that rewrites a series of commits (Git's interactive rebase) shows its plan as a list once you have chosen where it starts. Each commit has an action, **Move Up** and **Move Down**, and an optional new message. The list is read again when you change the starting point.

Operations never ask for passwords. HTTPS remotes need a credential helper and SSH remotes an agent or key. Operations that may run repository code need the folder's permission to run tools.

## Comparing and staging parts of a file

**Show Changes** (or **Open Changes** in the palette) opens a comparison tab of the file: the first comparison the provider offers that shows a change. For Git, that is the index against the working tree, or the last commit against the index.

- Pick another comparison in the list at the top of the tab. Switch between side by side and **Unified**. Move with **Previous Change** and **Next Change**.
- **Stage Selection** stages the change at the caret, or the changed lines you selected. **Stage File** stages the whole file. Other providers name their own actions.
- **Edit** makes the right side (the file on disk) an editor. The comparison follows your edits after a short pause. **Open File** opens the file itself.

**Compare with Revision…** (palette) asks for a revision, branch or tag and compares it with the file as it is now. These comparisons are read-only.

**Ignore Whitespace** on the comparison bar counts lines that differ only in spaces and tabs as unchanged, so a reindented block stops hiding the real change. While it is on, the comparison offers no stage or other provider actions, because they would leave out the whitespace changes.

**Compare with Saved** and **Compare with Clipboard** (palette and the editor tab's menu) work in any open folder, with or without version control. Compare with Clipboard compares the text you copied with the editor's text, as it was when you asked. A local history copy compares from the file's history (see the editor guide).

<ThemedImage
  alt="Unstaged changes of lib.rs side by side: line 5 changed from “net * 12 / 10” to “net * 6 / 5”, with Stage Selection and Stage File."
  sources={{
    light: useBaseUrl('/img/docs/guides/version-control/diff-light.png'),
    dark: useBaseUrl('/img/docs/guides/version-control/diff-dark.png'),
  }}
/>

## Change marks in the editor

The editor's gutter marks lines added, changed or deleted since the version control base (for Git, the index):

- **Click a mark** to see the lines it replaced, with **Revert**, **Previous Change**, **Next Change** and **Close** (Escape).
- **Revert Change** (editor context menu) puts the base's lines back for the change at the caret, as one edit you can undo.
- **Alt+F5** and **Shift+Alt+F5** move to the next and previous change, wrapping at the ends.

## History

**Show Repository History** (palette or the tool window's History button) and **Show File History** (editor context menu, or a file's menu in the Project or Version Control tool window) open a history tab.

- Revisions are read a page at a time as you scroll, newest first. Where the provider draws them (Git), the graph shows branches and merges.
- **Filter by message** and **Filter by author** narrow the list, and **All branches** includes every branch. A filtered list has no graph.
- Select a revision, with the mouse or the arrow keys, to see its details: the full id, author and time, branches and tags, the message and the changed files. For a changed file, **Show Change** compares it with its parent, **Compare with Current** compares it with the file now, and **Annotate** shows the file at that revision with line annotations.

![The History of the project: five commits with a merge of the readme branch, and the details of the selected commit and changed file.](/img/docs/guides/version-control/history-dark.png)

### History of the current file and symbol

The **History of the current file** section in the Version Control tool window answers "how often does this change, who changed it last, and what changes with it?" for the file in the editor and the symbol at the caret:

- **The file**: how many revisions changed it, how many in the last 90 days, and the newest one.
- **The symbol at the caret** (a function, method or type): its lines, how often they changed, and the revisions that changed them, newest first. **Symbol History** opens those revisions in a history tab. Lines added above the symbol do not count as changes to it.
- **Often changed with it**: the files that changed in the same revisions at least twice, with the count ("together in 5 of 14 revisions"). Revisions that change more than 50 files are left out.
- **Review links**: a revision message that names a pull or merge request (`#12`, `!7`) gets a link after you run **Find Hosted Repositories**. Nothing is fetched; the link may lead to an issue of the same number.

**Show History of Symbol at Caret** (editor context menu or palette) opens the symbol's history tab directly.

<ThemedImage
  alt="The Version Control tool window with History of the current file open: lib.rs changed in 4 revisions; basket_total, lines 9 to 12, changed in 3 of them, listed with authors; CHANGELOG.md changed together with it in 2 of 4 revisions."
  sources={{
    light: useBaseUrl('/img/docs/guides/version-control/history-context-light.png'),
    dark: useBaseUrl('/img/docs/guides/version-control/history-context-dark.png'),
  }}
/>

The section reads history only while it is open, after the caret rests for 400 ms, and only for the file in the editor. It reads at most 500 revisions of the file, 200 of the symbol, and the changed files of the newest 100. The symbol's lines come from its declarations in the file's newest revision. They are approximate: a declaration runs to the line before the next declaration outside it. Symbol history needs a provider with line history; Git has it (`git log -L`). Author names stay on your machine. Nothing ranks people.

## Line annotations

**Toggle Line Annotations (Blame)** (editor context menu) adds a column beside the editor. The first line of each run of lines from one revision shows who changed it and when. Hover for the revision's message. Click to open the repository's history at that revision. Lines you have edited and not committed say *Unsaved* or *Uncommitted*. Toggle the command again to hide the column.

![Line annotations beside a Rust file: the commit, author and time of each line.](/img/docs/guides/version-control/blame-dark.png)

## Who changed this line (Git Lens) {#git-lens}

Turn on **Git Lens** in **Extensions** to see, at the end of the line you are on, who changed it last, how long ago and with which message.

<ThemedImage
  alt="The caret's line in a Rust file with its author, how long ago and the commit's message after it"
  sources={{
    light: useBaseUrl('/img/docs/guides/version-control/line-change-light.png'),
    dark: useBaseUrl('/img/docs/guides/version-control/line-change-dark.png'),
  }}
/>

Click the note, or run **Show Who Changed the Line** from the command palette or the editor's context menu, for the whole of it:

- **Show the Change** compares the file in that commit with the one before.
- **Show in History** opens the repository's history at the commit.
- **History of the Symbol** lists every commit that changed the function or type around the caret. The note is about one line, not about who wrote the rest.
- A pull or merge request that the message names is a link, when Sorite knows where the repository is hosted. Nothing is downloaded for it.

<ThemedImage
  alt="The popup of a line's last change: message, author, time, id and what can be done"
  sources={{
    light: useBaseUrl('/img/docs/guides/version-control/line-change-popup-light.png'),
    dark: useBaseUrl('/img/docs/guides/version-control/line-change-popup-dark.png'),
  }}
/>

A line that is in no commit says *Not committed yet* or *Not saved yet*. In **Settings**, **Extensions**, **Git Lens** you choose whether the note has the author, the date (how long ago, the day, or none) and the message, and how long it may be.

In a shallow copy, one made with only part of the history, Git gives every older line to the oldest commit it has. The note then says *or earlier* and names no one, because that commit's author may not have written the line. Names follow the repository's `.mailmap`.

Git is asked once for a file you stay in, not for files you only pass through, and not again while you type. It is asked again when the file on disk or the repository changes.

## Merging conflicts

A file with conflicts shows as a conflict in the Version Control tool window and in the Project tool window's file menu. **Open in Merge Editor** opens the file with the merge pane above it:

- The pane shows **Ours** (your branch), **Base** (the common ancestor, where there is one) and **Theirs** (the branch being merged), as the provider names them. The file below is the result, and you edit it as usual.
- **Previous Conflict** and **Next Conflict** move between conflicts, and the counter says which one you are on. **Accept Ours**, **Accept Theirs**, **Accept Both** and **Accept Base** replace the current conflict. **Merge Automatically** merges every conflict that can be merged line by line.
- **Mark Resolved** is enabled once no conflict marker lines are left; until then its tooltip says how many remain (every marker line of a conflict block, plus any stray `<<<<<<<` or `>>>>>>>` line). It saves nothing for you: save the file first. **Close Merge** closes the pane and leaves the file as it is.

![The merge editor for a conflict in lib.rs: Ours, Base and Theirs side by side with Accept Ours, Accept Theirs, Accept Both and Merge Automatically, and the result below.](/img/docs/guides/version-control/merge-dark.png)

## Ignored files, submodules and worktrees

- A file's menu in the Project tool window offers **Why Is This Ignored?** (the rule, its file and line, and the folder it was inherited from) and **Ignore in Version Control**, which proposes the rule as a change for you to review.
- **List Submodules** and **List Worktrees** (the tool window's operation menus) open the results dialog. From there, open a submodule's history or add a worktree to the workspace.

## Pull and merge requests

The **Pull and Merge Requests** section of the version-control tool window works with GitHub and GitLab repositories, found from your remotes without any network access.

1. Sign in by pasting a personal access token. It is kept in your operating system's credential store and sent only to the service it belongs to. Without a token, public repositories can still be read.
2. List **Open**, **Merged**, **Closed without merge** or **All** requests. The four filters mean the same on GitHub and GitLab. GitHub has no merged filter, so for the two closed lists Sorite reads its closed list and keeps the matching ones; a page can then hold fewer than 50, and the section says so under **Incomplete**.
3. Open a request to see its changed files and patches, comments, review comments and checks. On GitHub, checks list both check runs and the older commit statuses, marked **(status)**.
4. Compare a changed file locally when both revisions are in your clone.
5. Comment on the request or on a diff line, or review it: **Submit review…**, **Approve…** and **Request changes…** above the description, and **Resolve Thread…** or **Reopen Thread…** under a thread's last comment. Each shows the exact request it will send (method, address, body) and sends it once, only after you click **Send**.

<ThemedImage
  alt="The Merge Requests section: merge request 7 with Comment, Approve and Copy Link available, Submit review and Request changes greyed out, and four commit statuses."
  sources={{
    light: useBaseUrl('/img/docs/guides/version-control/change-requests-light.png'),
    dark: useBaseUrl('/img/docs/guides/version-control/change-requests-dark.png'),
  }}
/>

A review or thread change is tied to the head commit you saw and to the account you are signed in as. Just before sending, Sorite reads the request's head again. If the head moved, or you signed in as someone else since the preview, nothing is sent and you describe it again.

<ThemedImage
  alt="The Send Review dialog: Approve merge request 7 at 4444444, the POST address of the approve endpoint, and the body naming the head commit."
  sources={{
    light: useBaseUrl('/img/docs/guides/version-control/change-request-approve-light.png'),
    dark: useBaseUrl('/img/docs/guides/version-control/change-request-approve-dark.png'),
  }}
/>

| | GitHub | GitLab |
|---|---|---|
| Submit review (comment) | Yes | No: GitLab reviews are published draft notes; write a comment instead |
| Approve | Yes | Yes (GitLab also refuses it if the head moved) |
| Request changes | Yes | No: GitLab has no REST request for it |
| Resolve or reopen a thread | No: GitHub offers it only through GraphQL | Yes |

A control that is not offered stays visible but greyed out, with the reason on hover.

Sorite does not push, merge, close or label anything here, and nothing refreshes in the background. Self-hosted GitLab or GitHub Enterprise instances are added under `[[hosting.instance]]` in `settings.toml` (`https` only); `hosting.enabled = false` turns the feature off. Details: [Hosted Git services](../architecture/hosted-git.md).

## Change impact (experimental)

Before you commit, **Impact** shows what your changes may affect. It is an experiment: turn on **Change impact analysis (experimental)** in Settings, Version Control (`experiments.change_impact = true`). It is off by default.

1. Open the **Impact** section of the Version Control tool window and click **Analyze Impact of Changes** (or run **Version Control: Analyze Impact of Changes** from the command palette).
2. Read the sections:
   - **Public API changes**: public declarations removed (may break users), with a changed declaration line (the signature may have changed), or added.
   - **Changed declarations**: every declaration added, removed or edited.
   - **Dependent projects**: projects (and, in a Cargo workspace, member crates) that depend on the changed one.
   - **Files likely using changed symbols**: files in the changed project and its dependents that still name a removed declaration, or one whose declaration line changed, with the line, and that either also import the file declaring it or name something at most ten files name (a body change keeps callers valid; the affected tests cover its behaviour). Click one to open it.
   - **Other files with the same names**: files with the same word and nothing else that speaks for a use. Most of them are there by chance.
   - **Affected tests**: the same suggestion as **Find Affected Tests**.
   - **Left out**: files not compared (binary, too large, or a language without declaration queries) and anything a limit cut short.
3. Click **Cancel** to stop a running analysis, or **Clear** to forget it.

The **Refactoring Preview** tab has the same section with **Analyze Impact**: it compares the files as the accepted edits would leave them, before anything is applied.

<ThemedImage
  alt="The Version Control tool window with the Impact section open: discounted's declaration line changed, so it is listed as a public API change; src/main.rs line 4 likely uses it; one affected test."
  sources={{
    light: useBaseUrl('/img/docs/guides/version-control/change-impact-light.png'),
    dark: useBaseUrl('/img/docs/guides/version-control/change-impact-dark.png'),
  }}
/>

:::warning Approximate, never complete
Declarations are compared from syntax, and an edit counts for the nearest declaration above it. Users are found by matching names as whole words, not by resolving them: a different symbol with the same name is listed too, and even among the likely files most may turn out unaffected. Also, a use through an alias or re-export is missed. Each row says its basis. No ecosystem API checker (such as `cargo-semver-checks`) runs, because those build the project and so run its code. Nothing blocks a commit.
:::

Each analysis runs once, on a worker, when you ask. It reads files and repository contents only, runs nothing from the workspace, and is bounded: 300 changed files, 2,000 changed declarations, 500 searched names, 20,000 searched files.

### Upgrading a dependency

In the **Dependencies** tool window, select a package and click **Upgrade Impact**. The window shows what an upgrade involves: the current, allowed and newest versions from the last **Check for Outdated Packages** answer, advisories from the last **Audit Packages** answer, links to the registry page and versions, and the files that import the package. Nothing is fetched. What is not known (no outdated answer, no audit, API differences between versions) is listed as not known.

See also the [limitations](../roadmap/limitations.md#version-control) and, for the design, [version control](../architecture/version-control.md).
