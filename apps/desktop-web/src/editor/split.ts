// A split: a second view of a document that shares the first view's replica.
// The first view (the leader) owns the DocumentSync that talks to the core.
// The second view (the follower) holds no replica of its own: every change
// on either side is passed to the other at once, so both always show the
// same text, and the follower's edits reach the core through the leader.
// Each view keeps its own selection, scroll position and syntax spans (it
// asks for the lines it shows); diagnostics and find matches are the
// leader's, passed on. Completion and the other language popups stay in the
// leader, whose caret is the core's selection of record.
import { defaultKeymap } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap } from "@codemirror/language";
import { Annotation, EditorState, type Extension, Prec, Transaction, type TransactionSpec } from "@codemirror/state";
import { crosshairCursor, Decoration, drawSelection, EditorView, highlightActiveLine, keymap, lineNumbers, rectangularSelection } from "@codemirror/view";
import type { DocumentTransport } from "../bridge/protocol";
import { type ConvenienceOptions, conveniences } from "./conveniences";
import { diagnosticsField, diagnosticsTooltip, setDiagnostics } from "./diagnostics";
import { matchesField, setMatches } from "./find";
import { indentFolding } from "./folding";
import { setSpans, spanDecorations, spansField } from "./highlight";
import type { DocumentSync } from "./sync";

/** Marks a transaction passed from the other view of a split. */
const mirrored = Annotation.define<boolean>();

const followers = new WeakMap<EditorView, EditorView>();

/** Whether a split follower mirrors this view (it then stays live). */
export function hasFollower(view: EditorView): boolean {
  return followers.has(view);
}

/** Leader side: pass changes, diagnostics and matches to the follower. */
export const leaderMirror: Extension = EditorView.updateListener.of((update) => {
  const follower = followers.get(update.view);
  if (!follower) return;
  for (const tr of update.transactions) {
    if (tr.annotation(mirrored)) continue;
    const effects = tr.effects.filter((e) => e.is(setDiagnostics) || e.is(setMatches));
    if (tr.changes.empty && effects.length === 0) continue;
    const spec: TransactionSpec = { changes: tr.changes, effects, annotations: [mirrored.of(true)] };
    follower.dispatch(spec);
  }
});

function forward(tr: Transaction, leader: EditorView): void {
  const userEvent = tr.annotation(Transaction.userEvent);
  leader.dispatch({
    changes: tr.changes,
    annotations: userEvent ? [mirrored.of(true), Transaction.userEvent.of(userEvent)] : [mirrored.of(true)],
  });
}

export interface Follower {
  view: EditorView;
  destroy(): void;
}

/** Create the second view of a split under `parent`. */
export function createFollower(
  parent: HTMLElement,
  leader: { view: EditorView; sync: DocumentSync },
  transport: DocumentTransport,
  settings: () => ConvenienceOptions,
  readOnly: boolean,
): Follower {
  if (followers.has(leader.view)) throw new Error("the document already has a split");
  let disposed = false;
  let spanTimer: ReturnType<typeof setTimeout> | null = null;
  const requestSpans = () => {
    if (spanTimer || disposed) return;
    spanTimer = setTimeout(() => {
      spanTimer = null;
      const { from, to } = view.viewport;
      const fromLine = view.state.doc.lineAt(from).number - 1;
      const toLine = Math.min(view.state.doc.lineAt(to).number + 1, fromLine + 1000);
      void transport.spans(leader.sync.doc, fromLine, toLine).then((reply) => {
        if (disposed || reply.revision !== leader.sync.confirmedRevision) return;
        // Same text in both views: map through the leader's unconfirmed edits.
        const set = spanDecorations(leader.view.state, reply.spans, leader.sync.confirmedLen);
        if (set) view.dispatch({ effects: setSpans.of(set), annotations: mirrored.of(true) });
      }, () => undefined);
    }, 30);
  };
  const lead = leader.view.state;
  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc: lead.doc,
      extensions: [
        Prec.highest(
          keymap.of([
            { key: "Mod-z", run: () => (leader.sync.undo(), true) },
            { key: "Mod-y", run: () => (leader.sync.redo(), true) },
            { key: "Mod-Shift-z", run: () => (leader.sync.redo(), true) },
            { key: "Mod-s", run: () => (leader.sync.save(), true), preventDefault: true },
          ]),
        ),
        EditorState.allowMultipleSelections.of(true),
        rectangularSelection(),
        crosshairCursor(),
        EditorState.readOnly.of(readOnly),
        conveniences(settings),
        keymap.of([...defaultKeymap, ...foldKeymap]),
        lineNumbers(),
        foldGutter(),
        indentFolding,
        bracketMatching(),
        drawSelection(),
        highlightActiveLine(),
        spansField,
        matchesField,
        diagnosticsField,
        diagnosticsTooltip,
        EditorView.updateListener.of((u) => {
          if (u.viewportChanged || u.docChanged) requestSpans();
        }),
        EditorView.clipboardInputFilter.of((text) => text.replace(/\r\n/g, "\n")),
      ],
    }),
    dispatchTransactions(trs, v) {
      v.update(trs);
      for (const tr of trs) if (!tr.changes.empty && !tr.annotation(mirrored)) forward(tr, leader.view);
    },
  });
  view.dispatch({
    effects: [
      setDiagnostics.of(lead.field(diagnosticsField, false)?.items ?? []),
      setMatches.of(lead.field(matchesField, false) ?? Decoration.none),
      setSpans.of(lead.field(spansField, false) ?? Decoration.none),
    ],
    annotations: mirrored.of(true),
  });
  followers.set(leader.view, view);
  requestSpans();
  return {
    view,
    destroy() {
      disposed = true;
      if (spanTimer) clearTimeout(spanTimer);
      followers.delete(leader.view);
      view.destroy();
    },
  };
}
