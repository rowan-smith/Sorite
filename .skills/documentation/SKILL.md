---
name: documentation
description: Write or update specifications, guides, ADRs and Docusaurus pages.
---
# documentation

- Put all substantive project documentation under /docs/docs/ (the Docusaurus content root), ADRs under /docs/docs/adr/, and website assets under /docs/static/. Keep root README, legal files, AGENTS.md and skill instructions as operational exceptions, not duplicate documentation.
- Start with the reader's question and answer it early. Use plain English, short paragraphs, descriptive headings and small tables only when useful. Avoid text dumps, exhaustive boilerplate, raw logs, repetitive summaries and speculative feature lists.
- Prefer a small Mermaid diagram when it explains relationships or behaviour better than prose: flowchart for processes and architecture, sequence diagram for interactions, state diagram for lifecycles. Label boundaries and arrows; split crowded diagrams. Include a short textual explanation for accessibility. Do not add diagrams just for decoration.
- Use native Docusaurus admonitions for important information: `:::note` for context or limitations, `:::tip` for actionable recommendations, `:::info` for prerequisites or status, `:::warning` for meaningful risks or compatibility issues, and `:::danger` for destructive, irreversible or serious security consequences. Include a short title when useful (`:::warning[Data loss]`), blank lines around the body, and closing `:::`. Use sparingly, never for decoration; state the consequence and mitigation for warnings/danger. Do not rely on colour alone or hide critical instructions in collapsed content.
- Use numbered steps for ordered procedures, tables for genuine comparisons, inline code for identifiers, fenced language-labelled examples, and accessible headings/links. Prefer standard Docusaurus Markdown/MDX components to custom widgets or HTML.
- Keep public product pages (home, downloads) under /docs/src/pages/ and engineering documentation under /docs/docs/. Public claims, release availability and platform support must reflect verified project state.
- Update existing canonical pages before creating new ones. Link related pages and issues; mark proposed, accepted and implemented states separately. Never present unmeasured targets as results.
- Keep examples minimal, runnable where possible and free of secrets. Use relative Markdown links, fenced code blocks and descriptive alt text.
- Run the Docusaurus build from /docs, check links and inspect Mermaid rendering in light/dark themes when possible. Report checks not run. Never commit generated build output.
- Finish with the changed pages and any unresolved decisions, not a copy of the documentation.
- Platform specifications live under /docs/docs/architecture/platform/, plans under /docs/docs/roadmap/, queues under /next-impl/<queue>/ with a README giving order and dependencies. A package file uses the headings its queue defines; the platform-foundations queue uses: Objective and rationale, Prerequisites, Scope and affected components, Architectural changes, Implementation requirements, Migration and compatibility, Security and performance requirements, Required tests and benchmarks, Acceptance criteria, Explicit non-goals, Completion and validation.
- User-facing features need product documentation as well as engineering records: follow /docs/docs/development/product-documentation.md (what, why, where, steps, shortcuts, settings, examples, languages/platforms, limits, real native-app screenshots under /docs/static/img/, organised by developer workflow). Every phase's acceptance includes a documentation pass and a Documentation row in its trace.
- New pages under Architecture or Roadmap must be added to /docs/sidebars.js. In MDX keep angle brackets and braces inside code spans or fences.
