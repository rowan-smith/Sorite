# P4E-016 — Sorite ASP.NET Core (`sorite.dotnet.aspnet`)

**Task identifier:** P4E-016. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite ASP.NET Core — Extension Specification", supplied by the owner on 2026-12-19 03:41 UTC in the thread "Plan first-party extensions phase". The requirements below are the owner's specification, condensed without dropping any item; wording marked *Proposed* is the planner's.

## Objective

Framework-aware navigation, endpoint discovery, API investigation and ASP.NET Core development workflows.

## Extension identity

- Id: `sorite.dotnet.aspnet`. Display name: Sorite ASP.NET Core. Category (ADR 0070): *Proposed* Framework and Database Tools (as P4E-015). Directory (ADR 0078): `/extensions/frameworks/aspnet/` (*Proposed*).
- Distribution: bundled first-party extension. Default enablement: *Proposed* enabled (owner did not state; matches EF Core). Workspace enablement: yes.
- Activation: lazy, on ASP.NET Core project discovery or explicit use.
- Dependencies (owner): .NET language intelligence, project model, HTTP client and run configuration services.

## Reconciliation with existing plans (settle in the first slice)

- **P4-020** plans the .NET framework module contract and static ASP.NET Core facts: routes, controllers, minimal API endpoints, dependency-injection registrations, configuration binding and launch profiles, from the compiler-backed provider with convention-based facts labelled. *Proposed:* those facts are the authoritative source here; this extension owns the Endpoint Explorer, framework views, request integration and runtime discovery, and adds facts P4-020 does not cover through the same framework module contract. No independent project scan or duplicate .NET analysis (owner, section 9).
- **API Studio (P4E-003)** plans "Generate API Request" from C# endpoints and undocumented-endpoint detection, and **Sorite OpenAPI** is named by the owner as the owner of OpenAPI editing and validation; today OpenAPI editing is planned inside API Studio. *Proposed:* (1) a shared **API contract model** host contract (endpoints, operations, parameters, schemas, OpenAPI associations, provenance) that this extension and other framework extensions populate and API Studio and OpenAPI tooling consume, so no extension depends on another (ADR 0078); (2) Generate HTTP Request is contributed here from endpoint metadata and creates the request in the shared HTTP client format; API Studio's C# feature then uses this extension's contribution instead of its own; (3) OpenAPI editing and validation either stays in API Studio or becomes a separate `sorite.openapi` extension, by owner decision.

**Resolved 2026-12-19:** the owner's Sorite OpenAPI specification (P4E-017) settles the open points above: `sorite.openapi` defines the shared API contract provider interface and owns OpenAPI editing, validation and discrepancy reporting; this extension contributes endpoint and schema metadata through it and owns Generate HTTP Request from endpoints (API Studio P4E-003 amended accordingly). Depends on P4E-017 slice 1.

## Owner requirements

### 1. Endpoint discovery

From: MVC and API controllers; attribute and conventional routing; Minimal APIs; nested route groups; custom endpoint registration methods where resolvable; SignalR hubs and gRPC services through supported provider contributions; health checks and framework-provided endpoints. Expose HTTP methods, route templates, route constraints, parameters, request and response types, endpoint names, API versions and source locations. **Distinguish statically discovered from evaluated or runtime-observed endpoints; unresolvable dynamic routes stay unknown.**

### 2. Endpoint Explorer

Contextual tool window: endpoints grouped by project, controller, route group or HTTP method; search and filtering; request and response contract inspection; authorisation metadata and policy indicators; route conflict and ambiguity diagnostics; navigation to implementations and from source declarations to endpoint entries. Findings integrate with the inspection framework (P4-016).

### 3. API request integration

Contextual generation of HTTP requests from endpoint metadata: route parameters, query parameters, headers and request body schemas. **Reuse the existing HTTP client** for execution, authentication, history and response inspection. Resolve local application addresses from approved run configurations or observed running applications. **Never automatically send generated requests.**

### 4. Framework intelligence

