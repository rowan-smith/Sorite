# 0098: Verification policy and frontend roles (standing owner decisions)

- Status: Accepted (owner decision, 2026-12-17). Standing decisions across all architecture, implementation and acceptance documentation.
- Date: 2026-12-17
- Amends: [0029](./0029-frontend-roles-after-phase-2-5h.md) (frontend roles), [0044](./0044-native-workbench-and-editor.md) (native workbench), [0084](./0084-preview-host-arrangement-per-platform.md) (preview host); affects every queue that had owner-run or physical-hardware gates (Phase 3 039, NF-027 to NF-029, Phase 4, Phase 4H, Phase 5).

## Context

Several packages stayed open only because owner-run or physical-hardware evidence (the owner-run kit, screen readers, input methods, hardware performance, real displays, physical installs) was not available. At the same time the native workbench had become the target desktop frontend while ADR 0029 still named the WebView build as the production default.

## Decision

### Verification policy

1. **No intermediate phase is gated on manual or physical-machine evidence.** Mandatory owner-run, manual hardware and physical-machine verification is removed from every phase before the end of Phase 5.
2. **Deferred, not waived.** These requirements move to the final Phase 5 production qualification checkpoint (FINAL-000, `next-impl/phase-5-final/000-deferred-owner-hardware-verification.md`, kept by the native frontend queue), which consolidates them. They include:
   - physical-hardware performance measurements (and hardware counters);
   - manual accessibility and screen-reader verification;
   - real input-method testing;
   - GPU, display scaling, HiDPI and multi-monitor verification;
   - physical installation and launch verification;
   - manual operating-system integration checks (for example credential-store unlock flows, the Windows console behaviour, execution on Intel macOS hardware);
   - every outstanding owner-run kit requirement.
3. **Packages are not blocked by them.** No Phase 3, native frontend, Phase 4 or Phase 4H package stays open solely because owner-run or physical-hardware evidence is unavailable. A package whose only remaining blockers were such checks is closed, with the deferred checks listed in FINAL-000.
4. **Automated verification stays mandatory.** Automated correctness, security, integration and applicable CI verification remain required. Automated regression tests are not weakened, skipped or relaxed by this decision.
5. **Honest labelling stays.** CI-runner and virtual-machine results are labelled as such and never reported as hardware results.
6. Independent binary reproducibility stays assigned to P4H-012.

### Frontend roles

1. **The native frontend is Sorite's default desktop IDE** and the primary local workbench.
2. **The WebView frontend is the architectural foundation of the future browser-based and cloud-hosted IDE.** Browser and cloud development will reuse its components, adapted to a browser-compatible transport and remote workspace services. The existing WebView *desktop* host is not assumed to be cloud-ready.
3. **Both frontends are maintained, buildable and tested**, and both consume the same authoritative shared core and versioned contracts. Business logic and language intelligence are not duplicated in either frontend.
4. **Security boundaries are preserved** for the browser and cloud work: authentication, workspace isolation, permissions and the existing trust and access checks. Remote transport and hosting remain separately gated (P4-039).

### Not authorised

No public release, tag, signing or merge into `main` follows from these decisions.

## Consequences

- Phase 3 039 and NF-027 to NF-029 are reconciled against this policy; their deferred items are listed in FINAL-000.
- Phase 4 and Phase 4H packages keep their automated and CI acceptance; any physical-hardware part of their acceptance is moved to FINAL-000.
- ADRs 0029, 0044 and 0084 carry amendments pointing here.
