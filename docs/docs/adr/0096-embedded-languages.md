# 0096: Embedded languages: regions, virtual documents and source mappings

- Status: Proposed (2026-12-16), within P4-023. The owner approved the direction (decision D-4) on 2026-12-16 and asked for this record before any implementation. Nothing is implemented.
- Date: 2026-12-16
- Builds on [0043](./0043-supporting-files-in-the-core.md) (supporting files and Markdown fences), [0052](./0052-core-invalidation-events.md) (invalidations), [0055](./0055-extension-platform.md) (extension platform), [0071](./0071-first-party-functionality-as-bundled-extensions.md), [0072](./0072-extension-deactivation-enablement-and-resource-attribution.md) (deactivation) and [0095](./0095-in-process-language-analysers.md) (in-process analysers, proposed); plan: [Language extensions and engineering inspectors](../roadmap/language-extensions-inspectors.md)

## Context

Code often holds another language inside string literals: SQL passed to a database API, regular expressions passed to `Regex::new` or `re.compile`, JSON and XML in tests, GraphQL in clients, shell commands in scripts. Today Sorite highlights embedded code only inside Markdown. That code is hard-coded in the syntax layer (`markdown_injections`), with bounds on count and size and a cache keyed by content. Nothing else can contribute a region, nothing maps positions between the string and the code it holds, and no language feature other than highlighting reaches embedded code.

The owner asked for one reusable contract. It must support host-language contributions, explicit annotations, semantic API recognition, virtual documents, source mappings, escaping, interpolation and revision-safe edits, and it must reuse the existing language providers. SQL and regular expressions are the first slices.

## Decision

1. **Embedded regions come from three sources, in this order of precedence:**
   1. **Explicit annotations** in the host document, such as `// language=sql`, `# language=regex` or `/* language=json */` on the line before a literal, or `[StringSyntax("Regex")]` on a C# parameter where a semantic provider reports it. An annotation always wins and can also turn detection off (`language=none`).
   2. **Semantic API recognition**: facts from the host language's semantic provider (the P4-002 fact model when available, or a provider-specific answer) saying that a literal flows into a parameter of known kind. Examples are `sqlx::query(…)`, `Regex::new(…)`, `cursor.execute(…)` and `Regex(…)` in .NET.
   3. **Host-language contributions**: a bundled language extension declares syntactic injection rules against its own grammar, as data. A rule is a Tree-sitter query plus a target language and an optional call-name list. These are labelled "syntactic" and are weaker than the two above.

   Content-only guessing ("this string looks like SQL") is not a source. Every region records which source found it, and the UI can say so.
2. **A region becomes a virtual document.** It has its own language id, a revision derived from the host revision, and its **decoded** text: escapes resolved and interpolation holes replaced. The existing providers for that language serve it unchanged: Tree-sitter highlighting, and the in-process analysers of ADR 0095 for diagnostics, outline, completion and formatting. Language servers on virtual documents are deferred, because each needs per-server handling.
3. **A source map is attached to every region:** piecewise offset spans between host text and virtual text. Escapes map one decoded character to several host characters. **Interpolation holes** (`{name}`, `${x}`, `%s`, `$1`) become opaque placeholders with a fixed spelling per target language, such as a bind parameter in SQL. Diagnostics that fall inside a placeholder are dropped, and completion is not offered there. Each host extension supplies its own decoder for its literal kinds (raw, verbatim, escaped, multi-line, concatenated). A literal kind without a decoder is analysed read-only, or not at all.
4. **Edits are revision-safe.** An edit produced for a virtual document (a completion, a formatting or a quick fix) is mapped back through the source map and re-escaped by the host decoder. It is applied to the host only if the host is still at the revision the region was taken from, as one host transaction with one undo step. An edit that would cross a placeholder or a region boundary is refused.
5. **Bounds.**
   - At most a fixed number of regions per document and bytes per region. Regions are computed only for open documents, and highlighting only for the visible range, as the Markdown injection is today.
   - Region results are cached by host revision and region text.
   - A region whose analysis overruns its budget falls back to plain highlighting.
6. **Ownership.**
   - The core owns the region registry, virtual documents, source maps and the generalised injection layer that replaces today's Markdown-specific code. Markdown fences become the first host contribution, with unchanged behaviour.
   - Host-language extensions own their injection rules and literal decoders.
   - Target-language extensions own the intelligence. A regex region uses the regex provider and a SQL region uses `sorite.sql`.
   - Disabling either the host or the target extension removes its regions or their intelligence (ADR 0072), and the literal stays an ordinary string.
7. **Trust and privacy are unchanged.** Nothing in a region is executed. SQL regions never open a connection: connection-bound SQL stays with P4-028/029. Regex regions are matched only by the bounded regex inspector of decision D-6, never by the analysis layer.

```mermaid
flowchart LR
  Host[host document<br/>Python, C#, Rust…] --> Find{region sources}
  Find -->|annotation| R[region]
  Find -->|semantic fact| R
  Find -->|host rule| R
  R --> Map[decode escapes,<br/>placeholders for holes]
  Map --> VDoc[virtual document<br/>sql / regex / json]
  VDoc --> Prov[existing providers:<br/>grammar, analysers]
  Prov -->|results mapped back| Host
```

## Alternatives considered

- **Keep injections hard-coded per host in the syntax layer.** Fine for Markdown, but it duplicates rules and gives no route for diagnostics or edits.
- **Language servers with injection support only.** Few servers support it, coverage differs by editor protocol extension, and SQL servers are refused (D-3).
- **Detect embedded languages from string content.** Cheap, but often wrong, and the owner asked not to present guesses as facts.
- **Analyse the raw literal text without decoding.** Positions would look simple, but escapes and interpolation would produce false diagnostics.

## Consequences

- P4-023 delivers the contract and the Markdown migration first, then SQL and regex slices. SQL highlighting inside strings also depends on the outcome of the SQL grammar decision (D-2).
- Host language extensions gain decoders and injection rules as data and pure Rust, with extension-local tests.
- Semantic recognition improves as the P4-002 fact model and P4-020 to P4-022 framework modules land. Until then, annotations and syntactic rules carry the slices.

## Validation

- Source-map property tests: every host position inside a region round-trips. Escapes and placeholders hold for each decoder (raw, verbatim, escaped, multi-line, f-strings, template literals, C# interpolated and raw strings).
- Edit tests: a stale-revision edit is refused, an edit crossing a placeholder is refused, and undo restores the host in one step.
- Markdown fences behave exactly as before (existing tests unchanged).
- Bounds tests: many regions, huge literals, pathological escapes. Measurements of typing latency and memory in a large host file with and without regions (advisory, recorded).

## Owner decision

Direction approved in principle on 2026-12-16 (D-4). This record waits for review; nothing is implemented until it is accepted.
