// Completion, hover and signature help. The core owns them: it decides when
// typing asks for completion or signature help (replica updates run the
// same typing hooks as the egui editor), filters and selects completion
// entries, and inserts the accepted one (the edit arrives as a backend
// change). This module draws what the core reports and sends keys and
// clicks back. Offsets from the core belong to its revision: they are used
// only when that is the replica's confirmed revision, mapped through
// unconfirmed edits, and through later edits by CodeMirror.
import { type EditorState, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import { EditorView, hoverTooltip, keymap, showTooltip, type Tooltip } from "@codemirror/view";
import type {
  SemanticReply,
  SemanticState,
  WireCompletionEntry,
  WireSemanticAction,
  WireSemanticRequest,
  WireSignature,
} from "../bridge/generated/contract";
import { confirmedMapper } from "./find";

/** What the editor needs from the session host. */
export interface SemanticSource {
  semanticRequest(doc: string, revision: string, request: WireSemanticRequest): Promise<SemanticReply>;
  semanticAction(doc: string, action: WireSemanticAction): Promise<void>;
  semanticState(doc: string): Promise<SemanticState>;
}

/** `semanticChanged` events, by document, for every view of it. */
export class SemanticEvents {
  private readonly listeners = new Map<string, Set<() => void>>();

  on(doc: string, listener: () => void): () => void {
    let set = this.listeners.get(doc);
    if (!set) {
      set = new Set();
      this.listeners.set(doc, set);
    }
    set.add(listener);
    return () => {
      set.delete(listener);
      if (set.size === 0) this.listeners.delete(doc);
    };
  }

  emit(doc: string): void {
    for (const listener of this.listeners.get(doc) ?? []) listener();
  }
}

export interface ShownCompletion {
  anchor: number;
  entries: WireCompletionEntry[];
  selected: number;
  loading: boolean;
}

export interface Shown {
  completion: ShownCompletion | null;
  signature: WireSignature | null;
}

export const setSemantic = StateEffect.define<Shown>();

const EMPTY: Shown = { completion: null, signature: null };

export const semanticField = StateField.define<Shown>({
  create: () => EMPTY,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setSemantic)) return e.value;
    if (!tr.docChanged || !value.completion) return value;
    return { ...value, completion: { ...value.completion, anchor: tr.changes.mapPos(value.completion.anchor, -1) } };
  },
  provide: (f) =>
    showTooltip.computeN([f], (state) => {
      const shown = state.field(f);
      const tips: Tooltip[] = [];
      if (shown.completion) tips.push(completionTooltip(shown.completion));
      if (shown.signature) tips.push(signatureTooltip(state, shown.signature));
      return tips;
    }),
});

/** Entries scrolled into view around the selection. */
function completionTooltip(c: ShownCompletion): Tooltip {
  return {
    pos: c.anchor,
    above: false,
    create() {
      const dom = document.createElement("div");
      dom.className = "cm-sem-completion";
      dom.setAttribute("role", "listbox");
      const list = document.createElement("ul");
      c.entries.forEach((e, i) => {
        const li = document.createElement("li");
        li.className = i === c.selected ? "cm-sem-item cm-sem-selected" : "cm-sem-item";
        li.setAttribute("role", "option");
        li.setAttribute("aria-selected", String(i === c.selected));
        li.dataset.index = String(i);
        if (e.deprecated) li.classList.add("cm-sem-deprecated");
        const kind = document.createElement("span");
        kind.className = "cm-sem-kind";
        kind.textContent = e.kind ?? "";
        const label = document.createElement("span");
        label.className = "cm-sem-label";
        label.textContent = e.label;
        li.append(kind, label);
        list.appendChild(li);
      });
      if (c.entries.length === 0 && c.loading) {
        const li = document.createElement("li");
        li.className = "cm-sem-item cm-sem-loading";
        li.textContent = "Loading…";
        list.appendChild(li);
      }
      dom.appendChild(list);
      const selected = c.entries[c.selected];
      if (selected && (selected.detail || selected.documentation)) {
        const info = document.createElement("div");
        info.className = "cm-sem-info";
        if (selected.detail) {
          const d = document.createElement("div");
          d.className = "cm-sem-detail";
          d.textContent = selected.detail;
          info.appendChild(d);
        }
        if (selected.documentation) {
          const d = document.createElement("div");
          d.className = "cm-sem-doc";
          d.textContent = selected.documentation;
          info.appendChild(d);
        }
        dom.appendChild(info);
      }
      return {
        dom,
        mount() {
          list.querySelector(".cm-sem-selected")?.scrollIntoView({ block: "nearest" });
        },
      };
    },
  };
}

