// A contributed view drawn by the page's own components from a capability's
// data (PF-010). Only the tree kind is implemented here; the others say so.
// The view asks for data only while it is mounted (shown), releases it when
// hidden, and draws contributor text as text with the origin beside it.
import { useEffect, useMemo, useRef, useState } from "react";
import type { WireTreePage, WireTreeRow, WireViewData } from "../bridge/generated/contract";
import type { ViewDef } from "./dock";
import { accessibleName, cellText, treeKey, truncationNote, visibleRows } from "./treeModel";

export interface ViewDataSource {
  viewDataRequest(view: string, page: string | null): Promise<WireViewData>;
  viewData(view: string): Promise<WireViewData>;
  viewDataRelease(view: string): Promise<void>;
}

/** Moves on `viewDataChanged` for this view; `stale` asks for it again. */
export interface ViewDataTick {
  n: number;
  stale: boolean;
}

export function DeclarativeView(props: { source: ViewDataSource; view: ViewDef; tick: ViewDataTick | undefined; run: (command: string) => void; fail: (what: string, err: unknown) => void }) {
  const { source, view, tick, run, fail } = props;
  const [data, setData] = useState<WireViewData>({ state: "idle" });
  const [extra, setExtra] = useState<WireTreeRow[]>([]);
  const failRef = useRef(fail);
  failRef.current = fail;

  // A later page appends to the rows already shown; the first replaces.
  const request = (page: string | null) => {
    const shown = page !== null && data.state === "ready" ? [...extra, ...data.page.rows] : [];
    return source.viewDataRequest(view.id, page).then(
      (d) => {
        setExtra(shown);
        setData(d);
      },
      (err: unknown) => failRef.current(`Could not load ${view.title}`, err),
    );
  };

  // Ask when shown; release when hidden.
  useEffect(() => {
    void request(null);
    return () => void source.viewDataRelease(view.id).catch(() => undefined);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source, view.id]);

  useEffect(() => {
    if (!tick) return;
    if (tick.stale) void request(null);
    else void source.viewData(view.id).then(setData, () => undefined);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tick?.n]);

  if (view.kind !== "tree") {
    return <p className="muted">This kind of view is not available in this build.</p>;
  }
  return (
    <section className="declarative" aria-label={view.title}>
      <p className="muted attribution">From {view.attribution ?? "an unknown origin"}</p>
      {data.state === "idle" || data.state === "pending" ? (
        <p className="muted" role="status">
          Loading…
        </p>
      ) : data.state === "failed" ? (
        <p className="error" role="alert">
          {data.error}
        </p>
      ) : (
        <TreeData title={view.title} page={{ ...data.page, rows: [...extra, ...data.page.rows] }} more={data.page.next ? () => void request(data.page.next) : null} run={run} />
      )}
    </section>
  );
}

export function TreeData(props: { title: string; page: WireTreePage; more: (() => void) | null; run: (command: string) => void }) {
  const { title, page, more, run } = props;
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const [focused, setFocused] = useState<string | null>(null);
  const rows = useMemo(() => visibleRows(page.rows, expanded), [page.rows, expanded]);
  const current = rows.some((r) => r.key === focused) ? focused : (rows[0]?.key ?? null);
  const items = useRef(new Map<string, HTMLLIElement>());

  const onKey = (e: React.KeyboardEvent) => {
    const result = treeKey(rows, current, e.key, expanded);
    if (!result) return;
    e.preventDefault();
    if (result.focus) {
      setFocused(result.focus);
      items.current.get(result.focus)?.focus();
    }
    if (result.expand) setExpanded(new Set([...expanded, result.expand]));
    if (result.collapse) setExpanded(new Set([...expanded].filter((k) => k !== result.collapse)));
    if (result.activate) {
      const row = rows.find((r) => r.key === result.activate);
      if (row?.row.actions[0]) run(row.row.actions[0].command);
    }
  };

  const note = truncationNote(page);
  return (
    <>
      {note && <p className="muted">{note}</p>}
      <ul role="tree" aria-label={title} onKeyDown={onKey}>
        {rows.map((r) => (
          <li
            key={r.key}
            ref={(el) => {
              if (el) items.current.set(r.key, el);
              else items.current.delete(r.key);
            }}
            role="treeitem"
            aria-level={r.level}
            aria-setsize={r.setSize}
            aria-posinset={r.posInSet}
            aria-expanded={r.expandable ? expanded.has(r.key) : undefined}
            aria-label={accessibleName(r.row)}
            tabIndex={r.key === current ? 0 : -1}
            onFocus={() => setFocused(r.key)}
            style={{ paddingLeft: `${(r.level - 1) * 1.2}em` }}
          >
            <span className="label">{r.row.label}</span>
            {r.row.cells.map((c, i) =>
              c.kind === "icon" ? null : (
                <span key={i} className={`cell ${c.kind}`}>
                  {cellText(c)}
                </span>
              ),
            )}
            {r.row.actions.map((a, i) => (
              <button key={i} type="button" tabIndex={-1} onClick={() => run(a.command)}>
                {a.title}
              </button>
            ))}
          </li>
        ))}
      </ul>
      {more && (
        <button type="button" onClick={more}>
          Load more
        </button>
      )}
    </>
  );
}
