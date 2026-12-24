# Engineering instructions

## Before changing anything

Inspect the relevant implementation, requirements and accepted ADRs. Read /docs/docs/vision.md and /docs/docs/architecture.md for architectural work. Load only the relevant task skills from /.skills/; see /.skills/README.md. Repository-local skills may require agent-specific discovery configuration.

## Engineering rules

- Prefer safe Rust for performance-critical shared code, but evaluate alternatives. Keep language-specific semantics out of the shared core.
- Treat total process-tree memory, CPU, startup and input latency as requirements. Prefer incremental computation, bounded caches, cancellation and lazy loading. Never fabricate benchmark or test results.
- Preserve workspace trust, extension isolation and least privilege. Do not expose secrets or execute untrusted workspace code without consent.
- Safe Rust by default: `unsafe` only as an approved exception under ADR 0064, in the modules and operations of the register (/docs/docs/development/unsafe-exceptions.md, mirrored in /unsafe-exceptions.toml); never lower the policy lints.
- Deliver small tested vertical slices; justify dependencies and significant abstractions. Respect AGPL-3.0-or-later and commercial relicensing constraints.
- A new core feature is a subsystem (ADR 0054): a struct that owns its state, takes a `Cx`, implements the `Subsystem` lifecycle and never reaches another subsystem. A subsystem changed materially is migrated in that change; do not add fields to `Ide` (the allow-list test says how).
- Shared subsystems mark core invalidations (`ide_core::invalidations`, ADR 0052) where they change observable state; never add a fingerprint or per-turn comparison to tell a frontend what changed.
- Distinguish accepted decisions from proposals. Record significant decisions as proposed ADRs and report tests, limitations and unresolved decisions.

## Documentation (mandatory)

All substantive project documentation belongs under /docs/docs/ in the Docusaurus website; ADRs under /docs/docs/adr/ and website assets under /docs/static/. Root README, legal files, repository instructions and skill files are operational exceptions. Do not scatter specs, plans or architecture documents across source directories.

Write simple, concise, human-readable documentation. Answer the reader's question early, use short sections, avoid text dumps, raw logs and duplication. Use Mermaid diagrams for architecture, processes, lifecycles and interactions when they improve understanding; keep diagrams small and accompany them with brief prose. Use native Docusaurus note, tip, info, warning and danger admonitions to highlight meaningful context, guidance and risks; use them sparingly and explain mitigations. Follow /.skills/documentation/SKILL.md and update existing canonical pages. Validate the docs build and diagram rendering where possible; never commit generated output.

Every phase ends with user documentation for what it delivered (/docs/docs/development/product-documentation.md): per feature what, why, where in the workbench, steps, shortcuts, settings and defaults, examples, languages and platforms, limits, and real native-app screenshots from reproducible example workspaces. A phase is not accepted without it; ledgers and ADRs do not replace it. Write a feature's page in the change that delivers the feature.

## Testing and CI (mandatory)

Follow /docs/docs/testing/ci-strategy.md and load relevant testing skills. Include appropriate tests or a documented justification; bug fixes should add regression coverage where practical. Build and test changed functionality before claiming completion, report commands and actual outcomes, and explicitly disclose skipped validation. Never disable tests or weaken assertions to hide failures. Required functional, build and security checks must pass before merge. Use fast unit and relevant fast integration checks on branch pushes, deeper integration and E2E smoke tests on ready PRs, and bounded extended suites on demand or scheduled runs. Select checks conservatively using transitive dependency impact. Run the affected tests locally before pushing, push in batches (a finished slice, or at least every 30 minutes) rather than after every commit, and start manual extended runs and dev builds at checkpoints (ci-strategy.md, CI time). Validate documentation builds and website behaviour as applicable.

Performance remains a design priority but assessment is advisory: measure relevant changes and prepare a human-reviewed pre-release assessment. No numerical benchmark threshold or benchmark job success may be a hard CI, merge, deployment or release gate. This does not waive functional correctness or resource-safety tests (e.g. bounded queues and cancellation).

## IDE dogfooding (mandatory when applicable)

Use Sorite itself as a development tool for changes to user workflows, language intelligence, editor/workbench, agent capabilities, extension lifecycle, tooling and performance. Load /.skills/ide-dogfooding/SKILL.md and relevant task skills. Follow the [external-agent dogfooding specification](/docs/docs/architecture/platform/external-agent-dogfooding.md). When the optional development MCP adapter is available, build the current revision, connect to an isolated development instance, use existing registered Sorite agent tools to inspect and exercise the affected workflow, and record actual outcomes and any defects. Prefer Sorite's tools for relevant IDE operations, not a parallel implementation; retain shell/build/test tools for work the IDE cannot yet perform. For UI changes exercise the actual native view, not only backend calls. If MCP cannot be registered in this environment, use the same-session CLI or existing native/corpus harness as available and record the exact blocker, fallback and what was not verified. Do not silently skip the pilot or pretend a tool exists. Until P4-034A is built, continue using existing harnesses and report MCP as pending.

Do not install or auto-start an external adapter, grant yourself permissions, automate approval controls, use the person's live session, or expose secrets. Explicit operator authorisation and existing charter, trust, sharing, proposal and execution rules apply even to dogfooding. Use disposable fixture copies and a separate profile; no changes to the canonical checkout through an automated proposal without normal human review. MCP and CLI calls do not substitute for required independent tests. Include commit/build, platform, tool versions, workflow, actual evidence, limits and cleanup in the package ledger; make reproducible regressions from real defects. No additional idle process/listener in normal product builds.
