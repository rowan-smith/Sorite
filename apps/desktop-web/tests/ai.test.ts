import { collab } from "@codemirror/collab";
import { EditorSelection, EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { ghostPosition } from "../src/editor/inline";
import { AI_REQUESTS, needsDebugger, nextAfterStart, roleLabel, stepText } from "../src/workbench/aiModel";

const view = (doc: string, anchor: number, head = anchor) => ({
  state: EditorState.create({ doc, selection: EditorSelection.single(anchor, head), extensions: [collab()] }),
});

describe("inline ghost placement", () => {
  const ghost = { revision: "4", at: 5, text: "ln!()" };

  it("draws at the caret of the revision it was made for", () => {
    expect(ghostPosition(view("print\n", 5), ghost, "4", 6)).toBe(5);
  });

  it("drops a suggestion for another revision or another caret", () => {
    expect(ghostPosition(view("print\n", 5), ghost, "5", 6)).toBeNull();
    expect(ghostPosition(view("print\n", 2), ghost, "4", 6)).toBeNull();
    expect(ghostPosition(view("print\n", 2, 5), ghost, "4", 6)).toBeNull();
  });

  it("follows unconfirmed edits before the suggestion", () => {
    // "ab" typed at the start, not yet confirmed: the caret moved too.
    const v = view("print\n", 5);
    const typed = { state: v.state.update({ changes: { from: 0, insert: "ab" }, selection: { anchor: 7 } }).state };
    expect(ghostPosition(typed, ghost, "4", 6)).toBe(7);
  });

  it("drops a suggestion when the replica's length disagrees or it is empty", () => {
    expect(ghostPosition(view("print\n", 5), ghost, "4", 9)).toBeNull();
    expect(ghostPosition(view("print\n", 5), { ...ghost, text: "" }, "4", 6)).toBeNull();
    expect(ghostPosition(view("print\n", 5), { ...ghost, at: 40 }, "4", 6)).toBeNull();
  });
});

describe("AI commands", () => {
  it("map the core's command ids to requests", () => {
    expect(AI_REQUESTS["ai.explainSelection"]).toBe("explainSelection");
    expect(AI_REQUESTS["ai.suggestDebugFix"]).toBe("debugFix");
    expect(Object.keys(AI_REQUESTS)).toHaveLength(11);
    expect(Object.keys(AI_REQUESTS).every((id) => id.startsWith("ai."))).toBe(true);
  });

  it("know which need the debugger consent", () => {
    expect(needsDebugger("explainPrediction")).toBe(true);
    expect(needsDebugger("explainSelection")).toBe(false);
  });

  it("open a preview, ask for consent, or explain a refusal", () => {
    expect(nextAfterStart({ kind: "preview", id: "3" })).toEqual({ open: "3" });
    expect(nextAfterStart({ kind: "needsDebuggerConsent", destinations: ["local/m"] })).toEqual({ consent: ["local/m"] });
    expect(nextAfterStart({ kind: "refused", message: "AI is not set up" })).toEqual({ refused: "AI is not set up" });
  });

  it("name roles and agent steps", () => {
    expect(roleLabel("user")).toBe("You");
    expect(roleLabel("assistant")).toBe("AI");
    expect(stepText({ state: "needsApproval", label: "cargo test", details: [] })).toBe("Waiting for approval: cargo test");
    expect(stepText({ state: "ended", label: "Stopped" })).toBe("Stopped");
  });
});
