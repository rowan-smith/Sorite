---
title: HTTP client and documentation viewer
description: How Sorite sends requests from .http files, keeps secrets out of what it shows, and renders project, symbol, package and web documentation safely.
---

# HTTP client and documentation viewer

Sorite sends HTTP requests written in `.http` files, one at a time and only when you ask. It also shows documentation: the Markdown pages of your project, the symbol under the caret, what is known about a dependency, and a web page you ask for ([ADR 0089](../adr/0089-http-client-documentation.md), Phase 3 034).

## Requests in `.http` files

An `.http` (or `.rest`) file is an ordinary document. Requests are separated by `###` lines:

```http
@base = http://localhost:8080

### Create a user
# @timeout 5
POST {{base}}/users
Content-Type: application/json
Authorization: Bearer {{token}}

{"name": "Ada"}
```

- **Send** (`http.sendRequest`) sends the request at the caret. Opening, editing or listing a file never sends anything.
- `@name = value` lines are file variables. `{{name}}` takes a file variable first, then a value from the selected environment, and `{{$timestamp}}` is the time. Anything undefined stops the request with the reason. The IDE's own environment variables are never read.
- `# @name`, `# @no-redirect` and `# @timeout N` (1 to 600 seconds) are honoured.
- Response handler scripts (`> {% ... %}`) are recognised and **never run**. File includes (`< path`) are not read, and such a request does not send.

The response opens beside the request: status, headers, timing, any redirects, and the body as formatted JSON, text, or a note for binary data. HTML is shown as text, never rendered.

## Environments and secrets

Environments come from registered providers (contract `sorite.http.environments` 1.0, [ADR 0051](../adr/0051-contribution-registries.md)). The built-in provider reads two files at the root of the open folder:

| File | Holds | Read |
| --- | --- | --- |
| `http-client.env.json` | shared values, usually committed | always |
| `http-client.private.env.json` | private values (tokens, passwords) | only in a trusted folder |

Both are a JSON object of environments, each an object of names and values. `$shared` gives its values to every environment.

:::warning Keep private values out of version control
Add `http-client.private.env.json` to your ignore file. Sorite treats every value from it as a secret, but it cannot stop a committed file from being shared.
:::

Every private value is a **secret**. It is masked as `••••` everywhere a request or response is shown or kept: the request preview, the request as sent, response headers and body (a server that echoes a token is masked too), errors, history, the copied `curl` command and exported exchanges. `Authorization`, `Cookie`, `Set-Cookie` and API-key headers are always masked. A secret of six or more characters is also masked in the encoded forms it commonly takes: percent-encoded (either hex case, and form-encoded with `+`), JSON-escaped, and Base64 in both alphabets at every byte alignment, so it is caught inside a longer encoded value such as Basic `user:secret` sent outside the `Authorization` header. Other encodings (hex, double encoding, compression, encryption) are not recognised; a server that transforms a secret beyond these forms can still show it. Listing environments returns the names of secret values, never the values.

## Where requests can go

Requests go through Sorite's one outbound client and its policy:

```mermaid
flowchart LR
    A[Resolved request] --> B{https, or http to loopback?}
    B -- no --> X[Refused]
    B -- yes --> C[Send]
    C --> D{Redirect?}
    D -- no --> R[Response]
    D -- same origin, at most 5 --> C
    D -- other origin --> S[Shown, not followed]
```

- Only `https://`, and plain `http://` to a loopback host (a local development server).
- A redirect is followed only to the same scheme, host and port, at most five times. A redirect elsewhere is shown, not followed, so no header or body goes to a host you did not write. A `303` (and a `301` or `302` after a `POST`) becomes a `GET` without body.
- A `Host` header that names another host than the URL is refused.
- Bodies are read up to 8 MiB; the rest is not read and the response says so.
- Requests wait 10 seconds to connect and 30 seconds (or `@timeout`) for the response and between reads.
- **Cancel** (`http.cancelRequests`) stops a request at any point, including a stalled body. Cancelling shuts the connection down; Linux and macOS wake the blocked read at once, but Windows only lets go when the server closes or the timeout passes, so the request is reported cancelled at once and its connection thread is left to end by itself. At most four requests are in flight, and such lingering connection threads count towards the four.

## History

The session keeps the last 50 exchanges in memory, masked. Only the four newest keep their whole body; older bodies are cut to 1 MiB. The whole history is also held to 48 MiB (bodies, headers and URLs together): past it, the oldest finished exchanges go first and the newest always stays. Without that budget, the per-exchange limits would allow about 80 MiB. Nothing is written to disk unless you export an exchange to a file you choose (`http.exportExchange`), and an export never replaces a file. **Clear History** (`http.clearHistory`) forgets finished exchanges.

## Documentation viewer

The **Documentation** tool window and preview tabs show pages rendered by the shared Markdown preview. Raw HTML is shown as text, links carry only `data-href`, images are never loaded, and nothing runs.

| Source | What is shown |
| --- | --- |
| Project pages | Markdown files of the open folders, from the file list (exclusions honoured), at most 2,000 |
| Symbol | The language server's hover for the symbol, with its signature (`documentation.showSymbol`) |
| Dependency | Description, licence and links from the dependency graph, and the README in the package's files when they are on this machine |
| Web page | Only a URL you ask for (`documentation.fetchPage`) |

Following a link: a heading opens in place; a Markdown file inside the open folder opens as a page; another file inside it opens in the editor; a web link is shown and fetched or opened only if you ask; `javascript:`, `data:` and `file:` links, and paths leaving the folder, are refused.

A web page is fetched over HTTPS only, from public addresses only, up to 2 MiB. Redirects are shown, not followed. Markdown is rendered by the shared preview. HTML is reduced to text: scripts, styles, frames, SVG and other active parts are dropped with their content. Other content types are refused.

## In the core

| Part | Where |
| --- | --- |
| Parser, environments, resolution, redaction, sending | `ide-http` crate (UI-free) |
| Requests, environments, history | `HttpClientState` subsystem, `Invalidation::HttpClient` |
| Pages, links, fetches | `DocumentationState` subsystem, `Invalidation::Documentation` |
| Views | `http` (HTTP Requests) and `documentation` (Documentation), right dock, native only |

## Limitations

- Plain `http://` to a host other than loopback (for example a server on the local network) is refused by the outbound policy.
- No scripts, response handlers, file includes, request chaining from earlier responses, GraphQL or WebSocket support. This is not API management.
- History is not kept across sessions.
- Package documentation reads only a README beside the package's files; ecosystem documentation sites are web pages and need an explicit fetch.
