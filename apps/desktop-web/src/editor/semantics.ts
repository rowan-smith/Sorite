// Completion, hover and signature help. The core owns them: it decides when
// typing asks for completion or signature help (replica updates run the
// same typing hooks as the egui editor), filters and selects completion
// entries, and inserts the accepted one (the edit arrives as a backend
// change). This module draws what the core reports and sends keys and
// clicks back. Offsets from the core belong to its revision: they are used
// only when that is the replica's confirmed revision, mapped through
// unconfirmed edits, and through later edits by CodeMirror. The shortcuts
// that ask (completion, signature help, definition, references, code
// actions) are core commands run by the workbench, so user keybindings
// apply; navigation, location lists and the review of a code
// action's edit are the workbench's.
import { type EditorState, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  hoverTooltip,
  keymap,
  showTooltip,
  type Tooltip,
  WidgetType,
} from "@codemirror/view";
import type {
  SemanticReply,
  SemanticState,
  WireCodeAction,
  WireCompletionEntry,
  WireSemanticAction,
  WireSemanticRequest,
  WireOutline,
  WireSignature,
  WireTemplate,
  WireTokens,
} from "../bridge/generated/contract";
import { confirmedMapper } from "./find";
import { serverFolds, setServerFolds } from "./folding";
import { selectStop, setSnippet, snippets } from "./snippets";

/** What the editor needs from the session host. */
export interface SemanticSource {
  semanticRequest(doc: string, revision: string, request: WireSemanticRequest): Promise<SemanticReply>;
  semanticAction(doc: string, action: WireSemanticAction): Promise<void>;
  semanticState(doc: string): Promise<SemanticState>;
  /** The outline at the core's revision (hosts without it: no outline). */
  semanticOutline?(doc: string): Promise<WireOutline | null>;
  /** Semantic tokens of 0-based lines `[fromLine, toLine)`. */
  semanticTokens?(doc: string, fromLine: number, toLine: number): Promise<WireTokens | null>;
  /** Live and surround templates for the document's language. */
  semanticTemplates?(doc: string): Promise<WireTemplate[]>;
}

const TEMPLATE_WORD = /[\p{L}\p{N}_]/u;

/** The live template whose prefix ends `before` (the line up to the
 * caret): the longest that starts with a word character and is not the
 * tail of a longer word. */
export function liveTemplateAt(before: string, templates: readonly WireTemplate[]): WireTemplate | null {
  let best: WireTemplate | null = null;
  for (const t of templates) {
    if (!t.prefix || !TEMPLATE_WORD.test(t.prefix[0] ?? "") || !before.endsWith(t.prefix)) continue;
    const prior = before.slice(0, before.length - t.prefix.length).slice(-1);
    if (prior && TEMPLATE_WORD.test(prior)) continue;
    if (!best || t.prefix.length > best.prefix.length) best = t;
  }
  return best;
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

export interface ShownActions {
  items: WireCodeAction[];
  /** Moved locally; the core only hears the choice. */
  selected: number;
}

export interface Shown {
  completion: ShownCompletion | null;
  signature: WireSignature | null;
  codeActions: ShownActions | null;
}

export const setSemantic = StateEffect.define<Shown>();

const EMPTY: Shown = { completion: null, signature: null, codeActions: null };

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
      if (shown.codeActions) tips.push(actionsTooltip(state, shown.codeActions));
      return tips;
    }),
});

// ---- outline and occurrences -------------------------------------------------

/** One outline symbol in editor positions (mapped through later edits). */
export interface OutlineItem {
  name: string;
  detail: string | null;
  kind: number;
  from: number;
  to: number;
  nameAt: number;
  depth: number;
}

export interface ShownOutline {
  /** The core revision it was computed for. */
  revision: string;
  items: OutlineItem[];
  truncated: boolean;
}

export const setOutline = StateEffect.define<ShownOutline | null>();

/** The document's outline, kept through typing (mapped) until a fresh one
 * arrives, so breadcrumbs and the outline view do not flicker. */
export const outlineField = StateField.define<ShownOutline | null>({
  create: () => null,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setOutline)) return e.value;
    if (!value || !tr.docChanged) return value;
    const m = tr.changes;
    return {
      ...value,
      items: value.items.map((i) => ({
        ...i,
        from: m.mapPos(i.from, -1),
        to: m.mapPos(i.to, 1),
        nameAt: m.mapPos(i.nameAt, -1),
      })),
    };
  },
});

