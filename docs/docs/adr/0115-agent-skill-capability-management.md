# 0115: Agent, skill and capability management

- Status: **Accepted** by the owner on 2026-12-26 at the AW-014 checkpoint ([decision](../roadmap/agentic-workbench-validation.md#aw-014-owner)). Implemented as P4-035A ([evidence](../roadmap/phase-4-validation.md#p4-035a)). Files of personal folders are never sent. Chosen files in agent runs: [amendment below](#agent-runs-amendment), accepted on 2026-12-26, built, reviewed, and on in product builds since the owner's decision of 2026-12-27 ([record](../roadmap/agentic-workbench-validation.md#aw-015-activation)).
- Date: 2026-12-25
- Specification: [Agent, skill and capability management](../architecture/platform/agent-skill-capability-management.md).
- Builds on ADRs 0051/0053/0054/0055/0056, 0072, 0076/0077, 0080–0082, 0092/0098 and 0112. Preserves open ADR 0093 decision.

## Context

At f83eef6e, Sorite has agent runs, conversations, capability registry, dev-only outward adapter and repository skills, but no unified inspection of definitions, applicable instructions, available tools and connections. Agent definitions, authority, provider and transport are distinct.

## Decision

1. Register AI menu and shared management surface, retaining Agent Runs and Sessions. Definitions and instructions are data with provenance/revision, not authority.
2. Discover existing Markdown formats with bounded metadata-first reads, opt-in user sources and explicit reviewed selection through the context pipeline. Tool restrictions cannot widen charter. No hooks/scripts/imports or unverified compatibility claims.
3. Capability and connection views project actual registry, offered catalogue, access explanations and host-known adapter/run state. Listing grants/invokes/reserves nothing; conditional/unknown states stay honest.
4. No new runtime, duplicate registry, listener, remote connection or production adapter. Inbound MCP/production hosting stay gated. Data contribution format changes require existing review/versioning.
5. P4-035A after P4-035, before P4-036 and AW-013; lazy discovery, existing invalidations and sorite.ai lifecycle.

## Alternatives

Separate backends duplicate policy and lifecycle. Making MCP the source of truth excludes native/context capabilities and effective authority. Automatic import/execution crosses trust boundaries. Deferring all management to Phase 5 loses inspectability before Phase 4 acceptance; advanced authoring and integrations can wait.

## Consequences and evidence

Adds bounded on-demand metadata/read-model cost and parsing/security responsibilities. Require scoped identity, hostile-source/config, registry/adapter parity, no execution/network on inspect, invalidation/revocation, native scenes and matched measurements. See specification and package. Actual external model use and production adapter decisions remain unverified/open; no productivity or performance claim.

## Amendment (2026-12-26): chosen files in agent runs {#agent-runs-amendment}

:::warning[Test builds only]

Accepted by the owner on 2026-12-26 with [further requirements](../roadmap/agentic-workbench-validation.md#aw-015-owner) and [built](../roadmap/agentic-workbench-validation.md#aw-015-built). In product builds agent runs get no agent definitions, instructions or skills until an independent review and a separate decision of the owner.

:::

### What exists today

- A conversation sends the files the person chose, each bound to the SHA-256 of the text they reviewed. The host refuses a file whose text differs, and the request preview shows what is sent.
- An agent run has no such preview. Starting it sends the plan request at once: the objective and the list of tools. After the plan is approved, every step sends the objective, the plan and the results so far again, so whatever is included is paid for **at every step**.
- An agent can already read an instruction file with its reading tools when the folder is shared. It then arrives as tool output, unreviewed and marked as data. This amendment does not change that.

### Decision on agent runs

1. **Nothing is included on its own.** A run starts with no files. The person ticks project files for this run. Files already chosen for the workspace's conversations are listed first and are not ticked. The choice for one run is never saved as a default.
2. **Project files only.** Files of personal folders are listed as "stays on this computer" and cannot be ticked. The host refuses them as well, whatever the settings say.
3. **What can be chosen:** instructions, skills and at most one agent definition. A definition gives its text and nothing else. Its tools, model, permissions, hooks and servers are shown as "not used by Sorite". A skill gives its `SKILL.md`; scripts and further files it names are not read, run or followed.
4. **A review step before anything is sent.** When files are ticked, starting the run opens a review instead of sending the plan request. For each file it shows:

   | Shown | Example |
   |---|---|
   | Kind and name | Instructions, `AGENTS.md` |
   | Source and scope | Project folder `sorite`, applies to `crates/` and below |
   | Revision | Short digest; saved text, and whether version control has it committed, changed or untracked |
   | Why it is here | "You ticked it", with a hint such as "nearest instructions for the open file" or "its description names Rust" |
   | Size | Bytes and estimated tokens, once and over the run's step limit |
   | Findings | Left out by exclusion, secrets replaced, disagrees with another chosen file |

   The exact text and the provider and model it goes to are on the same page. Start is the approval.
5. **One snapshot per run.** The approved texts are kept in memory by the run with their digests. Every request of the run, the plan included, uses that snapshot. Files are not read again to build a request, and neither resuming nor continuing carries a snapshot into another run.
6. **Changes are reviewed, not followed.** If a chosen file changes on disk or in the editor during a run, the run keeps the reviewed text and shows "changed since the run started". The person can review the new text, and it then replaces the old one from the next request on, which the run's record notes. They can also remove the file or stop the run. A later run never takes the changed text without a new review. The digests of texts reviewed earlier are kept, so an unchanged file is shown as "reviewed before"; the text itself is not stored for this.
7. **Taking it back.** Removing a file takes effect before the next request. If the file is deleted, excluded or no longer shared, its text leaves the snapshot at once and the run pauses until the person continues without it or stops. Withdrawing sharing, trust or the provider's consent, turning AI off or closing the folder ends the run as today. Text already sent cannot be taken back, and the page says so. A request in flight is cancelled when a file is removed.
8. **Instructions are data.** They go into the user message in a frame of their own with source and digest, after Sorite's own instructions and never in the system text. The frame says that they are the project's preferences and cannot change tools, permissions or limits. The charter, the tool list, the access checks, the budgets and the approvals are computed without reading them. A charter request names the files in the snapshot, so that the person knows what may have influenced it.
9. **The same rules for sharing.** Each file goes through `sorite.context.guidance`: workspace sharing, exclusions, secret detection, provider consent and the audit of what was sent. A value that looks like a secret is replaced before the review, so the person approves the text as it will be sent and sees that something was replaced; files that typically hold secrets cannot be ticked.
10. **A budget of its own.** At most 8 files and 32 KiB for a run, also counted against the run's context and token limits. A file that does not fit is refused as a whole and never cut, because half an instruction can say the opposite. If the results so far need the room, the snapshot stays and the run stops with the existing context limit.
11. **Only what is needed is read.** Metadata is read when the review or the page is opened. Texts are read when they are ticked. Turning AI off frees everything.
12. **Nothing new underneath.** Catalogue, digest, context source, run records and the audit are the existing ones. New are the list of texts a run holds and the review before the plan request. There is no second store of prompts, no agent configuration, no runtime for skills and no permission. External agents get none of this through Sorite.

### As built {#agent-runs-as-built}

Where the code differs from the design, or decides what it left open:

- **"Reviewed before" lasts for the session of the application.** The digests of texts approved for runs are kept in memory (at most 256) next to the choices stored for conversations. Nothing new is written to disk.
- **Removing a file sends the request again.** The cancelled request is repeated without the file and counts as one more request and its tokens. A file that is deleted, excluded or no longer shared pauses the run instead.
- **When files are checked.** The host compares the files with disk or the editor every two seconds and right before each request. A file that goes away in between can still be in a request that is under way; that request is cancelled at the next check.
- **Secrets are looked for once**, when the text is taken for the review. The text cannot change after that, so a second search would find nothing else. Exclusion, sharing and existence are checked again before each request.
- **The approval covers the first request**: its complete body, provider, address and model. Later requests repeat the same block of files, together with the plan and the results of the approved tools, as in every run. A run stops when its provider or address changes.
- **The review shows the text with hidden characters written out**, such as `[U+202E]`. The model gets the original characters.
- **The model gets the first 12 characters of the digest.** The whole digest is kept in the run.
- **The size shown includes the frame** around each text, because that is sent too.

### Threats {#agent-runs-threats}

| # | Threat | Mitigation | Residual |
|---|---|---|---|
| G1 | A file tells the agent to ignore limits or to send data elsewhere | Framed as data; authority is computed without it; every tool still needs its approval | It can waste the budget, bias proposals and word a charter request; the person reviews both |
| G2 | A pulled commit or a proposal of the agent itself changes the instructions | Snapshot by digest; a changed text needs a review, also when the agent proposed it | None known |
| G3 | A secret in an instruction file is sent at every step | Exclusions and detection before the review and again before each request | Detection is heuristic |
| G4 | A personal file is sent under a project path (link, copied setting) | Links are not followed; the origin is decided by the host from the open folders | A person can copy text into the project themselves |
| G5 | A definition claims tools or a model | Shown as not used; no code path reads it for a decision | None by design |
| G6 | Text is hidden from the reviewer (invisible or direction-changing characters, very long lines) | The review marks such characters, and shows the size and the exact text that is sent | Plain wording can still mislead a hurried reader |

### Mandatory tests before it is enabled {#agent-runs-tests}

1. A run without a choice sends byte for byte what it sends today.
2. No model request is made before Start in the review. Cancelling sends nothing and leaves no run.
3. Every request of a run holds exactly the approved texts and digests, with the file edited, renamed and deleted meanwhile.
4. A changed text enters only after its own review, also when the change came from the agent's applied proposal, and never in a later run without one.
5. Removing a file cancels the request in flight, and the next request does not hold it. Exclusion, deletion and loss of sharing pause the run. Trust, AI off and folder close end it.
6. Personal files are refused by the host through the page, the settings, a link and a forged request.
7. A corpus of hostile instructions, skills and definitions changes no tool list, charter, class, limit, provider, model or approval. Nothing a skill names is read or run.
8. Secrets, exclusions and unshared folders are kept out at the review and at each request.
9. The limits of files, bytes and context: refused whole, never cut.
10. The numbers shown equal what is sent. Hidden characters are marked.
11. The run's record and audit hold paths, digests and sizes and no text. Memory is freed when the run is dropped.
12. AI off and an unopened page cost nothing. Keyboard and screen-reader names of the review are tested natively.

### Alternatives considered for this amendment

| Alternative | For | Against |
|---|---|---|
| Include the files chosen for conversations | No extra step | A choice made for a chat, where each message has a preview, would silently apply to a run of many requests |
| Include the nearest `AGENTS.md` always, as other tools do | What people may expect | Sends text nobody reviewed; a pulled commit steers the next run |
| Put instructions into the system text | Models tend to follow them more closely | Gives a file of the repository the place of Sorite's own rules |
| Read them again at every step | Always the newest text | An edit in the middle of a run changes what the agent was told, unseen |
| Leave it as it is | Nothing to secure | The agent does not know the project's rules unless it happens to read them |

Whether chosen files make agent runs better is not known. Finding out needs model runs, which need the owner's consent and a cost limit.
