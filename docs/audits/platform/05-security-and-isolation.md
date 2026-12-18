# 05. Security and isolation

- Audit: Platform Architecture and Extensibility Audit (cross-cutting)
- Pinned commit: `31db36cf45f9bdaf9911dc76a7c47f4102c9c910` (branch `claude/project-thread-yyz7ay`)
- Method: read-only inspection of trust, permission, process and AI boundaries as they bear on extensibility. This is not a penetration test or a full security review; Phase 4 schedules one (P4-041).

## Answer first

Sorite's current security position is strong because almost nothing untrusted can run: extensions are data, AI is confined behind a data-only host, and workspace code runs only after explicit trust. The mechanisms behind that (per-root trust with epochs, authorisations re-checked before results apply, the workspace-anchored reader, process-tree ownership, epoch-bound AI grants, review before apply) are the right primitives for an extensible platform.

The platform does not yet have an **extension trust model**, because it has not needed one. Three things must be settled before any third-party logic runs, in any execution model:

1. who the caller is (caller identity on every contract call);
2. what a caller may ask for (a declared, user-visible permission set, checked against the access classes of 04);
3. what containment actually means (fault isolation is not a sandbox, and the documents already say so).

None of these blocks current phase work. All three block the first executable or process-launching extension format.

## Trust boundaries today

```mermaid
flowchart LR
  subgraph Trusted["Trusted: Sorite process"]
    Core[Core on the owner thread]
    Host[Tauri host and session host]
  end
  Page[WebView page<br/>sandboxed web process on Linux,<br/>treated as untrusted for decisions]
  WS[(Workspace files<br/>untrusted until trusted)]
  Tools[Language servers, tasks,<br/>debug adapters, terminals, Git<br/>full user privileges]
  Model[AI provider<br/>remote]
  Ext[(Extension manifests<br/>user config dir only, data)]
  Page -- "181 validated commands,<br/>size and queue limits" --> Host --> Core
  Core -- "anchored reads, no links" --> WS
  Core -- "only if root trusted;<br/>minimal environment" --> Tools
  Core -- "previewed, granted,<br/>redacted context" --> Model
  Ext -- "strict parse, limits" --> Core
```

| Boundary | Control | Evidence |
|---|---|---|
| Workspace to core | Restricted by default; nothing from the folder configures the IDE; settings, trust and extensions come only from the user config directory | [security.md](../../docs/architecture/security.md), [ADR 0007](../../docs/adr/0007-workspace-trust.md) |
| Core to tools | `Permission::WorkspaceExecution` per root; scope checks at the actual folder; epoch invalidation; whole-tree kill; allowlisted environment with secret-named variables dropped | `crates/ide-core/src/trust.rs`, `crates/ide-process/src/output.rs`, [ADR 0011](../../docs/adr/0011-trust-decisions-and-permission-epochs.md), [ADR 0012](../../docs/adr/0012-process-supervision.md) |
| Core to AI provider | `Permission::ExternalSharing`; sealed preview; scoped single-use grants; one outbound path policy; redaction; HTTPS, no redirects | `crates/ide-ai/src/permission.rs`, `service.rs`, `http.rs`; [ADR 0008](../../docs/adr/0008-ai-boundary.md), [ADR 0026](../../docs/adr/0026-ai-tools-and-agent.md) |
| Page to core | Page is untrusted for permission decisions (the core recomputes workspace, trust and editor context: `session.rs:3016-3042`); request size cap; bounded owner queue and payload bytes; `deny_unknown_fields`; contract digest; fuzzed IPC | `session-host/src/owner.rs` (`CHANNEL_CAPACITY`, `MAX_QUEUED_PAYLOAD_BYTES`), `src-tauri/tests/ipc_fuzz.rs`, [ADR 0033](../../docs/adr/0033-capability-and-command-contracts.md) |
| Page content | Strict CSP: `script-src 'self'`, `frame-src 'none'`, `object-src 'none'`, `connect-src` IPC only; frozen prototypes; WebKitGTK bubblewrap sandbox on by default with no silent fallback | `apps/desktop-web/src-tauri/tauri.conf.json`, `src-tauri/src/sandbox.rs`, [ADR 0028](../../docs/adr/0028-rendering-runtime-independence.md) |
| Extensions to core | Declarative only; unknown fields rejected; size, count and regex limits; linear-time regex; themes cannot restyle chrome; never loaded from the workspace | `crates/ide-extensions/src/manifest.rs`, [ADR 0005](../../docs/adr/0005-extension-execution-model.md) |
| Supply chain | `cargo deny` for advisories, licences and sources; a pinned, patched Wry with a recorded diff | `deny.toml`, `apps/desktop-web/patches/` |

## Findings

### S-1. The primitives are right and are applied consistently (strength)

Three properties are worth protecting through any redesign:

