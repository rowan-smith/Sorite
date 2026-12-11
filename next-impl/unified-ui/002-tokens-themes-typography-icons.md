# UI-002 — Design tokens, Sorite Dark and Light, typography and icons

**Task identifier:** UI-002. **Queue:** unified UI integration. **Priority:** P0.

## Objective

One source of visual truth: tokens for colour, type, spacing and size, the Sorite Dark and Sorite Light themes built on them, one icon set, and the brand mark. Existing views move onto the tokens.

## Relevant architectural context

Unified UI U3. `ide_core::theme` separates the application theme from the editor theme; extension themes contribute editor colours only. apps/desktop/src/style.rs maps the core theme onto egui visuals; shell scene snapshots exist in both themes. egui's bundled font lacks many symbols (NF-011 gotcha), so icons need a proper source.

## Dependencies and prerequisites

UI-001.

## Existing implementation to inspect or reuse

crates/ide-core/src/theme.rs (shared crate: changes are requested from the Phase 3 owner); apps/desktop/src/style.rs, ui_kit.rs, labels.rs; docs/docs/architecture/theming.md; extensions/solarized-themes; the presentation registry (PF-010) for chrome theming; apps/desktop/snapshots.

## Functional requirements

- Tokens as data: colour roles (editor, panel and toolbar backgrounds, border, primary and secondary text, accent, selection, success, warning, error, plus hover, pressed, focus ring, disabled and badge), typography (interface 13, the monospace editor stack), spacing scale, the default sizes of U4, border width and radius, and motion. Small radii, no gradients, no decorative shadows.
- **Sorite Dark** with the starting values of U3 as the default theme, and **Sorite Light** designed to the same roles. Both checked for contrast; adjust values where the check fails and record the change.
- Existing built-in and extension themes map onto the roles without loss; switching theme needs no restart.
- The prototype's icon set (owner decision 2026-12-11): outline icons at one size and stroke, extended in the same style where the inventory needs icons the prototype lacks. Record their origin and licence in dependencies.md. Drawn at one size and stroke, tinted from tokens; icons for every activity-bar tool, toolbar action, tree node kind and state the inventory lists. No glyph-from-font icons that can be missing.
- The Sorite mark (three stacked blue layers) and "Intelligence by design" where the reference places them: toolbar mark, empty editor state, about.
- Fonts: keep the existing interface and editor fonts (owner decision 2026-12-11). No font is added; the 13 interface size and the token roles apply to the fonts already in use.
- Move the shell and every existing native view onto the tokens.

## Architectural and integration requirements

- Tokens are data the model owns; egui code reads them. Extension themes still cannot restyle trust, approval or attribution chrome.
- State and behaviour live in `ide-workbench` (toolkit-free, tested without a window); egui code in `apps/desktop` draws the model and forwards input (ADR 0044).
- The rules for every package in /docs/docs/roadmap/unified-ui.md#rules apply.
- Shared crates (`ide-core` and below) belong to the Phase 3 queue: write the request in the ledger, agree it with that owner, land it as agreed. Nothing here relaxes a guard test without the owner's approval.
- No new UI framework, rendering engine, plugin runtime or state-management dependency. A new dependency (font, icon set) needs the licence, maintenance and size review of docs/docs/development/dependencies.md and the owner's approval.

## Performance and resource requirements

- Icon rasterisation is cached and bounded; a theme switch does not rebuild views.
- A hidden view builds and polls nothing; every list is virtualised; every history, queue and buffer has a stated bound.
- Record the U20 measures the package can affect against the UI-001 baseline, with the full conditions the native frontend specification lists. Numbers are advisory; never invented.

## Security and data-integrity requirements

- Fonts and icons are never loaded from a workspace.
- Workspace trust, per-root permissions and approvals stay enforced in the core. Trust, approval and extension-attribution chrome is never themeable, contributable or hidden by layout.
- No control invokes anything the command registry and the access classes (ADR 0053) would not allow.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI. Evidence is labelled CI runner, virtual machine or physical machine; missing hardware adds a pending verification row and does not block.
- Scales 100, 125, 150 and 200 per cent.

## Exclusions and scope boundaries

- No layout change (UI-004).
- The WebView workbench (`apps/desktop-web`) is not changed.
- No mock data, simulated state or placeholder success message; the prototype is a visual reference only.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- A lint test: no literal colour, font size or dimension in `apps/desktop` view code outside the token module.
- Contrast tests for both themes over every text-on-surface pair the tokens define.
- Scene snapshots in both themes updated; theme switch at runtime.
- Extension theme fixture still applies editor colours only.

## Measurable acceptance criteria

- No view uses a hard-coded colour, size or font, enforced by the lint.
- Both themes pass the stated contrast level, or the exceptions are listed for the owner.

## Required documentation and ADR updates

- architecture/theming.md; dependencies.md for the icon set; a short design page listing the tokens.

## Known risks and limitations

- The starting accent on the selection colour may fail contrast: the values are starting points (U3).
- Icons as vector data need a rasteriser path: reuse what the renderer already has before adding a dependency.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the README in this directory, this file, /docs/docs/roadmap/unified-ui.md (the sections this package names) and ADR 0044. Load only the skills named here: extensions-and-theming, accessibility-testing, visual-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality.
- Run the checks of the queue README for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for UI-002 to /docs/docs/roadmap/unified-ui-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with conditions, inventory lines closed, pending verification rows, limitations and unverified behaviour.
- Commit as `ui(002): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
