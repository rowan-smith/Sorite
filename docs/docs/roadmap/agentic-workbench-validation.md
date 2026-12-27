---
title: Agentic workbench validation
sidebar_label: Agentic workbench validation
---

# Agentic workbench validation

:::info[Accepted 2026-12-26]

Evidence for the [unified agentic workbench queue](./agentic-workbench.md) (`/next-impl/agentic-workbench/`, AW-001 to AW-014), which runs in Phase 4 beside the [agentic operation queue](./agentic-operation-validation.md). Performance figures are advisory and never a gate (AGENTS.md). AW-004 to AW-009 followed the owner's acceptance of ADRs 0076 and 0077 (2026-12-18). The owner accepted AW-010 and ADRs 0080 to 0082 on 2026-12-19. The whole queue is traced in [AW-014](#aw-014); older sections say what was true when they were written.

:::

## Status

| Package | Title | Status |
|---|---|---|
| AW-001 | Reconcile the baseline | Done ([below](#aw-001)) |
| AW-002 | Workspace tab type contract and contributed tabs | Done ([below](#aw-002)) |
| AW-003 | Subject contexts, view badges and structured progress | Done ([below](#aw-003)) |
| AW-004 to AW-009 | Conversations, runs and views | Done ([AW-004](#aw-004) to [AW-009](#aw-009)) |
| AW-010 | Checkpoint A (STOP) | Accepted by the owner 2026-12-19 ([below](#aw-010)) |
| AW-011 | Engineering integration and provenance | Done ([below](#aw-011)) |
| AW-012 | Concurrency, conflicts, worktree evaluation | Done; owner decision 2026-12-24 ([below](#aw-012-owner)) |
| AW-013 | Performance and resources | Done ([below](#aw-013)) |
| AW-014 | Final checkpoint (STOP) | Accepted by the owner 2026-12-26 ([below](#aw-014-owner)) |
| AW-015 | Chosen instructions, skills and one agent definition in agent runs | Done; [on in product builds](#aw-015-activation) since the owner's decision of 2026-12-27 |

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
| Docs | [AI guide](../guides/ai.md#sessions-and-agents). No new settings, so the generated settings reference is unchanged |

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

## AW-005: Conversation store {#aw-005}

Date 2026-12-18. ADR 0081 decisions 1 to 3 and 8; [implementation notes](../adr/0081-conversations-agent-runs-and-execution-authority.md#implementation-notes-aw-005); [conversation store](../architecture/ai.md#conversation-store).

### What changed

| Part | Change |
|---|---|
| Subsystem | `ide_core::conversation_store::ConversationStore` (ADR 0054; `Option` on `Ide`, in the subsystem list and the lifecycle loop): per-conversation `meta.json` and append-only turn chunks in `<config>/conversations/<id>/`, owner-only on Unix; paged reads through a bounded LRU chunk cache; create, append, rename, archive, reopen, delete, search (titles; text on request, budgeted), export (Markdown, JSON, redacted); per-conversation model; association metadata; archive retention (90 days); idempotent move of `ai-history.json` |
| AI host API | `Ide::conversation_*` in `ai_workbench.rs`: refused until the workbench is active; the store opens on activation, reopens when `keep_history` changes and closes (files kept) when AI is off. Models are checked against the AI settings; sharing grants stay bound to the destination and are asked again by the next request |
| Contracts | `Invalidation::Conversations`, vocabulary 1.20 |
| Settings | `[ai] keep_history` defaults to on (owner decision D5); off keeps conversations in memory |
| Reviewed writers | `conversation_store.rs disk` added to `tests/fixtures/writers.txt` with the reason |
| Docs | [AI guide](../guides/ai.md#conversation-history-and-privacy), [AI architecture](../architecture/ai.md#conversation-store), ADR 0081 notes |

### Tests (assessment W4 to W7)

| Requirement | Test (`ide-core/tests/conversations.rs` unless named) |
|---|---|
| No store, folder or API while AI is off or unused; closed with files kept when AI goes off (W4) | `nothing_exists_while_ai_is_off_or_unused` |
| Create on first send, append, paged reads, restart, rename, archive, reopen, delete | `conversations_are_created_appended_paged_renamed_archived_and_deleted` |
| Redaction (turns and titles) on disk, turn bound, model choice checked, three exports, no authority fields (W5) | `turns_are_redacted_bounded_and_secrets_never_reach_disk_or_exports` |
| Owner-only folders and files on Unix (W5) | `the_store_is_owner_only_on_unix` |
| Title and text search, workspace filter | `search_finds_titles_and_text_of_this_workspace` |
| Another workspace's conversation is history only; association recorded (W7) | `a_conversation_of_another_workspace_is_history_only` |
| Legacy history moved once, old file kept | `the_legacy_history_moves_in_once` |
| Retention: archived after 90 days only | `archived_conversations_go_after_ninety_days_and_others_stay` |
| Damaged, oversized and planted entries isolated (W6) | `damaged_files_affect_only_their_conversation` |
| A failed write (read-only folder, standing in for a full disk) changes nothing (W6) | `a_failed_write_leaves_the_conversation_as_it_was` (since AW-013: `a_message_that_cannot_be_saved_is_kept_reported_and_saved_later`) |
| `keep_history = false`: memory only | `keep_history_off_keeps_conversations_in_memory_only` |
| 10,000-turn conversation: memory set by the visible window | `a_ten_thousand_turn_conversation_opens_with_bounded_memory` |
| Ids, cache bounds, title and turn cleaning, chunk parsing | `conversation_store::tests` (4 unit tests) |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings` | Clean (after two lint fixes) |
| `cargo test -p ide-core --features testing --no-fail-fast` | All passed after one fix: the first run failed `proposals::writers_are_enumerated_and_agents_only_propose` (the new writer was not yet reviewed and listed) |
| `cargo test -p ide-contracts`; `cargo test -p ide-workbench -p ide-ai` | Passed (311 workbench) |
| `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | 241 passed, 8 ignored |
| `cargo check --locked` in `apps/desktop-web/session-host` | Clean |
| `python3 tools/ci/selection.py check-tiers`; legacy branding; docs build | Success |

### Platforms

| Platform | Evidence |
|---|---|
| Linux x86_64 | Local VM, tests above (Unix permission tests included) |
| Windows x64, macOS arm64 | CI push run (fast tier); Windows uses the profile folder's access list, no owner-only test there |
| Physical machines | Not exercised; deferred to FINAL-000 (ADR 0098) |

### Performance

Local VM, debug build, advisory: opening the store and reading the last 50 turns of a 10,000-turn conversation took 0.58 ms with 62 KB cached, against 0.63 ms and 74 KB for a 300-turn one (spec target: under 200 ms, memory independent of length). Each append rewrites the open chunk (at most 512 KiB) and the record; 10,300 appends took about 13 s in the debug test. Nothing runs while the store is closed or idle.

### Limits

- Writes and text search run on the owner thread, bounded as above; AW-013 measured them and moved both off it ([AW-013](#aw-013)).
- Windows relies on the inherited access list of the per-user configuration folder (as `ai-history.json` did); no Windows ACL is set.
- The assistant's existing chat still uses `ai-history.json` until the conversation tab replaces it (AW-008); its history is moved in only once.
- Switching `keep_history` off while the store is open hides stored conversations until it is switched on again (their files stay).
- Shown in no view yet: the Sessions window (AW-007) and conversation tab (AW-008) use this API.

## AW-006: Bounded run set and lifecycle ownership {#aw-006}

Date 2026-12-18. ADR 0081 decisions 4 to 7; [implementation notes](../adr/0081-conversations-agent-runs-and-execution-authority.md#implementation-notes-aw-006).

### What changed

| Part | Change |
|---|---|
| AI host | `ai_session::agent_runs` (new file `ai_agent_runs.rs`): `AgentRuns` replaces the single `agent` field: slots keyed by `RunId` with conversation, workspace, folders and epochs, writer flag; focus; limits (`AgentRunLimits`, D6 defaults, hard bounds); bounded list of ended runs; every live run is polled, ticked and given deadlines; `agent_start_run`, `agent_end`, `agent_focus`, `agent_stale`, `agent_runs`, `agent_slot` |
| Tools | `AgentTools::set_read_only`: a read-only run's tool calls are refused for every class but queries and events |
| Conversations | `Ide::conversation_run` (resume as a new run with a bounded excerpt marked as granting nothing; prompt and association recorded); run summaries written on end, interrupted runs written at shutdown and when AI is turned off |
| Frontends | The assistant (native, WebView host, workbench model) reads `ai.agent()` (the focused run) instead of the removed field; behaviour unchanged: a new assistant run still replaces the one it shows |
| Docs | ADR 0081 notes; [agentic operation spec](../architecture/platform/agentic-operation.md#44-budgets) cross-reference |

### Tests

| Requirement | Test (`ide-core/tests/agent_runs.rs` unless named) |
|---|---|
| Limits per workspace and in total; ended runs stay listed; clamping to hard bounds | `live_runs_are_bounded_per_workspace_and_in_total` |
| One writer per folder, refusal names the run, read-only beside it, take over | `one_run_per_folder_may_change_it_and_the_person_can_take_over` |
| Writers in different folders | `writers_in_different_folders_do_not_conflict` |
| Read-only runs: every non-query tool refused, every query admitted past the check | `a_read_only_run_may_look_but_not_change_anything` |
| Resume without authority (W1): history excerpt in the request, summary turn, new run, no agent session | `a_conversation_run_gets_a_summary_and_resuming_starts_a_new_run_without_authority` |
| Shutdown and AI off write interrupted summaries; records end | `live_runs_are_recorded_as_interrupted_at_shutdown_and_when_ai_is_turned_off` |
| Revision vector and stale state | `a_run_records_its_folders_and_goes_stale_when_one_changes` |
| Views never stop a run (W9) | `apps/desktop ui_tests::hiding_the_ai_views_never_stops_an_agent_run` (kittest) |
| Agentic operation assessment tests 1 to 18 | The existing suites (`agent_access`, `agent_sessions`, `agent_debug`, `agent_observe`, `agent_evidence`, `agent_cleanup`) pass unchanged; aggregate limits across concurrent agent sessions are `agent_sessions` tests. They drive agent sessions directly, not through two model runs |
| Stale proposals (W10) | Unchanged proposal checks: `ide-core/tests/proposals.rs` (base revisions and versions at submission and approval) |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --no-fail-fast` | All passed |
| `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | 242 passed, 8 ignored |
| `cargo test -p ide-workbench -p ide-ai` | Passed |
| `apps/desktop-web/session-host`: `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` | Clean, passed |
| `apps/desktop-web/src-tauri` | Not built locally (frozen WebView shell; its tests read the session host's snapshot, which did not change); CI builds it |
| check-tiers, legacy branding, docs build | Success |

### Platforms

| Platform | Evidence |
|---|---|
| Linux x86_64 | Local VM, tests above |
| Windows x64, macOS arm64 | CI push run (fast tier) |
| Physical machines | Not exercised; deferred to FINAL-000 (ADR 0098) |

### Performance

Not measured here. Each poll walks the live runs (at most 8) and ticks each; a tick that changes nothing visible is not news. Owner-thread time per agent call with two runs (B-2) is measured in AW-013.

### Limits

- Delegated child runs do not exist yet; the one-child bound applies when they do.
- The assistant shows one run at a time (the focused one); the Agents window (AW-009) lists and switches between them.
- `agent_revoke` withdraws the agent permission for every run (the permission is per operation, not per run).
- The staleness check covers folder epochs (closed, reopened, trust changed); file-level staleness of a proposal is the existing proposal check at review.

## AW-007: Sessions tool window {#aw-007}

Date 2026-12-18. Spec 5.1; ADR 0080 (views), ADR 0081 (conversations).

### What changed

| Part | Change |
|---|---|
| Read model | `ide-workbench` `model::sessions`: rows (title, indicator from the newest linked agent run, last activity, message count, branch or worktree), filters (title or text search, all workspaces, archived), reads only while shown and stale (marked by the `conversations` and `ai` invalidations), at most 2 000 rows, partial-search and damaged-store notes |
| Core | `Ide::conversation_workspace`; `Ide::conversation_export_to` writes an export to a new file the person picked (never replaces one; in `conversation_store.rs`, a registered writer) |
| Native | `ai_workbench_ui.rs`: toolbar (New Conversation, search, three filters), virtualised rows with an accessible name "title, state", painted state dot, Needs approval label; menu (Open, Rename, Archive or Reopen, Export as Markdown, JSON or redacted Markdown, Delete…) by pointer, Shift+F10 or the menu key; Enter opens, Delete asks; inline rename; delete confirmation dialog; read-only conversation tab (`sorite.ai.conversation`, last 50 turns) until AW-008 |
| Docs | [AI guide, The Sessions window](../guides/ai.md#the-sessions-window) with screenshots in both themes (`guides/ai/sessions`, scene `ai_sessions`) |

### Tests

| Requirement | Test (`apps/desktop ui_tests` unless named) |
|---|---|
| List from the store, search titles then text, open without a run or request, rename, archive, reopen, export, delete after confirmation, no reads while hidden | `the_sessions_window_lists_and_manages_conversations` |
| Keyboard only: Enter opens, Shift+F10 menu, inline rename with Enter, Delete asks | `the_sessions_window_works_from_the_keyboard` (found and fixed: Enter never committed a rename) |
| 1 000 conversations: all listed, only visible rows drawn, search narrows, nothing sent | `the_sessions_window_handles_a_thousand_conversations` |
| AI off: no window; first use activates | `the_ai_workbench_is_offered_only_with_ai_on_and_activates_on_first_use` (empty-state text updated) |
| Views reach files only through the core | `views_reach_files_only_through_the_core` (caught the first draft's direct file write) |
| Indicator and detail | `ide-workbench` `model::sessions` unit tests |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings` | Clean |
| `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | See the commit's push run; all passed locally |
| `cargo test -p ide-workbench -p ide-ai` | Passed |
| `cargo test -p ide-core --features testing --test proposals --test conversations --test subsystems` | Passed (writers list, store, subsystem rules) |
| `DOC_SHOTS=guides/ai/sessions xvfb-run -a cargo test -p sorite-desktop --bin sorite docs_screenshots -- --ignored --test-threads=1` | 2 pictures |
| check-tiers, legacy branding, docs build | Success |

### Platforms

| Platform | Evidence |
|---|---|
| Linux x86_64 | Local VM (X11 under Xvfb), tests and screenshots above |
| Windows x64, macOS arm64 | CI push run (fast tier) |
| Physical machines, screen readers | Not exercised; deferred to FINAL-000 (ADR 0098). The accessibility tree is checked by the kittest queries above |

### Performance

Not measured here. Hidden: no reads. Shown: one store read per `conversations` or `ai` invalidation, rows bounded to 2 000, drawing bounded to the visible rows. Owner-thread cost is measured with AW-013.

### Limits

- The view badge (ADR 0080 badge query, approvals waiting) is computed (`needing_approval`) but not yet shown on the tool window button; AW-009 adds it with the Agents window.
- **New Conversation** opens the AI window until AW-008 creates the conversation tab flow; the conversation tab is read-only until then.
- F2 is the editor's Rename Symbol everywhere, so rename is in the menu (Shift+F10) rather than on F2.
- Export goes through the platform save dialog, which the tests bypass (they call the export path directly).

## AW-008: Conversation tab {#aw-008}

Date 2026-12-18. Spec 5.2; ADR 0080 (tab type), ADR 0081 ([implementation notes](../adr/0081-conversations-agent-runs-and-execution-authority.md#implementation-notes-aw-008)); assessment W2, W3, W14.

### What changed

| Part | Change |
|---|---|
| AI library | `AiRegistry::route_to`, `AiService::prepare_request_to`, `AgentRun::start_to`/`cost_known_to`: a run may use a chosen configured model for all its requests, checked again at plan approval |
| Core | `AgentStart.model`; `StartRefusal::History`; `agent_destination`, `agent_cost_known_to`; `Ide::conversation_run` uses the conversation's model and asks before history leaves; `Ide::conversation_allow_history`; `Ide::conversation_new_run` |
| Read model | `ide-workbench` `model::conversation`: per-tab state (at most 32), turns paged from the store (64 at a time, at most 512 kept), transcript of stored turns plus the working run's plan and activity, links from the core only, newest linked run, composer with `@path` references checked by the core |
| Native | Conversation tab renderer (`ai_workbench_ui.rs`): header with model picker, run state with **Waiting for your approval** and buttons that focus the run and open the existing first-party dialogs, transcript laid out by the editor view in the pane's surface (wrapped, selectable, Ctrl+click on core links), **Show earlier messages**, composer (reference, message, may propose changes, unknown-cost consent, Send or Ctrl+Enter); new-conversation draft tab (`new`); strip title marks a working run; closing drops only view state; history consent dialog (**Send History**) |
| Docs | [AI guide, conversation tabs](../guides/ai.md#conversation-tabs) with screenshots in both themes (`guides/ai/conversation`); [limitations](./limitations.md#extensions-profiles-ai) |

### Tests

| Requirement | Test |
|---|---|
| W14: history leaves only to an agreed destination; stale agreement refused; a new model asks again and its requests go to it; unknown model refused; AI off forgets agreements | `ide-core/tests/agent_runs.rs` `history_goes_only_where_the_person_agreed_and_a_new_model_asks_again` |
| New conversation from its first send; refused start keeps nothing | `…::a_new_conversation_starts_with_its_first_run_or_not_at_all` |
| Draft tab, cost consent, first send creates conversation and run, typing while the provider is slow, plan as text with status and button opening the first-party dialog, closing the tab leaves the run live | `apps/desktop ui_tests::a_conversation_tab_starts_a_run_and_closing_it_stops_nothing` |
| W2 and W3: imitated controls render as text, no control with those names; `..`, absolute, secret and unknown paths are not links; a known file is and opens | `…::model_text_in_a_conversation_is_never_a_control_or_an_unchecked_link` |
| 20 open tabs send nothing; paging 150 messages (64, then 128); W14 dialog from the keyboard (Ctrl+Enter), Cancel sends nothing, Send History sends the excerpt | `…::conversation_tabs_page_history_and_ask_before_it_leaves` |
| Sessions open into the tab (text in the transcript) | `…::the_sessions_window_lists_and_manages_conversations` |
| Composer bounds, strip title | `ide-workbench` `model::conversation` unit tests |
| Existing resume and interruption tests, now through the consent | `agent_runs` (all 9 pass) |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --no-fail-fast` | All passed |
| `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | 248 passed, 8 ignored |
| `cargo test -p ide-workbench -p ide-ai` | Passed |
| `apps/desktop-web/session-host`: `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` | Clean, passed |
| `DOC_SHOTS=guides/ai/conversation … docs_screenshots -- --ignored` | 2 pictures |
| check-tiers, legacy branding, docs build | Success |

### Platforms

| Platform | Evidence |
|---|---|
| Linux x86_64 | Local VM (X11 under Xvfb), tests and screenshots above |
| Windows x64, macOS arm64 | CI push run (fast tier) |
| Physical machines, screen readers | Not exercised; deferred to FINAL-000 (ADR 0098) |

### Performance

Not measured here. A tab reads the store only when drawn after a `conversations` or `ai` invalidation, and only the turns added since; the transcript is rebuilt then, at most once a frame, and laid out lazily by the editor view (only visible lines). While a run works, each poll that changes it marks `ai`, so a shown tab rebuilds its transcript (bounded by 512 turns and the run's 300 activity entries). Owner-thread cost is measured with AW-013.

### Limits and carried items

- Restoring conversation tabs with the layout, and its acceptance ("20 restored tabs make no network calls"), are carried to P4-010 (noted in its task file), which restores editor tabs; the drawing side is tested here with 20 open tabs.
- Streaming is per agent step, not per token: agent runs report plan and activity when a step completes. Plain chat in a conversation tab, and references to symbols, diagnostics, tests, changes and the selection, are not done (limitations page).
- The prompt is a multiline text field as in NF-020's chat, not the editor view in single-document mode.
- Structured progress records (ADR 0080) are shown as the run's progress line; the generic record renderer comes with the Agents window (AW-009).

## AW-009: Agents window and NF-020 disposition {#aw-009}

Date 2026-12-18. Spec 5.3, 5.4 (decision D3); ADR 0080, ADR 0081 ([implementation notes](../adr/0081-conversations-agent-runs-and-execution-authority.md#implementation-notes-aw-009)).

### What changed

| Part | Change |
|---|---|
| Core | `Chat.conversation`; `Ide::chat_bind`, `chat_conversation`, `chat_send`: the chat answers in a conversation (questions, answers and review notes are turns; its history is the conversation's latest pairs) |
| Read models | `ide-workbench` `model::agents` (runs and, in test builds, agent sessions; filter all in workspace or this conversation; at most 50 rows; waiting count for the badge); `model::conversation` Chat mode and the chat's streaming answer in the transcript; `views::migrate_retired_views` and `RETIRED_AI_VIEW` |
| Native | Agents window (run cards: objective, state, conversation link, current step, progress against limits, roots and write mode, files, "CPU and memory: unavailable", the approval buttons, **Stop run N**, **Revoke permission**; session controls Interrupt, Resume, Take Over, End Session where sessions exist); Agents and Sessions badges count runs waiting for approval; conversation tabs gain **Mode: Agent / Chat**, Chat mode reusing NF-020's chat controls; **AI > Chat** opens the chat's conversation or a new one, or a setup dialog while AI is off or not set up; **AI > Toggle Agent** shows the Agents window; contextual AI commands start a new conversation and open it (edit proposals stay in the editor); attachments come from the editor last used |
| Retired | The native `ai` view (window, header tabs, agent start and agent pane, its two presenter slots). Stored layouts naming `ai` (shown view, dock, order, bar choice) now name `sorite.ai.agents`; the native default right view is Notifications. The WebView keeps its AI view |
| Docs | [AI guide](../guides/ai.md#chat) (Chat, Agents window, setup dialog) with screenshots `guides/ai/{chat,agents}` (both themes) and `guides/ai/no-provider` (dark); [limitations](./limitations.md#extensions-profiles-ai); [native frontend ledger](./native-frontend-validation.md#nf-020-ai-views); specification 5.4 implementation note; UI inventory |

### NF-020 parity

| NF-020 line | Now |
|---|---|
| Chat with attachments, exact preview, Send, Cancel, Retry, links to real files only | Conversation tab, Chat mode (`chat_previews_exactly_streams_cancels_retries_and_links_only_real_files`) |
| Clear | **New Chat** (the old conversation is kept) |
| Ask or propose edits; review dialog | Unchanged (`ai_edit_proposals_are_reviewed_partially_or_fully_and_undone_together`) |
| Setup and AI off messages, Turn AI On | Setup dialog (`without_a_provider_the_chat_explains_setup_and_editing_still_works`) |
| Slow or lost provider, status, typing unaffected | `the_ai_window_shows_a_slow_or_lost_provider_and_never_blocks_typing` |
| Keyboard, names, idle while unused | `the_ai_window_is_named_works_from_the_keyboard_and_idles_while_hidden` (modes are tabs) |
| Inline allow/stop, debugger sharing stop, Turn AI Off | Chat controls in the tab; debugger test unchanged |
| Agent: plan approval, task, proposal review, stop, revoke | Conversation tab (Agent mode) and Agents window (`the_agent_plans_reads_proposes_for_review_and_stops_on_request`, `the_agents_window_lists_runs_and_controls_them`) |
| Scenes | `ai-{dark,light}-{chat,preview}.scene` now the conversation tab; new `agents-{dark,light}.scene` |

### Tests

| Requirement | Test |
|---|---|
| Chat answers in a conversation; first question makes it; history sent from it; new chat has none; binding back loads it; refused while an answer is written | `ide-core/tests/agent_runs.rs` `a_chat_in_a_conversation_keeps_its_turns_there_and_resumes_from_them` |
| Layout migration (shown view, dock, bar, order; existing Agents placement wins; view gone) | `ide-workbench` `views::tests::a_stored_ai_view_becomes_the_agents_window` |
| Agents window lists, filters, controls runs; badge; keyboard | `apps/desktop ui_tests::the_agents_window_lists_runs_and_controls_them` |
| W9: hiding the windows never stops a run | `…::hiding_the_ai_views_never_stops_an_agent_run` |
| Scenes in both themes | `shell::the_agents_scene_in_both_themes`, `shell::the_ai_scenes_in_both_themes`; other shell scenes regenerated (the AI tab left the right bar) |

### Checks

| Command | Result |
|---|---|
| `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo clippy -p ide-core --features testing --all-targets -- -D warnings` | Clean |
| `cargo test -p ide-core --features testing --no-fail-fast` | 908 passed |
| `xvfb-run -a cargo test -p sorite-desktop --bin sorite` | 250 passed, 8 ignored |
| `cargo test -p ide-workbench -p ide-ai` | Passed (UI inventory regenerated) |
| `apps/desktop-web/session-host`: fmt, clippy, tests | Clean, passed |
| `DOC_SHOTS=guides/ai/{no-provider,agents,chat} … docs_screenshots -- --ignored` | 5 pictures |
| check-tiers, legacy branding, docs build | Success |

The real-toolchain acceptance test (`acceptance_tests.rs`) was updated for the new containers but not run here; it runs in the extended CI tier.

### Platforms

| Platform | Evidence |
|---|---|
| Linux x86_64 | Local VM (X11 under Xvfb), tests and screenshots above |
| Windows x64, macOS arm64 | CI push run (fast tier) |
| Physical machines, screen readers | Not exercised; deferred to FINAL-000 (ADR 0098) |

### Performance

Not measured. The Agents window reads run state only when drawn after an `ai`, `agentSessions` or `conversations` invalidation, at most 50 rows; it samples no processes. The chat's streaming answer rebuilds a shown conversation tab's transcript on each `ai` invalidation, as the NF-020 window did.

### Limits and carried items

- Per-run CPU and memory are shown as unavailable: runs make requests and tool calls in the AI host, not processes of their own, and tasks are out of agent runs until AG-013.
- The audit and history view opens from a run in AG-010.
- The run set keeps 8 live and 16 ended runs (AW-006), below the specification's 50; the window bound is 50.
- One chat at a time: its attachments and options are shared by all conversation tabs.
- Fixed after the AW-009 commit: a run stopped while it waited for the person (plan, task or review) left the AI session idle, and its summary was not written to the conversation until something else happened. The core now writes pending summaries on every poll (an empty queue costs nothing). `agent_runs::a_conversation_run_gets_a_summary_and_resuming_starts_a_new_run_without_authority` now waits for the plan approval state; it had passed only when the run was stopped mid-request, and failed on CI (Linux) when timing differed.

## AW-010: Checkpoint A, functional agentic workbench {#aw-010}

Date 2026-12-19. Owner stop. The owner is asked to formally accept ADRs [0080](../adr/0080-workbench-tab-types-and-generic-surface-contributions.md), [0081](../adr/0081-conversations-agent-runs-and-execution-authority.md) and [0082](../adr/0082-sorite-ai-bundled-extension.md) (accepted in principle 2026-12-12).

### What the workbench does now

| Package | Delivered |
|---|---|
| [AW-002](#aw-002) | Generic workspace tab types; extensions contribute tabs through the same contract as built-in ones |
| [AW-003](#aw-003) | Subject contexts (access checked before the subject is read), view badges, structured progress steps |
| [AW-004](#aw-004) | Sorite AI's views and commands come from a bundled first-party contribution, activated lazily on first use; nothing runs while AI is off |
| [AW-005](#aw-005) | Conversation store: bounded, persisted by default (D5), closed and released when AI is turned off |
| [AW-006](#aw-006) | Bounded run set (8 live, 16 ended) with one writer, lifecycle ownership and run summaries written into the conversation |
| [AW-007](#aw-007) | Sessions window: list, open, rename, export, delete (with confirmation) |
| [AW-008](#aw-008) | Conversation tab: transcript, model choice, history consent before earlier turns are sent |
| [AW-009](#aw-009) | Agents window with run cards and controls; chat answers in conversations; the native `ai` view is retired and stored layouts are migrated |

Screenshots (native app, shop example, both themes): [Sessions](pathname:///img/docs/guides/ai/sessions-dark.png), [conversation](pathname:///img/docs/guides/ai/conversation-dark.png), [Agents](pathname:///img/docs/guides/ai/agents-dark.png), [chat](pathname:///img/docs/guides/ai/chat-dark.png), [setup dialog](pathname:///img/docs/guides/ai/no-provider-dark.png). User guide: [AI](../guides/ai.md).

### Fixes found while preparing the checkpoint

| Commit | Fix |
|---|---|
| `708e4caf` | A run stopped while waiting for approval got its summary only after later activity ([AW-009 limits](#aw-009)) |
| `9997b7cd` | Real-toolchain desktop acceptance flows follow the new containers (Problems badge in the tab name, agent runs through a conversation) |
| `b04e962e` | Windows: agent breakpoint paths were canonicalised to the `\\?\` form and never matched ([agentic operation ledger](./agentic-operation-validation.md)) |
| `9940ad66` | Windows: run-configuration programs are joined in native separator form; agent stop polling in tests no longer spends the operations budget on slow runners; the C# acceptance test clears a notification lying over the failing-test row, as a person would |

### Checks

| Check | Result |
|---|---|
| Local: fmt, workspace clippy, `ide-core` testing clippy, full `ide-core` suite, desktop suite, session host | Clean, passed |
| Local: C# desktop acceptance with .NET 10 and csharp-ls 0.28.0 | Passed through the test step; the debugging step needs netcoredbg, not installed here |
| CI push run [50420448231](https://github.com/rowan-smith/sorite/actions/runs/50420448231) on `9940ad66` | Success |
| CI extended run [50420451502](https://github.com/rowan-smith/sorite/actions/runs/50420451502) on `9940ad66`, attempt 1 | All jobs passed on Linux, Windows and macOS (Rust, native workflows, real toolchains, debug and WebView acceptance) except one Linux test in `ide-languages` |
| Attempt 2 (failed jobs, then the 8 dev builds) | Success: `Rust (Linux)` passed, CI result green; 8 of 8 dev builds (`sorite-native-experimental-*` and `sorite-web-experimental-*` for Linux x86_64, Windows x64, macOS arm64 and x64) are artifacts of the run |

The Linux failure, `declared_lsp::crash_loops_stop_at_the_restart_limit_and_idle_servers_stop` (no process spawned), is in a file unchanged since `main` and passed 5 of 5 times locally. It looks like the Linux "text file busy" race: the test copies the fake server and runs it while another test thread forks. Recorded as a flake. The CI thread later added a brief retry when a spawn hits that error (`1efc2210`).

### Platforms

| Platform | Evidence |
|---|---|
| Linux x86_64 | Local VM (X11 under Xvfb) and CI |
| Windows x64, macOS arm64 | CI runners (extended tier) |
| macOS x64, Wayland, physical machines, screen readers, IME | Not exercised; deferred to FINAL-000 (ADR 0098) |

### Performance

Not measured at this checkpoint; AW-013 measures. By construction: nothing is activated, opened or polled while AI is off or the views are unused (AW-004 tests); the Agents and Sessions windows read state only when drawn after an invalidation and show at most 50 rows; agent work runs in the AI host, not on the UI or session owner thread (F-2).

### Open limitations carried forward

- Conversation tab restoration with the layout: P4-010.
- Streaming per agent step, not per token; references to symbols, diagnostics, tests and changes in prompts: not done ([limitations](./limitations.md#extensions-profiles-ai)).
- Per-run CPU and memory shown as unavailable (runs have no processes of their own); tasks and tests stay out of agent runs until AG-013.
- Run audit and history view: AG-010. One chat at a time shares attachments and options across conversation tabs.
- Agentic debugging stays limited to test builds until AG-011 and the owner's AG-012 acceptance.

### Owner decision

2026-12-19: the owner formally accepted ADRs 0080, 0081 and 0082, including all previously approved decisions and security requirements, and approved AG-010 and AG-011 (stop for explicit acceptance at AG-012) and the indexing work through P4-006 and its checkpoint. Conditions:

- The shared workbench stays generic and independent of AI-specific functionality.
- Turning Sorite AI off releases its resources and keeps all non-AI functionality.
- Conversation persistence never restores execution authority.
- Concurrent agent execution stays bounded and ownership-aware.
- AW-013 measures conversation persistence, owner-thread latency, streaming overhead and resource reclamation (added to its task file); significant interaction latency from synchronous persistence is fixed.
- Agentic debugger access stays test-only until the owner accepts AG-012.

All outstanding limitations and verification requirements are carried forward. No scope expansion or frontend migration is authorised.


## AW-011: Engineering integration and provenance {#aw-011}

Answers link to Sorite's own results, and every AI surface labels what it shows with one provenance taxonomy (specification sections 8 and 9).

### What changed

- **Provenance** (`ide_core::ai_references::Provenance`): Observed, Authoritative, Derived, Hypothesis, mapped from the context classes of P4-033 (`FactClass`) and from agent evidence (ADR 0076: predictions are Derived). Drawn with a label and an icon (eye, shield, layers, sparkle; `ide_workbench::model::icons::of_provenance`). A hypothesis whose citations name no existing record is "uncited" (`Ide::evidence_provenance`).
- **References** (`Ide::ai_answer_references`): backticked `evidence:N`, `test-run:N`, `profile:N`, `change:path`, `view:architecture`, `view:inspections`, `view:refactoring`. The core resolves each to what exists now. Evidence is resolved only in the conversation's own agent sessions (`Ide::conversation_agent_sessions`), and a number two of them share stays text. Changes must be changed files that may be shared. At most 16 per answer. Reference tokens are never taken as symbol names, so citation checks and symbol links skip them.
- **Navigation**: the conversation tab lists them under **Results:**. Evidence opens the Agents window, expands the session's evidence and scrolls to the record once; test runs open the Tests window; profiles open the Profiler with the profile selected; changes open the comparison; the views open as named.
- **Agents window**: evidence rows carry the provenance icon and word, and "(uncited)" in warning colour.
- **Agent instructions**: the agent's working instructions ask it to refer to results this way.
- Consumes existing capabilities only: no new AI service, store or background work; resolution is bounded bookkeeping on the owner thread when a tab is rebuilt.
- **Guide.** [Links to results](../guides/ai.md#links-to-results), with a native screenshot (`guides/ai/references`, Rust example workspace under real Git).

### Required tests

| Requirement | Test |
|---|---|
| Provenance rendering | `every_answer_reference_opens_its_authoritative_view` (desktop): the Agents window shows `Hypothesis #N (uncited)`; reference provenance Hypothesis and uncited; screenshot shows icons beside labels |
| Hostile citations | `answer_references_resolve_only_existing_results_of_the_conversation` (`crates/ide-core/tests/agent_tests.rs`): unknown evidence and runs, negative and overlong numbers, `profile:1` with no profile, `change:../x` and absolute paths, unknown views, empty ids, wrong case, `::`, references in code fences: all plain text; evidence outside the conversation's sessions refused; a number in two sessions refused; at most 16; cited vs uncited hypotheses. `references_are_never_symbol_names` (unit) |
| Navigation per reference kind | Desktop test above: evidence (Agents window shown, record expanded, highlight cleared), change (comparison opened), test run (Tests window), profile (Profiler, selected), architecture view, Inspections tab, refactoring preview |

### Checks

- `cargo test -p ide-core --features testing`: library tests (287), `agent_tests` (7), `agent_evidence` (8), `ai_links` (1), `ai_workflows_evidence` (2), `ai_repository_context` (5), `ai_tools` (6), `symbol_index` (9): all pass. `cargo test -p ide-ai` passes.
- `cargo test -p sorite-desktop --bin sorite` for `agent` (8, including the new navigation test), `conversation` (5), `shell` (44) and the view boundary check; `ide-workbench` tests pass.
- Workspace clippy and the Windows cross clippy are clean, as are `cargo fmt`, the language-matrix and reference checks, and the docs build.

### Limits

- Exercised on Linux. Windows and macOS were not run locally.
- Test-run references open the Tests window, which shows the latest results rather than that run.

## AW-012: Concurrency, conflicts and worktree isolation evaluation {#aw-012}

Evaluation only (decision D7). Agents' changes stay safe against the person's edits today: every conflict found is refused, never rebased or forced. Two gaps make concurrent work coarser than the specification describes, and worktrees are not needed to close them.

### Scenarios measured

`crates/ide-core/tests/agent_concurrency.rs` (3 tests, loopback model, Linux VM, debug build). Times are advisory, from one run.

| Scenario | What happens now |
|---|---|
| Two runs on different folders of one workspace (`two_writers_in_one_workspace_conflict_even_on_different_folders`) | A writer run's scope is **every folder open when it starts**, not the folders it works in. A second writer is refused even for another folder ("end it, wait for it, or take over"). A read-only run works beside it. Proposals for the two folders are independent and both apply. Runs in different workspaces do not conflict (`agent_runs.rs`). |
| A run's proposal and the person on the same file (`the_persons_edits_refuse_a_proposal_on_the_same_file_and_keep_their_text`) | The person's unsaved typing refuses the approval (`Unsaved`); once saved, the approval is refused `Stale` (in about 20 µs). The person's text stays; nothing is rebased. The run itself is **not** marked out of date: its revision vector records folder epochs only. |
| Stale proposals (`a_proposal_whose_base_moved_is_refused_never_rebased`) | Two proposals on one file: after the first is applied (into the editor, unsaved), the second is refused at review (`Unsaved`), and after saving, `Stale`. The file keeps only the first change. Pending proposals are bounded (4 per caller, 16 in all); a fifth from one caller is refused. Four proposals on a file changed on disk were all refused at review (in about 50 µs). For a file open in an editor, the check is against the editor's text, which takes disk changes through file watching, as for the person's own edits. |

### Findings

1. **Safety holds.** Proposals carry base versions and are checked at review and approval (ADR 0058). No scenario lost the person's text or applied an agent change over a newer one.
2. **Writer scope is wider than specified.** Specification 4.3 says one state-changing run per root. The implementation holds every open folder, because a run records all folders at start (`AgentSlot::roots`). In a multi-folder workspace only one agent can propose at a time.
3. **The revision vector is narrower than specified.** Specification 4.4 lists per-root epochs, the document versions a run read, and the VCS head per repository. Only epochs are recorded, so the Agents window cannot say "files changed since this run read them" after the person edits. Proposals still refuse, but the person learns it only at review.
4. **Worktrees would add isolation, not safety.** They would let a run build and test its own copy without touching the person's files, which proposals already prevent from being changed.

### Design note: isolated working copies (if approved later)

- **Provider-neutral capability.** `VcsProvider` gains an optional `isolated_copy` capability: create, list and remove a working copy of a repository at a revision. Git implements it with linked worktrees; the existing `related_folders` already lists them. Other providers return unsupported, and agents fall back to proposals.
- **A root of its own.** The copy is added as a workspace root with its own trust and permission epoch (never inherited from the person's folder), stored under Sorite's cache, not inside the repository. The charter names that root, and the run's writer scope is that root only.
- **Changes come back as proposals or a change set.** Nothing is merged automatically. The person brings changes over as a reviewed proposal against their own folder, or as an AG-015 change set.
- **Cleanup.** The copy belongs to the agent session's ledger. Cleanup removes it when the session ends unless the person keeps it. Uncommitted work in it is listed before removal. Bounded: one copy per session and two per workspace.
- **Costs.** Disk (a full checkout), build caches per copy, and language servers per root (process-tree memory), all to be measured before any default.

### Recommendation and owner decision

Recommendation: **defer worktree isolation**, and first close the two gaps inside the approved rules:

- scope a writer run to the folders it works in (its charter's roots, or the folder of its first proposal), so writers in different folders of one workspace do not block each other;
- record the document versions a run read and each repository's head in its revision vector, and show "files changed since this run read them" in the Agents window.

### Owner decision (2026-12-24) {#aw-012-owner}

Rowan chose **Defer worktrees, close two gaps**: scoped agent writer ownership and a complete revision vector, conservative wherever independence cannot be established; worktrees deferred (provider-neutral proposal kept, not a sandbox, separate approval after a cost evaluation). All approval gates stay. Plan decision D7 is updated.

### Corrections built {#aw-012-corrections}

| Requirement | Built |
|---|---|
| Ownership scoped to the roots and resources affected | `ide_core::agent_ownership`: a writer owns its folders (all open folders by default, or its approved charter's roots). Proposals (`submit_proposal`) and tasks (`sorite.run_task`) outside them are refused. |
| Non-overlapping roots work concurrently | Two writers in independent folders of one workspace both start (`agent_ownership.rs` `independent_writers…`). |
| Nested roots, symlink aliases, shared repositories | Paths are canonicalised (deepest existing ancestor, `..` rejected); nesting and link aliases conflict; folders in one repository (same common storage, worktrees included) conflict. |
| Conservative where independence is unproven | Project model not ready, failed or truncated, a project spanning both folders, cross-folder edges, or unresolved project facts (a `.csproj` reference outside the folder) all refuse with "Sorite cannot tell whether the folders are independent". |
| Atomic acquisition, explicit widening | Checked and taken in one `agent_start` call. `agent_widen_scope` takes a person only (no delegates); charter approval widens to the charter's roots after the same overlap check. |
| Release | On end, cancellation, failure and permission change (root epoch moved), tested. Existing limits (2 runs per workspace, 4 in all), containment, permission checks and budgets unchanged. |
| Revision vector | `ide_core::agent_revisions`: workspace and permission epochs; file revisions read, unsaved state and disk version of closed files; repository head (VCS contract 1.2) and path status; project generation; evidence revisions (diagnostics, test results, debugger, project facts). Bounded: 256 files, 16 repositories, 64 evidence items; past that, or after a watcher rescan, "may be out of date". |
| Staleness shown, naming files and repositories | Agents window card: **Out of date: files changed since read: lib.rs**, plus **May propose changes in: project**. |
| Existing events, no polling, no duplicate index | Fed by document revisions, `file_version`, watcher events (`agents_disk_changed`) and VCS status; checking reads no files. |
| Revalidate before state changes | `sorite.run_task` is refused `Stale` while files, repositories, folders or the project changed; proposals keep their per-file base checks at review and approval. The run's own applied proposals are absorbed into its vector. |
| Never rebase or overwrite | Unchanged: refusals only. |

### Tests {#aw-012-tests}

| Requirement | Test |
|---|---|
| Independent writers, default scope | `agent_ownership.rs` (9 tests) |
| Overlapping and nested roots, symlink aliases | `agent_ownership.rs` `nested_folders_and_links…` |
| Shared repository resources | `agent_ownership.rs` repository and worktree test, Cargo workspace spanning both folders, `.csproj` cross-reference |
| User edits during a run | `agent_revisions.rs` unsaved and saved edits; `ai_tools.rs` `a_task_is_refused_over_changed_reads_and_outside_the_runs_folders` |
| Stale evidence | `agent_revisions.rs` evidence test |
| Repository changes | `agent_revisions.rs` repository head and project change |
| Cancellation and release | `agent_ownership.rs` release on end and permission change |
| Bounded tracking | `agent_revisions.rs` permission change and bounds |
| Concurrency scenarios updated | `agent_concurrency.rs` `two_writers_in_one_workspace_conflict_unless_they_name_independent_folders` |

Regression run (Linux VM, debug): 48 ide-core suites for agents, AI, VCS, extensions, contracts, toolchains and startup (301 tests), ide-core lib (288), ide-vcs, ide-workbench, ide-extensions, ide-contracts, desktop (284). The two ide-vcs-git tests that fail only under this VM's Git wrapper still fail locally, as before. Clippy clean for Linux and the Windows target. Desktop test `an_agent_http_request_is_approved_from_the_agents_window` failed once under full-suite load because it clicked after a fixed number of frames; it now waits for each button to appear, then lets the window take clicks (no timeout raised).

### Measurements (advisory) {#aw-012-measurements}

`sorite-perf --iterations 20` (release, Linux VM, one run), 500 generated 2 KB files:

| Measure | Median | p95 |
|---|---|---|
| 8 `sorite.read_range` calls with revision tracking | 0.98 ms | 1.02 ms |
| Staleness check over 256 tracked files (bound reached, 244 dropped) | 0.053 ms | 0.064 ms |
| Writer overlap check (open folder against a folder inside it) | under 1 µs | under 1 µs |
| Process PSS before and after filling the vector to its bound | 87.9 MiB | 87.9 MiB |

No baseline without tracking was built, so the per-read overhead is not separated from the read itself. Memory retained at the bound is below the measurement's resolution.

### Limits

- No folder picker for a run yet: a run owns every open folder until a charter names fewer.
- Cross-folder references that providers report only as unresolved notes are treated as "cannot tell", which refuses some independent pairs.
- Proposal approval still relies on per-file base checks, not on the run's whole vector.
- After a watcher rescan the vector cannot name files and reports "may be out of date".
- Builds, tests and package operations can touch shared caches outside the folders (for example `~/.cargo`); ownership does not claim to isolate them.

## AW-013: Performance and resource validation {#aw-013}

Date: 2026-12-25, on `acb2c886`. Two regressions were found and fixed; the rest of the [measurement plan](./agentic-workbench-assessment.md#5-measurement-plan-advisory) needed no change to the product.

### What was slow, and what changed

| Finding | Before | After | Change |
|---|---|---|---|
| Every message was written and flushed to disk on the owner thread | 0.58 ms median, 3.1 ms at most for 1 KiB on this VM's fast disk (1.0 ms into a full chunk); a durable write took 60 ms on a Windows CI runner | 0.02 ms (0.04 ms into a full chunk) | One writer thread (`ide_core::conversation_writer`), same files, order and flushes; at most 8 MiB waits |
| Searching the text of conversations read them on the owner thread, for each key typed | 12.5 ms for 10 MB of text | 0.01 ms; the result after 13 ms | A search thread, stopped when the search is replaced or closed; "Searching…" in the list |

Adding 10,000 messages without a pause meets the 8 MiB limit: the slowest call then waits for the disk (50 ms). That is the bound at work; no person or model writes that fast.

**A decision to know about.** A message that could not be saved used to be refused. It is now kept in the conversation and reported, and saving is tried again with the next change and at the end. The test that asserted the refusal was replaced for this reason, not weakened: it now checks that the message is still there, that the person is told once, and that it is on disk after the fault is gone. The cost: a crash or power cut can lose messages that were still waiting.

### Conditions

Linux x86_64 VM (4 cores, software rendering, Xvfb 1400×900), release profile without link-time optimisation and with 16 code generation units, no other load. Advisory. Core figures: `sorite-perf --conversations --iterations 20`. Window figures: `workloads.py` and the `conversations`, `ai` and `idle` workloads, `--perf-startup` (10 starts) and `--perf-idle-memory 8`; memory is PSS of the whole process tree, which was one process throughout.

### Results

| Scenario | Result |
|---|---|
| Start until usable, median (slowest) of 10 | AI off 99.8 ms (100.8), AI on and unused 100.4 ms (147.8), AI on with 20 conversation tabs to restore 100.2 ms (103.3) |
| Memory after 8 s idle, one run each | AI off 167.8 MiB, on and unused 163.9 MiB, 20 restored tabs 166.1 MiB: no difference beyond noise |
| Threads and open files, idle | 22 and 16, AI off or on |
| CPU over 10.5 s idle | 0.16 s off, 0.17 s on (caret steady) |
| First use of Sorite AI (Sessions opens) | 6.7 ms, one frame; 9.3 ms in the core with 1,980 conversations stored |
| Open a conversation in a tab, to its frame drawn | 300 messages 11.2 ms, 10,000 messages 8.8 ms, 40 messages 7.7 ms median (18 tabs) |
| Scroll a conversation, per step | 300 messages 6.0 ms (p95 7.2), 10,000 messages 6.0 ms (p95 7.0) |
| Memory with 20 conversation tabs shown | 225.8 MiB, against 221.8 MiB before the first was opened (after 11,000 messages were added in the same run) |
| Network requests when 20 tabs are restored | 0 |
| Typing in a file, 100 keys | 5.8 ms median, p95 6.8 ms |
| Typing while a 0.5 KiB message is saved with each key | 6.2 ms median, p95 7.2 ms |
| A 230 KB answer streamed in 8,000 parts | 0.93 s; frame interval 7.4 ms median, p95 8.7 ms, slowest 14.4 ms; 32 MiB more memory at the end |
| Owner turn while a 200 KiB answer arrives | 0.024 ms median, p95 0.075 ms, slowest 6.1 ms (the finished answer is redacted and stored) |
| Owner turn with two runs working | 0.015 ms median, p95 0.06 ms, slowest 0.2 ms |
| Stop two working runs | 0.03 ms on the owner thread |
| Turn AI off with runs and conversations open | 2.9 ms median, 4.6 ms slowest |
| Ten times off and on | 9 threads and 11 open files before and after (10 threads in use); no process |
| A turn with AI off | 0.002 ms |
| Core memory | 30.5 MiB unused, 41.6 MiB after 10,300 messages, 42.0 MiB after ten times off and on: the allocator keeps it, it does not grow with each round |
| A conversation filled to its limit | 326 answers of 200 KiB (64 MiB), each kept in 2.6 ms (3.1 at most); the next is refused with "this conversation is as long as Sorite keeps; start a new one"; opened in 1.0 ms; 53.2 MiB core memory |
| On disk | 11,000 messages of about 1 KiB take 12 MB; the bounds stay 256 KiB a message, 64 MiB a conversation and 1 GiB in all |

The slowest turn (6 ms) is the end of a 200 KiB answer. It happens once per answer and is under a frame at 60 Hz, so it was left as it is.

The older `ai` workload no longer reached its preview: it opened the chat first, which since AW-009 is a tab, so no file was active to ask about. This was a fault of the measurement, not of the product; the step is gone.

### Amendments of 2026-12-24 and 2026-12-25

- **Development adapter (P4-034A):** its [measurements](./phase-4-validation.md#p4-034a-measurements) stand: 1.2 MiB and 4 threads for the adapter, 2 more threads and 0.1% idle CPU in Sorite, tool calls 15 ms median, no second language service, clean end in 66 ms. A default build contains no part of it. Nothing in this package touches it, so it was not measured again.
- **Management views (P4-035A):** its [measurements](./phase-4-validation.md#p4-035a) cover discovery, the first view, previews, the size limits, 20 openings and AI off or on. The start-up and idle figures above include it: AI on and unused costs nothing measurable.

### Regression tests

| Requirement | Test |
|---|---|
| A slow disk holds nobody up; waiting changes are written once | `conversation_writer.rs` `a_slow_disk_holds_nobody_up_and_later_changes_are_written_once` |
| A message that cannot be saved is kept, reported and saved later | `conversations.rs` `a_message_that_cannot_be_saved_is_kept_reported_and_saved_later` |
| Closing at once loses nothing | `conversations.rs` `closing_right_after_a_message_keeps_it` |
| Text search answers at once and says when it ended | `conversations.rs` `a_search_of_the_text_answers_at_once_and_tells_when_it_ended` |
| The workload has a script | `perf_workloads.rs` `every_workload_has_a_script_and_unknown_names_are_refused` |

### Not measured

- Windows, macOS, Wayland, a GPU, a slow disk and physical machines. The tests run there in CI; the figures are from one VM.
- A build of Sorite without any AI code: there is none. "AI off" is the comparison.
- Typing in the window while two runs work; the owner's turns with two runs are in the table.
- A cold start (file cache emptied).
- A store at 1 GiB. Its refusal is the same check as the one for a full conversation; no test fills it.

### Checks {#aw-013-checks}

Linux VM: the CI lint, feature and product build steps; 66 core test programs; the language, contract, workbench, extension and schema suites; the desktop suite with the development features (323 tests) and without (319); clippy for the Windows target; the documentation build. One desktop test failed in the full run, `the_sessions_window_lists_and_manages_conversations`: it read the result of a text search two frames after asking. It now waits until the search has ended and checks the same result; it and the other Sessions tests passed three times after that, and the whole desktop suite was not run again. Windows and macOS: CI, recorded with the next run.

## AW-014: Final checkpoint {#aw-014}

Date: 2026-12-26. No product code changed. The owner accepted it on 2026-12-26 ([decision](#aw-014-owner)).

### What was delivered {#aw-014-delivered}

| Part | Delivered | Evidence |
|---|---|---|
| Generic workbench mechanisms | Contributed tab types, subject menus, view badges, step progress; each used by something that is not AI | [AW-002](#aw-002), [AW-003](#aw-003) |
| Sorite AI as a bundled extension | Can be turned off as a whole; activates on first use only | [AW-004](#aw-004), `extension_ai.rs` |
| Conversations | Kept locally by default, off switch, search, export, archive for 90 days; saved and searched off the main thread | [AW-005](#aw-005), [AW-007](#aw-007), [AW-013](#aw-013) |
| Conversation tabs | Ordinary tabs, restored with the layout without contacting anyone | [AW-008](#aw-008), P4-010 |
| Agent runs and the Agents window | 2 live runs per workspace, 4 in all; they go on when views close; authorisations and history shown | [AW-006](#aw-006), [AW-009](#aw-009), AG-010 |
| Links from answers to results | Tests, coverage, profiles, diagnostics and more, resolved by the core | [AW-011](#aw-011) |
| Two agents at once | Each writer owns named folders; a run says which files changed under it | [AW-012](#aw-012) |
| Agents, skills and capabilities | Three views, with reviewed files sent to conversations | [P4-035A](./phase-4-validation.md#p4-035a), [guide](../guides/ai.md#agents--skills) |

### The approved decisions {#aw-014-decisions}

D1 to D5, D7, D9 and D11 are followed as approved. Two need a word:

- **D6 and D8, one delegated child run:** **not built.** No package asked for it and nothing starts one. A run cannot start another run.
- **D10, AI code in its own extension crate:** revisited at P4-035 and not moved; it stays compiled in under `crates/`.

### Threats W1 to W14 {#aw-014-security}

| # | Test |
|---|---|
| W1 regained authority | `a_conversation_run_gets_a_summary_and_resuming_starts_a_new_run_without_authority` |
| W2, W3 imitated controls, planted links | `model_text_in_a_conversation_is_never_a_control_or_an_unchecked_link` |
| W4 planted conversations | `nothing_exists_while_ai_is_off_or_unused`; the store is outside every workspace |
| W5 disclosure | `turns_are_redacted_bounded_and_secrets_never_reach_disk_or_exports`, `the_store_is_owner_only_on_unix`. On Windows the folder's inherited permissions apply |
| W6 damage and size | `damaged_files_affect_only_their_conversation`, `a_message_that_cannot_be_saved_is_kept_reported_and_saved_later` |
| W7 another workspace | `a_conversation_of_another_workspace_is_history_only` |
| W8 limits split over runs | `aggregate_limits_hold_across_sessions`, `live_runs_are_bounded_per_workspace_and_in_total`, `a_refusal_flood_ends_the_session` |
| W9 hidden work | `hiding_the_ai_views_never_stops_an_agent_run` |
| W10 stale proposals | `ide-core/tests/proposals.rs` |
| W11 imitated trust chrome | `tab_types_are_validated_like_views_and_share_their_namespace`, `a_badge_answer_is_a_bounded_count_and_level_never_reserved_chrome` |
| W12 forged subjects | `a_test_menu_runs_on_a_subject_the_core_resolved_and_refuses_forged_ones` |
| W13 leftovers after turning AI off | `disabling_sorite_ai_ends_ai_and_keeps_its_settings_and_conversations`, `switching_ai_off_revokes_every_session`, `with_ai_off_nothing_is_registered_and_the_registries_match_a_build_without_ai` |
| W14 history to a new provider | `history_goes_only_where_the_person_agreed_and_a_new_model_asks_again` |

The assessment also asks for a **build** without AI. There is none; AI turned off is what is tested. Every test this ledger names exists, but for two that newer ones replaced: the failed write (table above) and `two_writers_in_one_workspace_conflict_even_on_different_folders`, now `…_unless_they_name_independent_folders`, because the owner's decision changed the rule.

### Measurements {#aw-014-measurements}

One Linux VM, advisory; the full table is in [AW-013](#aw-013). AI turned on and unused costs nothing measurable at start (100.4 ms against 99.8 ms), in memory, threads or processor time. A conversation of 10,000 messages opens in 8.8 ms. Typing is as fast while messages are saved (median 6.2 ms against 5.8 ms).

### Platforms {#aw-014-platforms}

Extended run 51855299547 on `8e62eea4` (CI runners), the core tests of this queue:

| Tests | Linux | macOS | Windows |
|---|---|---|---|
| Runs, ownership, revisions, two agents at once (30) | 30 | 30 | 30 |
| Agents and skills (16) | 16 | 16 | 15; symbolic links are tested on Unix only |
| External agent adapter (19) | 19 | 19 | 19 |
| Conversations before AW-013 (12) | 12 | 12 | 10; two are for Unix only |

The four tests AW-013 added or replaced (saving and searching in the background) came after that run. They passed on all three systems in run 51867096018 on `c1210dd5`. Physical machines, Wayland, a GPU and a real screen reader were not exercised (ADR 0098). No hosted AI service was contacted in any of this: the tests use local stand-ins.

Run 51869629369 on `3a7a6443`: Rust passed on Linux and macOS. Windows failed in `a_proposed_change_set_is_used_from_the_agents_window` and no other test ([cause](./phase-4-validation.md#p4-040-missed-click)).

### Limits, and where each goes {#aw-014-limits}

| Limit | Proposed place |
|---|---|
| References in a prompt are files only, not symbols, diagnostics, tests or changes | Phase 5, P5-005 |
| Agent runs report per step, not word by word | Phase 5, P5-016 |
| The chat's attachments and options are shared by all conversation tabs | Phase 5, P5-005 |
| Processor time and memory per run are shown as unavailable | Phase 4H, P4H-010 |
| Memory of long conversations and many tabs; stores near 1 GiB | Phase 4H, P4H-007 |
| Store recovery after a crash or a full disk, AI turned off under load | P4-040 (already in its scope) |
| Privacy of kept conversations, permissions on Windows | P4-041 (already in its scope) |
| Keyboard and screen-reader paths on real systems | Phase 5, P5-017 (already in its scope) |
| Delegated child runs | Phase 5, P5-021 (owner, 2026-12-26) |
| Whether any of this makes work better or faster | Not known. Needs model runs, which need the owner's consent and a cost limit (P4H-018) |

### Decisions left to the owner {#aw-014-open}

1. Accept the queue, with the limits placed as above.
2. [ADR 0115](../adr/0115-agent-skill-capability-management.md) is still **proposed**, though what it describes is built.
3. Files chosen on **Agents & Skills** go to conversations and edit requests. **Agent runs do not get them**, because their requests have no preview. Changing that needs a way for the person to see them first.
4. Files of **personal folders** are shown and never sent. Allowing it would let private notes leave the machine after a review of each file.

Recommended: accept, accept ADR 0115, and keep 3 and 4 as they are.

### Owner decision (2026-12-26) {#aw-014-owner}

**Accepted, with [ADR 0115](../adr/0115-agent-skill-capability-management.md).**

| Decision | Recorded in |
|---|---|
| **A design** for sending explicitly chosen project instructions and skills to agent runs. Today's restriction stays until the design is approved separately | AW-015 |
| Files of personal folders stay on this computer: they can be read here and are never sent. Sharing them would need a design and an approval of its own | Unchanged |
| Delegated child runs, approved in 2026 as D6 and D8 and never built, are a deferred requirement. No recursive starting of agents is approved | P5-021 |

Carried: interrupted writes, damaged stores, full disks and turning AI off under load (P4-040); permissions of stored conversations on Windows (P4-041); memory of long conversations and many tabs (P4H-007); watching the folders of agent files in batches, for the turn of 18 ms (P4H-009); figures per agent (P4H-010); what a build without any AI code would need and save (P4H-012).

## AW-015: Chosen files in agent runs {#aw-015}

Design only, 2026-12-26: a [proposed amendment to ADR 0115](../adr/0115-agent-skill-capability-management.md#agent-runs-amendment) with six threats and twelve mandatory tests. The owner accepted it the same day.

### Owner decision on the design (2026-12-26) {#aw-015-owner}

**Accepted**: explicit selection, review of the exact text, a snapshot bound to its revision, and the limits. Files of personal folders stay on this computer. Added:

- No model request before the exact transmitted content is approved.
- No instruction can widen what an agent may do.
- Changed instructions need a new review.
- Taking a file back cancels the requests in flight it affects and removes it from later ones.
- Context usage counts the instructions at every step of the run.
- External agents keep their permissions and behaviour.
- Repeated token use and provider prompt caches are measured in P4H-018. No savings are claimed, and reviewed text is never summarised silently.

It is turned on in product builds by a separate decision.

### On in product builds (2026-12-27) {#aw-015-activation}

**The owner approved it for product builds**, with the choice for each run, the review of the exact content, the binding to the revision, taking back, and the limits as delivered. Files of personal folders stay on this computer. Nothing is run by itself, no provider changes and no authority grows. Tokens, prompt caches and the effect on real tasks are measured in P4H-018 after its separate approval. A screen reader stays with FINAL-000.

`RUN_FILES_AVAILABLE` is now true in every build. `ide-agent-product` checks in a product build that files can be reviewed there, that a personal file is refused, and that nothing of agent builds came with it.

### Built {#aw-015-built}

2026-12-26, first for test builds only. How it works: [architecture](../architecture/platform/agent-skill-capability-management.md#agent-runs). Differences from the design: [ADR 0115](../adr/0115-agent-skill-capability-management.md#agent-runs-as-built).

| Requirement | How | Evidence |
|---|---|---|
| No request before the exact content is approved | A start with files returns a review. The approval is the digest of the whole first request with its address and model | `nothing_is_sent_before_the_person_approved_exactly_this_request`, window test |
| No instruction widens authority | Tools, limits, charter and approvals do not read the files | `hostile_files_change_no_tool_limit_or_permission` |
| Changed instructions need a new review | The run keeps the reviewed text; the new one enters by the digest the person saw | `a_changed_text_enters_a_run_only_after_its_own_review` |
| Taking back cancels affected requests | Removing cancels and sends again without the file; loss by deletion, exclusion or sharing pauses | `removing_a_file_cancels_the_request_in_flight`, `a_deleted_file_pauses_the_run_and_lost_permission_ends_it` |
| Usage counts the repeated cost | Shown as an estimate for the whole run in the review, and counted per request in the run | `the_numbers_are_those_of_what_is_sent_and_hidden_text_is_shown` |
| External agents unchanged | They get no files through Sorite, and no tool or schema changed | The tool-spec snapshots are unchanged |
| Personal files stay here | Refused by the host by their folder, also inside an open folder and through a link, on either side since [G3](#aw-015-review); no other way to share a file reads them either | `personal_files_are_refused_whatever_names_them`, `an_agent_reads_no_file_of_a_personal_folder` |
| Token use and prompt caches | Not measured: that needs model runs (P4H-018). No saving is claimed | |

The tests are in `crates/ide-core/tests/agent_guidance.rs`, against a local stand-in for a provider that records what it receives. Eight more in `crates/ide-ai/tests/agent.rs` cover the run by itself.

| # | Mandatory test | State |
|---|---|---|
| 1 | Without a choice nothing changes | Passes: the request equals the one of a run started the old way (`ide-ai`) |
| 2 | Nothing before Start, nothing after Cancel | Passes, in the core and in the window |
| 3 | Approved texts in every request | Passes for an edited and a deleted file. A renamed one leaves the run: `a_file_that_may_not_be_sent_any_more_leaves_the_run` |
| 4 | Changed text needs a review | Passes for an unsaved edit and for a later run. Also for a proposal of the agent itself: `an_applied_proposal_of_the_agent_does_not_change_its_own_instructions` |
| 5 | Removing, exclusion, deletion, loss of sharing, trust, AI off, folder closed | Passes. An exclusion added during a run has a test of its own |
| 6 | Personal files refused | Passes for the folder, a path around the project, a personal folder in an open one, a link, and since the review a folder that the settings name through a link. **The link is tested on Linux and macOS only** |
| 7 | Hostile files | Passes with three files that try to forge the frame, claim tools and name a script. Extended in [P4-041](./phase-4-validation.md#p4-041-findings): a file read by the agent cannot pose as a reviewed one, with 200,000 random mixtures of the marks |
| 8 | Secrets, exclusions, unshared folders | Passes at the review and for a run |
| 9 | Limits | Passes: refused whole |
| 10 | Numbers and hidden characters | Passes since the review for every character Unicode calls ignorable or a format character; the first version had a shorter list made by hand |
| 11 | Record without text, memory freed | Passes. **Freed is shown by the run being gone, not by measuring memory** |
| 12 | AI off, unopened page, keyboard and names | Passes in the window test. **No screen reader was used** |

### Independent review {#aw-015-review}

By the same session as [that of agent builds](./agentic-operation-validation.md#ag-020-review), on `5a874494`. **Verdict: no P1; three P2 findings to fix before it is turned on.** No path was found by which an instruction widens what an agent may do.

| # | Weight | Finding | Fix and test |
|---|---|---|---|
| G1 | P2 | The plan, the objective and the excerpt of the conversation could contain the mark of a reviewed file | They are made harmless like files and tool output. `neither_the_objective_nor_the_plan_can_pose_as_a_reviewed_file`; characters nobody sees inside a mark no longer help either |
| G2 | P2 | Some invisible characters were not shown in the review | Unicode's list of ignorable and format characters. `hidden_characters_are_written_out_and_named` |
| G3 | P2 | A personal folder that the settings name through a link was not recognised | Real paths are compared. `personal_files_are_refused_whatever_names_them` |
| G4 | P3 | The record of what was sent did not name the files | Each request's record names them with their digest. `the_record_of_every_request_names_the_files` |

Found while fixing G3: a personal folder that lies in an open folder was closed to instructions, but an agent could still read its files like any other. The search and listing tools still did ([R2](#aw-015-review-2)).

### Second look at the fixes {#aw-015-review-2}

By the same reviewer, on `62cd8a9a`. G1, G2 and G4 were closed.

| # | Weight | Finding | Fix and test |
|---|---|---|---|
| R2 | P1 | **Also in product builds:** `sorite.search_text` sent the text of a file in a personal folder that lies in an open one, and `sorite.list_files` its path. The first fix had covered only reading a file | Both leave personal folders out. Reading on, the same was found in `sorite.workspace_symbols`, which gave names and paths and asked no sharing rule at all: files that `[ai] exclude` names were listed too. `no_query_tells_anything_of_a_personal_folder` asks sixteen questions of thirteen tools. Two more places were found by looking for the same mistake: what a build says about such a file quoted it, and a request could be sent from a request file there. `a_problem_in_a_personal_folder_is_counted_and_not_told`, `a_request_file_in_a_personal_folder_is_refused`; both fail without the fix |

What the window test found: the review was taller than the window, long lines ran out of sight, and the text of the files stood below the request's fixed part, so that a hurried reader saw Sorite's own instructions first. Now every file's text stands right under its name, long lines wrap, and the buttons stay in view.

### Sorite used on itself {#aw-015-cli}

Persistent CLI, session 24, on the uncommitted code. Question: can a file get into a run, or a run with files start, by a way that misses the review? `references` answered: `run_guidance`, `approved_run_file`, `prepare`, `begin` and `replace_guidance` have one caller each in the product, all in `ai_agent_runs.rs`, behind the comparison of the digest. `send_next` has two callers, both after the check of the files. No defect was found this way.

14 calls, 2 refused, 176 s waiting. **What failed:** `open_for_analysis` with `wait` needed four calls (171 s) until rust-analyzer had loaded the project. Two questions about a file that was not open were refused, as they should be; opening it by itself for a question would have saved both. The MCP adapter was not used in this session.
