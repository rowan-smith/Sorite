---
title: Security and workspace trust
---

# Security and workspace trust

## Workspace trust

Opening a folder must never run its code. Many developer tools do: rust-analyzer runs `build.rs` scripts and procedural macros, other servers run project plugins.

| | Restricted (default) | Trusted |
|---|---|---|
| Browse, open, edit, save | Yes | Yes |
| Syntax highlighting, bundled/user extensions | Yes | Yes |
| Language servers | **No** | Yes, per profile |
| [Tasks and terminals](./tasks.md) | **No** | Yes, on request |
| Workspace extensions | Not implemented | Not implemented |

### Permissions

Each folder has two independent permissions:

| Permission | Covers | Default |
|---|---|---|
| **Workspace execution** (trust) | Language servers, tasks and terminals, and later debug adapters | Denied |
| **External sharing** | Sending folder content to AI providers; every request is still previewed | Allowed |

- Decisions are made by the user (banner, **Workspace** menu or palette) and stored in `<config>/trust.toml`, never in the folder. Trusting shows a warning that trusted tools run with your permissions.
- For each permission, the **nearest folder with an explicit decision wins**. A restricted child overrides a trusted parent; siblings are unaffected; a child under a restricted parent is trusted only by trusting that child. The status bar shows whether the state is explicit, inherited or the default.
- Folders are identified by their canonical path. Opening a folder through a link uses the real folder's decision; if the path cannot be resolved the folder does not open.
- A grant is saved before it takes effect: if saving fails, nothing is trusted. A revocation takes effect at once even if saving fails, and the error says it will not survive a restart.
- An unreadable, corrupt or newer-format trust file means every folder is restricted and sharing is off. Grants are refused and the file is left untouched for the user to inspect. Version 1 files (`trusted = [...]`) are read and upgraded on the next change.

### Authorisation and revocation

Work that needs a permission asks the core for an authorisation when it starts and checks it again before applying results. Any permission change or workspace switch increases a *permission epoch*, which invalidates every earlier authorisation.

```mermaid
sequenceDiagram
  participant U as User
  participant C as Core
  participant S as Language server / AI job
  C->>C: authorize(permission) at dispatch
  C->>S: start work
  U->>C: restrict folder
  C->>C: epoch + 1, stop services, cancel requests
  S-->>C: late result
  C->>C: dropped (stale epoch or detached service)
```

- Revoking execution stops the folder's language services, clears their diagnostics and drops outstanding requests and late results. It also fails queued tasks, kills running task trees and closes terminals.
- Turning sharing off, switching folder, or changing trust cancels a running AI request and makes an open preview stale. See [AI grants](./ai.md#permissions-and-grants).

:::note[Process clean-up]

Revocation stops services immediately, but full process-tree termination and per-process generations come with process supervision (Phase 2 task 003).

:::

- Files outside the open folder never start language servers.

## Threat model

| Threat | Mitigation in the MVP | Residual risk |
|---|---|---|
| Malicious repository runs code on open | Restricted by default; servers, tasks and terminals only after explicit trust, and tasks only when the user runs them; trust re-checked when a task starts. | A trusted repository can run arbitrary code through its tooling, as in any IDE. |
| Repository changes IDE settings or extensions | Settings, profiles, trust and extensions come only from the user config directory. | Anyone who can write the user config directory controls the IDE. |
| Malicious extension | Format 1 is declarative; regexes are linear time and size-limited; themes cannot restyle chrome. | Misleading command titles; no signing or marketplace review yet. |
| Child processes leaking secrets or outliving the IDE | Minimal allowlisted environment with secret-named variables dropped; whole process trees owned and reaped ([process supervision](./process-supervision.md)); redacted stderr. | Daemons that leave their tree; allowlisted proxy URLs may embed credentials. |
| Untrusted language-server output | Positions clamped, stale versions dropped, unknown server requests rejected, bounded stderr capture. | Servers run with full user privileges; they are not sandboxed. |
| Data loss | Content-checked atomic saves; overwrite only of an acknowledged external version; confirmation before reload, close or quit discards work. | Outside Linux, a writer racing the final rename can lose its change. |
| Leaking code or secrets to AI providers | User-initiated requests, exact preview, single-use scoped grants, secret-pattern warnings, file name only. HTTPS for remote endpoints, no redirects, keys redacted. | Warnings are heuristics; the user decides. |
| Credential exposure | Keys only via environment variables; redacted from debug output; no logging of request bodies. | Environment variables are visible to other processes of the same user. |
| Command injection through task settings | Tasks are argv, never shell strings; programs come from absolute `PATH` entries or paths inside the workspace; folders must be inside the workspace. | A trusted project's own build scripts can do anything. |
| Path tricks | Paths resolved and pinned at open; saves refuse targets or folders that became links; exclusive random temp files; reads refuse links, pipes and devices; symlink cycles not followed. | Hard links are split by a save. |
| Dependencies | `cargo deny` checks advisories, licences and sources in CI. | Advisory databases lag new issues. |

:::warning[Process isolation is not sandboxing]

Language servers run as separate processes for fault isolation. They have the same privileges as the IDE. The same will be true of the planned out-of-process extensions until OS sandboxing is added.

:::

Report vulnerabilities as described in [`SECURITY.md`](https://github.com/rowan-smith/legendary-rotary-phone/blob/main/SECURITY.md).
