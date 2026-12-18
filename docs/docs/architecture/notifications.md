---
title: Notifications
---

# Notifications

Every part of Sorite reports what the person should know through one notification service in the core. The native workbench shows it as a notification centre on the right bar, an unread badge, transient notifications for errors and awaited results, and progress in the status bar (unified UI U13, UI-006).

## Who owns what

```mermaid
flowchart LR
  subgraph core["ide-core"]
    src["Tasks, version control,<br/>toolchain installs, file operations,<br/>every core notice"] --> store["notifications<br/>(bounded store)"]
  end
  store -- "Invalidation::Notifications" --> centre["ide-workbench<br/>notifications::Centre"]
  centre --> view["apps/desktop<br/>tool window, badge,<br/>transient, status bar"]
  view -- "dismiss, action, cancel" --> store
```

- **The core** (`ide_core::notifications`, NF-R8) keeps the entries: level, source, title, text, time, repeat count, actions, target and progress. It deduplicates, bounds and redacts them, runs their actions and cancels their operations. It holds no unread state and draws nothing.
- **The workbench model** (`ide_workbench::model::notifications::Centre`) reads the entries changed since its last read, and keeps what belongs to one window: unread marks, the newest-first list, the keyboard selection and the queue of transient notifications.
- **The application** draws the model and forwards input. A hidden centre still follows the core, because the badge and the status bar need it, but it builds no rows.

## The contract

| Part | Rule |
|---|---|
| Report | `Ide::notify(NotificationSpec)` returns an id. A spec with a `key` folds into a live entry of the same source and key: the count goes up and the time moves. |
| Progress | `Ide::notification_progress(id, fraction, text)`, then `Ide::finish_notification(id, level, text)`. Tasks, version control runs, toolchain installs and file operations do this themselves. |
| Read | `Ide::notifications_since(revision)` returns the entries changed after `revision` and the ids still alive; anything else was dismissed or evicted. Every change marks `Invalidation::Notifications` (vocabulary 1.2). |
| Dismiss | `dismiss_notification(id)`; `dismiss_all_notifications()` keeps running operations. Dismissing never stops an operation. |
| Cancel | `cancel_notification(id)` cancels through the operation's own cancellation (task stop, version control kill, install stop). |
| Actions | `run_notification_action(id, index, active)` runs a registered command. An extension's action runs as that extension, with its grants only; a frontend command it names is checked by the core, then carried out by the window. |

**Bounds:** 500 entries (the oldest finished one goes first), titles 200 bytes, text one output line (2,000 bytes), 4 actions, keys 256 bytes. The window keeps the same 500 and shapes text again as plain text: control characters and bidirectional overrides are dropped, a row shows at most 4 lines.

:::warning Untrusted text
Text from tools, providers and extensions is untrusted. The core cuts and redacts it (the PF-012 rules) before it is stored. The window never interprets it as markup. An extension's notification always names the extension, and no notification can draw trust or approval chrome.
:::

## What appears over the editor

Only two kinds of notification appear transiently: errors, and outcomes the person is waiting on (`awaited`, for example a task they ran or a version control operation they confirmed). Routine background work, such as a started operation or an outcome nobody asked for, goes to the centre and the status bar only.

The `native.transient_notifications` setting narrows this further by level (`error`, `warning`, `success`, `info`; all four by default). At most three appear at once. Errors stay until dismissed; others leave after 8 seconds. Dismissing a transient notification leaves it in the centre. Each one is a live region: a screen reader announces errors at once and other levels when it is idle.

## Not built

- Operating-system notifications.
- Notifications kept across restarts.
- Grouping by source in the centre. The list is newest first, and repeats are folded by key.
- Notifications from language server starts, AI runs and local history restores. Their own views report them. A server crash or a failed extension still arrives through the core notice that reports it.
