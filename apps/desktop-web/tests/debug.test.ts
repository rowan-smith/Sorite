import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import type { DebugStateReply, WireSession } from "../src/bridge/protocol";
import { debugDecorations, type DebugMarks, MAX_NOTES } from "../src/editor/debugView";
import { debugMarks, predictionText, sessionText, startOrContinue, stopKey, watchText } from "../src/workbench/debugModel";

const session = (over: Partial<WireSession> = {}): WireSession => ({
  id: "1",
  label: "app",
  state: { state: "stopped" },
  live: true,
  suspend: "3",
  stop: "breakpoint",
  exception: null,
  exitCode: null,
  position: { path: "src/lib.rs", doc: "7", line: 8, sourceChanged: null },
  frames: [],
  moreFrames: false,
  scopes: [],
  watches: [],
  console: [],
  consoleDropped: 0n,
  ...over,
});

const state = (over: Partial<DebugStateReply> = {}): DebugStateReply => ({
  session: session(),
  prediction: { state: "hidden" },
  settings: { enabled: true, language: null },
  ...over,
});

const ready: DebugStateReply["prediction"] = {
  state: "ready",
  path: "src/lib.rs",
  doc: "7",
  status: "Prediction: next line 9; predicted return 5 at line 10.",
  explanation: "Predicted from the source",
  notes: [
    { line: 8, text: "predicted: c = 16", kind: "value" },
    { line: 9, text: "predicted: condition true", kind: "value" },
  ],
  unreachable: [[12, 13]],
  nextLine: 9,
  failureLine: null,
};

describe("debug marks", () => {
  it("draws the paused line only in its own document", () => {
    expect(debugMarks(state(), "7")?.paused).toBe(8);
    expect(debugMarks(state(), "8")).toBeNull();
    expect(debugMarks(null, "7")).toBeNull();
  });

  it("drops the paused line while running", () => {
    expect(debugMarks(state({ session: session({ state: { state: "running" } }) }), "7")).toBeNull();
  });

  it("carries a ready prediction for its document", () => {
    const marks = debugMarks(state({ prediction: ready }), "7")!;
    expect(marks.notes).toHaveLength(2);
    expect(marks.unreachable).toEqual([[12, 13]]);
    expect(marks.nextLine).toBe(9);
    expect(debugMarks(state({ prediction: { ...ready, doc: "9" } }), "9")?.paused).toBeNull();
  });
});

describe("debug decorations", () => {
  const text = Array.from({ length: 14 }, (_, i) => `line ${i + 1}`).join("\n");
  const count = (marks: DebugMarks | null) => {
    const set = debugDecorations(EditorState.create({ doc: text }), marks);
    const found: { from: number; cls: string }[] = [];
    set.between(0, text.length, (from, _to, d) => {
      found.push({ from, cls: String(d.spec.class ?? (d.spec.widget ? "widget" : "")) });
    });
    return found;
  };

  it("marks lines and places one note widget per line", () => {
    const marks = debugMarks(state({ prediction: ready }), "7")!;
    const found = count(marks);
    expect(found.filter((f) => f.cls === "cm-debug-paused")).toHaveLength(1);
    expect(found.filter((f) => f.cls === "cm-debug-next")).toHaveLength(1);
    expect(found.filter((f) => f.cls === "cm-debug-unreachable")).toHaveLength(2);
    expect(found.filter((f) => f.cls === "widget")).toHaveLength(2);
  });

  it("ignores lines outside the text and bounds the notes", () => {
    const notes = Array.from({ length: MAX_NOTES + 50 }, (_, i) => ({ line: (i % 14) + 1, text: "predicted: x", kind: "value" as const }));
    const found = count({ paused: 99, notes, unreachable: [[0, 1000]], nextLine: -1, failureLine: null });
    expect(found.filter((f) => f.cls === "cm-debug-paused")).toHaveLength(0);
    expect(found.filter((f) => f.cls === "cm-debug-unreachable")).toHaveLength(14);
    expect(found.filter((f) => f.cls === "widget")).toHaveLength(14);
  });

  it("draws nothing without marks", () => {
    expect(count(null)).toEqual([]);
  });
});

describe("debug model", () => {
  it("chooses continue or start for F5", () => {
    expect(startOrContinue(null)).toBe("start");
    expect(startOrContinue(state())).toBe("continue");
    expect(startOrContinue(state({ session: session({ state: { state: "running" } }) }))).toBe("none");
    expect(startOrContinue(state({ session: session({ live: false, state: { state: "ended" } }) }))).toBe("start");
  });

  it("keys a stop by session, generation and place", () => {
    expect(stopKey(state())).toBe("1:3:src/lib.rs:8");
    expect(stopKey(state({ session: session({ suspend: "4" }) }))).not.toBe(stopKey(state()));
    expect(stopKey(state({ session: session({ state: { state: "running" } }) }))).toBeNull();
  });

  it("describes the session, prediction and watches in words", () => {
    expect(sessionText(session())).toBe("Paused (breakpoint)");
    expect(sessionText(session({ state: { state: "ended" }, exitCode: 101n }))).toBe("Ended (exit code 101)");
    expect(sessionText(session({ state: { state: "failed", message: "no adapter" } }))).toBe("Failed: no adapter");
    expect(predictionText({ state: "off" })).toBe("Prediction is off.");
    expect(predictionText({ state: "hidden" })).toBeNull();
    expect(predictionText(ready)).toContain("predicted return 5");
    expect(watchText({ state: "value", value: "9", typeName: "int" })).toBe("9 (int)");
    expect(watchText({ state: "error", message: "bad" })).toBe("error: bad");
  });
});
