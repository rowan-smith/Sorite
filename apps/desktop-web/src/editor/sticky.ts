// Sticky scroll: the header lines of the scopes that enclose the top of
// the editor stay pinned above the text (outermost first, at most
// MAX_STICKY). Scopes come from the language server's outline when the
// editor has one, otherwise from indentation. Clicking a header scrolls
// to it. Work is per scroll frame and bounded (MAX_SCAN lines upwards).

import { type EditorState, type Extension, Compartment } from "@codemirror/state";
import { EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { outlineField, symbolsAt } from "./semantics";

export const MAX_STICKY = 5;
/** Lines looked at above the top line when scopes come from indentation. */
export const MAX_SCAN = 500;

function indentOf(text: string, tabSize: number): number | null {
  let col = 0;
  for (const ch of text) {
    if (ch === " ") col += 1;
    else if (ch === "\t") col += tabSize - (col % tabSize);
    else return col;
  }
  return null; // blank
}

/** Line numbers (1-based) of the headers above line `top`, outermost first. */
export function stickyLines(state: EditorState, top: number, max = MAX_STICKY): number[] {
  if (top <= 1 || top > state.doc.lines) return [];
  const pos = state.doc.line(top).from;
  const outline = state.field(outlineField, false) ?? null;
  const symbols = symbolsAt(outline, pos);
  let lines: number[];
  if (symbols.length > 0) {
    lines = symbols.map((s) => state.doc.lineAt(Math.min(s.from, state.doc.length)).number).filter((n) => n < top);
  } else {
    lines = [];
    const tabSize = state.tabSize;
    let indent = Infinity;
    // The scope of the top line itself: its indentation, or for a blank
    // line the next one with text.
    for (let n = top; n <= Math.min(state.doc.lines, top + 50); n++) {
      const i = indentOf(state.doc.line(n).text, tabSize);
      if (i !== null) {
        indent = i;
        break;
      }
    }
    for (let n = top - 1; n >= Math.max(1, top - MAX_SCAN) && indent > 0; n--) {
      const i = indentOf(state.doc.line(n).text, tabSize);
      if (i !== null && i < indent) {
        lines.push(n);
        indent = i;
      }
    }
    lines.reverse();
  }
  return [...new Set(lines)].slice(-max);
}

class StickyHeaders {
  readonly dom: HTMLElement;
  private frame = 0;
  private shown = "";
  private readonly onScroll = () => this.schedule();

  constructor(private readonly view: EditorView) {
    this.dom = document.createElement("div");
    this.dom.className = "cm-sticky";
    this.dom.setAttribute("aria-hidden", "true");
    this.dom.addEventListener("mousedown", (e) => {
      const line = Number((e.target as HTMLElement).closest<HTMLElement>("[data-line]")?.dataset.line);
      if (!line) return;
      e.preventDefault();
      const at = view.state.doc.line(Math.min(line, view.state.doc.lines)).from;
      view.dispatch({ selection: { anchor: at }, effects: EditorView.scrollIntoView(at, { y: "start" }) });
      view.focus();
    });
    view.dom.appendChild(this.dom);
    view.scrollDOM.addEventListener("scroll", this.onScroll, { passive: true });
    this.schedule();
  }

  update(update: ViewUpdate) {
    if (update.docChanged || update.viewportChanged || update.geometryChanged) this.schedule();
  }

  private schedule() {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.render();
    });
  }

  private render() {
    const view = this.view;
    const scroller = view.scrollDOM;
    const top = scroller.scrollTop;
    // Headers cover lines: settle on the line under the last header.
    const lineHeight = view.defaultLineHeight;
    let lines: number[] = [];
    for (let i = 0; i < 2; i++) {
      const block = view.lineBlockAtHeight(top + lines.length * lineHeight);
      lines = stickyLines(view.state, view.state.doc.lineAt(block.from).number);
    }
    const key = lines.join(",");
    if (key === this.shown) {
      this.position();
      return;
    }
    this.shown = key;
    this.dom.replaceChildren(
      ...lines.map((n) => {
        const row = document.createElement("div");
        row.className = "cm-sticky-line";
        row.dataset.line = String(n);
        row.textContent = view.state.doc.line(n).text.slice(0, 400);
        return row;
      }),
    );
    this.dom.style.display = lines.length ? "" : "none";
    this.position();
  }

  private position() {
    const gutter = this.view.dom.querySelector<HTMLElement>(".cm-gutters");
    const left = gutter ? gutter.getBoundingClientRect().right - this.view.dom.getBoundingClientRect().left : 0;
    this.dom.style.left = `${left}px`;
    this.dom.style.paddingLeft = getComputedStyle(this.view.contentDOM).paddingLeft;
  }

  destroy() {
    if (this.frame) cancelAnimationFrame(this.frame);
    this.view.scrollDOM.removeEventListener("scroll", this.onScroll);
    this.dom.remove();
  }
}

const plugin = ViewPlugin.fromClass(StickyHeaders);
const toggle = new Compartment();

let defaultOn = true;

/** Whether new editors start with sticky scroll (the last toggle's choice). */
export function stickyDefault(): boolean {
  return defaultOn;
}

/** Sticky scroll, on by default; `setStickyScroll` turns it off and on. */
export function stickyScroll(on = true): Extension {
  return toggle.of(on ? plugin : []);
}

export function setStickyScroll(view: EditorView, on: boolean): void {
  defaultOn = on;
  view.dispatch({ effects: toggle.reconfigure(on ? plugin : []) });
}

export function stickyScrollOn(view: EditorView): boolean {
  return toggle.get(view.state) === plugin;
}
