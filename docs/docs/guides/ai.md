---
title: Use AI
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Use AI

AI in Sorite is optional and off until you configure a provider. Every request is shown to you in full before it is sent, and nothing changes in your files without your review.

## Set up a provider

Add an `[ai]` section to `settings.toml` in your config folder (`~/.config/sorite` on Linux). For a local model server:

```toml
[ai]
base_url = "http://localhost:11434/v1"
model = "qwen2.5-coder"
```

Until you do, **AI > Chat** (**Ctrl+Shift+I**) opens a small dialog that says AI is not set up or is turned off (with **Turn AI On**), and the rest of the editor works as before.

![The dialog AI > Chat shows before a provider is set up: "AI is not set up", where to add the ai section, and that the rest of the editor works without it.](/img/docs/guides/ai/no-provider-dark.png)

For hosted providers, several models and a route per purpose (chat, inline, edit, agent), see [providers and routing](../architecture/ai.md#providers-and-routing). API keys are read from an environment variable you name (`api_key_env`), or kept in your operating system's credential store (`api_key_store = true`), never in a file. Set, remove or move a key under **API keys** in **Settings > AI Assistance**:

![The API keys section of the AI Assistance settings: one provider's key is in the credential store, with Set Key and Remove Key; another's is in an environment variable, with Move to Credential Store.](/img/docs/guides/ai/keys-dark.png)

Sorite never passes a variable that you name in `api_key_env` to a task, a tool or a debugger. A terminal has your whole environment.

A folder you open cannot configure or enable AI.

## What you can do

| Feature | How | What is sent |
|---|---|---|
| Chat | **Ctrl+Shift+I** (a conversation tab in **Chat** mode) | Your message, the context you attach (selection, file, problems) and the conversation's recent questions and answers |
| Explain, fix, generate tests, review changes | **AI** menu or palette, with the caret or a selection | The definition around the caret, or the selection, plus what the command needs |
| Edit proposals | **AI: Edit Selection…** | The selection and its file; the answer becomes a [review](../architecture/ai.md#edit-proposals) you accept file by file |
| Inline suggestions | **Alt+\\** after **AI: Allow Inline Suggestions in This Folder…** | A few lines around the caret |
| Agent | A conversation tab in **Agent** mode (**AI: New Conversation**); watch runs in the **Agents** window (**AI: Toggle Agent**) | Nothing until you approve its plan; then only what its tools read |

Before anything is sent, a preview shows the destination, model, every piece of context and the exact request. **Send** sends it; **Cancel** sends nothing.

## Chat

The chat lives in conversation tabs (it had its own tool window before). **AI > Chat** (**Ctrl+Shift+I**) opens the conversation the chat last answered in, or a new one, in **Chat** mode; the **Mode** row at the top of any conversation tab switches between **Agent** and **Chat**. Every control can be reached with **Tab** and has a name a screen reader can say.

![A conversation tab in Chat mode: the question, the answer with a link to src/lib.rs, and the attach buttons and message box below](/img/docs/guides/ai/chat-dark.png)

- Attach context with **Selection**, **Symbol**, **Diagnostics**, **Search results** or a file you name. They come from the editor you last used, even with the conversation tab in front of it.
- **Ctrl+Enter** in the message opens the preview; **Preview and Send…** does the same. The question and the answer are saved in the conversation, and the next question carries its recent questions and answers.
- While an answer streams it shows in the transcript; **Cancel** stops it; after a failure, **Retry** prepares the same request again.
- **Ask** answers in the conversation; **Propose edits** turns the answer into a proposal for review.
- **New Chat** starts a new conversation; the old one stays in Sessions.
- Explain, fix and the other AI commands from the editor each start a new conversation and open it. **AI: Edit Selection…** keeps you in the editor: its proposal opens in the review dialog, and the request is kept in a conversation too.
- Files an answer names are listed under **Files:** as links only when the file exists in the folder and is not ignored or secret. **Ctrl+click** or **Enter** opens one at its line.
- The status line says what is happening (waiting for the provider, streaming, failed and why), so a slow or lost provider never leaves you guessing, and typing in the editor carries on.

### Find context in the index

Write your question first, then press **Find Context in Index** under the attach buttons. Sorite looks up the names your question mentions in its symbol index and lists the declarations it found: a name in backticks counts most, then names like `apply_discount` or `CartService`, then plain words. Press **Add** next to the ones you want; nothing is attached until you do. **Hide** clears the list.

<ThemedImage
  alt="A question naming basket_total, with_vat and discounted, and three suggestions from the symbol index, each with an Add button and its file and line."
  sources={{
    light: useBaseUrl('/img/docs/guides/ai/context-suggestions-light.png'),
    dark: useBaseUrl('/img/docs/guides/ai/context-suggestions-dark.png'),
  }}
/>

- No language server is started and nothing is sent to find them. The lookup reads the index Sorite already keeps (see [Search and problems](./search-and-problems.md)), on a background thread.
- Files that may not be shared (sharing off, `[ai] exclude`, ignored or secret files) are never suggested.
- Suggestions are matched by name, not meaning, so they are labelled **derived**. A question that describes code in words only ("the test client") may find nothing; attach the file or name the function in backticks instead.
- If you edit a file after asking, the list says the index changed and asks you to find again. A suggestion whose name is no longer on its line is refused when you add or send it.

The preview lists every piece of context with its source and class before anything is sent: **observed** for text Sorite read (files, selection, problems, test results), **derived** for what Sorite worked out (index matches, language-server answers, affected tests, framework facts). A declaration already inside a file you attached is sent once.

<ThemedImage
  alt="The request preview with “Context shared (source, class): declaration src/lib.rs lines 8-12 (derived)” above the exact request."
  sources={{
    light: useBaseUrl('/img/docs/guides/ai/context-preview-light.png'),
    dark: useBaseUrl('/img/docs/guides/ai/context-preview-dark.png'),
  }}
/>

### Evidence and citation checks

After an answer, the conversation tab lists the evidence that was shared (**Evidence shared:**, with each item's class) and then what Sorite found when it checked the answer's citations.

<ThemedImage
  alt="An answer citing src/lib.rs:9, basket_total and with_vat, which Sorite found, and src/coupons.rs:3 and apply_coupon, which it flagged in warning colour."
  sources={{
    light: useBaseUrl('/img/docs/guides/ai/citations-light.png'),
    dark: useBaseUrl('/img/docs/guides/ai/citations-dark.png'),
  }}
/>

- **Files** such as `src/lib.rs:9` are **Found** when the file is in your folders, may be shared, and has that line. They are **Flagged** when there is no such file, the file may not be shared, the line is past the end, or you edited the file after it was shared.
- **Names** in backticks are **Found** when they appear in what was shared, or Sorite's symbol index declares them. Otherwise they are **Flagged** as "not in the shared context and not declared in the open folders". Looking a name up reads the index on a background thread and starts nothing.
- **Found** means the file or name exists. It does not mean the claim about it is right.
- Common words in backticks (`None`, `true`, numbers) are not citations. At most 32 files and 32 names are checked per answer. A file cited with a line is read to count its lines (up to 256 KiB per file, 1 MiB per answer); past that, the citation says its lines were not checked.

### Links to results

An answer can point to something Sorite produced, and the conversation lists it under **Results:** as a link that opens the view where that result lives. Each link starts with what it rests on, as a word and an icon:

<ThemedImage
  alt="Under an answer, Results lists Observed: change to src/lib.rs with an eye icon and Derived: the Inspections tab with a layers icon."
  sources={{
    light: useBaseUrl('/img/docs/guides/ai/references-light.png'),
    dark: useBaseUrl('/img/docs/guides/ai/references-dark.png'),
  }}
/>

| Label | Meaning |
|---|---|
| **Observed** (eye) | Something Sorite ran or read: a test run, a profile, a file's change, a tool's result |
| **Authoritative** (shield) | A fact a language provider marks authoritative |
| **Derived** (layers) | Computed by Sorite and possibly wrong: analyses, inspections, predictions |
| **Hypothesis** (sparkle) | The model's own claim. **Uncited** when none of the evidence it cites exists |

| Written in the answer | Opens |
|---|---|
| `` `test-run:3` `` | the **Tests** window |
| `` `profile:2` `` | the **Profiler**, with that profile selected |
| `` `change:src/lib.rs` `` | the comparison of the file's change |
| `` `evidence:4` `` | the record on its agent session's card in **Agents** |
| `` `view:architecture` ``, `` `view:inspections` ``, `` `view:refactoring` `` | that view |

Sorite links only what exists now: the run, the profile, a changed file you may share, and evidence of this conversation's own agent sessions. A name that matches nothing, or evidence that two of the conversation's sessions both have, stays plain text. At most 16 per answer. Agents are told to write these; in chat you can ask for them. The **Agents** window labels each evidence record the same way.

### Workflows that cite evidence

Three AI commands build their answer on what Sorite has computed:

| Command | Shares | Answer |
|---|---|---|
| **AI: Review Changes with Evidence** | Uncommitted changes, all problems, and the affected tests if you ran **Find Affected Tests** | Two parts: **Evidence** (what the shared items show) and **Commentary**, where every opinion starts with "Hypothesis:" |
| **AI: Explain Architecture** | The project graph and the framework facts Sorite detected | Words |
| **AI: Document Code** | The selection or the definition around the caret | Documentation comments as an edit proposal you review |

A source with nothing to give is listed in the preview as missing, with what to do (for example "run Find Affected Tests"), and nothing is made up in its place. None of the three commits, runs tests or changes files on its own.

Every approval is a fixed dialog of Sorite's own, never text from the provider: the request preview, the agent's plan, a task the agent wants to run, inline suggestions for a folder and sharing the debugger's state. **Escape** or **Cancel** always declines, and focus starts on **Cancel**. If what was asked changes while the dialog is open (for example the agent replaces its plan), approving is refused and you are asked to look again.

A proposal opens in a review dialog: each file and each edit has its own checkbox on the left, and the proposed text is on the right, with added and removed lines marked. **Apply selected** applies only what is checked, as one step you can undo.

## Sessions and Agents

While AI is on, the workbench also has a **Sessions** tool window (left) and an **Agents** tool window (right), with the commands **AI: Show Sessions**, **AI: Show Agents** and **AI: New Conversation** in the command palette. They are parts of the [agentic workbench](../architecture/platform/agentic-workbench.md).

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

Export writes Markdown, JSON or redacted Markdown (no folder, repository or model details) to a new file you choose; an existing file is never replaced. The window only reads the store while it is shown, and draws only the rows on screen, so long lists stay fast. Search reads at most a bounded amount of text and says when results are partial. While it reads, the list says **Searching…** and you can go on typing.

Messages are saved in the background, normally within a few milliseconds. When one cannot be saved, for example because the disk is full, it stays in the conversation, Sorite tells you and marks the conversation in Sessions, and saving is tried again with the next message and when you close Sorite.

![The Sessions window saying that the conversation "Why does the VAT test fail?" is not saved, with the system's reason, above the list that still shows its four messages.](/img/docs/guides/ai/unsaved-dark.png)

### Conversation tabs

![A conversation tab: the question, the answers, a link to src/lib.rs, and the message box with Send](/img/docs/guides/ai/conversation-dark.png)

A conversation opens in an editor tab, which splits, moves and closes like any other. **AI: New Conversation** (or **New Conversation** in Sessions) opens an empty one; the conversation is saved when you send its first message.

1. Type what the agent should do in **Message**. To point it at a file, type its path in the field above and press **Reference File**: the file is inserted as `@path` only if it is a file of the open folders that the AI may see (not ignored or secret).
2. Tick **May propose changes** if the run may propose edits; without it the run only looks.
3. Press **Send** (or Ctrl+Enter, ⌘+Enter on macOS). Without prices configured, first tick that you accept an unknown cost.
4. The run's state shows above the transcript. When it waits for you, it says **Waiting for your approval** with **Review Plan…**, **Review Task…** or **Review Proposal**. These open Sorite's own approval dialogs; nothing in the transcript can approve anything.

| What | How it works |
|---|---|
| Model | **Model** picks one of your configured models for this conversation, or the agent route. Only configured models are offered |
| History | A message in an existing conversation starts a new run with the last 8 messages (at most 8 KiB) as context. The first time, and again whenever the model or provider changes, Sorite asks before that history is sent (**Send History**). The answer is forgotten when AI is turned off |
| Links | Files the answers name appear under **Files:**; Ctrl+click on a path in the transcript works for those files only |
| Long conversations | The newest 64 messages show; **Show earlier messages** reads 64 more, up to 512 |
| Closing | Closing the tab stops nothing; the run goes on and its outcome is written to the conversation |

Opening or reopening a conversation sends nothing and starts no run. Limits: [conversation tabs](../roadmap/limitations.md#extensions-profiles-ai).

### The Agents window

![The Agents window: a run waiting for its plan's approval, with Review Plan, Stop and Revoke permission, and a stopped run below](/img/docs/guides/ai/agents-dark.png)

**Agents** (right bar, or **AI: Toggle Agent**) lists the agent runs of the open workspace, newest first, or only those of the conversation tab in front (**This conversation**). Each card shows:

- the objective, its state and a dot for it, and a link to its conversation;
- what it is doing now, and its progress against its limits (steps, tool calls, files, tokens, cost);
- the folders it works in, and whether it **may propose changes** or **looks only**, and the files it has read or changed;
- **Programs**: the memory, number of processes and processor time of the programs its agent session started (debugged programs, tests, builds), every process below them included, as last sampled. After they ended it says how much memory they had at most. A run without a session starts no programs and works inside Sorite.

The buttons are the same as in the run's conversation tab: **Review Plan…**, **Review Task…** or **Decline**, **Review Proposal**, **Stop** and **Revoke permission**. **Stop** ends only that run. When a run waits for you, the Agents and Sessions icons show how many are waiting. Hiding the window or closing a tab never stops a run.

#### Which folders a run may change, and when it is out of date

![An agent run's card: May propose changes in: project, and in orange Out of date: files changed since read: lib.rs](/img/docs/guides/ai/agent-freshness-dark.png)

A run that may propose changes owns folders: by default every folder open when it starts, or the folders its agent session's request names once you approve it. The card says **May propose changes in:** and names them. Two such runs can work at once only in folders that are clearly independent. Sorite refuses the second run when the folders are nested or the same through a link, are in one repository, or are linked by one project (a Cargo workspace, or a `.csproj` reference). It also refuses while it cannot tell yet, for example before projects are discovered. A run never widens its own folders: only your approval of its session request does.

When you edit, save or check out a file the run read, or its diagnostics, test results or project facts change, the card shows **Out of date:** and names what changed. Sorite then refuses the run's next task until it reads those files again, and a proposal built on old text is refused at review as before. Nothing is rebased or overwritten for you. Your own applied proposals do not make the run out of date.

Limits: a run tracks up to 256 files and 64 pieces of evidence. Beyond that, or after the file watcher had to rescan, the card says it **may be** out of date rather than naming files.

#### External agents

![An external agent's card in the Agents window: External agent (dogfood.bridge/external), not Sorite's model; State: running; Now: Checking how with_vat rounds; Tool calls 3/24; Stop](/img/docs/guides/ai/external-agent-dark.png)

An agent that runs outside Sorite, with its own model, gets a card of its own: **External agent (…), not Sorite's model**, its state, what it says it is doing (**Now:**), its tool calls against its limit, the folders it may propose changes in and **Out of date:** when they changed. **Stop** ends its run. An external agent uses the same tools as Sorite's agent, but only those that look at things; it never proposes or applies changes on its own, and it starts only while AI is on and you have allowed sharing for every open folder, because its reads have no preview. Turning AI off ends its run. Today this is used for [development dogfooding](../development/dogfooding.md#claude-mcp) only.

The window keeps up to 8 working and 16 ended runs. On Linux and Windows it also shows [agent debugging sessions](#agent-debugging), with **Interrupt**, **Resume**, **Take Over** and **End Session**.

### Agents & Skills

![The Agents & Skills tab: a list of one agent, three skills and two instruction files; on the right the agent "reviewer" with its format, where it applies, the model it asks for, the tools and skills it names, and its text](/img/docs/guides/ai/agent-definition-dark.png)

Projects can hold files that tell AI tools how to work there: `AGENTS.md`, skills, and definitions of agents. Choose **Agents & Skills** in the **AI** menu, or run it from the command palette, to see which files the open folders have, what each says, and which part of the project it applies to.

These files are definitions. The agents working right now are in [the Agents window](#the-agents-window).

- The buttons above the list choose between **Agents**, **Skills** and **Instructions**. Type in the filter to find a name, or turn on **Only files with problems**. The arrow keys move through the list.
- The right side shows where the file is, what it applies to, problems found in it, and its text.
- **Edit File** opens the file in the editor. The page follows changes to the listed files, and new files next to them or in `.skills` and `.claude`. Press **Refresh** after adding an `AGENTS.md` in a folder that had no such file.
- For instructions deeper in a project, the page also lists the ones above them, from the widest to the nearest.
- Agents or skills with the same name are all listed, with a note. Sorite does not pick one for you.

Reading these files runs nothing. A tool, a permission or a hook that a file names is shown and has no effect in Sorite: a tool of another product is marked **not a Sorite tool**, and one of Sorite's own is not granted by being named.

#### Use a file in your conversations

![The Instructions list with AGENTS.md chosen for conversations: Used in conversations, as you reviewed it](/img/docs/guides/ai/agent-instructions-dark.png)

Sorite sends none of these files on its own. After you have looked at the text, choose:

- **Use in Conversations** to add it to every message and edit request in this workspace, or
- **Attach to Next Message** to add it once.

The file then appears in the message's preview before anything is sent, like any other context. It needs permission to share the folder, and the usual limits apply. The model is told that the text is information from your project and cannot give it tools or approval.

Your choice is tied to the text you reviewed. When the file changes, Sorite leaves it out and says so until you review it and choose it again. **Stop Using** ends it. You can choose up to 32 files per workspace.

Chosen files go to conversations and edit requests. [Agent runs](#the-agent) do not get them; you choose files for each run [below](#use-files-in-an-agent-run).

#### Use files in an agent run

![The dialog "Project files for this run" with an instruction file and a skill ticked and an agent definition left out](/img/docs/guides/ai/run-files-dark.png)

An agent run starts without any of these files, whatever your conversations use. To send some with a run, press **Project Files…** under the message, tick them and press **Use These Files**. You can tick up to 8 files of your project, 32 KiB together, and one agent definition. Personal files cannot be ticked.

![The review of a run: where it goes, what the files cost over the whole run, and the exact text of each file](/img/docs/guides/ai/run-review-dark.png)

**Send** then shows a review, and nothing has been sent at that point. It shows:

- where the request goes, and the model
- each file with its exact text, its size and whether it is committed
- hidden characters, very long lines and replaced secrets
- the whole first request
- an estimate of what the files cost over the run. They go with **every** request, so they are paid for each time

Press **Start Run** to send it. If a file changed while you were reading, Sorite sends nothing and shows the new text.

While the run works, its tab lists the files under **Goes with every request**:

- **Changed since you reviewed it** means that the run still uses the text you reviewed. Press **Review Change…** to read the new text and use it from the next request on.
- **Remove** takes a file out. The request under way is cancelled and sent again without it. What was already sent cannot be taken back.
- When a file is deleted, excluded or no longer shared, it leaves the run and the run pauses. Press **Continue Without It**, or stop the run.

The files are information for the model. They cannot give the agent tools, permissions or higher limits.

#### Personal files

**Add Personal Folder…** also lists the skills and agents in a folder of yours, such as `.claude` in your home folder. Sorite looks in no personal folder until you add one, and then only at `AGENTS.md`, `CLAUDE.md`, `skills` and `agents` in it. Personal files are only shown, never sent. Press **Refresh** after changing one: Sorite does not watch these folders.

#### Supported files

| File | Shown as | What Sorite understands | Listed but not used |
|---|---|---|---|
| `AGENTS.md`, in any folder | Instructions for that folder and those in it | The text | |
| `CLAUDE.md` or `.claude/CLAUDE.md`, in any folder | Instructions written for Claude Code | The text. `@` imports are named, not followed | Imports |
| `.skills/<name>/SKILL.md` | Skill | `name`, `description`, `license`, `compatibility`, `metadata`, `allowed-tools` ([Agent Skills](https://agentskills.io/specification)) | Scripts and other files of the skill |
| `.claude/skills/<name>/SKILL.md` | Claude Code skill | The same, and `when_to_use`, `disallowed-tools`, `model` | Claude Code's own fields, such as `hooks`, `context` and `paths` |
| `.claude/agents/**/*.md` | Claude Code subagent | `name`, `description`, `tools`, `disallowedTools`, `model`, `skills` | `permissionMode`, `hooks`, `mcpServers`, `memory` and Claude Code's other fields |
| Agents or skills from an extension | Not supported | | |

A field that Sorite does not know is listed as unknown. Sorite cannot tell whether another tool has loaded a file.

Sorite lists up to 512 files per folder and 2,048 in all, and says when there are more. It shows and sends files up to 128 KiB. Links, ignored files and secret files are not read.

### Capabilities

![The Capabilities tab with sorite.read_range selected: registered by built-in, given to Sorite's agent and to external agents under a tool name, what it needs, its limits and its input](/img/docs/guides/ai/capabilities-dark.png)

**Capabilities** in the **AI** menu lists what Sorite can do for itself, for its agent and for external agents. For each one, separate lines say whether it is registered, whether it is given to Sorite's agent or to external agents and under which name, what is missing for it to answer now, and who decides about a call. Below are its limits and its input.

Looking at the list runs nothing and grants nothing. Where the answer depends on the call, the page says so instead of guessing. Use counts are for this session and cover everything from one source together.

### MCP connections

![The MCP Connections tab: nothing connected, and two servers named in the project's .mcp.json, with their hidden values counted](/img/docs/guides/ai/connections-dark.png)

Sorite does not run or connect to MCP servers, and offers no MCP server of its own. **MCP Connections** in the **AI** menu shows what this Sorite knows about: the external agents and tool sources connected to it, which only [development builds](../development/dogfooding.md#claude-mcp) have.

A project may hold a `.mcp.json` file for other clients, such as Claude Code. **Look at the Project's File** lists the servers it names and whether each starts a program or connects to an address. Commands, addresses and secrets are counted, not shown, and nothing is started.

### Conversation history and privacy

Conversations are kept by default, in a private folder of your configuration (`conversations`), never in a project. Secret-looking values are removed before anything is stored. Archived conversations are deleted 90 days after you last used them; you can delete any conversation at once, or export it as Markdown, JSON or a redacted copy without folder, repository or model details. To keep nothing on disk, set `keep_history = false` under `[ai]` in your settings: conversations then last until Sorite closes. Details: [conversation store](../architecture/ai.md#conversation-store).

## The agent

The agent works towards an objective you type, in steps you can see:

1. It proposes a plan without seeing your files. You approve it, or not.
2. It reads files, searches and looks at problems and task results through [typed tools](../architecture/ai.md#agent). It can also look names up in the symbol index, and read the latest affected-tests answer and framework facts, without starting a language server. Ignored and secret files (such as `.env`) and paths outside the folder are refused. To look up definitions, references and problems in a file you do not have open, it opens the file in the background, without a tab. That needs a trusted folder that you share with AI. Such files close by themselves when the run ends or stops using them, and a file you have open is never closed or changed by this.
3. Changes come back as one proposal that opens in the normal review. Nothing is saved for you.
4. Running a build, check or test task needs a second approval that shows the exact command.
5. It stops at its limits (steps, tool calls, tokens, time, files, cost) or when you press **Stop**.

Start it from a conversation tab in **Agent** mode. The tab and its card in the Agents window show the objective, the state and each step. When it waits for you they offer **Review Plan…**, **Review Task…** (or **Decline**) or **Review Proposal**; **Stop** is there whenever it is working, and **Revoke permission** takes back the folder's grant.

## Agent debugging

On Linux and Windows an agent can debug a program to gather evidence: it launches a run configuration you allowed, sets its own breakpoints, steps, and reads threads, frames and variables. It never evaluates expressions, attaches to a running process, writes memory or changes the program. macOS does not offer it.

1. The agent asks for a session. Its card in the Agents window shows **Review Session Request…**.
2. The dialog shows what the agent says (framed as its words) and what it would get: folders, run configurations, kinds of operation and limits. Narrow anything, then approve, or press **Later** or **Decline**.
3. While the session runs, the status bar shows "Agent session N" with **Interrupt**, **Take Over** and **End**. The agent's breakpoints are diamonds in the gutter, and its debug session is labelled "(agent session N)". Your own breakpoints and sessions are never touched.
4. **Take Over** hands the debug session to you. **End** stops what the agent started and removes its breakpoints.

**What it can debug.** Rust, C and C++ with lldb-dap: version 18 on Linux, version 22 on Windows. Any other adapter or version is refused with the reason. The program must be built already: a configuration that builds first is refused. After you accept a change, build it yourself, or let the agent ask for [a build](#agent-builds). See the [agentic debugging matrix](../roadmap/language-compatibility.md#agentic-debugging).

**Limits.** Each session has limits on minutes, operations, breakpoints, launches and stops, which you can narrow in the dialog. The agent's processes run under process limits set under `[ai.agent.limits]` (`memory_mib`, `processes`, `cpu_cores`, `cpu_minutes`). They hold for everything the session starts together: debugged programs, tests and what else it runs. The session card says whether each limit is enforced by the kernel, monitored by Sorite or unavailable. This is resource containment, not a security sandbox: approve only configurations you would run yourself.

**Turning it off.** With AI off, no agent session can start, and running ones end.

### Builds by an agent {#agent-builds}

On Linux and Windows an agent can ask to build a Rust program, to check that a fix you applied works. It asks for **Build the programs of the run configurations listed below** (`build.run`) in its session request, and then for each build plan on its own.

![A build waiting on the session card: the command, where it writes, the build script it runs, what offline does not mean, how many builds, and Approve Build and Decline](/img/docs/guides/ai/agent-build-dark.png)

1. The session card in the **Agents** window shows what would run: the command, the folder it writes to, and the build scripts and procedural macros that run while it builds. **Tools it starts** lists the compiler and linker.
2. Choose how many **Builds** the approval allows (5 unless you change it, 10 at most) and the **Minutes each** may take. Then press **Approve Build** or **Decline**.
3. If something that decides how the program is built changes, such as `Cargo.toml` or a build script, Sorite asks again and says what changed.

:::warning[A build is not sandboxed]

Building runs code of your project and its dependencies **with your rights**. Sorite limits how long it runs and how much it uses. It does not limit what it can read, change or reach, the network included. The build is not hermetic either: it uses the compiler, libraries and programs of your computer. Approve only what you would build yourself.

:::

- Cargo downloads nothing and leaves `Cargo.lock` as it is. If a dependency is missing, the build ends and says so: fetch it yourself.
- Every build starts from nothing, in a folder of its own below Sorite's cache. That takes as long as a clean build. Your `target` folder is not touched, and the folder goes when the session ends.
- One agent build runs at a time, and none while you have unsaved files. **Stop Build** ends it.
- The result says whether the program is up to date and which applied proposals are in it. When Sorite cannot tell, it says *not known* and names none.

What is not covered is listed in the [design](../adr/0118-agent-builds-of-an-approved-program.md#reuse-open).

### Verification test runs

On Linux and Windows an agent can also run tests to check a fix you applied. It asks for **Run the tests listed below** (`tests.run`) and names a project or test files; the dialog lists them and you can uncheck any.

![The session request for a verification run: Run the tests listed below, with one test file checked](/img/docs/guides/ai/agent-tests-dark.png)

- It names only tests Sorite discovered, never command-line arguments, filters or environment. Sorite builds the command exactly as for your own runs.
- It runs one test run at a time, with or without coverage, and can cancel only its own runs. Your runs in the Tests window are never touched.
- The run installs and downloads nothing: restore packages yourself first. Code that runs while the tests are built can still use the network.
- If a file that decides how the tests are built changed since you approved the session (a manifest, lock file, build script or test configuration), the run is refused and the session card asks you to approve it again.
- Such a run reuses what was built before in your output folder, as your own test runs do. It is a test result, not proof of where every compiled part came from.
- C and C++ tests run the programs you built last, so such a run does not count as a check of a fix.
- It reads the counts, the failing test names (up to 32) and coverage totals, not the output. A finished run becomes evidence it can cite; a run started after you applied its proposed fix says which proposal it verifies.
- It can wait for a run to finish in one request instead of asking again and again, so a long run does not use up the session's operations budget. The same goes for the debugger's next stop, profiles, saved requests and problems.
- **End** or **Take Over** stops a run that is still going; finished results stay in the Tests window.

### Profiling and compiler listings

On Linux and Windows an agent can also profile a program to find where the time goes. It asks for **Profile the profile configurations listed below, for a limited time** (`profile.capture`) and **Inspect the outputs of the configurations listed below and make compiler listings of their sources** (`artifacts.inspect`), and names the profile configurations it wants.

![The session request for profiling: both classes checked, with the Price report profile configuration](/img/docs/guides/ai/agent-profile-dark.png)

- It profiles only a **profile** configuration the charter names, unchanged since you approved it, by launching it itself. It never attaches to a running process, takes no program, arguments or process id, and never needs elevation.
- A capture runs for 1 to 60 seconds (the agent picks within that) and is stopped there; a capture that grows past 32 MiB is cancelled. One agent capture runs at a time.
- It reads the total and up to 20 hot spots, which become evidence it can cite. Your own captures in the Profiler are never read or stopped.
- It can inspect, read-only, the program a chartered configuration runs, and ask the installed listing provider for a listing (for example MIR or assembly) of a source file inside that configuration's project. The compiler runs contained, as the session's.
- **End** or **Take Over** stops a capture that is still going; the finished capture stays in the Profiler as yours.

### Proposed commits

In an agent session an agent can propose a commit for changes in your working tree: which changed files to stage and a commit message. It needs no extra permission beyond sharing the folder, because it changes nothing by itself.

![A proposed commit on the session card: the message, the file to stage, and Use in Commit and Dismiss](/img/docs/guides/ai/agent-commit-dark.png)

- The proposal shows on the session's card in the **Agents** window, with the message and the files.
- **Use in Commit** stages exactly those files (as **Stage** in the Version Control window would) and puts the message in the commit box. You review and commit. Files that no longer have changes are skipped, and Sorite tells you which.
- **Dismiss** drops it. Proposals stay on the card after the session ends.
- Agents never commit, push, switch branches, rebase, reset, install, update or publish. Every version control, hosting and package command refuses an agent caller, and so do provider operations, even ones you reviewed.
- A dependency change is an ordinary edit proposal of the manifest: applying it changes the file's text only, and nothing installs until you run the package manager yourself.

### HTTP requests to your program

An agent that launched your program in its session can send a saved request from one of your `.http` files to that program on this computer, and read the answer. Each request waits for your approval first. It needs the `http.send` permission in the session request.

![A saved request waiting on the session card: the destination, the masked token, the environment, and Approve Request and Decline](/img/docs/guides/ai/agent-http-dark.png)

1. The agent names a saved request (by its `###` name or its number) in a saved `.http` file. Unsaved edits in the editor are not what is sent.
2. The session card in the **Agents** window shows it: the method and destination, the headers and body with credential values masked as `••••`, and the [environment](http-client.md) whose values it uses.
3. **Approve Request** lets the agent send exactly that request. **Decline** refuses it.
4. The agent sends it and reads the status, headers and the first 16 KiB of the body, with secrets masked. The answer is kept as evidence of the session.

What your approval covers:

- The destination (scheme, host, port and path), the method, the headers, the body, the credentials and the environment. If any of them changes, for example you edit the file, change a token or pick another environment, the send is refused and the card asks you again.
- Only loopback destinations (`localhost`, `127.0.0.1`, `::1`), and only while the program the agent launched in this session is running. Any other address is refused.
- Redirects are never followed. A redirect ends the call and the agent is told where it pointed.
- The agent never sees credential values: not in the card's data it can read, the answer, the evidence or the audit.



- Sharing a folder's content is a [workspace permission](../architecture/ai.md#permissions-and-grants); sharing the debugger's state is a separate one.
- Keep paths out of every AI request with `exclude = ["private", "*.sqlite"]` under `[ai]`; see [AI exclusions](../architecture/ai.md#ai-exclusions). `.gitignore` is not read yet.
- **View → AI Enabled** turns AI off everywhere. Running requests are cancelled; editing, language features, tasks and debugging carry on unchanged.
- AI is an extension, **Sorite AI**, and each kind of model provider is one too (**OpenAI Models**, **Anthropic Models**, **OpenAI-Compatible Models**, **Local Models**). **View → AI Enabled** and **Disable** on Sorite AI in the Extensions view are the same switch. Disabling a provider kind keeps its entries in `[ai]` and its stored key; requests routed to it are refused before anything is sent, and the other providers keep working. Files from before this version that say `enabled = false` under `[ai]` are read once as Sorite AI disabled.

![The Extensions view filtered to AI: Anthropic, Local, OpenAI and OpenAI-Compatible Models, and Sorite AI selected, active, with the provider kinds that require it.](/img/docs/guides/extensions/ai-extensions-dark.png)
- If the provider is down, the request fails with a reason and **Retry**; nothing else is affected.
