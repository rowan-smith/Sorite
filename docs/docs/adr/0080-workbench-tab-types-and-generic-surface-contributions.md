# 0080: Workspace tab types and generic workbench surface contributions

- Status: **Accepted** by the owner on 2026-12-19 at the AW-010 checkpoint ([ledger](../roadmap/agentic-workbench-validation.md#aw-010)), including all previously approved decisions and security requirements. Before: accepted in principle (2026-12-12, decisions D1 to D11), proposed (2026-12-12). Decisions 1 to 3 implemented in AW-002 and 4 to 6 in AW-003 ([notes](#implementation-notes-aw-002), [notes](#implementation-notes-aw-003)).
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

## Implementation notes (AW-002) {#implementation-notes-aw-002}

Built 2026-12-18; evidence in the [agentic workbench validation ledger](../roadmap/agentic-workbench-validation.md#aw-002).

- **Descriptor.** `ide_core::presentation::TabTypeDescriptor` (`id`, `title`, `icon`, `content`, `instances`, `describe`, `restore`, `confirm_close`, `origin`) is a fourth presentation entry kind. It shares the views' id namespace, reserved prefixes, origin rules and size bounds, and is counted in the registry's heap bytes. `singleton` became `instances: Single | Many { max }` (at most 32 open instances a type); `restore` is a boolean (`Lazy` when true, `Never` when false).
- **Instance key.** Opaque plain text of at most 128 bytes with no control characters (`MAX_TAB_TOKEN`), checked by the core, by the workbench model and by the AI tool schema. There is no separate restore token: the restore record is `(type, instance key)`, so the instance key is the only thing P4-010 stores. A service that needs more state keeps it itself, keyed by the instance.
- **Describe query.** `describe` names a registered capability called **as the contributor** with `{ instance }`; it answers title, icon, dirty and an optional close reason (at most 4 KiB). An extension without a grant gets the core's "holds no grant" reason, drawn in the tab's placeholder. Content comes from the same capability with `{ instance, page }` and the declarative view rules.
- **Content.** `BuiltIn` renderers are chosen by type id in `apps/desktop` (`contributed_tabs_ui::BUILT_IN`, empty until a first-party type arrives). `Declarative` is accepted through the registry API, as for views; manifests expose neither until P4-035. `Isolated` stays refused.
- **Workbench.** `TabKey::Contributed(ContributedTab)` is the seventh tab kind; every generic operation (split, move, drag, pin, maximise, cycle, close, reopen closed) goes through `Groups<TabKey>` with no per-type shell code. Closing never cancels work: the dialog for `confirm_close` says so. Reopen closed remembers files and contributed tabs in one list.
- **Unregistering.** Disabling an extension removes its tab types and views (`extension_host`); open tabs of the type turn into placeholders saying the type is gone and stay inert.

## Implementation notes (AW-003) {#implementation-notes-aw-003}

Built 2026-12-18; evidence in the [agentic workbench validation ledger](../roadmap/agentic-workbench-validation.md#aw-003).

- **Subjects** (`ide_core::subjects`). Six kinds, each with its menu location (`symbolContext`, `diagnosticContext`, `testContext`, `changeContext`, `stackFrameContext`, `referenceContext`). The frontend names what the person pointed at with what it can see (`subject_test(project, id)`, `subject_diagnostic(path, line, column, message)`, `subject_change(root, path)`, `subject_stack_frame(session, frame)`, `subject_symbol(document, offset)`, `subject_reference(path, line, column)`); the core checks it exists in its own state and returns an opaque `SubjectId`. At most 64 live ids; the oldest goes first. A command declares the kind it takes (`CommandMeta::subject`) and runs only through `Ide::execute_command_on(id, subject)`, which checks the id is live, of that kind, and still there, then takes the one dispatch path with the subject on `NativeCall`. Without a subject, or on another kind, it is refused. A symbol subject is tied to the document revision.
- **Consumer.** The Tests tool window's row menu lists the `testContext` commands (`test.run`, `test.debug`, `test.runOneWithCoverage`) from the core's registry, with availability; they are not in the palette.
- **Manifests.** Subject menus are refused in extension manifests until P4-035 lets a manifest say which subject a command takes.
- **Badges.** `ViewDescriptor::badge` names a registered query answering `{count, level}`, asked as the contributor; levels are `info`, `warning`, `error`, and `approval`, `trust`, `sharing` and `attribution` are refused as reserved. A count of zero draws nothing; answers over 256 bytes are refused. The window asks only for views on an activity bar, and again after the registry changes or the view's `refresh_on` invalidations; one request a view at a time; never polled. Consumer: the Problems view (`sorite.problem_counts`, a query not offered to models, refreshed on `diagnostics`).
- **Steps.** `NotificationProgress::steps` (at most 32, titles plain text of at most 160 bytes) through `Ide::notification_steps`; more than 32 is refused. The notification centre draws them and reads them in the card's accessible name. Consumer: a run configuration session of more than one step (steps before each component, then the component) shows its plan; a finished session keeps its outcome and first failure in the text.
