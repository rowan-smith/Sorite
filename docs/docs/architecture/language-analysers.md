---
title: Language analysers
---

# Language analysers

A language analyser is compiled-in code from a trusted bundled extension. It gives a language diagnostics, an outline, folding, completion and formatting without a language server. It runs inside the IDE process, under limits the core sets ([ADR 0095](../adr/0095-in-process-language-analysers.md)). There are three: SQL (`sorite.sql`), regular expressions (`sorite.regex`) and Dockerfiles (`sorite.container-files`).

:::info Trusted, compiled-in code only
Only bundled extensions can provide an analyser, and their code is reviewed and compiled into Sorite. User extensions cannot, because there is still no executable extension runtime (P4-036).
:::

## How it works

```mermaid
flowchart LR
  Edit[document edit] --> Sub[core analysis subsystem]
  Sub -->|newest text, settings, budget| W[one worker per analyser]
  W --> A[analyser, e.g. sorite.sql/analysis]
  A -->|bounded result| Sub
  Sub -->|stamp still current| Pub[Problems, outline, folding]
```

- **Contract.** The analyser implements `Analyser` from `ide_language_api::analysis`: `analyse`, plus optional `complete` and `format`. It gets the text, the document revision, the extension's own settings and a budget. It returns owned data and reads no file, starts no process and calls nothing back.
- **Binding.** The extension's manifest names it like any other provider role: `providers.analysis = "sorite.sql/analysis"`. The role contract is `sorite.language.analysis`. Its version follows the language provider contract (3.13: formatting returns an outcome).
- **Names and fixes (3.48).** A result can also list `names`: where each is defined and used. Go to Definition and Find References use them if the analyser says `navigation`, and beside a language server too when the caret is on such a name. A server that offers definitions can still have none here: Docker's does so for Dockerfiles. A diagnostic can carry one `fix`, at most 32 edits, which goes through the same review as other quick fixes. A fix with an edit outside the text is dropped whole.
- **Subsystem.** `crates/ide-core/src/analysis.rs` owns the work (ADR 0054). Nothing runs until a document of the language is open. Each analyser has one worker thread, which stops when its last document closes. One job runs at a time per analyser. Only the newest waiting text is kept per document and kind of call.
- **Stamps.** A result is applied only if the document revision, the settings and the analyser's activation are all unchanged since the job started. Completion and formatting also need the caret or text they were asked for. Formatting edits are checked (no overlaps, nothing outside the text, none inside a skipped region) and applied as one undo step.
- **Formatting outcomes.** Formatting answers complete, partial, unchanged or refused; the host adds cancelled, timed out and failed. A partial or refused outcome lists the regions left as written and why (at most 100 listed, all counted). The outcome is reported in one notification per document, which opens the first skipped region, and is kept as `Ide::analysis_format_report` for frontends and other consumers. A stale outcome is dropped without a notice. See the [ADR 0095 amendment](../adr/0095-in-process-language-analysers.md#amendment-formatting-outcome-2026-12-16-contract-313).

## Embedded regions

An analyser also checks code inside string literals of another language, such as SQL in a Rust or Python string ([ADR 0096](../adr/0096-embedded-languages.md)). This happens only when an annotation names the language:

```rust
// language=sql dialect=postgresql
let q = "SELECT id FROM users WHERE name = $1";
```

The host language's `literals` provider decodes the literal (escapes, and interpolation holes as opaque placeholders). These host languages have one:

| Host | Literals decoded | Not decoded yet |
| --- | --- | --- |
| Rust | `"…"`, raw `r#"…"#` | byte and C strings |
| Python | all string forms, f-string fields, implicit concatenation | `+` concatenation |
| JavaScript, TypeScript | `'…'`, `"…"`, template strings (`${…}` as placeholders) | legacy octal escapes |
| Java | `"…"`, text blocks (incidental indentation removed) | |
| C# | `"…"`, `@"…"`, raw `"""…"""`, interpolated `$"…"` and `$@"…"` | interpolated raw strings, `u8` literals |
| C, C++ | `"…"` with an encoding prefix, raw `R"d(…)d"` | adjacent literals joined by the compiler |
 The analyser then sees the decoded text as a virtual document, and its diagnostics come back to the right characters of the host, with source `sql (embedded)`. Content alone never makes a region, and `language=none` turns a literal off.

A region whose language has a built-in grammar (for example `// language=json`) is also highlighted in that language, through the same source map. Host code inside an f-string keeps the literal's colour. A language without a grammar is coloured by its lexer instead ([below](#lexical-highlighting)).

The region's outline (one entry per SQL statement) appears in the Structure view under the innermost host symbol that holds the literal, with the region's language as its detail (`Ide::embedded_outline`, at most 1,000 symbols per document).

Completion inside an annotated literal comes from the region's analyser. Each insertion is written through the host's literal codec and checked before it is offered, so accepting an item never breaks the literal.

## Lexical highlighting {#lexical-highlighting}

A provider with the Analysis role can also have a lexical highlighter (`LanguageProvider::highlighter`, contract 3.32). It is a line scanner of [`sorite.decorations` 2.1](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md) that classifies text as `SyntaxClass` values; the theme's syntax colours draw them. The host uses it only where the language has no grammar, and only for built-in providers.

| Where | How |
|---|---|
| A file | The decorations subsystem, for the visible lines, from its checkpoints and within the budget all decorations share. It draws under every other decoration |
| An annotated literal or a Markdown fence | The syntax worker, over the whole snippet, with the bounds and the cache that grammars have there (64 KiB a snippet). An annotation's `dialect` wins over the setting |

- `sorite.sql/highlight` runs the analyser's own lexer a line at a time. What is open at the end of a line (a comment and its depth, a string, a quoted name, a dollar-quote's tag) and the MySQL client's delimiter carry over. A test compares it with the whole-text lexer on 20,000 generated texts in each dialect.
- `sorite.regex/highlight` colours the marks that common engines share, whatever the engine. It does not say that a pattern is valid.

