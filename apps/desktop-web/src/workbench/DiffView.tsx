// Read-only comparisons, side by side or unified. Two kinds:
// - plain: a buffer against another text (compare with saved, local
//   history); @codemirror/merge computes that diff;
// - version control: two sides read by the core, which also computed the
//   hunks (handed to the merge view, so the gutter, the staging and this
//   view agree on every change). Provider actions (Git: Stage, Unstage)
//   apply the chosen lines or the whole file.
// @codemirror/merge is loaded only when a comparison opens. CodeMirror
// draws only visible lines, so large diffs stay cheap to show.
import { EditorState } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
import { useEffect, useRef, useState } from "react";
import type { WireChangeAction, WireSelection } from "../bridge/protocol";
import { type LineSpan, type ReadyComparison, comparisonNotes, hunkRanges, selectionFor, sideSummary } from "./diffModel";

export type DiffSource =
  | {
      kind?: "plain";
      title: string;
      /** Left: the file on disk. */
      disk: string;
      /** Right: the buffer. */
      buffer: string;
      /** What each side shows, when not the file on disk and this editor. */
      labels?: [string, string];
    }
  | { kind: "vcs"; title: string; comparison: ReadyComparison };

const readOnly = [EditorState.readOnly.of(true), EditorView.editable.of(false), lineNumbers()];

interface Props {
  source: DiffSource;
  close(): void;
  /** Run a provider action: `selection` null for the whole file. */
  act?: (action: WireChangeAction, selection: WireSelection | null) => void;
}

function spans(view: EditorView | null): LineSpan[] {
  if (!view) return [];
  const doc = view.state.doc;
  return view.state.selection.ranges.map((r) => {
    const from = doc.lineAt(r.from).number - 1;
    // A selection ending at a line's start does not take that line.
    const end = r.to > r.from && doc.lineAt(r.to).from === r.to ? r.to - 1 : r.to;
    return { from, to: doc.lineAt(end).number - 1, cursor: r.empty };
  });
}

export function DiffView({ source, close, act }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const [error, setError] = useState<string | null>(null);
  const [unified, setUnified] = useState(false);
  const views = useRef<{ a: EditorView | null; b: EditorView | null; next(forward: boolean): void } | null>(null);
  const vcs = source.kind === "vcs" ? source.comparison : null;
  const left = vcs ? (vcs.left.text ?? "") : source.kind === "vcs" ? "" : source.disk;
  const right = vcs ? (vcs.right.text ?? "") : source.kind === "vcs" ? "" : source.buffer;
  const comparable = !vcs || vcs.hunks !== null;
  const same = vcs ? vcs.hunks?.length === 0 && vcs.left.kind === vcs.right.kind : left === right;

  useEffect(() => {
    if (!comparable) return;
    let disposed = false;
    let destroy: (() => void) | null = null;
    void import("@codemirror/merge").then(
      ({ MergeView, unifiedMergeView, Change, goToNextChunk, goToPreviousChunk }) => {
        if (disposed || !host.current) return;
        const diffConfig = vcs?.hunks
          ? { override: () => hunkRanges(left, right, vcs.hunks!).map(([fa, ta, fb, tb]) => new Change(fa, ta, fb, tb)) }
          : undefined;
        if (unified) {
          const view = new EditorView({
            parent: host.current,
            doc: right,
            extensions: [readOnly, unifiedMergeView({ original: left, mergeControls: false, gutter: true, ...(diffConfig ? { diffConfig } : {}) })],
          });
          views.current = { a: null, b: view, next: (f) => (f ? goToNextChunk : goToPreviousChunk)(view) };
          destroy = () => view.destroy();
        } else {
          const view = new MergeView({
            a: { doc: left, extensions: readOnly },
            b: { doc: right, extensions: readOnly },
            parent: host.current,
            collapseUnchanged: { margin: 3, minSize: 6 },
            gutter: true,
            ...(diffConfig ? { diffConfig } : {}),
          });
          views.current = { a: view.a, b: view.b, next: (f) => (f ? goToNextChunk : goToPreviousChunk)(view.b) };
          destroy = () => view.destroy();
        }
      },
      (err: unknown) => setError(String(err)),
    );
    return () => {
      disposed = true;
      views.current = null;
      destroy?.();
    };
  }, [source, unified, comparable, left, right, vcs]);

  const labels = vcs ? [vcs.left.label, vcs.right.label] : source.kind === "vcs" ? ["", ""] : (source.labels ?? ["on disk", "this editor"]);
  const notes = vcs ? comparisonNotes(vcs) : [];
  const summaries = vcs ? [sideSummary(vcs.left), sideSummary(vcs.right)].filter((s): s is string => s !== null) : [];
  const runPartial = (action: WireChangeAction) => {
    if (!vcs?.hunks) return;
    const v = views.current;
    const selection = selectionFor(vcs.hunks, spans(v?.a ?? null), spans(v?.b ?? null));
    if (!selection) {
      setError("Put the cursor on a change, or select lines of changes, first.");
      return;
    }
    setError(null);
    act?.(action, selection);
  };
  return (
    <section
      className="diff-view"
      role="dialog"
      aria-modal="true"
      aria-label={source.title}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          close();
        } else if (e.key === "F5" && e.altKey) {
          e.preventDefault();
          views.current?.next(!e.shiftKey);
        }
      }}
    >
      <header>
        <span>{source.title}</span>
        <span className="muted">
          Left: {labels[0]}. Right: {labels[1]}.{same ? " They are the same." : ""}
        </span>
        {comparable && (
          <>
            <button type="button" onClick={() => views.current?.next(false)} title="Previous change (Shift+Alt+F5)">
              Previous
            </button>
            <button type="button" onClick={() => views.current?.next(true)} title="Next change (Alt+F5)">
              Next
            </button>
            <button type="button" aria-pressed={unified} onClick={() => setUnified((u) => !u)}>
              {unified ? "Side by Side" : "Unified"}
            </button>
          </>
        )}
        {vcs?.actions.map((action) => (
          <span key={action.id} className="diff-actions">
            {action.partial && comparable && !vcs.unsaved && (
              <button type="button" onClick={() => runPartial(action)} title={`${action.label} the change at the cursor, or the selected lines`}>
                {action.label} Selection
              </button>
            )}
            <button type="button" onClick={() => act?.(action, null)}>
              {action.label} File
            </button>
          </span>
        ))}
        <button type="button" autoFocus onClick={close}>
          Close
        </button>
      </header>
      {(notes.length > 0 || summaries.length > 0 || (vcs?.unsaved && vcs.actions.length > 0)) && (
        <div className="diff-notes" role="note">
          {summaries.map((s) => (
            <p key={s}>{s}</p>
          ))}
          {notes.map((n) => (
            <p key={n}>{n}</p>
          ))}
          {vcs?.unsaved && vcs.actions.length > 0 && <p>Save the file to stage or unstage parts of it.</p>}
        </div>
      )}
      {error && <p className="muted" role="alert">{error}</p>}
      {comparable ? <div className="diff-body" ref={host} /> : <p className="muted">Nothing to compare line by line.</p>}
    </section>
  );
}
