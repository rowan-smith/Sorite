// PF-010: the view list comes from the core, and a contributed tree is
// drawn as an accessible tree of text with keyboard navigation.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import type { WireTreePage, WireTreeRow, WireView } from "../src/bridge/generated/contract";
import type { WireLayout } from "../src/bridge/protocol";
import { DeclarativeView, TreeData } from "../src/workbench/DeclarativeView";
import { BUILT_IN_VIEWS, allViews, setViews, viewDef, viewsIn } from "../src/workbench/dock";
import { accessibleName, treeKey, truncationNote, visibleRows } from "../src/workbench/treeModel";

const row = (id: string, label: string, children: WireTreeRow[] = [], extra: Partial<WireTreeRow> = {}): WireTreeRow => ({ id, label, cells: [], actions: [], children, ...extra });

const page = (rows: WireTreeRow[], extra: Partial<WireTreePage> = {}): WireTreePage => ({ rows, next: null, truncated: false, attribution: "extension acme.views", ...extra });

const rows = [row("a", "Alpha", [row("a1", "One"), row("a2", "Two")]), row("b", "Beta", [], { cells: [{ kind: "badge", value: "3" }], actions: [{ title: "Open", command: "file.saveAll", args: null }] })];

const layout: WireLayout = {
  sidebarVisible: true,
  sidebarWidth: 260,
  panelVisible: true,
  panelHeight: 200,
  activity: "explorer",
  rightVisible: false,
  rightWidth: 300,
  rightActivity: "ai",
  panelActivity: "problems",
  docks: {},
  order: [],
  zen: false,
};

const wire = (v: Partial<WireView> & { id: string }): WireView => ({
  title: v.id,
  icon: null,
  dock: "left",
  requiresWorkspace: false,
  capabilities: [],
  kind: "builtIn",
  attribution: "built-in",
  ...v,
});

afterEach(() => setViews(BUILT_IN_VIEWS.map((v) => wire({ id: v.id, title: v.title, dock: v.dock }))));

describe("view list", () => {
  it("is the core's list once read, contributed views included", () => {
    setViews([...BUILT_IN_VIEWS.map((v) => wire({ id: v.id, title: v.title, dock: v.dock })), wire({ id: "acme.views/items", title: "Acme", dock: "bottom", kind: "tree", attribution: "extension acme.views" })]);
    expect(allViews().length).toBe(BUILT_IN_VIEWS.length + 1);
    expect(viewDef("acme.views/items")?.kind).toBe("tree");
    expect(viewsIn(layout, "bottom", () => true).map((v) => v.id)).toEqual(["problems", "locations", "tasks", "terminal", "output", "acme.views/items"]);
  });

  it("drops a view the core removed", () => {
    setViews(BUILT_IN_VIEWS.filter((v) => v.id !== "output").map((v) => wire({ id: v.id, title: v.title, dock: v.dock })));
    expect(viewDef("output")).toBeUndefined();
    expect(viewsIn(layout, "bottom", () => true).map((v) => v.id)).not.toContain("output");
  });
});

describe("tree model", () => {
  it("shows children only under expanded rows, with levels and positions", () => {
    expect(visibleRows(rows, new Set()).map((r) => r.key)).toEqual(["a", "b"]);
    const open = visibleRows(rows, new Set(["a"]));
    expect(open.map((r) => [r.key, r.level, r.posInSet, r.setSize])).toEqual([
      ["a", 1, 1, 2],
      ["a/a1", 2, 1, 2],
      ["a/a2", 2, 2, 2],
      ["b", 1, 2, 2],
    ]);
  });

  it("moves, expands and collapses with the keyboard", () => {
    const closed = new Set<string>();
    const shown = visibleRows(rows, closed);
    expect(treeKey(shown, "a", "ArrowDown", closed)).toEqual({ focus: "b" });
    expect(treeKey(shown, "b", "ArrowDown", closed)).toEqual({ focus: "b" });
    expect(treeKey(shown, "b", "Home", closed)).toEqual({ focus: "a" });
    expect(treeKey(shown, "a", "End", closed)).toEqual({ focus: "b" });
    expect(treeKey(shown, "a", "ArrowRight", closed)).toEqual({ expand: "a" });
    expect(treeKey(shown, "b", "Enter", closed)).toEqual({ activate: "b" });
    expect(treeKey(shown, "a", "Enter", closed)).toBeNull();
    const open = new Set(["a"]);
    const all = visibleRows(rows, open);
    expect(treeKey(all, "a", "ArrowRight", open)).toEqual({ focus: "a/a1" });
    expect(treeKey(all, "a/a2", "ArrowLeft", open)).toEqual({ focus: "a" });
    expect(treeKey(all, "a", "ArrowLeft", open)).toEqual({ collapse: "a" });
    expect(treeKey([], null, "ArrowDown", open)).toBeNull();
  });

  it("names rows by label and cell text", () => {
    expect(accessibleName(rows[1]!)).toBe("Beta, 3");
    expect(truncationNote(page(rows))).toBeNull();
    expect(truncationNote(page(rows, { truncated: true }))).toMatch(/cut/);
  });
});

describe("rendering", () => {
  it("is a tree with accessible names and roving focus", () => {
    const html = renderToStaticMarkup(createElement(TreeData, { title: "Acme", page: page(rows), more: null, run: () => undefined }));
    expect(html).toContain('role="tree"');
    expect(html).toContain('aria-label="Acme"');
    expect(html.match(/role="treeitem"/g)?.length).toBe(2);
    expect(html).toContain('aria-level="1"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).toContain('aria-label="Beta, 3"');
    // One row in the tab order.
    expect(html.match(/tabindex="0"/g)?.length).toBe(1);
  });

  it("draws contributor markup as text", () => {
    const hostile = [row("x", '<img src=x onerror="alert(1)">', [], { cells: [{ kind: "text", value: "<script>alert(1)</script>" }] })];
    const html = renderToStaticMarkup(createElement(TreeData, { title: "Acme", page: page(hostile), more: null, run: () => undefined }));
    expect(html).not.toContain("<img");
    expect(html).not.toContain("<script");
    expect(html).toContain("&lt;img");
    expect(html).toContain("&lt;script&gt;");
  });

  it("offers the next page and says when data was cut", () => {
    const html = renderToStaticMarkup(createElement(TreeData, { title: "Acme", page: page(rows, { truncated: true }), more: () => undefined, run: () => undefined }));
    expect(html).toContain("Load more");
    expect(html).toContain("cut or cleaned");
  });

  it("shows the origin and a pending state before data arrives", () => {
    const source = {
      viewDataRequest: () => new Promise<never>(() => undefined),
      viewData: () => new Promise<never>(() => undefined),
      viewDataRelease: async () => undefined,
    };
    const view = { id: "acme.views/items", title: "Acme", dock: "left" as const, kind: "tree" as const, attribution: "extension acme.views" };
    const html = renderToStaticMarkup(createElement(DeclarativeView, { source, view, tick: undefined, run: () => undefined, fail: () => undefined }));
    expect(html).toContain("From extension acme.views");
    expect(html).toContain('role="status"');
  });
});
