---
title: Agentic workbench validation
sidebar_label: Agentic workbench validation
---

# Agentic workbench validation

:::info[In progress]

Evidence for the [unified agentic workbench queue](./agentic-workbench.md) (`/next-impl/agentic-workbench/`, AW-001 to AW-014), which runs in Phase 4 beside the [agentic operation queue](./agentic-operation-validation.md). Performance figures are advisory and never a gate (AGENTS.md). AW-004 to AW-009 wait for the owner's acceptance at AG-006.

:::

## Status

| Package | Title | Status |
|---|---|---|
| AW-001 | Reconcile the baseline | Done ([below](#aw-001)) |
| AW-002 | Workspace tab type contract and contributed tabs | Done ([below](#aw-002)) |
| AW-003 | Subject contexts, view badges and structured progress | Next (Stage A, alongside AG Stage A) |
| AW-004 to AW-009 | Conversations, runs and views | Wait for AG-006 acceptance |
| AW-010 | Checkpoint A (STOP) | Before P4-033 |
| AW-011 to AW-014 | Integration, evaluation, performance, final checkpoint | After the P4-034 checkpoint and AG-019 |

## AW-001: Reconcile the baseline {#aw-001}

Read on `claude/project-thread-d20nhx` at `aa3c4b68` (AG-001) on 2026-12-18. The plan's audit ([section 2](./agentic-workbench.md#2-audit-of-the-current-implementation)) was written on 2026-12-12 against `2eb75cf` and the native frontend branch at `2c970ba`, with NF-020 still in progress. No production code changed.

### What the dependencies delivered

| Dependency | State | Evidence |
|---|---|---|
| NF-020 (native AI views) | Done: right-bar AI view with Chat and Agent tabs, bounds `MAX_TURNS` 200 and `MAX_ACTIVITY` 300 | `crates/ide-workbench/src/model/ai.rs`, `apps/desktop/src/ai_ui.rs` |
| NF-022 (registry-driven views) | Done, as an adapter: built-in views stay in the static `VIEWS` table; declarative views from the presentation registry are added per window through `views::set_contributed` and merged by `all_views()` | `crates/ide-workbench/src/model/views.rs` |
| Phase 3 036 (AI completion) | Done and accepted: model picker, credential store (ADR 0091), AI isolation (ADR 0092), 15 registry tools | [Agentic operation validation, AG-001](./agentic-operation-validation.md#ag-001) |
| P4-001 | Done | [Phase 4 validation](./phase-4-validation.md#p4-001) |
| AG Stage A | AG-001 done (`aa3c4b68`); AG-002 to AG-005 not started; **AG-006 not reached, so not accepted**. The AI debugger-control exclusion stands | [Agentic operation validation](./agentic-operation-validation.md#status) |

### Plan section 2, re-checked

| Area | Plan (2026-12-12) | Now | Difference |
|---|---|---|---|
| AI session | One `AiSession` per window: `Chat`, `Agent { run }`, shared `Runs` state machine | Same (`ai_session.rs`: `chat`, `inline`, `agent`, `workflows`, `agents`, runs) | None |
| History | One private file, only with `[ai] keep_history` (default off) | Same (`config.rs`, `keep_history: false`) | None |
| Agent | `AgentRun`: objective, `AgentLimits`, plan and task approvals, one in-flight tool call | Same (`ide-ai/src/agent.rs`) | None |
| Native AI view | NF-020 in progress | Done (above) | Finished |
| Agent authority | ADRs 0076 and 0077 in principle; exclusion in `caller_rule` | Same; AG-001 found the debugger's methods skip the access check entirely, so the exclusion holds because nothing exposes them to agents | Recorded in [AG-001](./agentic-operation-validation.md#ag-001-section-3); no AW change |
| Model providers | Provider kinds registered unconditionally; bundled extensions at EM-011 | Same | None |
| Views and docks | `ViewDescriptor` with `BuiltIn`, `Declarative`, `Isolated` refused | Same (`presentation.rs`) | None |
| Native view placement | Static `VIEWS` table until NF-022 reads the registry | Static table plus contributed declarative views (NF-022) | AW-002 amended |
| Editor-area tabs | `TabKey`: `Document`, `Artifact`, `Comparison`, `History` | Adds `Preview` (NF-021) and `Documentation` (Phase 3 034); `Groups<K>` unchanged | AW-002 amended |
| Restoration | Docks and options restored; editor groups and tabs not | Same: `WorkbenchLayout` holds docks, order, bar, options, zen | P4-010 still owns it |
| Commands | Core registry, six contexts, menus over command ids | Same | None |
| Manifests | `[[contributes.views]]` not accepted; `ui.customView` reserved | Same: `Contributes` has themes, languages, decorations, commands, settings, capabilities, adapters, keymaps, setting groups | None |
| Status bar | Reserved `sorite.status.trust`, `.sharing`, `.ai_approval`, `.attribution` | Same | None |
| Notifications and progress | `NotificationProgress { fraction, cancellable }`; no step lists or view badges | Same; a badge colour token exists (`tokens.rs`) but no view-badge mechanism | None (AW-003) |
| Proposals | One lifecycle, person approves | Same | None |
| Worktrees | Git provider lists worktrees; no provider-neutral isolated copy | Same | None (AW-012) |

Every remaining AW package names real types and dependencies; only AW-002 needed an amendment.

### Checks

| Command | Result |
|---|---|
| Docs build (`npm run build` in `docs/`) | Success, no broken links or anchors |

No code changed, so no crate tests were selected.

### Limits

- Read from the code; nothing was exercised. The baseline measurements (memory, threads, typing with AI off and on) are AG-001's and are not repeated here.

## AW-002: Workspace tab type contract and contributed tabs {#aw-002}

Date 2026-12-18. ADR 0080 decisions 1 to 3 and 7; [implementation notes](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md#implementation-notes-aw-002).

### What changed

| Area | Change |
|---|---|
| Core registry (`ide-core::presentation`) | `TabTypeDescriptor` as a fourth entry kind: same id namespace, reserved prefixes, origin rules and bounds as views; `TabInstances { Single, Many { max ≤ 32 } }`; instance keys plain text ≤ 128 bytes. `request_tab_info`/`tab_info` (describe: title, icon, dirty, close reason ≤ 4 KiB) and `request_tab_data`/`tab_data` (declarative pages), both run as the contributor |
| Extension host | Disabling an extension unregisters its tab types and views |
| AI tool schema (`ide-ai::tools`) | `TabInput { instance, page }` validated (≤ 128 bytes, no control characters, page 1 to 256) |
| Workbench model (`ide-workbench`) | `model::contributed_tabs` (open, resolve, poll, placeholders, close reason, restore records); `TabKey::Contributed`; reopen closed remembers files and contributed tabs in one list; declarative panels can be tab content |
| Native window (`apps/desktop`) | `contributed_tabs_ui`: tab labels, built-in renderer table by type id (empty), declarative rows, placeholders; close confirmation that says closing does not stop the work; Close Saved counts unsaved contributed tabs |

No shell code names a tab type; the existing six tab kinds are unchanged.

### Tests

| Requirement | Test |
|---|---|
| Registry: bounds, duplicates, reserved ids, origin, shared namespace | `ide-core/tests/presentation.rs::tab_types_are_validated_like_views_and_share_their_namespace` |
| Describe and content run as the contributor; extension without grant refused; oversize key refused | `…::a_tab_instance_is_described_by_its_service_as_its_contributor` |
| Unregister on deactivation | `…::disabling_an_extension_removes_its_tab_types_and_views` |
| Synthetic non-AI type through split, move, drag (reorder), pin, maximise (distraction-free layout), cycle, close, reopen closed, instance bound | `ide-workbench model::contributed_tabs::a_contributed_tab_type_goes_through_every_generic_tab_operation` |
| Placeholders for unresolved, refused and disabled | `…::unresolved_refused_and_disabled_tabs_draw_placeholders_with_reasons` |
| Keyboard operation and accessibility tree in the window | `apps/desktop contributed_tests::a_contributed_tab_is_named_driven_by_keys_and_closes_like_a_file_tab`, `…::a_contributed_tab_whose_type_is_gone_draws_a_placeholder_with_the_reason` (kittest) |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Clean |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | Clean |
| `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | 238 passed, 8 ignored (all NF tests pass) |
| `cargo test -p ide-workbench -p ide-ai` | All passed |
| `cargo test -p ide-core --features testing --test presentation --test extensions --test subsystems --test agent_sessions` | 13, 5, 5 and 17 passed |
| Docs build | Success |

### Platforms

| Platform | Evidence |
|---|---|
| Linux x86_64 (X11 via Xvfb) | Local VM, tests above |
| Windows x64, macOS arm64 | CI push run (fast tier); no manual run |
| Wayland, physical machines | Not exercised; deferred to FINAL-000 (ADR 0098) |

### Performance

Nothing runs while no contributed tab is open: the model polls only tabs with a pending request, and opening a tab asks only its own type's service. No new start-up work. Not measured separately; no numeric claim.

### Limits

- No first-party tab type exists yet, so the built-in renderer table is empty; the first ones (conversations in AW-004, the Regex Inspector) arrive later. The non-AI inspector validation the 2026-12-16 amendment asks for stays due before AW-010.
- Restoration is P4-010's: the restore record is `(type, instance key)`; there is no separate restore token (ADR 0080 implementation notes).
- Manifests cannot declare tab types until P4-035; `Isolated` content stays refused.
