---
title: Test Lab
description: Find out why a test passes and fails on the same code, when it broke or became slower, and which cases of a parameterised test fail.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Test Lab

**Test Lab** looks into the results that Sorite keeps of your [tests](./testing.md). It shows which tests are flaky, broke or became slower, and helps you find out why. It works for every language whose tests Sorite runs.

<ThemedImage
  alt="Test Lab beside a Python test file. The test test_new_basket_is_empty failed 5 of 10 runs on the same code. The window says that it failed only when other tests ran too: alone it passed 5 times, with others it failed 5 times. Below are two buttons to run it again, and its results with the message of each failure."
  sources={{
    light: useBaseUrl('/img/docs/guides/test-lab/flaky-light.png'),
    dark: useBaseUrl('/img/docs/guides/test-lab/flaky-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Test Lab** and enable it.

## Open a test

- Run **Show Test Lab** from the command palette (**Ctrl+Shift+P**) to see what stands out.
- Put the caret in a test and run **Investigate Test at Cursor**.
- Or select a test in the **Tests** window and choose **Investigate**.

| List | What is in it |
|---|---|
| Pass and fail on the same code | tests that both passed and failed though nothing changed |
| Broke | tests that passed, and have failed in each run since the code changed |
| Slower than before | tests whose time rose and stayed up |
| Slowest | the ten that took longest when they last passed |
| With cases | parameterised tests, those with failing cases first |

## Find out why a test is flaky

Many flaky tests depend on what ran before them. To see whether yours does:

1. Choose how often to run it, for example **5 times**.
2. Choose **Run Alone**.
3. Choose **Run with** and the name of its file or class. The other tests there run too.

Test Lab then compares both. In the picture, the new basket is empty when its test runs alone. After another test it is not, because all baskets share one list.

It names other tests as the cause only when that is unlikely to be chance (below 5 percent). Until then it says that more runs are needed.

**Stop** ends the runs. They are ordinary test runs, so the folder has to be [trusted](../architecture/security.md#workspace-trust).

## See when a test became slower

<ThemedImage
  alt="Test Lab with test_report chosen. It got slower between two revisions, from 20 ms to 90 ms, and a line over the last 9 results shows the step."
  sources={{
    light: useBaseUrl('/img/docs/guides/test-lab/slower-light.png'),
    dark: useBaseUrl('/img/docs/guides/test-lab/slower-dark.png'),
  }}
/>

The line shows how long each run took, oldest on the left. A cross is a failure. The text says when the time changed and between which revisions.

A test counts as slower when it takes at least 30 percent longer and the change stands out from how much its times differ anyway. You can change the 30 percent in the settings of the extension. It takes at least three results before and three after.

The revision is the one that was checked out when the run began, as the version control window last read it. Files that you had not committed are not part of it.

## Cases of a parameterised test

<ThemedImage
  alt="Test Lab with test_discount chosen. It has four cases with their values. Three passed 9 times, and the case 0.05-50-0.02 failed 9 times with the message assert 0.03 == 0.02."
  sources={{
    light: useBaseUrl('/img/docs/guides/test-lab/cases-light.png'),
    dark: useBaseUrl('/img/docs/guides/test-lab/cases-dark.png'),
  }}
/>

Each case stands with its values as the test tool prints them, its results and its message. Sorite reads cases of pytest, xUnit, NUnit, MSTest and JUnit. In Jest, Vitest and Rust, cases are tests of their own.

With JUnit under Maven, cases often have only a number. That is all the report says.

## Where the results are kept

Test Lab keeps nothing itself. Up to 50 results of each test are in the private test history of Sorite, for 30 days if you do not change that. See [History and flaky tests](./testing.md#history-and-flaky-tests). **Clear Test History** removes them.

## Limits

- One case cannot run alone yet.
- Tests run in the order that the tool chooses. Test Lab does not try other orders.
- It does not know which code a test covers, and does not run mutation tests.
- Results from a build server are not read.
