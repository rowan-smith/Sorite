import { describe, expect, it } from "vitest";
import { blockAt, blockOffsets, charsToUtf16, linkTarget, utf16ToChars } from "../src/workbench/markdownPreviewModel";

describe("markdown preview helpers", () => {
  it("finds the caret's block", () => {
    const offsets = blockOffsets(["40", "0", null, "x", "12"]);
    expect(offsets).toEqual([0, 12, 40]);
    expect(blockAt(offsets, 0)).toBe(0);
    expect(blockAt(offsets, 11)).toBe(0);
    expect(blockAt(offsets, 12)).toBe(12);
    expect(blockAt(offsets, 99)).toBe(40);
    expect(blockAt([5], 2)).toBeNull();
  });

  it("classifies links: anchors, local files, web links", () => {
    expect(linkTarget("#Set%20Up")).toEqual({ kind: "anchor", id: "set up" });
    expect(linkTarget("docs/a.md#x")).toEqual({ kind: "file", dest: "docs/a.md#x" });
    expect(linkTarget("https://x.y")).toEqual({ kind: "external", dest: "https://x.y" });
    expect(linkTarget("javascript:alert(1)").kind).toBe("external");
    expect(linkTarget("//cdn/x").kind).toBe("external");
  });

  it("converts char offsets to UTF-16 and back", () => {
    const text = "a😀b";
    expect(charsToUtf16(text, 2)).toBe(3);
    expect(utf16ToChars(text, 3)).toBe(2);
    expect(charsToUtf16(text, 0)).toBe(0);
  });
});
