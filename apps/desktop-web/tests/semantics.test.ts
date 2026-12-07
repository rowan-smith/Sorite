import { collab } from "@codemirror/collab";
import { EditorState, type TransactionSpec } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { describe, expect, it } from "vitest";
import type { SemanticState, WireSemanticAction } from "../src/bridge/generated/contract";
import { SemanticEvents, type SemanticSource, semanticField, semantics, setSemantic } from "../src/editor/semantics";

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
    semanticState: async () => states.shift() ?? { revision: "1", completion: null, hover: null, signature: null, codeActions: null },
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
    const state = (): SemanticState => ({ revision: "2", completion: null, hover: null, signature: null, codeActions: actions });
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
