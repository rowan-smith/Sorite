# PF-015: AI platform registries and the interoperability seam

**Task identifier:** PF-015. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage C (before Phase 3 018). **Size:** L (estimate). **Audit recommendations:** R-20, R-21, R-30, R-31. **Decisions:** ADR 0056 (direction approved; formal acceptance at 013E).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Turn the AI integration into a platform with registered model providers, agents, tools, context and workflows, and make interoperability with third-party providers and external agents an architectural property. The protocol for external agents and tools is deliberately not chosen: this package builds the seam every adapter must fit, and proves it with a synthetic adapter. AI must not be able to bypass workspace trust, permissions, transaction validation or user approval.

## Prerequisites

- PF-004, PF-009 and PF-012 complete (PF-008 through PF-009).
- ADR 0056 formally accepted at the 013E checkpoint (its direction is approved; interoperability confirmed as a requirement, debugger control excluded).

## Scope and affected components

- `crates/ide-ai` (`registry.rs`, `catalog.rs`, `service.rs`, `agent.rs`, `anthropic.rs`, `openai.rs`, `endpoint.rs`, `commands.rs`, `permission.rs`, `wire.rs`), `crates/ide-core/src/ai_host.rs`, `ai_session.rs`, `ai_tools.rs`, `ai_edit.rs`.
- Session-host `ai.rs`; WebView and egui AI views (fix-level changes only).
- Docs: ai-platform.md, /docs/docs/architecture/ai.md, security-model.md.

## Architectural changes

- Four registries, following ADR 0051: model providers keyed by id (existing implementations register; the catalogue is data), agents (the built-in agent registers; an agent is a loop that requests model turns and tool calls through the host), tools and context (PF-009), and workflows as data (prompt, required context sources, tool allow-list, output kind).
- The core owns and polls the AI session as a subsystem (R-20): one run state machine with typed states (queued, running, awaiting approval, awaiting tool, cancelled, failed, completed), streaming with bounded buffers, cancellation, progress and deadlines.
- Typed AI events are invalidations plus pulls; lifecycle hooks are fixed points where registered observers receive bounded summaries. Observers cannot modify a run.
- An interoperability adapter is a registered provider of one of three roles: model provider, external tool source, external agent. It maps a foreign protocol onto the registries. Everything it contributes has `Origin::External`, is untrusted, and passes the same access check with the run's caller identity.
- Context budgeting: each run has a token and byte budget allocated across registered context sources by priority, with every inclusion recorded for the user.

## Implementation requirements

- Convert provider selection to the registry; keep settings and behaviour.
- Move run ownership into a core subsystem; the frontends render state and send intents.
- Express the existing workflows as data entries with identical prompts and behaviour.
- Define the adapter traits and a synthetic adapter for each role used only in tests: a fake external tool source that offers tools, a fake external agent that requests tool calls and proposes edits.
- Identity is established by the AI host, never by the adapter or the model: no protocol message or model output can set a caller, origin, class or grant, and every nested call an agent causes carries its `CallContext` (confused-deputy tests from PF-005 extended to each adapter role).
- Enforcement: an external agent's every tool call is a capability call with `Caller::Agent`; every change is a proposal reviewed under PF-008; approvals are requested from the user by the host and cannot be answered by any adapter; sharing permission and outbound policy are checked before any content leaves.
- Prompt-injection posture: tool output and file content are carried as data with provenance, never concatenated into instructions; a tool result cannot widen grants; actions with the command, proposal or privileged class triggered after reading untrusted content still need the same approvals.
- Per-run and per-adapter limits: turns, tool calls, bytes, time, concurrent runs.

## Migration and compatibility

- Existing AI features behave identically; existing tests and recorded conversations are the oracle.
- Provider settings unchanged.
- Phase 3 036, P4-033 and P4-034 add entries. NF-020 presents run state from the core.
- The first real adapters arrive later under their own ADRs.

## Security and performance requirements

- Tests demonstrate that no adapter role can: read without the sharing permission, write outside a reviewed proposal, run a process, reach the network outside the consented endpoint, approve its own request, or act after cancellation.
- No model, adapter or observer callback runs on the typing or rendering path; inline prediction keeps its existing budget and cancellation.
- Streaming buffers and queued events are bounded; a stalled provider cannot block the owner thread.
- Idle cost with AI unused is zero threads and no polling.

## Required tests and benchmarks

- Run state-machine tests including cancellation at every state and provider failure modes.
- The bypass suite above, for each adapter role, using the synthetic adapters.
- Prompt-injection corpus: tool outputs and files containing instructions do not change grants or skip approvals.
- Context budget tests; snapshot of workflow prompts.
- Regression: existing AI suites.

## Acceptance criteria

- Providers, agents and workflows are registered; no fixed lists remain.
- The synthetic adapters pass the bypass suite; the seam is documented in interfaces.md as Existing.
- Owner thread unaffected under a flooding adapter (I-10).

## Explicit non-goals

- No protocol is selected and no real external adapter is shipped; selecting one needs separate approval.
- No new AI features, tools or workflows.
- No AI control of the debugger.
- No autonomous background agents.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: ai-integration, security, architecture, concurrency-testing.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-015 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(015): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
