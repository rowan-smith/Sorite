---
title: Cron Studio
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Cron Studio

See what a schedule such as `30 4 * * 1-5` says and when it runs, in your files and in a window where you can change it. This is the bundled extension **Cron Studio** (`sorite.cron`). It is off at first: switch it on in **Extensions**.

<ThemedImage
  alt="Cron Studio beside a GitHub workflow: each schedule in the file is explained at the end of its line, and the window lists the next ten runs"
  sources={{
    light: useBaseUrl('/img/docs/guides/cron-studio/window-light.png'),
    dark: useBaseUrl('/img/docs/guides/cron-studio/window-dark.png'),
  }}
/>

Cron Studio reads schedules. It never runs or plans anything, and it does not know whether a job ran.

## In your files

Sorite knows the schedules of these files and writes what each says after the end of its line:

| File | Read as |
|---|---|
| `.github/workflows/*.yml` | GitHub Actions, with its `timezone` |
| YAML with `kind: CronJob` of `batch/` | Kubernetes CronJob, with its `timeZone` |
| `azure-pipelines*.yml`, and YAML in `.azure-pipelines` or `.azuredevops` | Azure Pipelines |
| `crontab`, `crontab.*`, `*.crontab`, `*.cron`, and files in `cron.d` | Linux crontab, with `CRON_TZ` |

A schedule that its scheduler would refuse is marked in the same place, with the reason.

## Open a schedule

Put the caret on the line and choose **Open in Cron Studio** in the menu of the editor or in the command palette. In any other file, select the schedule first, and then say in the window whose it is. To begin without a file, run **Show Cron Studio**.

When you have changed the schedule, **Put Back…** shows the change to the file before it is made, and adds quotes where YAML needs them. If the file was edited since, open the schedule again from there.

**In This File** lists every schedule of the file in the editor.

## Whose rules {#dialects}

Schedulers read the same text in different ways, so Sorite always names whose rules it follows and never guesses.

| Choice | Checked against | Good to know |
|---|---|---|
| POSIX crontab | The standard | No steps (`*/5`) and no names |
| Linux crontab | cronie 1.7.1 | Names, steps and shortcuts such as `@daily`. Sunday is 0 or 7 |
| Kubernetes CronJob | robfig/cron 3.0.1 | Shortcuts. Sunday is 0 only |
| GitHub Actions | GitHub's documentation | No shortcuts. Once every 5 minutes at most, and runs can be late |
| Azure Pipelines | NCrontab 3.4.0 | Always UTC. A day has to fit **both** day fields |
| Quartz | Quartz 2.5.1 for Java | Seconds first, a year if you like, `?`, `L`, `W` and `#`. Sunday is 1 |

`0 0 13 * 5` shows why this matters. On Linux and Kubernetes it runs on every 13th **and** on every Friday. On Azure Pipelines it runs only when the 13th is a Friday. The window says so.

<ThemedImage
  alt="Cron Studio with a schedule that GitHub would refuse: the wrong part is marked, with the reason below"
  sources={{
    light: useBaseUrl('/img/docs/guides/cron-studio/problem-light.png'),
    dark: useBaseUrl('/img/docs/guides/cron-studio/problem-dark.png'),
  }}
/>

## Runs

The window lists the next ten runs. Write a date in **from** to begin there, such as `2027-03-28` or `2027-03-28 01:00`. **Earlier times** shows the last five before it.

**All times are in UTC for now.** The window names the time zone that the schedule is meant in. When that is not UTC, the runs are at other hours than the list says, and the days on which a clock changes are not shown.

## Setting

| Setting | At first | Does |
|---|---|---|
| Explain in the editor | On | Writes what a schedule says after the end of its line |

## Limits

- The schedules of Spring, Jenkins (`H`) and Dependabot are not known.
- In YAML, a schedule that is written over several lines, with escapes or with `{{ }}` is not read.
- Runs are looked for 50 years ahead. A schedule that never fits, such as February 30, is said to have none.
- At most 200 schedules are found in a file, and a crontab may have 1 MiB.
