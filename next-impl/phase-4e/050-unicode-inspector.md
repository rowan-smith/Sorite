# P4E-050 — Sorite Unicode Inspector (`sorite.unicode-inspector`)

**Task identifier:** P4E-050. **Phase:** Phase 4E — First-party extensions. **Priority:** P1 (*Proposed*). **Owner idea:** Sorite project conversation, 2026-12-19: owner explicitly selected Unicode Inspector and requested specification and addition to Phase 4E, reusing existing functionality and consolidating overlap. Detailed design below is *Proposed*; no early implementation authorised.

## Objective

Invisible characters, suspicious code points and encoding inspection, integrated with the existing Sorite workbench and authoritative providers.

## Extension identity

- Id: `sorite.unicode-inspector`; display name: Sorite Unicode Inspector; category: `editor`; proposed directory: `/extensions/editor/unicode-inspector/`.
- Bundled first-party; default enabled (*Proposed*); workspace enablement yes. Activation: Visible supported text or explicit inspect selection/file. No implicit external execution, connection, listener or data collection.

## Owner requirements

Deliver Unicode Inspector with invisible characters, suspicious code points and encoding inspection. Reuse existing functionality and consolidate overlapping features; the following design details, priorities and provider choices are proposed.

## Relevant architectural context

Approved extension contracts/registries (ADR 0055, Phase 3A, ADRs 0070–0074, 0078); native unified UI and appearance roles (ADR 0065), credential store (ADR 0091), AI isolation (ADR 0092). Use host-mediated capability negotiation, source revisions and provider provenance.

## Dependencies and prerequisites

P4E-001; P4-023; P4-016; ADR 0073; P4E-007 optional. Verify delivered capabilities against code and ledgers; retain existing approval gates. Optional contributions do not impose direct extension crate dependencies or circular prerequisites.

## Existing implementation to inspect or reuse

Inspect the prerequisites and their authoritative contracts before implementation; reuse existing editor/document/diagnostic, process, toolchain, test, artifact, graph, preview, connection and schema services wherever the functional requirements name them. If existing extension owns a feature, extend or consume its shared contract rather than create a second backend or registry.

## Functional requirements (*Proposed*)

- Reveal zero-width, bidi control, unusual whitespace, non-printing and confusable characters with code point, Unicode name, category, script and escaped representation. Distinguish valid linguistic use from potentially suspicious contexts; no blanket non-ASCII warnings.
- Inspect graphemes, normalization form, BOM, encoding and invalid byte sequences where original bytes are available; explicitly distinguish decoded buffer from raw bytes.
- Configurable per-language exclusions and severity; inspect selected span or bounded file scope; report mixed-script/confusable identifiers using maintained Unicode data with version. Link to shared Problems/security inspection rather than duplicate security rules.
- Reviewed replacements or normalization with exact diff and undo, preserve meaningful text, refuse lossy automatic changes.

## Contributions (*Proposed*)

| Kind | Id | Notes |
|---|---|---|
| Commands, views, settings, providers and decorations as applicable | `sorite.unicode-inspector.*` | Register through approved host contracts; exact contribution IDs and native placement established from the existing workbench. Reuse existing tool windows/editor tabs and accessible list/table alternatives. |

## Architectural and integration requirements

- Bundled compiled-in Rust pattern, format 5 manifest, composition-root registration; use declarative contributions where sufficient. No executable extension runtime, no dependency on ide-core or another extension (ADR 0078).
- Manifest-declared settings and appearance roles, single command path, revision-aware document/undo, common decoration/layout budgets. Any new host contract is the smallest needed change owned by shared crate; review before consumers depend on it.
- Preserve existing state and core features when disabled. No parallel semantic engine, sampler, runner, connection pool, store or preview framework.

## Performance and resource requirements

- Disabled means no exclusive registrations, processes, watchers, timers, tasks or caches. Enabled but unused means no active background work, polling or connection. Reuse shared services; only active views subscribe.
- Heavy work off UI/session owner threads; cancellable generation-aware work, bounded queues/caches/input/output/streams with explicit overload behaviour. Honour viewport and large-document budgets.
- Record enabled/disabled startup, binary size, process-tree memory/CPU, activation and interaction latency, resource reclamation against Phase 4H; include tool/instrumentation overhead when applicable. Measurements advisory, never CI gates; deterministic safety checks may gate.

## Security and data-integrity requirements

Workspace trust, root and effect permissions enforced by Rust host; explicit network and execution consent; credential service, AI-off guarantees and no raw secrets in logs/ordinary settings/AI. Bound untrusted input size/depth/time and retention. No implicit installs, uploads, remote mutations or agent-driven external effects; exact target and revision checks, reviewed writes and undo where applicable. Treat configs, tools, previews, artifacts and imported reports as hostile. Do not claim cancellation rolls back external effects.

## Platform compatibility requirements

Linux x86_64, macOS arm64/x64, Windows x64. Record actual provider/platform coverage, CI vs physical evidence and unsupported capabilities; physical/owner checks in FINAL-000.

## Exclusions and scope boundaries

No duplicate foundational backend, unsupported capability fabrication, new executable extension runtime or general-purpose remote development. Provider-specific operations fail closed; advanced scope may be deferred only by owner decision.

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip, AI-off where relevant, native light/dark and accessibility tests.
- Combining marks, RTL, emoji/ZWJ, mixed scripts, confusable identifiers, invalid UTF-8, BOM, normalization, literal escapes, large files, correct byte/grapheme offsets. No edits without approval.

## Measurable acceptance criteria

- Feature-specific tests above pass, requirement-to-evidence trace, actual tool versions and honest coverage/limitations recorded.
- Existing state and authoritative features preserved; ADR 0078 boundary test passes, exclusive resources reclaimed after disable, performance measurements recorded.
- Real native screenshots demonstrate populated workflow and failure/unsupported state.

## Required documentation and ADR updates

- Product guide with real populated native screenshots light/dark, workflows, settings, shortcuts and limits under product-documentation.md.
- Phase 4E validation ledger, roadmap row, compatibility matrices; proposed ADRs for significant shared contract/tool/security decisions using next free number.
- Follow queue README checks and commit protocol; no implementation before Phase 4E authorisation.

## Open owner decisions

Proposed enabled; conservative default visibility and Unicode data version; encoding view reuse.