- **Authorise at dispatch, re-check at apply.** `Authorization` carries the permission, the owning root and its epoch (`crates/ide-core/src/session.rs:237`); late results from revoked work are dropped. Extensions and AI events must use the same proof, not a boolean checked once.
- **Data, not handles.** `ide-ai` receives `ContextItem` values and never a path it can open. The workspace-anchored reader (`ide-core/src/workspace_fs.rs`) is the single way content leaves the editor in bulk.
- **Propose, do not write.** All non-typing changes go through review.

### S-2. There is no caller identity (P1)

Every `Ide` method assumes its caller is the user's frontend. The AI path is distinguished only because it enters through `AiHost` and `ToolHost`. When a registry call can come from the user, a first-party feature, an extension or an AI agent, the access decision needs to know which. Without it, permissions can only be enforced at the outer boundary of each runtime, which is how confused-deputy bugs arise (an extension asks a first-party command to do what the extension itself may not).

Requirement for 04 D-1 and D-4: every registry invocation carries a caller (kind and id), and the access check uses the more restrictive of the caller's permission and the command's own.

### S-3. No extension permission model exists, and the manifest has no place for one (P1)

Covered structurally in 02 B-6. The security-relevant points:

- **Declared and visible.** Permissions must be declared in the manifest, shown before enabling, and stored outside the workspace like trust decisions (`trust.toml`).
- **Scoped like AI grants.** The `Grant` shape (workspace, epoch, operation, path scope, expiry) is a better starting point than a flat list of capability strings. An extension's grant to read the workspace should be invalidated by the same epoch bump that stops a language server.
- **Two axes.** Workspace trust says whether this folder may run code. Extension permission says what this extension may do. Both must hold. A trusted workspace must not imply a trusted extension, and the reverse.
- **Deny by omission, as the AI tools do.** `tools.rs` lists what deliberately has no tool. The extension API should publish the same kind of list.

### S-4. Process isolation is fault isolation; the documents say so and the design must keep saying so (P1 for any executable format)

[security.md](../../docs/architecture/security.md) states plainly that language servers have the IDE's privileges and that out-of-process extensions would too "until OS sandboxing is added". This honesty matters for evaluating runtimes:

| Model | Crash containment | Privilege containment | Notes |
|---|---|---|---|
| Declarative | Total | Total | Today |
| Declared protocol adapters (user-installed tools) | Process | None beyond the user's account | Same position as language servers today; acceptable only with workspace trust plus a one-time consent per tool |
| Out-of-process extension host | Process | None by default; an OS sandbox is separate work per platform (the WebKitGTK sandbox shows the cost: bubblewrap, namespaces, a preflight and a diagnostic path in `sandbox.rs`) | Must be presented to users as "runs with your permissions" until sandboxed |
| WebAssembly in process | Runtime trap, if the runtime is correct | Strong: only imported host functions are reachable | Puts a large runtime inside the trusted process; memory and CPU limits must be enforced by the embedder |
| Script in the workbench page | Weak | The page's own: it can call any of the 181 bridge commands | Would require per-extension frames; the CSP currently forbids frames (`frame-src 'none'`) |
| Native libraries | None | None | Rejected by ADR 0005 and ADR 0042 |

The audit's position, consistent with the owner's instruction not to commit: any model is acceptable for security only if (a) the host API it can reach is the classified registry surface and nothing else, and (b) its real containment is stated in the consent text. The choice between process and WebAssembly containment is a cost and capability decision (06), not one the security requirements settle alone.

### S-5. The page-facing surface is large, and UI extensions would sit on the wrong side of it (P1 rule, P2 work)

The page can call 181 commands. That is acceptable while the page is first-party code under a strict CSP. If extension code ever ran in the workbench page it would inherit all 181.

Rules that follow:

- Extension UI is described by data and rendered by first-party code by default (02 B-8).
- Custom extension content, if ever allowed, runs in a separate WebView or frame with its own narrow message channel to the extension, never to the session host. This needs a CSP change and an ADR.
- The existing rule that the page cannot widen a command's context stays, and extends to any extension-rendered surface.

### S-6. AI plus contributed tools creates a new injection path (P1, at Phase 3 036)

Today the agent's tools are first-party and their outputs are framed and bounded (`frame_output`, `tools.rs:651`). When tools and context sources become contributable:

- a contributed tool's **description and schema** go to the model and can carry instructions. Tool metadata from extensions must be treated as untrusted text: length-limited, shown to the user in the plan, and never able to change another tool's authorisation;
- a contributed tool's **output** is untrusted data returned to the model, as repository content already is ([.skills/ai-integration](../../../.skills/ai-integration/SKILL.md));
- a contributed tool must not be able to reach the model provider, the grants or the conversation. It receives typed input and returns bounded output, exactly as `ToolHost` does now;
- the agent's approval step must name the contributing extension.

The `ToolAccess` classes should be assigned by the host from the declared permission, not self-declared by the tool.

