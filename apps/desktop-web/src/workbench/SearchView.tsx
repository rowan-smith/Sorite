// Find in Files (Ctrl+Shift+F): the core searches the folder in the
// background with the explorer's exclusions and limits; results are asked
// again on `searchChanged`. A result opens its file at the match.
import { useEffect, useRef, useState } from "react";
import type { WireHit, WireQuery, WireSearch } from "../bridge/protocol";
import { countRender } from "../bridge/metering";

export interface SearchSource {
  searchWorkspace(query: WireQuery): Promise<void>;
  cancelSearch(): Promise<void>;
  searchResults(): Promise<WireSearch>;
}

/** Hits grouped by file, in the order the core found them. */
export function groupHits(hits: readonly WireHit[]): [string, WireHit[]][] {
  const groups = new Map<string, WireHit[]>();
  for (const h of hits) {
    let g = groups.get(h.path);
    if (!g) {
      g = [];
      groups.set(h.path, g);
    }
    g.push(h);
  }
  return [...groups];
}

export function SearchView({
  source,
  tick,
  reveal,
  focusKey,
  initial,
}: {
  source: SearchSource;
  tick: number;
  /** Open `path` at a zero-based line and a column in characters. */
  reveal(path: string, line: number, column: number): void;
  /** Moves when the user asks for Find in Files again (focus the input). */
  focusKey: number;
  initial: string;
}) {
  countRender("SearchView");
  const [query, setQuery] = useState<WireQuery>({ pattern: initial, regex: false, caseSensitive: false, wholeWord: false });
  const [state, setState] = useState<WireSearch>({ status: "idle" });
  const [error, setError] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    void source.searchResults().then(setState, () => undefined);
  }, [source, tick]);

  useEffect(() => {
    if (initial) setQuery((q) => ({ ...q, pattern: initial }));
    input.current?.focus();
    input.current?.select();
  }, [focusKey, initial]);

  const run = (q: WireQuery) => {
    if (!q.pattern) return;
    setError(null);
    void source.searchWorkspace(q).then(
      () => setState({ status: "running" }),
      (err: unknown) => setError(typeof err === "object" && err && "detail" in err ? String((err as { detail: unknown }).detail) : "Search failed"),
    );
  };
  const toggle = (key: "regex" | "caseSensitive" | "wholeWord", label: string, title: string) => (
    <button
      type="button"
      aria-pressed={query[key]}
      title={title}
      onClick={() => {
        const next = { ...query, [key]: !query[key] };
        setQuery(next);
        if (next.pattern && state.status !== "idle") run(next);
      }}
    >
      {label}
    </button>
  );

  return (
    <section className="search-view" aria-label="Find in files">
      <h2>Search</h2>
      <form
        className="search-form"
        onSubmit={(e) => {
          e.preventDefault();
          run(query);
        }}
      >
        <input
          ref={input}
          aria-label="Search the folder"
          placeholder="Search"
          spellCheck={false}
          value={query.pattern}
          onChange={(e) => setQuery({ ...query, pattern: e.target.value })}
        />
        {toggle("caseSensitive", "Aa", "Match case")}
        {toggle("wholeWord", "ab", "Whole word")}
        {toggle("regex", ".*", "Regular expression")}
      </form>
      {error && <p className="search-status error">{error}</p>}
      {state.status === "running" && (
        <p className="search-status">
          Searching…{" "}
          <button type="button" className="status-button" onClick={() => void source.cancelSearch()}>
            Stop
          </button>
        </p>
      )}
      {state.status === "failed" && <p className="search-status error">{state.message}</p>}
      {state.status === "done" && (
        <>
          <p className="search-status" role="status">
            {state.total} {state.total === 1 ? "match" : "matches"} in {state.filesSearched} files searched
            {state.truncated ? ` (${state.truncated})` : ""}
            {state.hits.length < state.total ? `; showing ${state.hits.length}` : ""}
          </p>
          <ul className="search-results">
            {groupHits(state.hits).map(([path, hits]) => (
              <li key={path}>
                <div className="search-file" title={path}>
                  {path}
                </div>
                <ul>
                  {hits.map((h) => (
                    <li key={`${h.line}:${h.column}`}>
                      <button type="button" onClick={() => reveal(h.path, h.line, h.column)}>
                        <span className="muted">{h.line + 1}</span> {h.preview.slice(0, h.from)}
                        <mark>{h.preview.slice(h.from, h.to)}</mark>
                        {h.preview.slice(h.to)}
                      </button>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}
