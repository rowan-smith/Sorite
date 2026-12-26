# 0117: Remote development: where the workspace lives and how Sorite reaches it

- Status: **Accepted** by the owner on 2026-12-26 ([decision](#owner-decision-2026-12-26)), with one bounded, experimental WSL slice. Nothing remote is built yet, and WSL support is not production-ready until it is verified.
- Date: 2026-12-25
- Builds on [0012](./0012-process-supervision.md), [0028](./0028-rendering-runtime-independence.md), [0044](./0044-native-workbench-and-editor.md) and [0057](./0057-execution-targets-and-remote-boundaries.md). Evidence: [assessment](../roadmap/remote-development-assessment.md).

## Context

A folder can live in a WSL distribution, on another computer or in a container. [ADR 0057](./0057-execution-targets-and-remote-boundaries.md) named the roles and left the main question open: do only the tools run there, or the whole workspace? Sorite today reads, watches, searches and indexes local files, and starts tools beside them.

## Decision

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

## Questions put to the owner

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

## Owner decision (2026-12-26) {#owner-decision-2026-12-26}

The architecture above is accepted, and an experimental WSL slice is approved (P4-039A).

| | Decision |
|---|---|
| R1 | The existing shared core runs where the files are. Window, unsaved text, credentials, AI provider calls and consent stay on the person's machine |
| R2 | The person's own `wsl` and `ssh` programs. No listener, no authentication of Sorite's own |
| R3 | A separate workspace host program without a window is approved **for the experiment** |
| R4 | WSL first: one real task and one language server |
| R5 | Attaching a debugger to any other computer stays restricted |
| R6 | Remote Docker connections and wider remote execution stay separately gated |

Conditions:

- **One protocol, versioned and independent of the transport**, for WSL, SSH and containers. No separate implementation for each.
- The slice includes document changes checked against a revision, cancellation, recovery after a lost connection, version negotiation, and trust for each target.
- An operation that is not available remotely is refused. It never runs here instead.
- The slice is placed so that it does not hold up the reliability and acceptance work of Phase 4.
- The slice is built as an experiment outside every product build ([P4-039A](../roadmap/phase-4-validation.md#p4-039a)).
- Checks on physical machines stay outstanding under [ADR 0098](./0098-verification-policy-and-frontend-roles.md) and FINAL-000.
