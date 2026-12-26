# P4-036A — Extension ecosystem interoperability: assessment

**Task identifier:** P4-036A. **Queue:** Phase 4. **Priority:** P2. **Assessment only: no compatibility host, no registry connection.**

## Objective

Requested by the owner on 2026-12-26. Say which parts of other editors' extensions Sorite could use, at what cost and with what risks.

## Relevant architectural context

ADRs 0055, 0065, 0070 to 0072, 0116 (owner decision 2026-12-26); /docs/docs/roadmap/extension-runtime-prototypes.md.

## Placement

After DS-007, in any gap where an owner checkpoint is open. Independent of EM-016A.

## To evaluate

- VS Code extensions that only declare data, and the VSIX package.
- Themes, icons, snippets, key bindings and compatible language declarations.
- Reuse of Sorite's existing language server and debug adapter support.
- An optional JavaScript extension host as a bridge, isolated in a process of its own.
- How much of the VS Code API it would need, with permissions, licences and performance.
- Open VSX as a registry that would need its own approval.
- IntelliJ themes, keymaps, templates and portable tools.

## Boundaries

- No full IntelliJ Platform binary compatibility, and no other IDE platform embedded.
- Shared contracts must not depend on the WebAssembly runtime more than necessary; a compatibility host would use the same checked capabilities and lifecycle.
- Facts about other products are checked against their current published documentation and terms, with the date. Nothing is downloaded or bundled without a licence check.

## Completion

- A page under /docs/docs/roadmap/, a proposed decision record if one is needed, questions for the owner, a ledger section; commit `phase4(036A): …`, this file deleted.
