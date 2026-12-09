import { describe, expect, it } from "vitest";
import type { FolderReply, WireEntry } from "../src/bridge/generated/contract";
import { parentOf, visibleRows } from "../src/workbench/Explorer";

const file = (path: string): WireEntry => ({ name: path.split("/").pop() ?? path, path, folder: false, symlink: false, ignored: false, vcs: null });
const folder = (path: string): WireEntry => ({ ...file(path), folder: true });
const listed = (...entries: WireEntry[]): FolderReply => ({ status: "listed", entries, omitted: 0, error: null });

describe("explorer rows", () => {
  const folders = new Map<string, FolderReply>([
    ["", listed(folder("src"), file("a.txt"))],
    ["src", listed(folder("src/deep"), file("src/main.rs"))],
    ["src/deep", { status: "loading" }],
  ]);

  it("show expanded, listed folders depth first", () => {
    const rows = (open: string[]) => visibleRows(folders, new Set(open)).map((r) => `${r.depth}:${r.entry.path}`);
    expect(rows([])).toEqual(["0:src", "0:a.txt"]);
    expect(rows(["src"])).toEqual(["0:src", "1:src/deep", "1:src/main.rs", "0:a.txt"]);
    // A folder still loading shows no children yet.
    expect(rows(["src", "src/deep"])).toEqual(["0:src", "1:src/deep", "1:src/main.rs", "0:a.txt"]);
    // Children of a collapsed parent stay hidden even if expanded.
    expect(rows(["src/deep"])).toEqual(["0:src", "0:a.txt"]);
  });

  it("know the parent folder", () => {
    expect(parentOf("a.txt")).toBe("");
    expect(parentOf("src/deep/x.rs")).toBe("src/deep");
  });
});

import { groupHits, parseGlobs, scopeOf } from "../src/workbench/SearchView";

describe("search scope", () => {
  it("splits patterns by comma or line and drops empty ones", () => {
    expect(parseGlobs(" *.rs, src/** ,\n,tests ")).toEqual(["*.rs", "src/**", "tests"]);
    expect(parseGlobs("")).toEqual([]);
  });

  it("sends a scope only when something is set", () => {
    expect(scopeOf("", " ", false)).toBeUndefined();
    expect(scopeOf("*.rs", "", false)).toEqual({ include: ["*.rs"], exclude: [], includeIgnored: false });
    expect(scopeOf("", "", true)).toEqual({ include: [], exclude: [], includeIgnored: true });
  });
});

describe("search results", () => {
  it("group hits by file in the order found", () => {
    const hit = (path: string, line: number) => ({ path, line, column: 0, preview: "", from: 0, to: 0 });
    const groups = groupHits([hit("b.rs", 1), hit("a.rs", 0), hit("b.rs", 4)]);
    expect(groups.map(([p, h]) => [p, h.map((x) => x.line)])).toEqual([
      ["b.rs", [1, 4]],
      ["a.rs", [0]],
    ]);
  });
});

import { modeOf, symbolStatus } from "../src/workbench/QuickOpen";

describe("go to symbol", () => {
  const reply = (over: Partial<import("../src/bridge/protocol").WireSymbols>) => ({
    query: "help",
    queryGeneration: 1,
    symbols: [],
    pending: 0,
    servers: 1,
    truncated: false,
    errors: [],
    ...over,
  });

  it("starts with #", () => {
    expect(modeOf("#  help ")).toEqual({ symbols: true, text: "help" });
    expect(modeOf("main.rs")).toEqual({ symbols: false, text: "main.rs" });
  });

  it("says what is happening when nothing is listed", () => {
    expect(symbolStatus(null, "")).toBe("Type a symbol name");
    expect(symbolStatus(null, "help")).toBe("Searching symbols…");
    // An answer to an older query is not shown as this one's.
    expect(symbolStatus(reply({ query: "hel" }), "help")).toBe("Searching symbols…");
    expect(symbolStatus(reply({ pending: 1 }), "help")).toBe("Searching symbols…");
    expect(symbolStatus(reply({}), "help")).toBe("No matching symbols");
    expect(symbolStatus(reply({ servers: 0, errors: ["No running language server"] }), "help")).toBe("No running language server");
    const one = { name: "helper", kind: "function", container: null, path: "a.rs", external: false, line: 0, server: "fake" };
    expect(symbolStatus(reply({ symbols: [one] }), "help")).toBeNull();
  });
});
