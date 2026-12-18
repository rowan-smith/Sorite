---
title: Use AI
---

# Use AI

AI in Sorite is optional and off until you configure a provider. Every request is shown to you in full before it is sent, and nothing changes in your files without your review.

## Set up a provider

Add an `[ai]` section to `settings.toml` in your config folder (`~/.config/sorite` on Linux). For a local model server:

```toml
[ai]
base_url = "http://localhost:11434/v1"
model = "qwen2.5-coder"
```

For hosted providers, several models and a route per purpose (chat, inline, edit, agent), see [providers and routing](../architecture/ai.md#providers-and-routing). API keys are read from an environment variable you name (`api_key_env`), or kept in your operating system's credential store (`api_key_store = true`), never in a file. A folder you open cannot configure or enable AI.

![The AI Assistant panel before a provider is set up: "AI is not set up", where to add the ai section, and that the rest of the editor works without it.](/img/docs/guides/ai/no-provider-dark.png)

## What you can do

| Feature | How | What is sent |
|---|---|---|
| Chat | **Ctrl+Shift+I** | Your message and the context you attach (selection, file, problems) |
| Explain, fix, generate tests, review changes | **AI** menu or palette, with the caret or a selection | The definition around the caret, or the selection, plus what the command needs |
| Edit proposals | **AI: Edit Selection…** | The selection and its file; the answer becomes a [review](../architecture/ai.md#edit-proposals) you accept file by file |
| Inline suggestions | **Alt+\\** after **AI: Allow Inline Suggestions in This Folder…** | A few lines around the caret |
| Agent | The **Agent** tab of the AI window, or **AI: Toggle Agent** | Nothing until you approve its plan; then only what its tools read |

Before anything is sent, a preview shows the destination, model, every piece of context and the exact request. **Send** sends it; **Cancel** sends nothing.

## The AI window

In the native workbench, AI lives in a tool window on the right bar (the sparkle icon, or **Ctrl+Shift+I**). It has two tabs, **Chat** and **Agent**, and every control in it can be reached with **Tab** and has a name a screen reader can say.

- **Chat** shows the conversation, then the context you attach (Selection, Current File, Problems, or a file you name), then your message. **Ctrl+Enter** in the message opens the preview; **Preview and Send…** does the same. While an answer streams, **Cancel** stops it; after a failure, **Retry** sends the same request again.
- Files an answer names are listed under it as links only when the file exists in the folder and is not ignored or secret. **Ctrl+click** or **Enter** opens one at its line.
- **Ask** answers in the chat; **Propose edits** turns the answer into a proposal for review.
- The status line says what is happening (waiting for the provider, streaming, failed and why), so a slow or lost provider never leaves you guessing, and typing in the editor carries on.

Every approval is a fixed dialog of Sorite's own, never text from the provider: the request preview, the agent's plan, a task the agent wants to run, inline suggestions for a folder and sharing the debugger's state. **Escape** or **Cancel** always declines, and focus starts on **Cancel**. If what was asked changes while the dialog is open (for example the agent replaces its plan), approving is refused and you are asked to look again.

A proposal opens in a review dialog: each file and each edit has its own checkbox on the left, and the proposed text is on the right, with added and removed lines marked. **Apply selected** applies only what is checked, as one step you can undo.

## Sessions and Agents

While AI is on, the workbench also has a **Sessions** tool window (left) and an **Agents** tool window (right), with the commands **AI: Show Sessions**, **AI: Show Agents** and **AI: New Conversation** in the command palette. They are parts of the [agentic workbench](../architecture/platform/agentic-workbench.md). The Agents window and the full conversation tab are still in progress; for now **New Conversation** opens the AI window above.

- With AI off, none of these exist: no window, command, status item or settings page is registered, so the workbench is the one a build without AI has.
- Nothing AI-related starts with the workbench. Sessions and Agents start working the first time you open one of them or run one of the commands; a layout that only remembers them does not start anything until they are drawn.
- Turning AI off removes them again and closes the windows.

### The Sessions window

![The Sessions window listing three conversations of the shop example](/img/docs/guides/ai/sessions-dark.png)

Sessions lists the conversations of the open workspace, newest first. Each row shows the title, a dot for the state of its newest agent run (idle, working, waiting for your approval, interrupted, failed or completed), when it was last used, how many messages it has, and its branch or worktree when it has one. **Needs approval** marks a conversation whose run waits for you.

| To | Do |
|---|---|
| Start one | **New Conversation** |
| Find one | Type in **Search conversations** (titles); tick **Search text** to search messages too |
| See others | **All workspaces**; **Archived** shows archived ones |
| Open one | Click it, or focus it and press Enter. It opens in its own tab; opening never starts a run or sends anything |
| Rename, archive, reopen, export, delete | Right-click it, or focus it and press Shift+F10 (or the menu key). Rename edits the title in place: Enter keeps it, Escape cancels |
| Delete | **Delete…** in the menu, or Delete on a focused row; you are asked first |

Export writes Markdown, JSON or redacted Markdown (no folder, repository or model details) to a new file you choose; an existing file is never replaced. The window only reads the store while it is shown, and draws only the rows on screen, so long lists stay fast. Search reads at most a bounded amount of text and says when results are partial.

### Conversation history and privacy

Conversations are kept by default, in a private folder of your configuration (`conversations`), never in a project. Secret-looking values are removed before anything is stored. Archived conversations are deleted 90 days after you last used them; you can delete any conversation at once, or export it as Markdown, JSON or a redacted copy without folder, repository or model details. To keep nothing on disk, set `keep_history = false` under `[ai]` in your settings: conversations then last until Sorite closes. Details: [conversation store](../architecture/ai.md#conversation-store).

## The agent

The agent works towards an objective you type, in steps you can see:

1. It proposes a plan without seeing your files. You approve it, or not.
2. It reads files, searches and looks at problems and task results through [typed tools](../architecture/ai.md#agent). Ignored and secret files (such as `.env`) and paths outside the folder are refused.
3. Changes come back as one proposal that opens in the normal review. Nothing is saved for you.
4. Running a build, check or test task needs a second approval that shows the exact command.
5. It stops at its limits (steps, tool calls, tokens, time, files, cost) or when you press **Stop**.

In the AI window, the Agent tab shows the objective, where requests go, the agent's state and each step. When it waits for you it offers **Approve Plan…**, **Run Task…** (or **Decline**) or **Review Proposal**; **Stop** is there whenever it is working, and **Revoke agent permission** takes back the folder's grant.

## Permissions and turning it off

- Sharing a folder's content is a [workspace permission](../architecture/ai.md#permissions-and-grants); sharing the debugger's state is a separate one.
- Keep paths out of every AI request with `exclude = ["private", "*.sqlite"]` under `[ai]`; see [AI exclusions](../architecture/ai.md#ai-exclusions). `.gitignore` is not read yet.
- **View → AI Enabled** turns AI off everywhere. Running requests are cancelled; editing, language features, tasks and debugging carry on unchanged.
- If the provider is down, the request fails with a reason and **Retry**; nothing else is affected.
