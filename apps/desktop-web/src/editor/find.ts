// Search matches from the core, drawn as marks. Like syntax spans they are
// tagged with the core revision they were found in, used only when that is
// the replica's confirmed revision, mapped through unconfirmed local edits,
// and then through later edits by CodeMirror.
import { sendableUpdates } from "@codemirror/collab";
import { type ChangeDesc, type EditorState, type Range, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";

export const setMatches = StateEffect.define<DecorationSet>();

export const matchesField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    let next = value.map(tr.changes);
    for (const e of tr.effects) if (e.is(setMatches)) next = e.value;
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

const matchMark = Decoration.mark({ class: "cm-find-match" });

/** Map confirmed-text ranges to the editor's current text, or null when
 * the replica's confirmed length does not match (an answer for other text). */
export function mapConfirmed(
  state: EditorState,
  ranges: readonly (readonly [number, number])[],
  confirmedLength: number,
): [number, number][] | null {
  let mapping: ChangeDesc | null = null;
  for (const u of sendableUpdates(state)) mapping = mapping ? mapping.composeDesc(u.changes.desc) : u.changes.desc;
  if ((mapping ? mapping.length : state.doc.length) !== confirmedLength) return null;
  const out: [number, number][] = [];
  for (const [from0, to0] of ranges) {
    const from = mapping ? mapping.mapPos(from0, 1) : from0;
    const to = mapping ? mapping.mapPos(to0, -1) : to0;
    if (from < to && to <= state.doc.length) out.push([from, to]);
  }
  return out;
}

export function matchDecorations(ranges: readonly [number, number][]): DecorationSet {
  const marks: Range<Decoration>[] = ranges.map(([from, to]) => matchMark.range(from, to));
  return Decoration.set(marks, true);
}

/** The match to select next from `pos` (wrapping), as the core's find_next. */
export function nextMatch(ranges: readonly [number, number][], from: number, to: number, backwards: boolean): number {
  if (ranges.length === 0) return -1;
  if (backwards) {
    for (let i = ranges.length - 1; i >= 0; i--) if (ranges[i]![1] <= from) return i;
    return ranges.length - 1;
  }
  for (let i = 0; i < ranges.length; i++) {
    const [f, t] = ranges[i]!;
    if (f >= to && !(f === from && t === to)) return i;
  }
  return 0;
}
