---
title: Notifications
---

# Notifications

The native workbench collects everything worth knowing in one place, the **Notifications** tool window on the right bar (the bell). Builds and runs, version control operations, toolchain downloads, file operations and messages from Sorite itself all report there.

## Reading them

- The number on the bell counts unread notifications. Opening the tool window reads them.
- Each card shows the level (information, success, warning or error), the title, who reported it and when, and up to four lines of detail. A repeated notification is one card with a count, for example *(3×)*.
- A card that points somewhere opens it: click it or press **Enter** to go to the file and line, or to the tool window, it names.
- A card's buttons run its actions. A running operation shows its progress, with **Cancel** when the operation can stop.

![The Notifications panel with nothing new: "You're all caught up."](/img/docs/guides/notifications/notifications-dark.png)

## Plans with steps

An operation made of several steps lists them on its card, one a line, each pending, running, done, failed or skipped. Running a [run configuration](./debugging.md) with steps before it, or a compound, does this: the steps before each part, then the part itself. A card lists at most 32 steps. When the run ends the card keeps its outcome and, if a part failed, which part and why.

![A run of the Shop configuration: cargo check done, cargo test running, Start Shop waiting.](/img/docs/guides/notifications/plan-dark.png)

## While something runs

The status bar shows running operations at its left end, for example *cargo build 40%*, or *2 operations running*. Click it to open the notification centre.

## What appears over the editor

Only errors, and the results of something you started (a task you ran, an operation you confirmed), appear briefly above the status bar's right end. Everything else waits in the centre, so background work never covers your code. Errors stay until you dismiss them; others leave after a few seconds and stay in the centre.

To choose which levels may appear this way, set this in `settings.toml`:

```toml
[native]
transient_notifications = ["error", "warning"]
```

## Keyboard

| Key | In the notification list |
|---|---|
| Tab | Reach the list (the selected card), then its buttons |
| Up, Down | Move between cards |
| Enter | Go to what the card points to |
| Delete | Dismiss the card |

*Toggle Notifications* (Search Everywhere, or a key you assign in Keyboard Shortcuts) opens and closes the tool window.

:::note
Dismissing a notification never stops the operation behind it. Use **Cancel** for that. **Dismiss All** keeps running operations listed.
:::
