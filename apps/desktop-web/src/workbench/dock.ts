// Where each view lives: the left and right rails and the bottom panel.
// Pure functions over the stored layout (`WireLayout`, persisted by the
// core per workspace); the page renders only the view shown in each dock,
// so a hidden view draws nothing and holds no subscriptions. Hiding a view
// never stops work it started (tasks, terminals, debugging run in Rust).
import type { WireLayout } from "../bridge/protocol";
import type { WireView, WireViewKind } from "../bridge/generated/contract";

export type Dock = "left" | "right" | "bottom";

export interface ViewDef {
  id: string;
  title: string;
  dock: Dock;
  /** "builtIn" views are drawn by the page's own components; the others
   * from a capability's data (PF-010). */
  kind?: WireViewKind;
  /** Who contributed it, shown beside contributed content. */
  attribution?: string;
  /** Offered only with a folder open / when the host has these. */
  requiresWorkspace?: boolean;
  capabilities?: string[];
}

/** The built-in views, in default order: the list before the host has
 * answered, and with a host that does not offer `presentation`. The core's
 * list (`setViews`) has the same ids, titles and docks (its oracle test
 * checks them). */
export const BUILT_IN_VIEWS: readonly ViewDef[] = [
  { id: "explorer", title: "Explorer", dock: "left" },
  { id: "search", title: "Search", dock: "left" },
  { id: "debug", title: "Run and Debug", dock: "left" },
  { id: "history", title: "Local History", dock: "left" },
  { id: "outline", title: "Outline", dock: "left" },
  { id: "toolchains", title: "Development Environment", dock: "left" },
  { id: "ai", title: "AI", dock: "right" },
  { id: "preview", title: "Markdown Preview", dock: "right" },
  { id: "problems", title: "Problems", dock: "bottom" },
  { id: "locations", title: "References", dock: "bottom" },
  { id: "tasks", title: "Tasks", dock: "bottom" },
  { id: "terminal", title: "Terminal", dock: "bottom" },
  { id: "output", title: "Output", dock: "bottom" },
];

/** Every view, in default order: the core's list once read. Views a
 * session cannot offer (no workspace, a missing capability) are filtered
 * out by the caller. */
let VIEWS: readonly ViewDef[] = BUILT_IN_VIEWS;

/** Replace the list with the core's (`presentation`, read at start and on
 * `presentationChanged`). The page lays views out; it never invents one. */
export function setViews(views: readonly WireView[]): void {
  VIEWS = views.map((v) => ({
    id: v.id,
    title: v.title,
    dock: v.dock,
    kind: v.kind,
    attribution: v.attribution,
    requiresWorkspace: v.requiresWorkspace,
    capabilities: v.capabilities,
  }));
}

export function allViews(): readonly ViewDef[] {
  return VIEWS;
}

export const DOCKS: readonly Dock[] = ["left", "right", "bottom"];

export function viewDef(id: string): ViewDef | undefined {
  return VIEWS.find((v) => v.id === id);
}

export function dockOf(layout: WireLayout, id: string): Dock {
  const moved = layout.docks[id];
  if (moved === "left" || moved === "right" || moved === "bottom") return moved;
  return viewDef(id)?.dock ?? "left";
}

/** Views in `dock`, in the user's order, then the default order. */
export function viewsIn(layout: WireLayout, dock: Dock, available: (id: string) => boolean): ViewDef[] {
  const rank = (id: string) => {
    const i = layout.order.indexOf(id);
    return i < 0 ? layout.order.length + VIEWS.findIndex((v) => v.id === id) : i;
  };
  return VIEWS.filter((v) => available(v.id) && dockOf(layout, v.id) === dock).sort((a, b) => rank(a.id) - rank(b.id));
}

function activeKey(dock: Dock): "activity" | "rightActivity" | "panelActivity" {
  return dock === "left" ? "activity" : dock === "right" ? "rightActivity" : "panelActivity";
}

function visibleKey(dock: Dock): "sidebarVisible" | "rightVisible" | "panelVisible" {
  return dock === "left" ? "sidebarVisible" : dock === "right" ? "rightVisible" : "panelVisible";
}

export function dockVisible(layout: WireLayout, dock: Dock): boolean {
  return !layout.zen && layout[visibleKey(dock)];
}

/** The view a dock shows: its stored one if still there, else its first. */
export function activeIn(layout: WireLayout, dock: Dock, available: (id: string) => boolean): string | null {
  const views = viewsIn(layout, dock, available);
  const stored = layout[activeKey(dock)];
  return views.some((v) => v.id === stored) ? stored : (views[0]?.id ?? null);
}

/** Whether `id` is on screen. */
export function isShown(layout: WireLayout, id: string, available: (id: string) => boolean): boolean {
  const dock = dockOf(layout, id);
  return dockVisible(layout, dock) && activeIn(layout, dock, available) === id;
}

/** Show `id` in its dock (leaving distraction-free mode). */
export function showView(layout: WireLayout, id: string): Partial<WireLayout> {
  const dock = dockOf(layout, id);
  return { [activeKey(dock)]: id, [visibleKey(dock)]: true, zen: false };
}

/** The rail button: show `id`, or collapse its dock when it is shown. */
export function toggleView(layout: WireLayout, id: string, available: (id: string) => boolean): Partial<WireLayout> {
  if (isShown(layout, id, available)) return { [visibleKey(dockOf(layout, id))]: false };
  return showView(layout, id);
}

export function toggleDock(layout: WireLayout, dock: Dock): Partial<WireLayout> {
  if (layout.zen) return { zen: false, [visibleKey(dock)]: true };
  return { [visibleKey(dock)]: !layout[visibleKey(dock)] };
}

/** Move `id` to `dock` and show it there. Its old dock shows another view. */
export function moveView(layout: WireLayout, id: string, dock: Dock): Partial<WireLayout> {
  const docks = { ...layout.docks };
  if (viewDef(id)?.dock === dock) delete docks[id];
  else docks[id] = dock;
  return { docks, [activeKey(dock)]: id, [visibleKey(dock)]: true, zen: false };
}

/** Move `id` one place up (-1) or down (1) among the views of its dock. */
export function reorderView(layout: WireLayout, id: string, delta: -1 | 1, available: (id: string) => boolean): Partial<WireLayout> {
  const ids = viewsIn(layout, dockOf(layout, id), available).map((v) => v.id);
  const i = ids.indexOf(id);
  const j = i + delta;
  if (i < 0 || j < 0 || j >= ids.length) return {};
  ids.splice(j, 0, ...ids.splice(i, 1));
  // The dock's order goes first; other stored ids keep theirs after it.
  return { order: [...ids, ...layout.order.filter((o) => !ids.includes(o))] };
}

/** Back to the default places, sizes kept. */
export function resetLayout(): Partial<WireLayout> {
  return {
    docks: {},
    order: [],
    zen: false,
    sidebarVisible: true,
    rightVisible: false,
    panelVisible: false,
    activity: "explorer",
    rightActivity: "ai",
    panelActivity: "output",
  };
}

/** Collapse the dock showing `id`. */
export function hideView(layout: WireLayout, id: string): Partial<WireLayout> {
  return { [visibleKey(dockOf(layout, id))]: false };
}
