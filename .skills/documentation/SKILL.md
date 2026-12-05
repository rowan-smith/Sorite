---
name: documentation
description: Write or update specifications, guides, ADRs and Docusaurus pages.
---
# documentation

- Put all substantive project documentation under /docs/docs/ (the Docusaurus content root), ADRs under /docs/docs/adr/, and website assets under /docs/static/. Keep root README, legal files, AGENTS.md and skill instructions as operational exceptions, not duplicate documentation.
- Start with the reader's question and answer it early. Use plain English, short paragraphs, descriptive headings and small tables only when useful. Avoid text dumps, exhaustive boilerplate, raw logs, repetitive summaries and speculative feature lists.
- Prefer a small Mermaid diagram when it explains relationships or behaviour better than prose: flowchart for processes and architecture, sequence diagram for interactions, state diagram for lifecycles. Label boundaries and arrows; split crowded diagrams. Include a short textual explanation for accessibility. Do not add diagrams just for decoration.
- Update existing canonical pages before creating new ones. Link related pages and issues; mark proposed, accepted and implemented states separately. Never present unmeasured targets as results.
- Keep examples minimal, runnable where possible and free of secrets. Use relative Markdown links, fenced code blocks and descriptive alt text.
- Run the Docusaurus build from /docs, check links and inspect Mermaid rendering in light/dark themes when possible. Report checks not run. Never commit generated build output.
- Finish with the changed pages and any unresolved decisions, not a copy of the documentation.
