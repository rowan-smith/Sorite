# P4E-026 — Sorite Package Publisher (`sorite.package-publisher`)

**Task identifier:** P4E-026. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** 2026-12-19, Sorite project conversation: "NuGet, Cargo, npm and PyPI publishing". The owner requested this extension and its addition to P4E. Detailed scope below is proposed; decisions remain subject to owner review.

## Objective

Package metadata, build/pack, artifact review and explicitly approved exact-artifact registry publication within Sorite, reusing shared intelligence and services.

## Extension identity

- Id: `sorite.package-publisher`; display name: Sorite Package Publisher; category: `build-tools`; directory: `/extensions/build-tools/package-publisher/` (category/directory proposed).
- Bundled first-party, default enabled (*Proposed*); workspace enablement yes. Lazy activation on relevant file/context or explicit command/view; no automatic external connection, execution or collection.

## Owner requirements

NuGet, Cargo, npm and PyPI publishing (P2). Implementation details and provider ordering below are proposed, not permission to begin early.

## Relevant architectural context

Use approved P4E contracts, shared registries, native unified UI, ADRs 0055, 0070–0074, 0078, 0065, 0091 and 0092. Optional integration is host-mediated, never a direct extension crate dependency.

## Dependencies and prerequisites

P4E-001; P4-007–009/024/037; ADR 0091; optional P4E-005/008. Confirm actual delivery from code and ledgers; gated dependencies remain gated.

## Existing implementation to inspect or reuse

Existing package/toolchain, Git, task/test and artifact inspection services; Publisher tab, prepare, inspect, reviewed publication and status commands.

## Functional requirements (*Proposed*)

- Discover publishable packages, name/scope, version, metadata, dependencies and registry for NuGet, Cargo, npm and PyPI; support multi-package roots and private registries; respect non-publishable settings.
- Validate metadata/version using ecosystem tooling, show changelog, tests, licences and audit evidence; unavailable checks not shown as passes. Reviewed version/metadata edits.
- Explicit pack/build through approved toolchain; disclose hooks, inspect actual artifact contents, hashes, size and sensitive-file warnings. Bounded safe archive previews.
- Dry-run/check where supported; distinguish local validation, network access and hooks; no guarantee of publication success.
- Review binds artifact digest(s), package name/version, registry, account/scope, toolchain and inputs. Revalidate before upload. If ecosystem tooling repackages and exact reviewed-artifact binding cannot be guaranteed, refuse live publishing for that path pending approved safe workflow.
- Credential service, MFA and redacted output. On failure/cancellation reconcile authorised registry state before separately approved retry; never automatically republish/unpublish.
- First NuGet and Cargo packaging/review, then npm/PyPI. Live publishing against disposable/private sandbox only for tests. Signing, provenance attestations and release automation separately gated.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers | `sorite.package-publisher.*` | Existing package/toolchain, Git, task/test and artifact inspection services; Publisher tab, prepare, inspect, reviewed publication and status commands. Final IDs follow host registry conventions. |

## Architectural and integration requirements

- Compiled-in Rust extension, format 5 manifest, composition-root registration; no new executable runtime, no dependency on ide-core or another extension (ADR 0078).
- Manifest settings (ADR 0074), appearance roles and icons (ADR 0065), native registered views, keyboard and accessible list/table alternatives.
- Reuse shared connection, process, graph, document and intelligence services as applicable; no duplicate stores or registries. Record missing contracts and propose smallest shared change; stop for owner review before dependents consume changed contracts.
- Deliver vertical slices; optional providers degrade honestly when disabled; owner approval before deferring required scope.

## Performance and resource requirements

- Disable-is-dead: no registrations, processes, watchers, timers, tasks or caches. Unused: no polling or background work beyond bounded registration/discovery.
- Heavy work off UI and session owner threads; cancellable, generation-aware operations; bounded queues, caches, streams, parsing and outputs with stated overload behaviour.
- Measure enabled/disabled startup, memory, CPU, activation, interaction, executable size and resource reclamation against Phase 4H baseline, including subprocesses. Advisory measurements, never CI gates; deterministic resource-safety checks may gate.

## Security and data-integrity requirements

- Host-enforced workspace trust, per-root permissions, execution and network consent; credentials via ADR 0091; AI isolation ADR 0092; no required AI. Size/depth/time/retention limits for hostile inputs.
- Separate build execution, network and irreversible publication approvals; exact registry identity, artifact and account; no automatic publish on build/tag/open, no agent publication, no public registry writes in tests. No credential disclosure, MFA bypass or automated tags/releases.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64; record CI vs physical evidence, unsupported capabilities and deferred physical checks in FINAL-000.

## Exclusions and scope boundaries

No automatic remote mutation, autonomous remediation, new extension runtime or separate backend where shared infrastructure exists. Unsupported/provider-specific operations must fail closed. Additional scope requires owner review.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, accessibility and native light/dark tests.
- Fixtures and disposable registries: metadata, multi-package scope, private manifests, hooks, archive traversal, sensitive files, changed artifact, wrong registry/account, duplicate version, MFA denial, uncertain publication and no auto retry.

## Measurable acceptance criteria

- Capability matrix distinguishes packaging/live publishing; wrong target/version/hash refused; no public publish in CI; disable leaves artifacts and user files intact.
- Boundary test passes; no exclusive resources after disable; document actual measurements and limitations.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits; follow product-documentation.md.
- Validation ledger entry, roadmap status and compatibility matrix; proposed ADR for significant contract/provider/security choices using next free number.
- Follow queue README checks and commit protocol.

## Open owner decisions

First tools and private registry fixtures, exact-artifact upload per ecosystem, signing gate, default enablement.

**Proposed checkpoint:** owner review after validation, particularly external effects/security and shared contracts; confirm schedule at P4E-001.
