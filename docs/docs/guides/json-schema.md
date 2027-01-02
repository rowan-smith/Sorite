---
title: JSON Schema
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# JSON Schema

Write a JSON Schema with help for the draft it is written in, see it as a tree, follow its references, check files against it, make example data and compare versions. This is the bundled extension **JSON Schema Studio** (`sorite.json-schema`). It is off at first: switch it on in **Extensions**.

Checking your settings and data files against a schema works without it. See [Schemas](../architecture/supporting-files.md#schemas).

Sorite knows **Draft 4, 6, 7, 2019-09 and 2020-12**, in JSON and YAML. It never fetches a schema for this by itself, and runs nothing.

## See what a schema says

Open a schema and run **Show JSON Schema** from the Command Palette. A file is a schema when its `$schema` names a draft, or when it is called like `order.schema.json`.

<ThemedImage
  alt="JSON Schema Studio beside order.schema.json: the properties of an order with their types, which of them are required, and the definition of a line opened"
  sources={{
    light: useBaseUrl('/img/docs/guides/json-schema/structure-light.png'),
    dark: useBaseUrl('/img/docs/guides/json-schema/structure-dark.png'),
  }}
/>

Each row is a schema inside the schema: its name, what it accepts, whether it is required, what it refers to, and its title. **Go to Source** and **Go to Definition** lead into the text, also into other files. A double click or **Enter** does the same as **Go to Source**. With the tree in focus, the arrow keys go through it and open what is closed.

Above the tree stand **remarks**: references that lead nowhere, keywords that do nothing in this draft, and what a check does not look at. The window follows your text, saved or not.

## Check a file

Open the file you want to check, choose **Check** in the window and then **Check** with the name of the file. **Check File…** takes any other. JSON, YAML and TOML can be checked.

<ThemedImage
  alt="An order in YAML that does not follow the schema in three places: an unknown item, a count of 0, and a property that is misspelt"
  sources={{
    light: useBaseUrl('/img/docs/guides/json-schema/check-light.png'),
    dark: useBaseUrl('/img/docs/guides/json-schema/check-dark.png'),
  }}
/>

Each mistake has two links: one to the value, and one to the rule in the schema that it does not follow. The check is made again while you write in the file or in the schema.

If something in the schema cannot be checked, that is said, and the result is never only "follows the schema".

### Check files while you write them

In **Files**, type which files the schema is for, such as `config/*.json`, and choose **Use for These Files**. Sorite writes a line into `.sorite/schemas.toml` of the project and shows it to you. It counts at once, and for everyone in the project once you save and commit it. These files then get mistakes, completion and help from your schema, with or without this extension.

## Make example data

In **Samples**, choose how many values you want and then **Make Samples**. The same seed makes the same values again. **Open as Document** puts them into a new document that is not saved.

<ThemedImage
  alt="Two made-up orders. Their numbers do not fit the pattern in the schema, and the window says so above them"
  sources={{
    light: useBaseUrl('/img/docs/guides/json-schema/samples-light.png'),
    dark: useBaseUrl('/img/docs/guides/json-schema/samples-dark.png'),
  }}
/>

Each value is checked with the schema after it is made. Patterns and some other rules cannot be followed while data is made, and then the window says what does not fit. When nothing can be made that fits, that does not mean that nothing could.

## Compare two versions

In **Compare**, choose **With Last Commit**, **With File…**, or type a branch, tag or commit.

<ThemedImage
  alt="Three changes since an older version: a lower maximum and a new maximum length accept less, one more item accepts more"
  sources={{
    light: useBaseUrl('/img/docs/guides/json-schema/changes-light.png'),
    dark: useBaseUrl('/img/docs/guides/json-schema/changes-dark.png'),
  }}
/>

| | |
|---|---|
| **Accepts less** | Data that was accepted may be refused now |
| **Unclear** | The keyword alone does not say it. Look at it yourself |
| **Accepts more** | Data that was refused may be accepted now |
| **Note** | Only titles, descriptions and the like |

Whether one schema accepts all that another does cannot be worked out in general. Each keyword is therefore compared on its own, in this file. A change in a file that it refers to is not seen here: compare that file.

## While you write

| | |
|---|---|
| **Problems** | The schema is checked with the schema of its draft. Beyond that: references that lead nowhere, keywords that the draft does not have, and keywords beside a `$ref` that are ignored up to Draft 7 |
| **Hover** | What a keyword means, and since or until which draft it counts |
| **Completion** | The keywords of the draft, and in a `$ref` the definitions of this file and the schemas in others |
| **Go to Definition** | From a reference to what it names, in this file or another |
| **Find Usages** | Every reference to a definition, in the schemas of the workspace |

## References

A reference is followed to a place in the same file, to another file inside the open folder, to an address (`$id`) or an anchor of a schema that is loaded with it, and to the drafts themselves, which are part of Sorite. `$dynamicRef` and `$recursiveRef` are followed.

A schema on the web is used only when you downloaded it before, which Sorite asks about. Files outside the open folder are never read for a reference.

## Limits

- `format` is not checked. The specification makes it a note, and the window says which formats are not checked.
- A `pattern` is read by another engine than that of JavaScript. What it does not know, such as looking ahead, is not checked, and that is said.
- A `$vocabulary` of your own is not followed.
- Definitions cannot be renamed with their references yet.
- A schema file may have up to 4 MiB, and the tree shows up to 20,000 parts.
