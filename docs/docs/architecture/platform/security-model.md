---
title: Platform security model (proposed)
sidebar_label: Security model
---

# Platform security model

:::info[Status]

Accepted in [ADR 0053](../../adr/0053-caller-identity-and-access-classes.md) and [ADR 0055](../../adr/0055-extension-platform.md). **Existing**: workspace trust, epochs, the anchored reader, process supervision and AI grants (older, [security and workspace trust](../security.md)); caller identity, access classes and the audit log (PF-005); per-installation grants with native consent (PF-013); approval of declared adapters (PF-014); one redaction module and one outbound client (PF-012); the AI interop seam (PF-015). **Open**: containment for executable extensions (no runtime selected) and the licensing questions below.

:::

Opening Sorite to third parties adds three kinds of actor the current model does not name: extensions, AI agents with contributed tools, and remote hosts. The model stays the same in principle: everything outside the core is untrusted input, every call is authorised and then re-checked, and the user approves anything that executes, leaves the machine or changes files.

## Trust boundaries

```mermaid
flowchart TB
  subgraph T[Trusted computing base]
    core[Core and platform host]
    fp[First-party providers, statically linked]
  end
  fe[Frontends<br/>untrusted for permission decisions]
  t0[Declarative extensions<br/>untrusted data]
  t1[Declared adapters<br/>user-installed programs]
  t2[Executable extensions<br/>untrusted code]
  t3[Isolated custom views<br/>untrusted content]
  ag[AI agents and model output<br/>untrusted text]
  ext[External processes:<br/>servers, adapters, tasks, VCS]
  ws[(Workspace content<br/>untrusted until trusted)]
  rh[Remote workspace host<br/>separate machine]
  fe -- validated commands --> core
  t0 -- strict parse, limits --> core
  t1 & t2 -- registry calls, access check --> core
  t3 -. messages to its own extension only .-> t2
  ag -- tool calls, access check --> core
  core -- trusted root only, supervised --> ext
  core -- anchored reads --> ws
  core <-- bounded, validated --> rh
```

| Actor | Trust | What it can reach | Enforced by |
|---|---|---|---|
| Core, platform host | Trusted | Everything | Code review, `unsafe` forbidden, dependency policy |
| First-party providers | Trusted, statically linked | Their subsystem context and the registries. Not other subsystems' state. | Rust visibility after the ownership change; the metadata test for crate rules |
| Frontends | Untrusted for decisions | Validated commands and queries; they cannot assert workspace, trust or editor context | Existing: the core recomputes context; size, queue and schema limits; contract digest |
| Declarative extensions | Untrusted data | Nothing; the host interprets their data | Existing: strict manifests, limits, linear-time patterns |
| Declared adapters | A user-installed program | Whatever the user's account can. Started only in a trusted root, after consent that names the resolved program; a changed program, path or launch asks again (PF-014) | Trust, consent, program identity, supervision |
| Executable extensions | Untrusted code | Only registry calls their permissions allow | Access check in the core; containment depends on the runtime |
| Custom views | Untrusted content | A message channel to their own extension | Isolation of the surface; content policy |
| AI agents and model output | Untrusted text | Only tools and queries the run's grant allows | Access check; approvals; proposals |
| External processes | Run with the user's privileges | The machine | Workspace trust; minimal environment; owned process trees |
| Workspace content | Untrusted until the root is trusted | Nothing by itself | Existing: restricted by default |
| Remote workspace host | A different machine | What the platform host sends per call | Per-call authorisations; bounded, validated replies |

## Fault isolation is not sandboxing

These are different claims, and the interface and documentation must say which one applies.

| Mechanism | Contains a crash or hang | Contains privilege |
|---|---|---|
| Declarative data | Yes | Yes |
| A separate process | Yes | **No.** It has the user's privileges unless an OS sandbox is added. |
| A separate process inside an OS sandbox | Yes | Yes, to the extent the sandbox is configured, per platform |
| An in-process capability runtime | Depends on the runtime's correctness and limits | Yes, to the host functions exposed |
| Code in the workbench page | No | No |

Rules:

- Consent text states the real containment. A declared adapter or a process-based extension is presented as "runs with your permissions", as language servers are today.
- Sandboxing is never implied by the word "isolated".
- The WebKitGTK web-process sandbox (Existing) protects the page, not extensions.

## Extension identity and package integrity

