import { useCallback, useEffect, useRef, useState } from "react";
import { Host } from "../bridge/host";
import { isBridgeError, type BridgeEvent, type OpenedDocument, type WireState } from "../bridge/protocol";
import { EditorView } from "@codemirror/view";
import { Editor, editorLifecycle, type EditorHandle } from "../editor/Editor";
import { diffBlock, type DiffBlock } from "../editor/reconcile";
import { SyncRegistry } from "../editor/registry";
import type { Conflict, SyncObserver, SyncStatus } from "../editor/sync";
import type { Transport } from "../bridge/transport";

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
  const registry = useRef(new SyncRegistry()).current;
  const [compare, setCompare] = useState<DiffBlock | null>(null);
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
          // Every view of the document pulls (each is its own replica).
          for (const sync of registry.forDoc(event.doc)) sync.backendChanged(event.revision);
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
        // Diagnostic, self-test and benchmark modes load their code only
        // when asked for, so normal startup never parses it.
        if (h.hello.selftest) {
          void import("../perf/selftest").then(({ runSelftest }) => runSelftest(h));
          return;
        }
        if (h.hello.compat) {
          void import("../perf/compat").then(async ({ runCompat }) => h.report({ metric: "compat", ...(await runCompat()) }));
          return;
        }
        if (h.hello.perfCycles) {
          const cycles = h.hello.perfCycles;
          const mount = h.hello.diag.includes("cycles-bridge") ? null : editorMount();
          void import("../perf/bridge").then(({ runPerfCycles }) => runPerfCycles(h, cycles, mount));
          return;
        }
        if (h.hello.perfBridge) {
          void import("../perf/bridge").then(({ runPerfBridge }) => runPerfBridge(h));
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

  // A newer open supersedes one still loading: the older is cancelled on
  // the host too, so a slow large file is not opened behind the user's back.
  const pendingOpen = useRef<AbortController | null>(null);
  const open = async (path: string) => {
    if (!host) return;
    pendingOpen.current?.abort();
    const controller = new AbortController();
    pendingOpen.current = controller;
    await editor.current?.sync.settled();
    try {
      const doc = await host.open(path, controller.signal);
      if (!controller.signal.aborted) setOpened(doc);
    } catch (err) {
      if (isBridgeError(err) && err.kind === "cancelled") return;
      setNotice({ level: "error", text: `Could not open ${path}: ${JSON.stringify(err)}` });
    } finally {
      if (pendingOpen.current === controller) pendingOpen.current = null;
    }
  };

  const observer: SyncObserver = {
    status: setStatus,
    state: setCore,
    conflict: setConflict,
    journal: setJournalOk,
    refused: (reason) => setNotice({ level: "error", text: `Edit refused: ${reason}` }),
  };

  // `--perf-cycles`: mount documents in the real editor and wait until the
  // view is ready, and later until it has been unmounted.
  const mounted = useRef<{ doc: string; done: () => void } | null>(null);
  const editorMount = () => ({
    show: (doc: OpenedDocument) =>
      new Promise<void>((resolve) => {
        mounted.current = { doc: doc.doc, done: resolve };
        setOpened(doc);
      }),
    hide: async () => {
      await editor.current?.sync.settled();
      editor.current = null;
      setOpened(null);
      // Two frames: React commits the unmount (destroying the view) first.
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    },
    lifecycle: editorLifecycle,
  });

  const onReady = (handle: EditorHandle) => {
    editor.current = handle;
    const waiting = mounted.current;
    if (waiting && waiting.doc === handle.sync.doc) {
      mounted.current = null;
      // Scroll to the end so the viewport, gutter and spans really render.
      handle.view.dispatch({ effects: EditorView.scrollIntoView(handle.view.state.doc.length) });
      requestAnimationFrame(() => requestAnimationFrame(() => waiting.done()));
      return;
    }
    const h = hostRef.current;
    if (!h) return;
    const typing = h.hello.perfTyping;
    if (typing) void import("../perf/typing").then(({ runPerfTyping }) => runPerfTyping(h, handle, typing));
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
            is kept until you decide:{" "}
            {conflict.reason === "resync" && (
              <>
                <button
                  type="button"
                  aria-expanded={compare !== null}
                  onClick={() =>
                    setCompare(compare ? null : diffBlock(editor.current?.view.state.doc.toString() ?? "", conflict.localText))
                  }
                >
                  Compare
                </button>{" "}
                <button
                  type="button"
                  onClick={() => {
                    if (editor.current?.sync.keepLocalVersion()) setCompare(null);
                  }}
                >
                  Keep my version
                </button>{" "}
              </>
            )}
            <button type="button" onClick={() => void navigator.clipboard.writeText(conflict.localText)}>Copy my version</button>{" "}
            <button
              type="button"
              onClick={() => {
                editor.current?.sync.resolveConflict();
                setCompare(null);
              }}
            >
              Discard it
            </button>
            {compare && <ConflictCompare block={compare} />}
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
            registry={registry}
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

/** The differing lines of the core's text and the user's version. */
function ConflictCompare({ block }: { block: DiffBlock }) {
  const side = (title: string, lines: string[], omitted: number) => (
    <figure className="compare-side">
      <figcaption>{title}</figcaption>
      <pre>
        {lines.join("\n")}
        {omitted > 0 ? `\n… ${omitted} more lines` : ""}
      </pre>
    </figure>
  );
  return (
    <div className="compare" aria-label={`Differences from line ${block.line}`}>
      <p>From line {block.line}:</p>
      {side("Now in the editor (the core's text)", block.core, block.omitted.core)}
      {side("Your version", block.mine, block.omitted.mine)}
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
  if (h.hello.engine.renderer.probe) {
    // Off the startup path: once the page is idle.
    const probe = () =>
      void import("../platform/rendererProbe").then(({ webglRenderer }) => {
        const renderer = webglRenderer();
        if (renderer !== null) void h.rendererReport(renderer).catch(() => undefined);
      });
    if ("requestIdleCallback" in window) window.requestIdleCallback(probe, { timeout: 5000 });
    else setTimeout(probe, 2000);
  }
}
