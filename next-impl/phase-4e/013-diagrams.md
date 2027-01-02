# P4E-013 — Sorite Diagrams (`sorite.diagrams`)

**Task identifier:** P4E-013. **Phase:** Phase 4E — First-party extensions. **Priority:** P2. **Owner idea:** "Sorite Diagrams", supplied by the owner on 2026-12-19 03:34 UTC in the thread "Plan first-party extensions phase". Everything marked *Proposed* is the planner's.

**State (2027-01-02):** waits for the owner. Every way to draw needs a new library or starts a program: [ADR 0126](../../docs/docs/adr/0126-diagram-renderers.md). Nothing is built.

## Objective

Manually authored diagrams as text, with live preview and export, kept separate from the automatically generated graphs of Sorite Architecture (P4E-002).

## Extension identity

- Id: `sorite.diagrams`. Display name: Sorite Diagrams. Category (ADR 0070): *Proposed* an existing tools or languages category. Directory (ADR 0078): `/extensions/tools/diagrams/` (*Proposed*).
- Default enablement: *Proposed* enabled. Workspace enablement: yes.
- Activation: lazy, on opening a diagram file, a fenced diagram block in Markdown preview, or a Diagrams command.

## Owner requirements

- **Separate** manually authored diagrams from the automatically generated graphs in Sorite Architecture.
- Support **Mermaid, PlantUML, Graphviz, sequence diagrams, entity relationship diagrams and C4 architecture models**.
- **Live preview and export.**
- **Reuse graph rendering components where appropriate, without forcing every diagram format into the same internal semantic model.**

## Relevant architectural context (reuse, never duplicate)

- Native preview host (NF-021, ADR 0084) and the Markdown preview extension: diagrams render in the same preview surface, and fenced `mermaid`, `plantuml`, `dot` blocks in Markdown preview render through this extension when it is enabled (*Proposed*; plain code blocks otherwise).
- P4E-002 layout and rendering components (SVG and PNG export, zoom, pan) are reused for formats Sorite lays out itself; each format keeps its own parser and model.
- Toolchain service for external renderers; on-demand WebViews are allowed by ADR 0044 for content that needs a web engine.

## Proposed rendering routes (owner decisions)

| Format | Route options |
|---|---|
| Mermaid (flowchart, sequence, ER, class, state, C4) | Mermaid's JavaScript renderer in an isolated on-demand WebView (no network, no workspace access), or a Rust Mermaid renderer if one is mature enough (evaluate) |
| PlantUML (sequence, class, component, ER, C4-PlantUML) | PlantUML jar on a Java runtime from the toolchain service (licence variant to review; the MIT-licensed distribution preferred), run as a supervised tool with `!include` of remote URLs disabled |
| Graphviz DOT | Graphviz `dot` from the toolchain service, or a Rust layout engine (for example `layout-rs`) for a no-install path, labelled when output differs |
| C4 models | Mermaid C4 and C4-PlantUML; *Proposed* Structurizr DSL later |

## Functional requirements

- Language support for `.mmd`/`.mermaid`, `.puml`/`.plantuml`, `.dot`/`.gv`: highlighting, diagnostics from the renderer mapped to lines, completion of keywords and declared nodes (*Proposed*).
- Live preview beside the editor, debounced, cancellable, with zoom, pan, fit; click an element to jump to its line where the renderer exposes positions.
- Export to SVG and PNG (and PDF where the renderer supports it) to a picked path.
- Diagram blocks in Markdown files rendered in the Markdown preview and the documentation views (P4E-008).
- Templates for sequence, ER and C4 diagrams (*Proposed*).
- Clear separation in the UI: Diagrams never show generated architecture graphs, and Architecture never edits authored diagrams; *Proposed* "Export as Mermaid/DOT" from P4E-002 creates an authored diagram file that the person then owns.

## Architectural and integration requirements

- Bundled, compiled-in pattern; ADR 0078 boundary test. One renderer adapter per format; no shared semantic model forced across formats.
- Native preview surface; WebView use only on demand, isolated, per ADR 0044 and ADR 0084; settings declared (ADR 0074).

## Security and data-integrity requirements

- No network: Mermaid runs with no network access; PlantUML `!include` of URLs and remote sprites refused; Graphviz image references to remote URLs refused.
- Renderers get the diagram text only, never workspace access beyond explicitly included local files inside the workspace.
- External renderers run under the toolchain service with time and memory limits; diagram input bounded.

## Exclusions and scope boundaries

- No diagram-driven code generation, no round-trip from diagram to code, no visual drag-and-drop editor in the first delivery, no automatically generated graphs (those are P4E-002).

## Required automated and manual tests

- Activation, disable-is-dead (WebView and renderer processes released), workspace enablement, settings round trip.
- Fixtures per format and diagram type, including renderer errors mapped to lines.
- No-network sentinels for each route; remote includes refused.
- Markdown preview renders diagram blocks only when the extension is enabled.

## Measurable acceptance criteria

- Each listed format and diagram type previews live and exports SVG and PNG on Linux, macOS and Windows CI, or is labelled unavailable with the missing tool named.
- Disabled: no renderer processes, WebViews or caches.

## Required documentation and ADR updates

- Product guide "Diagrams" with real screenshots, light and dark.
- Proposed ADR (next free number) for diagram renderer routes, if a WebView or external renderer route is chosen.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

## Open owner decisions

- Mermaid route (isolated WebView recommended unless a Rust renderer proves mature).
- PlantUML distribution and Java dependency.
- Graphviz: external `dot` or built-in layout.
