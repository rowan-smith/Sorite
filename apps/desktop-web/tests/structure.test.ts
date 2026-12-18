// Indentation, folding and sticky-scroll rules: the WebView editor keeps
// its own copy so drawing never waits for the core (NF-028). The cases and
// their answers are generated from the canonical Rust rules by
// crates/ide-workbench/tests/structure_vectors.rs; this suite runs the same
// cases through the page's functions.
import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { indentFoldRange } from "../src/editor/folding";
import { guideLevels, indentColumns } from "../src/editor/guides";
import { stickyLines } from "../src/editor/sticky";
import data from "../../../crates/ide-workbench/tests/data/structure-vectors.json";

interface Case {
  text: string;
  tab: number;
  indent: (number | null)[];
  foldEnd: (number | null)[];
  guideColumns: number[];
  sticky: number[][];
}

const vectors = data as { maxSticky: number; cases: Case[] };

describe("structure vectors from the Rust rules", () => {
  it("has cases", () => {
    expect(vectors.cases.length).toBeGreaterThan(5);
  });

  for (const c of vectors.cases) {
    const name = JSON.stringify(c.text).slice(0, 40);
    const lines = c.text.split("\n");
    const state = EditorState.create({ doc: c.text, extensions: [EditorState.tabSize.of(c.tab)] });

    it(`indentation of ${name} (tab ${c.tab})`, () => {
      expect(lines.map((l) => indentColumns(l, c.tab))).toEqual(c.indent);
    });

    it(`indentation folds of ${name} (tab ${c.tab})`, () => {
      const got = lines.map((_, i) => {
        const range = indentFoldRange(state, state.doc.line(i + 1).from);
        return range ? state.doc.lineAt(range.to).number - 1 : null;
      });
      expect(got).toEqual(c.foldEnd);
    });

    it(`guide columns of ${name} (tab ${c.tab})`, () => {
      expect(guideLevels(lines, c.tab, 1)).toEqual(c.guideColumns);
    });

    it(`sticky headers of ${name} (tab ${c.tab})`, () => {
      const got = lines.map((_, top) => stickyLines(state, top + 1, vectors.maxSticky).map((n) => n - 1));
      expect(got).toEqual(c.sticky);
    });
  }
});
