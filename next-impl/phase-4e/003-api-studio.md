# P4E-003 — Sorite API Studio (`sorite.api`)

**Task identifier:** P4E-003. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite API Studio", supplied by the owner on 2026-12-19 03:29 UTC in the thread "Plan first-party extensions phase". Owner requirements are listed as given; everything marked *Proposed* is the planner's.

## Amendment 2026-12-19: OpenAPI moves to `sorite.openapi` (P4E-017)

The owner's OpenAPI specification (2026-12-19 03:42 UTC) makes OpenAPI a separate extension. In this package: OpenAPI editing and validation (slice 2), response schema validation (part of slice 3), undocumented-endpoint and unimplemented-operation detection (slice 7), contract-test checks against the OpenAPI document (part of slice 8) and API mocking move to P4E-017, which also defines the shared API contract provider interface. Generate API Request from C# endpoints moves to ASP.NET Core (P4E-016), which creates the request in the shared HTTP client format. API Studio keeps protocols, collections, environments, sending, history, response comparison and contract-test runs, and consumes OpenAPI validation through host contracts. Where the text below still names those moved items, read them as "consumed from P4E-016/P4E-017".

## Objective

A proper API development environment inside Sorite, reducing the need for Postman or Insomnia.

## Extension identity

- Id: `sorite.api`. Display name: Sorite API Studio. Category (ADR 0070): *Proposed* `api` (new category, needs owner confirmation) or an existing tools category. Directory (ADR 0078): `/extensions/api/api/` (*Proposed*).
- Default enablement: *Proposed* enabled (it replaces the delivered HTTP client, which is on today). Workspace enablement: yes.
- Activation: lazy, on opening an `.http` or collection file, an OpenAPI document, the API Studio tool window, or one of its commands.

## Owner requirements

