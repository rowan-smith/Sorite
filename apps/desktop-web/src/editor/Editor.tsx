// CodeMirror mounted imperatively: React never holds the document text and
// does not re-render on editor transactions.
import { defaultKeymap } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap } from "@codemirror/language";
import { EditorState, Prec, type StateEffect, Transaction, type TransactionSpec } from "@codemirror/state";
import {
  crosshairCursor,
  drawSelection,
  EditorView,
  highlightActiveLine,
  keymap,
  lineNumbers,
  rectangularSelection,
} from "@codemirror/view";
import { useEffect, useLayoutEffect, useRef } from "react";
import type { DecorationsReply, DiagnosticsReply, DocumentTransport, OpenedDocument } from "../bridge/protocol";
import { type ConvenienceOptions, conveniences } from "./conveniences";
import { blinkIdleMs, blinkTimeout } from "./blink";
import { diagnosticsField, diagnosticsTooltip, setDiagnostics } from "./diagnostics";
import {
  breakpointGutter,
  foregroundDecorations,
  foregroundField,
  ghostField,
  providerDecorations,
  providerField,
  setBreakpoints,
  setForegroundDecorations,
  setProviderDecorations,
} from "./decorations";
import { type DebugMarks, debugField, setDebugMarks } from "./debugView";
import { annotationGutter, setAnnotations } from "./annotations";
import { changeGutter, setChanges } from "./changes";
import { annotationLabels } from "../workbench/vcsHistoryModel";
import { changeMarks } from "../workbench/diffModel";
import type { WireAnnotation, WireDocumentChanges } from "../bridge/protocol";
import { bindInline, type InlineSource } from "./inline";
import { confirmedMapper, matchesField } from "./find";
import { indentFolding } from "./folding";
import { indentGuides } from "./guides";
import { mergeSpans, spanDecorations, spansField } from "./highlight";
import type { SyncRegistry } from "./registry";
import { stickyDefault, stickyScroll } from "./sticky";
import { type SemanticBinding, type SemanticEvents, type SemanticSource, semantics as bindSemantics } from "./semantics";
import { createFollower, hasFollower, leaderMirror } from "./split";
import { DocumentSync, type JournalStore, type StateTarget, type SyncObserver } from "./sync";
import { type ParkableEditor, type ViewLru, viewLru } from "./lifecycle";
import { refresher } from "../bridge/refresh";

// Editor view lifecycle counters, read by the memory cycle benchmark to
// show that closed views are destroyed and then garbage collected.
const lifecycle = { created: 0, destroyed: 0, collected: 0 };
const collector =
  typeof FinalizationRegistry === "function" ? new FinalizationRegistry<null>(() => void lifecycle.collected++) : null;
export function editorLifecycle(): Readonly<typeof lifecycle> {
  return { ...lifecycle };
}

export interface EditorHandle {
  view: EditorView;
  sync: DocumentSync;
  /** Completion, hover, navigation and code actions (when the host has them). */
  semantic: SemanticBinding | null;
}

interface Props {
  opened: OpenedDocument;
  transport: DocumentTransport;
  observer: SyncObserver;
  onCaret?: (line: number, column: number) => void;
  onReady?: (handle: EditorHandle) => void;
  /** Keeps unconfirmed edits across a WebView reload. */
  journal?: { store: JournalStore; prefix: string; generation?: string };
  /** Routes host events to every view of a document. */
  registry?: SyncRegistry;
  /** Which view of this document (0 for the first); keeps journals apart. */
  slot?: number;
  /** `--diag` switches (004K measurements only). */
  diag?: readonly string[];
  /** The user's typing settings (read on each key). */
  settings?: () => ConvenienceOptions;
  /** Presentation only (previews, diffs): the replica refuses typing. */
  readOnly?: boolean;
  /** Where diagnostics come from; asked again whenever `diagnosticsTick` moves. */
  diagnostics?: ((doc: string) => Promise<DiagnosticsReply>) | undefined;
  diagnosticsTick?: number;
  /** False while the editor's tab is hidden: diagnostics changes are then
   * kept back and asked once when it is shown again (H02). */
  visible?: boolean;
  /** Completion, hover and signature help from the core. */
  semantics?: { source: SemanticSource; events: SemanticEvents; unavailable?: (message: string) => void } | undefined;
  /** Decorations from the core's providers for visible lines. */
  decorations?: ((doc: string, fromLine: number, toLine: number) => Promise<DecorationsReply>) | undefined;
  /** Breakpoints of the core (1-based lines); `events` says when they change. */
  breakpoints?:
    | {
        list(doc: string): Promise<number[]>;
        toggle(doc: string, line: number): Promise<boolean>;
        events: Pick<SemanticEvents, "on">;
      }
    | undefined;
  /** The debugger's marks for a document; `events` says when they change. */
  debug?: { marks(doc: string): DebugMarks | null; events: Pick<SemanticEvents, "on"> } | undefined;
  /** Version control change marks; `events` says when the core read them again. */
  changes?: { get(doc: string): Promise<WireDocumentChanges | null>; events: Pick<SemanticEvents, "on"> } | undefined;
  /** Per-line annotations (version control history), when turned on. */
  annotations?:
    | { get(doc: string): Promise<WireAnnotation>; events: Pick<SemanticEvents, "on">; open(repository: string, revision: string): void }
    | undefined;
  /** Inline AI suggestions; `events` says when the core's suggestion changed. */
  inline?: { source: InlineSource; events: Pick<SemanticEvents, "on"> } | undefined;
  /** Drawing settings, read when the editor is created. */
  display?: () => DisplayOptions;
  /** Which editors keep live views (H03); the page's list by default. */
  views?: ViewLru;
}

