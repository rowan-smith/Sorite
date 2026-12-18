# 0095: In-process language analysers for trusted bundled extensions

- Status: Accepted with amendments (2026-12-16). The owner approved the direction (decision D-1) and then accepted this record with the amendments below, which take precedence over the decision text where they differ. SQL is the first implementation.
- Date: 2026-12-16
- Builds on [0043](./0043-supporting-files-in-the-core.md) (supporting files in the core), [0051](./0051-contribution-registries.md) (contribution registries), [0052](./0052-core-invalidation-events.md) (invalidations), [0053](./0053-caller-identity-and-access-classes.md) (access classes), [0054](./0054-subsystem-ownership.md) (subsystems), [0055](./0055-extension-platform.md) (extension platform), [0071](./0071-first-party-functionality-as-bundled-extensions.md), [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md) (deactivation) and [0078](./0078-extension-source-layout.md) (source layout); plan: [Language extensions and engineering inspectors](../roadmap/language-extensions-inspectors.md)

## Context

A language gets diagnostics, outline, folding, completion and formatting in one of two ways today:

- **A language server**, which a bundled or user extension declares and the user installs. This is the only route for an extension.
- **The core's structured service** (ADR 0043), for JSON, JSONC, YAML, TOML, Markdown and line formats. It runs on its own worker, keeps only the newest snapshot per document, checks each result against the document revision, is bounded by `Limits`, and goes quiet when a language server serves the document.

There is no route between the two. SQL needs dialect-aware parsing, diagnostics, statement outline, folding, keyword completion and formatting without a database and without asking the user to install a server. Good Rust libraries exist for this (`sqlparser`, Apache-2.0; `sqlformat`, MIT or Apache-2.0). External SQL servers are refused under decision D-3, because they open database connections on their own. Regular expressions, OpenAPI and embedded languages (ADR 0096) need the same route later.

## Decision

1. **A new provider role, `Analysis`** (contract id `sorite.language.analysis`; as built, its version follows the language provider contract, 3.12, like the other role contracts), in `ide-language-api`. Only compiled-in providers of **trusted bundled extensions** may implement it, and they bind it through their manifest like every other role (`providers.analysis = "sorite.sql/analysis"`). User extensions cannot provide it: there is still no executable extension runtime (P4-036).
2. **The contract is pure and bounded.** An analyser receives one immutable request (language id, document revision, a text snapshot, the resolved settings it declared under ADR 0074, a cancel token and a budget) and returns owned data:
   - `analyse`: diagnostics, outline entries, folding ranges and a small opaque state for later calls, all capped by the host's limits;
   - `complete` (optional): completion items at a position;
   - `format` (optional): edits for a range or the document.

   An analyser reads no file, starts no process, opens no connection and has no callback into the host. Its answers are bounded like every contract result (ADR 0055 contract rules).
3. **The host owns the work: a core subsystem, `analysis`** (ADR 0054). It is modelled on the structured service:
   - one shared worker pool sized by the host, not by analysers;
   - the newest snapshot per document only, so fast typing coalesces;
   - results applied only to the revision they describe;
   - a per-call deadline and a per-document text limit, with a panic or overrun recorded as that analyser's failure and not the host's.

   The subsystem marks `Invalidation::Diagnostics`, `Outline` and `Folds` (ADR 0052) when it publishes.
4. **Lazy activation.** Registering costs nothing beyond the manifest. The analyser is constructed on first use: the first open document of its language, or an explicit command. No work runs for languages with no open document, and nothing polls.
5. **Resource budgets.** Each analyser declares a budget: worker time per call, output items, and retained state bytes per document. The host enforces it, reports usage through the attribution of ADR 0072 (exact for its own state, "shared" for the worker pool), and disables an analyser for the session after repeated overruns, with a notification that names it.
6. **Provider precedence and coexistence with language servers.**
   - For each capability (diagnostics, outline, folding, completion, formatting) and document, a running language server that offers the capability wins, and the analyser goes quiet for it. The core's structured service already behaves this way.
   - The user can invert this per language in settings, for example to keep analyser diagnostics alongside a server's.
   - When both answer, diagnostics are merged and tagged with their source. Outline, folding and formatting come from one provider only.
   - Between two analysers for one language, the one whose extension the user prefers wins. Otherwise the more specific language binding wins, then the bundled order.
