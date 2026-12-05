# Writing documentation

Keep documentation in the Docusaurus site. Write for humans: answer the question first, explain only what matters, and link to the canonical source rather than repeating it.

| Content | Location |
|---|---|
| Guides and specifications | `docs/docs/` |
| Architectural decisions | `docs/docs/adr/` |
| Website assets | `docs/static/` |

Use Mermaid for architecture and workflows when it clarifies the explanation. For example, a documentation change follows this path:

```mermaid
flowchart LR
  A[Edit canonical page] --> B[Build and check]
  B --> C[Review]
  C --> D[Publish on main]
```

Keep diagrams focused, include a short explanation, and check readability in both colour themes. Avoid raw logs, repetitive text and unverified claims.

Run `npm run build` from `docs/` before submitting changes when dependencies are available. Review links and rendered diagrams. Do not commit generated output.
