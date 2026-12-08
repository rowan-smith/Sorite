// Diagnostics from the core's language services, drawn as underlines. The
// ranges belong to a core revision: they are used only when that is the
// replica's confirmed revision, mapped through unconfirmed local edits,
// and then through later edits by CodeMirror until the next answer.
import { type Range, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, hoverTooltip } from "@codemirror/view";
import type { WireDiagnostic } from "../bridge/generated/contract";

export interface ShownDiagnostic extends Omit<WireDiagnostic, "from" | "to"> {
  from: number;
  to: number;
}

export const setDiagnostics = StateEffect.define<ShownDiagnostic[]>();

interface Value {
  items: ShownDiagnostic[];
  marks: DecorationSet;
}

const marks = {
  error: Decoration.mark({ class: "cm-diag cm-diag-error" }),
  warning: Decoration.mark({ class: "cm-diag cm-diag-warning" }),
  information: Decoration.mark({ class: "cm-diag cm-diag-info" }),
  hint: Decoration.mark({ class: "cm-diag cm-diag-hint" }),
};

function build(items: ShownDiagnostic[]): DecorationSet {
  const ranges: Range<Decoration>[] = [];
  for (const d of items) {
    // An empty range (end of line) still gets one character to underline.
    if (d.to > d.from) ranges.push(marks[d.severity].range(d.from, d.to));
  }
  return Decoration.set(ranges, true);
}

export const diagnosticsField = StateField.define<Value>({
  create: () => ({ items: [], marks: Decoration.none }),
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setDiagnostics)) return { items: e.value, marks: build(e.value) };
    if (!tr.docChanged) return value;
    const items = value.items.map((d) => ({ ...d, from: tr.changes.mapPos(d.from, 1), to: tr.changes.mapPos(d.to, -1) }));
    return { items, marks: value.marks.map(tr.changes) };
  },
  provide: (f) => EditorView.decorations.from(f, (v) => v.marks),
});

/** Messages for the diagnostics under the pointer. */
export const diagnosticsTooltip = hoverTooltip((view, pos) => {
  const here = view.state.field(diagnosticsField).items.filter((d) => d.from <= pos && pos <= Math.max(d.to, d.from + 1));
  if (here.length === 0) return null;
  return {
    pos: Math.min(...here.map((d) => d.from)),
    end: Math.max(...here.map((d) => d.to)),
    above: true,
    create() {
      const dom = document.createElement("div");
      dom.className = "cm-diag-tooltip";
      for (const d of here) {
        const row = document.createElement("div");
        row.className = `cm-diag-row cm-diag-${d.severity === "information" ? "info" : d.severity}`;
        row.textContent = d.source ? `${d.message} (${d.source})` : d.message;
        dom.appendChild(row);
      }
      return { dom };
    },
  };
});
