# 0080: Workspace tab types and generic workbench surface contributions

- Status: **Accepted in principle** by the owner on 2026-12-12 (plan approved as recommended, decisions D1 to D11); formal acceptance at AW-010. Before: Proposed (2026-12-12). Nothing is implemented.
- Date: 2026-12-12
- Builds on [0044](./0044-native-workbench-and-editor.md) (native workbench), [0051](./0051-contribution-registries.md) (contribution registries), [0052](./0052-core-invalidation-events.md) (invalidations), [0055](./0055-extension-platform.md) (extension platform), [0071](./0071-first-party-functionality-as-bundled-extensions.md) and [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md); specification: [Unified agentic workbench, section 6](../architecture/platform/agentic-workbench.md#6-shared-contribution-mechanisms-adr-0080); plan: [Agentic workbench plan](../roadmap/agentic-workbench.md)

## Context

The owner asked for conversations as first-class workspace tabs, a Sessions tool window and an Agents tool window, and explicitly forbade AI-specific docking, tab or layout infrastructure. The presentation registry (PF-010) already describes views for the left, right and bottom docks, status items and settings sections, and NF-022 moves the native shell onto it. Four things are missing for any extension, not only AI:

- the native workbench's `TabKey` is a closed enum (`Document`, `Artifact`, `Comparison`, `History`), so a new kind of editor-area tab needs code in the shell;
- open editor groups and tabs are not restored (P4-010 owns session restore, with no notion of non-file tabs);
- command contexts cover files, folders, editors and selections, not symbols, diagnostics, tests, changes or stack frames;
- there is no view badge and no structured (step) progress.

Database consoles, HTTP requests, Services logs and profiler captures will need the same things.

## Decision

1. **Tab type descriptors** join the presentation registry: `id`, `title`, `icon`, `content` (`BuiltIn` now, `Declarative` with P4-035; `Isolated` stays refused), `instance` key rules (opaque, at most 128 bytes, validated by the owning service), `restore` (`Lazy` or `Never`), `singleton`, `confirm_close` (reason from the service), `origin`. They register and unregister with their extension's activation (EM-008).
2. **Instances belong to services, not tabs.** The workbench holds `TabKey::Contributed { type, instance }`; title, icon and dirty state come from the owning service through a registered capability query. Split, move, pin, maximise, drag and reopen-closed are generic over `TabKey`. **Closing a tab never cancels work.**
3. **Restoration is lazy.** Workspace state (P4-010) stores contributed tabs as `(type, instance, restore token ≤ 512 bytes)`. Start-up creates placeholders only; the owning service resolves a placeholder when it is first shown. A placeholder of a disabled extension says so and stays inert.
4. **Subject contexts for commands.** Command contexts gain typed subjects (`Symbol`, `Diagnostic`, `Test`, `Change`, `StackFrame`, `Reference`) carrying a core-resolved subject id, and named menu locations, so context actions can be contributed for non-file entities. Subjects are resolved by the core; request data never names a subject the caller could not see.
5. **View badges.** A view may declare a badge source: a registered capability query returning `{ count, level }`, refreshed on invalidation, never polled. Badge levels cannot reproduce reserved trust or approval chrome.
6. **Structured progress.** The progress record of the notification service gains an optional bounded step list (at most 32 steps; pending, running, done, failed, skipped) for tasks, builds, indexing and agents alike.
7. **Existing tab kinds may migrate** to contributed types when their package is next touched; migration is not required by this ADR.

## Alternatives considered

- **AI-specific tab and dock code in the shell.** Fastest for AI; forbidden by the brief and duplicated by every later extension.
- **Model a conversation as a document** (a virtual file). Reuses document tabs, but conversations are not text buffers, would enter save, search, history and file-watch paths, and would blur ownership.
- **Extension-drawn surfaces (isolated views).** Needs an enforceable boundary that does not exist (ADR 0055); stays refused.
- **Eager restoration.** Simple; turns start-up into activation of every extension whose tab was open, contrary to ADR 0072 decision 4.

## Consequences

- One new descriptor kind, one `TabKey` variant, a restore token in workspace state, six subject contexts, a badge query and a step list. Each needs bounds, sanitising and tests like the existing presentation entries.
- A synthetic, non-AI tab type and badge are used in tests to prove the mechanisms are generic.
- P4-010 restores contributed tabs; NF-022 and P4-035 expose the descriptors to manifests when their packages arrive.

## Validation

AW-002 and AW-003: registry tests (bounds, duplicates, reserved ids, origin attribution, unregister on deactivation); workbench model tests for split, move, pin, maximise, close and restore of a synthetic tab type without a window; restoration tests proving no activation before a placeholder is shown; subject context tests proving forged subject ids are refused.

## Owner decision (2026-12-12)

Accepted in principle with the [agentic workbench plan](../roadmap/agentic-workbench.md#owner-decision-2026-12-12), approved as recommended (decisions D1 to D11). Formal acceptance at the AW-010 checkpoint.
