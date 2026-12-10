# 0055: Extension platform: tiers, manifest format 4, activation and permissions

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint, with the requirements recorded at the end. No executable extension runtime is selected; that needs separate approval. Before: Proposed. Direction approved by the owner on 2026-12-10 with the requirements recorded at the end; formal acceptance is decided at the Phase 3 013E checkpoint. The executable runtime is deliberately not decided here.
- Date: 2026-12-09
- Builds on [0005](./0005-extension-execution-model.md), [0033](./0033-capability-and-command-contracts.md) and [0051](./0051-contribution-registries.md); audit findings B-3, B-5, B-6, B-8, S-3, S-4; specification: [extension platform](../architecture/platform/extension-platform.md)

## Context

Manifests are declarative and well validated, and a manifest may never name a program. As a result a third party cannot add a language, a debugger or a tool window, although Sorite has generic, supervised clients for the Language Server and Debug Adapter protocols. The manifest has no place for permissions, activation or version ranges, which any model beyond pure data needs. The runtime evaluation is scheduled late in Phase 4, after most contracts.

## Decision

1. **Tiers.** Extensions contribute to the core registries at one of four tiers: declarative data (0); declared adapters that start a user-installed tool over a protocol Sorite implements (1); executable logic in a runtime to be chosen (2); isolated custom views (3). Built-in features use the same registries with native handlers.
2. **Manifest format 4** adds a host API range separate from the format version, `runs_on` (ui or workspace), dependencies with ranges and conflicts, declared `permissions`, `activation` events, requested `limits`, per-contract version ranges, and declarative views. Formats 1 to 3 load unchanged. A runtime entry point stays rejected.
3. **Lifecycle.** Registration is data only and runs no extension code. Activation happens on declared events; deactivation on idle, disable, revocation, loss of trust, budget breach or crash, under the supervised-service policy.
4. **Permissions** are declared, shown before enabling, stored outside the workspace, bound to epochs and enforced by the access check of ADR 0053.
5. **UI contributions are data** rendered by first-party components. Custom content, when added, runs in an isolated surface that can only message its own extension.
6. **Tier 1 needs the owner's explicit approval** because it reverses the rule that a manifest cannot cause a program to start. The tool is resolved by the toolchain service, never shipped in the package, and starts only in a trusted root after consent for that tool.
7. **The runtime is chosen by measurement.** A written evaluation fixes requirements and the measurement plan now (PF-003); prototypes and the decision stay in P4-036.
8. **Ids.** One format and one namespace; built-in ids move to `sorite.*` with aliases.

## Alternatives considered

- **Stay declarative until a runtime exists.** Safe; no third-party languages or debuggers for the foreseeable future.
- **Choose a runtime now.** Decides without measurements against a memory budget that is already exceeded.
- **Extension code in the workbench page.** No new process; inherits the page's whole bridge surface and ties the ecosystem to a WebView frontend.
- **Native libraries.** Rejected by ADR 0005 and ADR 0042.

## Consequences

- Languages and debuggers can come from third parties without a runtime, if Tier 1 is approved.
- The manifest is ready for a runtime without promising one.
- Consent text must state real containment: a separate process is fault isolation, not a sandbox.
- Licensing of the SDK boundary remains an open question for the owner or counsel.

## Validation

Packages PF-013 (format 4, activation, permissions for Tiers 0 and 1) and PF-014 (adapters, if approved); the bundled language extensions are rewritten in format 4 using only public contribution points.

## Owner requirements on the approved direction (2026-12-10)

The owner approved the direction of this record with the following requirements. They bind the packages that implement it. Formal acceptance is decided at the 013E checkpoint.

- **Tier 1 declared adapters are approved** for user-installed language servers and debug adapters, with these rules: the executable is resolved only through the trusted toolchain service, never from a path in the manifest, the package or the workspace; arguments are a structured list, never a shell string, with no shell, no interpolation beyond a fixed documented set of variables, and bounded size; starting requires explicit user consent and workspace trust; the consent states the resolved executable, its arguments and that the program runs with the user's full privileges, unsandboxed; a material change (the resolved executable or its identity, the launch configuration, or the permissions requested) invalidates the consent and requires reauthorisation.
- **Permissions attach to a verified installation identity and provenance**, not to the self-declared `publisher.name`. The host assigns each installation an identity derived from how it was installed (source, content digest, and a verified signer when signing exists). Grants are stored against that identity. An update keeps grants only when the host can verify continuity from the same provenance; otherwise it is a new installation with no grants. A package that merely declares the same `publisher.name` as another never inherits its grants, and two such packages cannot be installed side by side without the user resolving the clash.
- **Custom extension WebViews**: untrusted executable extension content must have an enforceable security boundary. Containment is never weakened to accommodate a platform's embedding limitations; where the boundary cannot be enforced the feature is unavailable on that platform. This is the same rule as ADR 0044 and its preview host.
- **Ecosystem objective.** The design should accommodate both open-source and proprietary third-party extensions and a separately usable SDK where legally appropriate. This is a design objective, **not a licensing commitment**. The seven licensing questions in the security model are recorded for later review by the owner or counsel.
- Marketplace, distribution, signing and revocation decisions are **deferred** by the owner. The package and identity formats keep room for them.
- No executable extension runtime and no SDK licence is selected without separate approval.

## Owner decisions at the Stage B checkpoint (2026-12-11)

- **Ecosystem.** Independently distributed open-source and proprietary extensions remain a design objective, subject to legal review.
- **SDK.** A permissively licensed public SDK with generated bindings is preferred. No final SDK licence is selected without separate approval.
- **Contributions.** The existing contributor agreement stays for first-party repository contributions.
- **Third-party components.** Every bundled third-party component needs records of provenance, licence, integrity and redistribution terms.
- **Runtime prototypes.** WebAssembly, supervised processes and the optional isolated WebAssembly host are approved as P4-036 prototype candidates. No executable runtime is selected or added.
- **Containment.** Untrusted executable extensions need enforceable containment on every platform where they are supported; where it cannot be enforced, they are not supported there.
- **Still gated separately:** marketplace operation, production signing, runtime licence exceptions, remote transport and external AI protocols.
- The licensing questions in the security model stay open for the owner or counsel.
