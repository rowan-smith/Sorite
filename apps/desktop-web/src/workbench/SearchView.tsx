// Find in Files (Ctrl+Shift+F): the core searches the folders in the
// background with the shared ignore rules and limits, unsaved edits as
// edited; results stream in and are asked again on `searchChanged`. A
// result opens its file at the match.
import { useEffect, useRef, useState } from "react";
import type { WireHit, WireQuery, WireSearchScope, WireSearch } from "../bridge/protocol";
import { countRender } from "../bridge/metering";

export interface SearchSource {
  searchWorkspace(query: WireQuery): Promise<void>;
  cancelSearch(): Promise<void>;
  searchResults(): Promise<WireSearch>;
}

/** Comma- or newline-separated glob patterns, trimmed, empty ones dropped. */
export function parseGlobs(text: string): string[] {
  return text
    .split(/[,\n]/)
    .map((p) => p.trim())
    .filter((p) => p.length > 0);
}

/** The scope sent with a search: absent when nothing is set. */
export function scopeOf(include: string, exclude: string, includeIgnored: boolean): WireSearchScope | undefined {
  const scope = { include: parseGlobs(include), exclude: parseGlobs(exclude), includeIgnored };
  return scope.include.length || scope.exclude.length || includeIgnored ? scope : undefined;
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
  const [include, setInclude] = useState("");
  const [exclude, setExclude] = useState("");
  const [includeIgnored, setIncludeIgnored] = useState(false);
  const [showScope, setShowScope] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    void source.searchResults().then(setState, () => undefined);
  }, [source, tick]);

  useEffect(() => {
    if (initial) setQuery((q) => ({ ...q, pattern: initial }));
    input.current?.focus();
    input.current?.select();
  }, [focusKey, initial]);

  const run = (q: WireQuery, ignored = includeIgnored) => {
    if (!q.pattern) return;
    setError(null);
    const scope = scopeOf(include, exclude, ignored);
    void source.searchWorkspace(scope ? { ...q, scope } : q).then(
      () => setState({ status: "running", hits: [], total: 0, filesSearched: 0 }),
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
        <button type="button" aria-expanded={showScope} title="Files to include or exclude" onClick={() => setShowScope(!showScope)}>
          …
        </button>
        {showScope && (
          <div className="search-scope">
            <input
              aria-label="Files to include"
              placeholder="Files to include (e.g. *.rs, src/**)"
              spellCheck={false}
              value={include}
              onChange={(e) => setInclude(e.target.value)}
            />
            <input
              aria-label="Files to exclude"
              placeholder="Files to exclude (e.g. tests, *.min.js)"
              spellCheck={false}
              value={exclude}
              onChange={(e) => setExclude(e.target.value)}
            />
            <label>
              <input
                type="checkbox"
                checked={includeIgnored}
                onChange={(e) => {
                  setIncludeIgnored(e.target.checked);
                  if (query.pattern && state.status !== "idle") run(query, e.target.checked);
                }}
              />{" "}
              Search ignored files
            </label>
            <button type="submit">Search</button>
          </div>
        )}
      </form>
      {error && <p className="search-status error">{error}</p>}
      {state.status === "running" && (
        <>
          <p className="search-status">
            Searching… {state.total} {state.total === 1 ? "match" : "matches"} in {state.filesSearched} files so far{" "}
            <button type="button" className="status-button" onClick={() => void source.cancelSearch()}>
              Stop
            </button>
          </p>
          <Results hits={state.hits} reveal={reveal} />
        </>
      )}
      {state.status === "failed" && <p className="search-status error">{state.message}</p>}
      {state.status === "done" && (
        <>
          <p className="search-status" role="status">
            {state.total} {state.total === 1 ? "match" : "matches"} in {state.filesSearched} files searched
            {state.truncated ? ` (${state.truncated})` : ""}
            {state.hits.length < state.total ? `; showing ${state.hits.length}` : ""}
          </p>
          <Results hits={state.hits} reveal={reveal} />
        </>
      )}
    </section>
  );
}

function Results({ hits, reveal }: { hits: readonly WireHit[]; reveal(path: string, line: number, column: number): void }) {
  return (
    <ul className="search-results">
      {groupHits(hits).map(([path, group]) => (
        <li key={path}>
          <div className="search-file" title={path}>
            {path}
          </div>
          <ul>
            {group.map((h) => (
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
  );
}
