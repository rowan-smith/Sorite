# 0089: An HTTP client that sends only what the person asks, and a documentation viewer that runs nothing

- Status: Accepted (2026-12-15, by the owner, at the Phase 3 035 checkpoint; final acceptance after the two reviews below), Phase 3 034
- Date: 2026-12-15
- Builds on [0051](./0051-contribution-registries.md) (registries), [0052](./0052-core-invalidation-events.md) (invalidations), [0053](./0053-caller-identity-and-access-classes.md) (access classes), [0054](./0054-subsystem-ownership.md) (subsystems); design: [HTTP client and documentation viewer](../architecture/http-client-documentation.md)

## Context

Phase 3 034 asks for requests written in `.http` files (methods, headers, bodies, environments with private secrets, explicit run and cancel, response status, headers, body and timing, bounded history, copy and export) and a documentation viewer (project Markdown, symbols, dependencies, web pages only on request). It forbids automatic execution, unsafe redirects, credential forwarding, unintended destinations, secret logging, scripts and unsanitised HTML, and says this is not API management.

## Decision

1. **One request at a time, only on request.** `.http` files are parsed but never sent on open; `http.sendRequest` sends the request at the caret. Response handler scripts are recognised and never run; file includes refuse to send.
2. **Environments from a provider contract.** `sorite.http.environments` 1.0 has a provider trait and registry (first provider wins a value both give). The built-in provider reads `http-client.env.json` and `http-client.private.env.json`; private values are secrets and are read only for trusted folders. Every provider method is a content query.
3. **Secrets are masked in everything kept or shown.** Resolution records which values were secret; a redactor masks them in the request as sent, response headers and body, errors, history, `curl` copies and exports. Credential headers are always masked. Listing environments never returns secret values.
4. **The one outbound client, with a stricter redirect rule.** Requests use the outbound client (new purposes `HttpClient` and `Documentation`, all common methods): HTTPS, or HTTP to loopback only. Redirects are followed only within the same origin, at most five; a redirect elsewhere is shown, not followed. Bodies are bounded (8 MiB) and every request can be cancelled, including a stalled body.
5. **Session history in memory.** 50 exchanges, older bodies cut to 1 MiB; exported only to a file the person picks, never replacing one.
6. **Documentation is rendered by the shared Markdown preview.** Raw HTML is escaped, links are `data-href`, images are not loaded. Links resolve only inside the open folders; web links are shown, not followed. A web page is fetched only when asked, over HTTPS from public addresses, bounded, without following redirects; HTML is reduced to text with active parts dropped.
7. **Subsystems and signals.** `HttpClientState` and `DocumentationState` own their state and mark `Invalidation::HttpClient` and `Invalidation::Documentation` (vocabulary 1.14). Views `http` and `documentation` sit in the right dock and are native only. Eight commands are registered; sending, cancelling and clearing have native handlers.

## Consequences

- A tool that stores secrets elsewhere (an OS credential store, a vault) can supply environments as a second provider without core changes.
- Servers on the local network over plain HTTP are refused until the outbound policy is changed with approval.
- Request chaining, scripts, GraphQL and WebSocket are not offered.
- History does not survive a restart.

## Owner decision (2026-12-15)

Accepted, keeping explicit request execution, same-origin redirects, bounded responses, cancellation, credential redaction and safe documentation rendering. Before final acceptance: review redaction of encoded secret variants (for example percent-encoded, Base64 or Basic credentials) and the aggregate memory bound of request history.

**Reviews done (2026-12-15), awaiting the owner's final acceptance.** Encoded variants: secrets were masked only as written; now each secret of six or more characters is also masked percent-encoded (both hex cases, form `+`), JSON-escaped, and in Base64 (standard and URL-safe, every byte alignment, so inside `user:secret`), at most 16 forms per secret; hex, double encoding and compressed or encrypted forms remain unrecognised (documented). History memory: the per-exchange limits allowed about 80 MiB (4 × 8 MiB whole bodies + 46 × 1 MiB); a 48 MiB aggregate budget now drops the oldest finished exchanges first, never the newest; unit-tested with fifty maximal responses.

## Alternatives considered

- **Follow redirects across origins and drop credential headers** (the outbound client's general rule). Rejected for this client: secrets can sit in any header, the URL or the body, so only the person should decide to send to another host.
- **Run response handler scripts in a sandbox.** Rejected: no script runtime is approved.
- **Render fetched HTML with a sanitiser.** Rejected for now: reducing it to text needs no new dependency and cannot leave active content behind.
