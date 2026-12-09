import { EditorSelection, EditorState } from "@codemirror/state";
import type { TransactionSpec } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { selectStop, setSnippet, snippetField, snippets } from "../src/editor/snippets";

// "for i in 0..n {  }" with stops: i (linked inside the braces), 0..n, exit.
function setup() {
  const state = EditorState.create({
    doc: "for i in 0..n {  }",
    extensions: [EditorState.allowMultipleSelections.of(true), snippets()],
    selection: EditorSelection.single(4, 5),
  });
  // A minimal stand-in for a view: CodeMirror's view needs a DOM.
  const view = {
    state,
    dispatch(spec: TransactionSpec) {
      view.state = view.state.update(spec).state;
    },
    destroy() {},
  };
  view.dispatch({ effects: setSnippet.of([[[4, 5], [16, 16]], [[9, 13]], [[16, 16]]]) });
  return view;
}
type View = ReturnType<typeof setup>;

const ranges = (view: View) => view.state.selection.ranges.map((r) => [r.from, r.to]);

describe("snippet tab stops", () => {
  it("linked places edit together and stops follow the edits", () => {
    const view = setup();
    view.dispatch({ ...selectStop(view.state, 0)!, userEvent: "select" });
    expect(ranges(view)).toEqual([[4, 5], [16, 16]]);
    view.dispatch(view.state.replaceSelection("idx"));
    expect(view.state.doc.toString()).toBe("for idx in 0..n { idx }");
    const next = selectStop(view.state, 1)!;
    view.dispatch(next);
    expect(ranges(view)).toEqual([[11, 15]]);
    expect(view.state.field(snippetField)?.index).toBe(1);
    // Going back selects the first stop again (grown with the typing).
    view.dispatch(selectStop(view.state, 0)!);
    expect(ranges(view)).toEqual([[4, 7], [18, 21]]);
    view.destroy();
  });

  it("the exit, Escape or a caret moved away ends the session", () => {
    let view = setup();
    view.dispatch(selectStop(view.state, 2)!);
    expect(view.state.field(snippetField)).toBeNull();
    expect(ranges(view)).toEqual([[16, 16]]);
    view.destroy();

    view = setup();
    view.dispatch({ selection: EditorSelection.cursor(0) });
    expect(view.state.field(snippetField)).toBeNull();
    view.destroy();

    view = setup();
    view.dispatch({ effects: setSnippet.of(null) });
    expect(view.state.field(snippetField)).toBeNull();
    // A lone exit stop is no session.
    view.dispatch({ effects: setSnippet.of([[[3, 3]]]) });
    expect(view.state.field(snippetField)).toBeNull();
    view.destroy();
  });
});
