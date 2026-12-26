# EM-016A — Extension runtime: detailed plan, preparation and exceptions

**Task identifier:** EM-016A. **Queue:** extension management, Stage D. **Priority:** P2. **Checkpoint: stop for the owner's approval of the exceptions.**

## Objective

Turn the accepted direction of ADR 0116 into a plan that can be built, and present what still needs approval.

## Relevant architectural context

ADR 0116 with its owner decision of 2026-12-26, ADRs 0055, 0064, 0069, 0072; /docs/docs/roadmap/extension-runtime-prototypes.md, /docs/docs/architecture/platform/extension-platform.md; `experiments/extension-runtime/`.

## Placement

After DS-010, while its checkpoint is open. Nothing here holds up P4-040 to P4-043.

## Functional requirements

- Host program, supervision, start on first use, idle end, restart rule, version of the host interface.
- Bounds for messages, memory, processor time, concurrency and output, each with what happens beyond it.
- Trusted compilation, where compiled code is kept, and how its integrity is checked each time.
- Containment for each platform, how it is verified, and what the product says until then.
- The mapping to the existing capabilities, permissions, lifecycle and cancellation, without naming the runtime in shared contracts.
- What the installation grows by.
- **One request for each exception**, narrow and with its alternative: licence of the runtime, the MPL-2.0 crate of its cache, `unsafe` in generated bindings, loading compiled code.

## Boundaries

- No product build runs third-party code. No runtime dependency enters the product before its licence exception is approved.
- Compiled code that an extension brings is never loaded.
- Preparation is limited to work that needs none of the exceptions.
- First-party providers stay compiled in.

## Completion

- Plan page, exception requests, ledger section in /docs/docs/roadmap/extension-management-validation.md, a decision card; commit `em(016A): …`, this file deleted.
