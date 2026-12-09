// Version control history (Phase 3 task 009): a repository's, folder's or
// file's revisions read a page at a time, with graph lanes when the
// provider draws them (Git), a filter, the selected revision's details and
// changed files (opened in the shared diff view), and a file annotated as
// it was in a revision. Every view works the same for every provider.
import { useEffect, useRef, useState } from "react";
import type { Host } from "../bridge/host";
import type { WireRevisionAnnotation, WireRevisionDetail, WireVcsHistoryFilter } from "../bridge/protocol";
import {
  type HistoryList,
  LANE,
  ROW,
  annotationLabels,
  formatTime,
  fullTime,
  graphPaths,
  graphWidth,
  mergeHistory,
  moveSelection,
  nextFrom,
  refBadges,
  visibleRows,
  wantsMore,
} from "./vcsHistoryModel";

export type HistorySource = Pick<
  Host,
  | "vcsOpenHistory"
  | "vcsHistory"
  | "vcsHistoryMore"
  | "vcsHistoryFilter"
  | "vcsCloseHistory"
  | "vcsRevision"
  | "vcsCompareRevisionChange"
  | "vcsAnnotateRevision"
  | "vcsRevisionAnnotation"
  | "vcsCloseRevisionAnnotation"
>;

export interface HistoryRequest {
  /** A repository id (its whole history), or */
  repository: string | null;
  /** a workspace-relative file or folder. */
  path: string | null;
  isDir: boolean;
  /** A revision to show first (from an annotation). */
  focus?: { repository: string; revision: string };
}

/** What changed since the view last looked (from `vcsHistoryChanged`). */
export interface HistoryTick {
  views: readonly string[];
  annotations: readonly string[];
  details: number;
}

export interface RepositoryChoice {
  id: string;
  name: string;
}

const CHANGE_LETTER: Record<string, string> = {
  added: "A",
  modified: "M",
  deleted: "D",
  renamed: "R",
  copied: "C",
  typechanged: "T",
  conflicted: "U",
};