export interface DisplayOptions {
  indentGuides: boolean;
}

const PLAIN: ConvenienceOptions = { autoIndent: false, autoClose: false };

export function Editor({
  opened,
  transport,
  observer,
  onCaret,
  onReady,
  journal,
  registry,
  slot = 0,
  diag = [],
  settings,
  readOnly = false,
  diagnostics,
  diagnosticsTick = 0,
  visible = true,
  semantics,
  decorations,
  breakpoints,
  debug,
  changes,
  annotations,
  inline,
  display,
  views,
}: Props) {
  const host = useRef<HTMLDivElement>(null);
  // Callbacks may change identity; the editor is created once per document.
  const callbacks = useRef({ onCaret, onReady, settings, diagnostics, decorations, breakpoints, debug, changes, annotations });
  callbacks.current = { onCaret, onReady, settings, diagnostics, decorations, breakpoints, debug, changes, annotations };
  const requestDiagnosticsRef = useRef<() => void>(() => undefined);
  const visibleRef = useRef(visible);
  visibleRef.current = visible;
  const diagnosticsBehind = useRef(false);
  const ensureViewRef = useRef<(() => EditorView) | null>(null);
  const lru = views ?? viewLru;
  const syncRef = useRef<DocumentSync | null>(null);
  const journalKey = journal ? `${journal.prefix}${opened.path}${slot ? `#${slot}` : ""}` : null;

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    let diagnosticsStale = false;
    let semantic: SemanticBinding | null = null;
    // The live view, or null while parked (H03, src/editor/lifecycle.ts):
    // then `parked` holds the whole state and where it was scrolled.
    let view: EditorView | null = null;
    let parked: { state: EditorState; scroll: StateEffect<unknown> } | null = null;
    let spansBehind = false;
    let lastScroll: StateEffect<unknown> | null = null;
    const sync = new DocumentSync(
      opened.doc,
      transport,
      opened.state,
      {
        ...observer,
        state: (s) => {
          observer.state?.(s);
          requestSpans();
          if (diagnosticsStale) requestDiagnostics();
          semantic?.confirmed();
        },
      },
      journal && journalKey ? { store: journal.store, key: journalKey, generation: journal.generation } : null,
    );
    syncRef.current = sync;
    const unregister = registry?.add(sync);
    let spanTimer: ReturnType<typeof setTimeout> | null = null;
    // Lines (0-based, end exclusive) whose spans are current for a revision.
    let covered: { revision: string; from: number; to: number } | null = null;
    let disposed = false;
    const requestSpans = () => {
      if (spanTimer || disposed || diag.includes("no-spans")) return;
      if (!view) {
        // Asked again when the view is rebuilt.
        spansBehind = true;
        return;
      }
      spanTimer = setTimeout(() => {
        spanTimer = null;
        const view = viewOrNull();
        if (!view) {
          spansBehind = true;
          return;
        }
        const { from, to } = view.viewport;
        const doc = view.state.doc;
        const viewFrom = doc.lineAt(from).number - 1;
        const viewTo = doc.lineAt(to).number + 1;
        const revision = sync.confirmedRevision;
        // Lines already coloured for this revision: nothing to ask (H05).
        if (covered && covered.revision === revision && viewFrom >= covered.from && viewTo <= covered.to) return;
        // Scrolling asks one viewport ahead on each side, so the next page
        // is coloured when it is first drawn; an edit asks for the visible
        // lines only (a keystroke stays as cheap as before).
        const edit = covered !== null && covered.revision !== revision && viewFrom >= covered.from && viewTo <= covered.to;
        const margin = edit ? 0 : viewTo - viewFrom;
        const fromLine = Math.max(0, viewFrom - margin);
        const toLine = Math.min(doc.lines, viewTo + margin, fromLine + 1000);
        void transport.spans(opened.doc, fromLine, toLine).then((reply) => {
          if (disposed || reply.revision !== sync.confirmedRevision) return;
          const set = spanDecorations(target.state, reply.spans, sync.confirmedLen);
          if (!set) return;
          const now = target.state.doc;
          const a = now.line(Math.min(fromLine + 1, now.lines)).from;
          const b = now.line(Math.min(Math.max(toLine, 1), now.lines)).to;
          target.dispatch({ effects: mergeSpans.of({ set, from: a, to: b }) });
          covered = { revision: reply.revision, from: fromLine, to: toLine };
        }, () => undefined);
        const fetchDecorations = callbacks.current.decorations;
        void fetchDecorations?.(opened.doc, fromLine, toLine).then((reply) => {
          if (disposed || reply.revision !== sync.confirmedRevision) return;
          const set = providerDecorations(target.state, reply.items, sync.confirmedLen);
          const colours = foregroundDecorations(target.state, reply.foreground, sync.confirmedLen);
          const effects = [];
          if (set) effects.push(setProviderDecorations.of(set));
          if (colours) effects.push(setForegroundDecorations.of(colours));
          if (effects.length) target.dispatch({ effects });
        }, () => undefined);
      }, 30);
    };
    // Diagnostics: asked when told they changed; an answer for another
    // revision is kept back and asked again once the replica catches up.
    // At most one request is in flight; changes during it are coalesced
    // into one follow-up (src/bridge/refresh.ts).
    const diagnosticsRefresh = refresher(async () => {
      const fetch = callbacks.current.diagnostics;
      if (!fetch || disposed) return;
      diagnosticsStale = false;
      await fetch(opened.doc).then((reply) => {
        if (disposed) return;
        if (reply.revision !== sync.confirmedRevision) {
          diagnosticsStale = true;
          return;
        }
        const map = confirmedMapper(target.state, sync.confirmedLen);
        if (!map) {
          diagnosticsStale = true;
          return;
        }
        const items = reply.items.map((d) => ({ ...d, from: map(d.from, 1), to: Math.max(map(d.to, -1), map(d.from, 1)) }));
        target.dispatch({ effects: setDiagnostics.of(items) });
      });
    });
    const requestDiagnostics = () => diagnosticsRefresh.request();
    requestDiagnosticsRef.current = requestDiagnostics;
    // Breakpoints: the core's lines, asked on mount and when they change.
    const bp = readOnly ? undefined : callbacks.current.breakpoints;
    const loadBreakpoints = () => {
      void bp?.list(opened.doc).then((lines) => {
        if (!disposed) target.dispatch({ effects: setBreakpoints.of(lines) });
      }, () => undefined);
    };
    const toggleBreakpoint = (line: number) => {
      // Line numbers are the core's: let it see every edit first.
      void sync.settled().then(() => bp?.toggle(opened.doc, line)).catch(() => undefined);
    };
    const unsubscribeBreakpoints = bp?.events.on(opened.doc, loadBreakpoints);
    const dbg = readOnly ? undefined : callbacks.current.debug;
    const loadDebug = () => {
      if (!disposed && dbg) target.dispatch({ effects: setDebugMarks.of(dbg.marks(opened.doc)) });
    };
    const unsubscribeDebug = dbg?.events.on(opened.doc, loadDebug);
    // Change marks: drawn only for the revision the core diffed; while
    // edits are on their way the old marks move with the text.
    const vcsChanges = readOnly ? undefined : callbacks.current.changes;
    const loadChanges = () => {
      void vcsChanges?.get(opened.doc).then((reply) => {
        if (disposed) return;
        if (!reply) {
          target.dispatch({ effects: setChanges.of(null) });
          return;
        }
        if (reply.revision !== sync.confirmedRevision || sync.unconfirmed() > 0) return;
        target.dispatch({ effects: setChanges.of(changeMarks(reply.hunks, reply.baseLines, reply.baseLabel, target.state.doc.lines)) });
      }, () => undefined);
    };
    const unsubscribeChanges = vcsChanges?.events.on(opened.doc, loadChanges);
    // Annotations: drawn only for the revision the core annotated.
    const vcsAnnotations = readOnly ? undefined : callbacks.current.annotations;
    const loadAnnotations = () => {
      void vcsAnnotations?.get(opened.doc).then((reply) => {
        if (disposed) return;
        if (reply.state === "off" || reply.state === "failed") {
          target.dispatch({ effects: setAnnotations.of(null) });
          return;
        }
        if (reply.state !== "ready" || reply.revision !== sync.confirmedRevision || sync.unconfirmed() > 0) return;
        const repository = reply.repository;
        target.dispatch({
          effects: setAnnotations.of({
            labels: annotationLabels(reply.lines, reply.revisions),
            open: (revision) => callbacks.current.annotations?.open(repository, revision),
          }),
        });
      }, () => undefined);
    };
    const unsubscribeAnnotations = vcsAnnotations?.events.on(opened.doc, loadAnnotations);
    const ghost = inline && !readOnly ? bindInline(opened.doc, inline.source, sync, viewOrNull) : null;
    const unsubscribeInline = ghost && inline ? inline.events.on(opened.doc, ghost.refresh) : null;
    const shown = display?.() ?? { indentGuides: true };
    semantic = semantics && !readOnly ? bindSemantics(semantics.source, sync, viewOrNull, semantics.unavailable) : null;
    const unsubscribeSemantic = semantic && semantics ? semantics.events.on(opened.doc, semantic.refresh) : null;
    const coreKeys = Prec.highest(
      keymap.of([
        { key: "Mod-z", run: () => (sync.undo(), true) },
        { key: "Mod-y", run: () => (sync.redo(), true) },
        { key: "Mod-Shift-z", run: () => (sync.redo(), true) },
        { key: "Mod-s", run: () => (sync.save(), true), preventDefault: true },
      ]),
    );
    const initial = EditorState.create({
        doc: opened.text,
        selection: { anchor: opened.state.selection[0], head: opened.state.selection[1] },
        extensions: [
          sync.extensions(),
          leaderMirror,
          ghost ? ghost.extensions : [],
          semantic ? semantic.extensions : [],
          stickyScroll(stickyDefault()),
          coreKeys,
          // Multi-cursor: the core keeps every range (selections of record)
          // and one multi-range edit is one core undo step.
          EditorState.allowMultipleSelections.of(true),
          rectangularSelection(),
          crosshairCursor(),
          EditorState.readOnly.of(readOnly),
          conveniences(() => callbacks.current.settings?.() ?? PLAIN),
          // No history(): the core owns undo.
          keymap.of([...defaultKeymap, ...foldKeymap]),
          bp && !diag.includes("no-gutter") ? breakpointGutter(toggleBreakpoint) : [],
          diag.includes("no-gutter") ? [] : lineNumbers(),
          vcsAnnotations ? annotationGutter() : [],
          vcsChanges && !diag.includes("no-gutter") ? changeGutter() : [],
          diag.includes("no-gutter") ? [] : foldGutter(),
          indentFolding,
          bracketMatching(),
          drawSelection(diag.includes("no-blink") ? { cursorBlinkRate: 0 } : {}),
          blinkTimeout(blinkIdleMs(diag)),
          diag.includes("no-active-line") ? [] : highlightActiveLine(),
          spansField,
          providerField,
          foregroundField,
          ghostField,
          shown.indentGuides ? indentGuides : [],
          matchesField,
          debugField,
          diagnosticsField,
          diagnosticsTooltip,
          EditorView.updateListener.of((update) => {
            sync.observe(update.transactions);
            if (update.selectionSet || update.docChanged) {
              const head = update.state.selection.main.head;
              const line = update.state.doc.lineAt(head);
              callbacks.current.onCaret?.(line.number, head - line.from + 1);
            }
            if (update.viewportChanged) requestSpans();
          }),
          EditorView.domEventHandlers({ blur: () => sync.flushSelection() }),
          // As in the egui editor: pasted CRLF becomes LF (the file's line
          // ending is restored on save).
          EditorView.clipboardInputFilter.of((text) => text.replace(/\r\n/g, "\n")),
        ],
      });
    const mount = (state: EditorState, scrollTo?: StateEffect<unknown>): EditorView => {
      const created = new EditorView({ parent, state, ...(scrollTo ? { scrollTo } : {}) });
      view = created;
      lastScroll = scrollTo ?? null;
      // A hidden (display: none) view reads as scrolled to the top, so
      // remember where it was while it could still be measured.
      created.scrollDOM.addEventListener(
        "scroll",
        () => {
          if (created.dom.offsetParent !== null) lastScroll = created.scrollSnapshot();
        },
        { passive: true },
      );
      parked = null;
      lifecycle.created++;
      collector?.register(created, null);
      return created;
    };
    // Rebuild a parked view (shown again, or something asked for it).
    const ensureView = (): EditorView => {
      if (view) return view;
      if (!parked || disposed) throw new Error("the editor is closed");
      const created = mount(parked.state, parked.scroll);
      if (spansBehind) {
        spansBehind = false;
        requestSpans();
      }
      lru.touch(parkable);
      return created;
    };
    const parkable: ParkableEditor = {
      visible: () => visibleRef.current,
      live: () => view !== null,
      park: () => {
        if (!view || disposed || hasFollower(view)) return false;
        const state = view.state;
        const scroll = view.dom.offsetParent !== null || !lastScroll ? view.scrollSnapshot() : lastScroll;
        view.destroy();
        view = null;
        parked = { state, scroll };
        lifecycle.destroyed++;
        return true;
      },
    };
    // What the replica drives: the view, or the parked state (backend
    // changes, confirmations and marks keep arriving while parked).
    const target: StateTarget = {
      get state() {
        return view ? view.state : parked!.state;
      },
      dispatch(spec: Transaction | TransactionSpec) {
        if (view) {
          view.dispatch(spec as TransactionSpec);
          return;
        }
        if (!parked) return;
        const tr = spec instanceof Transaction ? spec : parked.state.update(spec);
        parked = { state: tr.state, scroll: parked.scroll };
        sync.observe([tr]);
      },
    };
    function viewOrNull(): EditorView | null {
      return view;
    }
    mount(initial);
    sync.attach(target);
    const removeFromLru = lru.add(parkable);
    requestSpans();
    requestDiagnostics();
    loadBreakpoints();
    loadDebug();
    loadChanges();
    loadAnnotations();
    if (!diag.includes("no-focus")) view!.focus();
    // One handle for the editor's life: `view` rebuilds a parked view.
    const handle: EditorHandle = {
      get view() {
        return ensureView();
      },
      sync,
      semantic,
    };
    ensureViewRef.current = ensureView;
    callbacks.current.onReady?.(handle);
    return () => {
      disposed = true;
      diagnosticsRefresh.dispose();
      if (spanTimer) clearTimeout(spanTimer);
      unregister?.();
      unsubscribeSemantic?.();
      unsubscribeBreakpoints?.();
      unsubscribeDebug?.();
      unsubscribeChanges?.();
      unsubscribeAnnotations?.();
      unsubscribeInline?.();
      ghost?.dispose();
      semantic?.dispose();
      sync.close();
      syncRef.current = null;
      removeFromLru();
      ensureViewRef.current = null;
      if (view) {
        view.destroy();
        lifecycle.destroyed++;
      }
      view = null;
      parked = null;
    };
    // One editor per opened document.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [opened.doc, transport]);

  useEffect(() => {
    if (diagnosticsTick === 0) return;
    if (visibleRef.current) requestDiagnosticsRef.current();
    else diagnosticsBehind.current = true;
  }, [diagnosticsTick]);
  // Shown again: rebuild a parked view before the frame is drawn, and
  // count it as the most recent; hidden: maybe park the oldest views.
  useLayoutEffect(() => {
    if (visible) ensureViewRef.current?.();
    else lru.enforce();
  }, [visible, lru]);
  useEffect(() => {
    if (visible && diagnosticsBehind.current) {
      diagnosticsBehind.current = false;
      requestDiagnosticsRef.current();
    }
  }, [visible]);

  // Save As moved the document: its journal follows (same view, same sync).
  useEffect(() => {
    if (journalKey) syncRef.current?.renameJournal(journalKey);
  }, [journalKey]);

  return <div className="editor-host" ref={host} />;
}

/** The second view of a split: shares the leader's replica (see split.ts). */
export function SplitPane({
  leader,
  transport,
  settings,
  readOnly = false,
}: {
  leader: () => EditorHandle | undefined;
  transport: DocumentTransport;
  settings?: () => ConvenienceOptions;
  readOnly?: boolean;
}) {
  const host = useRef<HTMLDivElement>(null);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  useEffect(() => {
    let follower: { destroy(): void } | null = null;
    let frame = 0;
    let tries = 0;
    // The leader mounts in the same commit; wait for it if needed.
    const attach = () => {
      const lead = leader();
      if (!lead || !host.current) {
        if (tries++ < 120) frame = requestAnimationFrame(attach);
        return;
      }
      follower = createFollower(host.current, lead, transport, () => settingsRef.current?.() ?? PLAIN, readOnly);
    };
    attach();
    return () => {
      cancelAnimationFrame(frame);
      follower?.destroy();
    };
    // One follower per mount.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return <div className="editor-host split-pane" ref={host} />;
}
