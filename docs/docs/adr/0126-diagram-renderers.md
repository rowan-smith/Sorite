# 0126: How diagrams written as text are drawn

- Status: **Proposed**, 2027-01-02. Nothing of it is built.
- Date: 2027-01-02
- Builds on [0044](./0044-native-workbench-and-editor.md) (web views on demand), [0084](./0084-preview-host-arrangement-per-platform.md) (preview host).

## Context

P4E-013 asks for a live preview and an export of diagrams that people write as text: Mermaid, PlantUML and Graphviz. Sorite has no renderer for any of them. Each way needs something the owner decides about: a new library, or a program that is started.

What is known is from the pages of the projects and, for merman 0.14.0, from its packages, read on 2027-01-02. **Nothing was built or run.**

## The ways

| Format | Way | For | Against |
|---|---|---|---|
| Mermaid | [merman](https://docs.rs/crate/merman/latest), a library in Rust | No browser and no JavaScript. 35 kinds of diagrams, among them flowcharts, sequence, class, state and ER. Has limits, a deadline and a way to stop. Without its optional ELK layout, all of its 91 packages have licences that Sorite's list allows, but for three under MPL-2.0 that the list already names as exceptions. Its own packages have no `unsafe` blocks | Young: versions 0.12 to 0.14 came within weeks. Very large, with about a million lines in its own packages, so a full review is not possible. Its text is measured otherwise than in a browser. ELK, which is optional, is under EPL-2.0 and must stay out |
| Mermaid | Mermaid itself in the preview host | The original | The preview host runs no scripts today, and that rule protects the Markdown preview. It would need a second kind of page, and a large JavaScript library in the product |
| Mermaid | A reader and a layout of our own | No dependency. The layout of Architecture can be used in part | A subset that looks different, and work for years to follow the format |
| PlantUML | [PlantUML](https://plantuml.com/download) that the person has, on their Java | The original, and it exists under MIT. Its [`SANDBOX` profile](https://plantuml.com/security) allows no local file and no address | Starts a program for each preview, and needs Java. Without local files, `!include` does not work |
| Graphviz | `dot` that the person has | The original | Starts a program. Different versions draw differently |
| Graphviz | [layout-rs](https://docs.rs/crate/layout-rs/latest) | No program | Last release April 2025, little documentation. Its page does not say which parts of the format it knows |

## Proposal

1. **Mermaid by merman, after a trial.** The trial is outside the product. It answers: does it refuse or end on hostile and very large input; how much does it add to the program; how long does a usual diagram take. The result comes back to the owner before anything is added to the product.
2. **PlantUML and Graphviz by the programs that the person has**, found as other tools are and started only in a trusted folder. PlantUML always runs in its `SANDBOX` profile. This comes after Mermaid, with its own approval, since it starts new programs.
3. **The picture is drawn natively from SVG**, by the library that already draws icons. So no page with scripts is needed. That library is built without text today, and turning its text on is a part of the same approval.
4. **Each format keeps its own reader.** Nothing is forced into the graph of Architecture, as the owner asked.

## Questions for the owner {#questions}

1. May the trial of merman be made?
2. May installed PlantUML and Graphviz be started for a preview, under the rules above? This can wait until Mermaid is done.
