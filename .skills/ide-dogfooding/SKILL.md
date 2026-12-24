---
name: ide-dogfooding
description: Use the current Sorite build and existing agent capabilities to exercise real IDE workflows during development.
---

# IDE dogfooding

Read /docs/docs/architecture/platform/external-agent-dogfooding.md, /docs/docs/development/dogfooding.md and AGENTS.md. This skill is required for relevant user-visible, intelligence, agent, extension, tooling and performance changes; combine with applicable test skills.

- Inspect availability and current revision first. Build the changed native application using the documented command. The P4-034A adapter exists: build with `cargo build -p sorite-desktop --features dev-agent-bridge -p sorite-dev-mcp` and follow /docs/docs/development/dogfooding.md#claude-mcp. Where the client cannot run a model session (no sign-in, no local MCP), use `sorite-dev-mcp … cli` on the same dispatch and say so.
- Launch a separate disposable development profile with a reviewed fixture/copy. Never use the person's live IDE, secret-bearing workspace or canonical working tree as an automated write target. Do not auto-trust code or install tools. Use existing authorisation and normal native approvals; never approve your own call or simulate confirmation. If no human can approve, report that limitation and run deterministic permitted tests instead.
- If local MCP is supported, configure the reviewed development adapter explicitly and discover its current tools. Prefer registered Sorite intelligence, diagnostics, project, test, profiler, proposal and status tools for relevant workflow work. Use existing tools, not bespoke queries of internal data. Use shell/build/test tools for missing functionality. CLI fallback must use the same dispatch and permission checks; do not claim Claude MCP usage when only CLI/scripted client ran.
- Exercise the changed workflow through observable product outcomes, including a denial or failure case where relevant. Observe actual native UI for UI changes, with safe bounded screenshots or structured state; do not infer rendering correctness from backend tests. Use readiness events and bounded waits, not sleeps. Keep secret-bearing windows out of screenshots.
- Record current commit/build, OS, tool/client versions, actual steps/results, expected vs observed, permissions, resource cost when relevant, failures and cleanup. Distinguish real client, scripted client, native GUI and headless. Add focused independent regression tests and record unresolved gaps in the package ledger; no generated artifacts, raw secrets or fabricated results.
- On disconnect/exit release owned resources and confirm no residual process, lease or adapter. Never widen existing gates to make a test pass. Dogfooding complements normal tests and shipped-product/physical verification, not a replacement. If an environment cannot support MCP, record the concrete blocker and continue using equivalent CLI or existing harness.
