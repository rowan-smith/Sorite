// CodeMirror mounted imperatively: React never holds the document text and
// does not re-render on editor transactions.
import { defaultKeymap } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap } from "@codemirror/language";
import { EditorState, Prec } from "@codemirror/state";
import {
  crosshairCursor,
  drawSelection,
  EditorView,
  highlightActiveLine,
  keymap,
  lineNumbers,
  rectangularSelection,
} from "@codemirror/view";
import { useEffect, useRef } from "react";
import type { DocumentTransport, OpenedDocument } from "../bridge/protocol";
import { type ConvenienceOptions, conveniences } from "./conveniences";
import { matchesField } from "./find";
import { indentFolding } from "./folding";
import { setSpans, spanDecorations, spansField } from "./highlight";
import type { SyncRegistry } from "./registry";
import { DocumentSync, type JournalStore, type SyncObserver } from "./sync";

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
}

const PLAIN: ConvenienceOptions = { autoIndent: false, autoClose: false };

export function Editor({ opened, transport, observer, onCaret, onReady, journal, registry, slot = 0, diag = [], settings, readOnly = false }: Props) {
  const host = useRef<HTMLDivElement>(null);
  // Callbacks may change identity; the editor is created once per document.
  const callbacks = useRef({ onCaret, onReady, settings });
  callbacks.current = { onCaret, onReady, settings };
  const syncRef = useRef<DocumentSync | null>(null);
  const journalKey = journal ? `${journal.prefix}${opened.path}${slot ? `#${slot}` : ""}` : null;

  useEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const sync = new DocumentSync(
      opened.doc,
      transport,
      opened.state,
      {
        ...observer,
        state: (s) => {
          observer.state?.(s);
          requestSpans();
        },
      },
      journal && journalKey ? { store: journal.store, key: journalKey, generation: journal.generation } : null,
    );
    syncRef.current = sync;
    const unregister = registry?.add(sync);
    let spanTimer: ReturnType<typeof setTimeout> | null = null;
    let disposed = false;
    const requestSpans = () => {
      if (spanTimer || disposed || diag.includes("no-spans")) return;
      spanTimer = setTimeout(() => {
        spanTimer = null;
        const { from, to } = view.viewport;
        const fromLine = view.state.doc.lineAt(from).number - 1;
        const toLine = Math.min(view.state.doc.lineAt(to).number + 1, fromLine + 1000);
        void transport.spans(opened.doc, fromLine, toLine).then((reply) => {
          if (disposed || reply.revision !== sync.confirmedRevision) return;
          const set = spanDecorations(view.state, reply.spans, sync.confirmedLen);
          if (set) view.dispatch({ effects: setSpans.of(set) });
        }, () => undefined);
      }, 30);
    };
    const coreKeys = Prec.highest(
      keymap.of([
        { key: "Mod-z", run: () => (sync.undo(), true) },
        { key: "Mod-y", run: () => (sync.redo(), true) },
        { key: "Mod-Shift-z", run: () => (sync.redo(), true) },
        { key: "Mod-s", run: () => (sync.save(), true), preventDefault: true },
      ]),
    );
    const view = new EditorView({
      parent,
      state: EditorState.create({
        doc: opened.text,
        selection: { anchor: opened.state.selection[0], head: opened.state.selection[1] },
        extensions: [
          sync.extensions(),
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
          diag.includes("no-gutter") ? [] : lineNumbers(),
          diag.includes("no-gutter") ? [] : foldGutter(),
          indentFolding,
          bracketMatching(),
          drawSelection(diag.includes("no-blink") ? { cursorBlinkRate: 0 } : {}),
          diag.includes("no-active-line") ? [] : highlightActiveLine(),
          spansField,
          matchesField,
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
      }),
    });
    lifecycle.created++;
    collector?.register(view, null);
    sync.attach(view);
    requestSpans();
    if (!diag.includes("no-focus")) view.focus();
    callbacks.current.onReady?.({ view, sync });
    return () => {
      disposed = true;
      if (spanTimer) clearTimeout(spanTimer);
      unregister?.();
      sync.close();
      syncRef.current = null;
      view.destroy();
      lifecycle.destroyed++;
    };
    // One editor per opened document.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [opened.doc, transport]);

  // Save As moved the document: its journal follows (same view, same sync).
  useEffect(() => {
    if (journalKey) syncRef.current?.renameJournal(journalKey);
  }, [journalKey]);

  return <div className="editor-host" ref={host} />;
}
