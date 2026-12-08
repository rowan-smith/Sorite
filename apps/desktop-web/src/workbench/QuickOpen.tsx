// Go to File (Ctrl+P): the core's quick-open list, ranked by the core's
// fuzzy match as you type. The first time, the core lists the folder in
// the background; `tick` moves on `searchChanged` and the list is asked
// again. Arrow keys move, Enter opens, Escape closes.
import { useEffect, useRef, useState } from "react";
import type { QuickOpenReply } from "../bridge/protocol";

export interface QuickOpenSource {
  quickOpen(query: string, limit: number): Promise<QuickOpenReply>;
}

const LIMIT = 50;

export function QuickOpen({ source, tick, open, close }: { source: QuickOpenSource; tick: number; open(path: string): void; close(): void }) {
  const [query, setQuery] = useState("");
  const [reply, setReply] = useState<QuickOpenReply | null>(null);
  const [index, setIndex] = useState(0);
  const asked = useRef(0);

  useEffect(() => {
    // Only the latest answer is shown.
    const n = ++asked.current;
    void source.quickOpen(query, LIMIT).then(
      (r) => {
        if (n === asked.current) setReply(r);
      },
      () => undefined,
    );
  }, [source, query, tick]);

  const paths = reply?.paths ?? [];
  const choose = (path: string | undefined) => {
    if (path === undefined) return;
    close();
    open(path);
  };
  return (
    <div className="palette" role="dialog" aria-modal="true" aria-label="Go to file">
      <input
        autoFocus
        role="combobox"
        aria-label="Go to file"
        aria-expanded="true"
        aria-controls="quick-open-list"
        aria-activedescendant={paths[index] !== undefined ? `quick-open-${index}` : undefined}
        placeholder="Type a file name"
        spellCheck={false}
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          setIndex(0);
        }}
        onBlur={close}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") setIndex((i) => Math.min(i + 1, paths.length - 1));
          else if (e.key === "ArrowUp") setIndex((i) => Math.max(i - 1, 0));
          else if (e.key === "Enter") choose(paths[index]);
          else if (e.key === "Escape") close();
          else return;
          e.preventDefault();
        }}
      />
      <ul id="quick-open-list" role="listbox">
        {reply && !reply.ready && <li className="none">Listing files…</li>}
        {reply?.ready && paths.length === 0 && <li className="none">No matching files</li>}
        {paths.map((p, i) => (
          <li
            key={p}
            id={`quick-open-${i}`}
            role="option"
            aria-selected={i === index}
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => choose(p)}
          >
            <span>{p.split("/").pop()}</span>
            <kbd>{p}</kbd>
          </li>
        ))}
      </ul>
    </div>
  );
}
