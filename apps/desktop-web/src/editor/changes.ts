// Change marks in the editor gutter: lines added, modified or deleted
// since the version control base (Git: the index), from hunks the core
// computed. Marks move with edits until the core sends new ones. Clicking
// a mark opens an inline preview of the base's lines with Revert; Alt+F5
// and Shift+Alt+F5 move between changes.
import { type EditorState, type Extension, type Range, RangeSet, StateEffect, StateField, type TransactionSpec } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, GutterMarker, WidgetType, gutter, keymap } from "@codemirror/view";
import type { ChangeMark } from "../workbench/diffModel";

export const setChanges = StateEffect.define<readonly ChangeMark[] | null>();
const openPreview = StateEffect.define<number | null>();

class ChangeMarker extends GutterMarker {
  constructor(readonly mark: ChangeMark) {
    super();
  }
  override eq(other: GutterMarker): boolean {
    return other instanceof ChangeMarker && other.mark === this.mark;
  }
  override toDOM(): Node {
    const el = document.createElement("div");
    el.className = `cm-change-mark cm-change-${this.mark.kind}`;
    const what = this.mark.kind === "added" ? "Added" : this.mark.kind === "deleted" ? "Deleted below" : "Modified";
    el.title = `${what} since ${this.mark.baseLabel}. Click to show the change.`;
    el.setAttribute("aria-label", el.title);
    return el;
  }
}

interface ChangesValue {
  marks: RangeSet<ChangeMarker>;
  /** Position of the line whose preview is open. */
  preview: number | null;
}

function build(state: EditorState, marks: readonly ChangeMark[]): RangeSet<ChangeMarker> {
  const ranges: Range<ChangeMarker>[] = [];
  const lines = state.doc.lines;
  for (const mark of marks) {
    const count = Math.max(mark.lines, 1);
    const marker = new ChangeMarker(mark);
    for (let n = mark.line; n < mark.line + count && n <= lines; n++) ranges.push(marker.range(state.doc.line(n).from));
  }
  return RangeSet.of(ranges, true);
}

export const changesField = StateField.define<ChangesValue>({
  create: () => ({ marks: RangeSet.empty, preview: null }),
  update(value, tr) {
    let { marks, preview } = value;
    if (tr.docChanged) {
      marks = marks.map(tr.changes);
      preview = null;
    }
    for (const e of tr.effects) {
      if (e.is(setChanges)) {
        marks = e.value ? build(tr.state, e.value) : RangeSet.empty;
        preview = null;
      } else if (e.is(openPreview)) preview = e.value;
    }
    return marks === value.marks && preview === value.preview ? value : { marks, preview };
  },
});

/** The mark on the line at `pos`, with its first line's position. */
function markAt(state: EditorState, pos: number): { mark: ChangeMark; from: number } | null {
  const line = state.doc.lineAt(pos);
  let found: { mark: ChangeMark; from: number } | null = null;
  state.field(changesField).marks.between(line.from, line.from, (from, _to, marker) => {
    found = { mark: marker.mark, from };
    return false;
  });
  if (!found) return null;
  const { mark } = found as { mark: ChangeMark; from: number };
  // The first line of the mark (marks cover consecutive lines).
  let first = line.number;
  while (first > 1) {
    let same = false;
    state.field(changesField).marks.between(state.doc.line(first - 1).from, state.doc.line(first - 1).from, (_f, _t, m) => {
      same = m.mark === mark;
      return false;
    });
    if (!same) break;
    first--;
  }
  return { mark, from: state.doc.line(first).from };
}

/** The edit that replaces a change's lines with the base's (an ordinary
 * edit: undo restores it), or null when no change is at `pos`. */
export function revertSpec(state: EditorState, pos: number): TransactionSpec | null {
  const found = markAt(state, pos);
  if (!found) return null;
  const { mark } = found;
  const doc = state.doc;
  const first = doc.lineAt(found.from).number;
  const base = mark.base.join("\n");
  const done = { effects: openPreview.of(null), userEvent: "input.revert" };
  if (mark.kind === "deleted") {
    // The deleted lines sat below this line (above it at the very top).
    const insert = mark.above ? `${base}\n` : `\n${base}`;
    return { changes: { from: mark.above ? 0 : doc.line(first).to, insert }, ...done };
  }
  const last = Math.min(first + mark.lines - 1, doc.lines);
  const from = doc.line(first).from;
  const to = doc.line(last).to;
  if (mark.kind === "added") {
    // Remove the lines with one line break.
    if (last < doc.lines) return { changes: { from, to: doc.line(last + 1).from }, ...done };
    return { changes: { from: first > 1 ? doc.line(first - 1).to : from, to }, ...done };
  }
  return { changes: { from, to, insert: base }, ...done };
}

