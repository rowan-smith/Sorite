# P4-034A — External-agent MCP dogfooding pilot

**Task identifier:** P4-034A. **Phase:** Phase 4. **Priority:** P1 development-enablement, bounded independent slice.

## Objective

Let Claude dogfood the current Sorite native IDE using the existing AI agent integrations. Implement the minimal optional outward MCP adapter, same-dispatch CLI fallback and development adoption. Canonical requirements: /docs/docs/architecture/platform/external-agent-dogfooding.md; proposed ADR 0112. No new automation backend.

## Placement and dependencies

After accepted P4-034 and AW-011/012 evaluation, at the next safe finished package boundary, before P4-035 where feasible. Do not interrupt in-flight EM work or skip EM-013/016 and AW owner checkpoints. Reuse AG-003/012, ADRs 0056/0092/0076/0081 and current agent registry; restrict to one external session and conservative scope until AW-012 fixes are verified. Reconcile disable behaviour with current AI setting and EM-011 when delivered. No dependency on P4-036 executable runtime or full production adapter host. If the environment or security boundary blocks the pilot, record blocker and continue independent authorised work; no approval bypass.

## Deliverables

- Audit actual external-driver seam and parity with internal AI dispatcher, charter, grants, schemas, budgets, ownership and evidence. Use existing host entry point or extract narrowly shared dispatch; no duplicate tools.
- Verify installed Claude environment/client support, pin protocol/version, record actual configuration and handshake. Implement opt-in dev-only local stdio MCP adapter in separate process over safe private bounded IPC to one native development instance, or document why blocked. No production listener, model API dependency or user-session attachment. Do not introduce a general adapter host or protocol dependencies in the shared core.
- Generate eligible tool catalogue from existing registrations; validate and recheck permissions every call. Reuse real query tools, existing proposals and already approved operations; start read-only. No arbitrary commands, approvals, scripts, shell or VCS mutations. Actual owner authorisation required. External origin shown in existing Agents view and cancellation/disable cleanup reused.
- Same-dispatch CLI/test client for unavailable MCP registration. Minimal structured native workbench observation and bounded screenshot only if safely supported, reuse existing harness and classify outbound data. No raw input or approval interaction.
- Actual dogfooding: build current revision, launch isolated disposable profile/fixture, use registered tools via Claude where supported, exercise at least one real read/semantic workflow, a denial, and authorised proposal or test where feasible; inspect actual native UI where possible, record evidence and cleanup. If blocked, show actual failure and fallback, no false claim. Add reproducible regression tests for discoveries. AGENTS/CLAUDE and skills are maintained as operational instructions, not additional API definitions.

## Completion

Follow AGENTS.md and /.skills/README.md; load ai-integration, ide-dogfooding, platform-contracts, security, concurrency-testing, integration-testing, end-to-end-testing and relevant rust-engineering/performance skills. Implement the verification matrix in the canonical spec, classify test tiers and run affected tests/docs build; use deterministic protocol client without hosted model CI dependency. Record limits, process-tree cost, actual Claude use or blocker, Windows/macOS availability, no disabled overhead and teardown in phase-4-validation.md, update ADR 0112 with measured implementation decisions and return for owner review of pilot. No production expansion, main merge, signing or release. Commit as `phase4(034A): …` and close package only with required evidence or explicit owner deferral. Independent queue may continue.
