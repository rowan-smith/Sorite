# 0055: Extension platform: tiers, manifest format 4, activation and permissions

- Status: Proposed. The executable runtime is deliberately not decided here.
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