Turning the extension off removes its colours in both places. Choosing a server over the analyser does not.

## Limits

The host enforces these on every call (`AnalysisLimits::DEFAULT`):

| Limit | Value |
| --- | --- |
| Input | 4 MiB of text; larger documents are not analysed, and the status says so |
| Output | 1,000 diagnostics, 5,000 outline entries and folds, 10,000 names with their uses, 500 completions, 10,000 edits |
| Retained state | the analyser's declared size, at most 256 KiB, held by the host |
| Time | 2 s per call |

:::warning A deadline does not stop code
Past the deadline the host discards the result and marks the analyser unhealthy, and no new job is scheduled for it until the call returns. It cannot stop a computation that ignores its budget. After three failures (timeouts or panics) the analyser is off for the session, and a notice names it. Catching a panic is not a sandbox.
:::

## Precedence

Per language, `[language.<id>] analysis` decides who answers when a language server also runs:

| Value | Diagnostics | Outline, folding, completion, formatting |
| --- | --- | --- |
| `auto` (default) | the server's when it offers them, else the analyser's | the server's when it offers them, else the analyser's |
| `merge` | both, each labelled with its source | as `auto` |
| `server` | the server's only | the server's only |
| `analyser` | the analyser's only | the analyser's only |

When a server starts or stops, or the extension is disabled, the analyser's results are removed or computed again within one tick.

### Per feature {#feature-ownership}

`[language.<id>.features]` decides for one feature and comes before `analysis` (`ide_core::feature_owners`):

| Keys | Values |
| --- | --- |
| `diagnostics`, `completion`, `outline`, `folding`, `formatting` | `auto` (as `analysis` says), `external` (the server, else Sorite), `native` (Sorite only) |
| `inlay_hints`, `semantic_colors`, `code_lenses`, `symbol_highlights` | `auto`, `off` |

- **`native` never falls back.** Without a native form the feature is unavailable and says so.
- **What suppression does.** For requests, the server is not asked. Diagnostics are pushed by most servers, so they are kept and not shown, and come back at once when the choice changes. Neither stops the server's own work, and no saving is claimed.
- **State.** `Ide::feature_states` gives, per feature, who answers now, who else could, and which kind of suppression applies. Settings show that text.
- **Generations.** A change drops results of the former owner; a late answer is refused.
- Defaults are unchanged. No feature is moved to Sorite automatically.

## Regular expressions

`sorite.regex/analysis` (`extensions/languages/regex`) checks patterns in annotated strings (`// language=regex`). The language `regex` has no files of its own, so it is only ever embedded.

- **One engine, named.** Only the Rust `regex` engine is checked, with `regex-syntax`: the parser that engine itself uses, already in the build through `regex`. A pattern is checked when the annotation says `dialect=rust`, or when it has no dialect and sits in a Rust file. Diagnostics start with "Rust regex:".
- **No guesses.** Patterns for Python `re`, JavaScript, PCRE, Java or .NET are not checked: each gets one hint over the whole pattern, `Not checked: the <engine> regex engine is not supported` (code `unchecked-engine`), so it is never mistaken for a pattern that passed. Their rules differ (look-behind, named groups, escapes), so another engine's verdict would be a guess shown as a fact. Checking them needs each runtime or a verified port (decision D-6, P4-023).
- **Never run.** This analyser matches and executes nothing. Nesting is bounded (128 levels), and the core's region limits apply as for any analyser.

### The Regex Playground {#regex-playground}

