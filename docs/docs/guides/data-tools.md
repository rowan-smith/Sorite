---
title: Data Tools
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Data Tools

The **Data Tools** window asks a question of a text: which values match, what it looks like as YAML, how it differs from another file, what a token says. Everything happens on your computer. Nothing is sent, and no text, key or result is saved or logged.

Data Tools is a bundled extension that is off at first. Turn it on in **Extensions**, then run **Show Data Tools** from the command palette.

## What a tool is asked about

- **The open file**, as it is in the editor, saved or not.
- **The selection**, when there is one. If you go to a value from the results, the same part stays in question.
- **Own text**, when you tick it: a text that you type or paste into the window. It is gone when Sorite ends.

The answer follows what you type after a short pause. A text can have up to 8 MiB, a table 32 MiB, and JSON, YAML or TOML up to half a million values.

## Query

Write a JSONPath, as [RFC 9535](https://www.rfc-editor.org/rfc/rfc9535) defines it. It works on JSON, JSON with comments, YAML and TOML.

<ThemedImage
  alt="A query over a file of orders: the three items that were paid and cost more than 6, each with its path"
  sources={{
    light: useBaseUrl('/img/docs/guides/data-tools/query-light.png'),
    dark: useBaseUrl('/img/docs/guides/data-tools/query-dark.png'),
  }}
/>

| Query | Finds |
|---|---|
| `$.orders[0].customer.name` | One value |
| `$.orders[*].id` | The `id` of each order |
| `$..price` | Every `price`, however deep |
| `$.orders[-1]` | The last order |
| `$.orders[?@.paid == false]` | The orders that are not paid |
| `$.orders[?length(@.lines) > 1].id` | The ids of orders with more than one line |

Click a result to go to its value. Its menu copies the path. The functions `match` and `search` are not there; Sorite says so when a query uses them.

## Convert

JSON, YAML and TOML become one another. **Copy** takes the result, **Open in New Tab** makes a new file of it, and **Replace** puts it where the text stands, as one step to undo.

<ThemedImage
  alt="The file of orders beside the same data as YAML"
  sources={{
    light: useBaseUrl('/img/docs/guides/data-tools/convert-light.png'),
    dark: useBaseUrl('/img/docs/guides/data-tools/convert-dark.png'),
  }}
/>

Numbers keep their digits: `6.50` stays `6.50`. What the other format cannot hold is said above the result, such as comments, the aliases of YAML, or a `null` in TOML.

## Compare

Choose another open file. Only what the two say counts, not the order of the names, the spaces or the format, so a YAML file can be compared with a TOML file.

<ThemedImage
  alt="Four differences between a YAML file and a TOML file, with both values and the path of each"
  sources={{
    light: useBaseUrl('/img/docs/guides/data-tools/compare-light.png'),
    dark: useBaseUrl('/img/docs/guides/data-tools/compare-dark.png'),
  }}
/>

For lists you choose whether to find items that were added or removed, to ignore the order, or to compare the first with the first. Click a difference to go to it. Its menu also leads to the value in the other file.

## Table

Shows a CSV or TSV file as a table, whose columns you can order and whose records you can filter. See [CSV files](csv.md#table).

## Make data

The text is an example, or a JSON Schema when you tick **From a JSON Schema**. Sorite makes up to 10,000 items like it, with names, addresses, dates and numbers that fit. The same **seed** makes the same data on every computer. A rule of a schema that is not followed is named above the result.

The data is for tests. Do not use it for passwords or keys: who knows the seed knows the data.

## Encode, decode and hash

- Base64, Base64 for addresses, URL encoding, hex, HTML entities and the inside of a JSON string, in both directions.
- SHA-256, SHA-512, SHA-1 and MD5. The last two are marked **not for security**. The hash of a whole file is that of the saved file, with its line ends, so it matches what `sha256sum` says once the file is saved.

## Read a token

**Read Token** shows the header and the claims of a JSON Web Token, and its times in words. Anyone can write a token, so Sorite says first whether the signature was checked. Give the shared secret as the **key** to check HS256, HS384 and HS512. Tokens signed with a key pair, such as RS256, are shown but not checked.

## Limits

- XML is not there yet.
- A JSON Schema is used here to make data.
- The results show the first 1,000 matches or differences.