/** The symbols containing `pos`, outermost first (for breadcrumbs). */
export function symbolsAt(outline: ShownOutline | null, pos: number): OutlineItem[] {
  if (!outline) return [];
  const path: OutlineItem[] = [];
  for (const item of outline.items) {
    if (item.from <= pos && pos <= item.to && item.depth === path.length) path.push(item);
    else if (item.depth < path.length && item.from > pos) break;
  }
  return path;
}

export interface Occurrence {
  from: number;
  to: number;
  write: boolean;
}

export const setOccurrences = StateEffect.define<readonly Occurrence[]>();

const readMark = Decoration.mark({ class: "cm-occurrence" });
const writeMark = Decoration.mark({ class: "cm-occurrence cm-occurrence-write" });

/** Highlights of the symbol under the caret (read and write). */
export const occurrencesField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    for (const e of tr.effects) {
      if (e.is(setOccurrences)) {
        const sorted = [...e.value].sort((a, b) => a.from - b.from);
        return Decoration.set(
          sorted.filter((o) => o.from < o.to).map((o) => (o.write ? writeMark : readMark).range(o.from, o.to)),
        );
      }
    }
    return tr.docChanged ? value.map(tr.changes) : value;
  },
  provide: (f) => EditorView.decorations.from(f),
});

function occurrenceAt(set: DecorationSet, pos: number): boolean {
  let hit = false;
  set.between(pos, pos, (from, to) => {
    if (from <= pos && pos <= to) hit = true;
  });
  return hit;
}

class HintWidget extends WidgetType {
  constructor(
    readonly label: string,
    readonly kind: string | null,
    readonly padLeft: boolean,
    readonly padRight: boolean,
  ) {
    super();
  }
  override eq(other: HintWidget): boolean {
    return (
      other.label === this.label && other.kind === this.kind && other.padLeft === this.padLeft && other.padRight === this.padRight
    );
  }
  toDOM(): HTMLElement {
    const span = document.createElement("span");
    span.className = `cm-inlay${this.kind ? ` cm-inlay-${this.kind}` : ""}`;
    if (this.padLeft) span.classList.add("cm-inlay-pad-left");
    if (this.padRight) span.classList.add("cm-inlay-pad-right");
    span.textContent = this.label;
    span.setAttribute("aria-hidden", "true");
    return span;
  }
  override ignoreEvent(): boolean {
    return false;
  }
}

export interface Hint {
  at: number;
  label: string;
  kind: string | null;
  padLeft: boolean;
  padRight: boolean;
}

export const setHints = StateEffect.define<readonly Hint[]>();

/** Inlay hints (types, parameter names) as widgets; mapped through typing. */
export const hintsField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    for (const e of tr.effects) {
      if (e.is(setHints)) {
        const sorted = [...e.value].sort((a, b) => a.at - b.at);
        return Decoration.set(
          sorted.map((h) =>
            Decoration.widget({ widget: new HintWidget(h.label, h.kind, h.padLeft, h.padRight), side: 1 }).range(h.at),
          ),
        );
      }
    }
    return tr.docChanged ? value.map(tr.changes) : value;
  },
  provide: (f) => EditorView.decorations.from(f),
});

/** Theme classes for semantic token types (the syntax colours, so every
 * theme applies); unknown types draw nothing. */
const TOKEN_CLASS: Record<string, string> = {
  namespace: "tok-module",
  type: "tok-type",
  class: "tok-type",
  enum: "tok-type",
  interface: "tok-type",
  struct: "tok-type",
  typeParameter: "tok-type",
  parameter: "tok-variable",
  variable: "tok-variable",
  property: "tok-property",
  enumMember: "tok-constant",
  function: "tok-function",
  method: "tok-function",
  macro: "tok-macro",
  keyword: "tok-keyword",
  modifier: "tok-keyword",
  comment: "tok-comment",
  string: "tok-string",
  regexp: "tok-string",
  number: "tok-number",
  operator: "tok-operator",
  decorator: "tok-attribute",
};

export interface Token {
  from: number;
  to: number;
  cls: string;
}

