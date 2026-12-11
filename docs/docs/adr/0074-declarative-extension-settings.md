# 0074: Declarative extension settings: values, groups, richer controls and navigation

- Status: Accepted by the owner on 2026-12-11 with the clarifications below. Before: Proposed (2026-12-11). Model and host implemented in EM-004A (2026-12-12); frontends draw it from EM-005.
- Date: 2026-12-11
- Builds on [0055](./0055-extension-platform.md), [0070](./0070-extension-metadata-classification-and-discovery.md), [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md) and [0073](./0073-editor-decoration-providers-and-nesting-colour-roles.md), and on ADR 0065 (appearance packs, accepted); specification: [Extension management, extension settings](../architecture/platform/extension-management.md#extension-settings); plan: [amendment: extension-specific settings](../roadmap/extension-management.md#amendment-extension-specific-settings)

## Context

The owner asked for direct access to each extension's settings: a cog beside Enable/Disable that opens the extension's settings inside the Extensions tool window, the same settings under Settings > Extensions > [name], groups, scopes, reset, validation, search, configuration of disabled extensions without activating them, and richer controls (colours, ordered lists, colour sequences, bounded numbers, sliders, conditional visibility). Rainbow Brackets and Rainbow Indents are the first users.

What exists: manifests declare settings (`SettingContribution`, `SettingValue`: bool, integer with bounds, string, enum, list; `SettingScope`: user, workspace, language), and `ide_extensions::setting_fields` turns them into `SettingField`s with a `SettingControl` (toggle, number, text, choice, list). What is missing:

- **No values.** The core lists declarations (`Ide::contributed_settings`, active extensions only) but has no store, no effective-value resolution, no change notification and no API for providers to read a value.
- **Disabled extensions are invisible**: declarations come from active contributions only.
- **No groups, order, conditional visibility, colours or sequences**, no validation messages, no reset, no search, and no frontend draws the generated fields.

## Decision

1. **One settings system.** Extension settings extend `SettingContribution`, `SettingValue`, `SettingControl` and the generated view; nothing else is introduced. The host validates, stores, resolves and renders; extensions never ship frontend code for ordinary settings.
2. **Values in user-owned configuration, namespaced by stable extension id**: `[extensions."<id>".settings]` in the user's settings, with per-workspace and per-language values in user-owned tables keyed by workspace identity and language id (never read from workspace files, as with enablement). Renamed ids follow the existing aliases.
3. **Effective value** per declared scope, most specific first: workspace-specific language value, workspace value, language value, user value, declared default (owner clarification 2). A setting can never widen permissions, trust or access: settings are data the extension's providers read; permissions stay in grants (ADR 0053).
4. **Declarations of every resolved extension** (enabled or disabled; not invalid or incompatible) are readable from its manifest. Showing or changing a disabled extension's settings stores values only and activates nothing.
5. **Schema additions in manifest format 5** (shared with ADR 0065 and ADR 0070; formats 1 to 4 unchanged):
   - `[[contributes.setting_groups]]` (id, title, description, order) and `group`, `order` on a setting;
   - `visible_when = { setting = "<local id>", equals = <value> }`: one equality on another setting of the same extension, no expressions;
   - `integer` gains optional `step` and `presentation = "slider"`;
   - `list` gains `reorderable`;
   - new `colour` (`#rrggbb` or `#rrggbbaa`) and `colour_sequence` (2 to 12 colours, reorderable).
6. **Colour settings bound to appearance roles** do not store colours of their own. A `colour` or `colour_sequence` setting may declare `role = "<role prefix>"` for a role the extension contributes (ADR 0073, never a safety role); its value is the ADR 0065 user appearance override for that role, its default the active theme's values, and *reset* removes the override. Appearance is user scope only (ADR 0065), so bound settings are user scope.
7. **Validation and upgrades.** Typed errors per field with a meaningful message; out-of-range or wrongly typed values are refused on write. On upgrade, a stored value whose setting was removed is kept but ignored (and dropped only by *reset all*); a value that no longer validates falls back to the default and the settings view says so.
8. **Change propagation.** A write marks one `Settings { extension, keys }` invalidation (ADR 0052). An active extension's providers re-read only the keys they use and invalidate only affected state; no restart.
9. **One settings view model in the core** (`ExtensionSettingsView`): groups in order, fields with effective value, source scope and default, validation state, `visible_when` applied, search over titles, descriptions and keys, reset one, reset all (confirmation in the frontend). Live previews are host components: a colour sequence previews on a fixed sample drawn by the host from the values, without activating the extension.
10. **Navigation in the Extensions tool window.** The cog appears beside Enable/Disable only when the extension has at least one visible setting. Selecting it replaces the tool window frame with the extension's settings, with the breadcrumb *Extensions > [name] > Settings* in the frame header; *Extensions* returns to the list with its query, filters, sorting, selection and scroll position restored. The tool window's size and the workbench layout do not change; the settings view scrolls on its own. Settings > Extensions > [name] embeds the same component and model. Anchored popovers are allowed for quick settings only. The frame-replacement and breadcrumb navigation is a shared component of the workbench, reusable by other tool windows; no extension-specific navigation or modal is added.

## Alternatives considered

- **Extension-provided settings pages (custom UI).** Needs executable code or web panels; rejected for ordinary settings.
- **Separate colour storage in the extension's settings.** Duplicates ADR 0065 appearance overrides; rejected.
- **Expressions for visibility.** A small language to secure and version; one equality covers the known cases.
- **A modal or separate window.** Rejected by the owner's addendum.

## Consequences

- Any future language, service, VCS or theme extension gets settings pages, search, reset and scopes for free.
- Format 5 is the union of three ADRs' additions; EM-002 and the ADR 0065 work coordinate one schema change.
- The settings dialog (NF-023) and the Extensions view (NF-022) share one component.

## Validation

EM-004A (model, store, schema, validation, invalidation), EM-005 with NF-022 (cog, frame replacement, breadcrumb, state restore), NF-023 (Settings > Extensions), EM-005B (Rainbow Brackets and Rainbow Indents settings and previews).

## Owner decisions (2026-12-11)

Accepted by the owner on 2026-12-11 with EM-004A, the amendments to EM-005, EM-005A, EM-005B, NF-022 and NF-023, the frame-replacement navigation, breadcrumb behaviour and shared settings component, and the ADR 0073 `Guide` style and opacity addition. Clarifications, binding before implementation:

1. **Colour sequences.** `colour_sequence` stays a generic, bounded, variable-length type (2 to 12). Bound to a role prefix, its length is the number of roles the extension contributes under that prefix; Rainbow Brackets and Rainbow Indents use the six roles of ADR 0073 as fixed six-colour sequences with editable colours and order. Values are the ADR 0065 appearance overrides of those roles; there is no second colour store.
2. **Setting scopes.** Precedence, most specific first: workspace-specific language value, workspace value, language value, user value, declared default. Only the scopes a setting declares are offered (`user`; `workspace` adds the workspace layers; `language` adds the language layers; both may be declared). The view shows the effective value and the layer it comes from.
3. **Sensitive configuration.** Ordinary settings must not hold passwords, API keys, access tokens or other credentials; validation refuses a declaration that asks for one (for example a `secret` flag or a credential-like name with a text type is reported), and future extensions use the existing credential infrastructure. Sensitive values never appear in diagnostics, logs or the settings search index.
4. **Reset and persistence.** Reset removes the selected scope's override so the inherited value applies again. Reset of a theme-bound colour removes the appearance override; it never stores a copy of the theme's current colour. Reset all touches only settings and appearance roles owned by that extension. Writes use the existing safe configuration persistence (atomic write); a refused or failed write leaves both the file and the runtime state unchanged, and the runtime applies a change only after it is persisted.
5. **Disabled extensions.** Settings are readable and editable without activating the extension, starting providers or creating background work. Host previews work without activation. The cog depends on the presence of visible configurable settings, not on enablement.
6. **Navigation and accessibility.** Returning to the list restores query, filters, sort, selection and scroll position. Full keyboard navigation, accessible colour controls (named values, text entry, contrast information) and keyboard reordering of colours. Frame replacement and breadcrumb navigation stay a reusable workbench component for other tool windows.
7. **Package coordination.** EM-004A is an explicit prerequisite of the settings part of EM-005. EM-002, EM-004A and the ADR 0065 work agree one coherent format 5 schema; formats 1 to 4 stay compatible.

Out of scope: custom extension UI, an executable extension runtime and any replacement settings framework. Implementation order, Phase 3 scheduling and owner checkpoints are unchanged.
