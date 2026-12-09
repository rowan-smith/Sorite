// A read-only comparison of a buffer with its file on disk, side by side.
// @codemirror/merge is loaded only when a comparison opens, so it costs
// nothing at startup.
import { EditorState } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
import { useEffect, useRef, useState } from "react";

export interface DiffSource {
  title: string;
  /** Left: the file on disk. */
  disk: string;
  /** Right: the buffer. */
  buffer: string;
  /** What each side shows, when not the file on disk and this editor. */
  labels?: [string, string];
}

const readOnly = [EditorState.readOnly.of(true), EditorView.editable.of(false), lineNumbers()];

export function DiffView({ source, close }: { source: DiffSource; close(): void }) {
  const host = useRef<HTMLDivElement>(null);
  const [error, setError] = useState<string | null>(null);
  const [same, setSame] = useState(false);
  useEffect(() => {
    let disposed = false;
    let destroy: (() => void) | null = null;
    void import("@codemirror/merge").then(
      ({ MergeView }) => {
        if (disposed || !host.current) return;
        setSame(source.disk === source.buffer);
        const view = new MergeView({
          a: { doc: source.disk, extensions: readOnly },
          b: { doc: source.buffer, extensions: readOnly },
          parent: host.current,
          collapseUnchanged: { margin: 3, minSize: 6 },
          gutter: true,
        });
        destroy = () => view.destroy();
      },
      (err: unknown) => setError(String(err)),
    );
    return () => {
      disposed = true;
      destroy?.();
    };
  }, [source]);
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
        }
      }}
    >
      <header>
        <span>{source.title}</span>
        <span className="muted">
          Left: {source.labels?.[0] ?? "on disk"}. Right: {source.labels?.[1] ?? "this editor"}.{same ? " They are the same." : ""}
        </span>
        <button type="button" autoFocus onClick={close}>
          Close
        </button>
      </header>
      {error ? <p className="muted">Could not load the comparison: {error}</p> : <div className="diff-body" ref={host} />}
    </section>
  );
}
