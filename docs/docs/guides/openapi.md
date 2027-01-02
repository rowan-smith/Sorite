---
title: OpenAPI
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# OpenAPI

Read an OpenAPI description as documentation, find its mistakes, rename what it names, compare two versions, and write a request from it. This is the bundled extension **OpenAPI** (`sorite.openapi`). It is off at first: switch it on in **Extensions**.

It reads OpenAPI **3.0, 3.1 and 3.2** in JSON and YAML, in one file or in several. Sorite never fetches anything for it and never sends a request by itself.

## See what an API offers

Open the description and run **Show API Explorer** from the Command Palette.

<ThemedImage
  alt="The API Explorer beside shop.yaml: operations by tag, and GET /orders/{id} chosen, with its sign-in, its parameter and the order that it answers"
  sources={{
    light: useBaseUrl('/img/docs/guides/openapi/explorer-light.png'),
    dark: useBaseUrl('/img/docs/guides/openapi/explorer-dark.png'),
  }}
/>

Operations stand by their tag, webhooks and schemas below them. Choose one to see what it takes and what it answers. **Go to Source** leads to where it is written. Type in the filter to find a path, a name, a tag or a schema. With the list in focus, the arrow keys go through it.

The window follows your text, saved or not. While the text has a mistake, the last description that could be read stays, and the reason is above it.

## Write a request

Choose an operation, then a server, then **New Request**.

<ThemedImage
  alt="A new .http file for POST /orders: the server, a bearer token as a variable and a body with example values"
  sources={{
    light: useBaseUrl('/img/docs/guides/openapi/request-light.png'),
    dark: useBaseUrl('/img/docs/guides/openapi/request-dark.png'),
  }}
/>

You get an unsaved file for the [HTTP client](./http-client.md), with example values from the description. Look at it, save it as an `.http` file, and send it when you want.

A token or a password is never written out. It stands as a variable such as `{{token}}`, which you keep in your [environment](./http-client.md).

### Check an answer

After you sent a request, choose **Check Last Answer**. Sorite finds the operation by its method and address, and compares status, content type and body with what is described. What does not fit is listed with its place in the answer.

## While you write

| | |
|---|---|
| **Problems** | The structure is checked against the schema of the version in the `openapi` field. Beyond that, Sorite reports references that lead nowhere or to the wrong kind of part, path parameters that are missing or not in the path, the same `operationId` twice, paths that cannot be told apart, unknown sign-in schemes, and parts that nothing uses |
| **Go to Definition** | From a `$ref` to the part that it names, in this file or another |
| **Find Usages** | Every reference to a part, in the OpenAPI files of the workspace |
| **Rename** | A part with all references to it, as a change that you review first |
| **Completion** | In a `$ref`, the parts that fit there |

## Compare two versions

**Compare** sets the description beside the last commit, another file, or any branch, tag or commit whose name you type.

<ThemedImage
  alt="Changes since shop-1.4.yaml: an operation that is gone and a parameter that is required now are breaking, a property that is gone may break callers, and one change is compatible"
  sources={{
    light: useBaseUrl('/img/docs/guides/openapi/changes-light.png'),
    dark: useBaseUrl('/img/docs/guides/openapi/changes-dark.png'),
  }}
/>

- **Breaking**: callers that followed the older description stop working.
- **May break**: it depends on what callers do. "Likely" says that Sorite is less sure.
- **Compatible**: callers need not change.

What callers send and what they receive are judged apart. A new value of an enum is fine in a request, and may surprise a caller in an answer. **Before** and **Now** lead to both places.

Only the two descriptions are compared. A change in what the program does, without a change in its description, is not seen. So an empty list does not prove that nothing breaks.

## Compare with the code

**Find in Code** looks for the operations among the endpoints of a project, as [framework support](./frameworks.md) finds them.

<ThemedImage
  alt="Three of four operations were found in code; POST /orders was not, and GET /health is in code and not described"
  sources={{
    light: useBaseUrl('/img/docs/guides/openapi/code-light.png'),
    dark: useBaseUrl('/img/docs/guides/openapi/code-dark.png'),
  }}
/>

Operations without an endpoint are marked **not found in code**. Endpoints without an operation are listed below. An endpoint whose address is put together while the program runs cannot be found, so "not found" is not "missing".

## Several files

References to other files are followed inside the workspace folder, and not out of it. A reference to an address on the internet is never opened: it is marked, and the rest is shown. Keep a copy of such a file in the project instead.

## Limits

- A file over 8 MiB is not read, and one description can be made of up to 256 files.
- Swagger 2.0 is not read. Convert it first.
- Code for clients and servers is not generated, and there is no mock server.
- Completion offers parts of the same file only, and there is no text on hover for a reference.
