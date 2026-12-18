// The outline view and the breadcrumbs above the editor. Both draw the
// active editor's outline (src/editor/semantics.ts `outlineField`: the
// language server's document symbols, kept in editor positions through
// typing) and navigate by moving the editor's selection; neither asks the
// core for anything itself.
import { useEffect, useReducer } from "react";
import type { EditorHandle } from "../editor/Editor";
import { type OutlineItem, type ShownOutline, outlineField, symbolsAt } from "../editor/semantics";

/** Short labels for LSP symbol kinds (1 file ... 26 type parameter). */
const KINDS = [
  "",
  "file",
  "module",
  "namespace",
  "package",
  "class",
  "method",
  "property",
  "field",
  "constructor",
  "enum",
  "interface",
  "function",
  "variable",
  "constant",
  "string",
  "number",
  "boolean",
  "array",
  "object",
  "key",
  "null",
  "member",
  "struct",
  "event",
  "operator",
  "type param",
];

export function kindLabel(kind: number): string {
  return KINDS[kind] ?? "symbol";
}

function outlineOf(handle: EditorHandle | null): ShownOutline | null {
  return handle?.view.state.field(outlineField, false) ?? null;
}

/** Re-render when a fresh outline arrives for this editor. */
function useOutline(handle: EditorHandle | null): ShownOutline | null {
  const [, bump] = useReducer((n: number) => n + 1, 0);
  useEffect(() => handle?.semantic?.onOutline(bump), [handle]);
  return outlineOf(handle);
}

function go(handle: EditorHandle, item: OutlineItem): void {
  const view = handle.view;
  const at = Math.min(item.nameAt, view.state.doc.length);
  view.dispatch({ selection: { anchor: at }, scrollIntoView: true });
  view.focus();
}

interface Props {
  handle: EditorHandle | null;
  /** Changes with the caret, so the current symbol follows it. */
  caret: readonly [number, number];
}

export function Breadcrumbs({ handle, caret: _caret }: Props) {
  const outline = useOutline(handle);
  if (!handle || !outline) return null;
  const path = symbolsAt(outline, handle.view.state.selection.main.head);
  return (
    <nav className="breadcrumbs" aria-label="Breadcrumbs">
      {path.length === 0 && <span className="sep">(top level)</span>}
      {path.map((item, i) => (
        <span key={`${item.depth}:${item.name}:${i}`}>
          {i > 0 && <span className="sep">›</span>}
          <button type="button" title={kindLabel(item.kind)} onClick={() => go(handle, item)}>
            {item.name}
          </button>
        </span>
      ))}
    </nav>
  );
}

export function OutlineView({ handle, caret: _caret }: Props) {
  const outline = useOutline(handle);
  if (!handle) return <div className="outline-view"><div className="empty">No editor is open.</div></div>;
  if (!outline)
    return (
      <div className="outline-view">
        <div className="empty">No outline: the file's language service has none, or is starting.</div>
      </div>
    );
  const path = symbolsAt(outline, handle.view.state.selection.main.head);
  const current = path[path.length - 1];
  return (
    <div className="outline-view" role="tree" aria-label="Outline">
      {outline.items.length === 0 && <div className="empty">No symbols.</div>}
      <ul>
        {outline.items.map((item, i) => (
          <li key={i} role="treeitem" aria-level={item.depth + 1}>
            <button
              type="button"
              aria-current={item === current}
              style={{ paddingLeft: 6 + item.depth * 14 }}
              onClick={() => go(handle, item)}
            >
              <span className="kind">{kindLabel(item.kind)}</span>
              <span>{item.name}</span>
              {item.detail && <span className="detail">{item.detail}</span>}
            </button>
          </li>
        ))}
      </ul>
      {outline.truncated && <div className="empty">The outline is cut short: the file has too many symbols.</div>}
    </div>
  );
}
