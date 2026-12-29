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
- Decisions are checked at the **actual scope** of the work (a server's root, a task's working folder, a debug program, each shared file). Anything that runs at a folder is refused if a folder below it is restricted, because tools are not sandboxed. A child's grant does not apply while a restricted parent is open. See [ADR 0011](../adr/0011-trust-decisions-and-permission-epochs.md#scope-checks-hardening-004).
- Folders are identified by their canonical path. Opening a folder through a link uses the real folder's decision; if the path cannot be resolved the folder does not open.
- A grant is saved before it takes effect: if saving fails, nothing is trusted. A revocation takes effect at once even if saving fails, and the error says it will not survive a restart.
- An unreadable, corrupt or newer-format trust file means every folder is restricted and sharing is off. Grants are refused and the file is left untouched for the user to inspect. Version 1 files (`trusted = [...]`) are read and upgraded on the next change.

### Several folders in one workspace

A workspace can hold several folders (*roots*). Each root keeps its own decisions; one root's grant never covers another. See [ADR 0030](../adr/0030-multi-root-workspaces.md).

- A path belongs to the **deepest root** that contains it, after links and `..` are resolved. Its language server, tasks, terminal, debugger and AI sharing are checked against that root.
- Every root has its own **epoch**. A decision bumps the epochs of the roots it can affect (that folder, its ancestors and descendants), so revoking one root stops only that root's work.
- A root nested in, or containing, an explicitly restricted folder stays restricted there: the scope rules above apply across roots.
- Removing a root stops its services, tasks, terminals and debugger and closes the documents only it owned. Other roots keep running.
- Saved workspace files (`*.sorite-workspace`) list folders only, never trust or sharing.

### Services {#services}

A connection to a service, such as a container engine, can be as powerful as an account on the computer it runs on. So workspace trust does not cover it, and it does not replace workspace trust:

- The person allows each connection, for looking, changing, removing or running code separately. Extensions, workspaces and AI cannot.
- The permission is for one installation of the extension, one computer and one endpoint. When the connection leads somewhere else, Sorite stops using it and asks again.
- A project can suggest a connection and nothing more.
- Secrets are in the credential store and reach the provider for one call.
- An extension can run only the commands it declares, with the address the person allowed and a clean environment. Terminals and runs in a service end with the permission.
- A shared run configuration can name a connection and what to do there. It runs only in a trusted folder, and only as far as the person allowed that connection.

