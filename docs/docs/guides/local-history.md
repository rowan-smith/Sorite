---
title: Local history
---

# Local history

Local history keeps private copies of your files as you open, save, reload and delete them, so you can compare with or restore an earlier version, even of a deleted file, without version control.

## Turn it on

Local history is **off** until you turn it on for a folder: open **Local History** from the activity bar and tick **Keep local copies**. The choice is kept in your own configuration, never in the folder.

![The Local History panel for a file with two saved copies, each with Compare and Restore buttons.](/img/docs/guides/local-history/local-history-dark.png)

## When a copy is taken

| Moment | Label |
|---|---|
| A file opens | Opened |
| A save finishes | Saved |
| A reload replaces the editor's text | Before reload, or Unsaved changes replaced by reload |
| A multi-file change edits an open file | Before: the change's title |
| A file or folder is deleted in Sorite | Deleted |

A copy identical to the newest one is not stored again.

## Compare and restore

1. Select a file (or a file under **Deleted Files**) in the Local History panel.
2. **Compare** shows a copy beside the current text.
3. **Restore…** opens the usual review. An open file is replaced as one change you can undo; a deleted file comes back as a new unsaved file. Nothing is written until you save.

**Clear History…** removes the folder's copies after a confirmation. Turning history off keeps existing copies until you clear them.

## Privacy and limits

Copies live in your configuration folder (`history/`), readable only by you. They are never uploaded and never sent to an AI provider. Secret files (`.env`, keys, certificates), generated and dependency folders, and your own `[history] exclude` patterns are never copied.

| Setting (`[history]` in `settings.toml`) | Default |
|---|---|
| `max_age_days` | 30 |
| `max_entries_per_file` | 50 |
| `max_file_kib` | 2048 |
| `max_total_mib` | 256 |

Older copies are pruned first.

Detail: [Local history and file operations](../architecture/history-and-file-operations.md).
