---
title: Agentic workbench security and performance assessment
sidebar_label: Agentic workbench assessment
---

# Agentic workbench: security and performance assessment

:::info[Status: implemented; tests traced in AW-014]

Each threat is matched to its test in [AW-014](./agentic-workbench-validation.md#aw-014-security). Assessment for the [unified agentic workbench specification](../architecture/platform/agentic-workbench.md) and ADRs [0080](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md), [0081](../adr/0081-conversations-agent-runs-and-execution-authority.md) and [0082](../adr/0082-sorite-ai-bundled-extension.md). It **adds to** the [agentic operation security assessment](./agentic-operation-security.md) (threats T1 to T23), which stays authoritative for agent sessions and agentic debugging. Approved with the plan on 2026-12-12; conversations are persisted by default (decision D5), which makes W5 and W6 mandatory before AW-005 ships. Nothing is built.

:::

## 1. What changes the attack surface

- Conversations become **persistent**, numerous and searchable.
- Model output is shown in a **large, central** surface with interactive references.
- Several agent runs may be **live at once**, and keep running when their views close.
- New **generic contribution points** (tab types, subject contexts, badges, step progress) can be used by other extensions.

Unchanged and relied on: caller identity from the host (ADR 0053), charters and agent sessions (ADR 0076), the AI debugger exclusion until AG-006, proposals reviewed by the person (ADR 0058), sharing grants (ADR 0056), reserved presentation ids, workspace trust.

## 2. Threats

| # | Threat | Mitigation | Test |
|---|---|---|---|
| W1 | A restored or reopened conversation regains authority (charter, grant, approved task) | Store holds no authority; resume is a new run; restored tabs are placeholders that cannot start runs | Restore and reopen with a live charter before shutdown: no agent session exists, every class refused until a new charter |
| W2 | Model text imitates an approval control in the transcript | Transcript is read-only text laid out by the editor view; approvals only in reserved first-party chrome; transcript shows status and a button that opens the chrome | Hostile answers containing button-like text, links and control characters render as text; no approve path from the transcript |
| W3 | Reference injection: model names a path, symbol or command to open or run | References resolved by the core to typed records; paths only for non-secret files in the file list; links navigate on click, never automatically; no command links from model text | Hostile paths (`..`, absolute, secret, ignored, other root), forged symbol ids, command URIs |
| W4 | A cloned repository plants conversations or layout that starts work | Store is outside every workspace; layout restore creates inert placeholders; workspace files never enable AI | Workspace with crafted `.sorite` files and layout: nothing activates |
| W5 | Conversation store disclosure (other users, backups, exports) | Private per-user storage, owner-only permissions (ADR 0064 E-01 on Windows until the credential store), export redacts like the audit export, no secrets from the credential store ever written | Permission checks per OS; export contains no credential or redacted value |
| W6 | Store growth or corruption (denial of service) | Per-conversation and total bounds, chunked append-only files, bounded reads, corruption isolates one conversation | Truncated, oversized and malformed chunks; full disk |
| W7 | Cross-workspace confusion: a conversation of workspace A acts on workspace B | Conversation association is metadata; runs are scoped by the current workspace's roots and charter only | Open A's conversation in B: history visible, A's roots not reachable |
| W8 | Concurrent runs bypass per-run limits by splitting work | Aggregate budgets (ADR 0076 amendment 6), run limits, one state-changing run per root, delegated children under the parent charter | Two runs and children exceeding aggregate limits are refused; a refusal flood ends the session |
| W9 | Closing a view hides running work from the person | Agent indicator is reserved status chrome; Agents window badge; notification on outcome | Close all AI views during a run: indicator and controls still reachable |
| W10 | Stale proposals applied over the person's edits | Base revision and version checks at submission and approval; stale shown, never rebased silently | Concurrent person edit and agent proposal on the same range |
| W11 | A contributed tab type, badge or subject context from another extension imitates AI or trust chrome | Reserved ids and levels; origin attribution in the tab tooltip; isolated surfaces refused | Registration with reserved ids or levels is refused |
| W12 | Subject context forgery: a command receives a subject id the caller cannot see | Subjects resolved by the core from the invoking view; request data cannot name a subject | Forged subject ids from a command invocation are refused |
| W13 | Disabling Sorite AI leaves work running or data reachable | ADR 0072 disable plan; AG-005 cleanup; store closed; contributions unregistered | Disabled-is-dead test: no thread, timer, registry entry, file handle, process or network |
| W14 | Provider switch inside a conversation sends history to a new endpoint without consent | Sharing grants bound to provider, model and endpoint; history included only through the preview | Changing provider in an open conversation asks again before history leaves |

## 3. Mandatory security tests

1. W1 to W14 above, each as a fast test with synthetic agents and a mock provider; no paid API in CI.
2. The agentic operation assessment's tests 1 to 18 keep passing with two concurrent runs.
3. AI-disabled build and AI-disabled setting: no conversation store, no AI registry entries, no threads.
4. The tab type, badge and subject mechanisms are exercised by a synthetic non-AI extension in tests.

## 4. Performance risks

| Risk | Design response | Measured in |
|---|---|---|
| Long conversations exhaust memory | Paged store, visible-window cache, bounds of spec section 10 | AW-008, AW-013 |
| Streaming re-lays out whole answers | Append-only layout, one update per frame | AW-008 |
| Many restored tabs slow start-up | Placeholders only | AW-002, P4-010, AW-013 |
| Concurrent runs starve the owner thread | F-2: off-thread adapters, bounded owner-thread bookkeeping (B-2) | AW-006, AW-013 |
| Agents window samples continuously | Sampling only while shown, at most 1 Hz (ADR 0072) | AW-009 |
| AI enabled but idle costs memory | Lazy activation; store opened on first use | AW-004, AW-013 |

## 5. Measurement plan (advisory)

Recorded with the PF-016 harness and Phase 4H methodology, whole process tree, with hardware and conditions; never a CI gate.

| Scenario | Metrics |
|---|---|
| AI disabled vs no-AI baseline | Cold and warm start, idle PSS of the process tree, idle CPU, thread count, typing p95 |
| AI enabled, unused | Same, plus activation latency of the first AI command |
| Open a 300-turn and a 10 000-turn conversation | Open latency, memory, scroll frame time |
| Streaming answer of 200 KiB | Frame time, typing p95 in another editor |
| Two concurrent runs (synthetic agents, mock provider, test runs) | Owner-thread time per agent call, typing p95, process-tree CPU and memory |
| Restore 20 conversation tabs | Start-up time and memory before and after showing them; network calls (must be zero) |
| Cancel and revoke under load | Time to stop admitting operations; cleanup time; leaked resources (must be none) |
| Disable and re-enable Sorite AI ten times | Memory return, residual threads and handles |
