# P4E-025 — Sorite Protobuf (`sorite.protobuf`)

**Task identifier:** P4E-025. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** 2026-12-19, Sorite project conversation: "Schema intelligence and code generation". The owner requested this extension and its addition to P4E. Detailed scope below is proposed; decisions remain subject to owner review.

## Objective

Proto schema intelligence, descriptor navigation, compatibility and reviewed protoc/Buf code generation within Sorite, reusing shared intelligence and services.

## Extension identity

- Id: `sorite.protobuf`; display name: Sorite Protobuf; category: `languages`; directory: `/extensions/languages/protobuf/` (category/directory proposed).
- Bundled first-party, default enabled (*Proposed*); workspace enablement yes. Lazy activation on relevant file/context or explicit command/view; no automatic external connection, execution or collection.

## Owner requirements

Schema intelligence and code generation (P2). Implementation details and provider ordering below are proposed, not permission to begin early.

## Relevant architectural context

Use approved P4E contracts, shared registries, native unified UI, ADRs 0055, 0070–0074, 0078, 0065, 0091 and 0092. Optional integration is host-mediated, never a direct extension crate dependency.

## Dependencies and prerequisites

P4E-001; P4-007–009/013/014/023/030; optional P4E-003/020 consumers. Confirm actual delivery from code and ledgers; gated dependencies remain gated.

## Existing implementation to inspect or reuse

Editor language/schema providers, navigation, toolchain/process services and shared API contract; Schema Explorer, compare, descriptor provider and generation commands.

## Functional requirements (*Proposed*)

- Proto2, proto3 and Editions where authoritative tools support them; completion, hover, formatting, diagnostics, package/import resolution, message/enum/service/oneof navigation and well-known types.
- Validate field numbers, reserved names/ranges, duplicates and references; preserve custom options and unknown syntax. Reuse maintained tooling, not a bespoke compiler.
- Descriptor explorer, verified generated-code/source navigation; typed descriptors for API Studio gRPC and Messaging payload decoding, without requiring either extension.
- Compatibility comparison against selected revision/file/descriptor; supported Buf or equivalent checks, distinguish wire, JSON, source and configured policy compatibility.
- Reviewed protoc/Buf code generation: selected inputs, import roots, versions, plugins, languages and output locations. Run in bounded staging under execution permissions; inspect output diffs/conflicts before transactionally applying. No silent overwrite.
- Local schema intelligence first, then compatibility and generation; remote registries/modules/plugins require separate permission and policy review.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers | `sorite.protobuf.*` | Editor language/schema providers, navigation, toolchain/process services and shared API contract; Schema Explorer, compare, descriptor provider and generation commands. Final IDs follow host registry conventions. |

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
- No automatic downloads, plugin execution or network; root-bounded imports, recursion/size limits, staging path/symlink checks, reviewed writes; external plugins treated as executable code.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64; record CI vs physical evidence, unsupported capabilities and deferred physical checks in FINAL-000.

## Exclusions and scope boundaries

No automatic remote mutation, autonomous remediation, new extension runtime or separate backend where shared infrastructure exists. Unsupported/provider-specific operations must fail closed. Additional scope requires owner review.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, accessibility and native light/dark tests.
- Proto2/3/Editions fixtures where supported, invalid fields/imports, recursion, custom options, wire/JSON differences, unsupported versions, malicious plugins and path escape, cancelled generation and undo.

## Measurable acceptance criteria

- Diagnostics match authoritative fixtures; generation cannot modify workspace before approval; bounded descriptors via host contract; unsupported variants labelled.
- Boundary test passes; no exclusive resources after disable; document actual measurements and limitations.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits; follow product-documentation.md.
- Validation ledger entry, roadmap status and compatibility matrix; proposed ADR for significant contract/provider/security choices using next free number.
- Follow queue README checks and commit protocol.

## Open owner decisions

Tool/parser and licences, Editions and target-language coverage, remote plugin policy, default enablement.