How each part works and its limits: [services](./platform/services.md#access).

### Authorisation and revocation

Work that needs a permission asks the core for an authorisation when it starts and checks it again before applying results. Any permission change or workspace switch increases a *permission epoch*, which invalidates every earlier authorisation. Authorisations name their owning root and carry that root's epoch, so a change to another root leaves them valid.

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
| Malicious extension | Manifests are declarative; regexes are linear time and size-limited; themes cannot restyle chrome. | Misleading command titles; no signing or marketplace review yet. |
| Repository advice on extensions | `.sorite/extensions.toml` can only name profiles and extensions; unknown keys refuse the whole file. It is shown as the repository's, and turning on, permissions and downloads stay with the person ([ADR 0114](../adr/0114-extension-profiles.md)). | A name can still persuade someone. |
| Malicious extension package | Read within fixed bounds before anything is written; portable names only, no links, no execute permission; what it adds and asks for is shown in a native prompt first; another package never inherits permissions by name ([ADR 0113](../adr/0113-local-extension-packages.md)). | The digest shows a package is complete, not who made it. |
| Child processes leaking secrets or outliving the IDE | Minimal allowlisted environment with secret-named variables dropped; whole process trees owned and reaped ([process supervision](./process-supervision.md)); redacted stderr. | Daemons that leave their tree; allowlisted proxy URLs may embed credentials. |
| Untrusted language-server output | Positions clamped, stale versions dropped, unknown server requests rejected, bounded stderr capture. | Servers run with full user privileges; they are not sandboxed. |
| Data loss | Content-checked atomic saves anchored to the parent folder; overwrite only of an acknowledged external version; a version that cannot be identified is kept, never deleted ([ADR 0010](../adr/0010-safe-document-persistence.md)); confirmation before reload, close or quit discards work. | Outside Linux and macOS (or without filesystem exchange support), a writer racing the final rename can lose its change. |
| Local copies of files outside the workspace | Local history is opt-in per folder, stored in the user config directory with private permissions (`0700`/`0600`), never copies secret or generated files, never uploads, is bounded and can be cleared ([local history](./history-and-file-operations.md)). | Copies persist until they expire or are cleared; other processes of the same user can read them. |
| Leaking code or secrets to AI providers | User-initiated requests, exact preview sealed to the approval, single-use scoped grants, one outbound path policy (nested sharing decisions, built-in ignored and secret files, `[ai] exclude`), redaction of context and agent tool results. HTTPS for remote endpoints, no redirects, keys redacted. | Redaction is a heuristic and `.gitignore` is not read until Phase 3; the user decides. |
| Credential exposure | Secrets go into one [credential service](./credentials.md) over the system's store. An AI key can also be in an environment variable; no task, tool or debugger gets that variable, whatever it is called, and the settings can move the key into the store. Files that hold secrets leave nothing of their text in the search index. Redacted from debug output; no logging of request bodies. `secret_scan` reads the whole log and every stored file after a session with four secrets. | An environment variable, and an unlocked credential store, can be read by other programs of the same user. |
| A repository's own Git configuration | Reading switches off everything in it that names a program ([list](./version-control.md#threat-model-and-trusted-invocation-policy)). `untrusted_folder` opens every file of a hostile folder and runs every command without permission: nothing of it is started. | See the list for what is left. |
| Plugins of a tool in a folder that everyone can write to (Docker before 29.2 on Windows, CVE-2025-15558) | The program of a service gets the folder of installed programs in place of `ProgramData`. | Plugins that an administrator installed do run. They are as trusted as the tool. |
| Command injection through task settings | Tasks are argv, never shell strings; programs come from absolute `PATH` entries or paths inside the workspace; folders must be inside the workspace. | A trusted project's own build scripts can do anything. |
| Path tricks | Paths resolved and pinned at open; saves refuse targets or folders that became links; exclusive random temp files; reads refuse links, pipes and devices; symlink cycles not followed. Shared and searched content goes through the [workspace-anchored reader](#workspace-anchored-reads). | Hard links are split by a save. A hard link inside the folder to an outside file is read like any file. Outside Unix, a parent folder swapped and restored between two checks is not detected. |
| Tampered or hostile tool downloads | Managed installs ([toolchains](./toolchains.md#installation-as-built)) need a native confirmation naming the host, or consent the user remembered for that source; sources are off by default. HTTPS on the catalogue's host only, redirects checked by hand, no credentials or cookies. A pinned SHA-256 (plus the vendor's SHA-512 or checksum list) with no override. Archives are unpacked by Sorite's own bounded reader: no `..`, absolute or drive paths, links only inside and made last, no hard links or devices, no set-ID bits, size and ratio limits. Nothing is run, and nothing outside Sorite's folders is written. | No vendor signature (GPG, Authenticode) is checked yet; the pinned hash is the trust anchor, so a compromised catalogue update would be trusted. |
| Another user of the same computer plants files or reads copies | On Linux `/tmp` belongs to everybody. Programs are started, and copies and names that can be guessed are kept, only in folders that belong to the person and that nobody else can enter ([below](#shared-temporary-folder)). | A project that itself lies in a shared folder is the person's choice: its tools read settings from the folders above it. |
| Hostile Markdown in a preview (native workbench) | Rendered only in a separate [preview host](./preview-host.md) whose web processes run under bubblewrap and seccomp, checked before any content loads (refused otherwise). Scripts, network, images, frames and forms blocked by the content policy; navigation refused; one bounded, typed channel to the workbench, which ends the host on any violation; no secrets in the host's environment. | The host itself runs as the user. Windows and macOS have no preview yet; a WebKit flaw that escapes the sandbox is out of reach of these measures. |
| Hostile text in the native workbench | File text, names, tool output and provider replies are drawn as glyphs only (editor view and bounded one-row labels); no script engine in the process; fonts never come from a workspace. Text, label, preview channel and scheme handler fuzzing in CI ([NF-025](../roadmap/native-frontend-validation.md#nf-025-security)). | Shaping and rasterising run in the main process, outside any sandbox; the font stack contains `unsafe` that was counted, not reviewed. |
| Hostile extension with code of its own (experimental, in **no product build**) | Runs in an interpreter in a process of its own, which gets no file, network, variable or program. Its requests become registered capabilities with the extension as the caller. Message size, memory, processor time, call length, requests and text about faults are limited, and going beyond ends the process. On Linux, Landlock and seccomp hold the process as well, tried with machine code in place of the interpreter ([EM-016C](../roadmap/extension-management-validation.md#em-016c)). | Windows and macOS have no second layer, so nothing starts there. A flaw in the kernel is out of reach. The program's own file is not compared with a digest. |
| Hostile clipboard pasted into a terminal | Bracketed paste when the program asks for it; no end-of-paste marker survives in the pasted text, however nested. | Without bracketed paste, each pasted line runs as typed, as in any terminal. |
| Dependencies | `cargo deny` checks advisories, licences and sources in CI, for the workspace, the preview host, the extension host and the WebView app. | Advisory databases lag new issues. Native dependencies (text, windowing, GPU) are updated by the project, not by the operating system. |

## Native workbench

The native workbench ([ADR 0044](../adr/0044-native-workbench-and-editor.md)) runs in the same process as the core, so there is no page bridge to defend. What it keeps from the WebView workbench, and how, is mapped protection by protection in the [NF-025 review](../roadmap/native-frontend-validation.md#nf-025-security). In short:

- **No caller claims.** The frontend never says who is asking; the core sets the user caller at its entry.
- **Confirmations** are first-party modal dialogs worded by the code that asks, with the safe answer focused, one at a time, and refused in unattended runs. Contributed views, previews and panels cannot draw over them or take their keyboard, and extension themes cannot restyle chrome.
- **Web content** (Markdown previews, extension panels) runs only in a separate host process behind a typed, bounded channel, with WebKit's sandbox checked first; the host serves its one page at one exact address, with its content policy on every answer.
- **Untrusted text** is bounded: labels are one row of at most a fixed number of glyphs; drops open at most 32 files and refuse pipes and devices.
- **No `unsafe`** in the project's native frontend crates.

## How processes are kept apart {#process-separation}

Sorite does not claim that a tool of a trusted workspace is in a sandbox. What each kind of process is held by:

| Process | Linux | macOS | Windows |
|---|---|---|---|
| Language servers, tasks, debuggers, Git | Own process group; own list of variables | The same | Job that ends with Sorite; own list of variables |
| Programs of agents | A supervisor of their own, limits, cgroup where one is offered | Not offered: containment is not shown there | Job with limits |
| Preview host | bubblewrap and seccomp, checked first | No preview | No preview |
| Extension code (no product build) | Interpreter, Landlock and seccomp | Does not start | Does not start |

Looked at in P4H-013 for every tool Sorite starts:

| Option | Result |
|---|---|
| Namespaces, Landlock, macOS `sandbox-exec`, Windows AppContainer for language servers and builds | Not used. They write to the project, to caches that all projects share (`~/.cargo`, `~/.nuget`, `~/.m2`) and start any tool of the project. A rule that lets them work allows nearly everything, and anything narrower breaks them |
| No new privileges (`no_new_privs`) | Not used. Tasks may use `sudo`, and rootless containers need programs with extra rights. Setting it for a child needs `unsafe` or one more program in between |
| Hiding Sorite's memory and variables from other programs of the same user (`PR_SET_DUMPABLE`, Linux) | Not used. The system's file dialogs identify a program through the same files, so they could stop working; this was not tried. A program of the same user can read the open credential store anyway |
| A user of its own for tools | Not used. It needs an administrator, and the files would belong to someone else |
| Fewer variables | **Used**: a variable the settings name as an AI key is withheld from everything but a terminal |

A folder you do not trust stays restricted: then none of these programs start.

## The shared temporary folder {#shared-temporary-folder}

On Linux every user of a computer can write in `/tmp`. Two things follow, both found in the [P4-041 review](../roadmap/phase-4-validation.md#p4-041):

- **Tools read settings above the folder they run in.** `rustc` looks for `rust-toolchain.toml` in every folder up to the root, Yarn for `.yarnrc.yml`, Cargo for `.cargo/config.toml`, .NET for `Directory.Build.props`. Such a file can name a program that is then run.
- **A name that can be guessed can be taken first.** Whoever makes the file owns it and can change it after Sorite looked.

| What | Where |
|---|---|
| Programs that belong to no project (`rustc --version`) | Started in `/`, which only the administrator can write (`ide_process::neutral_folder`) |
| Copies of a project or a file that a tool works on, recordings, reports and answers | A new folder in Sorite's cache folder, for the person only, deleted afterwards. What a crash leaves behind goes after a week (`tool_runs::private_folder`) |
| Scripts, reports and built programs with names known beforehand | `sorite-<user>` in the temporary folder. It is used only while it belongs to the person and nobody else can enter it; otherwise a new one is made (`support::private_temp_dir`) |
| An empty browser profile, a service program's empty settings, a list for Git | The temporary folder, under a random name, for the person only |

`nothing_runs_in_a_folder_that_everybody_can_write` lists every product file that uses the temporary folder, with its reason, and fails when one is added. macOS and Windows give each user a temporary folder of their own.

## Workspace-anchored reads

Content that leaves the editor or is gathered in bulk is read through one shared reader (`ide-core` `workspace_fs`): AI file attachments, agent `read_range`, `list_files` and `search_text`, files planned by an AI edit, Find in Files and the quick-open list. Opening a file the user picked is not restricted this way; the user may edit any file they can read.

- **Lexical resolution.** A path is taken relative to the workspace root. `..`, absolute paths elsewhere and drive prefixes are refused. An absolute path that spells the root differently (macOS `/var` for `/private/var`, a Windows short name such as `RUNNER~1`) is matched by canonicalising its ancestors, shortest first, until one is the root; everything below that stays lexical.
- **No links anywhere.** No component is followed through a symbolic link or reparse point, including parent folders and links that point back inside the folder.
- **Regular files only, bounded.** Special files are refused before they are opened; a file is opened non-blocking in case it was swapped for a pipe. At most the configured number of bytes is read, whatever the metadata claims, and a file that changes during the read is refused.
- **Bounded traversal.** Listings count every entry they look at (folders and skipped entries too), limit depth and entries kept per folder, and check cancellation or the deadline for every entry.
- **Open documents** are shared as edited only under the exact path they were opened with, and only while that path is still reachable without links.

| Platform | How parent folders are protected |
|---|---|
| Linux, macOS, other Unix | Each component is opened relative to its already open parent (`openat` with `O_NOFOLLOW`). A parent swapped for a link after it was opened has no effect. |
| Windows and others | Each component is checked for links and junctions before the open and again after the read. A swap that is undone between the two checks is not detected. |

Provider discovery (manifests, SDK and virtual-environment probes), debugger source hashing and prediction read local files for local use only; they are not shared. Debugger hashing and prediction use the bounded, no-link single-file reader.

:::warning[Process isolation is not sandboxing]

Language servers run as separate processes for fault isolation. They have the same privileges as the IDE. The same will be true of the planned out-of-process extensions until OS sandboxing is added.

:::

Report vulnerabilities as described in [`SECURITY.md`](https://github.com/rowan-smith/legendary-rotary-phone/blob/main/SECURITY.md).
