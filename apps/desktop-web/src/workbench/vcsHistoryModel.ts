// Version control history and annotations (Phase 3 task 009), page side:
// keeping the slices of a history view, drawing graph lanes, the rows a
// scrolled list shows, keyboard movement, and the labels of annotated
// lines. The core pages, filters and computes; nothing here does.
import type { WireAnnotatedRevision, WireGraphRow, WireRevision, WireVcsHistory } from "../bridge/protocol";

export interface HistoryList {
  id: string;
  generation: string;
  revisions: WireRevision[];
  /** Lanes per revision; null when the view has no graph. */
  graph: WireGraphRow[] | null;
  total: number;
  view: WireVcsHistory;
}

/** Add a reply to what the page holds. A new generation (a new filter)
 * replaces everything; a slice from where the list ends extends it. */
export function mergeHistory(list: HistoryList | null, reply: WireVcsHistory): HistoryList {
  const fresh = !list || list.id !== reply.id || list.generation !== reply.generation;
  const held = fresh ? [] : list.revisions;
  const heldGraph = fresh ? (reply.from === 0 ? [] : null) : list.graph;
  // A slice that starts past what is held cannot be joined: keep what is
  // held and ask again from its end.
  const joins = reply.from <= held.length;
  const revisions = joins ? [...held.slice(0, reply.from), ...reply.revisions] : held;
  const graph =
    joins && reply.graph && heldGraph && reply.from <= heldGraph.length ? [...heldGraph.slice(0, reply.from), ...reply.graph] : joins ? null : heldGraph;
  return { id: reply.id, generation: reply.generation, revisions, graph, total: reply.total, view: reply };
}

/** Where to ask from next: the first revision the page lacks. */
export function nextFrom(list: HistoryList | null): number {
  return list ? list.revisions.length : 0;
}

/** Pixel width of one lane. */
export const LANE = 12;
/** Height of one row. */
export const ROW = 24;

/** SVG path data for one row's lanes (y from 0 to ROW). */
export function graphPaths(row: WireGraphRow): { lines: string[]; node: { x: number; y: number } } {
  const x = (c: number) => c * LANE + LANE / 2;
  const mid = ROW / 2;
  const lines: string[] = [];
  for (const c of row.up) lines.push(`M${x(c)} 0 L${x(row.column)} ${mid}`);
  for (const c of row.down) lines.push(`M${x(row.column)} ${mid} L${x(c)} ${ROW}`);
  for (const [a, b] of row.through) lines.push(`M${x(a)} 0 L${x(b)} ${ROW}`);
  return { lines, node: { x: x(row.column), y: mid } };
}

/** How many lanes wide the graph is. */
export function graphWidth(rows: readonly WireGraphRow[]): number {
  let max = 0;
  for (const r of rows) {
    max = Math.max(max, r.column, ...r.up, ...r.down, ...r.through.flat());
  }
  return rows.length === 0 ? 0 : (max + 1) * LANE;
}

/** Rows to draw for a scroll position, with some above and below. */
export function visibleRows(scrollTop: number, height: number, count: number, overscan = 8): { from: number; to: number } {
  const from = Math.max(0, Math.floor(scrollTop / ROW) - overscan);
  const to = Math.min(count, Math.ceil((scrollTop + height) / ROW) + overscan);
  return { from, to };
}

/** The selected row after a key, or null for keys the list ignores. */
export function moveSelection(key: string, current: number, count: number, page: number): number | null {
  if (count === 0) return null;
  const clamp = (n: number) => Math.max(0, Math.min(count - 1, n));
  switch (key) {
    case "ArrowDown":
      return clamp(current + 1);
    case "ArrowUp":
      return clamp(current - 1);
    case "PageDown":
      return clamp(current + page);
    case "PageUp":
      return clamp(current - page);
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

/** Whether to read the next page: the selection or view is near the end. */
export function wantsMore(list: HistoryList | null, lastShown: number): boolean {
  if (!list) return false;
  const v = list.view;
  return v.more && !v.loading && !v.capped && lastShown >= list.revisions.length - 20;
}

/** A date for people: relative when recent, else the day. */
export function formatTime(seconds: number, now = Date.now()): string {
  const diff = Math.max(0, now / 1000 - seconds);
  if (diff < 60) return "just now";
  if (diff < 3600) return `${Math.floor(diff / 60)} min ago`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} h ago`;
  if (diff < 86400 * 30) return `${Math.floor(diff / 86400)} d ago`;
  return new Date(seconds * 1000).toISOString().slice(0, 10);
}

/** A full date and time for tooltips and details. */
export function fullTime(seconds: number): string {
  return new Date(seconds * 1000).toISOString().replace("T", " ").slice(0, 16) + " UTC";
}

/** What one annotated line shows. `start` marks the first line of a run
 * of lines from the same revision (only it carries text). */
export interface AnnotationLabel {
  kind: "revision" | "uncommitted" | "unsaved";
  start: boolean;
  text: string;
  title: string;
  revision: WireAnnotatedRevision | null;
}

/** Labels for annotation lines (`-1` uncommitted, `-2` unsaved, else an
 * index into `revisions`). */
export function annotationLabels(lines: readonly number[], revisions: readonly WireAnnotatedRevision[], now = Date.now()): AnnotationLabel[] {
  const out: AnnotationLabel[] = [];
  let previous: number | null = null;
  for (const line of lines) {
    const start = line !== previous;
    previous = line;
    if (line === -2) {
      out.push({ kind: "unsaved", start, text: start ? "Unsaved" : "", title: "Changed in the editor, not saved", revision: null });
    } else if (line < 0 || !revisions[line]) {
      out.push({ kind: "uncommitted", start, text: start ? "Not committed" : "", title: "Saved, but not in any revision yet", revision: null });
    } else {
      const r = revisions[line]!;
      out.push({
        kind: "revision",
        start,
        text: start ? `${r.shortId} ${r.author} ${formatTime(r.time, now)}` : "",
        title: `${r.shortId} · ${r.author} · ${fullTime(r.time)}\n${r.subject}`,
        revision: r,
      });
    }
  }
  return out;
}

/** The current-ref labels to show beside a revision. */
export function refBadges(r: WireRevision): { text: string; kind: string; current: boolean }[] {
  return r.refs.map((x) => ({ text: x.name, kind: x.kind.id, current: x.current }));
}
