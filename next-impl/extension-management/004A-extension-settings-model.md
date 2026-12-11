# EM-004A — Extension settings model

**Task identifier:** EM-004A. **Queue:** extension management, Stage A. **Priority:** P1.

## Objective

Give extension settings values, scopes, validation and one view model, so the Extensions tool window and the Settings dialog can show and change any extension's settings (ADR 0074).

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) 0073 (accepted with clarifications) and 0074 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-004. EM-002 (format 5) and the ADR 0065 schema work, coordinated into one format 5 schema.

## Existing implementation to inspect or reuse

- crates/ide-extensions/src/settings.rs (`SettingField`, `SettingControl`, `setting_fields`) and manifest.rs (`SettingContribution`, `SettingValue`, `SettingScope`) (existing)
- `Ide::contributed_settings` (existing; active extensions only); user settings persistence in ide-core config (existing)
- ADR 0065 appearance overrides (Appearance subsystem, when present); core invalidations (ADR 0052)

## Functional requirements

- Value store `[extensions."<id>".settings]` in user settings; workspace and language values in user-owned tables keyed by workspace identity and language id; never read from workspace files; aliases for renamed ids.
- Effective value: language, workspace, user, default, within the declared scope; source scope reported.
- Declarations of every resolved extension, enabled or disabled; reading or writing settings of a disabled extension activates nothing.
- Format 5 schema additions: setting groups with order, `group`/`order` on settings, `visible_when` (one equality), integer `step` and slider presentation, reorderable lists, `colour`, `colour_sequence` (2 to 12); `role` binding of colour settings to roles the extension contributes, stored as ADR 0065 user overrides (user scope only; never safety roles). Formats 1 to 4 unchanged.
- Validation with a typed, meaningful message per field; refused writes change nothing. Upgrades: values of removed settings kept but ignored (dropped by reset all); values that no longer validate fall back to the default with a note.
- Reset one setting; reset all for an extension (the frontend confirms).
- `ExtensionSettingsView`: groups in order, fields with effective value, default, source scope, validation state and visibility; search over titles, descriptions and keys; `has_settings` for the cog.
- A read API for providers and one `Settings { extension, keys }` invalidation per write; active providers re-read only affected keys; no restart.
- Host preview data for colour sequences (the effective colours on a fixed sample), computed without activating the extension.

## Architectural and integration requirements

- Extends the existing settings types; no second settings system. A subsystem per ADR 0054 if it holds state; no fields added to `Ide`.
- Settings never change grants, trust or access.
- Reuse the one registry, manifest model, contribution contracts and lifecycle; no second extension manager.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden; no new start-up work.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Trust, provenance and grants are derived by the Rust host, never from self-declared manifest data or a frontend.
- Workspace trust and per-root permissions are unchanged; disabling never revokes grants or deletes configuration.
- No extension code runs (ADR 0055); untrusted manifest input is size-, depth- and count-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No executable extension runtime; no custom extension frontend code; no expression language for visibility.

## Required automated and manual tests

- Schema compatibility (formats 1 to 5), fuzz corpus for the new value types.
- Scope precedence, aliases, disabled-extension read and write without activation, upgrade cases (removed, retyped, out-of-range values), reset one and all, search, `visible_when`.
- Colour settings bound to roles write and reset ADR 0065 overrides, never a second store; safety roles refused.
- Invalidation carries only changed keys; a provider re-reads only those.

## Measurable acceptance criteria

- Any extension's declared settings are viewable, searchable, editable and resettable through one model, enabled or disabled.

## Required documentation and ADR updates

- ADR 0074 status; extension-management.md settings section; architecture/extensions.md manifest reference.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(004A): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.


## Amendment 2026-12-11: owner clarifications (ADR 0074 accepted)

- Colour sequences: generic bounded variable-length type kept; role-bound sequences have one entry per contributed role (six for the rainbow extensions, fixed length, editable colours and order); values are ADR 0065 overrides only.
- Scope precedence: workspace-specific language value, workspace value, language value, user value, default; only declared scopes offered; effective value and source layer shown.
- Sensitive configuration: refuse declarations that would store passwords, API keys, tokens or credentials; point future extensions to the credential store; sensitive values never in diagnostics, logs or the search index.
- Reset removes the selected scope's override; theme-bound reset removes the appearance override (never copies the theme colour); reset all touches only that extension's settings and owned roles.
- Persistence through the existing safe atomic configuration writes; runtime applies after persistence; a refused or failed write leaves file and runtime unchanged. Tests: injected write failure, concurrent write, crash between write and apply.
- Disabled extensions: no activation, no providers, no background work to read, edit or preview settings; `has_settings` independent of enablement.
- Format 5: agree one schema with EM-002 and the ADR 0065 work before writing it; formats 1 to 4 stay compatible (matrix test).
