// Per-line annotations in the editor gutter (Phase 3 task 009): which
// revision last changed each line, and which lines are only saved
// (uncommitted) or only in the editor (unsaved). The core computes them
// for the buffer revision it names; until it sends new ones, edits clear
// the labels of the lines they touch. Clicking a label shows the revision.
import { type EditorState, type Extension, type Range, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { type EditorView, GutterMarker, gutter } from "@codemirror/view";
import type { AnnotationLabel } from "../workbench/vcsHistoryModel";

export interface AnnotationSet {
  labels: readonly AnnotationLabel[];
  /** Show a revision (by id). */
  open(revision: string): void;
}

export const setAnnotations = StateEffect.define<AnnotationSet | null>();

class AnnotationMarker extends GutterMarker {
  constructor(
    readonly label: AnnotationLabel,
    readonly open: (revision: string) => void,
  ) {
    super();
  }
  override eq(other: GutterMarker): boolean {
    return other instanceof AnnotationMarker && other.label === this.label;
  }
  override toDOM(): Node {
    const el = document.createElement("div");
    el.className = `cm-annotation cm-annotation-${this.label.kind}${this.label.start ? " start" : ""}`;
    el.textContent = this.label.text;
    el.title = this.label.title;
    const revision = this.label.revision;
    if (revision) {
      el.setAttribute("role", "button");
      el.setAttribute("aria-label", `${this.label.title.replace("\n", ": ")}. Show this revision.`);
      el.addEventListener("mousedown", (e) => e.preventDefault());
      el.addEventListener("click", () => this.open(revision.id));
    }
    return el;
  }
}

function build(state: EditorState, set: AnnotationSet): RangeSet<AnnotationMarker> {
  const ranges: Range<AnnotationMarker>[] = [];
  const lines = Math.min(set.labels.length, state.doc.lines);
  for (let n = 1; n <= lines; n++) ranges.push(new AnnotationMarker(set.labels[n - 1]!, set.open).range(state.doc.line(n).from));
  return RangeSet.of(ranges);
}

export const annotationsField = StateField.define<RangeSet<AnnotationMarker> | null>({
  create: () => null,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setAnnotations)) return e.value ? build(tr.state, e.value) : null;
    if (!value || !tr.docChanged) return value;
    // Lines an edit touched lose their label until the core answers.
    let mapped = value.map(tr.changes);
    tr.changes.iterChangedRanges((_fa, _ta, fromB, toB) => {
      const from = tr.state.doc.lineAt(fromB).from;
      const to = tr.state.doc.lineAt(toB).to;
      mapped = mapped.update({ filter: () => false, filterFrom: from, filterTo: to });
    });
    return mapped;
  },
});

/** The annotation gutter (empty and narrow while annotations are off). */
export function annotationGutter(): Extension {
  return [
    annotationsField,
    gutter({
      class: "cm-annotation-gutter",
      markers: (view: EditorView) => view.state.field(annotationsField) ?? RangeSet.empty,
    }),
  ];
}
