---
title: Build reports
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Build reports

Why does this build take so long, and why did it build that again? Cargo and MSBuild can write down what they did. Sorite reads these reports and shows what took long, what set the end, why something was built again, and what changed since another build. This is the bundled extension **Build Detective** (`sorite.build-detective`). It is off at first: switch it on in **Extensions**.

| Tool | Report | Read from |
|---|---|---|
| Cargo | The page of `cargo build --timings` | `cargo-timing*.html`, usually in `target/cargo-timings` |
| MSBuild, `dotnet build` | The binary log of `-bl` | `*.binlog`, of log format 18 and later |

Gradle, CMake and Ninja are not read yet.

## Get a report

**Build and Report** starts your normal build task and asks the tool for a report as well. With several builds in the folder, choose one. It is an ordinary task: the folder has to be trusted, its output is in **Tasks**, and **Cancel** stops it. Nothing is cleaned first, and the saved task is not changed.

**Open Report…** opens a file that is there already, for example one from a colleague that you put into the folder. You can also right-click such a file in the Explorer and choose **Open Build Report**. Opening a report runs nothing.

Both are in the Command Palette too: **Build and Show What Took Long** and **Open a Build Report**.

<ThemedImage
  alt="The Build Detective window with a Cargo report: the build took 2.58 s with 6.03 s of work. What Set the End lists five units, the longest of them serde_core with 1.62 s. What Took Long lists all 24"
  sources={{
    light: useBaseUrl('/img/docs/guides/build-reports/report-light.png'),
    dark: useBaseUrl('/img/docs/guides/build-reports/report-dark.png'),
  }}
/>

## Read it

The first line has two times. **Took** is the time that you waited. **Work** is the time of all steps together. When much of it ran at once, the work is longer than the wait.

| Heading | What it lists |
|---|---|
| What Set the End | The steps that waited for each other until the last one ended. To make the build shorter, start here. Only Cargo records this |
| What Took Long | All steps, the longest first. Choose units or packages for Cargo, and projects, targets or tasks for MSBuild |
| Why It Was Built Again | The reason that the tool gave, such as a file that changed |
| Runs in Every Build | MSBuild targets that name no files, so that MSBuild cannot know if they are up to date |
| Errors and Warnings | With their file and line. They come first when the build failed |

The time of a project or a target does not hold the time that it waited for others. Press **Enter** on a row, or double-click it, to open its file, when it is in an open folder.

<ThemedImage
  alt="An MSBuild report of a second build. Why It Was Built Again says that L.cs changed in Lib.csproj, and that Lib.dll changed for App.csproj"
  sources={{
    light: useBaseUrl('/img/docs/guides/build-reports/why-light.png'),
    dark: useBaseUrl('/img/docs/guides/build-reports/why-dark.png'),
  }}
/>

**A reason is never guessed.** Cargo says its reasons in its output and not on the page. So a build that you start here has them, and a page that you open does not.

<ThemedImage
  alt="The report of a build that failed after 0.98 s. Errors and Warnings comes first, with two errors in P.cs, line 2"
  sources={{
    light: useBaseUrl('/img/docs/guides/build-reports/failed-light.png'),
    dark: useBaseUrl('/img/docs/guides/build-reports/failed-dark.png'),
  }}
/>

## Compare two builds

With two reports open, choose the other one under **Compare with**. **What Changed** lists the steps with the largest differences first. Shorter is green, longer is amber, and the sign says the same.

<ThemedImage
  alt="Two Cargo builds compared. A note says that the builds are not alike: the build before did everything, and this one left out 21 that did not change"
  sources={{
    light: useBaseUrl('/img/docs/guides/build-reports/compare-light.png'),
    dark: useBaseUrl('/img/docs/guides/build-reports/compare-dark.png'),
  }}
/>

Two builds are often not alike: another profile, another compiler, or one that started from nothing. This is said above the list, so that you do not take it for a gain. A Cargo report and an MSBuild report cannot be compared.

## What is kept

The last eight reports stay in memory until you close them, switch the extension off or quit Sorite. Nothing is stored.

An MSBuild log that Sorite asks for is written to a private temporary folder and deleted after reading. Cargo puts its page into the target folder, as it always does.

:::caution
A binary log can hold the environment variables, paths and command lines of the computer that built. Look at who gets it before you send one. Sorite does not show the variables and sends nothing.
:::

## Limits

- Windows and macOS were not looked at by eye, and no screen reader was used.
- Reasons are read from English text. A log of an MSBuild in another language has times but no reasons.
- Logs of MSBuild versions that write a format before 18 are refused, with the format that they have.
- Cargo measures in hundredths of a second.
- A log of more than 1 GiB or a page of more than 64 MiB is not opened.