/** Decode `semantic_tokens` data (start, length, type, modifier bits). */
export function decodeTokens(t: WireTokens, map: (pos: number, assoc: -1 | 1) => number): Token[] {
  const out: Token[] = [];
  const marks = new Map<number, string>();
  t.modifiers.forEach((m, i) => {
    if (m === "deprecated") marks.set(i, "cm-st-deprecated");
    else if (m === "defaultLibrary") marks.set(i, "cm-st-library");
  });
  for (let i = 0; i + 3 < t.data.length; i += 4) {
    const [start, len, type, mods] = [t.data[i]!, t.data[i + 1]!, t.data[i + 2]!, t.data[i + 3]!];
    const base = TOKEN_CLASS[t.types[type] ?? ""];
    let extra = "";
    for (const [bit, cls] of marks) if (mods & (1 << bit)) extra += ` ${cls}`;
    if (!base && !extra) continue;
    const from = map(start, 1);
    const to = map(start + len, -1);
    if (to > from) out.push({ from, to, cls: `cm-st${base ? ` ${base}` : ""}${extra}` });
  }
  return out;
}

export const setTokens = StateEffect.define<readonly Token[]>();

/** Semantic highlighting over the syntax colours (innermost wins). */
export const tokensField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    for (const e of tr.effects) {
      if (e.is(setTokens)) {
        return Decoration.set(
          e.value.map((t) => Decoration.mark({ class: t.cls }).range(t.from, t.to)),
          true,
        );
      }
    }
    return tr.docChanged ? value.map(tr.changes) : value;
  },
  provide: (f) => Prec.high(EditorView.decorations.from(f)),
});

class LensWidget extends WidgetType {
  constructor(
    readonly lenses: readonly { index: number; title: string; runnable: boolean }[],
    readonly indent: string,
  ) {
    super();
  }
  override eq(other: LensWidget): boolean {
    return other.indent === this.indent && JSON.stringify(other.lenses) === JSON.stringify(this.lenses);
  }
  toDOM(): HTMLElement {
    const div = document.createElement("div");
    div.className = "cm-lens";
    div.style.paddingLeft = `${this.indent.length}ch`;
    this.lenses.forEach((l, i) => {
      if (i > 0) div.append(" | ");
      const span = document.createElement(l.runnable ? "button" : "span");
      span.textContent = l.title;
      if (l.runnable) {
        span.className = "cm-lens-run";
        span.dataset.lens = String(l.index);
        (span as HTMLButtonElement).type = "button";
      } else {
        span.title = "Shown by the language server; Sorite does not run server commands";
      }
      div.appendChild(span);
    });
    return div;
  }
  override ignoreEvent(): boolean {
    return false;
  }
}

export interface Lens {
  index: number;
  at: number;
  title: string;
  runnable: boolean;
}

export const setLenses = StateEffect.define<readonly Lens[]>();

/** Code lenses as a line of text above the lines they belong to. */
export const lensesField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    for (const e of tr.effects) {
      if (e.is(setLenses)) {
        const byLine = new Map<number, Lens[]>();
        for (const l of e.value) {
          if (l.at > tr.state.doc.length) continue;
          const from = tr.state.doc.lineAt(l.at).from;
          byLine.set(from, [...(byLine.get(from) ?? []), l]);
        }
        const ranges = [...byLine.entries()]
          .sort((a, b) => a[0] - b[0])
          .map(([from, lenses]) => {
            const text = tr.state.doc.lineAt(from).text;
            const indent = text.slice(0, text.length - text.trimStart().length);
            return Decoration.widget({ widget: new LensWidget(lenses, indent), block: true, side: -1 }).range(from);
          });
        return Decoration.set(ranges);
      }
    }
    return tr.docChanged ? value.map(tr.changes) : value;
  },
  provide: (f) => EditorView.decorations.from(f),
});

/** Lines of semantic tokens asked beyond the viewport. */
const TOKEN_MARGIN_LINES = 200;

const HINT_DELAY_MS = 150;
/** Lines asked beyond the viewport, so short scrolls need no request. */
const HINT_MARGIN_LINES = 60;

const WORD = /[\p{L}\p{N}_$]/u;
const OCCURRENCE_DELAY_MS = 250;
const OUTLINE_DELAY_MS = 400;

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

