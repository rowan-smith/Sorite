---
title: HTTP requests and documentation
---

# HTTP requests and documentation

Send HTTP requests written in `.http` files, and read project, symbol, package and web documentation inside Sorite.

## Send a request

Write requests in a `.http` (or `.rest`) file, separated by `###` lines:

```http
@base = http://localhost:8080

### Create a user
# @timeout 5
POST {{base}}/users
Content-Type: application/json
Authorization: Bearer {{token}}

{"name": "Ada"}
```

1. Put the caret in a request and run **HTTP: Send Request**. Opening or editing the file never sends anything.
2. The response opens beside it: status, headers, timing, redirects, and the body (JSON formatted; HTML shown as text, never rendered).
3. **HTTP: Cancel Requests** stops sending; **HTTP: Copy Request as cURL** and **HTTP: Export Exchange…** share a request; **HTTP: Clear History** forgets the session's last 50 exchanges.

`@name = value` lines are file variables; `{{name}}` takes a file variable, then a value from the selected environment; `{{$timestamp}}` is the time. `# @name`, `# @no-redirect` and `# @timeout N` (1 to 600 seconds) are honoured.

![An .http file with a GET request to a local service, and the HTTP Requests panel showing 200 OK, the headers and the JSON response.](/img/docs/guides/http-client/response-dark.png)

## Environments and secrets

**HTTP: Select Environment…** picks an environment from two files at the root of the open folder:

| File | Holds | Read |
|---|---|---|
| `http-client.env.json` | shared values, usually committed | always |
| `http-client.private.env.json` | tokens and passwords | only in a trusted folder |

Every value from the private file is a secret: it is masked as `••••` in previews, responses, errors, history, copied cURL commands and exports.

:::warning[Keep private values out of version control]

Add `http-client.private.env.json` to your ignore file. Sorite masks its values but cannot stop a committed file from being shared.

:::

## Where requests can go

Only `https://`, and `http://` to your own machine (loopback). A redirect is followed only to the same scheme, host and port, at most five times; any other redirect is shown, not followed. Bodies are read up to 8 MiB.

## Documentation viewer

The **Documentation** tool window shows rendered pages, without running scripts or loading images:

- the Markdown files of the open folders;
- **Documentation: Show for Symbol**: the language server's documentation for the symbol at the caret;
- a package's description, licence, links and README from the dependency graph;
- **Documentation: Fetch Web Page…**: a page you ask for, over HTTPS from public addresses only.

## Limits

No response scripts, file includes, request chaining, GraphQL or WebSocket support. History is not kept between sessions.

Detail: [HTTP client and documentation viewer](../architecture/http-client-documentation.md).
