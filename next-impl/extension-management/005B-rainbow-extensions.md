# EM-005B — Bundled extensions Rainbow Brackets and Rainbow Indents

**Task identifier:** EM-005B. **Queue:** extension management, Stage A. **Priority:** P2.

## Objective

Move rainbow brackets into `sorite.rainbow-brackets` and add `sorite.rainbow-indents`, both independently enableable bundled extensions.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-005A. EM-002 (format 5) for the manifests; if EM-002 has not landed, use format 4 and move to 5 with it.

## Existing implementation to inspect or reuse

- ide-workbench `rainbow_spans`, `editor_host.rs` guides and rainbow tones (native branch); WebView `guides.ts`; `editor.rainbow_brackets`, `editor.indent_guides` settings (existing)

## Functional requirements

- Manifests (format 5): ids `sorite.rainbow-brackets` and `sorite.rainbow-indents`, names Rainbow Brackets and Rainbow Indents, author Sorite (organisation), category `editor` (approved), tags `editor` and `appearance`; bundled shown from provenance.
- Brackets: depth colouring skipping strings and comments via syntax spans; theme roles; legacy `editor.rainbow_brackets` initialises enablement only when no explicit `sorite.rainbow-brackets` preference exists; idempotent; never overrides a later choice; the old key is read as a deprecated alias and never written.
- Indents: depth colouring of guides; spaces, tabs, mixed indentation (visual columns) and language indentation settings; optional active-scope highlight; colour sequence customisable in appearance settings; theme and accessibility aware; independent of brackets; ordinary guides return when disabled if `editor.indent_guides` is on.
- Native rendering of the new kinds and retirement of `rainbow_spans` (native frontend owner); the WebView renders the same core decorations; if keeping its TypeScript copy is justified because the WebView is frozen, it is documented as a transitional exception (gated by the extension's enablement, not maintained or extended, removed at NF-028).
- Appearance settings page for the indent colour sequence in NF-023.

## Architectural and integration requirements

- Generic bracket matching and ordinary guides stay shared editor infrastructure. No process, no runtime.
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

- No executable extension runtime; no marketplace, signing, registry or remote catalogue; no new process boundary.

## Required automated and manual tests

- Bracket depth across strings, comments and lookback; indentation with tabs, spaces and mixed; active scope; migration of the old setting in both directions; 'disabled is dead' for both; independence of the two.

## Measurable acceptance criteria

- Disabling either removes its decorations within one frame and drops its cache; no computation while disabled (measured with the decoration workload).

## Required documentation and ADR updates

- guides/editor.md; architecture/theming.md; settings reference.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(005B): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-11: owner clarifications (ADR 0073 accepted)

- Defaults: both extensions **disabled by default**; independently enableable and disableable; no dependency between them.
- Correctness: no guessed nesting depth; unknown context omits colouring until resolved (EM-005A). Tests also cover mixed indentation and edits before the viewport for indents.
- Appearance: theme nesting roles, user overrides, high-contrast themes, ADR 0065 layering. Disabling either restores ordinary rendering (plain bracket colours; ordinary guides if `editor.indent_guides` is on) and releases its exclusively owned resources (cache, generation).
- Migration tests: legacy true with no explicit preference enables once; an explicit preference (either value) is never changed; running migration twice changes nothing; a later user choice survives restart.
- Performance (advisory, recorded): visible-range decoration time, scrolling latency, editing latency and memory with neither, either and both extensions enabled, against the EM-001 baseline; zero extension-owned work while disabled.

## Amendment 2026-12-11: extension-specific settings (ADR 0074, accepted 2026-12-11)

- Depends also on EM-004A.
- Rainbow Brackets settings: colour sequence bound to `editor.bracketNesting` (reorder, per-colour override, reset to theme defaults); bracket pairs `()`, `[]`, `{}`; unmatched brackets in the error role; live preview on a fixed nested sample.
- Rainbow Indents settings (independent): colour sequence bound to `editor.indentNesting` (reorder, per-colour override, reset to theme defaults); active scope highlight; guide style `line` or `band` and opacity; live preview on a fixed indented sample.
- Theme nesting roles stay the default source of colours; overrides live in the ADR 0065 appearance layer, not in a second store.
- Tests: settings changes reach the active provider without restart and invalidate only its decorations; disabled extensions can be configured without activation.

## Amendment 2026-12-11: owner clarifications (ADR 0074 accepted)

- Both extensions expose fixed six-colour sequences (the six ADR 0073 roles) with editable colours and ordering; reset removes the appearance overrides.
- Previews are host-rendered and work while the extension is disabled.
