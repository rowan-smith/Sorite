# P4E-009 — Sorite Regex playground (`sorite.regex`)

**Task identifier:** P4E-009. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite Regex", supplied by the owner on 2026-12-19 03:32 UTC in the thread "Plan first-party extensions phase". Everything marked *Proposed* is the planner's.

## Status

2027-01-01: the first part is done (ledger: /docs/docs/roadmap/phase-4e-validation.md#p4e-009): Rust's engine, the window, test cases, explanation, opening from code and putting back. **Left:** the engines of other languages, which wait for the owner's answer to the proposed ADR 0121 (/docs/docs/adr/0121-regex-engines-of-other-languages.md); flags that stand as arguments in the code (`re.I`, `RegexOptions`).

## Objective

An interactive regular expression playground that supports the actual regex engines used by the project's language, with their differences in syntax, escaping, captures and matching behaviour.

## Extension identity

- Id: **`sorite.regex` already exists** (`/extensions/languages/regex/`): a bundled, data-only language module that checks regex syntax inside annotated string literals for the Rust engine and, by owner decision D-6, never matches or runs a pattern. *Proposed:* the playground extends this extension rather than creating a second one; the owner's D-6 decision (2026-12-16, /docs/docs/roadmap/language-extensions-inspectors.md) already allows bounded, isolated matching that names its engine, phased Rust first.
- Category stays `languages`; directory unchanged.
- Default enablement: as today (enabled). The playground activates lazily on its command; the syntax module keeps its current activation.

## Owner requirements

- Support the actual regex engines used by the project's language, including differences in syntax, escaping, captures and matching behaviour.
- Live match highlighting, capture groups, substitution previews, explanations, test cases.
- Execution limits to protect against catastrophic backtracking.
- A contextual **Open in Regex Playground** action for regular expressions within source code.

## Relevant architectural context

- Owner decision D-6: first Rust regex matching and dialect-specific static analysis (P4-023), then authoritative matching through each language's runtime or verified compatible implementations; bounded (time, input, cancellation), isolated, names its engine; approximate matching never presented as authoritative.
- Catastrophic backtracking detection (static, heuristic) is planned with the regex package in the inspectors plan.
- Toolchain service and supervised processes for runtime-backed engines; language providers identify regex literals (annotated strings, `Regex::new`, `new Regex`, `re.compile`, JS literals, `Pattern.compile`).

## Functional requirements

- **Engines:** Rust `regex` (in-process, linear time) and, *Proposed*, `fancy-regex` for look-around; .NET, JavaScript (ECMAScript), Python `re`, Java `java.util.regex` and PCRE2 where the project uses them. Each engine is either authoritative (the language's own runtime from the toolchain service, run in a supervised, sandboxed helper process with time, input and memory limits) or a verified compatible implementation; anything else is labelled approximate. The engine and its version are always shown.
- **Playground tab:** pattern, flags per engine, test input (multiple test strings or a file region), live match highlighting, capture groups (numbered and named) per match, substitution preview with the engine's replacement syntax, and a match list.
- **Explanations:** a structural explanation of the pattern from the dialect-specific parser (tokens, groups, quantifiers, classes), noting dialect differences (for example `\d` Unicode behaviour, possessive quantifiers, look-behind support).
- **Escaping:** show and convert the pattern as written in the host language's string literal (raw strings, verbatim strings, JS literals, Java double escaping), and write it back to source through a reviewed edit.
- **Test cases:** saved should-match and should-not-match cases per pattern (*Proposed* stored in a workspace file the person chooses), run on demand and on edit.
- **Backtracking protection:** every match bounded by time, input size and step or memory limits, cancellable; static heuristic warnings for nested quantifiers and overlapping alternations on backtracking engines; a timed-out match is reported as such, never as no match.
- **Open in Regex Playground** from the editor context menu and a code action on recognised regex literals, preselecting the project's engine.

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. Runtime-backed engines run through host process supervision as tools (like test runners), not as an executable extension runtime; their helper scripts are shipped with Sorite, reviewed and fixed, never taken from the workspace.
- Native playground tab on the unified UI components; settings declared (ADR 0074).

## Security and data-integrity requirements

- Runtime-backed matching needs the language runtime from the toolchain service and runs no workspace code; inputs passed by file or pipe, bounded; process killed on limit.
- No network access. Test input pasted by the person stays local and is not persisted unless saved.

## Exclusions and scope boundaries

- No regex-generation by AI in this package. No engines the project does not use unless the person picks them.

## Required automated and manual tests

- Activation, disable-is-dead (helper processes stopped), workspace enablement, settings round trip.
- Cross-engine fixtures showing real behavioural differences (Unicode classes, look-behind, named-group syntax, replacement syntax); results compared with each runtime in the extended tier.
- Catastrophic patterns time out within the limit and are reported as timed out; the editor stays responsive.
- Open in Regex Playground from Rust, C#, Python, JavaScript and Java literals; escaping round trip.

## Measurable acceptance criteria

- For each supported engine, playground results equal the runtime's own results on the fixture set, or the engine is labelled approximate.
- A catastrophic pattern never blocks the UI and is reported as timed out.

## Required documentation and ADR updates

- Product guide "Regex playground" with real screenshots, light and dark; update the regex language page.
- Update /docs/docs/roadmap/language-extensions-inspectors.md D-6 status; proposed ADR (next free number) for runtime-backed matching helpers if it adds a new process kind.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- Extend `sorite.regex` (recommended) rather than a new extension.
- Which engines are authoritative in the first delivery (proposed: Rust in-process, .NET, Python and JavaScript through their runtimes; Java and PCRE2 next).
