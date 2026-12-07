import { useCallback, useEffect, useRef, useState } from "react";
import { Host } from "../bridge/host";
import type { BridgeEvent, OpenedDocument, WireState } from "../bridge/protocol";
import { Editor, type EditorHandle } from "../editor/Editor";
import type { Conflict, SyncObserver, SyncStatus } from "../editor/sync";
import { runPerfTyping } from "../perf/typing";
import { runSelftest } from "../perf/selftest";
import type { Transport } from "../bridge/transport";
import { runCompat } from "../perf/compat";
import { runPerfBridge, runPerfCycles } from "../perf/bridge";

interface Notice {
  level: string;
  text: string;
}

/** `transport` reaches the session host; main.tsx picks the adapter. */
export function App({ transport }: { transport: Transport }) {
  const [host, setHost] = useState<Host | null>(null);
  const [files, setFiles] = useState<string[]>([]);
  const [opened, setOpened] = useState<OpenedDocument | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [status, setStatus] = useState<SyncStatus>({ kind: "synced" });
  const [conflict, setConflict] = useState<Conflict | null>(null);
  const [journalOk, setJournalOk] = useState(true);
  const [core, setCore] = useState<WireState | null>(null);
  const [caret, setCaret] = useState<[number, number]>([1, 1]);
  const [unsaved, setUnsaved] = useState<string[] | null>(null);
  const editor = useRef<EditorHandle | null>(null);
  const hostRef = useRef<Host | null>(null);

  const quit = useCallback(async (force: boolean) => {
    const h = hostRef.current;
    if (!h) return;
    // Flush pending edits so the core decides on the real state.
    await editor.current?.sync.settled();
    const reply = await h.quit(force);
    if (reply.status === "unsaved") setUnsaved(reply.paths);
  }, []);

  useEffect(() => {
    let cancelled = false;
    const onEvent = (event: BridgeEvent) => {
      const current = editor.current;
      switch (event.type) {
        case "notice":
          setNotice({ level: event.level, text: event.text });
          break;
        case "closeRequested":
          void quit(false);
          break;
        case "documentChanged":
          if (current && current.sync.doc === event.doc) current.sync.backendChanged(event.revision);
          break;
        case "saved":
          if (current && current.sync.doc === event.doc && event.state) setCore(event.state);
          break;
        case "saveFailed":
          setNotice({ level: "error", text: `Save failed: ${event.message}` });
          break;
        case "changed":
          break;
      }
    };
    Host.connect(onEvent, transport).then(
      async (h) => {
        if (cancelled) return;
        hostRef.current = h;
        setHost(h);
        for (const n of h.hello.notices) setNotice({ level: "warning", text: n });
        if (h.hello.workspace) setFiles(await h.listFiles());
        if (h.hello.selftest) {
          void runSelftest(h);
          return;
        }
        if (h.hello.compat) {
          void runCompat().then((r) => h.report({ metric: "compat", ...r }));
          return;
        }
        if (h.hello.perfCycles) {
          void runPerfCycles(h, h.hello.perfCycles);
          return;
        }
        if (h.hello.perfBridge) {
          void runPerfBridge(h);
          return;
        }
        // `--diag no-editor` / `blank` (004K): workbench without CodeMirror,
        // or an empty page, for the startup and idle CPU breakdowns.
        const noEditor = h.hello.diag.includes("no-editor") || h.hello.diag.includes("blank");
        if (h.hello.initialFile && !noEditor) setOpened(await h.open(h.hello.initialFile));
        else markReady(h);
      },
      (err: unknown) => setNotice({ level: "error", text: `Could not connect to the core: ${JSON.stringify(err)}` }),
    );
    return () => {
      cancelled = true;
    };
  }, [quit, transport]);

  const open = async (path: string) => {
    if (!host) return;
    await editor.current?.sync.settled();
    try {
      setOpened(await host.open(path));
    } catch (err) {
      setNotice({ level: "error", text: `Could not open ${path}: ${JSON.stringify(err)}` });
    }
  };

  const observer: SyncObserver = {
    status: setStatus,
    state: setCore,
    conflict: setConflict,
    journal: setJournalOk,
    refused: (reason) => setNotice({ level: "error", text: `Edit refused: ${reason}` }),
  };

  const onReady = (handle: EditorHandle) => {
    editor.current = handle;
    const h = hostRef.current;
    if (!h) return;
    if (h.hello.perfTyping) void runPerfTyping(h, handle, h.hello.perfTyping);
    else markReady(h);
  };

  if (host?.hello.diag.includes("blank")) return <div />;
  const diagCss = [
    host?.hello.diag.includes("no-scrollbar") && ".cm-scroller{scrollbar-width:none}.cm-scroller::-webkit-scrollbar{display:none}",
    host?.hello.diag.includes("no-overflow") && ".cm-scroller{overflow:hidden!important}",
  ].filter(Boolean).join("");
  const workspace = host?.hello.workspace;
  const dirty = (core?.dirty ?? false) || status.kind === "pending";
  return (
    <div className="workbench">
      {diagCss && <style>{diagCss}</style>}
      <nav className="sidebar" aria-label="Files">
        <h2>{workspace?.name ?? "No folder"}</h2>
        {files.map((f) => (
          <button key={f} type="button" aria-current={opened?.path === f} onClick={() => void open(f)}>
            {f}
          </button>
        ))}
      </nav>
      <main className="main">
        {opened && (
          <div className="tabs" role="tablist">
            <span role="tab" aria-selected="true">
              {opened.path}
              {dirty ? " •" : ""}
            </span>
          </div>
        )}
        {notice && (
          <div className={`banner ${notice.level === "error" ? "error" : ""}`} role="status">
            {notice.text} <button type="button" onClick={() => setNotice(null)}>Dismiss</button>
          </div>
        )}
        {conflict && (
          <div className="banner error" role="alert">
            Some of your edits could not be merged with the core's copy ({conflict.reason}). Your version
            is kept until you discard it:{" "}
            <button type="button" onClick={() => void navigator.clipboard.writeText(conflict.localText)}>Copy my version</button>{" "}
            <button type="button" onClick={() => editor.current?.sync.resolveConflict()}>Discard it</button>
          </div>
        )}
        {!journalOk && (
          <div className="banner" role="status">
            Unconfirmed edits are too large to keep across a reload; they are still in the editor.
          </div>
        )}
        {status.kind === "stalled" && <div className="banner">Waiting for the core: {status.reason}</div>}
        {unsaved && (
          <div className="banner" role="alertdialog" aria-label="Unsaved changes">
            Unsaved changes in {unsaved.join(", ")}.{" "}
            <button type="button" onClick={() => void quit(true)}>Quit without saving</button>{" "}
            <button type="button" onClick={() => setUnsaved(null)}>Cancel</button>
          </div>
        )}
        {opened && host ? (
          <Editor
            key={opened.doc}
            opened={opened}
            transport={host}
            observer={observer}
            onCaret={(line, col) => setCaret([line, col])}
            onReady={onReady}
            diag={host.hello.diag}
            journal={{ store: sessionJournal, prefix: `sorite.journal.${host.generation}.`, generation: host.generation }}
          />
        ) : (
          <div className="empty">Open a file</div>
        )}
      </main>
      <footer className="status">
        <span>{workspace ? (workspace.trusted ? "Trusted" : "Restricted") : ""}</span>
        {opened && (
          <>
            <span>
              Ln {caret[0]}, Col {caret[1]}
            </span>
            <span>{opened.language}</span>
            <span className={dirty ? "dirty" : ""}>{dirty ? "Modified" : "Saved"}</span>
            <span title="Core revision">r{core?.revision ?? opened.state.revision}</span>
            <span>{status.kind === "pending" ? `syncing ${status.updates}` : status.kind}</span>
          </>
        )}
      </footer>
    </div>
  );
}

const sessionJournal = {
  get: (k: string) => sessionStorage.getItem(k),
  set: (k: string, v: string) => sessionStorage.setItem(k, v),
  remove: (k: string) => sessionStorage.removeItem(k),
};

function markReady(h: Host) {
  requestAnimationFrame(() => requestAnimationFrame(() => void h.perfMark("ready")));
}
