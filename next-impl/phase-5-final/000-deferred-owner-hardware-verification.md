# FINAL-000: Final Phase 5 production qualification (deferred owner-run and physical-machine verification)

**Task identifier:** FINAL-000. **Phase:** Final integrated acceptance. **Priority:** P0. Runs before FINAL-001.

## Objective

Run, at the end of Phase 5, every verification that needs the owner, a physical machine, a GPU, a real screen reader, a real input method or a real window. Until then none of these checks is mandatory and none of them blocks a package, checkpoint or phase acceptance.

## Owner decision (2026-12-17)

Rowan, in the thread "Implement native frontend migration", 2026-12-17 08:52Z:

> Remove any mandatory owner or hardware check until end of phase 5.
>
> Make native default, and webview as browser / cloud version

And the standing decision the same day (08:56Z; full text in /docs/docs/adr/0098-verification-policy-and-frontend-roles.md): remove all mandatory owner-run, manual hardware and physical-machine gates from intermediate phases and consolidate them here, deferred and not waived. They include physical-hardware performance; manual accessibility and screen-reader checks; real input methods; GPU, display scaling, HiDPI and multi-monitor; physical installation and launch; manual operating-system integration checks; and every outstanding owner-run kit requirement. Automated correctness, security, integration and CI verification stay mandatory in every phase.

Consequences recorded with this package:

- Every owner-run check and every physical-hardware check that a package, checkpoint or phase acceptance named as mandatory is moved here. Phase 3 acceptance (039), Phase 4, 4H and 5 packages, NF-027, NF-028 and NF-029 no longer wait on them.
- What is moved is still required, and is never cleared by VM or CI evidence. The rows stay listed as pending in their ledgers with a pointer to this package; nothing is marked verified.
- The native workbench became the default desktop frontend the same day, without these results (ADR 0029 and 0044 amendments). If a check here fails, it is a defect to fix, not a reason the switch waits.

## Dependencies and prerequisites

P5-020 accepted by the owner. A physical Linux, Windows and macOS (arm64; Intel or Rosetta for x86_64) machine, the screen readers and input methods listed below, and the owner or a tester the owner names.

## What is collected here

The step-by-step checklist (machines, tools, artifacts and commands) is /docs/docs/testing/remaining-verification.md; run it from there. The lists below say where each item comes from.

From the native frontend (ledger /docs/docs/roadmap/native-frontend-validation.md, "Pending verification", and the [owner-run kit](/docs/docs/testing/owner-run-kit.md), 28 checks):

- PV-1 to PV-15: shaping and emoji on Windows and macOS system fonts; physical-hardware memory, start-up, key-to-pixels and idle CPU (PV-2, PV-7); renderer defaults and caret cost with a GPU (PV-4); real screen readers (NVDA, Narrator, VoiceOver, Orca) and real input methods (IBus, Fcitx, Windows IME, macOS input sources, dead keys, AltGr) (PV-3, PV-5, PV-6); the shell and its windows at 100, 150 and 200 % in a real window on each system (PV-8 to PV-11, PV-14); Markdown preview and extension panels on Wayland, Windows and macOS with the hostile-page test (PV-12, PV-13); the long fuzz campaigns on Windows and macOS (PV-15).
- Kit checks M (measurements, including M4 slow-session start-up cold and warm), S (screen readers), I (input methods) and W (real windows, including W10 preview hosts and W11 splash and first launch at high DPI and in both themes).
- The popup and accessibility reassessment against real screen-reader evidence (NF-027 review condition).
- Physical installation and launch of the dev or preview archives on each system (unpack, run, first launch, uninstall), and manual operating-system integration (file associations, Reveal in OS, terminals, credential stores, notifications) on each system.
- Multi-monitor with mixed scale factors.
- Wayland in a real session; the `x86_64-apple-darwin` build run on an Intel Mac or under Rosetta (MV-5), recorded as which.

From Phase 3 (/docs/docs/roadmap/phase-3-acceptance.md, section "Owner and hardware checks deferred to the end of Phase 5"): physical-hardware performance and hardware counters; the physical Windows console check of the 2026-12-10 P0 fix; keychain, DPAPI and Secret Service unlock flows on physical machines; execution of the `x86_64-apple-darwin` build on Intel hardware. Real-tool runs on macOS and Windows (MV-3) stay a Phase 3 CI item, not part of this package.

From P4H-014 (the owner, 2026-12-31): loss of power and sessions of a working day on physical machines (L1 and L2 in remaining-verification.md).

From Phases 4, 4H and 5: any check those packages mark as needing physical hardware or the owner; each package links here instead of waiting.

## Functional requirements

- Run the owner-run kit on each physical machine with the dev builds of the revision under test; collect results with `tools/native-frontend/owner_results.py`.
- Record each row's result with its exact conditions (machine, display, scale, refresh rate, renderer, cold or warm, physical).
- Fix what fails, or record it as a limitation with the owner's decision.
- Reassess popups and accessibility with the screen-reader evidence.

## Measurable acceptance criteria

- Every row listed above has a result from a physical machine, a fix, or an owner decision.
- Performance figures stay advisory (AGENTS.md); they are recorded, never a gate.

## Exclusions

- No VM or CI-runner evidence clears a row.
- No merge to main, tag, release, signing or publication.