### S-7. Events are an exfiltration risk if they carry content (P1 design rule)

Covered in 04 D-2: events are coarse invalidations carrying identity, not payload. The subscriber must then issue a query, which passes the access check. This keeps one enforcement point. An event stream that pushed document text or diagnostics to subscribers would bypass `ExternalSharing`, the outbound path policy and redaction.

Even identities leak something (file names, timing). Subscriptions should therefore be limited to scopes the subscriber could query.

### S-8. Redaction and outbound network policy are implemented per subsystem (P2)

- Secret redaction: `ide-process/src/output.rs` (`SECRET_MARKERS`, `SECRET_VALUE`), `ide-ai/src/context.rs` and `endpoint.rs` (`Secret::scrub`), and task and VCS code in the core.
- Outbound HTTP: `ide-ai/src/http.rs` and `ide-schemas/src/fetch.rs`, each with its own limits and rules. The toolchain service (013A to 013C) will add managed downloads.

Two or three network clients with separately maintained policies is manageable now. With extension-declared network permissions it is not: there must be one place that enforces allowed hosts, redirects, proxies, size limits and user visibility. Consolidating before the third client lands is cheaper than after.

### S-9. Environment allowlist names ecosystems in the supervisor (P2)

`ALLOWED_PREFIXES` in `ide-process/src/output.rs:65` passes `CARGO_`, `RUSTUP_`, `RUST`, `DOTNET_` and `NUGET_` variables to every supervised child, whatever it is. A Python tool receives `CARGO_*` variables; a Java tool will need `JAVA_HOME` and `MAVEN_*` added to a shared list. The allowlist should be the generic base plus what the launching provider declares for that launch. Besides the layering point (01 A-4), this is least privilege: registry tokens are dropped by the secret markers, but each prefix widens what every child sees.

### S-10. Identity, integrity and distribution are absent (P1 before distribution, otherwise P3)

Extensions are folders in the user's config directory. There is no publisher verification, signature, content hash, update channel or revocation. That is appropriate while the only source is the local disk and extensions are data. The roadmap excludes a marketplace and signing without separate approval ([remaining-roadmap.md](../../docs/roadmap/remaining-roadmap.md)), so this is recorded, not recommended for now. The id format should still be fixed early (01 A-6: `axiom.*` and `sorite.*` are both in use) because ids become security principals once permissions attach to them.

### S-11. Licensing affects the SDK boundary (P1 to decide before a public SDK)

The project is AGPL-3.0-or-later with a contributor agreement and "commercial relicensing constraints" ([AGENTS.md](../../../AGENTS.md), `CLA.md`). Whether an extension is a derivative work depends in part on how it links: an in-process Rust API and a wire protocol have different implications, and the extensions skill says not to "assume SDK licensing or compatibility decisions that have not been accepted". This is a legal question the audit cannot answer. It is listed because it is an input to the execution model decision and should be asked before, not after.

## Threats specific to extensibility

| Threat | Present control | Needed before third-party logic |
|---|---|---|
| Extension reads files outside its grant | n/a (no code) | All reads through the anchored reader with the caller's path scope |
| Extension exfiltrates content over the network | n/a | Declared hosts; one outbound client (S-8); sharing permission applies |
| Extension escalates through a first-party command | n/a | Caller identity (S-2) |
| Extension blocks or slows the editor | Regex limits for declarative rules | Deadlines, cancellation, budgets, no synchronous calls on the typing path (06) |
| Extension crashes | n/a | Supervision and restart limits as for language servers (02 B-7) |
| Extension spoofs IDE chrome | Themes cannot restyle chrome | Data-driven views rendered by first-party code; visible attribution |
| Malicious tool metadata steers the agent | First-party tools only | S-6 |
| Workspace ships an extension | Never discovered from the workspace | Keep. Workspace-recommended extensions, if added, are suggestions only |
| Stale permission after revocation | Epochs | Extension grants bound to epochs |
| Compromised update | No updates | Integrity and identity (S-10) before any distribution |

## Summary of findings

| Id | Finding | Priority |
|---|---|---|
| S-1 | Authorise then re-check; data not handles; propose not write | Strength |
| S-2 | No caller identity on core calls | P1 |
| S-3 | No extension permission model or manifest field | P1 |
| S-4 | Containment claims must match the model chosen | P1 with any executable format |
| S-5 | Page surface of 181 commands; extension UI must not run in the workbench page | P1 rule |
| S-6 | Contributed AI tools open a prompt-injection path | P1 at 036 |
| S-7 | Events must not carry content | P1 design rule |
| S-8 | Redaction and outbound HTTP per subsystem | P2 |
| S-9 | Ecosystem variables in the shared environment allowlist | P2 |
| S-10 | No identity, integrity or distribution | P1 before distribution; P3 now |
| S-11 | SDK licensing boundary undecided | P1 before a public SDK |
