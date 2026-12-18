// Typing conveniences (auto-close and auto-indent). The core owns the rules
// (`ide_text::EditOptions`, with the user's `[editor]` settings); the editor
// applies the same rules locally, so typing never waits for a round trip,
// and the result reaches the core as ordinary changes. A generated table of
// the core's outcomes (tests/typing-vectors.json, from the Rust test
// `typing_vectors`) keeps the two in step.
import { EditorSelection, type EditorState, type Extension, Prec, type SelectionRange } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";

export interface ConvenienceOptions {
  autoIndent: boolean;
  autoClose: boolean;
  /** One indentation level (EditorConfig or settings); four spaces if unset. */
  indentUnit?: string | undefined;
}

/** The text the rules look at (a CodeMirror `Text` or a string). */
export interface TextLike {
  readonly length: number;
  sliceString(from: number, to?: number): string;
}

export type Command = { type: string } | "newline" | "backspace";

export interface Outcome {
  changes: { from: number; to: number; insert: string };
  /** Selection afterwards, in post-change coordinates. */
  anchor: number;
  head: number;
}

const INDENT = "    ";
const PAIRS: Record<string, string> = { "(": ")", "[": "]", "{": "}", '"': '"' };
const CLOSERS = new Set(Object.values(PAIRS));

const charAt = (doc: TextLike, i: number): string | undefined =>
  i >= 0 && i < doc.length ? doc.sliceString(i, i + 1) : undefined;
const isWhitespace = (c: string) => /\s/u.test(c);
const isAlphanumeric = (c: string) => /[\p{L}\p{N}]/u.test(c);

function lineStart(doc: TextLike, pos: number): number {
  let i = pos;
  while (i > 0 && charAt(doc, i - 1) !== "\n") i--;
  return i;
}

/** Leading spaces and tabs of the line, up to `pos`. */
function indentBefore(doc: TextLike, pos: number): string {
  const start = lineStart(doc, pos);
  let out = "";
  for (let i = start; i < pos; i++) {
    const c = charAt(doc, i)!;
    if (c !== " " && c !== "\t") break;
    out += c;
  }
  return out;
}

/** The convenience for `command`, or null when none applies (the editor's
 * ordinary behaviour then runs). Mirrors `Document::smart`. */
export function smart(doc: TextLike, anchor: number, head: number, command: Command, options: ConvenienceOptions): Outcome | null {
  const from = Math.min(anchor, head);
  const to = Math.max(anchor, head);
  const next = charAt(doc, head);
  const prev = charAt(doc, head - 1);
  if (typeof command === "object") {
    const ch = command.type;
    if (!options.autoClose || [...ch].length !== 1) return null;
    if (from !== to) {
      const close = PAIRS[ch];
      if (!close) return null;
      const inner = doc.sliceString(from, to);
      return { changes: { from, to, insert: ch + inner + close }, anchor: from + 1, head: from + 1 + inner.length };
    }
    if (CLOSERS.has(ch) && next === ch) {
      return { changes: { from: head, to: head, insert: "" }, anchor: head + 1, head: head + 1 };
    }
    const close = PAIRS[ch];
    if (!close) return null;
    const nextOk = next === undefined || isWhitespace(next) || CLOSERS.has(next);
    const quoteOk = ch !== '"' || !(prev !== undefined && (isAlphanumeric(prev) || prev === '"'));
    if (!(nextOk && quoteOk)) return null;
    return { changes: { from: head, to: head, insert: ch + close }, anchor: head + 1, head: head + 1 };
  }
  if (command === "backspace") {
    if (!options.autoClose || from !== to || prev === undefined || next === undefined) return null;
    if (PAIRS[prev] !== next) return null;
    return { changes: { from: head - 1, to: head + 1, insert: "" }, anchor: head - 1, head: head - 1 };
  }
  // Newline after an opening bracket: one more level, and a closer that
  // follows goes to its own line.
  if (!options.autoIndent) return null;
  const start = lineStart(doc, from);
  let opener: string | undefined;
  for (let i = from - 1; i >= start; i--) {
    const c = charAt(doc, i)!;
    if (!isWhitespace(c)) {
      opener = c;
      break;
    }
  }
  if (opener !== "(" && opener !== "[" && opener !== "{") return null;
  const indent = indentBefore(doc, from);
  const unit = indent.startsWith("\t") ? "\t" : (options.indentUnit ?? INDENT);
  const inner = `\n${indent}${unit}`;
  const caret = from + inner.length;
  const insert = charAt(doc, to) === PAIRS[opener] ? `${inner}\n${indent}` : inner;
  return { changes: { from, to, insert }, anchor: caret, head: caret };
}

/** A line break that copies the indentation before the caret (the core's
 * plain Newline). */
export function plainNewline(doc: TextLike, anchor: number, head: number): Outcome {
  const from = Math.min(anchor, head);
  const to = Math.max(anchor, head);
  const insert = `\n${indentBefore(doc, from)}`;
  return { changes: { from, to, insert }, anchor: from + insert.length, head: from + insert.length };
}

function outcomeRange(o: Outcome): { changes: Outcome["changes"]; range: SelectionRange } {
  return { changes: o.changes, range: EditorSelection.range(o.anchor, o.head) };
}

/** Run `command` on every selection range when the convenience applies to
 * the main one; ranges where it does not get `fallback`. */
function runAll(
  view: EditorView,
  options: () => ConvenienceOptions,
  command: Command,
  fallback: (state: EditorState, range: SelectionRange) => Outcome | null,
  userEvent: string,
): boolean {
  const { state } = view;
  if (state.readOnly) return false;
  const main = state.selection.main;
  const opts = options();
  if (command !== "newline" && !smart(state.doc, main.anchor, main.head, command, opts)) return false;
  const spec = state.changeByRange((range) => {
    const o = smart(state.doc, range.anchor, range.head, command, opts) ?? fallback(state, range);
    return o ? outcomeRange(o) : { range };
  });
  view.dispatch(state.update(spec, { scrollIntoView: true, userEvent }));
  return true;
}

/** The conveniences as editor extensions; `options` is read on each key so
 * a settings change applies at once. */
export function conveniences(options: () => ConvenienceOptions): Extension {
  return [
    EditorView.inputHandler.of((view, _from, _to, text) => {
      if ([...text].length !== 1 || view.composing) return false;
      return runAll(view, options, { type: text }, (state, range) => {
        const insert = text;
        return { changes: { from: range.from, to: range.to, insert }, anchor: range.from + insert.length, head: range.from + insert.length };
      }, "input");
    }),
    Prec.high(
      keymap.of([
        {
          key: "Enter",
          run: (view) => runAll(view, options, "newline", (state, r) => plainNewline(state.doc, r.anchor, r.head), "input"),
        },
        {
          key: "Backspace",
          run: (view) =>
            runAll(view, options, "backspace", (state, r) => {
              if (!r.empty) return { changes: { from: r.from, to: r.to, insert: "" }, anchor: r.from, head: r.from };
              if (r.head === 0) return null;
              const line = state.doc.lineAt(r.head);
              const before = r.head === line.from ? r.head - 1 : line.from + prevCluster(line.text, r.head - line.from);
              return { changes: { from: before, to: r.head, insert: "" }, anchor: before, head: before };
            }, "delete"),
        },
      ]),
    ),
  ];
}

/** Start of the grapheme cluster before `pos` in `text` (Intl.Segmenter). */
function prevCluster(text: string, pos: number): number {
  const segmenter = new Intl.Segmenter(undefined, { granularity: "grapheme" });
  let last = 0;
  for (const s of segmenter.segment(text.slice(0, pos))) last = s.index;
  return last;
}
