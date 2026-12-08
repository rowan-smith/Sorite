import { describe, expect, it, vi } from "vitest";
import type { RootInfo, WorkspaceInfo } from "../src/bridge/protocol";
import { isMultiRoot, isRootRow, rootBadge, rootMenu, rootOfPath, workspaceTitle } from "../src/workbench/roots";

const root = (id: string, label: string, trusted = true, sharing = true): RootInfo => ({ id, label, name: label, trusted, sharing });
const workspace = (roots: RootInfo[], definition: string | null = null): WorkspaceInfo => ({
  name: roots[0]?.name ?? "",
  trusted: roots[0]?.trusted ?? false,
  sharing: roots[0]?.sharing ?? false,
  roots,
  definition,
  pending: false,
});

describe("workspace folders", () => {
  const app = root("1", "app");
  const lib = root("2", "lib", false, false);
  const two = workspace([app, lib]);

  it("find a path's folder by its first segment only with several folders", () => {
    expect(isMultiRoot(workspace([app]))).toBe(false);
    expect(rootOfPath(workspace([app]), "app/x.rs")).toBeNull();
    expect(rootOfPath(two, "lib/src/x.rs")).toBe(lib);
    expect(rootOfPath(two, "lib")).toBe(lib);
    expect(rootOfPath(two, "other/x.rs")).toBeNull();
    expect(isRootRow(two, "lib")).toBe(true);
    expect(isRootRow(two, "lib/src")).toBe(false);
    expect(isRootRow(workspace([app]), "app")).toBe(false);
  });

  it("title the explorer by the saved workspace, else the first folder", () => {
    expect(workspaceTitle(workspace([app]))).toBe("app");
    expect(workspaceTitle(two)).toBe("app + 1");
    expect(workspaceTitle(workspace([app, lib], "both.sorite-workspace"))).toBe("both");
  });

  it("offer each folder its own permissions, order and removal", () => {
    const actions = { remove: vi.fn(), move: vi.fn(), setPermission: vi.fn() };
    const menu = rootMenu(two, lib, actions);
    expect(menu.map((m) => [m.label, !!m.disabled])).toEqual([
      ["Trust lib…", false],
      ["Allow Sharing…", false],
      ["Move Up", false],
      ["Move Down", true],
      ["Remove Folder from Workspace", false],
    ]);
    menu[0]?.run();
    menu[2]?.run();
    menu[4]?.run();
    expect(actions.setPermission).toHaveBeenCalledWith(lib, "trust", true);
    expect(actions.move).toHaveBeenCalledWith(lib, 0);
    expect(actions.remove).toHaveBeenCalledWith(lib);
    expect(rootMenu(two, app, actions)[0]?.label).toBe("Restrict app");
    expect(rootMenu(two, app, actions)[2]?.disabled).toBe(true);
  });

  it("badge folders that are restricted or do not share", () => {
    expect(rootBadge(app)).toBe("");
    expect(rootBadge(lib)).toBe("restricted, sharing off");
    expect(rootBadge(root("3", "x", true, false))).toBe("sharing off");
  });
});
