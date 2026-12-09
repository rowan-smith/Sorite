import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import type { WireHunk } from "../src/bridge/protocol";
import { changeStarts, changesField, revertSpec, setChanges } from "../src/editor/changes";
import { changeMarks, comparisonNotes, hunkRanges, lineStarts, selectionFor, sideSummary, type ReadyComparison } from "../src/workbench/diffModel";

const h = (oldStart: number, oldLen: number, newStart: number, newLen: number): WireHunk => ({ oldStart, oldLen, newStart, newLen });

describe("diff model", () => {
  it("turns line hunks into character ranges", () => {
    expect(lineStarts("a\nb\n")).toEqual([0, 2, 4]);
    expect(lineStarts("a\nb")).toEqual([0, 2, 3]);
    expect(lineStarts("")).toEqual([0]);
    // a\nb\nc\n -> a\nB\nc\nd (no final newline)
    expect(hunkRanges("a\nb\nc\n", "a\nB\nc\nd", [h(1, 1, 1, 1), h(3, 0, 3, 1)])).toEqual([
      [2, 4, 2, 4],
      [6, 6, 6, 7],
    ]);
  });

  it("marks added, modified and deleted lines", () => {
    const marks = changeMarks([h(0, 0, 0, 2), h(4, 1, 5, 1), h(8, 2, 8, 0), h(0, 1, 0, 0)], [[], ["old"], ["x", "y"], ["top"]], "Index (staged)", 20);
    expect(marks.map((m) => [m.kind, m.line, m.lines, m.above])).toEqual([
      ["added", 1, 2, false],
      ["modified", 6, 1, false],
      ["deleted", 8, 0, false],
      ["deleted", 1, 0, true],
    ]);
    expect(marks[1]!.base).toEqual(["old"]);
  });

  it("chooses lines for an action: a cursor takes its hunk, a selection its changed lines", () => {
    const hunks = [h(2, 2, 2, 3), h(10, 0, 11, 1), h(20, 1, 21, 0)];
    // Cursor on the right inside the first hunk: the whole hunk.
    expect(selectionFor(hunks, [], [{ from: 3, to: 3, cursor: true }])).toEqual({ oldLines: [2, 3], newLines: [2, 3, 4] });
    // Selected lines: only the changed lines inside the selection.
    expect(selectionFor(hunks, [{ from: 0, to: 2, cursor: false }], [{ from: 4, to: 12, cursor: false }])).toEqual({ oldLines: [2], newLines: [4, 11] });
    // A deletion is chosen from the line above it on the right.
    expect(selectionFor(hunks, [], [{ from: 20, to: 20, cursor: true }])).toEqual({ oldLines: [20], newLines: [] });
    // Nothing changed under the cursor.
    expect(selectionFor(hunks, [{ from: 0, to: 0, cursor: true }], [{ from: 0, to: 0, cursor: true }])).toBeNull();
  });

  it("describes sides and notes", () => {
    const side = (over: Partial<ReadyComparison["left"]>): ReadyComparison["left"] => ({ side: { kind: "disk" }, label: "On disk", kind: "text", text: "", size: 0, ...over });
    expect(sideSummary(side({ kind: "binary", size: 2048, text: null }))).toBe("On disk: binary, 2.0 KiB");
    expect(sideSummary(side({ kind: "missing", text: null, size: null }))).toBe("On disk: no such file");
    expect(sideSummary(side({}))).toBeNull();
    const c: ReadyComparison = {
      state: "ready",
      id: "1",
      path: "a.txt",
      oldPath: null,
      provider: "git",
      left: side({ side: { kind: "revision", revision: ":index" }, label: "Index (staged)" }),
      right: side({}),
      hunks: [h(0, 1, 0, 1)],
      exact: false,
      lineEndingsDiffer: true,
      actions: [],
      unsaved: true,
    };
    const notes = comparisonNotes(c);
    expect(notes).toHaveLength(3);
    expect(notes[0]).toMatch(/unsaved changes/);
  });
});

describe("change marks in the editor", () => {
  const base = (text: string, marks: Parameters<typeof setChanges.of>[0]) => {
    const state = EditorState.create({ doc: text, extensions: [changesField] });
    return state.update({ effects: setChanges.of(marks) }).state;
  };
  const doc = "one\nTWO\nnew\nfour\n";
  // Base: one, two, four. Line 2 modified, line 3 added.
  const marks = changeMarks([h(1, 1, 1, 1), h(2, 0, 2, 1)], [["two"], []], "Index (staged)", 5);

  it("finds each change and moves marks with edits", () => {
    const state = base(doc, marks);
    expect(changeStarts(state)).toEqual([4, 8]);
    const moved = state.update({ changes: { from: 0, insert: "zero\n" } }).state;
    expect(changeStarts(moved)).toEqual([9, 13]);
    expect(changeStarts(moved.update({ effects: setChanges.of(null) }).state)).toEqual([]);
  });

  it("reverts a change to the base's lines", () => {
    const state = base(doc, marks);
    const apply = (pos: number) => state.update(revertSpec(state, pos)!).state.doc.toString();
    expect(apply(5)).toBe("one\ntwo\nnew\nfour\n");
    expect(apply(9)).toBe("one\nTWO\nfour\n");
    expect(revertSpec(state, 0)).toBeNull();
    // Deleted lines come back below the marked line, or at the top.
    const deleted = base("one\nfour\n", changeMarks([h(1, 2, 1, 0)], [["two", "three"]], "HEAD", 3));
    expect(deleted.update(revertSpec(deleted, 0)!).state.doc.toString()).toBe("one\ntwo\nthree\nfour\n");
    const top = base("b\n", changeMarks([h(0, 1, 0, 0)], [["a"]], "HEAD", 2));
    expect(top.update(revertSpec(top, 0)!).state.doc.toString()).toBe("a\nb\n");
    // An added last line without a newline after it.
    const last = base("a\nb", changeMarks([h(1, 0, 1, 1)], [[]], "HEAD", 2));
    expect(last.update(revertSpec(last, 2)!).state.doc.toString()).toBe("a");
  });
});
