// Snippet tab stops: after a completion inserts a snippet, the core sends
// its stops (each stop lists every place it appears). The editor keeps
// them mapped through edits; Tab and Shift+Tab select the next or previous
// stop (linked places become several selections, so typing edits them
// together), Escape or moving the caret away ends the session, and
// reaching the last stop (the exit) ends it too.

import { EditorSelection, type EditorState, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, keymap } from "@codemirror/view";

export type Stop = readonly (readonly [number, number])[];

interface Session {
  readonly stops: readonly Stop[];
  readonly index: number;
}

/** Start a session at the first stop (null ends it). */
export const setSnippet = StateEffect.define<readonly Stop[] | null>();
const moveTo = StateEffect.define<number>();

function mapStop(stop: Stop, tr: { changes: { mapPos(pos: number, assoc?: number): number } }): Stop {
  return stop.map(([from, to]) => {
    const a = tr.changes.mapPos(from, -1);
    return [a, Math.max(a, tr.changes.mapPos(to, 1))] as const;
  });
}

function inside(stop: Stop, pos: number): boolean {
  return stop.some(([from, to]) => pos >= from && pos <= to);
}

export const snippetField = StateField.define<Session | null>({
  create: () => null,
  update(session, tr) {
    for (const e of tr.effects) {
      if (e.is(setSnippet)) return e.value && e.value.length > 1 ? { stops: e.value, index: 0 } : null;
    }
    if (!session) return null;
    let next = session;
    if (tr.docChanged) next = { ...next, stops: next.stops.map((s) => mapStop(s, tr)) };
    for (const e of tr.effects) {
      if (e.is(moveTo)) next = { ...next, index: e.value };
    }
    // Reaching the exit ends the session.
    if (next.index >= next.stops.length - 1) return null;
    // A caret moved out of the current stop (a click, arrow keys) ends it.
    if (tr.selection && !tr.effects.some((e) => e.is(moveTo))) {
      const current = next.stops[next.index] ?? [];
      if (!tr.state.selection.ranges.every((r) => inside(current, r.head))) return null;
    }
    return next;
  },
  provide: (f) =>
    EditorView.decorations.from(f, (session): DecorationSet => {
      if (!session) return Decoration.none;
      const marks = session.stops
        .slice(0, -1)
        .flatMap((stop) => stop.filter(([a, b]) => b > a).map(([a, b]) => FIELD_MARK.range(a, b)));
      return Decoration.set(marks, true);
    }),
});

const FIELD_MARK = Decoration.mark({ class: "cm-snippet-field" });

/** The transaction spec selecting stop `index` (all its places). */
export function selectStop(state: EditorState, index: number): { selection: EditorSelection; effects: StateEffect<number> } | null {
  const session = state.field(snippetField, false);
  if (!session || index < 0 || index >= session.stops.length) return null;
  const len = state.doc.length;
  const ranges = (session.stops[index] ?? []).map(([from, to]) => EditorSelection.range(Math.min(from, len), Math.min(to, len)));
  if (!ranges.length) return null;
  return { selection: EditorSelection.create(ranges, 0), effects: moveTo.of(index) };
}

const step = (delta: number) => (view: EditorView) => {
  const session = view.state.field(snippetField, false);
  if (!session) return false;
  const spec = selectStop(view.state, Math.max(0, session.index + delta));
  if (!spec) return false;
  view.dispatch({ ...spec, scrollIntoView: true, userEvent: "select" });
  return true;
};

/** Tab stops; the keys run after completion's (which take Tab while a list is open). */
export function snippets(): Extension {
  return [
    snippetField,
    Prec.high(
      keymap.of([
        { key: "Tab", run: step(1) },
        { key: "Shift-Tab", run: step(-1) },
        {
          key: "Escape",
          run: (view) => {
            if (!view.state.field(snippetField, false)) return false;
            view.dispatch({ effects: setSnippet.of(null) });
            return true;
          },
        },
      ]),
    ),
  ];
}
