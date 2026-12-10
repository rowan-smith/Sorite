# 0008: AI boundary

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint. Before: Proposed (implemented in the MVP; amended in Phase 2, task 008)
- Date: 2026-12-05

## Context

AI should be a first-class capability without making the editor depend on a provider, leaking code silently or changing files without review.

## Decision

- AI lives in `ide-ai`, which has no access to documents or files; callers pass an explicit `AiContext`. The core does not depend on it.
- Every request is user-initiated and previewed exactly before sending. Providers are created on demand; nothing contacts a provider at startup.
- Providers implement `AiProvider` (describe, stream with cancellation). The first adapter speaks the OpenAI-compatible Chat Completions streaming API; keys come from a named environment variable.
- Responses are shown read-only. Future edits will be proposed as diffs and applied as undoable transactions after approval.

## Amendment (Phase 2, task 008)

AI features beyond one previewed request need routing, scoped permissions and a scheduler, and they need the core's documents and trust state. Passing everything through the UI would put permission logic in egui code.

- **Direction:** `ide-ai` defines a host interface (`AiHost`: workspace scope, sharing check, context as plain data). `ide-core` implements it from its canonical state and **may depend on `ide-ai`**. `ide-ai` never depends on the core or the UI. Providers never receive file or process handles.
- **Registry and routing:** providers and models have validated ids. Each purpose (chat, inline, edit, agent) routes to one provider and model. There is no silent fallback. Clients are created lazily, and a configuration change bumps a generation that makes earlier previews stale.
- **Global switch:** turning AI off cancels every job and refuses new requests before any network use. Nothing connects at startup.
- **Grants:** a grant names the workspace scope (root and permission epoch), route, endpoint, operation, path scope and expiry. **Send** on a preview is a single-use grant for exactly that request. Sharing debugger state, running tools and writing files cannot be granted yet. Settings are global; a workspace cannot grant itself AI access.
- **Revalidation:** sending re-checks the switch, route generation, sharing and scope. Polling cancels a running job as soon as sharing or the scope changes.
- **Endpoints and secrets:** HTTPS for remote hosts. Plain HTTP is accepted only for a loopback host. URLs with credentials, a query or a fragment are refused, and redirects are not followed. Keys come from the environment (keychain in task 017) and are redacted from `Debug`, errors and audit records.
- **Scheduler:** separate interactive and background limits, a bounded queue, a total deadline per job, bounded events and output, and a bounded audit log. Retries are limited, use backoff, and only happen when nothing has been shown yet.
- **Transport stop:** each request uses its own HTTP agent, and cancelling shuts it down. A blocked read ends promptly instead of waiting for the read timeout.

The original rule "the core does not depend on the AI crate" is replaced by the direction above.

## Alternatives considered

- **Provider SDKs in the core**: couples editing to a vendor.
- **Automatic background suggestions**: privacy and cost concerns; out of scope until permissions exist.

## Consequences

- The MVP feature is small (Explain Selection) but the full path is real: preview, network, streaming, cancel.
- Cancellation is immediate in the UI and, since task 008, also stops the network read.
- The core now compiles `ide-ai` (no network code runs unless the user sends a request).

## Validation

Mock-provider tests (preview equals sent messages, cancellation, failures) and an HTTP test server exercising the real adapter's request and SSE parsing; manual end-to-end check in the desktop app against a local test server. Task 008 adds service tests (switch, routing, grants, revocation, scheduling, retries, audit), transport tests against stalled and hanging local servers, redirects and secret scrubbing, and core tests that drive the real `Ide` host. See the [Phase 2 validation log](../roadmap/phase-2-validation.md#008-ai-host-boundary).
