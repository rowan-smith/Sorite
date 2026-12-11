# EM-005B — Bundled extensions Rainbow Brackets and Rainbow Indents

**Task identifier:** EM-005B. **Queue:** extension management, Stage A. **Priority:** P2.

## Objective

Move rainbow brackets into `sorite.rainbow-brackets` and add `sorite.rainbow-indents`, both independently enableable bundled extensions.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (proposed). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-005A.

## Existing implementation to inspect or reuse

- ide-workbench `rainbow_spans`, `editor_host.rs` guides and rainbow tones (native branch); WebView `guides.ts`; `editor.rainbow_brackets`, `editor.indent_guides` settings (existing)

## Functional requirements

- Manifests (format 5): ids `sorite.rainbow-brackets` and `sorite.rainbow-indents`, names Rainbow Brackets and Rainbow Indents, author Sorite (organisation), category `editor` (if accepted with ADR 0073), tags `editor` and `appearance`; bundled shown from provenance.
- Brackets: depth colouring skipping strings and comments via syntax spans; theme roles; `editor.rainbow_brackets = true` migrates to enabled, absent or false stays disabled, old key read as a deprecated alias and never written.
- Indents: depth colouring of guides; spaces, tabs, mixed indentation (visual columns) and language indentation settings; optional active-scope highlight; colour sequence customisable in appearance settings; theme and accessibility aware; independent of brackets; ordinary guides return when disabled if `editor.indent_guides` is on.
- Native rendering of the new kinds and retirement of `rainbow_spans` (native frontend owner); the WebView renders the same core decorations or, if the bridge cost is not justified for a frozen frontend, shows rainbow brackets only from the extension's state with the TS copy kept as is (decision recorded).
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
