---
name: property-based-testing
description: Generate inputs and operation sequences to test well-defined invariants.
---
# property based testing

- State the invariant and its valid domain first. For buffers consider round-trip edits, undo/redo, Unicode boundaries and equivalence between incremental and full results.
- Use bounded generators and shrinking; include boundary cases and invalid input where the API contract defines behaviour.
- Compare complex implementations to a simple reference model where practical; avoid reproducing the implementation in the oracle.
- Record seeds and minimized failing cases. Convert important failures into deterministic regression fixtures.
- Keep a bounded fast case count in push CI and run extended cases on demand or scheduled CI. Evaluate tools such as proptest before adding dependencies.
