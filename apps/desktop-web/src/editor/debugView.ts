// What the debugger shows in the editor: the paused line, and the
// prediction's notes at line ends, the lines it says will not run, its
// next line and a certain failure. Lines are the core's (1-based), like
// breakpoints: they are drawn by line number and replaced on each change.
// Every note says "predicted" or "prediction stops" in its text, so the
// meaning never rests on colour.
import { type EditorState, type Range, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, WidgetType } from "@codemirror/view";
import type { WireNoteKind } from "../bridge/generated/contract";

export interface DebugNote {
  line: number;
  text: string;
  kind: WireNoteKind;
}

/** One document's marks (see `debugMarks` in the workbench). */
export interface DebugMarks {
  paused: number | null;
  notes: readonly DebugNote[];
  /** Inclusive line ranges predicted not to run. */
  unreachable: readonly (readonly [number, number])[];
  nextLine: number | null;
  failureLine: number | null;
}

/** Notes drawn per document (the core bounds them too). */
export const MAX_NOTES = 200;
const MAX_NOTE_TEXT = 200;

export const setDebugMarks = StateEffect.define<DebugMarks | null>();

class NoteWidget extends WidgetType {
  constructor(
    readonly text: string,
    readonly kind: WireNoteKind,
  ) {
    super();
  }
  override eq(other: NoteWidget): boolean {
    return other.text === this.text && other.kind === this.kind;
  }
  toDOM(): HTMLElement {
    const span = document.createElement("span");
    span.className = `cm-debug-note cm-debug-note-${this.kind}`;
    span.textContent = this.text;
    return span;
  }
  override ignoreEvent(): boolean {
    return false;
  }
}

const lineClass = (cls: string, title?: string) =>
  Decoration.line(title ? { class: cls, attributes: { title } } : { class: cls });
const PAUSED = lineClass("cm-debug-paused", "Paused here");
const NEXT = lineClass("cm-debug-next", "Predicted next line");
const FAILURE = lineClass("cm-debug-failure", "Predicted failure");
const UNREACHABLE = lineClass("cm-debug-unreachable", "Predicted not to run");

/** The decorations for `marks` in this text (lines past its end are left out). */
export function debugDecorations(state: EditorState, marks: DebugMarks | null): DecorationSet {
  if (!marks) return Decoration.none;
  const lines = state.doc.lines;
  const ranges: Range<Decoration>[] = [];
  const at = (line: number) => (line >= 1 && line <= lines ? state.doc.line(line) : null);
  const lineMark = (line: number | null, deco: Decoration) => {
    const l = line === null ? null : at(line);
    if (l) ranges.push(deco.range(l.from));
  };
  lineMark(marks.paused, PAUSED);
  if (marks.nextLine !== marks.paused) lineMark(marks.nextLine, NEXT);
  lineMark(marks.failureLine, FAILURE);
  let drawn = 0;
  for (const [first, last] of marks.unreachable) {
    for (let n = Math.max(first, 1); n <= Math.min(last, lines) && drawn < MAX_NOTES; n++, drawn++) {
      lineMark(n, UNREACHABLE);
    }
  }
  // One widget per line: several notes on a line are joined.
  const byLine = new Map<number, DebugNote[]>();
  for (const note of marks.notes.slice(0, MAX_NOTES)) {
    const list = byLine.get(note.line) ?? [];
    list.push(note);
    byLine.set(note.line, list);
  }
  for (const [line, notes] of byLine) {
    const l = at(line);
    if (!l) continue;
    const kind = notes.find((n) => n.kind === "failure")?.kind ?? notes.find((n) => n.kind === "unknown")?.kind ?? "value";
    const text = notes.map((n) => n.text).join("; ").slice(0, MAX_NOTE_TEXT);
    ranges.push(Decoration.widget({ widget: new NoteWidget(text, kind), side: 1 }).range(l.to));
  }
  return Decoration.set(ranges, true);
}

interface DebugField {
  marks: DebugMarks | null;
  set: DecorationSet;
}

export const debugField = StateField.define<DebugField>({
  create: () => ({ marks: null, set: Decoration.none }),
  update(value, tr) {
    for (const e of tr.effects) {
      if (e.is(setDebugMarks)) return { marks: e.value, set: debugDecorations(tr.state, e.value) };
    }
    // Line numbers are the core's: redraw at the same lines after an edit.
    return tr.docChanged ? { marks: value.marks, set: debugDecorations(tr.state, value.marks) } : value;
  },
  provide: (f) => EditorView.decorations.from(f, (v) => v.set),
});

/** Whether two mark sets draw the same thing (skips needless dispatches). */
export function sameMarks(a: DebugMarks | null, b: DebugMarks | null): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
