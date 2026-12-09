import { describe, expect, it } from "vitest";
import { inspectionChoices, ruleOf } from "../src/workbench/problemsModel";

describe("inspection choices", () => {
  it("name the rule by source and code, then code, then source", () => {
    expect(ruleOf({ source: "clippy", code: "needless_return" })).toBe("clippy/needless_return");
    expect(ruleOf({ source: null, code: "E501" })).toBe("E501");
    expect(ruleOf({ source: "ruff", code: null })).toBe("ruff");
    expect(ruleOf({ source: null, code: null })).toBeNull();
    expect(inspectionChoices({ source: null, code: null }, "a.rs")).toEqual([]);
  });

  it("suppress per file and folder, or set the level", () => {
    const choices = inspectionChoices({ source: "ruff", code: "E501" }, "src/gen/x.py");
    expect(choices[0]!.action).toEqual({ kind: "suppress", rule: "ruff/E501", path: "src/gen/x.py" });
    expect(choices[1]!.action).toEqual({ kind: "suppress", rule: "ruff/E501", path: "src/gen/**" });
    expect(choices[2]!.action).toEqual({ kind: "level", rule: "ruff/E501", level: "off" });
    expect(choices.at(-1)!.action).toEqual({ kind: "level", rule: "ruff/E501", level: null });
    expect(inspectionChoices({ source: "x", code: null }, "top.py")[1]!.action).toEqual({ kind: "suppress", rule: "x", path: "*" });
  });
});
