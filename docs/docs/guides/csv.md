---
title: CSV files
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# CSV files

Two bundled extensions help with CSV and TSV files. **Rainbow CSV** (`sorite.rainbow-csv`) works in the editor, and [**Data Tools**](data-tools.md) (`sorite.data-tools`) shows the file as a table. Both are off at first. Turn on what you want in **Extensions**.

## Columns in the editor

Each field has the colour of its column. The status bar says which column the caret is in, by its name when the first record has names. Rest the pointer on a field to see the same about it.

<ThemedImage
  alt="Bookings as CSV with each column in its own colour; the last field of a short record and the extra field of a long one are in the error colour"
  sources={{
    light: useBaseUrl('/img/docs/guides/csv/columns-light.png'),
    dark: useBaseUrl('/img/docs/guides/csv/columns-dark.png'),
  }}
/>

A field in quotes can have separators, doubled quotes and line ends in it. It stays one field of one colour.

### Mistakes

These are in the error colour, and the status bar counts them:

- the last field of a record that has fewer fields than the first record,
- the fields that a record has more than the first one,
- a quote inside a field that does not begin with one, and text after a closing quote,
- a quote that is never closed.

Click the status bar item to go from one to the next. Empty lines are not records.

### From field to field

| Command | Goes to |
|---|---|
| **Go to Next Column**, **Go to Previous Column** | The field beside it, then the next or previous record |
| **Go to Next Record in the Same Column**, **Go to Previous Record in the Same Column** | The same column one record further |
| **Go to Next Mistake in the Table**, **Go to Previous Mistake in the Table** | What is wrong in the file |

They are in the command palette, and you can give them keys in **Keyboard Shortcuts**.

### The separator

Sorite takes the comma, semicolon, tab or pipe that the first line has most often, and always the tab in `.tsv` and `.tab` files. If that is wrong, choose the **Separator** in the settings of Rainbow CSV. There you can also turn off **Mark mistakes**.

## Table

With Data Tools on, run **Show CSV File as Table**.

<ThemedImage
  alt="The bookings beside a table of them, ordered by the nights, the longest stay first"
  sources={{
    light: useBaseUrl('/img/docs/guides/csv/table-light.png'),
    dark: useBaseUrl('/img/docs/guides/csv/table-dark.png'),
  }}
/>

- Click the head of a column to order by it. Click again for the other way round, and once more for the order of the file. Numbers are ordered by size, and empty fields come last.
- Type in **Only records with** to see the records that have a text in any field.
- Click a field to go to it in the file. Its menu copies the value or the whole record.

The table never changes the file. To change a value, click it and edit it in the editor; the table follows.

## Limits

- Columns are not lined up in the editor. Use the table for that.
- Lines with more than 4,096 characters have no colours.
- The status bar and the steps work in files up to 64 MiB, the table up to 32 MiB and 1,000 columns.
- At most the first two million records are read.
