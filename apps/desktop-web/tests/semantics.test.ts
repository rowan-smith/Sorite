import { collab } from "@codemirror/collab";
import { EditorState, type TransactionSpec } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { describe, expect, it } from "vitest";
import type { SemanticState, WireSemanticAction } from "../src/bridge/generated/contract";
import { indentFolding } from "../src/editor/folding";
import {
  decodeTokens,
  SemanticEvents,
  type SemanticSource,
  hintsField,
  lensesField,
  occurrencesField,
  outlineField,
  semanticField,
  semantics,
  setSemantic,
  symbolsAt,
} from "../src/editor/semantics";

/** A view stand-in: the binding only reads `state` and dispatches. */
function fakeView(doc: string, extensions: unknown[] = []) {
  const view = {
    state: EditorState.create({ doc, extensions: [collab(), semanticField, ...(extensions as [])] }),
    dispatch(spec: TransactionSpec) {
      view.state = view.state.update(spec).state;
    },
  };
  return view;
}

function source(states: SemanticState[]) {
  const actions: WireSemanticAction[] = [];
  const src: SemanticSource = {
    semanticRequest: async () => ({ status: "requested" }),
    semanticAction: async (_doc, action) => void actions.push(action),
    semanticState: async () => states.shift() ?? { revision: "1", completion: null, hover: null, signature: null, codeActions: null, outlineRevision: null, occurrences: [], folds: null, hintsRange: null, hints: [], tokensRevision: null, lenses: null, snippet: null },
  };
  return { src, actions };
}

const tick = () => new Promise((r) => setTimeout(r, 0));

const completionAt = (revision: string, anchor: number): SemanticState => ({
  revision,
  completion: {
    anchor,
    entries: [{ label: "alpha_one", kind: "function", detail: "fn alpha_one()", documentation: null, deprecated: false }],
    selected: 0,
    loading: false,
  },
  hover: null,
  signature: { label: "fn f(a: i32)", active: [5, 11], documentation: null, overloads: null },
  codeActions: null,
  outlineRevision: null,
  occurrences: [],
  folds: null,
  hintsRange: null,
  hints: [],
  tokensRevision: null,
  lenses: null,
  snippet: null,
});

