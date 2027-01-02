---
title: Snapshots
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Snapshots

Some tests compare what they make with a value that was kept before: a snapshot. When the two differ, somebody has to say which one is right. Sorite lists the new values, shows what differs, and replaces the kept ones when you say so. This is the bundled extension **Snapshot Testing** (`sorite.snapshot-testing`). It is off at first: switch it on in **Extensions**.

**Nothing is ever accepted by itself.** A test that fails stays failed until you choose.

| Tool | New values come from | Accepted here |
|---|---|---|
| insta (Rust) | `.snap.new` files | Yes |
| insta, values in the source | `.pending-snap` files | No, by `cargo insta review` |
| Verify (.NET) | `.received.*` files | Yes, text and pictures |
| Jest, Vitest | what the run in Sorite printed | Yes, when all of the new value is known |
| jest-image-snapshot | `__received_output__`, when its `storeReceivedOnFailure` is on | Yes |
| syrupy (Python) | not known here | No, by `pytest --snapshot-update` |

## Review new values

Run your tests, in Sorite or in a terminal. Then run **Show Snapshots** from the Command Palette. **Show Snapshots of Test at Cursor** lists only those of one test.

<ThemedImage
  alt="The Snapshots window beside receipt.rs: three new values to review, one in a source file and one that is perhaps not used any more. The chosen receipt has a new subtotal and a tax line"
  sources={{
    light: useBaseUrl('/img/docs/guides/snapshots/review-light.png'),
    dark: useBaseUrl('/img/docs/guides/snapshots/review-dark.png'),
  }}
/>

Lines with **-** are only in the expected value, lines with **+** only in the new one. **Compare Side by Side** opens the whole file in a comparison tab. When both values hold the same JSON and only spaces or the order of keys differ, that is said.

Above the lines stands what the last run of the test said, when it was, and at which revision. If the test file changed since, run it again first.

| Group | Meaning |
|---|---|
| New values to review | They can be accepted here |
| New values in source files | The tool has to write them |
| Failed, new value not known | The test failed about it, but what was printed is not the whole value |
| Accepted, test not run since | The file already holds what the last run made |
| Perhaps not used any more | No known test has this name, or its test file is gone |
| No difference known | The rest. This does not say that the test passed |

## Accept or reject

**Accept…** is for the chosen value. To take several, tick their boxes, or **All**, and choose **Accept Ticked…**. Filter the list first to tick only some of it.

<ThemedImage
  alt="The question before three snapshots are accepted. It names each file that is written, moved or deleted"
  sources={{
    light: useBaseUrl('/img/docs/guides/snapshots/accept-light.png'),
    dark: useBaseUrl('/img/docs/guides/snapshots/accept-dark.png'),
  }}
/>

Sorite names every file before it changes one. All of them change together: if one cannot be changed, the others go back to what they were. It refuses when a file changed since you saw it, or is open with changes that are not saved.

**Undo** in the window puts all the files back, also the deleted ones, until you close Sorite. Files that changed after you accepted are left alone.

**Reject…** deletes the files with the new values and leaves the expected ones as they are. The test fails until its code makes the expected value again.

## Compare pictures

<ThemedImage
  alt="Two bars of a chart are marked where the new picture differs from the expected one. Below the tools: 2520 of 144000 pixels differ, every difference counts"
  sources={{
    light: useBaseUrl('/img/docs/guides/snapshots/picture-light.png'),
    dark: useBaseUrl('/img/docs/guides/snapshots/picture-dark.png'),
  }}
/>

Every pixel counts at first. To leave something out while you look:

- **Tolerance**: how much a colour channel may differ, from 0 to 255.
- **Leave Out Area**: a part of the picture, as left, top, width and height in pixels.

The window always says what was left out. Both are forgotten when you choose another snapshot, and your tests do not know of them. What you accept is always the whole new picture.

## When the tool has to do it

Some values can only be written by the tool. The window says why, and gives the command to copy. Sorite does not run it for you.

<ThemedImage
  alt="A new value of an inline snapshot, with the command cargo insta review to copy"
  sources={{
    light: useBaseUrl('/img/docs/guides/snapshots/inline-light.png'),
    dark: useBaseUrl('/img/docs/guides/snapshots/inline-dark.png'),
  }}
/>

Paths in a command start at the folder that is open in Sorite. Run it there, or shorten the path.

"Perhaps not used any more" is a guess from the names of the tests. A test that makes its names while it runs looks the same. Sorite deletes none of them.

## With the keyboard

In the list, the arrow keys go through the rows. **Enter** and **Space** tick a snapshot, or open and close a group.

## What it does not do

- Jest and Vitest print only what differs. If the new value cannot be worked out line by line, or was cut, it is listed as not known.
- Vitest stops a test at its first difference. Others in the same test show up after the next run.
- Playwright's pictures, binary snapshots of insta and the new values of syrupy are not read.
- Links to other files are not followed.
- Files are read only while the window is open: at most 5,000 snapshot files of up to 4 MiB each.
