// Reconciling a conflict: where the user's version and the core's text
// differ, as one block of lines (common leading and trailing lines trimmed).
// Linear time; the shown block is bounded so a huge conflict stays cheap.

export interface DiffBlock {
  /** First differing line, 1-based. */
  line: number;
  core: string[];
  mine: string[];
  /** Lines left out of each side beyond the shown bound. */
  omitted: { core: number; mine: number };
}

export const MAX_SHOWN_LINES = 200;

/** The differing block, or null when the texts are equal. */
export function diffBlock(core: string, mine: string, maxLines = MAX_SHOWN_LINES): DiffBlock | null {
  if (core === mine) return null;
  const a = core.split("\n");
  const b = mine.split("\n");
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  const coreLines = a.slice(start, endA);
  const mineLines = b.slice(start, endB);
  return {
    line: start + 1,
    core: coreLines.slice(0, maxLines),
    mine: mineLines.slice(0, maxLines),
    omitted: { core: Math.max(0, coreLines.length - maxLines), mine: Math.max(0, mineLines.length - maxLines) },
  };
}
