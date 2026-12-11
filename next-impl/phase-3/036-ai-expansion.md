# 036 — AI context, tools and workflow expansion

Priority: P1. Depends: 005, 009, 010, 013, 020, 022, 023, 024, 025, 027, 029, 030, 032, 033, 034, 035.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 036 and global invariants. Skills: ai-integration,security,concurrency-testing. Inspect starting points (not exhaustive): ide-ai; ide-core ai_host/ai_tools; shared providers; WebView AiPanel/AiPreview.

## Implementation requirements

Authorised bounded version control status/diff/history/annotation through the provider-neutral VCS interfaces (provider, repository and revision recorded in provenance; Git-only context such as staged changes or the commit graph only through Git capabilities), project/dependency graph, definitions/references, inspections, test/coverage, profiler summary, artifact/disassembly, docs, schema/validation/manifest/lock structure and multi-root context with provenance/revision/owner. Shared ignore rules, default ignored/sensitive exclusion; explicit ignored-file grant never overrides non-grantable security restrictions. Generate commit message, review changes, explain merge/conflict (for any provider that supports the operation) and propose reviewed fixes, diagnostic/schema/package/vulnerability/test coverage/profile/artifact/prediction explanation, evidence-based optimisation and cross-language reviewed edits; distinguish hypothesis from measured/observed/proven. Typed provider-contributed read tools via validated registry; existing host permissions and review transactions, no automatic commit/push/rebase/install/publish/security changes/arbitrary shell. Model/provider picker, secure OS credential store where available, persisted explicit inline opt-in, configurable budgets, symbol links/history/usage/routing, network cancellation, no implicit fallback; evaluate Gemini without mandatory provider implementation. AI disabled all IDE functionality works.

## Acceptance and tests

Mock/local HTTP tests for scope/revision/epoch, ignored and secret files, hostile tool output and provider-contributed schema, reviewed VCS/config edits, VCS context from Git and the synthetic provider, cost/usage, revoke/cancel, no destructive tools, model selection/credentials and disabled functionality. No paid API CI.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. STOP for independent review after this package; do not continue without approval.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Tools, context sources and workflows are added as registry entries (PF-009, PF-015). The registry mechanism, the migration of existing tools and the interoperability seam are not part of this package. External agent and tool protocol interoperability is an architectural requirement, but no protocol is selected here: a first real adapter needs its own ADR and the owner's separate approval. Every AI action carries an agent caller established by the AI host, keeps its restrictions through nested calls, writes only through reviewed proposals, and never controls the debugger. Add a bypass test for each new path.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: the AI right tool window (U11) and the AI assistance settings page (U16).** New tools and workflows are registered commands; approvals keep fixed first-party chrome.

## Amendment 2026-12-11: Phase 3A checkpoint (F-2)

Accepted by the owner at the PF-016 checkpoint (/docs/docs/roadmap/phase-3a-validation.md#owner-decisions-2026-12-11). The interop seam's in-process traits (`ExternalAgent`, `ExternalToolSource`, PF-015) are an internal seam only and must not become a production integration boundary that permits blocking callbacks. Before any real external AI adapter is introduced:

- every potentially blocking operation runs outside the owner thread;
- communication uses bounded, asynchronous channels;
- cancellation, deadlines, backpressure and late-result rejection are enforced;
- a stalled or hostile adapter cannot compromise editing responsiveness;
- regression tests demonstrate each of these properties (a stalled adapter, a flooding adapter, a late result after cancellation, typing latency while an adapter hangs).

A real adapter still needs its own ADR and the owner's separate approval; no external AI protocol is selected.

## Amendment 2026-12-11: shared credential store (ADR 0063, amendment 1)

Approved by the owner with ADR 0063. The "secure OS credential store where available" above is one shared core service, used by AI providers and by run configuration secrets: Windows Credential Manager, macOS Keychain, Secret Service or the kernel keyring on Linux, with the current private file (`run-secrets.toml`, mode 0600 on Unix, a protected owner-only access list on Windows) as the fallback where no store is available, and a one-time migration of existing secrets. Values never reach logs, previews, diagnostics, notifications or shared files. It must be in place before production acceptance.

When the store replaces `run-secrets.toml` on every platform that has one, remove `crates/ide-private-file`, the only crate allowed `unsafe` (owner exception 2026-12-11 for the Windows access list), or keep it only for the fallback file and record that decision with the owner.

## Amendment 2026-12-11: unsafe policy (ADR 0064, UP-001)

On Windows the shared credential store (Credential Manager) replaces the run secrets file, and with it register entry E-01 (`crates/ide-private-file`) retires: remove the crate and mark E-01 Retired in the register and `unsafe-exceptions.toml` in the same change. If the store cannot be used on Windows, secrets are refused with a visible error; they are never stored silently in a weaker place. The private-file fallback "where no store is available" stays for Unix only (safe mode `0600`), and using it is shown to the person, never silent.
