# UP-008: Amend P4H-006 (allocator evaluation) with the policy

**Approved 2026-12-11.** Runs with UP-001. E-05 stays unapproved.

Review section 5. Documentation only; the evaluation runs in Phase 4H as planned.

## Requirements

Add to /next-impl/phase-4h/006-allocator-evaluation.md and the Phase 4H page:

- Measure on the native workbench (ADR 0044), not the retired WebView host numbers.
- Candidates in this order: allocate less on the large-document paths; `GLIBC_TUNABLES` set by the Linux launchers and stripped from supervised child environments; a replacement global allocator (mimalloc, normal dependency review); only then `mallopt`/`malloc_trim` as register entry E-05.
- E-05 is proposed to the owner only with ADR 0064 section 8 evidence: committed reproducible benchmark, safe baseline in the same run, p50/p95, and memory in each platform's own metric (PSS from `smaps_rollup` on Linux, private bytes and peak working set on Windows, physical footprint on macOS), never PSS where it does not exist, no regression in typing latency or startup, and a margin over the safe options that justifies the `unsafe`.
- Results are advisory and never a CI gate.

## Acceptance

Package text updated; docs build passes.