function actionsTooltip(state: EditorState, a: ShownActions): Tooltip {
  return {
    pos: state.selection.main.head,
    above: false,
    create() {
      const dom = document.createElement("div");
      dom.className = "cm-sem-actions";
      dom.setAttribute("role", "menu");
      const list = document.createElement("ul");
      if (a.items.length === 0) {
        const li = document.createElement("li");
        li.className = "cm-sem-item cm-sem-loading";
        li.textContent = "No code actions here";
        list.appendChild(li);
      }
      a.items.forEach((item, i) => {
        const li = document.createElement("li");
        li.className = i === a.selected ? "cm-sem-item cm-sem-action cm-sem-selected" : "cm-sem-item cm-sem-action";
        li.setAttribute("role", "menuitem");
        li.dataset.action = String(i);
        li.textContent = item.preferred ? `★ ${item.title}` : item.title;
        if (item.disabled) {
          li.classList.add("cm-sem-disabled");
          li.setAttribute("aria-disabled", "true");
          li.title = item.disabled;
        }
        list.appendChild(li);
      });
      dom.appendChild(list);
      return { dom };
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
  /** Ask the core (the workbench's commands, with the user's shortcuts). */
  request(request: WireSemanticRequest): void;
  /** The replica confirmed a revision: retry an answer kept back. */
  confirmed(): void;
  /** The templates last loaded for this document (reloaded in the background). */
  templates(): readonly WireTemplate[];
  /** Wrap the main selection with template `index`. */
  surround(index: number): void;
  /** Called after the outline changed (a fresh one arrived). */
  onOutline(listener: () => void): () => void;
  dispose(): void;
}

const HOVER_WAIT_MS = 3000;

/** Bind the editor to the core's popups. `view` is read lazily: the
 * extensions are created before the view exists. */
export function semantics(
  source: SemanticSource,
  sync: SemanticSync,
  getView: () => EditorView | null,
  onUnavailable?: (message: string) => void,
): SemanticBinding {
  const doc = sync.doc;
  let disposed = false;
  let stale = false;
  let pulling = false;
  let again = false;
  let hoverWaiter: { at: number; resolve: (text: string | null) => void } | null = null;
  // Outline: the revision shown, asked for, and being fetched.
  let outlineShown: string | null = null;
  let outlineAsked: string | null = null;
  let outlineFetching = false;
  let outlineTimer: ReturnType<typeof setTimeout> | null = null;
  let outlineRetries = 0;
  const outlineListeners = new Set<() => void>();
  let occurrenceTimer: ReturnType<typeof setTimeout> | null = null;
  let lastOccurrences = "[]";
  // Folding ranges and inlay hints: what was last shown (by revision).
  let foldsShown: string | null = null;
  let lastHints = "[]";
  let hintsCover: { revision: string; from: number; to: number } | null = null;
  let hintTimer: ReturnType<typeof setTimeout> | null = null;
  // Semantic tokens: the revision they are for, and the lines covered.
  let tokensFor: string | null = null;
  let tokensCover: { revision: string; from: number; to: number } | null = null;
  let tokensFetching = false;
  let lastLenses = "null";
  let snippetShown: string | null = null;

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
    const before = view.state.field(semanticField).codeActions;
    const codeActions =
      state.codeActions &&
      ({
        items: state.codeActions,
        selected:
          before && JSON.stringify(before.items) === JSON.stringify(state.codeActions)
            ? before.selected
            : Math.max(0, state.codeActions.findIndex((a) => a.preferred && !a.disabled)),
      } satisfies ShownActions);
    const occurrences = state.occurrences.map((o) => ({ from: map(o.from, -1), to: map(o.to, 1), write: o.write }));
    const occurrencesKey = JSON.stringify(occurrences);
    if (occurrencesKey !== lastOccurrences) {
      lastOccurrences = occurrencesKey;
      view.dispatch({ effects: setOccurrences.of(occurrences) });
    }
    if (state.outlineRevision && state.outlineRevision !== outlineShown) fetchOutline(state.outlineRevision);
    // Folds are lines of the confirmed text: used only when the editor
    // holds exactly that text (otherwise retried once it is confirmed).
    if (state.folds && foldsShown !== state.revision) {
      if (sync.unconfirmed() === 0 && view.state.doc.length === sync.confirmedLen) {
        foldsShown = state.revision;
        view.dispatch({ effects: setServerFolds.of(serverFolds(view.state, state.folds)) });
      } else {
        stale = true;
      }
    }
    if (state.tokensRevision && state.tokensRevision === state.revision) fetchTokens(state.tokensRevision);
    // Snippet stops belong to the revision the completion produced: start
    // a session once for it and select the first stop (a pull keeps the
    // editor's own caret, so the core's selection is not applied by itself).
    if (state.snippet && snippetShown !== state.revision) {
      snippetShown = state.revision;
      const stops = state.snippet.map((stop) => stop.map(([a, b]) => [map(a, -1), map(b, 1)] as const));
      view.dispatch({ effects: setSnippet.of(stops) });
      const first = selectStop(view.state, 0);
      if (first) view.dispatch({ ...first, scrollIntoView: true, userEvent: "select" });
    }
    if (state.lenses) {
      const lenses = state.lenses.map((l) => ({ ...l, at: map(l.at, -1) }));
      const key = JSON.stringify(lenses);
      if (key !== lastLenses) {
        lastLenses = key;
        view.dispatch({ effects: setLenses.of(lenses) });
      }
    }
    if (state.hintsRange) {
      hintsCover = { revision: state.revision, from: map(state.hintsRange[0], -1), to: map(state.hintsRange[1], 1) };
      const hints = state.hints.map((h) => ({ ...h, at: map(h.at, 1) }));
      const key = JSON.stringify(hints);
      if (key !== lastHints) {
        lastHints = key;
        view.dispatch({ effects: setHints.of(hints) });
      }
    }
    const next: Shown = { completion, signature: state.signature, codeActions };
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

  const fetchOutline = (revision: string) => {
    if (outlineFetching || !source.semanticOutline) return;
    outlineFetching = true;
    void source
      .semanticOutline(doc)
      .then((outline) => {
        const view = getView();
        if (!outline || !view || disposed || outline.revision !== revision) return;
        if (outline.revision !== sync.confirmedRevision) return;
        const map = confirmedMapper(view.state, sync.confirmedLen);
        if (!map) return;
        outlineShown = outline.revision;
        const shown: ShownOutline = {
          revision: outline.revision,
          truncated: outline.truncated,
          items: outline.entries.map((e) => ({
            name: e.name,
            detail: e.detail,
            kind: e.kind,
            from: map(e.from, -1),
            to: map(e.to, 1),
            nameAt: map(e.nameAt, -1),
            depth: e.depth,
          })),
        };
        view.dispatch({ effects: setOutline.of(shown) });
        for (const l of outlineListeners) l();
      }, () => undefined)
      .finally(() => {
        outlineFetching = false;
      });
  };

  /** Ask for the outline of the confirmed revision after a pause in typing
   * (servers that cannot answer are retried a few times: they start lazily). */
  const scheduleOutline = (delay = OUTLINE_DELAY_MS) => {
    if (disposed || !source.semanticOutline) return;
    if (outlineTimer) clearTimeout(outlineTimer);
    outlineTimer = setTimeout(() => {
      outlineTimer = null;
      if (disposed || sync.unconfirmed() > 0) return;
      const revision = sync.confirmedRevision;
      if (revision === outlineShown || revision === outlineAsked) return;
      void source.semanticRequest(doc, revision, { kind: "folds" }).catch(() => undefined);
      void source.semanticRequest(doc, revision, { kind: "codeLenses" }).catch(() => undefined);
      if (source.semanticTokens && tokensFor !== revision) {
        void source.semanticRequest(doc, revision, { kind: "semanticTokens" }).catch(() => undefined);
      }
      void source
        .semanticRequest(doc, revision, { kind: "outline" })
        .then((reply) => {
          if (reply.status === "requested") {
            outlineAsked = revision;
            outlineRetries = 0;
            refresh(); // already answered for this revision
            scheduleHints(); // the server is up: the first ask may have failed
          } else if (reply.status === "unavailable" && outlineRetries < 5) {
            outlineRetries++;
            scheduleOutline(2000 * outlineRetries);
          }
        })
        .catch(() => undefined);
    }, delay);
  };

  /** Fetch tokens for the visible lines (with a margin) unless the lines
   * are already covered at this revision. */
  const fetchTokens = (revision: string) => {
    const view = getView();
    if (!view || disposed || tokensFetching || !source.semanticTokens) return;
    const { doc: text } = view.state;
    const first = text.lineAt(view.viewport.from).number - 1;
    const last = text.lineAt(view.viewport.to).number;
    const cover = tokensCover;
    if (cover && cover.revision === revision && cover.from <= first && last <= cover.to) return;
    const from = Math.max(0, first - TOKEN_MARGIN_LINES);
    const to = Math.min(text.lines, last + TOKEN_MARGIN_LINES);
    tokensFetching = true;
    void source
      .semanticTokens(doc, from, to)
      .then((tokens) => {
        const v = getView();
        if (!tokens || !v || disposed || tokens.revision !== revision || revision !== sync.confirmedRevision) return;
        const map = confirmedMapper(v.state, sync.confirmedLen);
        if (!map) return;
        tokensFor = revision;
        tokensCover = { revision, from, to };
        v.dispatch({ effects: setTokens.of(decodeTokens(tokens, map)) });
      }, () => undefined)
      .finally(() => {
        tokensFetching = false;
      });
  };

  /** Inlay hints for the visible lines (with a margin), after scrolling or
   * typing settles; a range already covered at this revision is not asked. */
  const scheduleHints = () => {
    if (hintTimer) clearTimeout(hintTimer);
    hintTimer = setTimeout(() => {
      hintTimer = null;
      const view = getView();
      if (!view || disposed) return;
      if (sync.unconfirmed() > 0 || view.state.doc.length !== sync.confirmedLen) return;
      const { doc: text } = view.state;
      const from = text.line(Math.max(1, text.lineAt(view.viewport.from).number - HINT_MARGIN_LINES)).from;
      const to = text.line(Math.min(text.lines, text.lineAt(view.viewport.to).number + HINT_MARGIN_LINES)).to;
      const revision = sync.confirmedRevision;
      const cover = hintsCover;
      if (cover && cover.revision === revision && cover.from <= view.viewport.from && view.viewport.to <= cover.to) return;
      void source
        .semanticRequest(doc, revision, { kind: "inlayHints", from, to })
        .then((reply) => {
          if (reply.status === "requested") refresh();
        })
        .catch(() => undefined);
    }, HINT_DELAY_MS);
  };

  /** Occurrences of the word under an empty selection, after the caret rests. */
  const scheduleOccurrences = () => {
    if (occurrenceTimer) clearTimeout(occurrenceTimer);
    occurrenceTimer = setTimeout(() => {
      occurrenceTimer = null;
      const view = getView();
      if (!view || disposed) return;
      const sel = view.state.selection.main;
      const clear = () => {
        if (lastOccurrences === "[]") return;
        lastOccurrences = "[]";
        view.dispatch({ effects: setOccurrences.of([]) });
      };
      if (!sel.empty) return clear();
      const pos = sel.head;
      const doc_ = view.state.doc;
      const before = pos > 0 ? doc_.sliceString(pos - 1, pos) : "";
      const after = doc_.sliceString(pos, pos + 1);
      if (!WORD.test(before) && !WORD.test(after)) return clear();
      if (occurrenceAt(view.state.field(occurrencesField), pos)) return;
      if (sync.unconfirmed() > 0 || view.state.doc.length !== sync.confirmedLen) return clear();
      void source
        .semanticRequest(doc, sync.confirmedRevision, { kind: "occurrences", at: pos })
        .then((reply) => {
          if (reply.status === "requested") refresh();
        })
        .catch(() => undefined);
    }, OCCURRENCE_DELAY_MS);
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
    const s = shown(view);
    if (s.codeActions && s.codeActions.items.length) {
      const n = s.codeActions.items.length;
      const selected = (((s.codeActions.selected + delta) % n) + n) % n;
      view.dispatch({ effects: setSemantic.of({ ...s, codeActions: { ...s.codeActions, selected } }) });
      return true;
    }
    if (!s.completion) return false;
    act({ kind: "select", delta });
    return true;
  };
  const choose = (view: EditorView, index: number) => {
    const s = shown(view);
    const item = s.codeActions?.items[index];
    if (!item || item.disabled) return;
    view.dispatch({ effects: setSemantic.of({ ...s, codeActions: null }) });
    act({ kind: "chooseCodeAction", index });
  };
  const accept = (view: EditorView) => {
    const actions = shown(view).codeActions;
    if (actions) {
      choose(view, actions.selected);
      return true;
    }
    if (!shown(view).completion?.entries.length) return false;
    hideCompletion(view);
    // The core accepts against its text: send pending typing first.
    void sync.settled().then(() => act({ kind: "accept" }));
    return true;
  };

  const keys = Prec.highest(
    keymap.of([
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
          if (s.codeActions) {
            view.dispatch({ effects: setSemantic.of({ ...s, codeActions: null }) });
            act({ kind: "closeCodeActions" });
            return true;
          }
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
    if (!s.completion && !s.signature && !s.codeActions) return;
    update.view.dispatch({ effects: setSemantic.of(EMPTY) });
    if (s.completion) act({ kind: "closeCompletion" });
    if (s.signature) act({ kind: "closeSignature" });
    if (s.codeActions) act({ kind: "closeCodeActions" });
  });

  const restWatch = EditorView.updateListener.of((update) => {
    if (update.selectionSet || update.docChanged) scheduleOccurrences();
    if (update.viewportChanged || update.docChanged) scheduleHints();
    if (update.viewportChanged && tokensFor === sync.confirmedRevision) fetchTokens(tokensFor);
  });

  const clicks = EditorView.domEventHandlers({
    mousedown(event, view) {
      const lens = (event.target as HTMLElement).closest?.(".cm-lens-run") as HTMLElement | null;
      if (lens?.dataset.lens !== undefined) {
        event.preventDefault();
        const index = Number(lens.dataset.lens);
        void source
          .semanticAction(doc, { kind: "runLens", index })
          .catch((err: unknown) => onUnavailable?.(err instanceof Error ? err.message : String((err as { message?: string })?.message ?? err)));
        return true;
      }
      const action = (event.target as HTMLElement).closest?.(".cm-sem-action") as HTMLElement | null;
      if (action?.dataset.action !== undefined) {
        event.preventDefault();
        choose(view, Number(action.dataset.action));
        return true;
      }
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

  scheduleOutline();

  // Loaded once the core confirms the document (asking earlier can race
  // the open), and again after a Tab that found none (settings change).
  let templates: readonly WireTemplate[] = [];
  let templatesLoaded = false;
  const loadTemplates = () => {
    void source.semanticTemplates?.(doc).then(
      (list) => {
        templates = list;
        templatesLoaded = true;
      },
      () => undefined,
    );
  };

  // Replace `from..to` (checked to still hold `expect`) once the core has
  // the editor's text.
  const expand = (index: number, from: number, to: number, expect: string) => {
    void sync.settled().then(() => {
      const view = getView();
      if (!view || disposed || view.state.doc.length !== sync.confirmedLen) return;
      if (view.state.sliceDoc(from, to) !== expect) return;
      source
        .semanticAction(doc, { kind: "expandTemplate", index, revision: sync.confirmedRevision, from, to })
        .catch((err: unknown) => onUnavailable?.(err instanceof Error ? err.message : String(err)));
    });
  };

  // Tab after a template prefix expands it (after completion and snippet
  // stops have had their turn).
  const liveTab = (view: EditorView) => {
    const { ranges, main } = view.state.selection;
    if (ranges.length !== 1 || !main.empty) return false;
    const line = view.state.doc.lineAt(main.head);
    const before = line.text.slice(0, main.head - line.from);
    const t = liveTemplateAt(before, templates);
    if (!t) {
      loadTemplates();
      return false;
    }
    expand(t.index, main.head - t.prefix.length, main.head, t.prefix);
    return true;
  };

  return {
    extensions: [keys, snippets(), Prec.high(keymap.of([{ key: "Tab", run: liveTab }])), semanticField, caretWatch, clicks, hover, outlineField, occurrencesField, hintsField, tokensField, lensesField, restWatch],
    refresh,
    request: (req) => void request(req).then((reply) => {
      if (reply?.status === "unavailable") onUnavailable?.(reply.message);
    }),
    confirmed: () => {
      if (!templatesLoaded) loadTemplates();
      if (stale) refresh();
      scheduleOutline();
      scheduleHints();
    },
    templates: () => {
      loadTemplates();
      return templates;
    },
    surround: (index) => {
      const view = getView();
      const main = view?.state.selection.main;
      if (!view || !main || main.empty) return;
      expand(index, main.from, main.to, view.state.sliceDoc(main.from, main.to));
    },
    onOutline: (listener) => {
      outlineListeners.add(listener);
      return () => outlineListeners.delete(listener);
    },
    dispose: () => {
      disposed = true;
      if (outlineTimer) clearTimeout(outlineTimer);
      if (occurrenceTimer) clearTimeout(occurrenceTimer);
      if (hintTimer) clearTimeout(hintTimer);
      outlineListeners.clear();
      hoverWaiter?.resolve(null);
      hoverWaiter = null;
    },
  };
}