describe("semantic popups", () => {
  it("shows the core's state only for the confirmed revision, then retries", async () => {
    const view = fakeView("fn main() { al }");
    const sync = { doc: "1", confirmedRevision: "4", confirmedLen: 16, unconfirmed: () => 0, settled: async () => undefined };
    const { src } = source([completionAt("3", 12), completionAt("4", 12)]);
    const binding = semantics(src, sync, () => view as unknown as EditorView);
    binding.refresh();
    await tick();
    expect(view.state.field(semanticField).completion).toBeNull();
    binding.confirmed(); // the replica caught up: ask again
    await tick();
    const shown = view.state.field(semanticField);
    expect(shown.completion?.anchor).toBe(12);
    expect(shown.completion?.entries[0]?.label).toBe("alpha_one");
    expect(shown.signature?.active).toEqual([5, 11]);
  });

  it("maps the anchor through later edits and refuses a length mismatch", async () => {
    const view = fakeView("fn main() { al }");
    view.dispatch({ effects: setSemantic.of({ completion: completionAt("1", 12).completion, signature: null, codeActions: null }) });
    view.dispatch({ changes: { from: 0, insert: "// x\n" } });
    expect(view.state.field(semanticField).completion?.anchor).toBe(17);

    // The confirmed length disagrees with the editor: kept back.
    const sync = { doc: "1", confirmedRevision: "1", confirmedLen: 3, unconfirmed: () => 0, settled: async () => undefined };
    const { src } = source([{ ...completionAt("1", 1), signature: null }]);
    const binding = semantics(src, sync, () => view as unknown as EditorView);
    binding.refresh();
    await tick();
    expect(view.state.field(semanticField).completion?.anchor).toBe(17);
  });

  it("does not dispatch when nothing it shows changed (a pending hover survives)", async () => {
    const view = fakeView("fn main() { al }");
    let dispatches = 0;
    const dispatch = view.dispatch.bind(view);
    view.dispatch = (spec) => (dispatches++, dispatch(spec));
    const sync = { doc: "1", confirmedRevision: "4", confirmedLen: 16, unconfirmed: () => 0, settled: async () => undefined };
    const hoverOnly = (): SemanticState => ({ ...completionAt("4", 12), hover: { at: 3, text: "fn main()" } });
    const { src } = source([completionAt("4", 12), hoverOnly()]);
    const binding = semantics(src, sync, () => view as unknown as EditorView);
    binding.refresh();
    await tick();
    expect(dispatches).toBe(1);
    binding.refresh();
    await tick();
    expect(dispatches).toBe(1);
  });

  it("selects the preferred code action and keeps a local selection across refreshes", async () => {
    const view = fakeView("fn main() { ERROR }");
    const sync = { doc: "1", confirmedRevision: "2", confirmedLen: 19, unconfirmed: () => 0, settled: async () => undefined };
    const actions = [
      { title: "Run server fix", kind: null, preferred: false, disabled: "runs a server command" },
      { title: "Replace ERROR with OK", kind: "quickfix", preferred: true, disabled: null },
      { title: "Other", kind: "quickfix", preferred: false, disabled: null },
    ];
    const state = (): SemanticState => ({ revision: "2", completion: null, hover: null, signature: null, codeActions: actions, outlineRevision: null, occurrences: [], folds: null, hintsRange: null, hints: [], tokensRevision: null, lenses: null, snippet: null });
    const { src } = source([state(), state(), { ...state(), codeActions: actions.slice(1) }]);
    const binding = semantics(src, sync, () => view as unknown as EditorView);
    binding.refresh();
    await tick();
    expect(view.state.field(semanticField).codeActions?.selected).toBe(1);
    // The user moved to "Other"; the same menu again keeps it.
    const s = view.state.field(semanticField);
    view.dispatch({ effects: setSemantic.of({ ...s, codeActions: { ...s.codeActions!, selected: 2 } }) });
    binding.refresh();
    await tick();
    expect(view.state.field(semanticField).codeActions?.selected).toBe(2);
    // A different menu starts at its preferred entry again.
    binding.refresh();
    await tick();
    expect(view.state.field(semanticField).codeActions?.selected).toBe(0);
  });

  it("routes semanticChanged to every view of a document", () => {
    const events = new SemanticEvents();
    const seen: string[] = [];
    const off = events.on("1", () => seen.push("a"));
    events.on("1", () => seen.push("b"));
    events.on("2", () => seen.push("c"));
    events.emit("1");
    off();
    events.emit("1");
    expect(seen).toEqual(["a", "b", "b"]);
  });
});

