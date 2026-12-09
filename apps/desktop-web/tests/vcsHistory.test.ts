import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import type { WireAnnotatedRevision, WireRevision, WireVcsHistory } from "../src/bridge/protocol";
import { annotationGutter, annotationsField, setAnnotations } from "../src/editor/annotations";
import {
  annotationLabels,
  formatTime,
  graphPaths,
  graphWidth,
  mergeHistory,
  moveSelection,
  nextFrom,
  visibleRows,
  wantsMore,
} from "../src/workbench/vcsHistoryModel";

const rev = (n: number): WireRevision => ({
  id: `c${n}`,
  shortId: `c${n}`,
  parents: [],
  author: "a",
  email: "",
  time: 0,
  subject: `s${n}`,
  refs: [],
  path: null,
});

function reply(from: number, ids: number[], over: Partial<WireVcsHistory> = {}): WireVcsHistory {
  return {
    id: "1",
    generation: "0",
    repository: "git-1",
    repositoryName: "ws",
    provider: "git",
    scope: "repository",
    target: "",
    filter: { text: "", author: "", all: false },
    total: from + ids.length,
    from,
    revisions: ids.map(rev),
    graph: ids.map((_, i) => ({ column: 0, up: from + i > 0 ? [0] : [], down: [0], through: [] })),
    loading: false,
    more: true,
    capped: false,
    error: null,
    ...over,
  };
}

describe("history slices", () => {
  it("joins pages, keeps lanes and starts again for a new filter", () => {
    let list = mergeHistory(null, reply(0, [1, 2]));
    expect(nextFrom(list)).toBe(2);
    list = mergeHistory(list, reply(2, [3]));
    expect(list.revisions.map((r) => r.id)).toEqual(["c1", "c2", "c3"]);
    expect(list.graph).toHaveLength(3);
    // A slice past the end cannot be joined: nothing is lost.
    expect(mergeHistory(list, reply(9, [10])).revisions).toHaveLength(3);
    // A new generation replaces the list; a filtered list has no graph.
    const filtered = mergeHistory(list, reply(0, [2], { generation: "1", graph: null }));
    expect(filtered.revisions.map((r) => r.id)).toEqual(["c2"]);
    expect(filtered.graph).toBeNull();
  });

  it("reads on near the end, unless capped or loading", () => {
    const list = mergeHistory(null, reply(0, Array.from({ length: 100 }, (_, i) => i)));
    expect(wantsMore(list, 10)).toBe(false);
    expect(wantsMore(list, 90)).toBe(true);
    expect(wantsMore(mergeHistory(null, reply(0, [1], { capped: true })), 0)).toBe(false);
    expect(wantsMore(mergeHistory(null, reply(0, [1], { loading: true })), 0)).toBe(false);
  });
});

describe("graph and list", () => {
  it("draws lanes into the node and out to parents", () => {
    const { lines, node } = graphPaths({ column: 1, up: [0], down: [1, 2], through: [[3, 3]] });
    expect(lines).toHaveLength(4);
    expect(node).toEqual({ x: 18, y: 12 });
    expect(graphWidth([{ column: 0, up: [], down: [0, 2], through: [] }])).toBe(36);
    expect(graphWidth([])).toBe(0);
  });

  it("draws only rows near the viewport and moves the selection by key", () => {
    expect(visibleRows(0, 240, 5000)).toEqual({ from: 0, to: 18 });
    expect(visibleRows(24_000, 240, 5000)).toEqual({ from: 992, to: 1018 });
    expect(moveSelection("ArrowDown", 0, 3, 10)).toBe(1);
    expect(moveSelection("ArrowUp", 0, 3, 10)).toBe(0);
    expect(moveSelection("PageDown", 0, 3, 10)).toBe(2);
    expect(moveSelection("End", 0, 3, 10)).toBe(2);
    expect(moveSelection("Home", 2, 3, 10)).toBe(0);
    expect(moveSelection("x", 0, 3, 10)).toBeNull();
    expect(moveSelection("ArrowDown", 0, 0, 10)).toBeNull();
  });

  it("says when, briefly", () => {
    const now = 1_000_000 * 1000;
    expect(formatTime(1_000_000 - 30, now)).toBe("just now");
    expect(formatTime(1_000_000 - 7200, now)).toBe("2 h ago");
    expect(formatTime(0, 100_000_000 * 1000)).toBe("1970-01-01");
  });
});

const revisions: WireAnnotatedRevision[] = [
  { id: "c1", shortId: "c1", author: "ann", time: 0, subject: "first", path: "a.txt" },
  { id: "c2", shortId: "c2", author: "bob", time: 0, subject: "second", path: "a.txt" },
];

describe("annotations", () => {
  it("labels the first line of each run and tells unsaved from uncommitted", () => {
    const labels = annotationLabels([0, 0, 1, -1, -2], revisions, 0);
    expect(labels.map((l) => [l.kind, l.start])).toEqual([
      ["revision", true],
      ["revision", false],
      ["revision", true],
      ["uncommitted", true],
      ["unsaved", true],
    ]);
    expect(labels[0]!.text).toContain("ann");
    expect(labels[1]!.text).toBe("");
    expect(labels[2]!.title).toContain("second");
  });

  it("puts labels in the gutter and drops those of edited lines", () => {
    let state = EditorState.create({ doc: "a\nb\nc", extensions: annotationGutter() });
    const opened: string[] = [];
    state = state.update({
      effects: setAnnotations.of({ labels: annotationLabels([0, 1, 1], revisions, 0), open: (r) => opened.push(r) }),
    }).state;
    const count = () => {
      let n = 0;
      state.field(annotationsField)?.between(0, state.doc.length, () => {
        n++;
      });
      return n;
    };
    expect(count()).toBe(3);
    // Typing on line 2 drops its label until the core annotates again.
    state = state.update({ changes: { from: 2, insert: "x" } }).state;
    expect(count()).toBe(2);
    state = state.update({ effects: setAnnotations.of(null) }).state;
    expect(state.field(annotationsField)).toBeNull();
  });
});