The [Regex Playground](../guides/regex-playground.md) (P4E-009) is a window of the same extension.

- **The engine** is `ide_lang_regex::play`, which `ide-languages` passes on,: the `regex` crate for matches, groups and replacement, and the syntax tree of `regex-syntax` for the explanation and the notes on other engines. Pure functions; no program is started.
- **The host's side** is `ide_core::regex_play`. A question runs on the background lanes. The last one counts, and stops the one before between two matches. One search cannot be stopped, so its work is bounded instead: compiled size times length of the text.
- **From code and back.** A background job parses the document once, finds the string around the caret, and reads it with the language's own reader of literals ([ADR 0096](../adr/0096-embedded-languages.md)). The way back uses the same source map, and is a change for review.
- **The names of engines** are part of the answer. What Rust's engine does is never shown as what another one would do. Using the others is proposed in [ADR 0121](../adr/0121-regex-engines-of-other-languages.md).

## Dockerfiles {#dockerfiles}

`sorite.container-files/analysis` lives in `extensions/languages/container-files`, with no dependency beyond the shared contracts.

- **One reader for everything.** `parse.rs` splits the text into instructions, with continued lines, the `escape` directive, comments inside an instruction and here-documents. Checks, outline, folds, completion and names all use it. The highlighter reads a line at a time and carries what is open.
- **No grammar was added.** The checks need this reader in any case, so a Tree-sitter grammar would have been a second one, with C code to build and to keep current.
- **Checks** carry the names BuildKit gives its own where the two agree (`StageNameCasing`, `UndefinedArgInFrom`, …), so its documentation applies. They read one text and no image, so they say nothing about what a base image contains.
- **Variables follow stages.** An `ARG` above the first `FROM` counts only in `FROM` lines, until a stage names it again. A stage inherits those of the stage it begins with.

## SQL

`sorite.sql/analysis` lives in `extensions/languages/sql/src/analysis/`. The setting `sorite.sql.dialect` chooses `generic`, `postgresql`, `sqlserver`, `sqlite` or `mysql`.

- **Lexer, not parser.** A dialect-aware lexer finds tokens, statement boundaries and lexical errors: unclosed strings, comments and quoted names, and unbalanced parentheses. It knows the dialects' quoting, comments, string prefixes, parameters (`$1`, `?`, `:name`, `:'name'`, `@name`, sqlcmd `$(name)`), PostgreSQL operators such as `@>` and `#>>`, T-SQL `#temp` names, client command lines, MySQL `DELIMITER` and `BEGIN ... END` blocks. It never reports a syntax error, and its messages start with "Lexical:", so a file without diagnostics is not shown to be valid SQL. Full syntax analysis waits for the parser decision (see the [plan](../roadmap/language-extensions-inspectors.md)).
- **Outline and folding.** The outline has one entry per statement: the object of `CREATE`, `ALTER`, `DROP`, `INSERT`, `UPDATE`, `DELETE` and `MERGE`, or else the first keyword. Multi-line statements, block comments and runs of line comments fold.
- **Completion.** Completion offers keywords of the dialect, in the case being typed. It offers nothing inside strings, comments, quoted names or parameters, and nothing after a `.`. Names of tables and columns need a database connection, which belongs to the gated database packages (P4-028, P4-029).
- **Formatting.** Formatting uses `sqlformat`, one statement at a time. Its output is lexed again, and every token must match the original. A statement that fails the check is left exactly as written and reported as a skipped region with its reason (a partial outcome); when nothing can be formatted, the outcome is a refusal with the first reason. The check also keeps operator tokens and a word before a string touching where they touched, because a blank changes their meaning (`@>` against `@ >`, `db..t`, `_utf8mb4'x'`). Some statements are never formatted:
  - statements with executable comments or optimizer hints (`/*! */`, `/*M! */`, `/*+ */`, `--+`);
  - statements with a backslash client command;
  - statements over 256 KiB, or nested deeper than 32 levels, because sqlformat's output grows with the square of the nesting.

  Client command lines (`GO`, sqlcmd `:setvar` and `!!`, psql `\` commands, SQLite dot-commands) lie between statements and are left as written. Files with a lexical error, with MySQL `DELIMITER`, or that the lexer could not finish are refused whole. A result that cannot be verified is never applied.

:::note What the check catches
On the dialect samples, sqlformat would have split `@@ROWCOUNT`, `0x1F`, `U&'...'` and `E'...'`, padded `[name]` and a string's contents, and reflowed dollar-quoted function bodies. Each of those statements is left unformatted.
:::

The measurements behind these choices, including a comparison with sqlparser and Tree-sitter, are in the [plan's ledger](../roadmap/language-extensions-inspectors.md#sql-analyser-evidence).
