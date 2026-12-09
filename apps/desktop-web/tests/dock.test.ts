import { describe, expect, it } from "vitest";
import type { WireLayout } from "../src/bridge/protocol";
import { activeIn, dockOf, isShown, moveView, reorderView, resetLayout, showView, toggleDock, toggleView, viewsIn } from "../src/workbench/dock";

const base: WireLayout = {
  sidebarVisible: true,
  sidebarWidth: 240,
  panelVisible: false,
  panelHeight: 200,
  activity: "explorer",
  rightVisible: false,
  rightWidth: 320,
  rightActivity: "ai",
  panelActivity: "output",
  docks: {},
  order: [],
  zen: false,
};
const all = () => true;
const apply = (l: WireLayout, p: Partial<WireLayout>): WireLayout => ({ ...l, ...p });

describe("dock layout", () => {
  it("places views by default and lists them in order", () => {
    expect(viewsIn(base, "left", all).map((v) => v.id)).toEqual(["explorer", "search", "debug", "history", "outline", "toolchains"]);
    expect(viewsIn(base, "right", all).map((v) => v.id)).toEqual(["ai", "preview"]);
    expect(viewsIn(base, "bottom", (id) => id !== "terminal").map((v) => v.id)).toEqual(["problems", "locations", "tasks", "output"]);
  });

  it("rails collapse independently", () => {
    let l = apply(base, toggleView(base, "ai", all));
    expect(l.rightVisible && l.sidebarVisible).toBe(true);
    l = apply(l, toggleView(l, "explorer", all));
    expect(l.sidebarVisible).toBe(false);
    expect(isShown(l, "ai", all)).toBe(true);
    l = apply(l, toggleView(l, "search", all));
    expect(isShown(l, "search", all) && l.sidebarVisible).toBe(true);
  });

  it("moves a view to another dock and back to its default", () => {
    let l = apply(base, moveView(base, "history", "right"));
    expect(dockOf(l, "history")).toBe("right");
    expect(isShown(l, "history", all)).toBe(true);
    expect(activeIn(l, "left", all)).toBe("explorer");
    l = apply(l, moveView(l, "terminal", "left"));
    expect(viewsIn(l, "left", all).map((v) => v.id)).toContain("terminal");
    l = apply(l, moveView(l, "history", "left"));
    expect(l.docks).toEqual({ terminal: "left" });
  });

  it("a dock whose view moved away shows its first view", () => {
    const l = apply(base, moveView({ ...base, activity: "search" }, "search", "bottom"));
    expect(activeIn(l, "left", all)).toBe("explorer");
    expect(activeIn({ ...base, activity: "debug" }, "left", (id) => id !== "debug")).toBe("explorer");
  });

  it("reorders within a dock and keeps other stored orders", () => {
    let l = apply(base, reorderView(base, "search", -1, all));
    expect(viewsIn(l, "left", all).map((v) => v.id)).toEqual(["search", "explorer", "debug", "history", "outline", "toolchains"]);
    l = apply(l, reorderView(l, "output", -1, all));
    expect(viewsIn(l, "bottom", all).map((v) => v.id).slice(-2)).toEqual(["output", "terminal"]);
    expect(viewsIn(l, "left", all)[0]?.id).toBe("search");
    expect(reorderView(l, "search", -1, all)).toEqual({});
  });

  it("distraction-free hides every dock until one is shown; reset restores defaults", () => {
    let l = apply({ ...base, panelVisible: true }, { zen: true });
    expect(isShown(l, "explorer", all)).toBe(false);
    l = apply(l, showView(l, "terminal"));
    expect(l.zen).toBe(false);
    expect(isShown(l, "terminal", all)).toBe(true);
    l = apply(l, { zen: true });
    l = apply(l, toggleDock(l, "right"));
    expect(l.zen).toBe(false);
    expect(l.rightVisible).toBe(true);
    l = apply({ ...l, docks: { ai: "left" }, order: ["ai"] }, resetLayout());
    expect(dockOf(l, "ai")).toBe("right");
    expect(l.sidebarWidth).toBe(240);
  });
});
