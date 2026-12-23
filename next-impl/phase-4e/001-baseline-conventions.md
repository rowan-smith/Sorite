# P4E-001 — Phase 4E baseline and first-party extension conventions

**Task identifier:** P4E-001. **Phase:** Phase 4E — First-party extensions. **Priority:** P0.

## Objective

Start Phase 4E from measured facts: confirm the extension platform delivers what the queued extensions need, record the resource baseline they are compared against, and set up the ledger and documentation scaffolding.

## Relevant architectural context

ADRs 0055, 0070 to 0074, 0078, 0065, 0091, 0092, 0098. Extension management Stages A to C (EM-001 to EM-016). Phase 4H acceptance (P4H-017) budgets and baseline.

## Dependencies and prerequisites

Phase 4H accepted by the owner (P4H-017); EM-016 complete.

## Existing implementation to inspect or reuse

`/extensions/editor/rainbow/` (`sorite.rainbow-brackets`, `sorite.rainbow-indents`), `sorite.ai`, the Git, GitHub and GitLab extensions, the extension boundary test, the Extensions view, the declarative settings component, the docs screenshot harness.

## Functional requirements

- Read every queued P4E package and list the contracts, registries and contribution points each needs. Mark each as available, available with a gap, or missing. For a gap or missing contract, propose the smallest change and where it belongs (shared crate owner); do not implement it here unless trivial and in scope.
- Record the Phase 4E resource baseline (idle memory, startup, idle CPU, typing latency) from the Phase 4H acceptance build with the Phase 4H harness and environment.
- Write a short conventions section on /docs/docs/roadmap/phase-4e.md: directory, id and category rules, default enablement policy, test checklist, documentation checklist.
- Order the queued packages by dependency and propose any extra checkpoints to the owner.

## Exclusions and scope boundaries

- No extension features. No executable runtime work.

## Required automated and manual tests

- Extension boundary test and disable-is-dead tests of the existing bundled extensions pass on the baseline commit.

## Measurable acceptance criteria

- Ledger created with the gap table and the baseline; every queued package has a stated dependency order.

## Required documentation and ADR updates

- Create /docs/docs/roadmap/phase-4e-validation.md and add it to the sidebar.
- Update /docs/docs/roadmap/phase-4e.md.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Verify P4-035 catalogue schema, shared recommendation view, trust and application flow, compatibility validation and language/framework matrix generation. Define authoring checklist, fixtures and supported-language coverage; check IDs, overlap and unavailable features. If a contract is missing, propose the smallest shared-owner change rather than another manager. Include catalogue scale/idle/activation in the baseline and ledger.

## Amendment 2026-12-23: verified hybrid intelligence

Add verified hybrid intelligence to extension conventions and P4E-900 validation. Consumers declare required authority/scope and use host-mediated eligible capabilities, preserve approximate/partial/stale/unsupported labels and safe fallback, add applicable differential/golden regressions against shared fixtures. No independent semantic backend, shadow queries or duplicate index. Recommendations never lower correctness authority or silently activate providers.

## Amendment 2026-12-23: optional tooling and launched application monitor

Require declarative tool dependencies (role, version/ABI/platform, optional feature, acquisition and permissions), reuse discovered compatible tools and existing managed catalogue; no implicit install or extension-local tool manager. P4E-900 checks missing/disabled/offline tools, consent and no extra process/collector while unused. P4E-028/042 reuse P4-037A run identity, monitor and profiling contracts.