- REST, GraphQL, gRPC and WebSocket clients.
- OpenAPI specification editing and validation.
- Request collections and environment variables.
- Response comparison and schema validation.
- API contract testing.
- Navigation between API requests and the endpoints that implement them.
- Detection of undocumented endpoints.
- API mocking as a **later enhancement** (not in this package's first delivery).
- **The killer feature:** right-click a C# controller endpoint and select **Generate API Request**, using its actual parameter types and route information.

## Relevant architectural context

- Phase 3 034 delivered an HTTP client for `.http` files (crate `ide-http`, [ADR 0089](/docs/docs/adr/0089-http-client-documentation.md), guide /docs/docs/guides/http-client.md): explicit send only, environments through the `sorite.http.environments` provider contract with masked private secrets, same-origin redirects, bounded bodies, cancellation, in-memory history of 50 exchanges. ADR 0089 records that GraphQL, WebSocket, scripts and chaining are not offered, and that only HTTPS and loopback HTTP are allowed.
- P4-020 plans ASP.NET Core endpoint discovery (controllers and minimal APIs, request and response types, links to OpenAPI documents); P4-021 and P4-022 plan endpoint discovery for Spring MVC, Express-like routers and the Python and Rust frameworks. P4-015 plans OpenAPI and protobuf contracts as cross-language relationships. P4-023 delivered standalone OpenAPI 3.0 validation (3.1 needs `$dynamicRef`). P4-030 plans OpenAPI and protobuf diff for public contract changes.
- Credential store (ADR 0091) for tokens; outbound client policy (ADR 0089 decision 4).

## Dependencies and prerequisites

P4E-001; P4-015, P4-020 (endpoint discovery for the C# feature), P4-021 and P4-022 for other ecosystems (missing ones reported as unavailable, never guessed); P4-023; EM-016.

## Reconciliation (first slice)

- *Proposed:* the delivered HTTP client becomes part of `sorite.api` as a bundled extension (ADR 0071) instead of living beside it, so there is one request engine, one environment model, one history and one view. `.http` files keep working unchanged, and the existing guide is folded into the API Studio guide. **Owner decision.**
- Reuse the outbound client, environment provider contract and secret redaction; never add a second HTTP stack, second secret store or second environment format.
- Endpoint information comes from the framework intelligence providers (P4-020 to P4-022) and the fact model with its confidence classes; the extension never parses controllers itself.

## Functional requirements (by slice; each its own commit `phase4e(003): …`)

1. **Reconcile and move** the HTTP client into the extension (if approved); collections (folders of requests in a version-controllable text format, *Proposed* `.http` files plus a collection manifest so nothing is locked in a binary format), environments and variables on the existing provider contract; import from Postman and Insomnia collections and from OpenAPI (*Proposed*, read-only import, scripts recognised and never run).
2. **OpenAPI editing and validation:** schema-backed completion, validation and navigation in OpenAPI 3.0 YAML and JSON; 3.1 when the schema engine supports `$dynamicRef`, otherwise labelled unsupported.
3. **Responses:** schema validation of a response against the OpenAPI operation; side-by-side response comparison (two exchanges, or an exchange against a saved one) through the shared diff view.
4. **Protocols:** GraphQL (queries, variables, introspection on explicit request, schema-aware completion), WebSocket (connect, send, message log, close; bounded log), gRPC (from `.proto` files and, on explicit request, server reflection; unary and streaming). Each protocol is an addition to the one request engine, cancellable and bounded.
5. **Code navigation:** go from a request to the implementing endpoint and from an endpoint to its requests and OpenAPI operation, using provider endpoint facts; confidence shown.
6. **Generate API Request (C# first):** from the editor and Project context menus on an ASP.NET Core controller action or minimal API endpoint, create a request with the resolved route template, HTTP method, route, query, header and body parameters from the actual parameter types (body skeleton from the request type), and the base address from launch profiles where known. Ambiguous or unresolved parts are left as marked placeholders, never invented. Other ecosystems follow where their providers supply endpoint facts.
7. **Undocumented endpoints:** compare discovered endpoints with the workspace's OpenAPI documents and report endpoints missing from the documents (and documented operations with no implementation) as inspections, with confidence labels.
8. **Contract testing:** run a set of requests against a running service the person starts, checking status codes and responses against the OpenAPI document; results in the test explorer through the test provider contract (ADR 0079) where it fits. Never starts the service itself.
9. **Validation:** performance, accessibility, security and extension lifecycle.

*Later enhancement, not in this package:* API mocking (a local mock server from OpenAPI). It needs a listening socket and process ownership rules, so it gets its own package and owner decision.

## Contributions (proposed)

| Kind | Id | Notes |
|---|---|---|
| Tool window (right rail) | `sorite.api.view` | Collections, environments, history |
| Editor tab type | `sorite.api.request` | Request and response editor per protocol |
| Commands | `sorite.api.generateRequest`, `.sendRequest`, `.compareResponses`, `.validateResponse`, `.runContractTests`, `.importCollection`, `.goToEndpoint`, `.goToRequests` | Generate in editor and Project menus on endpoints |
| Inspections | `sorite.api.undocumentedEndpoint`, `.unimplementedOperation`, `.openapiValidation` | Through the inspection framework (P4-016) |
| Settings | `sorite.api.*` | Timeouts, body limits, history size |

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. Protocol libraries for gRPC, WebSocket and GraphQL need licence, maintenance and size review in /docs/docs/development/dependencies.md and stay inside the extension crate.
- Settings declared (ADR 0074); colours and icons from roles and icon packs (ADR 0065); native views on the unified UI components.

## Security and data-integrity requirements

- Nothing is sent, connected, introspected or reflected without an explicit action; opening a file never contacts a server.
- Outbound policy of ADR 0089 stays (HTTPS, loopback HTTP, same-origin redirects, bounded bodies). **Owner decision:** whether plain HTTP and plain WebSocket to private-network hosts may be allowed per environment with explicit consent (developers often test LAN services); until decided they are refused with a clear message.
- Secrets through the existing environment provider and the credential store (ADR 0091); masked everywhere ADR 0089 masks them, including encoded variants; never in collections written to the workspace.
- Imported collections' scripts are never run. Generated requests contain no real credentials.
- Workspace trust governs private environment files and contract-test runs.

## Exclusions and scope boundaries

- API mocking (later package). Load testing. Pre-request and test scripts in a scripting language (no executable runtime). Cloud sync of collections.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip; `.http` behaviour unchanged after the move (existing tests kept).
- Generate API Request fixtures on the docs .NET example workspace (attribute routes, conventional routes, minimal APIs, `[FromBody]`, `[FromQuery]`, `[FromRoute]`, `[FromHeader]`, optional and nullable parameters).
- Undocumented-endpoint fixtures; OpenAPI validation fixtures; response schema validation and comparison.
- Local loopback test servers for REST, GraphQL, WebSocket and gRPC (unary and streaming), cancellation and bounds.
- No-network sentinels for open, import and generate; secret masking in every output.

## Measurable acceptance criteria

- A developer can generate, send and validate a request for a C# controller endpoint without typing the route or parameters.
- REST, GraphQL, WebSocket and gRPC requests work against local fixtures on Linux, macOS and Windows CI.
- Undocumented endpoints in the fixture are reported with confidence, and disappear when documented.
- Disabled: no registrations, connections, processes or caches.

## Required documentation and ADR updates

- Product guide "API Studio" replacing /docs/docs/guides/http-client.md (kept content, redirects), with real screenshots light and dark, including Generate API Request.
- Proposed ADR (next free number) amending ADR 0089 for protocols, collections and the move into the extension.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- Move the delivered HTTP client into `sorite.api` (recommended).
- Private-network plain HTTP and WebSocket with consent.
- Collection file format (recommended: `.http` files plus a small manifest).
- New ADR 0070 category for API tools.
