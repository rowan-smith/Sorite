---
title: Coverage Lens
description: See in the editor what the tests ran at each line, which tests ran it, and what an earlier run still covered.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Coverage Lens

**Coverage Lens** shows what the last [coverage run](./testing.md#coverage) says about the line you are at: whether the tests ran it, which of its branches they missed and, with pytest, which tests they were. It works for every language that has coverage in Sorite, and for imported reports.

<ThemedImage
  alt="A Python file after a coverage run. At the line of the caret, a note says that 1 of 2 branches ran, in 1 test. Below it a popup names that test and has the buttons Run These Tests and All Coverage. A line that no test ran has a red background."
  sources={{
    light: useBaseUrl('/img/docs/guides/coverage-lens/line-light.png'),
    dark: useBaseUrl('/img/docs/guides/coverage-lens/line-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Coverage Lens** and enable it. Then run **Run All Tests with Coverage** or **Import Coverage Report…** from the command palette (**Ctrl+Shift+P**). Coverage Lens never runs tests by itself.

## Read a line

- Lines that the tests missed have a red background, and lines that ran in part a yellow one. The signs beside the line numbers are there without Coverage Lens too: `+` ran, `~` ran in part, `-` did not run.
- At the end of the line of the caret a note says how often the line ran, its branches and the number of tests.
- Click the note, or run **Show Coverage at Caret**, for the details. Choose a test to open it, or **Run These Tests** to run only the tests that ran this line.

**Go to Next Line the Tests Missed** and **Go to Previous Line the Tests Missed** take you through the file. Lines next to each other count as one place.

A line without a sign has no result: it holds nothing that can run, was not measured, or has changed since. That is not the same as a line that did not run.

## Edit after a run

The marks stay with their lines while you edit above or below them. A line that you change loses its mark until the next run. When a file had already changed before its report was read, the popup says that the result may belong to another line, and the line gets no colour.

## Compare with an earlier run

With more than one result, the **Tests** window has two choices under **Coverage**:

- **In the editor** chooses the result that the editor shows. A new result is shown as soon as it arrives.
- **Compare lines with** chooses an earlier result. A line that ran there and does not now says **no longer runs**.

<ThemedImage
  alt="The same file after one test was removed. The line that only this test ran is red and says that it no longer runs. In the Tests window, Compare lines with is set to the first run."
  sources={{
    light: useBaseUrl('/img/docs/guides/coverage-lens/lost-light.png'),
    dark: useBaseUrl('/img/docs/guides/coverage-lens/lost-dark.png'),
  }}
/>

Lines are compared by what they say, not by their number, so code that only moved does not count as changed.

## Which tests ran a line

Sorite names tests only where the run itself noted them. Today that is pytest with coverage.py. Other results say that the run did not note it. To estimate which tests a change affects, use [affected tests](./testing.md#affected-tests).

Noting the tests makes a run slower: most where many quick tests share much code. In a made-up project with 2,000 such tests it took 5.4 seconds instead of 2.0. Turn it off with the setting **Note which tests ran each line**. When your project sets `dynamic_context` for coverage.py itself, Sorite leaves that as it is and may not name the tests.

## Settings

Open **Extensions**, choose **Coverage Lens** and go to its settings:

| Setting | At first | What it does |
|---|---|---|
| Colour lines | Missed | Missed and partly run lines, every measured line, or none |
| Say it in words | At the caret | At the line of the caret, at every measured line, or not at all |
| Name lines that ran before | On | While you compare with an earlier run |
| Note which tests ran each line | On | With pytest |

## Limits

- Results stay until you close Sorite or choose **Clear Coverage**; the four newest are kept.
- How often a line ran is shown only when the tool counts it. coverage.py only says whether it ran.
- At most one million pairs of test and line are kept. Beyond that the popup says that some are missing.
- Parametrised tests are named once, without their cases.