describe("outline and occurrences", () => {
  const text = "mod m {\n  fn a() {}\n}\nfn b() { b }\n";
  const empty: SemanticState = {
    revision: "2",
    completion: null,
    hover: null,
    signature: null,
    codeActions: null,
    outlineRevision: "2",
    occurrences: [
      { from: 27, to: 28, write: false },
      { from: 33, to: 34, write: true },
    ],
    folds: [
      { startLine: 0, endLine: 2 },
      { startLine: 3, endLine: 9 },
    ],
    hintsRange: [0, 35],
    hints: [{ at: 26, label: ": i32", kind: "type", padLeft: false, padRight: false }],
    tokensRevision: null,
    lenses: [{ index: 0, at: 25, title: "2 references", runnable: true }],
    snippet: null,
  };

  it("fetches the outline of the confirmed revision and maps it through typing", async () => {
    const view = fakeView(text, [outlineField, occurrencesField, hintsField, lensesField, indentFolding]);
    const sync = { doc: "1", confirmedRevision: "2", confirmedLen: text.length, unconfirmed: () => 0, settled: async () => undefined };
    let fetched = 0;
    const src: SemanticSource = {
      semanticRequest: async () => ({ status: "requested" }),
      semanticAction: async () => undefined,
      semanticState: async () => empty,
      semanticOutline: async () => {
        fetched++;
        return {
          revision: "2",
          truncated: false,
          entries: [
            { name: "m", detail: null, kind: 2, from: 0, to: 21, nameAt: 4, depth: 0 },
            { name: "a", detail: null, kind: 12, from: 10, to: 19, nameAt: 13, depth: 1 },
            { name: "b", detail: null, kind: 12, from: 22, to: 34, nameAt: 25, depth: 0 },
          ],
        };
      },
    };
    const binding = semantics(src, sync, () => view as unknown as EditorView);
    let told = 0;
    binding.onOutline(() => told++);
    binding.refresh();
    await tick();
    await tick();
    const outline = view.state.field(outlineField);
    expect(outline?.items.map((i) => i.name)).toEqual(["m", "a", "b"]);
    expect(told).toBe(1);
    expect(symbolsAt(outline, 14).map((i) => i.name)).toEqual(["m", "a"]);
    expect(symbolsAt(outline, 30).map((i) => i.name)).toEqual(["b"]);
    expect(symbolsAt(outline, 21).map((i) => i.name)).toEqual(["m"]);
    // Occurrences arrive as marks, read and write.
    const marks: [number, number][] = [];
    view.state.field(occurrencesField).between(0, view.state.doc.length, (f, t) => void marks.push([f, t]));
    expect(marks).toEqual([
      [27, 28],
      [33, 34],
    ]);
    // Server folds replace indentation folding; hints are widgets.
    const { foldable } = await import("@codemirror/language");
    expect(foldable(view.state, 0, 7)).toEqual({ from: 7, to: 21 });
    expect(foldable(view.state, 8, 19)).toBeNull(); // no server fold on that line
    const hints: number[] = [];
    view.state.field(hintsField).between(0, view.state.doc.length, (f) => void hints.push(f));
    expect(hints).toEqual([26]);
    const lenses: number[] = [];
    view.state.field(lensesField).between(0, view.state.doc.length, (f) => void lenses.push(f));
    expect(lenses).toEqual([22]); // the start of the lens's line
    // Typing before them moves both; the same revision is not fetched again.
    view.dispatch({ changes: { from: 0, insert: "// x\n" } });
    expect(view.state.field(outlineField)?.items[2]?.nameAt).toBe(30);
    binding.refresh();
    await tick();
    expect(fetched).toBe(1);
    binding.dispose();
  });

  it("drops an outline for another revision", async () => {
    const view = fakeView(text, [outlineField, occurrencesField]);
    const sync = { doc: "1", confirmedRevision: "3", confirmedLen: text.length, unconfirmed: () => 0, settled: async () => undefined };
    const src: SemanticSource = {
      semanticRequest: async () => ({ status: "requested" }),
      semanticAction: async () => undefined,
      semanticState: async () => ({ ...empty, revision: "3", outlineRevision: "3", occurrences: [] }),
      semanticOutline: async () => ({ revision: "2", truncated: false, entries: [] }),
    };
    const binding = semantics(src, sync, () => view as unknown as EditorView);
    binding.refresh();
    await tick();
    await tick();
    expect(view.state.field(outlineField)).toBeNull();
    binding.dispose();
  });
});

describe("semantic tokens", () => {
  it("decode to theme classes, mapped, with modifiers and unknown types skipped", () => {
    const tokens = decodeTokens(
      {
        revision: "1",
        types: ["function", "variable", "weird"],
        modifiers: ["declaration", "deprecated", "defaultLibrary"],
        data: [0, 2, 0, 0, 5, 3, 1, 4, 9, 1, 2, 0, 12, 2, 2, 6, 20, 1, 2, 0],
      },
      (pos) => pos + 1,
    );
    expect(tokens).toEqual([
      { from: 1, to: 3, cls: "cm-st tok-function" },
      { from: 6, to: 9, cls: "cm-st tok-variable cm-st-library" },
      { from: 13, to: 15, cls: "cm-st cm-st-deprecated cm-st-library" },
    ]);
  });
});