7. **Deactivation (ADR 0072).** Disabling the extension first refuses new jobs, then cancels running ones, drops pending snapshots and retained state, and removes what the analyser published. A result that arrives late from an earlier activation generation is discarded. An open document stays open and loses only that analyser's answers.
8. **Structured services later, not now.** The JSON, YAML, TOML and Markdown analysis could become built-in analysers behind this contract. That is considered and left for a separate, measured change, because those services also carry schema validation, quick fixes and Markdown previews that need no extension boundary.

```mermaid
flowchart LR
  Doc[document edit] --> Sub[analysis subsystem]
  Sub -->|newest snapshot, budget, cancel| Pool[worker pool]
  Pool --> A[bundled analyser<br/>e.g. sorite.sql/analysis]
  A -->|bounded results + revision| Sub
  Sub -->|server absent or preferred off| Pub[diagnostics, outline, folds]
  LSP[language server] -->|wins per capability| Pub
```

## Amendments on acceptance (2026-12-16)

These are binding and are implemented before or with the first analyser.

1. **Scope.** The role is for trusted, compiled-in bundled extensions only. The core stays generic and language-independent, and the existing provider architecture is kept: the role is one more `ProviderRole`, bound through the manifest.
2. **Cancellation and explicit limits.** Cancellation is cooperative: every request carries a cancel token and a budget, and an analyser checks them between units of work (statements, lines). The host sets explicit limits and enforces them on every result:
   - input: the largest document text an analyser is given (larger documents are not analysed, and the status says so);
   - output: the most diagnostics, outline entries, folding ranges, completion items and edits per result (a longer result is cut and marked truncated);
   - retained state: see 4;
   - concurrency: at most one job per analyser runs at a time, and at most one newer snapshot per document waits behind it.
3. **Deadlines do not stop code.** A deadline means the host stops waiting and discards the result when it arrives. It does not terminate an in-process computation: a call that ignores its budget keeps its thread until it returns. Nothing in the code or the documentation claims otherwise.
4. **A stalled analyser cannot exhaust the workers.** Each active analyser runs on its own host-owned worker, so it can occupy at most one thread, and a fixed, compiled-in set of analysers bounds the total. A job still running past its deadline marks the analyser **unhealthy**: no further job is scheduled for it until that job returns. Three failures in a session (overruns or panics) disable it for the session, with a notification that names it, until it is re-enabled or the session restarts.
5. **Retained state is host-owned and bounded.** Analysers are stateless between calls apart from immutable configuration. Anything carried from one call to the next is a byte buffer that the analyser returns and the host stores per document and passes back on the next call. The host caps it at the analyser's declared size and drops it when the document closes, the extension is disabled or the cap is exceeded, so the accounting is exact.
6. **Every result is stamped.** The host records the document revision, the settings generation and the analyser's activation generation on each job, and applies a result only if all three are still current.
7. **Deterministic precedence per capability.** For each of diagnostics, outline, folding, completion and formatting, the order is: the user's per-language setting, then a running language server that offers the capability, then the analyser. Diagnostics follow an explicit setting with the values `auto` (server when it offers diagnostics, else analyser), `merge` (both), `server` and `analyser`. Every diagnostic names its source. Outline, folding, completion and formatting come from exactly one provider.
8. **Stale results are removed.** When a language server starts serving a capability, or registers it later, the analyser's published results for that capability are removed. When a server stops or withdraws a capability, the analyser is scheduled again. When the extension is disabled, all of its results, pending jobs and state are dropped (decision 7).
9. **Panic handling is not a sandbox.** A panic in an analyser is caught on its worker and recorded as that call's failure. This is not a security boundary and does not protect against everything a process can suffer: an abort, a stack overflow, memory exhaustion or a call that never returns still affect the whole process. Trust in an analyser comes from review of compiled-in code.
10. **SQL first, and its language stays in its extension.** SQL parsing, dialects, formatting and semantic rules live in `extensions/languages/sql`; the core knows only the contract. Each parser dependency is reviewed before it is added: maintenance, licence, behaviour on malformed input, binary size and resource use, recorded in the plan.
11. **Structured services are not migrated now.** Moving JSON, YAML, TOML and Markdown behind this contract is a separate, measured change that keeps schema validation, previews and current behaviour.

## Amendment: formatting outcome (2026-12-16, contract 3.13)

Approved by the owner after the SQL analyser checkpoint, before the ADR 0096 work. The language provider contract goes from 3.12 to 3.13 because `format` changes signature; only compiled-in bundled analysers implement the role, so no outside implementer breaks.

