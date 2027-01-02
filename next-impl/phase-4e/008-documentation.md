# P4E-008 — Sorite Documentation (`sorite.documentation`)

**Task identifier:** P4E-008. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite Documentation", supplied by the owner on 2026-12-19 03:32 UTC in the thread "Plan first-party extensions phase". Everything marked *Proposed* is the planner's.

> **State (2027-01-02):** the first part is done: broken links, missing and unfitting documentation, signatures that changed after it, decision records, and changelogs, in `ide-core` and `ide-languages`. Left: AsciiDoc, previews of OpenAPI documentation, going between documentation and symbols, findings in the editor, web links. See the ledger, `#p4e-008-left`.

## Objective

Go beyond basic Markdown preview: keep documentation correct, connected to code and complete. Example the owner gave: identify when a method signature changes but its documentation has not been updated.

## Extension identity

- Id: `sorite.documentation`. Display name: Sorite Documentation. Category (ADR 0070): *Proposed* an existing tools or languages category. Directory (ADR 0078): `/extensions/tools/documentation/` (*Proposed*).
- Default enablement: *Proposed* enabled. Workspace enablement: yes.
- Activation: lazy, on opening a documentation file, the Documentation tool window or a documentation command; inspections run only where inspections are enabled.

## Owner requirements

- Markdown, AsciiDoc and documentation previews.
- Broken documentation link detection.
- Missing or outdated API documentation detection (including a changed signature with unchanged documentation).
- Documentation-to-symbol navigation.
- Architecture decision record management.
- Changelog generation from Git history.
- Documentation coverage reports.
- OpenAPI documentation previews.

## Relevant architectural context (reuse, never duplicate)

- The Markdown preview is a bundled extension, enabled by default (ADR 0073 owner decisions), rendered through the native preview host (NF-021, ADR 0084); the Documentation tool window and safe rendering rules come from Phase 3 034 (ADR 0089 decision 6: raw HTML escaped, images not loaded, links resolved only inside open folders, web pages only on request). *Proposed:* `sorite.documentation` extends these; the existing Markdown preview stays its own extension or is folded in, by owner decision. One renderer, one preview host.
- Symbol documentation from language providers (hover, doc comments) and the fact model; code evolution and Git history (P4-032, VCS provider) for staleness; inspections framework (P4-016).
- OpenAPI previews are owned by Sorite OpenAPI (P4E-017, owner specification 2026-12-19); this extension shows them through that extension's host contracts and the shared preview host, and adds none of its own.

## Functional requirements

- **Previews:** Markdown (existing), AsciiDoc (*Proposed* through a reviewed Rust renderer or the AsciiDoc toolchain via the toolchain service with consent; no Ruby or JS runtime embedded), and OpenAPI documentation (operations, schemas, examples) through the preview host. Caret-follow and link navigation as the Markdown preview already does.
- **Broken links:** relative file links, heading anchors, reference-style links and links to symbols, checked across the workspace as inspections; external URLs checked only on explicit request with consent, bounded.
- **Documentation-to-symbol navigation:** symbol references in docs (code spans, doc-comment cross-references such as `[`Type::method`]`, `<see cref>`, `{@link}`, Sphinx roles) resolve to symbols through provider facts; and from a symbol to the docs that mention it.
- **Missing and outdated API docs:** public API without documentation, per ecosystem conventions; parameters documented that no longer exist or exist but are undocumented; **signature changed in Git history after its documentation last changed**, labelled with confidence and the commits involved (uses P4-032).
- **ADR management:** detect the ADR folder and template (for example adr-tools or MADR layouts, or `docs/docs/adr` as Sorite uses), create a new ADR with the next number, list ADRs with status, supersede and link; index updated through a reviewed proposal.
- **Changelog generation:** from Git history between two revisions or tags, grouped by Conventional Commits types where used, otherwise by date; output inserted as a proposal into `CHANGELOG.md` (Keep a Changelog layout *Proposed*), never committed automatically.
- **Coverage reports:** documented versus public symbols per project and module, with drill-down to the missing items; recorded figures carry the revision they were computed at; no composite score.

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. Renderers and parsers reviewed in dependencies.md.
- Native views and the existing preview host; settings declared (ADR 0074).

## Security and data-integrity requirements

- Preview rendering keeps ADR 0089 and ADR 0084 rules: no scripts, no remote images by default, no automatic network access.
- External link checks only on explicit request, HTTPS, bounded, with consent; never sends workspace content.
- File changes (ADR index, changelog) are reviewed proposals.

## Exclusions and scope boundaries

- No documentation site generation or publishing. No AI-written documentation in this package (AI features may later use its findings through existing tools).

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip.
- Broken-link, symbol-reference and missing-doc fixtures per ecosystem; outdated-doc fixture from a scripted Git history (signature changed, doc unchanged).
- ADR creation, numbering and supersede on a fixture repository; changelog generation on scripted history.
- Preview safety: scripts, remote images and HTML stay inert.

## Measurable acceptance criteria

- In the fixture repository, every broken link and every outdated doc is reported, and none on the clean revision.
- A changed method signature with unchanged documentation is flagged with the commits involved.
- Disabled: no inspections, watchers or caches from the extension.

## Required documentation and ADR updates

- Product guide "Documentation tools" with real screenshots, light and dark.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- Fold the existing Markdown preview extension into `sorite.documentation`, or keep it separate and depend on host contracts only.
- AsciiDoc renderer route.
