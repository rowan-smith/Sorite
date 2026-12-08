// Find and replace in the active document, through the core's search (the
// same matching as the egui editor). Matches come back for a core revision
// and are drawn only when they describe the text the editor shows; the bar
// searches again whenever the confirmed revision moves. Replacements are
// core edits and reach the editor like any backend change.
import { EditorSelection } from "@codemirror/state";
import { useEffect, useRef, useState } from "react";
import type { WireQuery } from "../bridge/generated/contract";
import type { Host } from "../bridge/host";
import type { EditorHandle } from "../editor/Editor";
import { mapConfirmed, matchDecorations, nextMatch, setMatches } from "../editor/find";

interface Props {
  host: Host;
  doc: string;
  handle: EditorHandle | null;
  /** The core's confirmed revision of the document (searches again when it moves). */
  revision: string | undefined;
  replace: boolean;
  /** Text to start with (the selection when the bar opened). */
  initial: string;
  close(): void;
  fail(what: string, err: unknown): void;
}

/** Shortest time between two searches started by the bar. */
const FIND_THROTTLE_MS = 80;

interface Found {
  revision: string;
  ranges: [number, number][];
  truncated: boolean;
}

export function FindBar({ host, doc, handle, revision, replace, initial, close, fail }: Props) {
  const [pattern, setPattern] = useState(initial);
  const [replacement, setReplacement] = useState("");
  const [regex, setRegex] = useState(false);
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [wholeWord, setWholeWord] = useState(false);
  const [found, setFound] = useState<Found | null>(null);
  const [error, setError] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  // After a replacement, select the next match once the new answer is in.
  const selectNext = useRef(false);
  const query: WireQuery = { pattern, regex, caseSensitive, wholeWord };
  const queryKey = JSON.stringify(query);

  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  // Search on every change of the query or of the core's text: at once
  // when the last search started at least FIND_THROTTLE_MS ago, otherwise
  // when that much time has passed (a throttle, not a debounce, so steady
  // typing in the editor or the field never postpones the search forever).
  const lastSearch = useRef(-Infinity);
  useEffect(() => {
    if (!pattern) {
      setFound(null);
      setError(null);
      return;
    }
    const abort = new AbortController();
    const wait = Math.max(0, lastSearch.current + FIND_THROTTLE_MS - performance.now());
    const timer = setTimeout(() => {
      lastSearch.current = performance.now();
      host.find(doc, query, abort.signal).then(
        (reply) => {
          setError(null);
          setFound({ revision: reply.revision, ranges: reply.matches, truncated: reply.truncated });
        },
        (err: unknown) => {
          if (abort.signal.aborted) return;
          setFound(null);
          setError(err && typeof err === "object" && "reason" in err ? String((err as { reason: unknown }).reason) : String(err));
        },
      );
    }, wait);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
    // queryKey stands for the query's fields.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [host, doc, queryKey, revision]);

  // Current matches in editor coordinates (null: they describe other text).
  const shown = (() => {
    if (!found || !handle || found.revision !== handle.sync.confirmedRevision) return null;
    return mapConfirmed(handle.view.state, found.ranges, handle.sync.confirmedLen);
  })();

  // CodeMirror maps the marks through later edits itself; redraw only when
  // the answer or the confirmed text changes.
  const confirmed = handle?.sync.confirmedRevision;
  useEffect(() => {
    handle?.view.dispatch({ effects: setMatches.of(matchDecorations(shown ?? [])) });
    // shown follows from these.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [handle, found, confirmed]);
  useEffect(() => {
    if (selectNext.current && shown) {
      selectNext.current = false;
      go(false);
    }
  });
  useEffect(() => () => handle?.view.dispatch({ effects: setMatches.of(matchDecorations([])) }), [handle]);

  const go = (backwards: boolean) => {
    if (!handle || !shown) return;
    const { main } = handle.view.state.selection;
    const i = nextMatch(shown, main.from, main.to, backwards);
    if (i < 0) return;
    const [from, to] = shown[i]!;
    handle.view.dispatch({ selection: EditorSelection.single(from, to), scrollIntoView: true });
  };

  const replaceOne = async () => {
    if (!handle || !shown || !found) return;
    const { main } = handle.view.state.selection;
    const index = shown.findIndex(([f, t]) => f === main.from && t === main.to);
    if (index < 0) return go(false);
    // The core replaces against its own text: let it see every edit first.
    await handle.sync.settled();
    // Settled: the editor's text is the core's, so offsets agree.
    if (found.revision !== handle.sync.confirmedRevision) return;
    const at = handle.view.state.selection.main;
    try {
      const reply = await host.replace(doc, query, replacement, found.revision, [at.from, at.to]);
      if (reply.status === "replaced") selectNext.current = true;
    } catch (err) {
      fail("Replace", err);
    }
  };

  const replaceAll = async () => {
    if (!handle || !found) return;
    await handle.sync.settled();
    try {
      const reply = await host.replace(doc, query, replacement, handle.sync.confirmedRevision, null);
      if (reply.status === "stale") setFound(null);
    } catch (err) {
      fail("Replace all", err);
    }
  };

  const count = !pattern ? "" : error ? error : !shown ? "…" : `${shown.length}${found?.truncated ? "+" : ""} found`;
  const toggle = (label: string, title: string, value: boolean, set: (v: boolean) => void) => (
    <button type="button" className="find-toggle" aria-pressed={value} title={title} onClick={() => set(!value)}>
      {label}
    </button>
  );
  return (
    <div
      className="find-bar"
      role="search"
      aria-label={replace ? "Find and replace" : "Find"}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          close();
          handle?.view.focus();
        }
      }}
    >
      <input
        ref={input}
        aria-label="Find"
        placeholder="Find"
        spellCheck={false}
        value={pattern}
        onChange={(e) => setPattern(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            go(e.shiftKey);
          }
        }}
      />
      {toggle("Aa", "Match case", caseSensitive, setCaseSensitive)}
      {toggle("W", "Whole word", wholeWord, setWholeWord)}
      {toggle(".*", "Regular expression", regex, setRegex)}
      <span className={`find-count${error ? " error" : ""}`} role="status">
        {count}
      </span>
      <button type="button" onClick={() => go(true)} aria-label="Previous match">
        ‹
      </button>
      <button type="button" onClick={() => go(false)} aria-label="Next match">
        ›
      </button>
      {replace && (
        <>
          <input
            aria-label="Replace"
            placeholder="Replace"
            spellCheck={false}
            value={replacement}
            onChange={(e) => setReplacement(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void replaceOne();
              }
            }}
          />
          <button type="button" onClick={() => void replaceOne()}>
            Replace
          </button>
          <button type="button" onClick={() => void replaceAll()}>
            All
          </button>
        </>
      )}
      <button type="button" className="find-close" aria-label="Close find" onClick={close}>
        ×
      </button>
    </div>
  );
}