| Concern | Requirement | Status |
|---|---|---|
| Identity | One id format, `publisher.name`. An id is a security principal: permissions and grants attach to it. | Existing (PF-013): grants attach to the installation (`InstallId`) |
| Namespace | Built-in ids move to `sorite.*`; that prefix is reserved and refused for third-party packages | Existing (PF-013); no aliases since the 2026-12-17 hard rename |
| Integrity | A package lists a hash for every file; verified on install and on load; a mismatch disables the extension and says why | Proposed (P4-035) |
| Authenticity | A signature field exists in the package format from the first version; verification needs publisher keys and a trust list | Open; needs the owner's approval |
| Updates | Explicit; an update that adds permissions or changes the publisher needs consent again; versions are pinned in settings | Partly existing: an update keeps grants only for unchanged permissions (PF-013). Pinning and the update flow: P4-035 |
| Revocation | A local revocation list (ids, versions, hashes) checked at load. Where the list comes from is a distribution decision. | Open |
| Workspace-supplied extensions | Never loaded. A workspace may only recommend ids. | Existing rule, kept |

## Permission enforcement

- **One enforcement point.** The access check sits inside the registries (as built: `ide_core::access`, PF-005; see [shared contracts](./shared-contracts.md#as-built-pf-005)). There is no other entry to the core for an extension or an agent.
- **Authorise, then re-check.** An authorisation names the caller, class, root and epoch, and is checked again before a result is applied or returned (Existing pattern).
- **The more restrictive permission wins.** A command invoked by an extension runs with the intersection of the extension's permissions and the command's requirements.
- **Two axes.** Workspace trust says whether this root may run code or share content. The caller's permissions say what this extension or run may do. Both must hold.
- **Deny by omission.** The list of things no permission grants is published: reads outside workspace roots, unreviewed writes, arbitrary shell, trust or security settings, other extensions' data, provider credentials.
- **Stored outside the workspace**, like trust decisions, and bound to epochs.

## Resource exhaustion

| Vector | Control |
|---|---|
| Slow or hung handler | Deadline on every call; cancellation; a time-out is a typed error |
| Call flooding | Per-caller concurrency and rate limits at the registry; the owner queue stays bounded (Existing: 256 slots, payload cap) |
| Large inputs or outputs | Per-entry budgets; over-limit is refused, not truncated silently |
| Memory growth | A per-extension limit where the runtime can enforce it; otherwise supervision by process-tree accounting and stop on breach |
| Restart loops | Backoff and a restart limit, then disabled with a notice |
| Too many active extensions or services | A global cap; the longest-idle eligible one is stopped first (Existing policy for language servers) |
| Event storms | Invalidations are coalesced and capped per turn (Existing) |
| Start-up cost | Registration is data only; no extension code at start-up |

## Prompt injection

Model output and everything a model reads are untrusted text.

| Path | Control |
|---|---|
| Repository content steers the model | Existing: content is framed as data; nothing a model says is executed; changes are proposals; privileged calls need approval of the exact plan |
| A contributed tool's **description or schema** carries instructions | Treated as untrusted: length-limited, attributed to its contributor in the plan the user approves, unable to alter any other tool's class or authorisation |
| A contributed tool's **output** carries instructions | Framed and bounded like repository content; attributed in the transcript |
| A tool with a misleading name shadows a built-in | Ids are qualified by publisher; `sorite.*` is reserved; the plan shows the origin |
| A model asks for a more powerful tool | A tool's class is assigned by the host from registration; approval prompts show the class and origin |
| A file or a tool's answer imitates the marks Sorite puts around context, tool output or reviewed project files | Those marks are made harmless wherever they occur in such text, however they are written (`ide_ai::framing`, P4-041) |
| An external agent over an adapter | Same access check, limits and approvals as the built-in loop |

## Data exfiltration

| Path | Control |
|---|---|
| Content to a model provider | Existing: external sharing permission, sealed preview, scoped grants, redaction, HTTPS, no redirects |
| Events as a side channel | Invalidations carry identity only; subscriptions are limited to what the caller could query |
| An extension reads and sends content | Reads need `workspace.read` inside granted roots through the anchored reader; network needs `network:<host>`; both are shown at consent. Content read by an extension is subject to the sharing permission when it leaves the machine. |
| Network requests | **One outbound client** (`ide_process::outbound`, PF-012) for AI providers, schema downloads and toolchain downloads: HTTPS only (plain HTTP only to a loopback server the person configured), no credentials in URLs, no automatic redirects, credential headers dropped when a followed redirect changes host, optional refusal of private addresses, caller time limits, environment proxy settings. Every request is listed in the `network` output channel (purpose, caller, host, bytes, outcome; never a body). `deny.toml` refuses a second HTTP client crate (Tauri's own `reqwest` is allowed only as Tauri's), and a test fails if any other code builds one. |
| Secrets in output | **One redaction module** (`ide_process::redaction`, PF-012) at the boundaries: process output shown or logged, text entering model context, errors crossing to a frontend. Callers pick a profile (log, user interface, model context), which changes only the marker. |
| Environment variables to child processes | The allowlist is a generic base plus what the launching provider declares for that launch |
| A contributed AI tool | Receives typed input only; cannot see the conversation, grants or credentials |
| An interoperability adapter (PF-015) | Data-only traits, no handle to the core. An external agent acts only as the `Caller::Agent` the host gives its run: capability calls through the access check, changes as proposals only the person approves, at most 16 requests a turn, nothing taken after cancellation. An external tool receives arguments only when the folder allows sharing; its output and descriptions are framed, bounded, untrusted data. Tested with synthetic adapters; no real adapter ships. |
| A remote host | Receives only what a call needs; never standing permissions or stored secrets |

:::warning Redaction is not a guarantee
Redaction matches patterns: private key blocks, URL user information, `Authorization` and bearer values, well-known token formats and values assigned to secret-named keys. A secret in an unknown format, split across lines or encoded is not found. A private key is removed whole, also when it arrives one line at a time or its first or last line was cut off; a piece from its middle alone is not recognised. It reduces accidental exposure; the sharing permission and the sealed preview remain the controls for what leaves the machine.
:::

## Frontends

- A frontend can call a large validated surface (181 bridge commands today). Extension code must never run with that surface.
- Extension interfaces are data rendered by first-party components. Custom content runs in an isolated surface that can only message its own extension.
- Trust, sharing, AI approvals and extension consent are confirmed outside any web content (Existing invariant: native dialog or core rule).

## Custom content and preview surfaces

"WebView" is not a security boundary by itself. Four different things are easily confused, and each surface must say which one it is.

| Kind | What it is | What it protects | What it does not |
|---|---|---|---|
| **In-process WebView control** | A web view embedded in the application process (WKWebView and WebView2 run their content in helper processes; WebKitGTK does too, under its own sandbox when enabled) | The application from a renderer crash; first-party content from the page only as far as the injected interface is narrow | Nothing by configuration alone. A page with a broad bridge has the application's authority. |
| **Browser subprocess** | The engine's own renderer and network processes | Memory safety faults in the engine; some OS-level restrictions that differ by platform and version | It is the engine's boundary, not Sorite's: Sorite cannot extend or audit it and must not claim it as its own sandbox. |
| **Isolated preview host** | A separate Sorite-supervised process that owns a web view and talks to the platform host over a narrow, typed, bounded message channel | The platform host's memory and authority from anything the content does through the web view's interface; a crash or hang is contained and the host can be killed | It is fault isolation plus a narrow interface. Without OS restrictions the process still has the user's file and network access if the engine is exploited. |
| **Enforceable sandbox** | OS-level restriction of a process: no file access outside a grant, no network unless granted, no process creation, applied by the operating system (namespaces and seccomp, App Sandbox, AppContainer or restricted tokens) | The user's files, credentials and network from code that has fully compromised the process | Availability differs by platform; each platform needs its own verification. |

Rules:

1. **First-party trusted content** (Markdown preview of a trusted workspace with scripts disabled, documentation, built-in views) may use an in-process control with no bridge beyond a typed message channel.
2. **Workspace-controlled content** (a preview of files from an untrusted root) is rendered with scripts and network disabled, or in an isolated preview host. It is never given a command surface.
3. **Untrusted extension content** (Tier 3 custom views) must run behind an **enforceable** boundary on **every** supported platform: an isolated preview host with OS restrictions, a unique origin per view, no ambient network, no access to other views, and only declared typed messages to its own extension. Where a platform cannot provide an enforceable boundary, Tier 3 content from untrusted extensions is not available on that platform, and the product says so. It is never silently run with a weaker boundary.
4. **The Wayland fallback** allowed by ADR 0044 (a preview in its own window when embedding is not possible) changes presentation only. The boundary rules above apply unchanged.
5. Consent, trust, sharing and approval prompts are never drawn by any of these surfaces.

**Reconciled with the native frontend plan** (owner requirement). ADR 0044 and its queue say the same thing in their own words: untrusted extension content keeps an enforceable boundary on every platform, and a separate preview window on Wayland is an acceptable presentation fallback. The two models are one rule set: this table defines the terms, NF-021 and NF-022 build the surfaces, NF-025 and P4-041 review them. Containment is never weakened to fit an embedding limitation; if a platform cannot embed a contained surface it shows it in a separate window, and if it cannot contain it at all the feature is unavailable there.

Which mechanism provides the enforceable sandbox on each platform is not chosen here. The mechanisms each platform offers (Landlock, seccomp and namespaces on Linux; App Sandbox on macOS; AppContainer and job objects on Windows), what each restricts and what Sorite has verified so far are listed in the [runtime evaluation](../../roadmap/extension-runtime-evaluation.md#operating-system-mechanisms). It was evaluated in PF-003 with the executable runtime (the candidates share mechanisms), built in the native frontend queue (preview host NF-021, extension web panels NF-022), reviewed in NF-025 and hardened in P4H-013. Built for first-party previews (NF-021): the native workbench's Markdown preview runs in an isolated preview host whose WebKitGTK web processes are under bubblewrap and seccomp, verified before content loads, on Linux only ([preview host](../preview-host.md)). Existing: the WebView workbench carries a pinned Wry sandbox patch on Linux ([ADR 0028](../../adr/0028-rendering-runtime-independence.md)); that is evidence that one platform's mechanism works, not a cross-platform guarantee.

## Licensing questions for the owner or counsel

:::warning[No licensing commitment is made here]

The project is AGPL-3.0-or-later with a contributor agreement and commercial relicensing constraints. The points below are questions. This specification does not answer them and no package may assume an answer.

:::

1. Under each candidate execution model (a process speaking a protocol, an in-process module runtime, an isolated view), is a third-party extension a separate work or a derivative of Sorite? Does the answer differ for a first-party SDK library that extensions link?
2. Under what licence would the SDK, the contract descriptions, the manifest schema and the sample extensions be published? Does a more permissive licence for them fit the relicensing plan?
3. May extensions be proprietary? May they be distributed with Sorite?
4. Which licences are acceptable for a candidate runtime and its dependencies, given AGPL and relicensing (the frontend investigation raised the same question for a toolkit)?
5. What contributor terms apply to extensions hosted in the main repository as opposed to elsewhere?
6. If a registry is ever operated: terms for publishers, takedown and revocation, and liability. Not planned; listed so that the package format does not prejudge it.
7. Bundled third-party grammars, schemas and adapters: provenance and licence recording (Existing practice for schemas in `ide-schemas`).

The owner has recorded all seven questions for later review. What each answer would change technically (which candidates suit proprietary extensions, whether the Wasmtime licence needs an exception, where samples live) is tabled in the [runtime evaluation](../../roadmap/extension-runtime-evaluation.md#licensing-questions-and-what-each-answer-changes); no answer is assumed. The design objective is an ecosystem that can include open-source and proprietary extensions and a separately usable SDK where legally appropriate; that is an objective, not a commitment, and no SDK licence is selected without separate approval.

## Follow-ups before production acceptance

Recorded by the owner at the [PF-016 checkpoint](../../roadmap/phase-3a-validation.md#owner-decisions-2026-12-11); each needs an explicit resolution before production acceptance. Workspace trust, permission and approval boundaries stay as they are meanwhile.

1. **Executable identity.** Declared adapters are identified by a SHA-256 of files up to 4 MiB and otherwise by size and modification time (PF-014). Replace the size-and-time fallback with stronger identity verification appropriate to the threat model.
2. **Extension provenance.** Verify the provenance of a whole extension package, not only its manifest.
3. **Contract major versions.** `ProviderHeader::admit` admits a provider at any version no newer than the host's. Review compatibility across major contract versions instead of assuming an older major is compatible.

## Residual risks stated plainly

- Until an OS sandbox or capability runtime exists, any extension that runs code and any declared adapter has the user's privileges. Consent and supervision reduce the risk; they do not remove it.
- Redaction is a heuristic (Existing limitation).
- A trusted workspace can run arbitrary code through its own tooling, as in any IDE (Existing limitation).
- Identity and revocation are Open, so no distribution beyond local packages should be offered before they are decided.
