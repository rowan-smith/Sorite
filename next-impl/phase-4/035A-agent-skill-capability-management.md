# P4-035A — Agent, skill and capability management

**Task identifier:** P4-035A. **Phase:** Phase 4. **Priority:** P1. Owner requested specification and placement 2026-12-25. Canonical spec: /docs/docs/architecture/platform/agent-skill-capability-management.md; proposed ADR 0115.

## Objective and placement

Expose project/user agent definitions, skills, instructions, actual native/AI/external capabilities and host-known MCP connections in the existing native workbench. After P4-035, before P4-036 and AW-013; depends on P4-034A/B, EM-016, AW-009/011/012 and delivered P4-035 contracts. No extra checkpoint; existing review requirements remain.

## Requirements

- Register AI menu/group and palette commands; reuse Sessions, Agent Runs, provider settings and existing trust/approval interfaces. Shared management list/detail; distinguish definitions and live runs.
- Bounded core discovery/read models for project AGENTS.md, CLAUDE.md, .skills, .claude agents/skills, opted-in user sources and supported verified bundled/installed data. Scope, provenance, identity, revision, duplicate names, validation, legacy/unsupported fields, edit source via editor and explicitly reviewed context selection. No automatic execution or claim another client loaded content. Host-owned choices; no authority from repository data.
- Capability explorer projects canonical registry, selected Sorite AI tools/context and actual external catalogue, versions/schema, wire names, access classes, real counter granularity, conditional and unknown states. Explain registered/enabled/offered/ready/authorised separately; no tool invocation, fabricated caller or parallel policy.
- MCP inspector differentiates inward/outward/CLI, configured/connected/authorised, host-observed protocol/tools. Explicit inert redacted config metadata inspection only, no import, network/process, credentials or new connections. Preserve ADR 0093/0112 gates.
- Follow spec section 6: shared ownership, worker I/O, bounds, metadata-first loading, event-driven invalidations, cancellation and sorite.ai lifecycle; no startup scan, idle polling, implicit run changes, new registry/runtime or WebView UI. Any new contribution contract/version requires existing review, otherwise label unsupported.
- Full spec section 7 validation: hostile content and config, multi-root and revocation, actual registry/adapter parity, context budgets, stale results, no residual work, native accessibility and scenes, advisory matched whole-tree performance.

## Exclusions

Production external adapters, inbound MCP execution, automatic client setup, executable extensions, new model/provider access, arbitrary subagent delegation, skill/script execution, listener, separate permission/tool registry/layout system. Templates, bulk import/export and auto invocation deferred.

## Completion

Read AGENTS.md, /.skills/README.md, queue README, canonical spec, proposed ADR and relevant skills architecture, ai-integration, platform-contracts, security, rust-engineering, performance, extensions-and-theming, visual-testing, accessibility-testing, ide-dogfooding. Inspect implementation first; run affected tests, classification/compatibility and docs checks. Record real outcomes/limits in Phase 4 validation ledger; user guide, supported format matrix and reproducible native screenshots. Commit as phase4(035A): …; delete package and queue line on completion. Do not bypass any required decisions. Performance advisory, deterministic safety tests mandatory.