1. **`format` returns a `FormatOutcome`**, not a list of edits:
   - `Complete { edits }`: everything asked for was formatted;
   - `Partial { edits, skipped }`: some regions were formatted (or were already formatted) and the others left as written; `edits` may be empty;
   - `Unchanged`: already formatted;
   - `Refused { reason, skipped }`: nothing was formatted.

   Cancellation, timeouts and failures stay `AnalysisError`s; the host reports them as outcomes of the call (cancelled, timed out, failed).
2. **Skipped regions are generic and bounded.** A `SkippedRegion` is a byte range and a reason in plain words. `Skipped` lists at most `AnalysisLimits::max_skipped` (100) of them and counts all. No language-specific field enters the shared types; SQL's "statement" is only its reason text.
3. **The host checks every outcome.** Edits as before (no overlap, nothing outside the text, at most `max_edits`). Skipped regions with invalid ranges are dropped from the list, the list is sorted and cut, reasons are clipped. An edit that touches a skipped region refuses the whole outcome, so skipped text stays byte for byte.
4. **Stale outcomes are dropped silently.** An outcome is used only if the document revision, the settings and the activation generation are all unchanged since the call started. A stale outcome, and any notice it would have produced, is dropped. A running call whose text or settings move on is cancelled, since its answer would be dropped anyway; the user can also cancel it (`Ide::cancel_analysis_format`).
5. **One transaction, one notification.** Accepted edits are applied as one undoable transaction ("Format Document"). The outcome is reported through the shared notification service, source `analysis`, one entry per document: a new outcome replaces the previous entry, a complete format removes it, and skipped regions are counted in the entry rather than notified one by one. The entry opens the first skipped region.
6. **Discoverable outcome.** `Ide::analysis_format_report` keeps the last used outcome per document: kind, edits applied, skipped regions as char ranges of the text after the edits, the total, the reason and the revision the ranges hold for. Frontends list skipped regions from it, and later consumers such as AI tools read the same structure (no frontend or AI wiring is part of this amendment).
7. **Regression tests** in `crates/ide-core/tests/analysis.rs` cover complete, partial (byte-for-byte skipped text, one undo step, one notification), unchanged, refused, cancelled, timed out and stale outcomes (an analyser that ignores cancellation, and one that honours it); the contract checks are unit-tested in `ide-language-api`, and SQL's per-statement outcomes in `extensions/languages/sql`.

## Alternatives considered

- **Put SQL into the core's structured service.** Fastest, but language-specific intelligence would live in the core, against ADR 0071, and SQL could not be disabled.
- **Require a language server for every language.** The available SQL servers connect to databases themselves (refused under D-3), and the user would have to install something for basic editing.
- **Analysers that run on the owner thread.** Simpler, but one slow parse would stall typing. The structured service already showed that a worker with coalescing is cheap.
- **An executable extension runtime (WASM, processes).** Out of scope; P4-036 decides it separately. This contract is shaped so a later runtime could host analysers behind the same data types.

## Consequences

- `ide-language-api` gains one role and its data types, and `ide-core` gains one subsystem. Bundled language crates can then ship analysis as pure Rust with extension-local tests.
- `sorite.sql` gets syntax diagnostics per dialect, statement outline, folding, keyword completion and formatting, with coverage stated per dialect from fixtures. MariaDB is "MySQL dialect, approximate" until it has its own fixtures.
- Each analyser adds its library to the binary. Libraries are reviewed for size like grammars (P4H-012).
- Precedence settings add a small surface to the settings catalogue.

## Validation

- Contract tests: bounded results, cancellation, deadline overrun, panic isolation, late results from an older revision and from an older activation generation.
- Subsystem tests: coalescing under fast typing, quiet when a server serves the capability, merge with source tags, disable mid-analysis (ADR 0072 cases), and no thread or memory retained when no document of the language is open.
- `sorite.sql` acceptance: dialect fixtures for PostgreSQL, SQL Server, SQLite and MySQL, a malformed-input corpus, and typing-latency and memory measurements before and after on a large `.sql` file (advisory, recorded).

## Owner decision

Direction approved in principle on 2026-12-16 (D-1). Accepted with the amendments above on 2026-12-16; proceed with SQL as the first implementation. No executable extension runtime, no independent language-server framework and no database execution client follow from this record.
