# P4-006 — Symbol, declaration and reference indexes

**Task identifier:** P4-006. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Provide workspace-wide symbol and declaration lookup without a running language server, and a reference index that combines provider facts with clearly labelled approximate matches.

## Relevant architectural context

Phase 4 spec 3.2 and 3.3. Language servers keep their own indexes; Sorite must not rebuild a compiler. The shared index holds what is cheap and broadly useful (declarations from syntax trees, provider-exported facts where a provider offers an export) and delegates the rest to live queries.

## Dependencies and prerequisites

P4-002, P4-004.

## Existing implementation to inspect or reuse

ide-languages syntax (Tree-sitter grammars and queries), symbols.rs workspace symbol search, outline from Phase 3 012; provider tiers from P4-002.

## Functional requirements

- A syntactic declaration index per supported grammar from tag queries: name, kind, container, location, visibility where the syntax shows it; confidence class approximate.
- Ingestion of provider-exported facts where a provider supports an export format or batch query, stored with provider version and project generation; confidence class authoritative.
- A reference index limited to what can be justified: provider-exported references where available, otherwise candidate occurrences by identifier, labelled textual.
- Query API that merges live provider answers, indexed facts and approximations, de-duplicated, each result carrying its class.
- Workspace symbol search works before any server starts and upgrades as servers answer.

## Architectural and integration requirements

- Grammar tag queries are data contributed by language modules.
- The index never claims authority it does not have; consumers must show the class.
- No duplicate of a server's own index is stored unless a measured benefit is recorded.

## Performance and resource requirements

- Memory and disk per thousand declarations recorded on the corpus.
- Opening a symbol search starts no language server.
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

- No cross-project resolution (P4-011).
- No new grammars.

## Required automated and manual tests

- Golden tests per grammar.
- Merge and de-duplication with conflicting sources.
- Stale provider facts after a project generation change.
- Real rust-analyzer, C# and Pyright runs for the live path.

## Measurable acceptance criteria

- Symbol search on the corpus returns declarations with no server running, labelled approximate.
- A provider-exported fact is never shown after its generation is invalid.

## Required documentation and ADR updates

- architecture/indexing.md and languages.md.
- Compatibility matrices: symbol index row per language.

## Known risks and limitations

- Syntactic declarations miss macro- and generator-produced symbols; this is stated in the UI text and the matrices.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, unit-testing, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-006 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(006): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Indexing foundation (001–006): storage choice, coordinator behaviour under load, correctness of invalidation and measured cost on the corpus. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the classes and types, symbols and methods categories of Search Everywhere (U5).** They work without a running language server; approximate matches are labelled.
