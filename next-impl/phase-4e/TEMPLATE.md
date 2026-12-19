<!-- Template for a Phase 4E package. Copy to NNN-<slug>.md; this file is never worked. -->
# P4E-NNN — <Extension name>

**Task identifier:** P4E-NNN. **Phase:** Phase 4E — First-party extensions. **Priority:** P0 | P1 | P2. **Owner idea:** <date and link to the owner's message>.

## Objective

<One or two sentences in the owner's terms: what a developer can do once this is delivered.>

## Extension identity

- Id: `sorite.<name>`. Display name: <name>. Category (ADR 0070): <category>. Directory (ADR 0078): `/extensions/<category>/<name>/`.
- Default enablement: enabled | disabled (<reason or owner decision>). Workspace enablement allowed: yes | no.
- Activation: <lazy trigger: command, file type, view opened, …>.

## Owner requirements

<The owner's requirements, quoted or closely paraphrased. Mark anything inferred as "Proposed".>

## Relevant architectural context

<Contracts and registries it uses (ADR 0055 / Phase 3A), related features already in the product, related queues.>

## Dependencies and prerequisites

<Other P4E packages, EM/DS/AG/AW packages, Phase 4 capabilities.>

## Existing implementation to inspect or reuse

<Crates, extensions and views to reuse; never duplicate a connection manager, settings store, view or registry.>

## Functional requirements

- <…>

## Contributions

| Kind | Id | Notes |
|---|---|---|
| Command / view / setting / decoration / provider | `sorite.<name>.…` | |

## Architectural and integration requirements

- Bundled, compiled-in pattern only (README); no executable runtime. Talks to the host only through published contracts; no dependency on `ide-core` or another extension (ADR 0078 boundary test).
- Settings declared in the manifest (ADR 0074); colours and icons from appearance roles and icon packs (ADR 0065).
- Native view on the unified UI components; place in the shell: <tool window, panel, status bar, editor decoration, …>.
- Any contract gap is recorded, with the smallest contract change proposed for the owner.

## Performance and resource requirements

- Disabled: no registrations, processes, watchers, timers, tasks or caches (ADR 0072). Enabled but unused: nothing runs or polls.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping; every queue, cache and buffer has a bound and overload behaviour.
- Measured disabled and enabled against the Phase 4H baseline; advisory, never a CI gate.

## Security and data-integrity requirements

- Workspace trust and per-root permissions enforced in the Rust host. No workspace-controlled code or configuration executed without the execution permission. No network access without explicit consent. Secrets only through the credential service. AI use (if any) follows ADR 0092 and the AI-off guarantees.
- Untrusted input is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record CI-runner versus physical evidence; owner-run and hardware checks go to FINAL-000.

## Exclusions and scope boundaries

- <…>

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip.
- <feature tests>

## Measurable acceptance criteria

- <…>

## Required documentation and ADR updates

- Product documentation page for the extension with real screenshots of the native app, light and dark (/docs/docs/development/product-documentation.md).
- Ledger entry in /docs/docs/roadmap/phase-4e-validation.md; row status on /docs/docs/roadmap/phase-4e.md.
- <ADRs, if a decision is needed>

## Open owner decisions

- <…>
