// Indentation guides: drawn for the visible lines only, from the editor's
// text (no request to the core, so scrolling never waits). The rules are
// the native editor view's (`ide-editor-view` structure.rs); shared test
// vectors keep the two in step. Rainbow Brackets are no longer computed
// here: the core's decoration provider colours them (ADR 0073) and the
// page draws its answer (`decorations.ts`, NF-028).
import { RangeSetBuilder } from "@codemirror/state";
import { Decoration, type DecorationSet, type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { getIndentUnit } from "@codemirror/language";

/** Columns of leading whitespace (tabs to `tabSize`), or null for a blank line. */
export function indentColumns(text: string, tabSize: number): number | null {
  let col = 0;
  for (const ch of text) {
    if (ch === " ") col++;
    else if (ch === "\t") col += tabSize - (col % tabSize);
    else return col;
  }
  return null;
}

/** Guide levels per line: blank lines take the smaller indentation of the
 * nearest non-blank lines around them, so guides run through gaps. */
export function guideLevels(lines: readonly string[], tabSize: number, unit: number): number[] {
  const cols = lines.map((l) => indentColumns(l, tabSize));
  const out = new Array<number>(lines.length).fill(0);
  let prev = 0;
  for (let i = 0; i < lines.length; i++) {
    const c = cols[i];
    if (c !== null && c !== undefined) {
      prev = c;
      out[i] = Math.floor(c / unit);
      continue;
    }
    let j = i + 1;
    while (j < lines.length && cols[j] === null) j++;
    const next = j < lines.length ? (cols[j] ?? 0) : 0;
    out[i] = Math.floor(Math.min(prev, next) / unit);
  }
  return out;
}

const MAX_GUIDE_LEVELS = 32;
const guideCache = new Map<string, Decoration>();
function guideLine(levels: number, unit: number): Decoration {
  const key = `${levels}/${unit}`;
  let d = guideCache.get(key);
  if (!d) {
    d = Decoration.line({
      class: "cm-indent-guides",
      attributes: { style: `--guide-levels: ${levels}; --guide-unit: ${unit}ch` },
    });
    guideCache.set(key, d);
  }
  return d;
}

function guideDecorations(view: EditorView): DecorationSet {
  const { state } = view;
  const unit = Math.max(1, getIndentUnit(state));
  const builder = new RangeSetBuilder<Decoration>();
  // Indentation needs only the start of a line: a very long line (H04) is
  // never copied whole, and a line split by CodeMirror's line gaps into
  // several visible ranges is decorated once.
  const prefix = MAX_GUIDE_LEVELS * unit * Math.max(1, state.tabSize);
  let done = 0;
  for (const { from, to } of view.visibleRanges) {
    const first = Math.max(done + 1, state.doc.lineAt(from).number);
    const last = state.doc.lineAt(to).number;
    if (first > last) continue;
    done = last;
    const texts: string[] = [];
    for (let n = first; n <= last; n++) {
      const line = state.doc.line(n);
      texts.push(state.doc.sliceString(line.from, Math.min(line.to, line.from + prefix)));
    }
    const levels = guideLevels(texts, state.tabSize, unit);
    for (let n = first; n <= last; n++) {
      const level = Math.min(levels[n - first] ?? 0, MAX_GUIDE_LEVELS);
      if (level > 0) {
        const line = state.doc.line(n);
        builder.add(line.from, line.from, guideLine(level, unit));
      }
    }
  }
  return builder.finish();
}

export const indentGuides = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = guideDecorations(view);
    }
    update(u: ViewUpdate) {
      if (u.docChanged || u.viewportChanged) this.decorations = guideDecorations(u.view);
    }
  },
  { decorations: (p) => p.decorations },
);
