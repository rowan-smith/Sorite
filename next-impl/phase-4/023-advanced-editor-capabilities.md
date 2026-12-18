# P4-023 — Advanced editor capabilities

**Task identifier:** P4-023. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Complete the functional editor: structural selection, templates and postfix completion, advanced folding and comparison, large documents and international text, on the authoritative Rust document model.

## Relevant architectural context

Phase 4 spec 9. Multiple carets, rectangular selection, folding and bracket matching already work in the WebView; Phase 3 011 and 012 add line operations, semantic tokens, inlay hints, code lenses, snippets, format on save and sticky scroll. This package delivers only what remains after P4-001's reconciliation. Visual redesign belongs to Phase 5.

## Dependencies and prerequisites

P4-001, P4-013; Phase 3 012.

## Existing implementation to inspect or reuse

apps/desktop-web editor modules and CodeMirror extensions; ide-text; ide-core edit transactions and local history; DiffView and MergePane.

## Functional requirements

- Structural selection: expand and shrink by syntax node, with provider selection ranges where offered.
- Live templates and snippets with user-defined sets; postfix completion where the provider offers it; signature assistance and inline documentation gaps closed.
- Advanced folding (regions, imports, comments, provider ranges) persisted per document.
- Advanced comparison: side-by-side and inline, ignore-whitespace modes, compare with clipboard, with local history and with any revision.
- Split editor correctness: one document, several views, independent selections and scroll, shared undo.
- Large-document mode with stated feature reductions and limits.
- Unicode correctness: grapheme movement, bidirectional text, combining sequences, width; IME composition in every editor input.

## Architectural and integration requirements

- Rust stays the authority for text, revisions and undo; CodeMirror remains a replica without its own history.
- Every new command goes through the single command path.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No visual redesign.
- No binary transport (Phase 4H 005).

## Required automated and manual tests

- Vitest and in-page checks per feature.
- Unicode and IME scripts from the existing keyboard and IME checks, extended.
- Split-view undo and revision property tests.
- Native IME evidence recorded as physical or not available.

## Measurable acceptance criteria

- Each listed capability has a test and a matrix or limitations entry.
- No capability regresses the 2.5H typing budgets on the recorded fixtures, or the difference is explained.

## Required documentation and ADR updates

- guides for editing.
- limitations.md editing section.

## Known risks and limitations

- IME and shaping depend on each platform's web engine; evidence must be per platform.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: end-to-end-testing, accessibility-testing, unit-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-023 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(023): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: editor workspace (U8).** New editor capabilities use the existing popup, gutter and decoration styles.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- **Comment toggling and indentation rules:** a line and block comment command, with comment tokens and indentation rules declared in language contributions (SQL needs `--` and `/* */`).
- **Embedded languages** (owner decision D-4, proposed ADR): an injection contract in the syntax layer generalising today's Markdown-only fences, with identification by explicit annotation, recognised APIs from the semantic provider and language contributions; correct range mapping through escapes, interpolation and revisions. Embedded SQL and regular expressions first; then JSON, XML, HTML/CSS, GraphQL, XPath, shell, PromQL, Cypher, KQL as grammars allow. Completion, diagnostics and formatting inside host strings need the in-process analyser contract (D-1).
- **OpenAPI 3.1** validation needs `$dynamicRef` support in the schema engine (3.0 is delivered).
- **Syntax tree viewer** (Compiler Inspector) once AW-002 tab types exist.

## Amendment (2026-12-16): owner decisions on language extensions and inspectors

