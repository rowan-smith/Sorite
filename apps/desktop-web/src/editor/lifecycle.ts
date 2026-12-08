// Which editors keep a live CodeMirror view (Phase 2.5H, H03).
//
// Every open document keeps its replica (DocumentSync) and its full
// EditorState: text, selections, folds, diagnostics, breakpoints, marks.
// Only the view (DOM, measurement caches) is optional. The most recently
// shown `limit` editors keep their views; older hidden ones are parked:
// the view is destroyed, the state and a scroll snapshot are kept, and the
// view is rebuilt from them when the editor is shown again or anything
// asks for it. Nothing is copied or re-fetched, so there is still one
// source of truth (the core, mirrored by the replica's state).

export interface ParkableEditor {
  /** Whether the editor is shown now (never parked while shown). */
  visible(): boolean;
  /** Whether a view exists. */
  live(): boolean;
  /** Destroy the view, keeping its state. Returns false when it must stay
   * (a split follower depends on it). */
  park(): boolean;
}

/** Live views kept when no limit is set ("views-all" keeps every one). */
export const DEFAULT_LIVE_VIEWS = 4;

export class ViewLru {
  // Least recently used first (Map keeps insertion order).
  private readonly order = new Map<ParkableEditor, true>();

  constructor(public limit: number = DEFAULT_LIVE_VIEWS) {}

  add(editor: ParkableEditor): () => void {
    this.order.set(editor, true);
    this.enforce();
    return () => void this.order.delete(editor);
  }

  /** The editor was shown or used: it becomes the most recent. */
  touch(editor: ParkableEditor): void {
    if (!this.order.has(editor)) return;
    this.order.delete(editor);
    this.order.set(editor, true);
    this.enforce();
  }

  /** Park the least recently used hidden views beyond the limit. */
  enforce(): void {
    let live = 0;
    for (const e of this.order.keys()) if (e.live()) live++;
    if (live <= this.limit) return;
    for (const e of [...this.order.keys()]) {
      if (live <= this.limit) break;
      if (!e.live() || e.visible()) continue;
      if (e.park()) live--;
    }
  }

  /** Live views now (tests and benchmarks). */
  liveCount(): number {
    let n = 0;
    for (const e of this.order.keys()) if (e.live()) n++;
    return n;
  }
}

/** The page's editors. */
export const viewLru = new ViewLru();

/** Read the limit from `--diag` switches: `views-all` or `views-N`. */
export function liveViewLimit(diag: readonly string[]): number {
  for (const d of diag) {
    if (d === "views-all") return Number.POSITIVE_INFINITY;
    const m = /^views-(\d+)$/.exec(d);
    if (m) return Math.max(1, Number(m[1]));
  }
  return DEFAULT_LIVE_VIEWS;
}
