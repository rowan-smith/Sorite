// Folding: the language server's folding ranges when it has them (LSP
// foldingRange, kept in `serverFoldsField` by src/editor/semantics.ts),
// otherwise by indentation. Presentation only: folded text stays in the
// replica and in the core, and edits inside a fold are synced as usual.
import { foldService } from "@codemirror/language";
import { type EditorState, StateEffect, StateField } from "@codemirror/state";

/** One server fold in editor positions: `start` is the first line's start,
 * the text `[from, to)` folds (end of the first line to the end of the last). */
export interface ServerFold {
  start: number;
  from: number;
  to: number;
}

export const setServerFolds = StateEffect.define<ServerFold[] | null>();

/** Sorted by `start`; null when the server gave none (indentation then). */
export const serverFoldsField = StateField.define<ServerFold[] | null>({
  create: () => null,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setServerFolds)) return e.value;
    if (!value || !tr.docChanged) return value;
    const m = tr.changes;
    return value.map((f) => ({ start: m.mapPos(f.start, -1), from: m.mapPos(f.from, -1), to: m.mapPos(f.to, 1) }));
  },
});

/** Line-based server folds (0-based inclusive lines) to editor positions. */
export function serverFolds(state: EditorState, folds: readonly { startLine: number; endLine: number }[]): ServerFold[] {
  const { doc } = state;
  const out: ServerFold[] = [];
  for (const f of folds) {
    if (f.startLine + 1 > doc.lines || f.endLine <= f.startLine) continue;
    const first = doc.line(f.startLine + 1);
    const last = doc.line(Math.min(f.endLine + 1, doc.lines));
    if (last.to > first.to) out.push({ start: first.from, from: first.to, to: last.to });
  }
  return out.sort((a, b) => a.start - b.start);
}

function serverFoldAt(folds: readonly ServerFold[], lineStart: number): { from: number; to: number } | null {
  let lo = 0;
  let hi = folds.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const f = folds[mid]!;
    if (f.start < lineStart) lo = mid + 1;
    else if (f.start > lineStart) hi = mid - 1;
    else return f.to > f.from ? { from: f.from, to: f.to } : null;
  }
  return null;
}

const MAX_SCAN_LINES = 5000;

function indentOf(text: string, tabSize: number): number | null {
  let col = 0;
  for (const ch of text) {
    if (ch === " ") col++;
    else if (ch === "\t") col += tabSize - (col % tabSize);
    else return col;
  }
  return null; // blank line
}

/** The range a line at `lineStart` folds: the following lines indented
 * deeper than it (blank lines inside count, trailing ones do not). */
export function indentFoldRange(state: EditorState, lineStart: number): { from: number; to: number } | null {
  const { doc, tabSize } = state;
  const line = doc.lineAt(lineStart);
  const base = indentOf(line.text, tabSize);
  if (base === null) return null;
  let end = line.number;
  for (let n = line.number + 1; n <= doc.lines && n - line.number <= MAX_SCAN_LINES; n++) {
    const indent = indentOf(doc.line(n).text, tabSize);
    if (indent === null) continue;
    if (indent <= base) break;
    end = n;
  }
  if (end === line.number) return null;
  return { from: line.to, to: doc.line(end).to };
}

export const indentFolding = [
  serverFoldsField,
  foldService.of((state, lineStart) => {
    const server = state.field(serverFoldsField, false);
    return server ? serverFoldAt(server, lineStart) : indentFoldRange(state, lineStart);
  }),
];
