// Local history and recent file operations (Phase 3 task 004).
//
// The core keeps the copies (opt-in per workspace folder, private, never
// uploaded) and runs file operations as checked transactions; this panel
// only lists them. Comparing reads a copy first (`history_text`, which
// answers `loading` until `historyChanged`); restoring goes through the
// ordinary review, so nothing is written until the user saves.
import { useEffect, useRef, useState } from "react";
import type { WireDeletedFiles, WireFileOperation, WireHistory, WireHistoryEntry, WireHistoryText } from "../bridge/protocol";

export interface HistorySource {
  historyState(path: string): Promise<WireHistory>;
  setHistoryEnabled(folder: string, enabled: boolean): Promise<void>;
  historyText(id: string): Promise<WireHistoryText>;
  historyRestore(path: string, id: string): Promise<void>;
  historyDeleted(): Promise<WireDeletedFiles>;
  clearHistory(folder: string): Promise<void>;
  fileOperations(): Promise<WireFileOperation[]>;
  undoFileOperation(id: string): Promise<void>;
}

/** What to do once a copy's text is read. */
type Pending = { id: string; run(text: string): void };

export function formatTime(ms: number, now = Date.now()): string {
  const d = new Date(ms);
  const sameDay = new Date(now).toDateString() === d.toDateString();
  return sameDay ? d.toLocaleTimeString() : d.toLocaleString();
}

/** A file operation's state, in words. */
export function operationStatus(op: WireFileOperation): string {
  if (op.running) return "running…";
  if (op.undone) return "undone";
  if (op.failed) return `${op.completed} of ${op.steps.length} done`;
  return "done";
}

export function HistoryPanel({
  source,
  tick,
  path,
  compare,
  fail,
}: {
  source: HistorySource;
  /** Moves on `historyChanged`. */
  tick: number;
  /** The active document's workspace-relative path. */
  path: string | null;
  /** Show a copy beside the active editor. */
  compare(entry: WireHistoryEntry, text: string): void;
  fail(what: string, err: unknown): void;
}) {
  const [history, setHistory] = useState<WireHistory | null>(null);
  const [deleted, setDeleted] = useState<WireDeletedFiles | null>(null);
  const [operations, setOperations] = useState<WireFileOperation[]>([]);
  const [confirmClear, setConfirmClear] = useState(false);
  const pending = useRef<Pending | null>(null);
  // The workbench passes a new function each render; reading it through a
  // ref keeps the effect below from re-running for that.
  const failRef = useRef(fail);
  failRef.current = fail;

  // Re-read everything shown on every change; a waiting read finishes.
  useEffect(() => {
    let live = true;
    if (path) source.historyState(path).then((h) => live && setHistory(h), () => live && setHistory(null));
    else setHistory(null);
    source.historyDeleted().then((d) => live && setDeleted(d), () => undefined);
    source.fileOperations().then((o) => live && setOperations(o), () => undefined);
    const waiting = pending.current;
    if (waiting) {
      source.historyText(waiting.id).then(
        (t) => {
          if (pending.current !== waiting || t.status === "loading") return;
          pending.current = null;
          if (t.status === "ready") waiting.run(t.text);
          else failRef.current("Could not read the copy", t.message);
        },
        (e: unknown) => failRef.current("Could not read the copy", e),
      );
    }
    return () => {
      live = false;
    };
  }, [source, tick, path]);

  /** Run `then` with a copy's text, now or after it is read. */
  const withText = (id: string, then: (text: string) => void) => {
    pending.current = { id, run: then };
    source.historyText(id).then(
      (t) => {
        if (t.status === "loading" || pending.current?.id !== id) return;
        pending.current = null;
        if (t.status === "ready") then(t.text);
        else fail("Could not read the copy", t.message);
      },
      (e: unknown) => fail("Could not read the copy", e),
    );
  };

  const restore = (file: string, id: string) =>
    withText(id, () => void source.historyRestore(file, id).catch((e: unknown) => fail("Could not restore", e)));

  const folder = history ? history.folder : null;
  const enabled = history?.status === "ready" || history?.status === "excluded" ? history.enabled : history?.status === "loading";
  const toggle = (on: boolean) => {
    if (folder === null) return;
    void source.setHistoryEnabled(folder, on).catch((e: unknown) => fail("Could not change local history", e));
  };

  return (
    <div className="history-panel">
      <h2>Local History</h2>
      {!path && <p className="muted">Open a file to see its history.</p>}
      {path && history && (
        <section aria-label={`History of ${path}`}>
          <label className="history-toggle">
            <input type="checkbox" checked={enabled} onChange={(e) => toggle(e.target.checked)} /> Keep local copies for{" "}
            {folder ? folder : "this folder"}
          </label>
          <p className="muted">Copies stay on this computer, in a private folder, and are never uploaded.</p>
          {history.status === "off" && <p className="muted">Local history is off for this folder.</p>}
          {history.status === "excluded" && <p className="muted">{path} is never copied: {history.reason}.</p>}
          {history.status === "loading" && <p className="muted">Loading…</p>}
          {history.status === "ready" && history.entries.length === 0 && <p className="muted">No copies of {path} yet.</p>}
          {history.status === "ready" && history.entries.length > 0 && (
            <ul className="history-list" aria-label="Copies">
              {history.entries.map((entry) => (
                <li key={entry.id}>
                  <span>{entry.label}</span> <span className="muted">{formatTime(entry.time)}</span>{" "}
                  <button type="button" onClick={() => withText(entry.id, (text) => compare(entry, text))}>
                    Compare
                  </button>{" "}
                  <button type="button" onClick={() => restore(path, entry.id)}>
                    Restore…
                  </button>
                </li>
              ))}
            </ul>
          )}
          {folder !== null && (
            <p>
              {confirmClear ? (
                <>
                  Remove every kept copy of this folder&apos;s files?{" "}
                  <button
                    type="button"
                    onClick={() => {
                      setConfirmClear(false);
                      void source.clearHistory(folder).catch((e: unknown) => fail("Could not clear local history", e));
                    }}
                  >
                    Remove copies
                  </button>{" "}
                  <button type="button" onClick={() => setConfirmClear(false)}>
                    Cancel
                  </button>
                </>
              ) : (
                <button type="button" onClick={() => setConfirmClear(true)}>
                  Clear History…
                </button>
              )}
            </p>
          )}
        </section>
      )}
      <section aria-label="Deleted files">
        <h3>Deleted Files</h3>
        {deleted?.status === "loading" && <p className="muted">Loading…</p>}
        {deleted?.status === "listed" && deleted.files.length === 0 && <p className="muted">No deleted files with copies.</p>}
        {deleted?.status === "listed" && deleted.files.length > 0 && (
          <ul className="history-list">
            {deleted.files.map((f) => (
              <li key={f.path}>
                <span>{f.path}</span> <span className="muted">{formatTime(f.entry.time)}</span>{" "}
                <button type="button" onClick={() => restore(f.path, f.entry.id)}>
                  Restore…
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
      <section aria-label="File operations">
        <h3>File Operations</h3>
        {operations.length === 0 && <p className="muted">None yet.</p>}
        <ul className="history-list">
          {operations.map((op) => (
            <li key={op.id}>
              <span title={op.steps.join("\n")}>{op.title}</span>{" "}
              <span className="muted">{operationStatus(op)}</span>
              {op.failed && <div className="muted">{op.failed}</div>}{" "}
              <button
                type="button"
                disabled={!op.undoable}
                onClick={() => void source.undoFileOperation(op.id).catch((e: unknown) => fail("Could not undo", e))}
              >
                Undo
              </button>
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
