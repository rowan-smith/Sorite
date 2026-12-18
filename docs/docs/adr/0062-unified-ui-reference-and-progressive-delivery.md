# 0062: Unified UI reference, built progressively on the native workbench

- Status: **Accepted** as written by the owner at the UI-008 checkpoint (2026-12-11). Proposed at UI-001. The plan it records was adopted by the owner on 2026-12-11; this record makes the architectural part of it explicit.
- Date: 2026-12-11
- Builds on [0044](./0044-native-workbench-and-editor.md) (native workbench, egui first, state in `ide-workbench`), [0040](./0040-docked-views-and-workspace-layout.md) (docked views and layouts) and the Phase 3A presentation registry (PF-010) and command registry (PF-007)
- Evidence: [unified UI plan](../roadmap/unified-ui.md), [feature inventory](../roadmap/unified-ui-inventory.md), [validation ledger](../roadmap/unified-ui-validation.md)

## Context

Phase 5 was planned to give Sorite one look and feel at the end of the roadmap, following the "Architect V3" design values. On 2026-12-11 the owner supplied a 24-section interface specification and an interactive HTML prototype, and asked for the interface to be built as the work goes, with what already exists brought onto it and a polish pass at the end. The owner also decided that the work is native only, the prototype is the design reference, the existing fonts stay while the prototype's icons are implemented, database UI arrives with the database feature, and settings end with an Experiments page.

By then the native workbench had a shell (NF-011), an Explorer and Local History (NF-012), and the egui application's older views for everything else. The UI-001 inventory counts 176 entries (commands, views, status items and WebView components): 117 reached by the native application from the model or the core, 28 reached through an older view or in part, and 31 with no native entry point yet.

## Decision

1. **The reference.** The owner's specification (condensed as U2 to U24 in the [plan](../roadmap/unified-ui.md)) and the prototype `docs/static/design/sorite-ui-prototype.html` replace the Architect V3 values. The specification is authoritative for behaviour; the prototype is a visual and interaction reference only and never a source of data, state or behaviour.
2. **Where it is built.** Only on the native workbench of ADR 0044: tokens, components and shell state in `ide-workbench` (toolkit-free, tested without a window), drawing in `apps/desktop`. The WebView workbench is frozen and keeps its appearance until its disposition (NF-028).
3. **Progressive delivery.** A foundation queue (UI-001 to UI-008: inventory and baseline, tokens and icons, shared components, shell, toolbar and Search Everywhere, notification service, retrofit of delivered views) ends at an owner checkpoint. Every later package that adds a view builds it on the shell, tokens and components, under the eleven [rules](../roadmap/unified-ui.md#rules). Phase 5 becomes the polish and verification phase.
4. **Real state only.** A control exists only when a real service stands behind it. Planned features without a service (Power Save Mode, cache invalidation, indexing state, database tooling and the others the [inventory](../roadmap/unified-ui-inventory.md#planned-controls-without-a-service-yet) lists) are absent from the interface and listed on the settings Experiments page as not implemented.
5. **One registry for everything.** Activity-bar entries, tool windows, status items and settings pages come from the core's presentation registry; every action is a registered command, so toolbar buttons, menus, shortcuts and Search Everywhere share one path. The inventory test (`crates/ide-workbench/tests/ui_inventory.rs`) fails when a registered entry has no line in the inventory.

## Alternatives considered

- **Keep the Architect values and do the design work in Phase 5.** Every view built before Phase 5 would be built twice: once now and again in the polish phase.
- **Restyle the WebView workbench as well.** It is frozen for parity and will be replaced as the default (NF-027); styling it would be work thrown away (owner decision: native only).
- **A new UI toolkit or design-system library for egui.** Not needed: tokens and a small set of shared components in the existing crates cover the specification, and ADR 0044 forbids a general-purpose toolkit without approval.

## Consequences

- UI-001 to UI-008 run before NF-013 (owner decision 2026-12-11); NF-013 may proceed up to any decision the UI-008 checkpoint could change.
- Packages of every queue that add a view carry an amendment naming their place in the shell (already written into their task files).
- Phase 5 packages start from what was delivered and close with evidence where their area is complete.
- Open: the native macOS menu bar needs a new dependency (`muda`), which needs the owner's approval.

## Acceptance (UI-008, 2026-12-11)

The owner accepted this record as written. Later views are built on the unified native workbench; Phase 5 stays the phase of final polish, consistency and verification, not a wholesale rebuild of the interface. Seven polish deviations found at the checkpoint are fixed before NF-013 continues, through shared tokens, components and registries. The native macOS menu bar may use `muda`, macOS only, in the native application layer, on the command registry and key map ([ledger](../roadmap/unified-ui-validation.md#ui-008-owner-decisions)).