Source: [Language extensions and engineering inspectors, section 6a](../../docs/docs/roadmap/language-extensions-inspectors.md#6a-owner-decisions-2026-12-16).

- **D-4:** the embedded-language contract is [ADR 0096](../../docs/docs/adr/0096-embedded-languages.md) (proposed; review before implementation). SQL and regex are the first vertical slices, reusing existing language providers.
- **D-6 (regex):** phase 1 is Rust `regex` matching plus dialect-specific static analysis (structure, captures, backtracking-risk heuristics labelled as such). Phase 2 investigates authoritative matching through each language's runtime or verified compatible implementations. Matching is bounded (time, input, cancellation), isolated and names its engine. Approximate results are never shown as authoritative.

## Amendment (2026-12-16): ADR 0096 accepted

ADR 0096 (embedded languages) was accepted with amendments: canonical UTF-8 byte offsets, non-bijective source maps with affinity, host interpolation kept apart from target parameters, no evaluation of interpolation, provenance on every region, deterministic overlap and bounded nesting, validated literal reconstruction before any edit, one transaction and one undo step, aggregate budgets, and inherited sharing and AI privacy. Order: migrate Markdown fences with unchanged behaviour, then SQL and regex. Semantic API recognition is preferred, and syntactic recognition is labelled. Language servers for virtual documents need a separate review.

## Progress (2026-12-16): ADR 0096 slice 1

The embedded-language contract (`ide_language_api::embedded`) and Markdown are migrated with unchanged highlighting. The golden test is `crates/ide-languages/tests/markdown_injections.rs`. Still to do here: literal decoders, SQL and regex regions, virtual documents with analysers, mapped and validated edits, the aggregate workspace budget, and inherited privacy for virtual documents. The ledger is in [the plan](../../docs/docs/roadmap/language-extensions-inspectors.md#adr-0096-slice-1-contract-and-markdown-2026-12-16).

## Amendment 2026-12-16: Phase 3 037 P2 deferrals (owner approved)

Approved by the owner at the Phase 3 037 final approval (Phase 3 035 optional items, [P2 coverage matrix](../../docs/docs/roadmap/phase-3-validation.md#037-p2)); deferred here, not removed.

**Requirements**

1. **Minimap (optional, off by default).** A scaled overview of the document beside the editor, drawn from the editor's existing layout and decoration data (diagnostics, VCS changes, search hits, selections as markers through the ADR 0073 decoration roles); click and drag to scroll. No work while it is off or hidden; very large documents use a bounded, sampled rendering.
2. **Customisable toolbar (optional).** Toolbar items are registered commands chosen by the person (add, remove, reorder, reset), persisted with the layout; contributed commands follow their contributor's grants; invalid or removed commands drop out with a notice.

**Dependencies:** native editor rendering and decorations (ADR 0073), the unified UI toolbar and layout persistence (Phase 3 035), the command registry.

**Acceptance:** minimap off by default and costing nothing while off (measured, advisory); markers match the editor's decorations; keyboard and screen-reader access for the toolbar editor; layout reset restores the default toolbar; both items native only.

## Progress (2026-12-16): ADR 0096 SQL and regex slices

Done on the contract:
- Rust and Python literal codecs, including Python implicit concatenation.
- Regions from annotations only.
- SQL regions analysed as virtual documents (64 per document, 256 in total), with diagnostics mapped to the host.
- Formatting and completion inside regions, written back through the codec and validated, as one undo step.
- Highlighting of regions in languages with built-in grammars.
- The bundled `sorite.regex` analyser, Rust engine only.

Virtual documents never reach language servers, AI providers or shares.

Still to do in this package:
- Outline inside regions. How embedded symbols nest under host symbols is a frontend decision.
- A command and native UI for formatting a region (NF queue).
- Semantic recognition without annotations (needs the P4-002 fact model).
- Lexical highlighting for SQL and regex (P4-035).
- The other D-6 phases: dialect-specific analysis and authoritative matching for engines other than Rust.
- `+` concatenation and other host languages' codecs (JavaScript, Java, C#, C++).
- Language servers for virtual documents (separate review).

Evidence and measurements are in [the ledger](../../docs/docs/roadmap/language-extensions-inspectors.md#adr-0096-slice-1-contract-and-markdown-2026-12-16).

## Amendment (2026-12-16): ADR 0096 slices accepted

The owner accepted the contract, the Markdown migration and the SQL and regex slices, subject to the final reconciled extended CI. This package is **not** complete.

Two amendments were approved:
- Languages without file types may register when they provide an analyser for embedded use.
- An edit ending at a hidden join stays in its own piece; crossing a join stays refused.

Requirements kept here:
- semantic API recognition (with P4-002);
- literal codecs for JavaScript, Java, C# and C++;
- embedded outlines and nested symbols;
- expression concatenation (with P4-002);
- more regex engines: dialect-specific analysis, and authoritative matching through runtimes or verified ports (D-6; bounded, isolated, engine named);
- aggregate workspace resource and lifecycle verification (with P4H-010).

Delivered since: the "Format Embedded Code" command (`language.formatEmbeddedCode`), in native frontend 307afb0 on the native frontend branch.

Requirements kept elsewhere:
- SQL and regex highlighting: P4-035.
- Database-aware SQL: gated P4-029.
- Deactivation coverage: EM-008 and EM-011.
- External language servers for virtual documents: separately gated.

Rules that stay in force:
- Unsupported regex engines must stay distinguishable from validated expressions.
- SQL diagnostics stay explicitly lexical until full syntax analysis exists.
- Do not add optimisation complexity to region discovery without measured evidence. The measurements in the ledger are the advisory baseline.

The record is in [the ledger](../../docs/docs/roadmap/language-extensions-inspectors.md#adr-0096-acceptance).

## Amendment 2026-12-18: P4-001 reconciliation

Defects carried from Phase 3 to triage here: the status bar shows "Spaces: 4" on a two-space TypeScript file (indentation detection), and the merge editor's marker count needs checking ([limitations](/docs/docs/roadmap/limitations.md#found-while-documenting-2026-12-17)).