export function VcsHistoryView({
  source,
  request,
  repositories,
  tick,
  close,
  fail,
  showComparison,
  compareWithCurrent,
}: {
  source: HistorySource;
  request: HistoryRequest;
  /** Repositories offering history, to switch between. */
  repositories: readonly RepositoryChoice[];
  tick: HistoryTick;
  close(): void;
  fail(what: string, error: unknown): void;
  /** Show a comparison the core started. */
  showComparison(id: string, title: string): void;
  /** Compare a file at a revision with the editor or the file on disk. */
  compareWithCurrent(path: string, revision: string, title: string): void;
}) {
  const [target, setTarget] = useState(request);
  const [viewId, setViewId] = useState<string | null>(null);
  const [list, setList] = useState<HistoryList | null>(null);
  const [selected, setSelected] = useState(0);
  const [focusOnly, setFocusOnly] = useState(request.focus ?? null);
  const [detail, setDetail] = useState<WireRevisionDetail | null>(null);
  const [filter, setFilter] = useState<WireVcsHistoryFilter>({ text: "", author: "", all: false });
  const [scroll, setScroll] = useState({ top: 0, height: 400 });
  const [annotation, setAnnotation] = useState<{ id: string; title: string; state: WireRevisionAnnotation } | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);
  const listState = useRef<HistoryList | null>(null);
  listState.current = list;
  const failRef = useRef(fail);
  failRef.current = fail;

  useEffect(() => setTarget(request), [request]);
  // Keys go to the list from the start (arrows move, Escape closes).
  useEffect(() => listRef.current?.focus(), [target]);

  // Open the view; close it when the target changes or the view goes.
  useEffect(() => {
    let id: string | null = null;
    let gone = false;
    setList(null);
    setSelected(0);
    setDetail(null);
    void source
      .vcsOpenHistory(target.repository, target.path, target.isDir)
      .then(async (opened) => {
        id = opened;
        if (gone) {
          void source.vcsCloseHistory(opened).catch(() => undefined);
          return;
        }
        setViewId(opened);
        const reply = await source.vcsHistory(opened, 0);
        if (!gone) setList(mergeHistory(null, reply));
      })
      .catch((err) => failRef.current("Could not show history", err));
    return () => {
      gone = true;
      setViewId(null);
      if (id) void source.vcsCloseHistory(id).catch(() => undefined);
    };
  }, [source, target]);

  // New pages and new filters.
  useEffect(() => {
    if (!viewId || !tick.views.includes(viewId)) return;
    let gone = false;
    void (async () => {
      const held = listState.current;
      let reply = await source.vcsHistory(viewId, nextFrom(held));
      if (held && reply.generation !== held.generation && reply.from > 0) reply = await source.vcsHistory(viewId, 0);
      if (!gone) setList((l) => mergeHistory(l, reply));
    })().catch(() => undefined);
    return () => {
      gone = true;
    };
  }, [source, viewId, tick.views]);

  const view = list?.view ?? null;
  const revisions = list?.revisions ?? [];
  const current = focusOnly ? null : (revisions[selected] ?? null);
  const repository = focusOnly?.repository ?? view?.repository ?? null;
  const revisionId = focusOnly?.revision ?? current?.id ?? null;

  // Details of the selected revision (they arrive with `details`).
  useEffect(() => {
    if (!repository || !revisionId) {
      setDetail(null);
      return;
    }
    let gone = false;
    void source.vcsRevision(repository, revisionId).then(
      (d) => {
        if (!gone) setDetail(d);
      },
      (err) => {
        if (!gone) setDetail({ state: "failed", message: String(err instanceof Error ? err.message : err) });
      },
    );
    return () => {
      gone = true;
    };
  }, [source, repository, revisionId, tick.details]);

  // Read on as the list nears its end.
  const window = visibleRows(scroll.top, scroll.height, revisions.length);
  useEffect(() => {
    if (viewId && wantsMore(list, Math.max(window.to, selected))) void source.vcsHistoryMore(viewId).catch(() => undefined);
  }, [source, viewId, list, window.to, selected]);

  // The revision annotation shown.
  useEffect(() => {
    if (!annotation || !tick.annotations.includes(annotation.id)) return;
    void source.vcsRevisionAnnotation(annotation.id).then(
      (state) => setAnnotation((a) => (a && a.id === annotation.id ? { ...a, state } : a)),
      () => undefined,
    );
  }, [source, annotation, tick.annotations]);

  function closeAnnotation() {
    if (annotation) void source.vcsCloseRevisionAnnotation(annotation.id).catch(() => undefined);
    setAnnotation(null);
  }

  function applyFilter(next: WireVcsHistoryFilter) {
    setFilter(next);
    setSelected(0);
    setFocusOnly(null);
    if (viewId) void source.vcsHistoryFilter(viewId, next).catch((err) => fail("Could not filter", err));
  }

  function select(index: number) {
    setSelected(index);
    setFocusOnly(null);
    const el = listRef.current;
    if (!el) return;
    const top = index * ROW;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + ROW > el.scrollTop + el.clientHeight) el.scrollTop = top + ROW - el.clientHeight;
  }

  function onListKey(e: React.KeyboardEvent) {
    const page = Math.max(1, Math.floor((listRef.current?.clientHeight ?? 400) / ROW) - 1);
    const next = moveSelection(e.key, selected, revisions.length, page);
    if (next !== null) {
      e.preventDefault();
      select(next);
    }
  }

  async function openChange(index: number, path: string) {
    if (!repository || !revisionId || detail?.state !== "ready") return;
    try {
      const id = await source.vcsCompareRevisionChange(repository, detail.revision.id, index);
      showComparison(id, `${path}: ${detail.revision.shortId} ↔ ${detail.comparedWith.startsWith(":") ? "nothing" : detail.comparedWith.slice(0, 7)}`);
    } catch (err) {
      fail("Could not compare", err);
    }
  }

  async function annotateAt(openPath: string, revision: string, shortId: string) {
    try {
      closeAnnotation();
      const id = await source.vcsAnnotateRevision(openPath, revision);
      const state = await source.vcsRevisionAnnotation(id);
      setAnnotation({ id, title: `${openPath} at ${shortId}`, state });
    } catch (err) {
      fail("Could not annotate", err);
    }
  }

  const graph = list?.graph ?? null;
  const graphPx = graph ? graphWidth(graph) : 0;
  const scopeName = view ? (view.scope === "repository" ? view.repositoryName : view.target) : "";
  const title = view ? `History of ${scopeName}${view.scope === "repository" ? "" : ` (${view.repositoryName})`}` : "History";
  const optionId = (i: number) => `vcs-history-row-${i}`;

  return (
    <div
      className="vcs-history"
      role="region"
      aria-label={title}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          if (annotation) closeAnnotation();
          else close();
        }
      }}
    >
      <div className="vcs-history-bar">
        <strong className="vcs-history-title">{title}</strong>
        {target.repository !== null && repositories.length > 1 && (
          <label>
            Repository{" "}
            <select
              value={target.repository}
              onChange={(e) => {
                setFocusOnly(null);
                setTarget({ repository: e.target.value, path: null, isDir: true });
              }}
            >
              {repositories.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.name}
                </option>
              ))}
            </select>
          </label>
        )}
        <input
          type="search"
          placeholder="Message contains…"
          aria-label="Filter by message"
          defaultValue={filter.text}
          onKeyDown={(e) => {
            if (e.key === "Enter") applyFilter({ ...filter, text: e.currentTarget.value });
          }}
        />
        <input
          type="search"
          placeholder="Author…"
          aria-label="Filter by author"
          defaultValue={filter.author}
          onKeyDown={(e) => {
            if (e.key === "Enter") applyFilter({ ...filter, author: e.currentTarget.value });
          }}
        />
        <label>
          <input type="checkbox" checked={filter.all} onChange={(e) => applyFilter({ ...filter, all: e.target.checked })} /> All branches
        </label>
        <button type="button" onClick={close} aria-label="Close history">
          Close
        </button>
      </div>
      <div className="vcs-history-body">
        <div
          className="vcs-history-list"
          ref={listRef}
          role="listbox"
          tabIndex={0}
          aria-label="Revisions"
          aria-activedescendant={revisions.length > 0 && !focusOnly ? optionId(selected) : undefined}
          onKeyDown={onListKey}
          onScroll={(e) => setScroll({ top: e.currentTarget.scrollTop, height: e.currentTarget.clientHeight })}
        >
          <div className="vcs-history-rows" style={{ height: revisions.length * ROW }}>
            {revisions.slice(window.from, window.to).map((r, k) => {
              const i = window.from + k;
              const row = graph?.[i];
              const paths = row ? graphPaths(row) : null;
              return (
                <div
                  key={r.id}
                  id={optionId(i)}
                  role="option"
                  aria-selected={i === selected && !focusOnly}
                  aria-setsize={view?.more ? -1 : revisions.length}
                  aria-posinset={i + 1}
                  className={i === selected && !focusOnly ? "vcs-history-row selected" : "vcs-history-row"}
                  style={{ top: i * ROW, height: ROW }}
                  onMouseDown={(e) => {
                    e.preventDefault();
                    listRef.current?.focus();
                    select(i);
                  }}
                  title={`${r.shortId} · ${r.author} · ${fullTime(r.time)}`}
                >
                  {paths && (
                    <svg className="vcs-graph" width={graphPx} height={ROW} aria-hidden="true">
                      {paths.lines.map((d) => (
                        <path key={d} d={d} />
                      ))}
                      <circle cx={paths.node.x} cy={paths.node.y} r={LANE / 4} />
                    </svg>
                  )}
                  {refBadges(r).map((b) => (
                    <span key={b.kind + b.text} className={`vcs-ref vcs-ref-${b.kind.replace(/\W/g, "-")}${b.current ? " current" : ""}`}>
                      {b.text}
                    </span>
                  ))}
                  <span className="vcs-history-subject">{r.subject}</span>
                  <span className="vcs-history-author">{r.author}</span>
                  <span className="vcs-history-time">{formatTime(r.time)}</span>
                  <span className="vcs-history-id">{r.shortId}</span>
                </div>
              );
            })}
          </div>
          <div className="vcs-history-status" role="status">
            {view?.error
              ? view.error
              : !list || view?.loading
                ? "Loading…"
                : revisions.length === 0
                  ? "No revisions"
                  : view?.capped
                    ? `Showing the newest ${revisions.length}; narrow the filter to see older revisions`
                    : view?.more
                      ? ""
                      : `${revisions.length} revisions`}
          </div>
        </div>
        <div className="vcs-history-detail" aria-label="Revision details">
          {!detail ? (
            <p className="muted">{revisions.length ? "" : ""}</p>
          ) : detail.state === "loading" ? (
            <p className="muted">Loading…</p>
          ) : detail.state === "failed" ? (
            <p className="error">{detail.message}</p>
          ) : (
            <>
              <h3>{detail.revision.subject}</h3>
              <p className="vcs-history-meta">
                <code>{detail.revision.id}</code>
                <br />
                {detail.revision.author} {detail.revision.email ? `<${detail.revision.email}>` : ""} · {fullTime(detail.revision.time)}
                {detail.committer && detail.committer !== detail.revision.author ? ` · committed by ${detail.committer}` : ""}
                {detail.revision.parents.length > 1 ? ` · merge of ${detail.revision.parents.length} parents` : ""}
              </p>
              {detail.revision.refs.length > 0 && (
                <p>
                  {refBadges(detail.revision).map((b) => (
                    <span key={b.kind + b.text} className={`vcs-ref${b.current ? " current" : ""}`}>
                      {b.text}
                    </span>
                  ))}
                </p>
              )}
              <pre className="vcs-history-message">
                {detail.message}
                {detail.messageTruncated ? "\n…" : ""}
              </pre>
              <h4>
                {detail.changes.length} changed file{detail.changes.length === 1 ? "" : "s"}
                {detail.changesTruncated ? " (more not shown)" : ""}
              </h4>
              <ul className="vcs-history-changes">
                {detail.changes.map((c, i) => (
                  <li key={`${c.path}-${i}`}>
                    <button
                      type="button"
                      className="link"
                      disabled={c.openPath === null}
                      title={c.openPath === null ? "Outside the open folders" : "Show the change"}
                      onClick={() => void openChange(i, c.openPath ?? c.path)}
                    >
                      <span className={`vcs-change-letter vcs-change-${c.change}`} aria-label={c.change}>
                        {CHANGE_LETTER[c.change] ?? "?"}
                      </span>{" "}
                      {c.oldPath ? `${c.oldPath} → ${c.path}` : c.path}
                    </button>
                    {c.openPath !== null && c.change !== "deleted" && (
                      <>
                        <button
                          type="button"
                          className="small"
                          onClick={() => compareWithCurrent(c.openPath!, detail.revision.id, `${c.openPath}: ${detail.revision.shortId} ↔ current`)}
                        >
                          Compare with current
                        </button>
                        <button type="button" className="small" onClick={() => void annotateAt(c.openPath!, detail.revision.id, detail.revision.shortId)}>
                          Annotate
                        </button>
                      </>
                    )}
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>
      </div>
      {annotation && <RevisionAnnotationView title={annotation.title} state={annotation.state} close={closeAnnotation} />}
    </div>
  );
}

/** A file as it was in a revision, each line with the revision that last
 * changed it. Only the visible lines are drawn. */
function RevisionAnnotationView({ title, state, close }: { title: string; state: WireRevisionAnnotation; close(): void }) {
  const [scroll, setScroll] = useState({ top: 0, height: 400 });
  const ref = useRef<HTMLDivElement | null>(null);
  useEffect(() => ref.current?.focus(), []);
  if (state.state !== "ready") {
    return (
      <div className="vcs-annotation-view" role="dialog" aria-label={title}>
        <div className="vcs-history-bar">
          <strong>{title}</strong>
          <button type="button" onClick={close}>
            Close
          </button>
        </div>
        <p className={state.state === "failed" ? "error" : "muted"}>{state.state === "failed" ? state.message : "Loading…"}</p>
      </div>
    );
  }
  const text = state.text.split("\n");
  if (text.length > 0 && text[text.length - 1] === "") text.pop();
  const labels = annotationLabels(state.lines, state.revisions);
  const w = visibleRows(scroll.top, scroll.height, text.length);
  return (
    <div className="vcs-annotation-view" role="dialog" aria-label={title}>
      <div className="vcs-history-bar">
        <strong>{title}</strong>
        <button type="button" onClick={close}>
          Close
        </button>
      </div>
      <div
        className="vcs-annotation-lines"
        ref={ref}
        tabIndex={0}
        aria-label={`${title}, ${text.length} lines`}
        onScroll={(e) => setScroll({ top: e.currentTarget.scrollTop, height: e.currentTarget.clientHeight })}
      >
        <div style={{ height: text.length * ROW, position: "relative" }}>
          {text.slice(w.from, w.to).map((line, k) => {
            const i = w.from + k;
            const label = labels[i];
            return (
              <div key={i} className={`vcs-annotation-line${label?.start ? " start" : ""}`} style={{ top: i * ROW, height: ROW }}>
                <span className="vcs-annotation-label" title={label?.title}>
                  {label?.text}
                </span>
                <span className="vcs-annotation-number">{i + 1}</span>
                <code>{line}</code>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