function signatureTooltip(state: EditorState, s: WireSignature): Tooltip {
  return {
    pos: state.selection.main.head,
    above: true,
    create() {
      const dom = document.createElement("div");
      dom.className = "cm-sem-signature";
      const label = document.createElement("div");
      label.className = "cm-sem-sig-label";
      if (s.active) {
        const [from, to] = s.active;
        const strong = document.createElement("strong");
        strong.textContent = s.label.slice(from, to);
        label.append(s.label.slice(0, from), strong, s.label.slice(to));
      } else {
        label.textContent = s.label;
      }
      if (s.overloads) {
        const o = document.createElement("span");
        o.className = "cm-sem-overloads";
        o.textContent = ` ${s.overloads}`;
        label.appendChild(o);
      }
      dom.appendChild(label);
      if (s.documentation) {
        const d = document.createElement("div");
        d.className = "cm-sem-doc";
        d.textContent = s.documentation;
        dom.appendChild(d);
      }
      return { dom };
    },
  };
}

/** The editor's side of one document view. */
export interface SemanticSync {
  readonly doc: string;
  readonly confirmedRevision: string;
  readonly confirmedLen: number;
  unconfirmed(): number;
  settled(): Promise<void>;
}

export interface SemanticBinding {
  extensions: Extension;
  /** Pull the core's state (after `semanticChanged`). */
  refresh(): void;
  /** The replica confirmed a revision: retry an answer kept back. */
  confirmed(): void;
  dispose(): void;
}

const HOVER_WAIT_MS = 3000;

/** Bind the editor to the core's popups. `view` is read lazily: the
 * extensions are created before the view exists. */
