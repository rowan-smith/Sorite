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
| AW-003 | Subject contexts, view badges and structured progress | Done ([below](#aw-003)) |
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

## AW-003: Subject contexts, view badges and structured progress {#aw-003}

Date 2026-12-18. ADR 0080 decisions 4 to 6; [implementation notes](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md#implementation-notes-aw-003). Each mechanism has a non-AI consumer in the product.

### What changed

| Mechanism | Core | Window | Consumer |
|---|---|---|---|
| Subject contexts | `ide_core::subjects`: six kinds, resolvers that check the core's own state, at most 64 live opaque ids; `CommandMeta::subject`; `Ide::execute_command_on` and `subject_menu`; `NativeCall::subject`; six subject menu locations, refused in manifests | Tests row menu built from the core's `testContext` menu | `test.run`, `test.debug`, `test.runOneWithCoverage` |
| View badges | `ViewDescriptor::badge` (registered query, checked at registration), `request_view_badge`/`view_badge`, `badge_from_result` (≤ 256 bytes; info, warning, error; reserved levels refused) | `model::badges::Badges` (views on a bar only, refreshed by registry or `refresh_on`, one request a view at a time), toned badge on the activity bar entry with the level in its accessible name | Problems (`sorite.problem_counts`, not offered to models) |
| Step lists | `NotificationProgress::steps` (≤ 32, titles plain text ≤ 160 bytes), `Ide::notification_steps` (over the bound refused) | Steps drawn on the notification card, one a line, and read in its accessible name | Run configuration sessions of more than one step |

### Tests

| Requirement | Test |
|---|---|
| Forged, wrong-kind, missing and stale subjects refused; the menu and a real run on a resolved test | `ide-core/tests/test_explorer.rs::a_test_menu_runs_on_a_subject_the_core_resolved_and_refuses_forged_ones` |
| Every kind's resolver checks the core's state | `…::subjects_of_every_kind_exist_in_the_core_or_are_refused` |
| Subject id bound | `subjects::tests::ids_are_bounded_and_the_oldest_goes_first` |
| Subject menus refused in manifests | `ide-extensions manifest::tests::format_3_fields_are_refused_in_older_formats_and_checked` |
| Reserved badge levels and size refused | `ide-core/tests/presentation.rs::a_badge_answer_is_a_bounded_count_and_level_never_reserved_chrome` |
| Badge asked as the contributor; unregistered query refused; Problems has one | `…::a_view_badge_is_asked_as_its_contributor_and_problems_has_one` |
| Step list bounds, plain titles, states | `ide-core/tests/notifications.rs::a_progress_record_lists_at_most_thirty_two_plain_steps` |
| A session's plan as it runs and its outcome | `ide-core/tests/run_configs.rs::a_session_of_several_steps_shows_them_on_its_notification` |
| UI: card steps and the Problems badge in both themes; badge goes when fixed | `apps/desktop notifications_tests::a_plan_and_the_problems_badge_draw_in_both_themes` (kittest) |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all --check`; `cargo clippy --locked --workspace --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --no-fail-fast` | Recorded as all passed, but the push run (50340379335) failed `access` (3 tests) and `commands` (1 test). Correction in the P4-002 commit: the subject check now runs after the access check, so agents and extensions are refused for the same reason as before, and the access and command tables list the three test commands and the `sorite.problem_counts` query. Both targets pass locally after the fix |
| `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | 239 passed after the token fix (first run: `views_use_tokens_only` caught a colour literal, fixed) |
| `cargo test -p ide-workbench -p ide-ai -p ide-extensions` | All passed after updating the UI inventory (`ui_inventory` caught the three new commands) |
| `cargo clippy --locked --all-targets -- -D warnings` in `apps/desktop-web/session-host` | Clean (compile fix only; the WebView is frozen) |
| `python3 tools/docs/reference.py --check`; docs build | Success |
| Screenshots (`DOC_SHOTS=reference,guides/notifications/plan,problems-badge`, real cargo and rust-analyzer, both themes) | 4 pictures plus the command reference data |

### Platforms

| Platform | Evidence |
|---|---|
| Linux x86_64 (X11 via Xvfb) | Local VM, tests and screenshots above |
| Windows x64, macOS arm64 | CI push run (fast tier); no manual run |
| Wayland, physical machines | Not exercised; deferred to FINAL-000 (ADR 0098) |

### Performance

Nothing new runs while unused: badges are asked only for views on a bar and only after their invalidations (the Problems count walks the problems list once an answer); subjects are resolved only when a menu entry is chosen; steps are updated only when a session's state changes. Not measured separately; no numeric claim.

### Limits

- Only the test subject has a consumer; the other five kinds have resolvers and tests but no menu entries yet (their first commands come with later packages).
- The WebView workbench does not show subject menus (frozen).
- A finished session's card keeps its outcome and first failure, not the step list.
- Inventory listing for `test.run` and `test.debug` shares titles with `run.run` and `run.debug` in the command reference; the menus differ.

## AW-004: Sorite AI contributions and lazy activation {#aw-004}

Date 2026-12-18. ADR 0082; [agentic workbench spec](../architecture/platform/agentic-workbench.md) sections 7.1 and lazy activation.

### What changed

| Part | Change |
|---|---|
| Core | `ide_core::ai_workbench`: the Sessions view (`sorite.ai.sessions`, left), Agents view (`sorite.ai.agents`, right), conversation tab type (`sorite.ai.conversation`, built-in content, at most 32 a window, restored lazily), activity status item (`sorite.ai.activity`, opens Agents), settings section `sorite.ai` and the commands `sorite.ai.newConversation`, `sorite.ai.showSessions`, `sorite.ai.showAgents`. Registered with the ids `sorite.ai` keeps at EM-011, by `Ide::ai_workbench_sync` from every path that changes the AI switch (start, `set_ai_enabled`, the AI settings writer, the settings catalogue's generic writer); removed again when AI is turned off (`unregister_first_party_presentation`, new `PresentationRegistry::remove_first_party`). The safety indicator stays reserved core chrome |
| Lazy activation | `Ide::activate_ai_workbench(cause)`: refused while AI is off, once only, records its cause (command, view or conversation tab) and duration, marks the AI invalidation; forgotten when AI is turned off. AW-005 opens the conversation store here |
| Window | `model::views::contributed_views` admits first-party built-in views; the native window draws the two views with renderers chosen by id (`ai_workbench_ui.rs`) and carries out the three commands. Drawing a view or running a command activates; a layout that only remembers a view does not, because a hidden view is never drawn. Until AW-007 and AW-009 the views say what they will list and point to the AI window; **New Conversation** opens the AI window until the conversation tab (AW-008) |
| Docs | [AI guide](../guides/ai.md#sessions-and-agents-in-progress). No new settings, so the generated settings reference is unchanged |

The legacy `ai.*` built-in commands (chat, agent, inline) stay core commands until EM-011 packages `sorite.ai`; they are unchanged here.

### Tests

| Requirement | Test |
|---|---|
| AI off: presentation registry and command list identical to a build without AI configured | `ide-core/tests/ai_workbench.rs::with_ai_off_nothing_is_registered_and_the_registries_match_a_build_without_ai` |
| AI on registers every entry and only those; AI off restores the baseline; repeated syncs change nothing | `…::turning_ai_on_registers_the_contributions_and_turning_it_off_removes_them` |
| Start does not activate; first use activates once; refused and forgotten while off | `…::the_workbench_activates_on_first_use_only_and_never_with_ai_off` |
| Window: views offered only with AI on; registering does not activate; a command shows Sessions and activates; AI off closes it; nothing contacted | `apps/desktop ui_tests::the_ai_workbench_is_offered_only_with_ai_on_and_activates_on_first_use` (kittest) |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --no-fail-fast` | All passed, no failures |
| `cargo test -p ide-workbench` | 311 passed |
| `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | 241 passed, 8 ignored |
| `python3 tools/ci/selection.py check-tiers`; `python3 tools/ci/legacy_branding.py`; docs build | Success |

### Platforms

| Platform | Evidence |
|---|---|
| Linux x86_64 (X11 via Xvfb) | Local VM, tests above |
| Windows x64, macOS arm64 | CI push run (fast tier); no manual run |
| Wayland, physical machines | Not exercised; deferred to FINAL-000 (ADR 0098) |

### Performance

Activation is bookkeeping only until AW-005: 96 ns in the core test on the local VM (debug build, advisory, no gate). With AI off nothing is registered, and no thread, timer or file is created by this package; with AI on, registration is metadata only and nothing runs until first use.

### Limits

- A restored layout in which Sessions or Agents is visible activates the workbench when that view is first drawn, because it is then shown; only hidden restored views stay inert. Restoration tokens for conversation tabs come with P4-010 and AW-008.
- The views and the conversation tab have placeholder content until AW-007, AW-008 and AW-009.
- No screenshots yet: the views have no content worth a picture; AW-007 and AW-009 add them.
- The status item has no count yet (AW-006 supplies the bounded run set).
