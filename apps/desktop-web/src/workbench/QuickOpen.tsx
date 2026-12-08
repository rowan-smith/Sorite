// Go to File (Ctrl+P): the core's quick-open list, ranked by the core's
// fuzzy match as you type. The first time, the core lists the folder in
// the background; `tick` moves on `searchChanged` and the list is asked
// again. Arrow keys move, Enter opens, Escape closes.
//
// A query starting with `#` searches workspace symbols instead: the
// running language servers answer (nothing is started for it), results
// stream in on `searchChanged`, and a newer query replaces an older one.
import { useEffect, useRef, useState } from "react";
import type { QuickOpenReply, WireSymbols } from "../bridge/protocol";

export interface QuickOpenSource {
  quickOpen(query: string, limit: number): Promise<QuickOpenReply>;
  has(capability: string): boolean;
  symbolSearch(query: string): Promise<number>;
  symbolResults(): Promise<WireSymbols | null>;
  cancelSymbolSearch(): Promise<void>;
  openSymbol(queryGeneration: number, index: number): Promise<void>;
}

const LIMIT = 50;
/** Wait for a pause in typing before asking the servers. */
const SYMBOL_DELAY_MS = 150;

/** `#name` searches symbols; anything else searches file names. */
export function modeOf(query: string): { symbols: boolean; text: string } {
  return query.startsWith("#") ? { symbols: true, text: query.slice(1).trim() } : { symbols: false, text: query };
}

/** What the list says when it has no rows. */
export function symbolStatus(reply: WireSymbols | null, text: string): string | null {
  if (text === "") return "Type a symbol name";
  if (!reply || reply.query !== text) return "Searching symbols…";
  if (reply.symbols.length > 0) return null;
  if (reply.pending > 0) return "Searching symbols…";
  return reply.errors[0] ?? "No matching symbols";
}

export function QuickOpen({
  source,
  tick,
  open,
  close,
  initial = "",
}: {
  source: QuickOpenSource;
  tick: number;
  open(path: string): void;
  close(): void;
  initial?: string;
}) {
  const [query, setQuery] = useState(initial);
  const [reply, setReply] = useState<QuickOpenReply | null>(null);
  const [symbols, setSymbols] = useState<WireSymbols | null>(null);
  const [index, setIndex] = useState(0);
  const asked = useRef(0);
  const mode = modeOf(query);
  const symbolMode = mode.symbols && source.has("workspaceSymbols");

  useEffect(() => {
    if (symbolMode) return;
    // Only the latest answer is shown.
    const n = ++asked.current;
    void source.quickOpen(query, LIMIT).then(
      (r) => {
        if (n === asked.current) setReply(r);
      },
      () => undefined,
    );
  }, [source, query, tick, symbolMode]);

  // Ask the servers after a pause; the core cancels the previous query.
  useEffect(() => {
    if (!symbolMode || mode.text === "") return;
    const timer = setTimeout(() => void source.symbolSearch(mode.text).catch(() => undefined), SYMBOL_DELAY_MS);
    return () => clearTimeout(timer);
  }, [source, symbolMode, mode.text]);

  // Results stream in: read them again on every `searchChanged`.
  useEffect(() => {
    if (!symbolMode) return;
    const n = ++asked.current;
    void source.symbolResults().then(
      (r) => {
        if (n === asked.current) setSymbols(r);
      },
      () => undefined,
    );
  }, [source, symbolMode, tick, mode.text]);

  // Closing stops the servers' work (if any was asked for).
  const usedSymbols = useRef(false);
  if (symbolMode) usedSymbols.current = true;
  useEffect(
    () => () => {
      if (usedSymbols.current) void source.cancelSymbolSearch().catch(() => undefined);
    },
    [source],
  );

  const shown = symbolMode && symbols?.query === mode.text ? symbols.symbols : [];
  const paths = symbolMode ? [] : (reply?.paths ?? []);
  const count = symbolMode ? shown.length : paths.length;
  const choose = (i: number) => {
    if (symbolMode) {
      if (!symbols || shown[i] === undefined) return;
      close();
      void source.openSymbol(symbols.queryGeneration, i).catch(() => undefined);
      return;
    }
    const path = paths[i];
    if (path === undefined) return;
    close();
    open(path);
  };
  const status = symbolMode ? symbolStatus(symbols, mode.text) : null;
  return (
    <div className="palette" role="dialog" aria-modal="true" aria-label="Go to file or symbol">
      <input
        autoFocus
        role="combobox"
        aria-label="Go to file or symbol"
        aria-expanded="true"
        aria-controls="quick-open-list"
        aria-activedescendant={index < count ? `quick-open-${index}` : undefined}
        placeholder="Type a file name, or # and a symbol name"
        spellCheck={false}
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          setIndex(0);
        }}
        onBlur={close}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") setIndex((i) => Math.min(i + 1, count - 1));
          else if (e.key === "ArrowUp") setIndex((i) => Math.max(i - 1, 0));
          else if (e.key === "Enter") choose(index);
          else if (e.key === "Escape") close();
          else return;
          e.preventDefault();
        }}
      />
      <ul id="quick-open-list" role="listbox">
        {!symbolMode && reply && !reply.ready && <li className="none">Listing files…</li>}
        {!symbolMode && reply?.ready && paths.length === 0 && <li className="none">No matching files</li>}
        {status !== null && <li className="none">{status}</li>}
        {shown.map((s, i) => (
          <li
            key={`${i}:${s.name}:${s.path}`}
            id={`quick-open-${i}`}
            role="option"
            aria-selected={i === index}
            className={s.external ? "external" : undefined}
            title={s.external ? `${s.path} (outside the workspace)` : s.path}
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => choose(i)}
          >
            <span>
              {s.name} <small>{s.kind}</small>
            </span>
            <kbd>
              {s.container ? `${s.container} · ` : ""}
              {s.path}
              {s.line !== null ? `:${s.line + 1}` : ""}
            </kbd>
          </li>
        ))}
        {symbolMode && symbols?.query === mode.text && symbols.truncated && <li className="none">More symbols match; type more of the name</li>}
        {paths.map((p, i) => (
          <li
            key={p}
            id={`quick-open-${i}`}
            role="option"
            aria-selected={i === index}
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => choose(i)}
          >
            <span>{p.split("/").pop()}</span>
            <kbd>{p}</kbd>
          </li>
        ))}
      </ul>
    </div>
  );
}
