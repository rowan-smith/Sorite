import { describe, expect, it } from "vitest";
import { MAX_CLOSED, moveTab, orderTabs, rememberClosed, takeClosed } from "../src/workbench/tabsModel";

const t = (...docs: string[]) => docs.map((doc) => ({ doc }));
const ids = (list: { doc: string }[]) => list.map((x) => x.doc);

describe("tabs", () => {
  it("puts pinned tabs first and keeps their order", () => {
    expect(ids(orderTabs(t("a", "b", "c", "d"), new Set(["c", "a"])))).toEqual(["a", "c", "b", "d"]);
  });

  it("drags within a group but never across the pinned boundary", () => {
    const pinned = new Set(["a"]);
    expect(ids(moveTab(t("a", "b", "c", "d"), pinned, "d", "b"))).toEqual(["a", "d", "b", "c"]);
    expect(ids(moveTab(t("a", "b", "c", "d"), pinned, "b", "d"))).toEqual(["a", "c", "d", "b"]);
    expect(ids(moveTab(t("a", "b", "c"), pinned, "c", "a"))).toEqual(["a", "b", "c"]);
  });

  it("reopens the most recently closed file that is not open, bounded", () => {
    let closed: string[] = [];
    for (let i = 0; i < MAX_CLOSED + 5; i++) closed = rememberClosed(closed, `f${i}`);
    expect(closed.length).toBe(MAX_CLOSED);
    closed = rememberClosed(closed, "f10");
    const [path, rest] = takeClosed(closed, new Set());
    expect(path).toBe("f10");
    const [next] = takeClosed(rest, new Set([`f${MAX_CLOSED + 4}`]));
    expect(next).toBe(`f${MAX_CLOSED + 3}`);
    expect(takeClosed([], new Set())[0]).toBeNull();
  });
});
