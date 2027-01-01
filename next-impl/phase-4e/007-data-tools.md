# P4E-007 — Sorite Data Tools (`sorite.data-tools`)

**Task identifier:** P4E-007. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite Data Tools", supplied by the owner on 2026-12-19 03:32 UTC in the thread "Plan first-party extensions phase". Everything marked *Proposed* is the planner's.

> **State (2027-01-01):** the first part is done: query, convert, compare, made-up data, encodings, hashes and tokens, in `extensions/productivity/data-tools`. Left: XML (formatting, XPath; XSD needs an owner decision on a library; `roxmltree` is in the workspace), a filter for one column and changing fields in the CSV table, a tree that follows the caret, larger files. See the ledger, `#p4e-007-left`.

## Objective

A collection of useful structured-data utilities without needing external websites. The owner expects it to be comparatively straightforward and useful almost every day.

## Extension identity

- Id: `sorite.data-tools`. Display name: Sorite Data Tools. Category (ADR 0070): *Proposed* an existing tools category. Directory (ADR 0078): `/extensions/productivity/data-tools/` (*Proposed*).
- Default enablement: *Proposed* enabled. Workspace enablement: yes.
- Activation: lazy, on a Data Tools command, opening a tool tab, or opening a CSV file in table view.

## Owner requirements

| Tool | Scope |
|---|---|
| JSON | Tree explorer, JSONPath, schema validation |
| XML | XPath, formatting, XSD validation |
| YAML / TOML | Schema intelligence and conversion |
| CSV | Interactive table and filtering |
| JWT | Token decoding and inspection |
| Encoding | Base64, URL encoding and hashing |
| Data Diff | Structural data comparisons |
| Data Generation | Synthetic development fixtures |

**All sensitive data processing stays local unless the user explicitly requests otherwise** (owner).

## Relevant architectural context (reuse, never duplicate)

- JSON and YAML schema support already exists in the editor (schema association, validation, completion, "Schema: download" with consent; standalone OpenAPI 3.0 validation from P4-023). Data Tools reuses that schema engine and registry; it adds the tree explorer, queries and conversion, never a second validator.
- Shared diff view (Phase 3) for Data Diff output; Markdown or table components from the unified UI.
- Formatting through the existing formatter registry where a formatter exists.

## Functional requirements

- **JSON:** tree explorer synced with the editor selection (large files virtualised, bounded); JSONPath query with live results and navigation to matches; schema validation through the existing engine.
- **XML:** XPath query with results and navigation; pretty-print and minify; XSD validation (*Proposed* through a reviewed Rust library; DTD and external entities disabled, no network fetch of schemas without consent).
- **YAML / TOML:** schema intelligence (completion, validation, hover) through the shared schema engine for TOML as well as YAML where a schema is associated; lossless-where-possible conversion between JSON, YAML and TOML with warnings for anything that cannot round-trip (comments, anchors, dates, key order).
- **CSV:** interactive table view of `.csv`/`.tsv` (delimiter and header detection, override), sorting, column filtering, search, and editing that writes back through the document (undo stays in the core); large files paged.
- **JWT:** decode header and payload, show claims with human-readable times and expiry status; signature verification only when the person supplies a key, locally. Tokens are never logged, kept in history or sent anywhere.
- **Encoding:** Base64 (standard and URL-safe), URL encoding, HTML entities (*Proposed*), hex; hashes (MD5, SHA-1 labelled insecure, SHA-256, SHA-512, *Proposed* BLAKE3) of a selection or file.
- **Data Diff:** structural comparison of two JSON, YAML, TOML or XML documents (key-order insensitive, array matching options), shown in the diff view with paths.
- **Data Generation:** synthetic fixtures from a JSON Schema or an example (names, emails, dates, numbers, ids), deterministic with a seed, bounded size; inserted into an editor or saved to a picked file.
- Every tool works on the editor selection, the current file or pasted input, and offers results in a scratch tab without touching the original unless asked.

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. New parsing or query libraries (JSONPath, XPath, XSD, CSV, JWT) need licence, maintenance and size review in dependencies.md and stay inside the extension crate.
- Native tool tabs on the unified UI components; commands in the palette and editor context menu; settings declared (ADR 0074).

## Security and data-integrity requirements

- **Local only:** no network access by any tool; remote schemas only through the existing consented download path.
- Inputs are untrusted: size, depth and time bounds (XML entity expansion disabled, JSONPath and XPath evaluation cancellable and bounded).
- JWTs, keys and pasted secrets are not persisted, logged, put in AI context or local history scratch without an explicit choice.
- Edits go through the document model; nothing rewrites files silently.

## Exclusions and scope boundaries

- No cloud converters or uploads. No database import or export (database tooling stays gated, P4-028/029). No binary formats in the first delivery (*Proposed* later: Protobuf, MessagePack, Parquet).

## Required automated and manual tests

- Activation, disable-is-dead, workspace enablement, settings round trip.
- Fixtures per tool, including malformed input, very large files (bounds and paging), XML billion-laughs and external-entity attempts refused, conversion round-trip warnings, deterministic generation with a seed.
- No-network sentinel across all tools; JWT never appears in logs or persisted state.

## Measurable acceptance criteria

- Every tool in the owner's table works offline on Linux, macOS and Windows CI.
- A 50 MB JSON file opens in the tree explorer without blocking editing (advisory measurement recorded).
- Disabled: no registrations or caches.

## Required documentation and ADR updates

- Product guide "Data tools" with one section per tool and real screenshots, light and dark.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- Optional extras (HTML entities, BLAKE3, binary formats later).

## Integration amendment — Rainbow CSV, Smart Paste and JSON Schema Studio (2026-12-19)

Owner selected P4E-051, 052 and 059 and requested reuse. *Proposed ownership:* Data Tools retains structured conversion, CSV table/filter and fixture generation; expose only the needed dialect/record offsets, conversion and fixture capabilities through reviewed shared host contracts. Rainbow CSV owns editor projection, Smart Paste consumes conversion capabilities, Schema Studio consumes fixture generation and shared schema validation. No duplicate parsing or validation engines, no direct extension dependencies. Data Tools remains usable when any consumer is disabled.
