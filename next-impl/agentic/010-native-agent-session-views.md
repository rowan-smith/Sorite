# AG-010 — Native agent session views

**Task identifier:** AG-010. **Queue:** agentic operation, Stage B. **Priority:** P1.

## Objective

Build the person's controls and views natively on the unified shell.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-operation.md. Specification: /docs/docs/architecture/platform/agentic-operation.md. Threat model: /docs/docs/roadmap/agentic-operation-security.md. Owner decision 2026-12-12 (plan section Owner decision, D1 to D12 and security amendments 1 to 7) binds this package. ADR 0076 accepted in principle; ADR 0077 direction accepted in principle; formal acceptance and the access-policy decision at AG-006; agentic debugging in normal sessions only after AG-012. Builds on ADRs 0023, 0026, 0051 to 0054, 0056, 0057, 0063, 0066 and the F-2 amendment of 036.

## Dependencies and prerequisites

- AG-009; NF unified shell, Debugger workspace and AI tool window (coordinate with the NF queue owner).

## Existing implementation to inspect or reuse

- Unified UI tokens, components and registries
- AI right tool window (U11)
- Native Debugger views
- Notification service

## Functional requirements

- Charter dialog in fixed first-party chrome: every field editable, defaults minimal, request text framed as from the agent; option to include the person's conditional breakpoints for this charter, off by default.
- Always-visible agent session indicator with interrupt, takeover and end; keyboard reachable; not obscurable by agent output.
- Agent breakpoints drawn distinctly (token role and icon, accessible name naming the session) and grouped in the Breakpoints view.
- Agent-owned sessions labelled in the Debug sessions list.
- Audit view and JSON export; audit metadata labelled distinct from runtime evidence; audit-failure pause shown; evidence rendered by kind (observed, predicted, hypothesis), never by colour alone.
- In-flight effects shown after interrupt and during takeover.
- Views reachable only in the controlled test path until AG-012.

## Architectural and integration requirements

- One command path; views render core state only; WebView workbench not extended.

## Performance and resource requirements

- Nothing is created, registered, polled or timed while AI is disabled or no agent session exists; no new start-up work.
- Owner-thread work per agent call is bounded bookkeeping; adapters, processes and network run off the owner thread (F-2).
- Every queue, ledger, audit buffer and output has a stated bound and overload behaviour.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Caller, agent session, generation and class are established by the host, never by request data, model output or protocol messages.
- An agent changes only resources its session owns; cleanup never touches a person-owned breakpoint, session, run, terminal, process or file.
- Changes to code are reviewed proposals only; no unreviewed write.
- Caller, charter restrictions, ownership and generation are carried through every nested subsystem call; no existing agent tool (run_task included) is a path around the charter (amendment 3).
- Until AG-012 acceptance, agent debugger access is reachable only from controlled implementation and test paths that release builds cannot enable (amendment 2).
- Values leaving the computer stay governed by the existing sharing grants, sealed previews and redaction.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim an unexercised platform. Process-tree limits and crash cleanup are recorded per platform (ADR 0064 E-02 status).

## Exclusions and scope boundaries

- No UI automation, simulated input, unrestricted command dispatch, shell, or AI-specific backend.
- No expression or function evaluation (including breakpoint conditions, expression hit conditions and interpolated logpoints), attach, sensitive memory reads, or runtime memory modification for agents.
- No implementation before the approved placement (start of Phase 4, after Phase 3 039).
- No external AI protocol, real external adapter or remote target.

## Required automated and manual tests

- Native UI tests for dialog, interrupt, takeover, breakpoint rendering and audit; screenshots dark and light; accessibility names checked.

## Completion

Run the checks the CI strategy selects for the changed crates, record commands, outcomes and limitations in the ledger section for this package, update canonical documentation, and delete this file in the same commit (`agentic(AG-010): ...`).

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). The run controls (interrupt, resume, take over, revoke, end), the audit view and the in-flight effects view are hosted in the Agents tool window (`sorite.ai.agents`, AW-009), built together with or before it in coordination with the AW queue. The always-visible agent session indicator stays reserved first-party status chrome so that hiding the Agents window never hides the controls. The charter dialog stays a reserved first-party modal, opened from the conversation tab's status line and the Agents window, never drawn inside a transcript.
