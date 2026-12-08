import { describe, expect, it } from "vitest";
import { appendChunk, EMPTY_OUTPUT, isActive, runStateText } from "../src/workbench/tasksModel";

const chunk = (start: string, end: string, text: string, skipped = "0") => ({ start, end, text, skipped, more: false });

describe("task output buffer", () => {
  it("appends chunks and moves the offset", () => {
    let b = appendChunk(EMPTY_OUTPUT, chunk("0", "6", "one\ntw"));
    b = appendChunk(b, chunk("6", "10", "o\nx\n"));
    expect(b).toEqual({ offset: "10", text: "one\ntwo\nx\n", trimmed: false });
  });
  it("marks bytes the run dropped", () => {
    const b = appendChunk(EMPTY_OUTPUT, chunk("50", "53", "abc", "50"));
    expect(b.text).toBe("[… 50 bytes were dropped …]\nabc");
  });
  it("keeps the newest output within the limit, from a line start", () => {
    const b = appendChunk(EMPTY_OUTPUT, chunk("0", "24", "aaaa\nbbbb\ncccc\ndddd\n"), 12);
    expect(b.text).toBe("cccc\ndddd\n");
    expect(b.trimmed).toBe(true);
  });
});

describe("run state", () => {
  it("describes results and activity", () => {
    expect(runStateText({ state: "exited", success: false, status: "exit code 101" })).toBe("failed (exit code 101)");
    expect(runStateText({ state: "failed", reason: "not trusted" })).toBe("could not start: not trusted");
    expect(isActive({ state: "cancelling" })).toBe(true);
    expect(isActive({ state: "cancelled" })).toBe(false);
  });
});

import { argsFromText } from "../src/workbench/TaskEditor";

describe("task editor arguments", () => {
  it("are one per line, exactly as written, without trailing blank lines", () => {
    expect(argsFromText("")).toEqual([]);
    expect(argsFromText("-c\necho  'a b'\n\n")).toEqual(["-c", "echo  'a b'"]);
    expect(argsFromText("\nx")).toEqual(["", "x"]);
  });
});
