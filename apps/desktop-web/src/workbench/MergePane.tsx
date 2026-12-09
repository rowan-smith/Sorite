// The three-way merge editor's pane: the provider-labelled sides above the
// file's own editor, which is the editable result. Conflict blocks are
// taken from the core (the file's current text); every action goes
// through the core, so undo, unsaved-change protection and the staleness
// checks are the editor's and the provider's, not this page's.
import { useEffect, useRef } from "react";
import { EditorState, RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, lineNumbers } from "@codemirror/view";
import type { WireMergeSide, WireReadyMerge } from "../bridge/protocol";
import { blockCounter, mergeTitle, resolveBlocker, sideRange } from "./mergeModel";

const setRange = StateEffect.define<[number, number] | null>();

const rangeField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    for (const e of tr.effects) {
      if (!e.is(setRange)) continue;
      if (!e.value) return Decoration.none;
      const [from, to] = e.value;
      const b = new RangeSetBuilder<Decoration>();
      const doc = tr.state.doc;
      const last = Math.min(Math.max(to, from + 1), doc.lines);
      for (let n = from + 1; n <= last && n <= doc.lines; n++) b.add(doc.line(n).from, doc.line(n).from, Decoration.line({ class: "merge-side-current" }));
      return b.finish();
    }
    return deco;
  },
  provide: (f) => EditorView.decorations.from(f),
});

/** One side, read-only, with the lines of the current conflict marked. */
function SideText({ side, range }: { side: WireMergeSide; range: [number, number] | null }) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  useEffect(() => {
    if (!host.current || side.text === null) return;
    const v = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: side.text,
        extensions: [
          EditorState.readOnly.of(true),
          EditorView.editable.of(false),
          lineNumbers(),
          rangeField,
          EditorView.contentAttributes.of({ "aria-label": `${side.label} (read-only)` }),
        ],
      }),
    });
    view.current = v;
    return () => {
      v.destroy();
      view.current = null;
    };
  }, [side.text, side.label]);
  useEffect(() => {
    const v = view.current;
    if (!v) return;
    const effects: StateEffect<unknown>[] = [setRange.of(range)];
    if (range) {
      const line = Math.min(range[0] + 1, v.state.doc.lines);
      effects.push(EditorView.scrollIntoView(v.state.doc.line(line).from, { y: "start", yMargin: 24 }));
    }
    v.dispatch({ effects });
  }, [range?.[0], range?.[1], side.text]);
  return (
    <section className={`merge-side merge-side-${side.role}`} aria-label={`${side.role}: ${side.label}`}>
      <header title={side.detail ?? undefined}>
        <strong>{side.label}</strong>
        <span className="muted">{side.role === "base" ? "Base" : side.role === "ours" ? "Ours" : "Theirs"}</span>
      </header>
      {side.text === null ? <p className="muted merge-side-note">{side.note ?? "Nothing to show"}</p> : <div ref={host} className="merge-side-text" />}
    </section>
  );
}

export type MergeActions = {
  take(block: number, take: "ours" | "theirs" | "both" | "base"): void;
  step(dir: 1 | -1): void;
  reset(): void;
  resolve(): void;
  close(): void;
};

export function MergePane({ merge, block, dirty, act }: { merge: WireReadyMerge; block: number; dirty: boolean; act: MergeActions }) {
  const current = block >= 0 ? merge.blocks[block] : undefined;
  const blocker = resolveBlocker(merge, dirty);
  const [base, ours, theirs] = ["base", "ours", "theirs"].map((r) => merge.sides.find((s) => s.role === r));
  return (
    <div className="merge-pane" role="region" aria-label="Merge conflict">
      <div className="merge-bar">
        <span className="merge-title" title={merge.path}>
          {mergeTitle(merge)}
        </span>
        <span role="status" className="merge-counter">
          {blockCounter(merge, block)}
        </span>
        <button type="button" onClick={() => act.step(-1)} disabled={merge.blocks.length === 0} aria-label="Previous conflict">
          ↑
        </button>
        <button type="button" onClick={() => act.step(1)} disabled={merge.blocks.length === 0} aria-label="Next conflict">
          ↓
        </button>
        <span className="merge-takes">
          <button type="button" disabled={!current} onClick={() => act.take(block, "ours")} title={ours?.detail ?? undefined}>
            Accept {ours?.label ?? "ours"}
          </button>
          <button type="button" disabled={!current} onClick={() => act.take(block, "theirs")} title={theirs?.detail ?? undefined}>
            Accept {theirs?.label ?? "theirs"}
          </button>
          <button type="button" disabled={!current} onClick={() => act.take(block, "both")}>
            Accept Both
          </button>
          {current?.hasBase && (
            <button type="button" onClick={() => act.take(block, "base")}>
              Accept Base
            </button>
          )}
        </span>
        {merge.canMergeAutomatically && (
          <button type="button" onClick={act.reset} title="Replace the result with the automatic merge (undoable)">
            Merge Automatically
          </button>
        )}
        <button type="button" className="merge-resolve" disabled={blocker !== null} title={blocker ?? "Record the saved result as resolved"} onClick={act.resolve}>
          Mark Resolved
        </button>
        <button type="button" onClick={act.close} aria-label="Close merge editor">
          ×
        </button>
      </div>
      {blocker && <p className="merge-hint muted">{blocker}</p>}
      <div className="merge-sides">
        {[ours, base, theirs].map((s) => (s ? <SideText key={s.role} side={s} range={sideRange(merge, block, s.role as "base" | "ours" | "theirs")} /> : null))}
      </div>
    </div>
  );
}
