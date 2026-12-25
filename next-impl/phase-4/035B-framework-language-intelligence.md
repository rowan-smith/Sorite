# P4-035B: framework templates and further inspectors (proposed)

- Status: **proposed, not placed.** Carried from P4-020 to P4-022 and P4-035. Not part of the implementation order until the owner places it.
- Depends on: P4-035 (contract 3.35), ADR 0109, and P4H-012 for any new grammar.

## Why it is separate

P4-035 opened the contribution points these features need. Each feature is language intelligence of its own, with a grammar, a second server or a compiler behind it, and none is a gap in the extension API.

## Scope

1. **Angular and Vue templates.** An HTML or Vue document language, component and binding facts inside templates, and forwarding to the TypeScript server or the frameworks' own language servers. Needs a grammar (binary size: P4H-012) and a measured choice of server.
2. **Inspectors, with the certainty labels of P4-020**, each on the shared inspector contract of the LINQ Inspector:
   - Java streams, promise and async chains, serialization contracts, OpenAPI links for endpoints;
   - Python generators, decorators, ORM queries and async;
   - Rust iterator pipelines and trait resolution;
   - C++ template instantiation.

## Acceptance

- Each inspector says what the compiler or server answered and what is read from syntax, and never presents the second as the first.
- Nothing runs workspace code. Optional servers follow the discovery-first tool policy.
- Precision is measured on real repositories before a feature is on by default.

## Amendment 2026-12-25: carried from P4-037

- **Value layouts contributed as data.** The debugger's value view has built-in layouts only. Let an extension describe others as data: verified fields only, never a getter, formatter, lazy enumerator or expression ([value view](../../docs/docs/roadmap/phase-4-validation.md#p4-037-values)).
- **Typed settings of a provider**, for example an analyser's own options, with a preview of what changes.