Navigation and inspection for: dependency injection registrations; service lifetimes; middleware registration and ordering; authentication and authorisation configuration; configuration keys and strongly typed options; controllers, services and request handlers; environment-specific settings. Label unresolved runtime behaviour clearly. **Static inspection never claims to establish effective runtime authorisation.** *Proposed:* environment-specific settings come from Dev Environments (P4E-006) sources when it is enabled.

### 5. OpenAPI integration

Associate endpoints with OpenAPI operations through the shared API contract model; navigate between implementations and descriptions; report **reliably established** discrepancies in routes, parameters, response types and missing documentation. Delegate OpenAPI editing and validation to Sorite OpenAPI (see reconciliation).

### 6. Runtime discovery

Explicitly approved runtime endpoint discovery from supported applications (*Proposed:* for example reading `EndpointDataSource` through an opt-in development-only endpoint or the debugger), reusing the process supervisor, debugger and application execution infrastructure. **Never launch applications or execute startup code automatically.** Evaluated metadata is tied to its environment, configuration and application revision.

### 7. Workbench integration

Endpoints tool window; endpoint detail and inspection views; contextual editor and Project actions; Generate HTTP Request command; Navigate to Endpoint command; framework-specific settings (ADR 0074). Shared workbench components and presentation contracts.

### 8. Performance and security

Incremental semantic facts, bounded caches. No independent project scanning, separate HTTP client or duplicate .NET analysis engine. Workspace trust, execution permissions and credential handling respected. Disabling releases exclusive resources without affecting ordinary .NET intelligence.

## Implementation sequence (*Proposed*, following the owner's sections)

1. Reconciliation and the API contract model contract (reviewed with API Studio and the .NET provider owner).
2. Endpoint discovery and Endpoint Explorer.
3. Request generation into the HTTP client, address resolution from run configurations.
4. Framework intelligence views and inspections.
5. OpenAPI association and discrepancies.
6. Approved runtime discovery.
7. Validation, capability matrix and benchmarks.

## Dependencies and prerequisites

P4E-001; P4-020 (.NET framework module and facts); P4-007 to P4-009; P4-016; Phase 3 HTTP client (ADR 0089) and run configurations (ADR 0063); P4E-017 for the shared API contract provider interface; debugger (ADR 0066) for runtime discovery.

## Required automated and manual tests (owner)

Controllers, Minimal APIs, nested route groups, multiple projects, conditional endpoints, unresolved routes, authorisation metadata and source navigation; plus generated requests never sent automatically, address resolution, runtime discovery only after approval, disable leaves .NET intelligence intact. Validate against representative supported ASP.NET Core versions (*Proposed:* current LTS and STS).

## Measurable acceptance criteria

- Every endpoint in the fixtures is listed with the right method, route, parameters and source, and unresolved ones are shown as unknown, never guessed.
- A generated request for a fixture endpoint is correct without manual edits for resolvable parts.
- Capability matrix and benchmark evidence published.

## Required documentation and ADR updates

- Product guide "ASP.NET Core" with real screenshots, light and dark.
- Capability matrix in the language compatibility pages.
- Proposed ADR (next free number) for the shared API contract model, if not already written by P4E-003.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

**Stop for owner acceptance after implementation** (owner).

## Exclusions (owner)

Automatic API execution; autonomous authentication changes; production application administration; independent ASP.NET routing engine; automatically executed runtime discovery.

## Open owner decisions

- None beyond the general ones (resolved by P4E-017 on 2026-12-19).

## Integration amendment — Dependency Injection Explorer (2026-12-19)

Owner selected cross-framework DI Explorer (P4E-061). *Proposed:* ASP.NET remains authoritative for its provider-specific registration/lifetime/navigation facts and inspections on P4-020; 061 supplies common inspector/graph projection through host contract using Architecture renderer. Reuse P4-020/021 rather than duplicate analysis or registrations. ASP.NET remains useful with 061 disabled. Evaluated/runtime inspection still requires explicit execution consent; no service instantiation automatically.
