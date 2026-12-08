// Folding by indentation. Presentation only: folded text stays in the
// replica and in the core, and edits inside a fold are synced as usual.
// The core has no folding ranges yet; when language servers provide them
// (LSP foldingRange) they can replace this service.
import { foldService } from "@codemirror/language";
import type { EditorState } from "@codemirror/state";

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

export const indentFolding = foldService.of((state, lineStart) => indentFoldRange(state, lineStart));
