// Inline AI suggestions in the editor. The core decides when to ask (after
// a typing pause, only where the folder opted in) and holds the suggestion
// for one exact document state; the editor draws it as ghost text when it
// still matches the replica's caret, Tab accepts it (the core inserts it as
// one undoable change) and Escape drops it.
import { Prec, type Extension } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import type { WireGhost } from "../bridge/protocol";
import { ghostField, setGhost } from "./decorations";
import { confirmedMapper } from "./find";
import type { DocumentSync } from "./sync";

export interface InlineSource {
  ghost(doc: string): Promise<WireGhost | null>;
  accept(doc: string): Promise<boolean>;
  dismiss(): void;
}

/** Where `ghost` goes in the editor, or null when it no longer fits the
 * replica (another revision, unconfirmed edits that moved it, or the caret
 * is elsewhere). */
export function ghostPosition(
  view: Pick<EditorView, "state">,
  ghost: WireGhost,
  confirmedRevision: string,
  confirmedLength: number,
): number | null {
  if (ghost.revision !== confirmedRevision || !ghost.text) return null;
  const map = confirmedMapper(view.state, confirmedLength);
  if (!map || ghost.at < 0 || ghost.at > confirmedLength) return null;
  const pos = map(ghost.at, 1);
  const sel = view.state.selection;
  if (sel.ranges.length !== 1 || !sel.main.empty || sel.main.head !== pos) return null;
  return pos;
}

export function bindInline(
  doc: string,
  source: InlineSource,
  sync: Pick<DocumentSync, "confirmedRevision" | "confirmedLen" | "settled">,
  view: () => EditorView | null,
): { extensions: Extension; refresh(): void; dispose(): void } {
  let disposed = false;
  let asked = 0;
  const refresh = () => {
    const n = ++asked;
    void source.ghost(doc).then((ghost) => {
      const v = view();
      if (disposed || n !== asked || !v) return;
      const pos = ghost ? ghostPosition(v, ghost, sync.confirmedRevision, sync.confirmedLen) : null;
      const shown = v.state.field(ghostField, false) ?? null;
      if (pos === null || !ghost) {
        if (shown) v.dispatch({ effects: setGhost.of(null) });
        return;
      }
      if (shown && shown.pos === pos && shown.text === ghost.text) return;
      v.dispatch({ effects: setGhost.of({ pos, text: ghost.text }) });
    }, () => undefined);
  };
  const accept = (v: EditorView) => {
    const shown = v.state.field(ghostField, false);
    if (!shown) return false;
    v.dispatch({ effects: setGhost.of(null) });
    // The core inserts at its own caret: let it see every edit first.
    void sync
      .settled()
      .then(() => source.accept(doc))
      .then((done) => done && caretAfter(shown.pos, shown.text))
      .catch(() => undefined);
    return true;
  };
  // The insertion arrives as the core's change; like typing, the caret
  // ends after it (unless the user moved on meanwhile).
  const caretAfter = (pos: number, text: string, tries = 0) => {
    const v = view();
    if (disposed || !v) return;
    const head = v.state.selection.main;
    if (!head.empty || head.head !== pos) return;
    if (v.state.sliceDoc(pos, pos + text.length) === text) {
      v.dispatch({ selection: { anchor: pos + text.length } });
    } else if (tries < 40) {
      setTimeout(() => caretAfter(pos, text, tries + 1), 25);
    }
  };
  const dismiss = (v: EditorView) => {
    if (!v.state.field(ghostField, false)) return false;
    v.dispatch({ effects: setGhost.of(null) });
    source.dismiss();
    return true;
  };
  return {
    extensions: Prec.highest(
      keymap.of([
        { key: "Tab", run: accept },
        { key: "Escape", run: dismiss },
      ]),
    ),
    refresh,
    dispose: () => {
      disposed = true;
    },
  };
}
