import { collab } from "@codemirror/collab";
import { EditorState } from "@codemirror/state";
import { Decoration } from "@codemirror/view";
import { describe, expect, it } from "vitest";
import { mergeSpans, spanDecorations, spansField } from "../src/editor/highlight";

function spansOf(state: EditorState): string[] {
  const out: string[] = [];
  state.field(spansField).between(0, state.doc.length, (from, to, deco) => {
    out.push(`${from}-${to}:${(deco.spec as { class: string }).class}`);
  });
  return out;
}

describe("mergeSpans (H05)", () => {
  const text = "let a = 1;\nlet b = 2;\nlet c = 3;\n";
  const base = EditorState.create({ doc: text, extensions: [spansField, collab()] });

  it("keeps spans outside the merged range and replaces those inside", () => {
    const first = spanDecorations(base, [[0, 3, "keyword"], [11, 14, "keyword"]], text.length)!;
    let state = base.update({ effects: mergeSpans.of({ set: first, from: 0, to: 22 }) }).state;
    expect(spansOf(state)).toEqual(["0-3:tok-keyword", "11-14:tok-keyword"]);
    // Line 2 again, now as a variable: line 1's span stays.
    const second = spanDecorations(state, [[11, 14, "variable"]], text.length)!;
    state = state.update({ effects: mergeSpans.of({ set: second, from: 11, to: 21 }) }).state;
    expect(spansOf(state)).toEqual(["0-3:tok-keyword", "11-14:tok-variable"]);
  });

  it("maps kept spans through edits", () => {
    const set = spanDecorations(base, [[11, 14, "keyword"]], text.length)!;
    let state = base.update({ effects: mergeSpans.of({ set, from: 11, to: 21 }) }).state;
    state = state.update({ changes: { from: 0, insert: "// x\n" } }).state;
    expect(spansOf(state)).toEqual(["16-19:tok-keyword"]);
  });

  it("an empty answer clears the range", () => {
    const set = spanDecorations(base, [[0, 3, "keyword"]], text.length)!;
    let state = base.update({ effects: mergeSpans.of({ set, from: 0, to: 10 }) }).state;
    state = state.update({ effects: mergeSpans.of({ set: Decoration.none, from: 0, to: 10 }) }).state;
    expect(spansOf(state)).toEqual([]);
  });
});
