# 0115: Agent, skill and capability management

- Status: **Accepted** by the owner on 2026-12-26 at the AW-014 checkpoint ([decision](../roadmap/agentic-workbench-validation.md#aw-014-owner)). Implemented as P4-035A ([evidence](../roadmap/phase-4-validation.md#p4-035a)). Files of personal folders are never sent. Agent runs get no chosen files until the design of AW-015 is approved.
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
