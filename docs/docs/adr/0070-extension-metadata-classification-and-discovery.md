# 0070: Extension metadata, trusted classification and discovery

- Status: Accepted by the owner on 2026-12-11 with the amendments below. Before: Proposed (2026-12-11).
- Date: 2026-12-11
- Builds on [0005](./0005-extension-execution-model.md), [0033](./0033-capability-and-command-contracts.md), [0051](./0051-contribution-registries.md) and [0055](./0055-extension-platform.md); specification: [Extension management](../architecture/platform/extension-management.md); plan: [Extension management and modularity](../roadmap/extension-management.md)

## Context

The owner asked for richer extension discovery: authors, publisher, categories, tags, licence, repository, homepage, compatibility and provenance, with search, filters and `@` expressions in the Extensions view. The manifest (format 4) has `publisher`, `description` and `version` and rejects unknown fields. Provenance exists in the host (`Provenance`, `InstallRecord`) but is shown nowhere. Bundled, official and verified must not be self-declared.

## Decision

1. **Manifest format 5** adds `authors`, `categories`, `tags`, `license` (SPDX), `repository`, `homepage` and `[compatibility] platforms`. All are optional and bounded. Formats 1 to 4 load unchanged; categories are derived from their contributions. No new field duplicates an existing one (`publisher`, `description`, `version`, `requires`, `host.api` keep their meaning).
2. **Trust is derived, never declared.** Bundled comes from `Provenance::BuiltIn`; official = bundled until a signing trust anchor exists; verified is reserved for signing and matches nothing until then. The manifest has no field for any of them.
3. **A closed, versioned category vocabulary** (16 categories plus `other`). Categories and tags are for discovery only and never affect permissions or capabilities.
4. **One query model in `ide-extensions`**: free text plus `@` terms, AND across keys, OR within a key, bounded, pure and frontend-neutral. Chips and the text field are the same state. Frontends render the core's result.
5. **Provenance in the view**: source, digest, first-seen and last-changed times (added to `InstallRecord`), signer (none), grants.

## Alternatives considered

- **Optional fields in format 4.** An older build would reject them anyway (`deny_unknown_fields`); hides the requirement.
- **Self-declared badges or an `official` tag.** Spoofable; rejected by the owner's brief.
- **Free-form categories.** Fragments discovery; tags already give free-form search.
- **Query parsing in each frontend.** Two behaviours; the core already owns the registry.

## Consequences

- Bundled manifests move to format 5 and gain categories; existing ids, settings and grants are unchanged.
- "Verified" stays invisible until signing is approved (P4-035 deferral stands).
- A licence and repository are displayed, never fetched or enforced.

## Validation

EM-002 (format 5, migration matrix, fuzz corpus), EM-003 (vocabulary, query parser property tests), EM-004 (view model), EM-005 (native view, accessibility).

## Owner decisions (2026-12-11)

Accepted with decisions D1 to D9 of the plan. Amendments:

- **Metadata validation.** Avoid unnecessary custom parsers and dependencies: EM-002 evaluates SPDX validation options (for example an existing maintained crate, or storing the expression as checked display text) and records the choice before any bespoke parser is written.
- **Shared query model.** Authors, publishers, categories and tags are searchable and sortable through the one core query model.
- **Provenance-derived trust.** Bundled, official and verified stay derived from provenance; no manifest field or tag can set them.
- **Frontends.** Both supported frontends use the same authoritative contracts; neither keeps its own filtering.

Addition (2026-12-11, with ADR 0073): the owner approved the category `editor` for editor enhancements. Categories and tags stay separate from provenance-derived trust.
