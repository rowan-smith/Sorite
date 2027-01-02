# 0122: One form for what an API offers

- Status: **Proposed**, 2027-01-01. It is built with package P4E-017, in an extension that is off until it is switched on, and waits for the owner's acceptance together with that package.
- Date: 2027-01-01
- Builds on [0070](./0070-extension-metadata-classification-and-discovery.md) (categories), [0078](./0078-extension-source-layout.md) (no extension depends on another), [0089](./0089-http-client-documentation.md) (the HTTP client).

## Context

Several packages speak of the same thing: which operations an API has, what each takes and answers, and who may call it. An OpenAPI file says it. The code of a web framework says part of it. API Studio, mock servers and the packages for ASP.NET Core, Spring and Django will all need it. No extension may depend on another, so the form they share has to be a contract of the host.

## Decision

1. **One form, `ide_contracts::api` 1.0.** `Api` holds servers, operations, schemas, sign-in and tags. Every part can name the place where it is written. It is data: it holds no document, opens nothing and sends nothing.
2. **A source says what it does not know** (`Api::unknown`). Code that was found by its route has no answers and no sign-in to tell. What one side does not know is never a difference, a mistake or a missing part.
3. **Sources fill it, tools read it.** `ApiProvider` reads a document of one kind. Comparison, documentation, requests and checks are written against the form, so a new source has them without new code.
4. **The host reads the files.** A provider asks through `Files`. The host decides what is in reach: the workspace folder or one revision, unsaved text first, with a limit for each file and for each question. A link that leads out is refused, and an address is never opened.
5. **Endpoints in code stay where they are found.** Framework modules report them as they do now, and the core puts them into the form. This package finds no endpoints of its own.
6. **Checks use the schema engine that is there.** A schema of the form can be written as JSON Schema, and the shared engine judges a body with it.
7. **A new category `api`** in the closed list of 0070, for this package and for API Studio. Its folder is `extensions/api/`.

`ide_contracts::tree`, the tree of values with their places, moved there from the Data Tools, because both need it.

## Alternatives

| | Why not |
|---|---|
| Hand on the OpenAPI document itself | Every reader would need to know three versions and all references, and code would have to pretend to be a document |
| A crate that both extensions depend on, outside the contracts | It would be a contract without a version and without the rules for contracts |
| The type of an OpenAPI library | A new dependency, without places in the text, and tied to one version of OpenAPI |

## Consequences

- P4E-016 (ASP.NET Core) can fill parameters and answers from attributes, and comparison and navigation get better without a change here.
- The form leaves out what no tool reads yet: XML hints, links and the contents of callbacks. Adding a field is a minor version.
- GraphQL, gRPC and events do not fit it. They need their own form.
- An older host lists an extension of the category `api` under what it contributes, with a warning.

## Questions for the owner {#questions}

1. Is the form accepted as version 1.0?
2. Is the category `api` accepted?