export function semantics(source: SemanticSource, sync: SemanticSync, getView: () => EditorView | null): SemanticBinding {
  const doc = sync.doc;
  let disposed = false;
  let stale = false;
  let pulling = false;
  let again = false;
  let hoverWaiter: { at: number; resolve: (text: string | null) => void } | null = null;

  const apply = (state: SemanticState) => {
    const view = getView();
    if (!view || disposed) return;
    if (state.revision !== sync.confirmedRevision) {
      stale = true;
      return;
    }
    const map = confirmedMapper(view.state, sync.confirmedLen);
    if (!map) {
      stale = true;
      return;
    }
    if (hoverWaiter && state.hover && state.hover.at === hoverWaiter.at) {
      hoverWaiter.resolve(state.hover.text);
      hoverWaiter = null;
    }
    const completion = state.completion && { ...state.completion, anchor: map(state.completion.anchor, -1) };
    const next: Shown = { completion, signature: state.signature };
    // Only a real change dispatches: any update cancels a pending hover.
    if (JSON.stringify(next) !== JSON.stringify(view.state.field(semanticField))) {
      view.dispatch({ effects: setSemantic.of(next) });
    }
  };

  const refresh = () => {
    if (disposed) return;
    stale = false;
    if (pulling) {
      again = true;
      return;
    }
    pulling = true;
    void source
      .semanticState(doc)
      .then(apply, () => undefined)
      .finally(() => {
        pulling = false;
        if (again) {
          again = false;
          refresh();
        }
      });
  };

  const act = (action: WireSemanticAction) => void source.semanticAction(doc, action).catch(() => undefined);

  /** Explicit requests go out at a confirmed revision; one retry when the
   * core moved on in between. */
  const request = async (req: WireSemanticRequest) => {
    for (let attempt = 0; attempt < 2; attempt++) {
      await sync.settled();
      const reply = await source.semanticRequest(doc, sync.confirmedRevision, req).catch(() => null);
      if (reply?.status !== "stale") return reply;
    }
    return null;
  };

  const shown = (view: EditorView) => view.state.field(semanticField);
  const hideCompletion = (view: EditorView) => {
    const s = shown(view);
    if (s.completion) view.dispatch({ effects: setSemantic.of({ ...s, completion: null }) });
  };

  const select = (delta: number) => (view: EditorView) => {
    if (!shown(view).completion) return false;
    act({ kind: "select", delta });
    return true;
  };
  const accept = (view: EditorView) => {
    if (!shown(view).completion?.entries.length) return false;
    hideCompletion(view);
    // The core accepts against its text: send pending typing first.
    void sync.settled().then(() => act({ kind: "accept" }));
    return true;
  };

  const keys = Prec.highest(
    keymap.of([
      { key: "Ctrl-Space", run: () => (void request({ kind: "completion" }), true) },
      { key: "Mod-Shift-Space", run: () => (void request({ kind: "signatureHelp" }), true) },
      { key: "ArrowDown", run: select(1) },
      { key: "ArrowUp", run: select(-1) },
      { key: "PageDown", run: select(10) },
      { key: "PageUp", run: select(-10) },
      { key: "Enter", run: accept },
      { key: "Tab", run: accept },
      {
        key: "Escape",
        run: (view) => {
          const s = shown(view);
          if (s.completion) {
            hideCompletion(view);
            act({ kind: "closeCompletion" });
            return true;
          }
          if (s.signature) {
            view.dispatch({ effects: setSemantic.of({ ...s, signature: null }) });
            act({ kind: "closeSignature" });
            return true;
          }
          return false;
        },
      },
    ]),
  );

  // The replica sends a moved caret lazily, so the core does not see it:
  // close here, as the core does when its own caret moves.
  const caretWatch = EditorView.updateListener.of((update) => {
    if (!update.selectionSet || update.docChanged) return;
    if (update.transactions.some((tr) => tr.effects.some((e) => e.is(setSemantic)))) return;
    const s = update.state.field(semanticField);
    if (!s.completion && !s.signature) return;
    update.view.dispatch({ effects: setSemantic.of(EMPTY) });
    if (s.completion) act({ kind: "closeCompletion" });
    if (s.signature) act({ kind: "closeSignature" });
  });

  const clicks = EditorView.domEventHandlers({
    mousedown(event, view) {
      const item = (event.target as HTMLElement).closest?.(".cm-sem-item") as HTMLElement | null;
      const index = item?.dataset.index;
      const c = shown(view).completion;
      if (index === undefined || !c) return false;
      event.preventDefault();
      const delta = Number(index) - c.selected;
      if (delta) act({ kind: "select", delta });
      accept(view);
      return true;
    },
  });

  // Hover asks the core at the pointer when the replica has nothing
  // unconfirmed (so editor and core offsets agree).
  const hover = hoverTooltip(
    async (view, pos) => {
      if (sync.unconfirmed() > 0) return null;
      const revision = sync.confirmedRevision;
      if (view.state.doc.length !== sync.confirmedLen) return null;
      hoverWaiter?.resolve(null);
      const text = new Promise<string | null>((resolve) => {
        hoverWaiter = { at: pos, resolve };
        setTimeout(() => resolve(null), HOVER_WAIT_MS);
      });
      const reply = await source.semanticRequest(doc, revision, { kind: "hover", at: pos }).catch(() => null);
      if (reply?.status !== "requested") {
        hoverWaiter?.resolve(null);
        hoverWaiter = null;
        return null;
      }
      refresh(); // already answered (the same position as before)
      const shownText = await text;
      if (!shownText || disposed) return null;
      return {
        pos,
        above: true,
        create() {
          const dom = document.createElement("div");
          dom.className = "cm-sem-hover";
          dom.textContent = shownText;
          return { dom };
        },
      };
    },
    { hoverTime: 350 },
  );

  return {
    extensions: [keys, semanticField, caretWatch, clicks, hover],
    refresh,
    confirmed: () => {
      if (stale) refresh();
    },
    dispose: () => {
      disposed = true;
      hoverWaiter?.resolve(null);
      hoverWaiter = null;
    },
  };
}
