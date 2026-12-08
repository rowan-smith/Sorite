// Indentation guides and rainbow brackets: drawn for the visible lines
// only, from the editor's text (no request to the core). Brackets inside
// strings and comments (the core's syntax spans) are skipped. Nesting is
// counted from at most RAINBOW_LOOKBACK characters before the viewport, so
// a very long block can start its colours at the wrong depth; that only
// changes a colour.
import { type EditorState, Prec, type Range, RangeSetBuilder } from "@codemirror/state";
import { Decoration, type DecorationSet, type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { getIndentUnit } from "@codemirror/language";
import { mergeSpans, setSpans, spansField } from "./highlight";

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

// ---- rainbow brackets ---------------------------------------------------

export const RAINBOW_COLOURS = 6;
export const RAINBOW_LOOKBACK = 20_000;
const OPEN = "([{";
const CLOSE = ")]}";

/** Bracket positions in `[from, to)` with their depth, counting from
 * `scanFrom`; `skip` holds sorted, non-overlapping string/comment ranges. */
export function rainbowBrackets(
  text: string,
  scanFrom: number,
  from: number,
  to: number,
  skip: readonly (readonly [number, number])[],
): [number, number][] {
  const out: [number, number][] = [];
  let depth = 0;
  let s = 0;
  for (let i = scanFrom; i < Math.min(to, text.length); i++) {
    while (s < skip.length && (skip[s]?.[1] ?? 0) <= i) s++;
    const range = skip[s];
    if (range && range[0] <= i) {
      i = range[1] - 1;
      continue;
    }
    const ch = text[i] ?? "";
    if (OPEN.includes(ch)) {
      if (i >= from) out.push([i, depth % RAINBOW_COLOURS]);
      depth++;
    } else if (CLOSE.includes(ch)) {
      depth = Math.max(0, depth - 1);
      if (i >= from) out.push([i, depth % RAINBOW_COLOURS]);
    }
  }
  return out;
}

/** Drawn ranges merged where the gap between them is at most
 * RAINBOW_LOOKBACK (H04). */
export function rainbowWindows(ranges: readonly { from: number; to: number }[]): { from: number; to: number }[] {
  const out: { from: number; to: number }[] = [];
  for (const r of ranges) {
    const last = out[out.length - 1];
    if (last && r.from - last.to <= RAINBOW_LOOKBACK) last.to = Math.max(last.to, r.to);
    else out.push({ from: r.from, to: r.to });
  }
  return out;
}

const rainbowMarks = Array.from({ length: RAINBOW_COLOURS }, (_, i) => Decoration.mark({ class: `cm-rainbow-${i}` }));

/** String and comment ranges from the core's syntax spans. */
function quietRanges(state: EditorState, from: number, to: number): [number, number][] {
  const out: [number, number][] = [];
  const spans = state.field(spansField, false);
  if (!spans) return out;
  spans.between(from, to, (a, b, deco) => {
    const cls = (deco.spec as { class?: string }).class ?? "";
    if (cls === "tok-string" || cls === "tok-comment") {
      const last = out[out.length - 1];
      if (last && a <= last[1]) last[1] = Math.max(last[1], b);
      else out.push([a, b]);
    }
  });
  return out;
}

function rainbowDecorations(view: EditorView): DecorationSet {
  const { state } = view;
  const ranges: Range<Decoration>[] = [];
  // Only what is drawn: on a very long line CodeMirror draws a window
  // around the caret and leaves gaps, so scanning the whole viewport would
  // read the whole line on every keystroke (H04). Drawn ranges closer than
  // RAINBOW_LOOKBACK (split by folds, say) are scanned together, so
  // nesting carries across them as before; each window counts from at most
  // RAINBOW_LOOKBACK characters before it.
  for (const { from, to } of rainbowWindows(view.visibleRanges)) {
    const scanFrom = Math.max(0, from - RAINBOW_LOOKBACK);
    const text = state.sliceDoc(scanFrom, to);
    const skip = quietRanges(state, scanFrom, to).map(([a, b]) => [a - scanFrom, b - scanFrom] as const);
    for (const [at, depth] of rainbowBrackets(text, 0, from - scanFrom, to - scanFrom, skip)) {
      const mark = rainbowMarks[depth];
      if (mark) ranges.push(mark.range(scanFrom + at, scanFrom + at + 1));
    }
  }
  return Decoration.set(ranges, true);
}

// Highest precedence: drawn innermost, so the bracket colour wins over the
// syntax colour (punctuation) around it.
export const rainbow = Prec.highest(ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = rainbowDecorations(view);
    }
    update(u: ViewUpdate) {
      const spans = u.transactions.some((tr) => tr.effects.some((e) => e.is(setSpans) || e.is(mergeSpans)));
      if (u.docChanged || u.viewportChanged || spans) this.decorations = rainbowDecorations(u.view);
    }
  },
  { decorations: (p) => p.decorations },
));
