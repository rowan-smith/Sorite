import { useCallback, useEffect, useRef, useState } from "react";
import { Host } from "../bridge/host";
import {
  isBridgeError,
  type BridgeEvent,
  type OpenedDocument,
  type RecoverableBuffer,
  type WireState,
  type WorkspaceInfo,
} from "../bridge/protocol";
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

/** A question about unsaved changes, asked in the workbench. */
type Prompt =
  | { kind: "close"; doc: string; path: string }
  | { kind: "reload"; doc: string; path: string }
  | { kind: "switch"; paths: string[] }
  | { kind: "quit"; paths: string[]; unconfirmed: boolean }
  | { kind: "saveAs"; path: string };

/** How long closing, switching and quitting wait for unconfirmed edits. */
const FLUSH_TIMEOUT_MS = 5000;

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
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const [workspace, setWorkspace] = useState<WorkspaceInfo | null>(null);
  const [recoverable, setRecoverable] = useState<RecoverableBuffer[]>([]);
  const editor = useRef<EditorHandle | null>(null);
  const registry = useRef(new SyncRegistry()).current;
  const [compare, setCompare] = useState<DiffBlock | null>(null);
  const hostRef = useRef<Host | null>(null);

  const fail = (what: string, err: unknown) =>
    setNotice({ level: "error", text: `${what}: ${isBridgeError(err) && "detail" in err ? String(err.detail) : JSON.stringify(err)}` });

  const quit = useCallback(
    async (force: boolean, saveAll = false) => {
      const h = hostRef.current;
      if (!h) return;
      // Flush pending edits in every view so the core decides on the real
      // state. Edits the core never confirmed are not in its unsaved list:
      // ask before quitting without them.
      const flushed = await registry.settled(FLUSH_TIMEOUT_MS);
      if (!flushed && !force) {
        setPrompt({ kind: "quit", paths: [], unconfirmed: true });
        return;
      }
      try {
        const reply = await h.quit(force, saveAll);
        if (reply.status === "unsaved") setPrompt({ kind: "quit", paths: reply.paths, unconfirmed: false });
        else if (reply.status === "saveFailed") setNotice({ level: "error", text: reply.messages.join("; ") });
      } catch (err) {
        fail("Could not quit", err);
      }
    },
    [registry],
  );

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
          for (const sync of registry.forDoc(event.doc)) sync.saveFinished();
          if (current && current.sync.doc === event.doc && event.state) setCore(event.state);
          break;
        case "saveFailed":
          for (const sync of registry.forDoc(event.doc)) sync.saveFinished();
          setNotice({ level: "error", text: `Save failed: ${event.message}` });
          break;
        case "documentRenamed":
          setOpened((o) => (o && o.doc === event.doc ? { ...o, path: event.path, language: event.language } : o));
          void hostRef.current?.listFiles().then(setFiles, () => undefined);
          break;
        case "permissionsChanged":
          setWorkspace(event.workspace);
          break;
        case "workspaceChanged":
          // Every document of the old folder is closed on the host.
          pendingOpen.current?.abort();
          editor.current = null;
          setOpened(null);
          setPrompt(null);
          setWorkspace(event.workspace);
          void hostRef.current?.listFiles().then(setFiles, () => setFiles([]));
          void hostRef.current?.listRecoverable().then(setRecoverable, () => setRecoverable([]));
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
        setWorkspace(h.hello.workspace);
        for (const n of h.hello.notices) setNotice({ level: "warning", text: n });
        if (h.hello.workspace) setFiles(await h.listFiles());
        if (h.has("recovery")) void h.listRecoverable().then(setRecoverable, () => undefined);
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
  }, [quit, registry, transport]);

  // A newer open supersedes one still loading: the older is cancelled on
  // the host too, so a slow large file is not opened behind the user's back.
  // Each shown document starts from its own state, not the previous one's.
  useEffect(() => setCore(opened?.state ?? null), [opened?.doc]); // eslint-disable-line react-hooks/exhaustive-deps

  const pendingOpen = useRef<AbortController | null>(null);
  const open = async (path: string) => {
    if (!host) return;
    pendingOpen.current?.abort();
    const controller = new AbortController();
    pendingOpen.current = controller;
    await editor.current?.sync.settled();
    const previous = editor.current?.sync.doc;
    try {
      const doc = await host.open(path, controller.signal);
      if (controller.signal.aborted) return;
      setOpened(doc);
      // The previous view goes away. Its document stays open in the core
      // only while it has unsaved changes (the host refuses that close).
      if (previous) void host.close(previous, false).catch(() => undefined);
    } catch (err) {
      if (isBridgeError(err) && err.kind === "cancelled") return;
      setNotice({ level: "error", text: `Could not open ${path}: ${JSON.stringify(err)}` });
    } finally {
      if (pendingOpen.current === controller) pendingOpen.current = null;
    }
  };

  /** Open a snapshot from an earlier session in place of the shown file. */
  const recover = async (key: string) => {
    if (!host) return;
    await editor.current?.sync.settled();
    const previous = editor.current?.sync.doc;
    try {
      const doc = await host.recover(key);
      setOpened(doc);
      if (previous) void host.close(previous, false).catch(() => undefined);
    } catch (err) {
      fail("Could not recover", err);
    }
    setRecoverable(await host.listRecoverable().catch(() => []));
  };

  const discardRecovery = async (key: string) => {
    if (!host) return;
    await host.discardRecovery(key).catch((err: unknown) => fail("Could not discard", err));
    setRecoverable(await host.listRecoverable().catch(() => []));
  };

  /** Trust or sharing: a grant is confirmed natively by the host; a
   * revocation applies at once. */
  const setPermission = async (permission: "trust" | "sharing", granted: boolean) => {
    if (!host) return;
    try {
      const reply = await host.setPermission(permission, granted);
      if (reply.status === "changed") setWorkspace(reply.workspace);
    } catch (err) {
      fail(granted ? "Could not grant" : "Could not revoke", err);
    }
  };

  /** Close the shown document. Unsaved changes ask first. */
  const closeDocument = async (force: boolean) => {
    const current = editor.current;
    if (!host || !current || !opened) return;
    if (!(await registry.settled(FLUSH_TIMEOUT_MS)) && !force) {
      setNotice({ level: "error", text: "Some edits are not confirmed by the core yet; try again shortly." });
      return;
    }
    try {
      await host.close(current.sync.doc, force);
      editor.current = null;
      setOpened(null);
      setPrompt(null);
    } catch (err) {
      if (isBridgeError(err) && err.kind === "refused") setPrompt({ kind: "close", doc: current.sync.doc, path: opened.path });
      else fail("Could not close", err);
    }
  };

  const saveAndClose = async () => {
    const current = editor.current;
    if (!host || !current) return;
    await current.sync.saveAndWait();
    const state = await host.state(current.sync.doc).catch(() => null);
    if (state && !state.dirty) await closeDocument(false);
    else setNotice({ level: "error", text: "The document was not saved, so it stays open." });
  };

  /** Replace the text with the file on disk. Unsaved changes ask first. */
  const reloadDocument = async (force: boolean) => {
    const current = editor.current;
    if (!host || !current || !opened) return;
    await registry.settled(FLUSH_TIMEOUT_MS);
    try {
      await host.reload(current.sync.doc, force);
      setPrompt(null);
    } catch (err) {
      if (isBridgeError(err) && err.kind === "refused" && !force) {
        setPrompt({ kind: "reload", doc: current.sync.doc, path: opened.path });
      } else fail("Could not reload", err);
    }
  };

  const saveAs = async (path: string) => {
    const current = editor.current;
    if (!current) return;
    const result = await current.sync.saveAs(path);
    if (result.ok) setPrompt(null);
    else fail(`Could not save as ${path}`, result.error);
  };

  /** Open another folder (chosen in the host's native folder chooser). */
  const switchWorkspace = async (force: boolean) => {
    if (!host) return;
    if (!(await registry.settled(FLUSH_TIMEOUT_MS)) && !force) {
      setNotice({ level: "error", text: "Some edits are not confirmed by the core yet; try again shortly." });
      return;
    }
    try {
      const reply = await host.switchWorkspace(force);
      if (reply.status === "unsaved") setPrompt({ kind: "switch", paths: reply.paths });
      else setPrompt(null);
      // "opened" arrives as the workspaceChanged event too.
    } catch (err) {
      fail("Could not open another folder", err);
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
  // `core` follows the shown document's replies; a document just opened
  // (or recovered) starts from its open state.
  const dirty = (core?.dirty ?? opened?.state.dirty ?? false) || status.kind === "pending";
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
        {host && (
          <button type="button" className="open-folder" onClick={() => void switchWorkspace(false)}>
            Open Folder…
          </button>
        )}
      </nav>
      <main className="main">
        {opened && (
          <div className="tabs" role="tablist">
            <span role="tab" aria-selected="true">
              {opened.path}
              {dirty ? " •" : ""}
            </span>
            {/* In the tab row, so the editor does not move (window checks
                click at fixed positions). Task 006 builds the real toolbar. */}
            <span className="file-actions" role="toolbar" aria-label="File">
              <button type="button" onClick={() => editor.current?.sync.save()}>Save</button>
              <button type="button" onClick={() => setPrompt({ kind: "saveAs", path: opened.path })}>Save As…</button>
              <button type="button" onClick={() => void reloadDocument(false)}>Reload</button>
              <button type="button" onClick={() => void closeDocument(false)}>Close</button>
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
        {recoverable.length > 0 && (
          <div className="banner" role="region" aria-label="Unsaved changes from an earlier session">
            Unsaved changes from an earlier session:
            <ul className="recoverable">
              {recoverable.slice(0, 5).map((r) => (
                <li key={r.key}>
                  {r.path} ({new Date(r.savedAt * 1000).toLocaleString()}){" "}
                  <button type="button" onClick={() => void recover(r.key)}>Recover</button>{" "}
                  <button type="button" onClick={() => void discardRecovery(r.key)}>Discard</button>
                </li>
              ))}
            </ul>
            {recoverable.length > 5 && <span>{recoverable.length - 5} more after these.</span>}
          </div>
        )}
        {prompt && (
          <PromptBanner
            prompt={prompt}
            cancel={() => setPrompt(null)}
            actions={{
              saveAndClose: () => void saveAndClose(),
              closeWithoutSaving: () => void closeDocument(true),
              reloadDiscarding: () => void reloadDocument(true),
              switchDiscarding: () => void switchWorkspace(true),
              saveAllAndQuit: () => void quit(false, true),
              quitWithoutSaving: () => void quit(true),
              saveAs: (path) => void saveAs(path),
            }}
          />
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
        {workspace && (
          <>
            <button
              type="button"
              className="status-button"
              title={workspace.trusted ? "Trusted: click to restrict this folder" : "Restricted: click to trust this folder"}
              onClick={() => void setPermission("trust", !workspace.trusted)}
            >
              {workspace.trusted ? "Trusted" : "Restricted"}
            </button>
            <button
              type="button"
              className="status-button"
              title={workspace.sharing ? "Sharing with external services is allowed: click to turn it off" : "Sharing with external services is off: click to allow it"}
              onClick={() => void setPermission("sharing", !workspace.sharing)}
            >
              {workspace.sharing ? "Sharing on" : "Sharing off"}
            </button>
          </>
        )}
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

interface PromptActions {
  saveAndClose(): void;
  closeWithoutSaving(): void;
  reloadDiscarding(): void;
  switchDiscarding(): void;
  saveAllAndQuit(): void;
  quitWithoutSaving(): void;
  saveAs(path: string): void;
}

/** Questions about unsaved changes. The safe choice (Cancel) is always
 * offered; nothing is discarded without an explicit button. */
function PromptBanner({ prompt, cancel, actions }: { prompt: Prompt; cancel: () => void; actions: PromptActions }) {
  const cancelButton = (
    <button type="button" onClick={cancel}>
      Cancel
    </button>
  );
  switch (prompt.kind) {
    case "close":
      return (
        <div className="banner" role="alertdialog" aria-label="Unsaved changes">
          {prompt.path} has unsaved changes.{" "}
          <button type="button" onClick={actions.saveAndClose}>Save and close</button>{" "}
          <button type="button" onClick={actions.closeWithoutSaving}>Close without saving</button> {cancelButton}
        </div>
      );
    case "reload":
      return (
        <div className="banner" role="alertdialog" aria-label="Unsaved changes">
          Reloading {prompt.path} discards its unsaved changes.{" "}
          <button type="button" onClick={actions.reloadDiscarding}>Discard and reload</button> {cancelButton}
        </div>
      );
    case "switch":
      return (
        <div className="banner" role="alertdialog" aria-label="Unsaved changes">
          Unsaved changes in {prompt.paths.join(", ")}. Save them first, or discard them to open another folder.{" "}
          <button type="button" onClick={actions.switchDiscarding}>Discard and open another folder</button> {cancelButton}
        </div>
      );
    case "quit":
      return (
        <div className="banner" role="alertdialog" aria-label="Unsaved changes">
          {prompt.unconfirmed
            ? "Some edits have not reached the core yet and would be lost."
            : `Unsaved changes in ${prompt.paths.join(", ")}.`}{" "}
          {!prompt.unconfirmed && (
            <>
              <button type="button" onClick={actions.saveAllAndQuit}>Save all and quit</button>{" "}
            </>
          )}
          <button type="button" onClick={actions.quitWithoutSaving}>Quit without saving</button> {cancelButton}
        </div>
      );
    case "saveAs":
      return (
        <form
          className="banner"
          aria-label="Save As"
          onSubmit={(e) => {
            e.preventDefault();
            const value = new FormData(e.currentTarget).get("path");
            if (typeof value === "string" && value.trim()) actions.saveAs(value.trim());
          }}
        >
          <label>
            Save as (in the folder):{" "}
            <input name="path" defaultValue={prompt.path} autoFocus spellCheck={false} />
          </label>{" "}
          <button type="submit">Save</button> {cancelButton}
        </form>
      );
  }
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
