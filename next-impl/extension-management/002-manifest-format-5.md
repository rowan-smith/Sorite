# EM-002 — Manifest format 5 metadata and trusted classification

**Task identifier:** EM-002. **Queue:** extension management, Stage A. **Priority:** P1.

## Objective

Add discovery metadata to the manifest and derive trust from provenance (ADR 0070).

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-001.

## Existing implementation to inspect or reuse

- crates/ide-extensions/src/manifest.rs, install.rs, lib.rs, tests/corpus, tests/manifest_fuzz.rs (existing)

## Functional requirements

- `manifest_version = 5` with `authors`, `categories`, `tags`, `license` (SPDX: first evaluate options, such as an existing maintained crate with a licence, size and maintenance review, or checked display text, and record the choice; write a bespoke parser only if the evaluation shows it is the better option), `repository`, `homepage`, `[compatibility] platforms`, with the bounds in the specification.
- Formats 1 to 4 load unchanged; using a format 5 field in an older format is the existing 'field too new' error.
- Derived `Trust` (Bundled, Official, ThirdParty; Verified reserved) on `ExtensionRecord`, from `Provenance` only.
- `InstallRecord` gains first-seen and last-changed times (serde default for old records).
- Platform mismatch resolves to `Incompatible` with the reason.
- Bundled manifests move to format 5 with categories, tags, licence and repository.

## Architectural and integration requirements

- No duplicate representation: `publisher`, `description`, `version`, `requires` keep their meaning. `ExtensionSource` and `Provenance` overlap is documented; consolidate only if trivial.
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

- Format compatibility matrix 1-5 (each field in each format).
- Fuzz corpus extended with format 5; oversized, malformed and hostile values (javascript: URLs, huge tag lists, bad SPDX).
- Trust cannot be set by any manifest content (a `sorite` publisher in a user folder stays refused).

## Measurable acceptance criteria

- All bundled manifests validate as format 5; old-format fixtures load with identical ids, settings and grants.

## Required documentation and ADR updates

- architecture/extensions.md manifest section; extension-management.md if shapes change.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(002): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-11: extension-specific settings (ADR 0074, accepted 2026-12-11)

- Format 5 also carries the settings additions of ADR 0074 (groups, `visible_when`, slider and step, reorderable lists, `colour`, `colour_sequence`, role binding); EM-004A implements them. Keep one format 5 schema shared with ADR 0065 and ADR 0070.
