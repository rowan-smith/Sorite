import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { setOutline, outlineField } from "../src/editor/semantics";
import { MAX_STICKY, stickyLines } from "../src/editor/sticky";

const source = ["mod a {", "    fn b() {", "        let x = 1;", "", "        if x {", "            y();", "        }", "    }", "}"].join("\n");

describe("sticky scroll", () => {
  it("indentation gives the enclosing header lines, outermost first", () => {
    const state = EditorState.create({ doc: source });
    expect(stickyLines(state, 6)).toEqual([1, 2, 5]);
    expect(stickyLines(state, 3)).toEqual([1, 2]);
    // A blank line belongs to the scope of the next line with text.
    expect(stickyLines(state, 4)).toEqual([1, 2]);
    expect(stickyLines(state, 1)).toEqual([]);
    // Only the innermost are kept.
    expect(stickyLines(state, 6, 2)).toEqual([2, 5]);
  });

  it("the outline's symbols win when the editor has them", () => {
    let state = EditorState.create({ doc: source, extensions: [outlineField] });
    const at = (line: number) => state.doc.line(line).from;
    const item = (name: string, from: number, to: number, depth: number) => ({ name, detail: null, kind: 12, from, to, nameAt: from, depth });
    state = state.update({
      effects: setOutline.of({
        revision: "1",
        truncated: false,
        items: [item("a", at(1), state.doc.line(9).to, 0), item("b", at(2), state.doc.line(8).to, 1)],
      }),
    }).state;
    // `if x` is not a symbol: only `a` and `b`.
    expect(stickyLines(state, 6)).toEqual([1, 2]);
  });

  it("deep nesting is bounded", () => {
    const deep = Array.from({ length: 20 }, (_, i) => " ".repeat(i) + "x").join("\n");
    expect(stickyLines(EditorState.create({ doc: deep }), 20)).toHaveLength(MAX_STICKY);
  });
});
