// Shapes the core's diffs for the page: hunks (zero-based line ranges
// computed by the core) become character ranges for the merge view, change
// marks for the editor gutter, and selections for provider actions (Git:
// stage the chosen lines). Nothing here computes a diff.
import type { WireComparison, WireHunk, WireSelection } from "../bridge/protocol";

export type ReadyComparison = Extract<WireComparison, { state: "ready" }>;

/** Offsets where each line starts, plus the text's length. */
export function lineStarts(text: string): number[] {
  const starts = [0];
  for (let i = text.indexOf("\n"); i !== -1; i = text.indexOf("\n", i + 1)) starts.push(i + 1);
  if (starts[starts.length - 1] !== text.length) starts.push(text.length);
  return starts;
}

/** Offset of zero-based `line` (the text's end past the last line). */
function at(starts: number[], line: number): number {
  return starts[Math.min(line, starts.length - 1)]!;
}

/** Character ranges of each hunk: `[fromA, toA, fromB, toB]`. */
export function hunkRanges(a: string, b: string, hunks: readonly WireHunk[]): [number, number, number, number][] {
  const sa = lineStarts(a);
  const sb = lineStarts(b);
  return hunks.map((h) => [at(sa, h.oldStart), at(sa, h.oldStart + h.oldLen), at(sb, h.newStart), at(sb, h.newStart + h.newLen)]);
}

export type MarkKind = "added" | "modified" | "deleted";

/** One gutter mark: 1-based first line and how many lines it covers. */
export interface ChangeMark {
  line: number;
  lines: number;
  kind: MarkKind;
  /** A deletion at the very top: the lines went above `line`, not below. */
  above: boolean;
  /** The base's lines it replaced (for the inline preview). */
  base: readonly string[];
  baseLabel: string;
}

/** Gutter marks for hunks of a document with `lineCount` lines. A
 * deletion is marked on the line above it (the first line when at the
 * top). */
export function changeMarks(hunks: readonly WireHunk[], baseLines: readonly (readonly string[])[], baseLabel: string, lineCount: number): ChangeMark[] {
  return hunks.map((h, i) => {
    const kind: MarkKind = h.oldLen === 0 ? "added" : h.newLen === 0 ? "deleted" : "modified";
    const line = kind === "deleted" ? Math.max(h.newStart, 1) : h.newStart + 1;
    return {
      line: Math.min(Math.max(line, 1), Math.max(lineCount, 1)),
      lines: kind === "deleted" ? 0 : h.newLen,
      kind,
      above: kind === "deleted" && h.newStart === 0,
      base: baseLines[i] ?? [],
      baseLabel,
    };
  });
}

/** Zero-based inclusive lines chosen in one editor; a cursor is a span
 * of its line with `cursor` set. */
export interface LineSpan {
  from: number;
  to: number;
  cursor: boolean;
}

/** Whether a cursor on zero-based `line` is on a hunk side starting at
 * `start` with `len` lines (an empty side: the line above it). */
function onHunk(line: number, start: number, len: number): boolean {
  return len === 0 ? line === Math.max(start - 1, 0) : line >= start && line < start + len;
}

/**
 * The lines an action applies: every changed line inside a selection, on
 * either side. A selection that is only a cursor picks its whole hunk.
 * Null when nothing changed is chosen.
 */
export function selectionFor(hunks: readonly WireHunk[], left: readonly LineSpan[], right: readonly LineSpan[]): WireSelection | null {
  const oldLines = new Set<number>();
  const newLines = new Set<number>();
  const pick = (h: WireHunk, spans: readonly LineSpan[], start: number, len: number, into: Set<number>) => {
    for (const { from, to, cursor } of spans) {
      if (cursor) {
        if (onHunk(from, start, len)) {
          for (let i = 0; i < h.oldLen; i++) oldLines.add(h.oldStart + i);
          for (let j = 0; j < h.newLen; j++) newLines.add(h.newStart + j);
        }
      } else {
        for (let i = Math.max(from, start); i <= Math.min(to, start + len - 1); i++) into.add(i);
      }
    }
  };
  for (const h of hunks) {
    pick(h, left, h.oldStart, h.oldLen, oldLines);
    pick(h, right, h.newStart, h.newLen, newLines);
  }
  if (oldLines.size === 0 && newLines.size === 0) return null;
  const sorted = (s: Set<number>) => [...s].sort((x, y) => x - y);
  return { oldLines: sorted(oldLines), newLines: sorted(newLines) };
}

/** What a side holds, for people. */
export function sideSummary(side: ReadyComparison["left"]): string | null {
  switch (side.kind) {
    case "binary":
      return `${side.label}: binary, ${formatSize(side.size ?? 0)}`;
    case "tooLarge":
      return `${side.label}: too large to compare (${formatSize(side.size ?? 0)})`;
    case "missing":
      return `${side.label}: no such file`;
    default:
      return null;
  }
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MiB`;
}

/** Notes shown above a comparison. */
export function comparisonNotes(c: ReadyComparison): string[] {
  const notes: string[] = [];
  const shows = (kind: string) => c.left.side.kind === kind || c.right.side.kind === kind;
  if (c.unsaved && !shows("buffer")) notes.push("The editor has unsaved changes to this file; they are not part of this comparison.");
  if (!c.exact) notes.push("Too many changes for an exact comparison: the changed part is shown as one change.");
  if (c.lineEndingsDiffer) notes.push("Line endings differ; lines that differ only in their line ending are not marked.");
  if (c.hunks && c.hunks.length === 0 && c.left.kind === c.right.kind) notes.push("No changes.");
  return notes;
}
