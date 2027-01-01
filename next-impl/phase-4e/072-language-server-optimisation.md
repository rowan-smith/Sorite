# P4E-072 — Language servers: modes, provider choice and memory

**Task identifier:** P4E-072. **Phase:** Phase 4E — First-party extensions. **Priority:** P0. **Owner request:** 2027-01-01, in the acceptance of Phase 4H (/docs/docs/roadmap/phase-4h-validation.md#p4h-017-decided). Not an extension: it improves shared parts that language extensions use.

**Runs before the first extension that depends on a language server.** P4E-001 places it in the order.

**State, 2027-01-01:** requirements 1, 2, 5, 6 and the C# part of 8 on Linux are done ([ledger](/docs/docs/roadmap/phase-4e-validation.md#p4e-072)). **Left:** 7 (one server for related projects where toolchain and features agree), clangd started again after its first index, the setting for TypeScript's downloads of type packages (waits for the owner's answer), csharp-ls on Windows. To be finished before the first extension that depends on a language server; the editor tools at the start of the order do not.

## Objective

Give the person correct answers about their code with less memory and less waiting, by choosing for each ability the cheapest provider that is right, and by starting, trimming and ending servers deliberately.

## Owner requirements (2027-01-01)

Investigate:

- Economy, Adaptive and Full intelligence modes.
- Capability-specific provider selection.
- Cheap native intelligence before expensive semantic activation where correctness permits.
- Provider startup, memory consumption and idle lifecycle.
- Granular analyser feature suppression.
- Duplicate language-server work across related projects.
- Cross-target-framework correctness, particularly C#.
- Independent differential verification before promoting native intelligence over compiler-backed answers.

Limits set with it:

- Do not sacrifice semantic correctness to achieve lower memory consumption.
- Keep reduced cache priming (`experiments.servers_load_less`) experimental and off by default. Evaluate it as part of Economy mode.
- No separate IDE architecture for a language and no copies of shared subsystems.
- For active language services measure the **complete process tree**, not only Sorite's own process.

## Relevant architectural context

/docs/docs/architecture/adaptive-hybrid-intelligence.md (modes, routing, verification and promotion, analyser ownership); ADR 0108 (.NET), ADR 0061 (managed tools). The mode names and their approval rules stay as written there. Defaults change only with the owner's approval.

## Dependencies and prerequisites

P4E-001. Real servers and projects on Linux; Windows and macOS through the extended CI run.

## Existing implementation to inspect or reuse

Readiness and activation of providers, the provider registry and its arbitration, governance of process trees (P4H-010), the matched answers of native and provider (#p4h-017-matched), `tools/perf`, the differential fixtures of Phase 4, `experiments.servers_load_less`.

## Requirements

1. **Inventory and measurement.** For each supported server: what starts it, time to first right answer, peak and idle memory and processor time of its whole tree, and what each of its settings saves **one at a time**. Include rust-analyzer, clangd, Roslyn and csharp-ls, jdtls, typescript-language-server and pyright or its like, as far as they can be had.
2. **Modes.** Map measured settings to Economy, Adaptive and Full. A mode changes when work happens and what is kept, never what counts as right; where an ability is reduced, the interface says so. Propose defaults; do not change them.
3. **Choice for each ability.** Record which provider answers what, why, and what it costs to ask. Native answers keep their labels for approximate, partial and stale.
4. **Promotion.** A native answer replaces one backed by a compiler only after an independent comparison on shared fixtures and real projects, for each ability and language, with the cases it cannot answer named and passed on.
5. **Idle lifecycle.** When a server may sleep or end, what returning costs, and how the person sees it. Nothing unsaved or in progress is lost.
6. **Analyser features.** Switch off single features of a server that another provider answers better, so that no diagnostic or hint appears twice and none goes missing.
7. **Related projects.** Find duplicate servers and duplicate loads for roots that belong together, and share one where the server supports it.
8. **C# across target frameworks.** References, rename and diagnostics in a project with several targets: what each server misses, on which system, and what Sorite says about it. Include csharp-ls on Windows, and its start beside builds (#p4h-010-start).

## Exclusions

- No new server of Sorite's own, no fork of one, no bundled server, no automatic installation.
- No semantic backend inside an extension.

## Tests and acceptance

- Right answers in every mode: the same fixtures, compared with the compiler or server, with the modes in a random order.
- Starting, sleeping, ending and returning, with edits in between; cancelled requests; a server that hangs or dies.
- Workspaces with several languages.
- Before and after on the workloads of P4H-017, no regression without the owner's acceptance.
- A report of what each mode saves and costs, and questions to the owner on defaults.

## Documentation

Adaptive hybrid intelligence, the languages guide with real screenshots of what the person sees, settings reference, ledger `phase-4e-validation.md`.