export function revertChange(view: EditorView, pos: number): boolean {
  const spec = revertSpec(view.state, pos);
  if (spec) view.dispatch(spec);
  return spec !== null;
}

/** Positions of the first line of each change, in order. */
export function changeStarts(state: EditorState): number[] {
  const starts: number[] = [];
  let last: ChangeMark | null = null;
  state.field(changesField).marks.between(0, state.doc.length, (from, _to, m) => {
    if (m.mark !== last) starts.push(from);
    last = m.mark;
  });
  return starts;
}

class PreviewWidget extends WidgetType {
  constructor(readonly mark: ChangeMark, readonly pos: number) {
    super();
  }
  override eq(other: PreviewWidget): boolean {
    return other.mark === this.mark && other.pos === this.pos;
  }
  toDOM(view: EditorView): HTMLElement {
    const box = document.createElement("div");
    box.className = "cm-change-preview";
    box.setAttribute("role", "region");
    box.setAttribute("aria-label", `Change since ${this.mark.baseLabel}`);
    const head = document.createElement("div");
    head.className = "cm-change-preview-head";
    const title = document.createElement("span");
    title.textContent =
      this.mark.kind === "added" ? `Added since ${this.mark.baseLabel}` : `${this.mark.baseLabel} had:`;
    head.append(title);
    const button = (label: string, run: () => void) => {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = label;
      b.addEventListener("mousedown", (e) => e.preventDefault());
      b.addEventListener("click", run);
      head.append(b);
    };
    button("Revert", () => revertChange(view, this.pos));
    button("Close", () => view.dispatch({ effects: openPreview.of(null) }));
    box.append(head);
    if (this.mark.base.length > 0) {
      const pre = document.createElement("pre");
      pre.className = "cm-change-preview-base";
      pre.textContent = this.mark.base.join("\n");
      box.append(pre);
    }
    return box;
  }
  override ignoreEvent(): boolean {
    return true;
  }
}

const previewDecorations = EditorView.decorations.compute([changesField], (state): DecorationSet => {
  const { preview } = state.field(changesField);
  if (preview === null || preview > state.doc.length) return Decoration.none;
  const found = markAt(state, preview);
  if (!found) return Decoration.none;
  const first = state.doc.lineAt(found.from).number;
  const last = Math.min(first + Math.max(found.mark.lines, 1) - 1, state.doc.lines);
  const widget = Decoration.widget({ widget: new PreviewWidget(found.mark, found.from), block: true, side: 1 });
  return Decoration.set([widget.range(state.doc.line(last).to)]);
});

/** Move the cursor to the next (or previous) change, wrapping around. */
export function gotoChange(view: EditorView, forward: boolean): boolean {
  const starts = changeStarts(view.state);
  if (starts.length === 0) return false;
  const here = view.state.doc.lineAt(view.state.selection.main.head).from;
  const target = forward ? (starts.find((p) => p > here) ?? starts[0]!) : ([...starts].reverse().find((p) => p < here) ?? starts[starts.length - 1]!);
  view.dispatch({ selection: { anchor: target }, effects: [EditorView.scrollIntoView(target, { y: "center" }), openPreview.of(target)] });
  return true;
}

/** The gutter, preview and keys. */
export function changeGutter(): Extension {
  return [
    changesField,
    previewDecorations,
    gutter({
      class: "cm-change-gutter",
      markers: (view) => view.state.field(changesField).marks,
      domEventHandlers: {
        mousedown(view, line) {
          const found = markAt(view.state, line.from);
          if (!found) return false;
          const open = view.state.field(changesField).preview;
          view.dispatch({ effects: openPreview.of(open === found.from ? null : found.from) });
          return true;
        },
      },
    }),
    keymap.of([
      { key: "Alt-F5", run: (v) => gotoChange(v, true) },
      { key: "Shift-Alt-F5", run: (v) => gotoChange(v, false) },
      { key: "Escape", run: (v) => (v.state.field(changesField).preview === null ? false : (v.dispatch({ effects: openPreview.of(null) }), true)) },
    ]),
  ];
}
