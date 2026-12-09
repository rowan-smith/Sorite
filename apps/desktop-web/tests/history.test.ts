import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { WireFileOperation, WireReview } from "../src/bridge/generated/contract";
import { formatTime, operationStatus } from "../src/workbench/HistoryPanel";
import { ReviewDialog } from "../src/workbench/Review";

const op = (over: Partial<WireFileOperation>): WireFileOperation => ({
  id: "1",
  title: "Move a.txt",
  steps: ["Create folder lib", "Move a.txt to lib/a.txt"],
  completed: 2,
  failed: null,
  running: false,
  undone: false,
  undoable: true,
  ...over,
});

describe("local history panel", () => {
  it("states what a file operation did, partial results included", () => {
    expect(operationStatus(op({ running: true, completed: 0 }))).toBe("running…");
    expect(operationStatus(op({}))).toBe("done");
    expect(operationStatus(op({ completed: 1, failed: "Step 2 of 2 failed: denied" }))).toBe("1 of 2 done");
    expect(operationStatus(op({ undone: true }))).toBe("undone");
  });

  it("shows the time alone for today and the date otherwise", () => {
    const now = new Date(2026, 11, 9, 15, 0).getTime();
    const today = new Date(2026, 11, 9, 9, 30).getTime();
    const before = new Date(2026, 10, 1, 9, 30).getTime();
    expect(formatTime(today, now)).toBe(new Date(today).toLocaleTimeString());
    expect(formatTime(before, now)).toBe(new Date(before).toLocaleString());
  });
});

describe("review of a change with file operations", () => {
  const review = (operations: string[], edits: number): WireReview => ({
    title: "Rename module",
    explanation: "",
    evidence: [],
    files: edits ? [{ path: "src/b.rs", isNew: false, edits: [{ line: 0, before: "a", after: "c" }] }] : [],
    operations,
  });
  const render = (r: WireReview) => renderToStaticMarkup(createElement(ReviewDialog, { review: r, answer: () => undefined }));

  it("lists the operations after the edits and names them on Apply", () => {
    const html = render(review(["Move src/a.rs to src/c.rs"], 1));
    expect(html).toContain("Move src/a.rs to src/c.rs");
    expect(html).toContain("Apply 1 of 1 and 1 file operation");
  });

  it("can apply operations alone", () => {
    const html = render(review(["Delete old.rs"], 0));
    expect(html).toContain(">Apply and 1 file operation<");
    expect(html).not.toContain("disabled");
  });
});
