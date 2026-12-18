// Decorations from the core: its providers (extension highlights such as
// TODO marks, and text colours such as Rainbow Brackets' nesting roles,
// ADR 0073: computed by the core, drawn here), breakpoints, and the
// ghost-text primitive. Provider ranges
// are tagged with the core revision they describe: used only when that is
// the replica's confirmed revision, mapped through unconfirmed local edits,
// then through later edits by CodeMirror until the next answer.
// Breakpoints are lines of the file, as in the core (they do not move with
// edits there), so they are drawn by line number, not mapped.
import { type EditorState, Prec, type Range, RangeSet, StateEffect, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  GutterMarker,
  gutter,
  WidgetType,
} from "@codemirror/view";
import type { WireDecoration, WireForeground } from "../bridge/generated/contract";
import { confirmedMapper } from "./find";

// ---- provider decorations ----------------------------------------------

export const setProviderDecorations = StateEffect.define<DecorationSet>();

export const providerField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    let next = value.map(tr.changes);
    for (const e of tr.effects) if (e.is(setProviderDecorations)) next = e.value;
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

const MAX_TOOLTIP = 500;
const markCache = new Map<string, Decoration>();
function providerMark(d: WireDecoration): Decoration {
  const cls = `cm-deco cm-deco-${d.background ? "bg" : "ul"}-${d.style} cm-deco-layer-${Math.min(d.layer, 99)}`;
  if (d.tooltip) {
    return Decoration.mark({ class: cls, attributes: { title: d.tooltip.slice(0, MAX_TOOLTIP) } });
  }
  let m = markCache.get(cls);
  if (!m) {
    m = Decoration.mark({ class: cls });
    markCache.set(cls, m);
  }
  return m;
}

/** Provider decorations in confirmed-text coordinates, mapped to the
 * editor's text (null: an answer for other text). Lower layers come first,
 * so a higher layer's mark is nested inside and paints over. */
export function providerDecorations(
  state: EditorState,
  items: readonly WireDecoration[],
  confirmedLength: number,
): DecorationSet | null {
  const map = confirmedMapper(state, confirmedLength);
  if (!map) return null;
  const ranges: Range<Decoration>[] = [];
  for (const d of [...items].sort((a, b) => a.layer - b.layer)) {
    if (d.to > confirmedLength) continue;
    const from = map(d.from, 1);
    const to = map(d.to, -1);
    if (from < to && to <= state.doc.length) ranges.push(providerMark(d).range(from, to));
  }
  return Decoration.set(ranges, true);
}

// ---- text colours (computed decorations) ---------------------------------

export const setForegroundDecorations = StateEffect.define<DecorationSet>();

/** Text colours over syntax colours, as the native editor draws them. */
export const foregroundField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    let next = value.map(tr.changes);
    for (const e of tr.effects) if (e.is(setForegroundDecorations)) next = e.value;
    return next;
  },
  provide: (f) => Prec.highest(EditorView.decorations.from(f)),
});

const COLOUR = /^#[0-9a-f]{8}$/;
const colourCache = new Map<string, Decoration>();
function colourMark(colour: string): Decoration | null {
  // The host formats colours from parsed values; anything else is dropped.
  if (!COLOUR.test(colour)) return null;
  let m = colourCache.get(colour);
  if (!m) {
    m = Decoration.mark({ class: "cm-deco-fg", attributes: { style: `color: ${colour}` } });
    if (colourCache.size < 256) colourCache.set(colour, m);
  }
  return m;
}

/** The core's text colours in confirmed-text coordinates, mapped to the
 * editor's text (null: an answer for other text). */
export function foregroundDecorations(
  state: EditorState,
  items: readonly WireForeground[],
  confirmedLength: number,
): DecorationSet | null {
  const map = confirmedMapper(state, confirmedLength);
  if (!map) return null;
  const ranges: Range<Decoration>[] = [];
  for (const d of items) {
    if (d.to > confirmedLength) continue;
    const from = map(d.from, 1);
    const to = map(d.to, -1);
    const mark = colourMark(d.colour);
    if (mark && from < to && to <= state.doc.length) ranges.push(mark.range(from, to));
  }
  return Decoration.set(ranges, true);
}

// ---- breakpoints --------------------------------------------------------

/** 1-based lines with a breakpoint (as the core lists them). */
export const setBreakpoints = StateEffect.define<readonly number[]>();

export const breakpointsField = StateField.define<ReadonlySet<number>>({
  create: () => new Set(),
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setBreakpoints)) return new Set(e.value);
    return value;
  },
});

class BreakpointMarker extends GutterMarker {
  override elementClass = "cm-breakpoint-line";
  override toDOM() {
    const dot = document.createElement("span");
    dot.className = "cm-breakpoint";
    dot.setAttribute("aria-label", "Breakpoint");
    return dot;
  }
}
const breakpointMarker = new BreakpointMarker();

/** Gutter markers for the breakpoints that fall inside the document. */
export function breakpointMarkers(state: EditorState): RangeSet<GutterMarker> {
  const lines = [...state.field(breakpointsField, false) ?? []].sort((a, b) => a - b);
  const ranges: Range<GutterMarker>[] = [];
  for (const line of lines) {
    if (line >= 1 && line <= state.doc.lines) ranges.push(breakpointMarker.range(state.doc.line(line).from));
  }
  return RangeSet.of(ranges);
}

/** The breakpoint gutter; a click toggles the line (1-based). */
export function breakpointGutter(toggle: (line: number) => void) {
  return [
    breakpointsField,
    gutter({
      class: "cm-breakpoint-gutter",
      markers: (view) => breakpointMarkers(view.state),
      lineMarkerChange: (update) =>
        update.docChanged ||
        update.transactions.some((tr) => tr.effects.some((e) => e.is(setBreakpoints))),
      initialSpacer: () => breakpointMarker,
      domEventHandlers: {
        mousedown(view, block) {
          toggle(view.state.doc.lineAt(block.from).number);
          return true;
        },
      },
    }),
  ];
}

// ---- ghost text ----------------------------------------------------------

export interface Ghost {
  pos: number;
  text: string;
}

/** Show (or with null, clear) ghost text after a position. */
export const setGhost = StateEffect.define<Ghost | null>();

/** Longest ghost text drawn (inline suggestions are short). */
export const MAX_GHOST = 4000;

class GhostWidget extends WidgetType {
  constructor(readonly text: string) {
    super();
  }
  override eq(other: GhostWidget) {
    return other.text === this.text;
  }
  override toDOM() {
    const span = document.createElement("span");
    span.className = "cm-ghost";
    span.setAttribute("aria-hidden", "true");
    span.textContent = this.text;
    return span;
  }
  override ignoreEvent() {
    return true;
  }
}

/** Ghost text is a hint for the text as it is: any edit or caret move
 * clears it (the owner shows a new one for the new text). */
export const ghostField = StateField.define<Ghost | null>({
  create: () => null,
  update(value, tr) {
    for (const e of tr.effects) {
      if (!e.is(setGhost)) continue;
      const g = e.value;
      return g && g.text && g.pos >= 0 && g.pos <= tr.state.doc.length ? { pos: g.pos, text: g.text.slice(0, MAX_GHOST) } : null;
    }
    if (value && (tr.docChanged || tr.selection)) return null;
    return value;
  },
  provide: (f) =>
    EditorView.decorations.from(f, (g) =>
      g ? Decoration.set([Decoration.widget({ widget: new GhostWidget(g.text), side: 1 }).range(g.pos)]) : Decoration.none,
    ),
});
