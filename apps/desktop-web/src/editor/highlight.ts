// Syntax classes from the core's Tree-sitter, drawn as CodeMirror marks.
// Spans are tagged with the core revision they describe: they are used
// only when that is the replica's confirmed revision, then mapped through
// any unconfirmed local edits. CodeMirror maps them through later edits.
import { sendableUpdates } from "@codemirror/collab";
import { type ChangeDesc, type EditorState, type Range, RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";

export const setSpans = StateEffect.define<DecorationSet>();

/** Spans for the document range `[from, to)` (H05): replaces what was
 * there and keeps the spans outside it, so text scrolled back to, or
 * fetched ahead, is drawn coloured at once. */
export const mergeSpans = StateEffect.define<{ set: DecorationSet; from: number; to: number }>({
  map: (v, changes) => ({ set: v.set.map(changes), from: changes.mapPos(v.from, 1), to: changes.mapPos(v.to, -1) }),
});

export const spansField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    let next = value.map(tr.changes);
    for (const e of tr.effects) {
      if (e.is(setSpans)) next = e.value;
      else if (e.is(mergeSpans)) {
        const add: Range<Decoration>[] = [];
        e.value.set.between(0, tr.state.doc.length, (from, to, deco) => void add.push(deco.range(from, to)));
        next = next.update({ filterFrom: e.value.from, filterTo: e.value.to, filter: () => false, add });
      }
    }
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

const marks = new Map<string, Decoration>();
function mark(key: string): Decoration {
  let m = marks.get(key);
  if (!m) {
    m = Decoration.mark({ class: `tok-${key.replace(/\./g, "-").replace(/[^a-z_-]/gi, "")}` });
    marks.set(key, m);
  }
  return m;
}

/** Decorations for spans in confirmed-text coordinates, mapped to now. */
export function spanDecorations(
  state: EditorState,
  spans: readonly [number, number, string][],
  confirmedLength: number,
): DecorationSet | null {
  let mapping: ChangeDesc | null = null;
  for (const u of sendableUpdates(state)) {
    mapping = mapping ? mapping.composeDesc(u.changes.desc) : u.changes.desc;
  }
  if ((mapping ? mapping.length : state.doc.length) !== confirmedLength) return null;
  const builder = new RangeSetBuilder<Decoration>();
  let last = -1;
  for (const [from0, to0, key] of spans) {
    const from = mapping ? mapping.mapPos(from0, 1) : from0;
    const to = mapping ? mapping.mapPos(to0, -1) : to0;
    if (from >= to || from < last || to > state.doc.length) continue;
    builder.add(from, to, mark(key));
    last = from;
  }
  return builder.finish();
}
