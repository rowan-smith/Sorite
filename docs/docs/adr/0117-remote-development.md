# 0117: Remote development: where the workspace lives and how Sorite reaches it

- Status: Proposed (2026-12-25, P4-039). **Nothing remote is implemented or approved.** A transport, a helper program and a first slice each need the owner's approval.
- Date: 2026-12-25
- Builds on [0012](./0012-process-supervision.md), [0028](./0028-rendering-runtime-independence.md), [0044](./0044-native-workbench-and-editor.md) and [0057](./0057-execution-targets-and-remote-boundaries.md). Evidence: [assessment](../roadmap/remote-development-assessment.md).

## Context

A folder can live in a WSL distribution, on another computer or in a container. [ADR 0057](./0057-execution-targets-and-remote-boundaries.md) named the roles and left the main question open: do only the tools run there, or the whole workspace? Sorite today reads, watches, searches and indexes local files, and starts tools beside them.

## Proposed decision

1. **The workspace runs where its files are.** A program without a window, the *workspace host*, holds files, watching, search, indexes, version control, toolchains, language servers, debug adapters, tasks and terminals on the target. It is the existing core, not a second implementation.
2. **The person's machine keeps what belongs to the person:** the window, settings, consent, trust, credentials, AI provider calls, and the text that is not saved yet.
3. **Unsaved text stays local and is sent as edits against a revision.** Saving names the revision it started from. If the file changed there meanwhile, the existing "changed on disk" question decides; nothing is merged silently.
4. **The connection is the input and output of a program Sorite starts:** `wsl.exe` for WSL, the person's own `ssh` for SSH, the engine's `exec` for containers. The host opens no port, and Sorite holds no SSH password or key.
5. **Tools remote with local files is not offered as a general mode.** A container that mounts the local folder can use it later.
6. **Trust is asked again for each target.** A target is added by the person in Sorite, never by a file of a folder.
7. **Until then, a launch for a folder on another target is refused, never run here instead.** This rule is enforced in one place, `ide-process`.

## Alternatives considered

| Alternative | For | Against |
|---|---|---|
| Only tools run there, files are reached through a mount | No helper program; fits a container with a mounted folder | Every request, diagnostic, stack frame and report needs its paths translated; watching and searching cross the boundary; Microsoft advises against working across the WSL file systems |
| The whole application runs there, only the picture is sent | No new protocol; WSLg already allows it | Typing waits for the network; unsaved text, settings and credentials are on the other machine |
| Sorite's own network service with its own authentication | One transport for all targets | A listener, certificates and accounts to get right and to maintain; `ssh` already does it |
| Nothing | No work and no new trust boundary | WSL users keep running the Linux build through WSLg |

## Consequences

- One more program to build, sign, ship and update for each target system. Its version has to match Sorite's.
- The core's documents are named by local paths. They need the target and place identity that the contracts already have.
- Contracts between window and core become a protocol. The WebView frontend's session protocol is the starting point; it checks a version number, but both sides are always built together.
- Another machine is another trust boundary: everything it sends is untrusted input.

## Decisions the owner is asked for

| | Question | Recommendation |
|---|---|---|
| R1 | Which shape? | The workspace host (1 to 3) |
| R2 | Which transport? | The person's own programs (4) |
| R3 | May a helper program ship? | Decide with R4; it is a new executable |
| R4 | First slice | WSL: no password, no host identity, and it is the reported need. One task and one language server |
| R5 | Attach a debugger to another computer's address | Keep refusing it. With a workspace host the adapter attaches there, on that machine's own loopback |
| R6 | Remote Docker connections (SSH contexts, engines inside WSL) | Allow them separately once DS-007 is done; TCP with TLS stays gated |

## Validation

Built with this record: the rule in point 7, with tests on the synthetic target. Everything else is argued from the code, from the documentation of other editors and from the synthetic target's tests. No remote machine was used.
