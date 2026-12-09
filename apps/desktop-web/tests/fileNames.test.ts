import { describe, expect, it } from "vitest";

// macOS and Windows file systems ignore case: `foo.ts` and `Foo.tsx` in
// one folder resolve to the same module there and break the build.
const FILES = [
  ...Object.keys(import.meta.glob("../src/**/*")),
  ...Object.keys(import.meta.glob("./**/*")),
];

function clashes(paths: string[]): string[] {
  const seen = new Map<string, string>();
  const out: string[] = [];
  for (const path of paths) {
    const stem = path.replace(/\.[^./]+$/, "");
    const other = seen.get(stem.toLowerCase());
    if (other !== undefined && other !== stem) out.push(`${other} / ${stem}`);
    seen.set(stem.toLowerCase(), stem);
  }
  return out;
}

describe("file names", () => {
  it("never differ only in case within a folder", () => {
    expect(FILES.length).toBeGreaterThan(50);
    expect(clashes(FILES)).toEqual([]);
  });

  it("the check finds a clash", () => {
    expect(clashes(["../src/a/markdownPreview.ts", "../src/a/MarkdownPreview.tsx"])).toHaveLength(1);
  });
});
