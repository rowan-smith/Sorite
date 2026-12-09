import { describe, expect, it } from "vitest";
import type { WireMergeBlock, WireReadyMerge } from "../src/bridge/protocol";
import { blockCounter, currentBlock, mergeTitle, resolveBlocker, sideRange, stepBlock } from "../src/workbench/mergeModel";

const block = (from: number, to: number): WireMergeBlock => ({ lines: [from, to], oursLabel: "main", theirsLabel: "topic", hasBase: false });

function merge(over: Partial<WireReadyMerge> = {}): WireReadyMerge {
  return {
    path: "src/a.txt",
    repository: "git:",
    operation: { id: "git.merge", label: "Merge" },
    kind: { id: "git.both-modified", label: "Modified by both" },
    sides: [],
    textual: true,
    regions: [
      { base: [1, 2], ours: [1, 2], theirs: [1, 3] },
      { base: [8, 9], ours: [8, 9], theirs: [9, 10] },
    ],
    canMergeAutomatically: true,
    doc: "1",
    revision: "4",
    blocks: [block(2, 7), block(12, 17)],
    unresolved: [2, 6, 12, 16],
    resolving: false,
    ...over,
  };
}

describe("merge editor model", () => {
  it("finds the block at or after the caret", () => {
    const blocks = merge().blocks;
    expect(currentBlock(blocks, 0)).toBe(0);
    expect(currentBlock(blocks, 4)).toBe(0);
    expect(currentBlock(blocks, 9)).toBe(1);
    expect(currentBlock(blocks, 30)).toBe(1);
    expect(currentBlock([], 3)).toBe(-1);
  });

  it("moves between blocks and wraps", () => {
    const blocks = merge().blocks;
    expect(stepBlock(blocks, 0, 1)).toBe(0);
    expect(stepBlock(blocks, 3, 1)).toBe(1);
    expect(stepBlock(blocks, 14, 1)).toBe(0);
    expect(stepBlock(blocks, 14, -1)).toBe(0);
    expect(stepBlock(blocks, 3, -1)).toBe(1);
    expect(stepBlock([], 3, 1)).toBeNull();
  });

  it("matches side lines only while blocks match the automatic merge", () => {
    expect(sideRange(merge(), 1, "theirs")).toEqual([9, 10]);
    expect(sideRange(merge({ blocks: [block(2, 7)] }), 0, "ours")).toBeNull();
    expect(sideRange(merge(), -1, "ours")).toBeNull();
  });

  it("says why it cannot be resolved yet", () => {
    expect(resolveBlocker(merge(), false)).toBe("4 conflict marker lines left (line 3)");
    expect(resolveBlocker(merge({ unresolved: [] }), true)).toBe("Save the result first");
    expect(resolveBlocker(merge({ unresolved: [], doc: null }), false)).toBe("Open the file to review the result");
    expect(resolveBlocker(merge({ unresolved: [], resolving: true }), false)).toBe("Marking it resolved…");
    expect(resolveBlocker(merge({ unresolved: [] }), false)).toBeNull();
  });

  it("titles and counts", () => {
    expect(mergeTitle(merge())).toBe("Merge · Modified by both · src/a.txt");
    expect(blockCounter(merge(), 1)).toBe("Conflict 2 of 2");
    expect(blockCounter(merge({ blocks: [], unresolved: [] }), -1)).toBe("No conflicts left");
    expect(blockCounter(merge({ blocks: [], unresolved: [3] }), -1)).toBe("Conflict markers left");
  });
});
