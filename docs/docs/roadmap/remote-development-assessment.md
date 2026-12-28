---
title: Remote development assessment
---

# Remote development assessment (P4-039)

Written 2026-12-25. The owner accepted [ADR 0117](../adr/0117-remote-development.md#owner-decision-2026-12-26) on 2026-12-26, with an experimental WSL slice, which exists in [experimental builds only](../development/wsl-experiment.md); the boundaries that keep it possible are in [remote development boundaries](../architecture/platform/remote.md).

## What was compared

| | Tools there, files here | Workspace there | Everything there (picture only) |
|---|---|---|---|
| Files read, watched, searched, indexed | Across the boundary | Beside the files | Beside the files |
| Paths | Translated in every message of every tool | One machine's paths throughout | One machine's paths |
| Typing | Local | Local | Waits for the network |
| Unsaved text | Local | Local, sent as edits | On the other machine |
| When the connection drops | Tools stop, files stay | Editing goes on; the rest waits | Nothing works |
| Offline | Editing and local search | Open documents only | Nothing |
| New program to ship | None | The workspace host | None |
| Where secrets are needed | Here | Here, sent for one approved call | There |
| Kept working by | Path rules for each tool, growing with every language | One protocol | The window system |

**The second is recommended.** The deciding points:

- **Paths.** Sorite reads paths from language servers, debug adapters, compilers, test reports, coverage and profiles, in more than six ecosystems. Translating all of them is work that never ends, and a mistake opens or changes the wrong file.
- **Speed.** Microsoft [advises](https://learn.microsoft.com/en-us/windows/wsl/filesystems) keeping files on the file system of the system whose tools work on them.
- **Others did the same.** Zed runs [a server without a window](https://zed.dev/docs/remote-development) on the target and keeps the interface and unsaved changes local. VS Code [runs a server there](https://code.visualstudio.com/docs/remote/faq) over the existing connection, without opening further ports.

## What the code already has

| Needed | State |
|---|---|
| A core without a window | Exists: `ide-core` runs under both frontends, in tests and in the development adapter |
| Editing against a revision, retried edits, lost replies | Exists: the WebView's replica protocol |
| A target that is slow, loses replies or disconnects | Exists for tests. Typing, undo and unsaved text keep working |
| Reconnection with one resynchronisation | Exists (epochs, `Resync`) |
| Identity of a file independent of a local path | Contracts and native frontend: yes. Core documents: no, a `PathBuf` |
| Discovery on another machine | Replaceable `Host`; only this machine exists |
| Every launch refused when it belongs elsewhere | **Added by this package** ([below](#contract)) |
| Window and host built at different times | Only a version number that is checked; both sides ship together today |
| Watching, search and history through a protocol | Missing: they return local paths |

## The contract today {#contract}

A folder belongs to one target. `ide-process` knows which folders belong elsewhere and decides at the start of every process:

1. A launch that names its target uses that one. Language servers and debug adapters do.
2. Any other launch gets the target of the folder it works in.
3. A target without a transport refuses with "no transport for that target". The program is never started here instead.

Before, rule 2 did not exist: a task, a Git command or a terminal of such a folder would have run on this machine. No product build could reach that state, because nothing can attach a target.

Two things the rule does not cover. Discovery asks this machine's tools for their versions from a temporary folder, so it answers for this machine; a target needs a `Host` of its own. And files of a folder are still read here, because the core knows them by a local path.

A transport has to provide: start with arguments, folder and variables; the three streams; the end of the **whole** process tree when it is stopped or the connection is lost; and an exit result that tells a lost connection from an ended program. Ending `ssh`, `wsl.exe` or an engine's `exec` client does not promise the third, so the workspace host supervises its own children.

## Security

| Risk | Rule |
|---|---|
| A folder chooses a host | Impossible: targets are added by the person, in a native window |
| The other machine is compromised | Its messages are bounded, validated and checked against revisions. It never gets settings, trust, credentials or AI keys |
| A different machine answers under the same name | `ssh` checks the host key with the person's own `known_hosts`. Sorite never turns that off and never accepts a key for them |
| Trust carries over | It does not: trust is kept for target and folder together |
| The helper program is replaced | It is sent by Sorite over the connection, compared by its hash at each start, and kept in the person's folder there. The target downloads nothing |
| Agent forwarding | Off unless the person's own `ssh` configuration sets it for that host; Sorite shows that it is on |
| A debugger on another computer's port | Stays refused. Debug protocols have no authentication; whoever reaches the port controls the program |

## Cost

| Part | What it takes |
|---|---|
| Workspace host program | A new executable: build, signing, update, size. **Needs approval** |
| Protocol with versions | Start from the session protocol; refuse a different version clearly |
| Documents by target and place in the core | The largest change, and useful without remote: it removes the local path from the core's identity |
| Files, search, history, version control behind it | Existing services, answering with places instead of paths |
| Window: choose a target, its state, reconnect | Project selector and one status item |
| Verification | WSL needs a Windows machine. SSH can be tested on Linux in CI against a server on the same machine |

No time or memory figure is given: nothing was built, so there is nothing to measure.

## If the first slice is approved

1. Host program over standard input and output, tested against itself on this machine.
2. WSL: open a folder, edit, save, run one task, use one language server, lose and regain the connection.
3. SSH with the same program.
4. Containers after DS-007.

Each step ends with an owner review. Extensions, profiling and AI tools on a target come later.

## Documents over a connection {#document-transport}

Requirement of the owner of 2026-12-28, carried over from P4H-005, which was superseded with the WebView desktop workbench ([ledger](./phase-4h-validation.md#p4h-005)). It binds the design of the IDE in the browser and of every remote document transport. Nothing of it is built.

- **Efficient and bounded.** Large documents travel in binary or an equally efficient form, in pieces of a stated size.
- **What is visible first.** The region on screen comes before the rest.
- **Only changes afterwards.** Edits are sent as edits, not as the document.
- **Backpressure and cancellation.** A slow reader slows the sender, and closing a document ends its transfer.
- **One revision.** The pieces of a document belong to the same revision, and a stale piece or edit is refused.
- **No needless copies**, and never a whole document as JSON.

The figure to beat is 1.5 s for a 50 MB file, with 77 MB as JSON ([H06](./phase-2-5h.md)). The native workbench needs 0.16 s without a transfer.
