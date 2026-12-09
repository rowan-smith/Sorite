// The merge editor's logic, kept out of React so it can be tested: which
// conflict block the caret is in, moving between blocks, the side lines
// that match a block, and why a file cannot be marked resolved yet.
import type { WireMergeBlock, WireReadyMerge } from "../bridge/protocol";

/** The block containing 0-based `line`, else the next one after it, else
 * the last; -1 without blocks. */
export function currentBlock(blocks: WireMergeBlock[], line: number): number {
  if (blocks.length === 0) return -1;
  const inside = blocks.findIndex((b) => line >= b.lines[0] && line < b.lines[1]);
  if (inside >= 0) return inside;
  const after = blocks.findIndex((b) => b.lines[0] > line);
  return after >= 0 ? after : blocks.length - 1;
}

/** The block to move to from `line` in direction `dir` (wrapping), or
 * null without blocks. */
export function stepBlock(blocks: WireMergeBlock[], line: number, dir: 1 | -1): number | null {
  if (blocks.length === 0) return null;
  if (dir > 0) {
    const next = blocks.findIndex((b) => b.lines[0] > line);
    return next >= 0 ? next : 0;
  }
  for (let i = blocks.length - 1; i >= 0; i--) if (blocks[i]!.lines[1] <= line) return i;
  return blocks.length - 1;
}

/** 0-based line range of `role` that block `index` came from, when the
 * blocks still match the automatic merge one to one. */
export function sideRange(merge: WireReadyMerge, index: number, role: "base" | "ours" | "theirs"): [number, number] | null {
  if (index < 0 || merge.regions.length !== merge.blocks.length) return null;
  const r = merge.regions[index];
  return r ? r[role] : null;
}

/** Why "Mark Resolved" is not possible yet, or null when it is. */
export function resolveBlocker(merge: WireReadyMerge, dirty: boolean): string | null {
  if (merge.resolving) return "Marking it resolved…";
  if (!merge.doc) return "Open the file to review the result";
  if (merge.unresolved.length > 0) {
    const n = merge.unresolved.length;
    return `${n} conflict marker line${n === 1 ? "" : "s"} left (line ${merge.unresolved[0]! + 1})`;
  }
  if (dirty) return "Save the result first";
  return null;
}

/** "Merge · Modified by both · src/a.rs". */
export function mergeTitle(merge: WireReadyMerge): string {
  return `${merge.operation.label} · ${merge.kind.label} · ${merge.path}`;
}

/** "Conflict 2 of 3", or how many are left. */
export function blockCounter(merge: WireReadyMerge, index: number): string {
  const n = merge.blocks.length;
  if (n === 0) return merge.unresolved.length ? "Conflict markers left" : "No conflicts left";
  return `Conflict ${index + 1} of ${n}`;
}
